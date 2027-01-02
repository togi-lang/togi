import type { CompileOptions, CompileResult } from '@togi-lang/togi'
import type { UnpluginInstance } from 'unplugin'

import path from 'node:path'

import { existsSync } from 'node:fs'

import { compileFile, isTogiPath, stripQuery } from '@togi-lang/togi'
import { createUnplugin } from 'unplugin'

/** Options for the plugin: the same options `compileFile` accepts. */
export interface TogiOptions extends CompileOptions {}

/** Resolves a relative specifier against its importer, or `null` when left to the bundler. */
const isRelativeSpecifier = (source: string): boolean =>
  source.startsWith('./') || source.startsWith('../') || source.startsWith('/')

const cleanId = (id: string): string => {
  const withoutPrefix = id.startsWith('\0') ? id.slice(1) : id
  const withoutFsPrefix = withoutPrefix.startsWith('/@fs/')
    ? withoutPrefix.slice('/@fs'.length)
    : withoutPrefix
  return stripQuery(withoutFsPrefix)
}

const resolveTogiSpecifier = (cleanSource: string, importer?: string): null | string => {
  if (path.isAbsolute(cleanSource)) {
    return existsSync(cleanSource) ? cleanSource : null
  }
  if (importer === undefined || importer === '') {
    return null
  }
  return path.resolve(path.dirname(cleanId(importer)), cleanSource)
}

// `togi build` rewrites `.tg` specifiers to `.js` (or `.jsx` when
// JSX is preserved); map the emitted specifier back to the `.tg`
// source whenever it exists on disk, so a stale emitted `.js`
// beside it never shadows the source. With no `.tg` sibling, leave
// the `.js` to the bundler.
const emittedExtension = (cleanSource: string): '.js' | '.jsx' | undefined =>
  cleanSource.endsWith('.jsx') ? '.jsx' : cleanSource.endsWith('.js') ? '.js' : undefined

const resolveEmittedJsSpecifier = (cleanSource: string, importer: string): null | string => {
  const emitted = emittedExtension(cleanSource)
  if (emitted === undefined) {
    return null
  }
  const jsPath = path.resolve(path.dirname(cleanId(importer)), cleanSource)
  for (const extension of ['.tg', '.tgx']) {
    const candidate = `${jsPath.slice(0, -emitted.length)}${extension}`
    if (existsSync(candidate)) {
      return candidate
    }
  }
  return null
}

const resolveSpecifier = (source: string, importer?: string): null | string => {
  const cleanSource = cleanId(source)
  if (!isRelativeSpecifier(cleanSource)) {
    return null
  }
  if (isTogiPath(cleanSource)) {
    return resolveTogiSpecifier(cleanSource, importer)
  }
  if (emittedExtension(cleanSource) !== undefined && importer !== undefined && importer !== '') {
    return resolveEmittedJsSpecifier(cleanSource, importer)
  }
  return null
}

/**
 * The universal togi plugin, created with `createUnplugin` from the
 * `unplugin` package (github.com/unjs/unplugin). Framework accessors
 * adapt the single factory to each bundler: `togi.vite()`,
 * `togi.rollup()`, `togi.rolldown()`, `togi.esbuild()`,
 * `togi.webpack()`, and so on. The shared hooks resolve relative
 * `.tg` / `.tgx` specifiers — and the `.js` specifiers `togi build`
 * emits for them — and compile each module with `compileFile` from
 * `@togi-lang/togi`, returning JavaScript with a source map pointing
 * back at the `.tg` source. An emitted `.js` specifier maps back to
 * its `.tg` source whenever the source exists, so a stale emitted
 * file beside it cannot shadow it.
 *
 * Framework-specific handling is declared where unplugin prescribes
 * it: HMR invalidation under the `vite` override, and the esbuild
 * resolve/load filters and loader under the `esbuild` override.
 */
export const togi: UnpluginInstance<TogiOptions | undefined, false> = createUnplugin<TogiOptions | undefined, false>(
  (rawOptions, meta) => {
    const options: TogiOptions = rawOptions ?? {}
    // Preserved-JSX compiles must go through a `jsx` loader rather
    // than `js`; remember each compile so the esbuild loader choice
    // below can follow the compiler's own decision. Only the esbuild
    // adapter asks for a loader, so only it needs the stash.
    const trackCompiles = meta.framework === 'esbuild'
    const compiled = new Map<string, CompileResult>()
    return {
      enforce: 'pre',
      esbuild: {
        loader: (_code, id) => {
          const result = compiled.get(cleanId(id))
          compiled.delete(cleanId(id))
          return result?.extension === '.jsx' || result?.jsx ? 'jsx' : 'js'
        },
        onLoadFilter: /\.tgx?$/,
        onResolveFilter: /\.(?:tgx?|jsx?)$/,
      },
      load: (id) => {
        const filePath = cleanId(id)
        if (!isTogiPath(filePath)) {
          return null
        }
        const result = compileFile(filePath, options)
        if (trackCompiles) {
          compiled.set(filePath, result)
        }
        const { code, map } = result
        return { code, map }
      },
      name: 'togi',
      resolveId: (source, importer) => resolveSpecifier(source, importer),
      vite: {
        handleHotUpdate: (context) => {
          if (!isTogiPath(context.file)) {
            return undefined
          }
          const affected = new Set<unknown>(context.modules)
          const byFile = context.server?.moduleGraph?.getModulesByFile(context.file)
          if (byFile) {
            for (const mod of byFile) {
              affected.add(mod)
            }
          }
          for (const mod of affected) {
            context.server?.moduleGraph?.invalidateModule(mod as never)
          }
          // No self-accepting boundary exists in compiled output, so Vite's
          // default propagation performs a full reload with fresh modules.
          return undefined
        },
      },
    }
  },
)

/** The default export is the {@link togi} unplugin instance. */
export default togi
