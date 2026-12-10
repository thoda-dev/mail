import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
// @ts-expect-error -- plain ESM scripts, run by Node without a build step
import { generateNotes } from '../scripts/changelog.mjs'
// @ts-expect-error -- plain ESM scripts, run by Node without a build step
import { resolveCommand } from '../scripts/command.mjs'

describe('generateNotes', () => {
  let repo: string | undefined

  afterEach(() => {
    if (repo) rmSync(repo, { recursive: true, force: true })
    repo = undefined
  })

  function commit(dir: string, message: string) {
    writeFileSync(join(dir, 'file.txt'), message)
    execFileSync('git', ['add', '.'], { cwd: dir })
    execFileSync('git', ['commit', '--quiet', '--no-verify', '-m', message], { cwd: dir })
  }

  function makeRepo(messages: string[]) {
    const dir = mkdtempSync(join(tmpdir(), 'thoda-changelog-'))
    execFileSync('git', ['init', '--quiet'], { cwd: dir })
    execFileSync('git', ['config', 'user.name', 'Test'], { cwd: dir })
    execFileSync('git', ['config', 'user.email', 'test@example.com'], { cwd: dir })
    execFileSync('git', ['config', 'commit.gpgsign', 'false'], { cwd: dir })
    commit(dir, 'chore(release): v0.1.0')
    execFileSync('git', ['tag', 'v0.1.0'], { cwd: dir })
    for (const m of messages) commit(dir, m)
    repo = dir
    return dir
  }

  // .github/workflows/release.yml extracts the notes by this exact heading.
  it('heads Conventional Commit notes with the v-prefixed tag', async () => {
    const cwd = makeRepo(['feat: add a thing'])
    const notes: string = await generateNotes({ fromTag: 'v0.1.0', version: '0.1.1', cwd })
    expect(notes.split('\n')[0]).toBe('## v0.1.1')
  })

  it('heads the raw-subject fallback with the v-prefixed tag too', async () => {
    const cwd = makeRepo(['Add a thing without a type'])
    const notes: string = await generateNotes({ fromTag: 'v0.1.0', version: '0.1.1', cwd })
    expect(notes.split('\n')[0]).toBe('## v0.1.1')
    expect(notes).toContain('- Add a thing without a type')
  })
})

describe('resolveCommand', () => {
  const node = '/usr/bin/node'

  it('leaves commands alone outside Windows', () => {
    expect(resolveCommand('pnpm', ['lint'], { platform: 'darwin', env: {}, execPath: node }))
      .toEqual({ command: 'pnpm', args: ['lint'] })
  })

  it('leaves non-pnpm commands alone on Windows', () => {
    expect(resolveCommand('git', ['status'], { platform: 'win32', env: {}, execPath: node }))
      .toEqual({ command: 'git', args: ['status'] })
  })

  // A global npm install of pnpm only puts pnpm.cmd on the PATH, which spawnSync cannot run without
  // a shell; the JS entry point behind it runs fine under Node.
  it('runs pnpm through Node on Windows when pnpm is a JS entry point', () => {
    const env = { npm_execpath: 'C:\\npm\\node_modules\\pnpm\\bin\\pnpm.cjs' }
    expect(resolveCommand('pnpm', ['install', '--frozen-lockfile'], { platform: 'win32', env, execPath: node }))
      .toEqual({ command: node, args: [env.npm_execpath, 'install', '--frozen-lockfile'] })
  })

  it('runs the standalone pnpm binary directly on Windows', () => {
    const env = { npm_execpath: 'C:\\Users\\me\\AppData\\Local\\pnpm\\pnpm.exe' }
    expect(resolveCommand('pnpm', ['test'], { platform: 'win32', env, execPath: node }))
      .toEqual({ command: env.npm_execpath, args: ['test'] })
  })

  it('refuses on Windows when not started by pnpm', () => {
    const env = { npm_execpath: 'C:\\npm\\node_modules\\npm\\bin\\npm-cli.js' }
    expect(() => resolveCommand('pnpm', ['test'], { platform: 'win32', env, execPath: node }))
      .toThrow(/pnpm release/)
    expect(() => resolveCommand('pnpm', ['test'], { platform: 'win32', env: {}, execPath: node }))
      .toThrow(/pnpm release/)
  })
})
