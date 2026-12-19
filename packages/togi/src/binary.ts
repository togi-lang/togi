import path from 'node:path'
import process from 'node:process'

import { existsSync, readFileSync } from 'node:fs'

/** Name of the togi CLI package. */
export const name = '@togi-lang/togi' as const

/** Options shared by {@link compileFile} and the bundler plugins. */
export interface CompileOptions {
  /** Directory the compiler process runs in. Defaults to `process.cwd()`. */
  cwd?: string
  /** Path to the `togi` binary. Overrides `TOGI_BIN` and workspace discovery. */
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
 * Finds the `togi` binary: `options.togiBin`, then `$TOGI_BIN`, then a
 * togi workspace's `target/release/togi` or `target/debug/togi` (see
 * {@link isTogiWorkspace}) walking up from
 * `options.cwd` (default `process.cwd()`) and `options.fromDir`, and
 * finally bare `togi` for lookup on `PATH`.
 */
export const resolveTogiBinary = (options: CompileOptions & { fromDir?: string } = {}): string => {
  if (options.togiBin !== undefined && options.togiBin !== '') {
    return options.togiBin
  }
  const fromEnv = process.env.TOGI_BIN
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
  return 'togi'
}
