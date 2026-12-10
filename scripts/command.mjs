/**
 * Works out how to spawn `command` without a shell.
 *
 * On Windows, pnpm is often a `pnpm.cmd` launcher that `spawnSync` can't run without a shell (deprecated with arguments, DEP0190); `npm_execpath`, set when started by pnpm, points at the real one.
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
