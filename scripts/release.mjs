import { spawnSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { createInterface } from 'node:readline/promises'
import { consola } from 'consola'
import { generateNotes, prependToChangelog } from './changelog.mjs'
import { resolveCommand } from './command.mjs'

/**
 * Cutting a release by hand: replays the CI checks, bumps the version, writes the changelog, then
 * commits, tags and pushes. The tag is what starts the build: .github/workflows/release.yml builds
 * the app for macOS, Windows and Linux, signs the updates and opens a draft GitHub release with the
 * notes written here. Publishing that draft stays a human click — and it is also what hands the new
 * version to the auto-updater (.github/workflows/updater-manifests.yml).
 *
 * Usage: pnpm release <patch|minor|major|x.y.z|x.y.z-beta.n> [options]
 *   --dry-run       runs nothing irreversible, prints the commands instead
 *   --yes           skips the confirmation
 *   --skip-checks   resumes after a failure, once the checks have already passed
 *   --skip-push     commits and tags locally, pushes nothing
 *   --allow-branch  allows a branch other than main
 */

const BRANCH = 'main'
const REPO_URL = 'https://github.com/thoda-dev/mail'

const args = process.argv.slice(2)
const flags = new Set(args.filter(a => a.startsWith('--')))
const target = args.find(a => !a.startsWith('--'))
const dryRun = flags.has('--dry-run')

function run(command, cmdArgs, options = {}) {
  const printable = `${command} ${cmdArgs.join(' ')}`
  if (dryRun && !options.readOnly) {
    consola.log(`  [dry-run] ${printable}`)
    return { status: 0, stdout: '' }
  }
  let resolved
  try {
    resolved = resolveCommand(command, cmdArgs)
  }
  catch (error) {
    consola.error(error.message)
    process.exit(1)
  }
  const result = spawnSync(resolved.command, resolved.args, {
    stdio: options.capture ? 'pipe' : 'inherit',
    encoding: 'utf8',
    env: { ...process.env, ...options.env },
  })
  if (result.status !== 0 && !options.allowFailure) {
    consola.error(`Échec : ${printable}`)
    if (options.capture && result.stderr) consola.log(result.stderr.trim())
    if (options.onFailure) options.onFailure()
    process.exit(1)
  }
  return { status: result.status, stdout: (result.stdout ?? '').trim() }
}

// Read-only, so never stubbed out by --dry-run — otherwise the preflight would check nothing.
function capture(command, cmdArgs) {
  return run(command, cmdArgs, { capture: true, allowFailure: true, readOnly: true }).stdout
}

// No `shell: true`: Node deprecates passing args to a shell (DEP0190), and a missing binary reports itself through `error`, not an exit code.
function has(binary) {
  return spawnSync(binary, ['--version'], { stdio: 'ignore' }).error === undefined
}

// ---------------------------------------------------------------- version

const pkgPath = new URL('../package.json', import.meta.url)
const cargoPath = new URL('../Cargo.toml', import.meta.url)
const pkgRaw = readFileSync(pkgPath, 'utf8')
const cargoRaw = readFileSync(cargoPath, 'utf8')
const current = JSON.parse(pkgRaw).version ?? '0.0.0'

function nextVersion(from, keyword) {
  const match = /^(\d+)\.(\d+)\.(\d+)/.exec(from)
  if (!match) {
    consola.error(`Version courante illisible dans package.json : ${from}`)
    process.exit(1)
  }
  const [major, minor, patch] = match.slice(1).map(Number)
  if (keyword === 'major') return `${major + 1}.0.0`
  if (keyword === 'minor') return `${major}.${minor + 1}.0`
  return `${major}.${minor}.${patch + 1}`
}

if (!target) {
  consola.error('Usage : pnpm release <patch|minor|major|x.y.z|x.y.z-beta.n> [--dry-run] [--yes]')
  consola.info(`Version courante : ${current}`)
  process.exit(1)
}

const version = ['patch', 'minor', 'major'].includes(target) ? nextVersion(current, target) : target

// Full semver, prerelease included — this is what allows a 0.2.0-beta.1.
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) {
  consola.error(`Version invalide : ${version}`)
  process.exit(1)
}

const tag = `v${version}`
// A prerelease only reaches users on the beta update channel.
const isPrerelease = version.includes('-')

// The app version is read from package.json (tauri.conf.json points at it); the Rust crates carry
// the same number so that a crash report or `cargo metadata` never disagrees with the About window.
const cargoVersionLine = /^version = "[^"]*"$/m
if (!cargoVersionLine.test(cargoRaw)) {
  consola.error('Ligne `version = "…"` introuvable dans [workspace.package] de Cargo.toml')
  process.exit(1)
}

// ---------------------------------------------------------------- preflight

consola.start(`Préparation de ${tag} (depuis ${current})`)

const problems = []

if (capture('git', ['rev-parse', '--is-inside-work-tree']) !== 'true') {
  problems.push('pas dans un dépôt git')
}
if (capture('git', ['status', '--porcelain'])) {
  problems.push('arbre de travail non propre — commite ou remise tes modifications')
}

