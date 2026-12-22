import path from 'node:path'
import process from 'node:process'

import { existsSync, readFileSync, realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

/** Name of the sumu tooling package. */
export const name = '@togi-lang/sumu' as const

/** Options for {@link resolveSumuBinary}. */
export interface SumuBinaryOptions {
  /** Path to the `sumu` binary. Overrides `SUMU_BIN` and checkout discovery. */
  sumuBin?: string
}

const binaryFileName = (): string =>
  process.platform === 'win32' ? 'sumu.exe' : 'sumu'

/**
 * The directories from `start` upward that can belong to the same
 * checkout as `start`. The walk stops below the first `node_modules`,
 * so an installed copy never looks at the project it is installed in.
 */
const checkoutAncestorsOf = (start: string): string[] => {
  const dirs: string[] = []
  let dir = path.resolve(start)
  for (;;) {
    if (path.basename(dir) === 'node_modules') {
      return dirs
    }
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
 * `target/` is searched.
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
 * The `target/release/sumu` or `target/debug/sumu` of the togi
 * checkout (see `isTogiWorkspace`) that holds `start`, if any.
 */
export const workspaceBinaryAbove = (start: string): string | undefined => {
  for (const dir of checkoutAncestorsOf(start)) {
    const found = workspaceBinaryIn(dir)
    if (found !== undefined) {
      return found
    }
  }
  return undefined
}

const ownDir = (): string => {
  const file = fileURLToPath(import.meta.url)
  try {
    return path.dirname(realpathSync(file))
  }
  catch {
    return path.dirname(file)
  }
}

/**
 * Finds the `sumu` binary: `options.sumuBin`, then `$SUMU_BIN`, then
 * the `target/release/sumu` or `target/debug/sumu` of the togi
 * checkout this package is part of, and finally bare `sumu` for lookup
 * on `PATH`.
 *
 * The checkout is found from this module's own location, never from the
 * working directory or the file being compiled: those are data, and a
 * project that ships its own `Cargo.toml` and `target/` must not get to
 * choose the binary. Only a copy of this package that itself lives in a
 * togi checkout (`packages/sumu` during development) finds one.
 */
export const resolveSumuBinary = (options: SumuBinaryOptions = {}): string => {
  if (options.sumuBin !== undefined && options.sumuBin !== '') {
    return options.sumuBin
  }
  const fromEnv = process.env.SUMU_BIN
  if (fromEnv !== undefined && fromEnv !== '') {
    return fromEnv
  }
  return workspaceBinaryAbove(ownDir()) ?? 'sumu'
}
