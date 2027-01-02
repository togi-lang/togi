export interface ParsedDirectives {
  /** Source with Twoslash comment directives stripped (ready for `sumu twoslash`). */
  analysisSource: string
  /** Optional 0-based line index where visible output stops (exclusive). */
  cutAfterLine: number | undefined
  /** Optional 0-based line index where visible output starts (inclusive). */
  cutBeforeLine: number | undefined
  /** Expected error codes declared via `// @errors: ...`. */
  expectedErrors: string[]
  /** Whether `// @noErrors` was declared. */
  noErrors: boolean
  /** Query markers (`// ^?`) mapped to 0-based `(line, character)` in `analysisSource`. */
  queries: Array<{ character: number, line: number }>
}

export interface RawAnalysis {
  errors: RawDiagnostic[]
  hovers: RawHover[]
}

export interface RawDiagnostic {
  character: number
  code: string
  length: number
  level: 'error' | 'message' | 'warning'
  line: number
  start: number
  text: string
}

export interface RawHover {
  character: number
  length: number
  line: number
  start: number
  target: string
  text: string
}

const QUERY_RE = /^\s*\/\/\s*\^\?\s*$/
const CUT_BEFORE_RE = /^\s*\/\/\s*---cut---\s*$/
const CUT_AFTER_RE = /^\s*\/\/\s*---cut-after---\s*$/
const NO_ERRORS_RE = /^\s*\/\/\s*@noErrors\b/

const parseErrorsDirective = (line: string): string[] | undefined => {
  const trimmed = line.trim()
  if (!trimmed.startsWith('//')) {
    return undefined
  }
  const body = trimmed.slice(2).trimStart()
  if (!body.startsWith('@errors:')) {
    return undefined
  }
  return body.slice('@errors:'.length).trim().split(/[\s,]+/).filter(Boolean)
}

/**
 * Parses Twoslash directives from a `.tg` / `.tgx` code block and returns the
 * cleaned source for `sumu twoslash` along with query and cut positions.
 */
export const parseDirectives = (raw: string): ParsedDirectives => {
  const normalized = raw.replaceAll('\r\n', '\n')
  const rawLines = normalized.split('\n')
  const keptLines: string[] = []
  const queries: Array<{ character: number, line: number }> = []
  const expectedErrors: string[] = []
  let noErrors = false
  let cutBeforeLine: number | undefined
  let cutAfterLine: number | undefined

  for (const line of rawLines) {
    if (CUT_BEFORE_RE.test(line)) {
      cutBeforeLine = keptLines.length
      continue
    }
    if (CUT_AFTER_RE.test(line)) {
      cutAfterLine ??= keptLines.length
      continue
    }
    if (NO_ERRORS_RE.test(line)) {
      noErrors = true
      continue
    }
    const declaredErrors = parseErrorsDirective(line)
    if (declaredErrors !== undefined) {
      expectedErrors.push(...declaredErrors)
      continue
    }
    if (QUERY_RE.test(line)) {
      const caretCol = line.indexOf('^')
      if (keptLines.length > 0 && caretCol >= 0) {
        queries.push({ character: caretCol, line: keptLines.length - 1 })
      }
      continue
    }
    keptLines.push(line)
  }

  return {
    analysisSource: keptLines.join('\n'),
    cutAfterLine,
    cutBeforeLine,
    expectedErrors,
    noErrors,
    queries,
  }
}

export interface AssembledTwoslash {
  code: string
  nodes: TogiTwoslashNode[]
}

export type TogiTwoslashNode = TwoslashErrorNode | TwoslashHoverNode | TwoslashQueryNode

export interface TwoslashErrorNode {
  character: number
  code: string
  id: string
  length: number
  level: 'error' | 'message' | 'warning'
  line: number
  start: number
  text: string
  type: 'error'
}

export interface TwoslashHoverNode {
  character: number
  length: number
  line: number
  start: number
  target: string
  text: string
  type: 'hover'
}

export interface TwoslashQueryNode {
  character: number
  length: number
  line: number
  start: number
  target: string
  text: string
  type: 'query'
}

const lineStartsOf = (lines: string[]): number[] => {
  const starts: number[] = []
  let offset = 0
  for (const line of lines) {
    starts.push(offset)
    offset += line.length + 1
  }
  return starts
}

