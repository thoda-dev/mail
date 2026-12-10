import { appendFileSync, readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

/**
 * Decides which release each update channel points at, for .github/workflows/updater-manifests.yml.
 *
 * The manifests are rebuilt from every published release rather than copied from the one just
 * published: publishing a stable fix for an older line (0.1.1 after 0.2.0-beta.1, or 0.1.5 after
 * 0.2.0) must not take a channel backwards. Recomputing from scratch also makes runs idempotent, so
 * two publications racing each other, or a run GitHub dropped from the concurrency queue, still end
 * on the right answer once the last run finishes.
 *
 * No dependency, so the workflow only needs Node — not a `pnpm install`.
 */

const TAG = /^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)(?:\+[0-9A-Za-z.-]+)?$/

/** SemVer 2.0.0 precedence: negative if a < b, positive if a > b, 0 if equal (build metadata ignored). */
export function compareSemver(a, b) {
  const parse = (v) => {
    const [core, pre] = v.split('+')[0].split(/-(.*)/s)
    return { core: core.split('.').map(Number), pre: pre ? pre.split('.') : [] }
  }
  const x = parse(a)
  const y = parse(b)

  for (let i = 0; i < 3; i++) {
    if (x.core[i] !== y.core[i]) return x.core[i] - y.core[i]
  }
  // A version without a prerelease ranks above any prerelease of it.
  if (!x.pre.length || !y.pre.length) return y.pre.length - x.pre.length

  for (let i = 0; i < Math.min(x.pre.length, y.pre.length); i++) {
    const p = x.pre[i]
    const q = y.pre[i]
    if (p === q) continue
    const pNum = /^\d+$/.test(p)
    const qNum = /^\d+$/.test(q)
    if (pNum && qNum) return Number(p) - Number(q)
    // Numeric identifiers rank below alphanumeric ones.
    if (pNum !== qNum) return pNum ? -1 : 1
    return p < q ? -1 : 1
  }
  return x.pre.length - y.pre.length
}

/**
 * `releases` is `gh release list --json tagName,isPrerelease,isDraft`. Beta gets the highest
 * published version, whatever it is — a stable release that supersedes a beta moves beta users onto
 * it. Stable gets the highest version that is neither suffixed nor marked as a prerelease.
 */
export function pickManifests(releases) {
  const versions = releases
    .filter(r => !r.isDraft)
    .map(r => ({ ...r, version: TAG.exec(r.tagName)?.[1] }))
    .filter(r => r.version)
    .sort((a, b) => compareSemver(b.version, a.version))

  const stable = versions.find(r => !r.isPrerelease && !r.version.includes('-'))
  return { stable: stable?.tagName ?? null, beta: versions[0]?.tagName ?? null }
}

// CLI: reads the release list as JSON on stdin and writes `stable=` and `beta=` to $GITHUB_OUTPUT.
if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const picked = pickManifests(JSON.parse(readFileSync(0, 'utf8')))
  const lines = `stable=${picked.stable ?? ''}\nbeta=${picked.beta ?? ''}\n`
  process.stdout.write(lines)
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, lines)
}
