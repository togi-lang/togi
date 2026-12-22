import path from 'node:path'

import { afterEach, describe, expect, it, vi } from 'vitest'

import { compileFile, invalidateNativeCache } from '../src'
import { resolveNativeAddonPath, workspaceAddonAbove } from '../src/native'
import { writeFakeTogi, writeTempProject } from './fake-togi'

const fakeBin = writeFakeTogi()
const project = writeTempProject({
  'main.tg': 'export fn main() -> Int = 42\n',
})
const mainPath = path.join(project, 'main.tg')

const stubAddon = `class Compiler {
  compileFile(filePath) {
    const stem = filePath.split('/').pop().replace(/\\.tgx?$/, '')
    return {
      code: 'export const nativeValue = ' + stem.length + ';\\n',
      dts: 'export declare const nativeValue: number;\\n',
      map: JSON.stringify({
        version: 3,
        sources: [stem + '.tg'],
        sourcesContent: ['export fn main() -> Int = 42\\n'],
        names: [],
        mappings: 'AAAA',
      }),
    }
  }
}
module.exports = { Compiler }
`

const writeStubAddon = (): string => {
  const dir = writeTempProject({ 'togi_napi_stub.js': stubAddon })
  return path.join(dir, 'togi_napi_stub.js')
}

afterEach(() => {
  vi.unstubAllEnvs()
  invalidateNativeCache()
})

describe('native addon hook', () => {
  it('compiles through a stub addon from TOGI_NAPI_PATH', () => {
    vi.stubEnv('TOGI_NAPI_PATH', writeStubAddon())
    const result = compileFile(mainPath)

    expect(result.code).toContain('nativeValue')
    expect(result.dts).toContain('nativeValue')
    expect(result.map.sources).toEqual([mainPath])
    expect(result.map.mappings).toBe('AAAA')
  })

  it('prefers the binary when togiBin is explicit, even with an addon', () => {
    vi.stubEnv('TOGI_NAPI_PATH', writeStubAddon())
    const result = compileFile(mainPath, { togiBin: fakeBin })

    expect(result.code).toContain('export const value')
    expect(result.code).not.toContain('nativeValue')
  })

  it('prefers the binary when TOGI_BIN is set, even with an addon', () => {
    vi.stubEnv('TOGI_NAPI_PATH', writeStubAddon())
    vi.stubEnv('TOGI_BIN', fakeBin)
    const result = compileFile(mainPath)

    expect(result.code).toContain('export const value')
    expect(result.code).not.toContain('nativeValue')
  })

  it('still compiles via the binary when the addon path is missing', () => {
    vi.stubEnv('TOGI_NAPI_PATH', path.join(project, 'missing.node'))
    const result = compileFile(mainPath, { togiBin: fakeBin })

    expect(result.code).toContain('export const value')
  })

  it('still compiles via the binary when no addon is configured', () => {
    vi.stubEnv('TOGI_NAPI_PATH', '')
    const result = compileFile(mainPath, { togiBin: fakeBin })
    expect(result.code).toContain('export const value')
  })

  it('resolves TOGI_NAPI_PATH ahead of workspace discovery', () => {
    const stub = writeStubAddon()
    vi.stubEnv('TOGI_NAPI_PATH', stub)
    expect(resolveNativeAddonPath()).toBe(stub)
  })

  it('finds the addon of the checkout holding a directory, and only there', () => {
    const plain = writeTempProject({ 'target/debug/togi_napi.node': '' })
    expect(workspaceAddonAbove(plain)).toBeUndefined()

    const workspace = writeTempProject({
      'Cargo.toml': '[workspace]\nmembers = ["./crates/togi_cli"]\n',
      'node_modules/@togi-lang/togi/dist/index.js': '',
      'packages/togi/src/index.ts': '',
      'target/debug/togi_napi.node': '',
    })
    expect(workspaceAddonAbove(path.join(workspace, 'packages', 'togi', 'src'))).toBe(
      path.join(workspace, 'target', 'debug', 'togi_napi.node'),
    )
    // An installed copy never looks at the project it is installed in.
    expect(
      workspaceAddonAbove(path.join(workspace, 'node_modules', '@togi-lang', 'togi', 'dist')),
    ).toBeUndefined()
  })
})