const validateDiagnostics = (parsed: ParsedDirectives, diagnostics: RawDiagnostic[]): void => {
  if (parsed.noErrors) {
    return
  }
  const errorDiagnostics = diagnostics.filter(d => d.level === 'error')
  if (parsed.expectedErrors.length === 0 && errorDiagnostics.length > 0) {
    const summary = errorDiagnostics
      .map(d => `${d.code} (line ${d.line + 1}:${d.character + 1}): ${d.text}`)
      .join('\n')
    throw new Error(`togi twoslash snippet failed type-checking:\n${summary}`)
  }
  if (parsed.expectedErrors.length > 0) {
    const actualCodes = new Set(errorDiagnostics.map(d => d.code))
    const missing = parsed.expectedErrors.filter(code => !actualCodes.has(code))
    if (missing.length > 0) {
      throw new Error(
        `togi twoslash expected error(s) [${missing.join(', ')}] but got [${[...actualCodes].join(', ')}]`,
      )
    }
  }
}

interface VisibleWindow {
  cutEndOffset: number
  cutStartOffset: number
  endLine: number
  startLine: number
}

const inWindow = (window: VisibleWindow, line: number, start: number): boolean =>
  line >= window.startLine
  && line < window.endLine
  && start >= window.cutStartOffset
  && start <= window.cutEndOffset

const collectErrorNodes = (
  parsed: ParsedDirectives,
  diagnostics: RawDiagnostic[],
  window: VisibleWindow,
): TwoslashErrorNode[] => {
  if (parsed.noErrors) {
    return []
  }
  const expectedSet = new Set(parsed.expectedErrors)
  const out: TwoslashErrorNode[] = []
  for (let i = 0; i < diagnostics.length; i++) {
    const diag = diagnostics[i]
    if (!inWindow(window, diag.line, diag.start)) {
      continue
    }
    if (diag.level !== 'error' && !expectedSet.has(diag.code)) {
      continue
    }
    out.push({
      character: diag.character,
      code: diag.code,
      id: `err-${diag.code}-${i}`,
      length: diag.length,
      level: diag.level,
      line: diag.line - window.startLine,
      start: diag.start - window.cutStartOffset,
      text: `${diag.code}: ${diag.text}`,
      type: 'error',
    })
  }
  return out
}

/**
 * Combines `parseDirectives` output with `sumu twoslash` analysis into the
 * visible code and remapped Twoslash nodes.
 */
export const assembleTwoslash = (
  parsed: ParsedDirectives,
  analysis: RawAnalysis,
): AssembledTwoslash => {
  validateDiagnostics(parsed, analysis.errors)

  const allLines = parsed.analysisSource.split('\n')
  const startLine = parsed.cutBeforeLine ?? 0
  const endLine = parsed.cutAfterLine ?? allLines.length
  const visibleCode = allLines.slice(startLine, endLine).join('\n')

  const starts = lineStartsOf(allLines)
  const cutStartOffset = startLine < starts.length ? starts[startLine] : parsed.analysisSource.length
  const cutEndOffset = endLine < starts.length
    ? Math.max(cutStartOffset, starts[endLine] - 1)
    : parsed.analysisSource.length
  const window: VisibleWindow = { cutEndOffset, cutStartOffset, endLine, startLine }

  const nodes: TogiTwoslashNode[] = []

  for (const hover of analysis.hovers) {
    if (!inWindow(window, hover.line, hover.start)) {
      continue
    }
    nodes.push({
      character: hover.character,
      length: hover.length,
      line: hover.line - startLine,
      start: hover.start - cutStartOffset,
      target: hover.target,
      text: hover.text,
      type: 'hover',
    })
  }

  for (const query of parsed.queries) {
    if (query.line < startLine || query.line >= endLine) {
      continue
    }
    const matched = analysis.hovers.find(
      h => h.line === query.line && query.character >= h.character && query.character < h.character + Math.max(h.length, 1),
    )
    if (matched !== undefined) {
      nodes.push({
        character: matched.character,
        length: matched.length,
        line: matched.line - startLine,
        start: matched.start - cutStartOffset,
        target: matched.target,
        text: matched.text,
        type: 'query',
      })
    }
  }

  nodes.push(...collectErrorNodes(parsed, analysis.errors, window))

  return { code: visibleCode, nodes }
}
