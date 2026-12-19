import type { CompileOptions } from './binary'
import type { CompileResult } from './compile'

import path from 'node:path'
import process from 'node:process'

import { existsSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'

import { isTogiWorkspace, TogiCompileError } from './binary'
import { compileFileViaBinary, parseSourceMap, prepareSource, stripSourceMappingUrl } from './compile'

/** The shape of the optional `togi_napi` addon module. */
interface NativeBinding {
  Compiler: new () => NativeCompiler
}

/** The raw output of the native `Compiler.compileFile` binding. */
interface NativeCompileOutput {
  code: string
  dts?: string
  extension?: string
  jsx?: boolean
  jsx_preserved?: boolean
  jsxPreserved?: boolean
  map: string
}

/** One long-lived native compiler, kept alive across compiles. */
interface NativeCompiler {
  compileFile: (filePath: string) => unknown
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value)

const isNativeBinding = (value: unknown): value is NativeBinding =>
  isRecord(value) && typeof value.Compiler === 'function'

const moduleDir = path.dirname(fileURLToPath(import.meta.url))
const packageDir = path.basename(moduleDir) === 'src' || path.basename(moduleDir) === 'dist'
  ? path.dirname(moduleDir)
  : moduleDir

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

const firstExisting = (candidates: string[]): string | undefined =>
  candidates.find(candidate => existsSync(candidate))

const workspaceAddonIn = (dir: string): string | undefined =>
  isTogiWorkspace(dir)
    ? firstExisting(['release', 'debug'].map(profile =>
        path.join(dir, 'target', profile, 'togi_napi.node'),
      ))
    : undefined

const workspaceAddonFrom = (starts: string[]): string | undefined => {
  const seen = new Set<string>()
  for (const start of starts) {
    for (const dir of ancestorsOf(start)) {
      if (seen.has(dir)) {
        continue
      }
      seen.add(dir)
      const found = workspaceAddonIn(dir)
      if (found !== undefined) {
        return found
      }
    }
  }
  return undefined
}

/**
 * Finds the optional `togi_napi` addon: `$TOGI_NAPI_PATH` when set, else
 * `togi_napi.node` beside this package, else a togi workspace's
 * `target/{release,debug}/togi_napi.node` walking up from the working
 * directory, `options.fromDir`, and this package.
 */
export const resolveNativeAddonPath = (
  options: CompileOptions & { fromDir?: string } = {},
): string | undefined => {
  const fromEnv = process.env.TOGI_NAPI_PATH
  if (fromEnv !== undefined && fromEnv !== '') {
    return path.resolve(fromEnv)
  }
  const besidePackage = firstExisting([
    path.join(packageDir, 'togi_napi.node'),
    path.join(moduleDir, 'togi_napi.node'),
  ])
  if (besidePackage !== undefined) {
    return besidePackage
  }
  const starts = [options.cwd ?? process.cwd(), options.fromDir, packageDir].filter(
    (dir): dir is string => dir !== undefined && dir !== '',
  )
  return workspaceAddonFrom(starts)
}

const cache: { current: undefined | { addonPath: string, compiler: NativeCompiler } } = {
  current: undefined,
}

/** Drops the cached native compiler so the next compile reloads the addon. */
export const invalidateNativeCache = (): void => {
  cache.current = undefined
}

const loadNativeCompiler = (addonPath: string): NativeCompiler => {
  if (cache.current?.addonPath === addonPath) {
    return cache.current.compiler
  }
  const binding: unknown = createRequire(import.meta.url)(addonPath)
  if (!isNativeBinding(binding)) {
    throw new TogiCompileError(`togi native addon ${addonPath} does not export a Compiler`, {
      code: 'INVALID_OUTPUT',
    })
  }
  const compiler = new binding.Compiler()
  if (typeof compiler.compileFile !== 'function') {
    throw new TogiCompileError(`togi native addon ${addonPath} Compiler has no compileFile`, {
      code: 'INVALID_OUTPUT',
    })
  }
  cache.current = { addonPath, compiler }
  return compiler
}

const parseNativeOutput = (value: unknown, addonPath: string): NativeCompileOutput => {
  if (!isRecord(value) || typeof value.code !== 'string' || typeof value.map !== 'string') {
    throw new TogiCompileError(`togi native addon ${addonPath} returned invalid output`, {
      code: 'INVALID_OUTPUT',
    })
  }
  const jsxFlag
    = typeof value.jsxPreserved === 'boolean'
      ? value.jsxPreserved
      : typeof value.jsx_preserved === 'boolean'
        ? value.jsx_preserved
        : typeof value.jsx === 'boolean'
          ? value.jsx
          : undefined
  return {
    code: value.code,
    dts: typeof value.dts === 'string' ? value.dts : undefined,
    map: value.map,
    ...(jsxFlag === undefined ? {} : { jsx: jsxFlag, jsxPreserved: jsxFlag }),
    ...(typeof value.extension === 'string' ? { extension: value.extension } : {}),
  }
}

const wantsBinary = (options: CompileOptions): boolean =>
  (options.togiBin !== undefined && options.togiBin !== '')
  || (process.env.TOGI_BIN !== undefined && process.env.TOGI_BIN !== '')

const compileViaNative = (
  filePath: string,
  options: CompileOptions,
): CompileResult | undefined => {
  if (wantsBinary(options)) {
    return undefined
  }
  const { sourcePath, sourceText } = prepareSource(filePath)
  const addonPath = resolveNativeAddonPath({ ...options, fromDir: path.dirname(sourcePath) })
  if (addonPath === undefined) {
    return undefined
  }
  let compiler: NativeCompiler
  try {
    compiler = loadNativeCompiler(addonPath)
  }
  catch {
    // A missing or unloadable addon is transparent: use the binary path.
    return undefined
  }
  let raw: unknown
  try {
    raw = compiler.compileFile(sourcePath)
  }
  catch (cause) {
    if (cause instanceof TogiCompileError) {
      throw cause
    }
    const message = cause instanceof Error ? cause.message : String(cause)
    throw new TogiCompileError(`togi failed to compile ${sourcePath}:\n${message}`, {
      cause,
      code: 'COMPILE_FAILED',
      diagnostics: message,
    })
  }
  const out = parseNativeOutput(raw, addonPath)
  const jsx
    = out.jsxPreserved ?? out.jsx_preserved ?? out.jsx ?? out.extension === '.jsx'
  const extension: '.js' | '.jsx' = jsx || out.extension === '.jsx' ? '.jsx' : '.js'
  return {
    code: stripSourceMappingUrl(out.code),
    dts: out.dts ?? '',
    extension,
    jsx: extension === '.jsx',
    map: parseSourceMap(out.map, sourcePath, sourceText),
  }
}

/**
 * Compiles one `.tg` / `.tgx` file through the optional `togi_napi`
 * native addon when one is present, falling back to the `togi` binary
 * whenever `options.togiBin` or `$TOGI_BIN` is set, or no addon exists.
 *
 * @throws {TogiCompileError} with compiler diagnostics on failure.
 */
export const compileFile = (filePath: string, options: CompileOptions = {}): CompileResult =>
  compileViaNative(filePath, options) ?? compileFileViaBinary(filePath, options)
