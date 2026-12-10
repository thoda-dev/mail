/**
 * Works out how to spawn `command` without a shell.
 *
 * On Windows, a global npm install of pnpm only puts a `pnpm.cmd` launcher on the PATH, and
 * `spawnSync` cannot run a `.cmd` without going through a shell — which Node deprecates when passing
 * arguments (DEP0190) and which would re-parse them. When the script is started by pnpm, though,
 * `npm_execpath` points at the real pnpm: a JS entry point to run under Node, or the standalone
 * binary. Elsewhere, `pnpm` on the PATH is directly executable.
 */
export function resolveCommand(command, args, {
  platform = process.platform,
  env = process.env,
  execPath = process.execPath,
} = {}) {
  if (command !== 'pnpm' || platform !== 'win32') return { command, args }

  const pnpm = env.npm_execpath ?? ''
  const name = pnpm.split(/[\\/]/).pop().toLowerCase()
  if (!name.startsWith('pnpm')) {
    throw new Error('Sous Windows, lance le script avec `pnpm release` : il a besoin du chemin de pnpm.')
  }
  if (/\.(?:c|m)?js$/.test(name)) return { command: execPath, args: [pnpm, ...args] }
  return { command: pnpm, args }
}
