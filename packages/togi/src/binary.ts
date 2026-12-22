import path from 'node:path'
import process from 'node:process'

import { existsSync, readFileSync, realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

/** Name of the togi CLI package. */
export const name = '@togi-lang/togi' as const

/** Options shared by {@link compileFile} and the bundler plugins. */
export interface CompileOptions {
  /** Directory the compiler process runs in. Defaults to `process.cwd()`. */
  cwd?: string
  /** Path to the `togi` binary. Overrides `TOGI_BIN` and checkout discovery. */
  togiBin?: string
}

/** Why a compile failed. */
export type TogiErrorCode
  = | 'BINARY_NOT_FOUND'
    | 'COMPILE_FAILED'
    | 'INVALID_EXTENSION'
    | 'INVALID_OUTPUT'
    | 'SOURCE_NOT_FOUND'

/** A typed failure from invoking the `togi` binary. */
export class TogiCompileError extends Error {
  readonly code: TogiErrorCode
  readonly diagnostics?: string
  readonly exitCode?: number

  constructor(
    message: string,
    options: {
      cause?: unknown
      code: TogiErrorCode
      diagnostics?: string
      exitCode?: number
    },
  ) {
    super(message, options.cause === undefined ? undefined : { cause: options.cause })
    this.name = 'TogiCompileError'
    this.code = options.code
    this.exitCode = options.exitCode
    this.diagnostics = options.diagnostics
  }
}

const binaryFileName = (): string =>
  process.platform === 'win32' ? 'togi.exe' : 'togi'

export const isMissingBinaryError = (error: Error): boolean =>
  'code' in error && (error as { code?: unknown }).code === 'ENOENT'

/**
 * The directories from `start` upward that can belong to the same
 * checkout as `start`. The walk stops below the first `node_modules`,
 * so an installed copy never looks at the project it is installed in.
 */
export const checkoutAncestorsOf = (start: string): string[] => {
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
export const isTogiWorkspace = (dir: string): boolean => {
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
 * The `target/release/togi` or `target/debug/togi` of the togi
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
 * Finds the `togi` binary: `options.togiBin`, then `$TOGI_BIN`, then
 * the `target/release/togi` or `target/debug/togi` of the togi
 * checkout this package is part of, and finally bare `togi` for lookup
 * on `PATH`.
 *
 * The checkout is found from this module's own location, never from the
 * working directory or the file being compiled: those are data, and a
 * project that ships its own `Cargo.toml` and `target/` must not get to
 * choose the binary. Only a copy of this package that itself lives in a
 * togi checkout (`packages/togi` during development) finds one.
 */
export const resolveTogiBinary = (options: CompileOptions = {}): string => {
  if (options.togiBin !== undefined && options.togiBin !== '') {
    return options.togiBin
  }
  const fromEnv = process.env.TOGI_BIN
  if (fromEnv !== undefined && fromEnv !== '') {
    return fromEnv
  }
  return workspaceBinaryAbove(ownDir()) ?? 'togi'
}
