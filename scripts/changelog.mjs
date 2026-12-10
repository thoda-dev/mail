import { readFileSync, writeFileSync, existsSync } from 'node:fs'
import { getGitDiff, parseCommits, generateMarkDown, loadChangelogConfig } from 'changelogen'

const CHANGELOG = 'CHANGELOG.md'

/** Release notes for the commits since `fromTag`, grouped by Conventional Commit type by changelogen. */
export async function generateNotes({ fromTag, version, cwd = process.cwd() }) {
  const config = await loadChangelogConfig(cwd, {
    newVersion: version,
    // Without this, an author whose GitHub handle can't be resolved is listed by email address.
    hideAuthorEmail: true,
  })
  const commits = parseCommits(await getGitDiff(fromTag, 'HEAD', cwd), config)

  // Release commits describe the release machinery, not the release.
  const relevant = commits.filter(c => !(c.type === 'chore' && c.scope === 'release'))
  if (relevant.length > 0) return (await generateMarkDown(relevant, config)).trim()

  // No Conventional Commit in range: raw subjects beat a release with no notes at all.
  const raw = await getGitDiff(fromTag, 'HEAD', cwd)
  const subjects = raw
    .map(c => c.message.split('\n')[0].trim())
    .filter(m => m && !/^chore\(release\)/.test(m))
  if (subjects.length === 0) return ''

  // Same heading as changelogen's (`## v0.1.1`), which release.yml looks for to extract the notes.
  return [
    `## ${config.templates.tagBody.replaceAll('{{newVersion}}', version)}`,
    '',
    '<!-- Raw commit subjects: no Conventional Commit messages were found in this range. -->',
    ...subjects.map(m => `- ${m}`),
  ].join('\n')
}

/** Inserts a release section under the CHANGELOG.md preamble, keeping hand edits to older entries. */
export function prependToChangelog(notes, { marker = '## ' } = {}) {
  if (!notes) return false

  const existing = existsSync(CHANGELOG) ? readFileSync(CHANGELOG, 'utf8') : ''
  const at = existing.indexOf(`\n${marker}`)
  const [preamble, rest] = at === -1 ? [existing, ''] : [existing.slice(0, at + 1), existing.slice(at + 1)]

  writeFileSync(CHANGELOG, `${preamble.trimEnd()}\n\n${notes}\n\n${rest.trimStart()}`.trimEnd() + '\n')
  return true
}
