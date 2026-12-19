import path from 'node:path'
import process from 'node:process'

import { existsSync, readFileSync } from 'node:fs'

/** Name of the sumu tooling package. */
export const name = '@togi-lang/sumu' as const

/** Options for {@link resolveSumuBinary}. */
export interface SumuBinaryOptions {
  /** Directory the lookup starts from. Defaults to `process.cwd()`. */
  cwd?: string
  /** Additional directory to walk up from, after `cwd`. */
  fromDir?: string
  /** Path to the `sumu` binary. Overrides `SUMU_BIN` and workspace discovery. */
  sumuBin?: string
}

const binaryFileName = (): string =>
  process.platform === 'win32' ? 'sumu.exe' : 'sumu'

const ancestorsOf = (start: string): string[] => {
  const dirs: string[] = []
  let dir = path.resolve(start)
  for (;;) {
    dirs.push(dir)
    const parent = path.dirname(dir)
    if (parent === dir) {
      return dirs
    }
    dir = parent
  }
}

/**
 * Whether `dir` is the root of a togi checkout: it holds the workspace
 * `Cargo.toml` that lists the `togi_cli` crate. Only such a directory's
 * `target/` is searched, so an unrelated `target/` above the working
 * directory is never run or loaded.
 */
const isTogiWorkspace = (dir: string): boolean => {
  try {
    return /\btogi_cli\b/.test(readFileSync(path.join(dir, 'Cargo.toml'), 'utf8'))
  }
  catch {
    return false
  }
}

const workspaceBinaryIn = (dir: string): string | undefined => {
  if (!isTogiWorkspace(dir)) {
    return undefined
  }
  for (const profile of ['release', 'debug']) {
    const candidate = path.join(dir, 'target', profile, binaryFileName())
    if (existsSync(candidate)) {
      return candidate
    }
  }
  return undefined
}

/**
 * Finds the `sumu` binary: `options.sumuBin`, then `$SUMU_BIN`, then a
 * togi workspace's `target/release/sumu` or `target/debug/sumu` (a
 * directory whose `Cargo.toml` lists `togi_cli`) walking up from
 * `options.cwd` (default `process.cwd()`) and `options.fromDir`, and
 * finally bare `sumu` for lookup on `PATH`.
 */
export const resolveSumuBinary = (options: SumuBinaryOptions = {}): string => {
  if (options.sumuBin !== undefined && options.sumuBin !== '') {
    return options.sumuBin
  }
  const fromEnv = process.env.SUMU_BIN
  if (fromEnv !== undefined && fromEnv !== '') {
    return fromEnv
  }
  const seen = new Set<string>()
  const starts = [options.cwd ?? process.cwd(), options.fromDir].filter(
    (dir): dir is string => dir !== undefined && dir !== '',
  )
  for (const start of starts) {
    for (const dir of ancestorsOf(start)) {
      if (seen.has(dir)) {
        continue
      }
      seen.add(dir)
      const found = workspaceBinaryIn(dir)
      if (found !== undefined) {
        return found
      }
    }
  }
  return 'sumu'
}
