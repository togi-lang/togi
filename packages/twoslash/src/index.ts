import type { TransformerTwoslashOptions, TwoslashShikiFunction, TwoslashShikiReturn, TwoslashTypesCache } from '@shikijs/twoslash'
import type { TwoslashFloatingVueRendererOptions } from '@shikijs/vitepress-twoslash'
import type { SumuBinaryOptions } from '@togi-lang/sumu'
import type { ShikiTransformer } from 'shiki'

import type { RawAnalysis } from './directives.ts'

import path from 'node:path'

import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'

import { createTransformerFactory } from '@shikijs/twoslash'
import { rendererFloatingVue } from '@shikijs/vitepress-twoslash'
import { resolveSumuBinary } from '@togi-lang/sumu'

import { assembleTwoslash, parseDirectives } from './directives.ts'

export { assembleTwoslash, parseDirectives } from './directives.ts'
export type {
  AssembledTwoslash,
  ParsedDirectives,
  RawAnalysis,
  RawDiagnostic,
  RawHover,
  TogiTwoslashNode,
  TwoslashErrorNode,
  TwoslashHoverNode,
  TwoslashQueryNode,
} from './directives.ts'

/** Package name. */
export const name = '@togi-lang/twoslash' as const

/** Options for {@link createTogiTwoslasher}. */
export interface TogiTwoslasherOptions extends SumuBinaryOptions {
  /** Timeout in milliseconds for each `sumu twoslash` invocation. */
  timeoutMs?: number
}

/** Options for {@link transformerTogiTwoslash}. */
export interface TransformerTogiTwoslashOptions extends TogiTwoslasherOptions, TransformerTwoslashOptions {
  /** Optional directory for content-addressed disk caching of Twoslash results. */
  cacheDir?: string
  /** Options forwarded to `rendererFloatingVue`. */
  floatingVue?: TwoslashFloatingVueRendererOptions
}

const normalizeLang = (lang?: string): 'tg' | 'tgx' =>
  lang === 'tgx' || lang === 'togi-x' ? 'tgx' : 'tg'

/**
 * Creates a synchronous Shiki-compatible Twoslash runner backed by
 * `sumu twoslash`.
 */
export const createTogiTwoslasher = (options: TogiTwoslasherOptions = {}): TwoslashShikiFunction => {
  const sumuBin = resolveSumuBinary(options)
  const timeout = options.timeoutMs ?? 15_000

  return (code, lang): TwoslashShikiReturn => {
    const parsed = parseDirectives(code)
    const targetLang = normalizeLang(lang)
    const stdout = execFileSync(sumuBin, ['twoslash', '--lang', targetLang], {
      encoding: 'utf8',
      input: parsed.analysisSource,
      maxBuffer: 16 * 1024 * 1024,
      timeout,
    })
    const analysis = JSON.parse(stdout) as RawAnalysis
    const assembled = assembleTwoslash(parsed, analysis)
    return {
      code: assembled.code,
      meta: {
        extension: targetLang,
      },
      nodes: assembled.nodes,
    }
  }
}

/**
 * Creates a content-addressed file-system cache for Shiki's Twoslash
 * transformer so warm VitePress builds skip spawning `sumu`.
 */
export const createFileSystemTwoslashCache = (dir: string): TwoslashTypesCache => ({
  init: () => {
    mkdirSync(dir, { recursive: true })
  },
  read: (code, lang) => {
    const hash = createHash('sha256').update(`${lang ?? 'togi'}\0${code}`).digest('hex')
    const file = path.join(dir, `${hash}.json`)
    if (!existsSync(file)) {
      return null
    }
    try {
      return JSON.parse(readFileSync(file, 'utf8')) as TwoslashShikiReturn
    }
    catch {
      return null
    }
  },
  write: (code, data, lang) => {
    mkdirSync(dir, { recursive: true })
    const hash = createHash('sha256').update(`${lang ?? 'togi'}\0${code}`).digest('hex')
    writeFileSync(path.join(dir, `${hash}.json`), JSON.stringify(data))
  },
})

/**
 * Creates a Shiki transformer for VitePress that adds interactive Twoslash
 * hover popups, `// ^?` type queries, and inline diagnostics to `togi` / `tg`
 * / `tgx` code blocks.
 */
export const transformerTogiTwoslash = (options: TransformerTogiTwoslashOptions = {}): ShikiTransformer => {
  const { cacheDir, floatingVue, sumuBin, timeoutMs, ...transformerOptions } = options
  const renderer = rendererFloatingVue({
    ...floatingVue,
  })
  const factory = createTransformerFactory(
    createTogiTwoslasher({ sumuBin, timeoutMs }),
    renderer,
  )
  return factory({
    explicitTrigger: true,
    langs: ['togi', 'tg', 'tgx', 'togi-x'],
    typesCache: cacheDir === undefined ? undefined : createFileSystemTwoslashCache(cacheDir),
    ...transformerOptions,
  })
}
