import path from 'node:path'
import process from 'node:process'

import { existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

import { describe, expect, it } from 'vitest'

import { assembleTwoslash, createTogiTwoslasher, parseDirectives } from '../src/index.ts'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..')
const binName = process.platform === 'win32' ? 'sumu.exe' : 'sumu'
const candidates = [
  process.env.SUMU_BIN,
  path.join(root, 'target', 'release', binName),
  path.join(root, 'target', 'debug', binName),
].filter((candidate): candidate is string => candidate !== undefined && candidate !== '')
const realBin = candidates.find(candidate => existsSync(candidate))

describe('parseDirectives & assembleTwoslash', () => {
  it('extracts // ^? queries and remaps offsets across // ---cut---', () => {
    const raw = [
      'fn helper(n: Int) -> Int = n + 1',
      '// ---cut---',
      'let value = helper(41)',
      '//  ^?',
    ].join('\n')

    const parsed = parseDirectives(raw)
    expect(parsed.analysisSource).toBe('fn helper(n: Int) -> Int = n + 1\nlet value = helper(41)')
    expect(parsed.cutBeforeLine).toBe(1)
    expect(parsed.queries).toEqual([{ character: 4, line: 1 }])

    const assembled = assembleTwoslash(parsed, {
      errors: [],
      hovers: [
        { character: 3, length: 6, line: 0, start: 3, target: 'helper', text: 'fn helper(n: Int) -> Int' },
        { character: 4, length: 5, line: 1, start: 37, target: 'value', text: 'let value: Int' },
      ],
    })

    expect(assembled.code).toBe('let value = helper(41)')
    expect(assembled.nodes).toEqual([
      { character: 4, length: 5, line: 0, start: 4, target: 'value', text: 'let value: Int', type: 'hover' },
      { character: 4, length: 5, line: 0, start: 4, target: 'value', text: 'let value: Int', type: 'query' },
    ])
  })

  it('throws on unexpected errors and accepts declared // @errors:', () => {
    const failing = parseDirectives('let x: Int = \'bad\'')
    const rawDiag = {
      character: 13,
      code: 'togi/type-mismatch',
      length: 5,
      level: 'error' as const,
      line: 0,
      start: 13,
      text: 'expected Int, found String',
    }
    expect(() => assembleTwoslash(failing, { errors: [rawDiag], hovers: [] })).toThrow('togi/type-mismatch')

    const expected = parseDirectives('// @errors: togi/type-mismatch\nlet x: Int = \'bad\'')
    const assembled = assembleTwoslash(expected, { errors: [rawDiag], hovers: [] })
    expect(assembled.nodes).toHaveLength(1)
    expect(assembled.nodes[0]).toMatchObject({
      code: 'togi/type-mismatch',
      type: 'error',
    })
  })
})

describe.skipIf(realBin === undefined)('createTogiTwoslasher (live sumu twoslash)', () => {
  it('resolves hover types and // ^? queries via sumu twoslash', () => {
    const twoslasher = createTogiTwoslasher({ sumuBin: realBin })
    const result = twoslasher([
      'fn double(n: Int) -> Int = n * 2',
      'let answer = double(21)',
      '//  ^?',
    ].join('\n'), 'togi')

    expect(result.code).toBe('fn double(n: Int) -> Int = n * 2\nlet answer = double(21)')
    expect(result.nodes.some(n => n.type === 'query' && n.target === 'answer' && n.text.includes('Int'))).toBe(true)
    expect(result.nodes.some(n => n.type === 'hover' && n.target === 'double' && n.text.includes('fn double'))).toBe(true)
  })

  it('renders declared compiler errors with // @errors:', () => {
    const twoslasher = createTogiTwoslasher({ sumuBin: realBin })
    const result = twoslasher([
      '// @errors: togi/type-mismatch',
      'let x: Int = \'nope\'',
    ].join('\n'), 'togi')

    expect(result.nodes.some(n => n.type === 'error' && n.code === 'togi/type-mismatch')).toBe(true)
  })
})