const branch = capture('git', ['rev-parse', '--abbrev-ref', 'HEAD'])
if (branch !== BRANCH && !flags.has('--allow-branch')) {
  problems.push(`branche ${branch} au lieu de ${BRANCH} (--allow-branch pour passer outre)`)
}

consola.info('Synchronisation avec origin…')
run('git', ['fetch', '--quiet', '--tags', 'origin'], { readOnly: true, allowFailure: true })

const local = capture('git', ['rev-parse', 'HEAD'])
// `--verify --quiet` because a bare `rev-parse` echoes an unknown ref back on stdout.
const remote = capture('git', ['rev-parse', '--verify', '--quiet', `origin/${branch}`])
if (remote && local !== remote) {
  const ahead = capture('git', ['rev-list', '--count', `origin/${branch}..HEAD`])
  const behind = capture('git', ['rev-list', '--count', `HEAD..origin/${branch}`])
  problems.push(`branche désynchronisée avec origin (${ahead} devant, ${behind} derrière)`)
}

if (capture('git', ['tag', '--list', tag])) {
  problems.push(`le tag ${tag} existe déjà en local`)
}
if (capture('git', ['ls-remote', '--tags', 'origin', tag])) {
  problems.push(`le tag ${tag} existe déjà sur origin`)
}

if (!has('cargo')) {
  problems.push('cargo introuvable — installe Rust avec rustup')
}

if (problems.length) {
  consola.error('Préflight échoué :')
  for (const p of problems) consola.log(`  · ${p}`)
  process.exit(1)
}

// ---------------------------------------------------------------- confirmation

consola.box([
  `Version    ${current} → ${version}`,
  `Tag git    ${tag}`,
  `Canal      ${isPrerelease ? 'bêta (prerelease)' : 'stable'}`,
  `Build      GitHub Actions, déclenché par le push du tag`,
  `Release    brouillon créé par la CI, à publier à la main`,
].join('\n'))

if (!flags.has('--yes') && !dryRun) {
  const rl = createInterface({ input: process.stdin, output: process.stdout })
  const answer = await rl.question(`Confirmer la publication de ${tag} ? (tape le numéro de version) `)
  rl.close()
  if (answer.trim() !== version) {
    consola.error('Annulé.')
    process.exit(1)
  }
}

// ---------------------------------------------------------------- checks

if (!flags.has('--skip-checks')) {
  consola.start('Vérifications (identiques au CI)')
  run('pnpm', ['install', '--frozen-lockfile'])
  run('pnpm', ['lint'])
  run('pnpm', ['typecheck'])
  run('pnpm', ['test'])
  run('cargo', ['fmt', '--all', '--check'])
  run('cargo', ['clippy', '--workspace', '--all-targets', '--', '-D', 'warnings'])
  run('cargo', ['test', '--workspace'])
  consola.success('Vérifications passées')
}

// ---------------------------------------------------------------- commit and tag, locally

const undo = () => {
  consola.log('')
  consola.warn('Pour revenir en arrière :')
  consola.log(`  git tag -d ${tag}`)
  consola.log('  git reset --hard HEAD~1')
}

consola.start('Génération du changelog')
const lastTag = capture('git', ['describe', '--tags', '--abbrev=0', '--match', 'v*']) || undefined
const notes = await generateNotes({ fromTag: lastTag, version })
if (!notes) {
  consola.warn('Aucun commit à retenir depuis le dernier tag — changelog inchangé.')
}
else if (dryRun) {
  consola.log('  [dry-run] CHANGELOG.md aurait reçu :')
  consola.log(notes.split('\n').map(l => `    ${l}`).join('\n'))
}
else {
  prependToChangelog(notes)
  consola.success('CHANGELOG.md mis à jour')
}

consola.start(`Commit et tag ${tag}`)
if (!dryRun) {
  writeFileSync(pkgPath, pkgRaw.replace(`"version": "${current}"`, `"version": "${version}"`))
  writeFileSync(cargoPath, cargoRaw.replace(cargoVersionLine, `version = "${version}"`))
}
// Rewrites the workspace crates' entries in Cargo.lock for the new version, nothing else.
run('cargo', ['update', '--workspace', '--offline'])
run('git', ['add', 'package.json', 'Cargo.toml', 'Cargo.lock', 'CHANGELOG.md'])
run('git', ['commit', '-m', `chore(release): ${tag}`])
run('git', ['tag', '-a', tag, '-m', tag], { onFailure: undo })

// ---------------------------------------------------------------- GitHub

if (flags.has('--skip-push')) {
  consola.info(`Rien n'a été poussé. Pour lancer le build : git push origin ${branch} ${tag}`)
  process.exit(0)
}

consola.start('Push du commit et du tag')
run('git', ['push', 'origin', branch], { onFailure: undo })
run('git', ['push', 'origin', tag])

consola.box([
  `${tag} est poussé : la CI construit l'appli pour macOS, Windows et Linux.`,
  '',
  `Suivi    ${REPO_URL}/actions/workflows/release.yml`,
  `Release  ${REPO_URL}/releases (brouillon)`,
  '',
  'Quand tous les builds sont terminés : relis les notes du brouillon, puis publie-le.',
  'La publication met à jour les manifestes : les applis installées reçoivent alors la mise à jour.',
].join('\n'))
