import path from 'node:path'
import process from 'node:process'

import { existsSync, mkdirSync, writeFileSync } from 'node:fs'

import { afterEach, describe, expect, it, vi } from 'vitest'

import { compileFile, name, resolveTogiBinary, TogiCompileError } from '../src'
import { workspaceBinaryAbove } from '../src/binary'
import { writeFakeTogi, writeTempProject } from './fake-togi'

const binaryName = process.platform === 'win32' ? 'togi.exe' : 'togi'
const marker = '[workspace]\nmembers = ["./crates/togi_cli"]\n'
const fakeBin = writeFakeTogi()
const project = writeTempProject({
  'main.tg': 'export fn main() -> Int = 42\n',
  'view.tgx': 'export fn View() -> Int = 1\n',
})

afterEach(() => {
  vi.unstubAllEnvs()
})

describe('compileFile', () => {
  it('returns code, a parsed source map, and declarations', () => {
    const sourcePath = path.join(project, 'main.tg')
    const result = compileFile(sourcePath, { togiBin: fakeBin })

    expect(result.code).toContain('export const value')
    expect(result.code).not.toContain('sourceMappingURL=main.js.map')
    expect(result.dts).toContain('export declare const value: number;')
    expect(result.map.version).toBe(3)
    expect(result.map.sources).toEqual([sourcePath])
    expect(result.map.sourcesContent).toEqual(['export fn main() -> Int = 42\n'])
    expect(result.map.mappings).toBe('AAAA')
  })

  it('compiles .tgx files', () => {
    const result = compileFile(path.join(project, 'view.tgx'), { togiBin: fakeBin })
    expect(result.map.sources).toEqual([path.join(project, 'view.tgx')])
  })

  it('compiles .tgx with "jsx": "preserve" from .jsx output', () => {
    const jsxProject = writeTempProject({
      'tsconfig.json': '{ "compilerOptions": { "jsx": "preserve" } }\n',
      'view.tgx': 'export fn View() -> Int = 1\n',
    })
    const result = compileFile(path.join(jsxProject, 'view.tgx'), { togiBin: fakeBin })
    expect(result.extension).toBe('.jsx')
    expect(result.jsx).toBe(true)
    expect(result.code).toContain('export const value')
    expect(result.map.sources).toEqual([path.join(jsxProject, 'view.tgx')])
  })

  it('removes its temporary output directory', () => {
    const result = compileFile(path.join(project, 'main.tg'), { togiBin: fakeBin })
    const marker = /fake-out-dir:(\S+)/.exec(result.code)
    expect(marker).not.toBeNull()
    expect(existsSync(marker?.[1] ?? '')).toBe(false)
  })

  it('throws typed compiler diagnostics on failure', () => {
    vi.stubEnv('FAKE_TOGI_MODE', 'diagnostics')
    const sourcePath = path.join(project, 'main.tg')
    let caught: unknown
    try {
      compileFile(sourcePath, { togiBin: fakeBin })
    }
    catch (error) {
      caught = error
    }
    expect(caught).toBeInstanceOf(TogiCompileError)
    const error = caught as TogiCompileError
    expect(error.code).toBe('COMPILE_FAILED')
    expect(error.exitCode).toBe(1)
    expect(error.diagnostics).toContain('togi/unresolved-name')
    expect(error.message).toContain(sourcePath)
  })

  it('preserves exit code 2 usage failures', () => {
    vi.stubEnv('FAKE_TOGI_MODE', 'usage')
    let caught: unknown
    try {
      compileFile(path.join(project, 'main.tg'), { togiBin: fakeBin })
    }
    catch (error) {
      caught = error
    }
    expect(caught).toBeInstanceOf(TogiCompileError)
    expect((caught as TogiCompileError).exitCode).toBe(2)
  })

  it('reports a missing binary with discovery guidance', () => {
    const missing = path.join(project, 'no-such-togi')
    expect(() => compileFile(path.join(project, 'main.tg'), { togiBin: missing })).toThrow(
      TogiCompileError,
    )
    try {
      compileFile(path.join(project, 'main.tg'), { togiBin: missing })
    }
    catch (error) {
      expect((error as TogiCompileError).code).toBe('BINARY_NOT_FOUND')
      expect((error as TogiCompileError).message).toContain('TOGI_BIN')
    }
  })

  it('rejects non-togi extensions and missing sources', () => {
    const tsPath = path.join(project, 'plain.ts')
    writeFileSync(tsPath, 'export const x = 1\n')
    expect(() => compileFile(tsPath, { togiBin: fakeBin })).toThrow(
      expect.objectContaining({ code: 'INVALID_EXTENSION' }),
    )
    expect(() => compileFile(path.join(project, 'absent.tg'), { togiBin: fakeBin })).toThrow(
      expect.objectContaining({ code: 'SOURCE_NOT_FOUND' }),
    )
  })

  it('rejects a malformed source map', () => {
    vi.stubEnv('FAKE_TOGI_MODE', 'badmap')
    expect(() => compileFile(path.join(project, 'main.tg'), { togiBin: fakeBin })).toThrow(
      expect.objectContaining({ code: 'INVALID_OUTPUT' }),
    )
  })

  it('rejects missing compiler output', () => {
    vi.stubEnv('FAKE_TOGI_MODE', 'missing')
    expect(() => compileFile(path.join(project, 'main.tg'), { togiBin: fakeBin })).toThrow(
      expect.objectContaining({ code: 'INVALID_OUTPUT' }),
    )
  })
})

describe('resolveTogiBinary', () => {
  it('prefers an explicit option over TOGI_BIN', () => {
    vi.stubEnv('TOGI_BIN', '/env/togi')
    expect(resolveTogiBinary({ togiBin: '/opt/togi' })).toBe('/opt/togi')
    expect(resolveTogiBinary()).toBe('/env/togi')
  })

  it('ignores the working directory, even one that looks like a togi checkout', () => {
    vi.stubEnv('TOGI_BIN', '')
    const hostile = writeTempProject({ 'Cargo.toml': marker })
    for (const profile of ['debug', 'release']) {
      mkdirSync(path.join(hostile, 'target', profile), { recursive: true })
      writeFileSync(path.join(hostile, 'target', profile, binaryName), '')
    }
    const nested = path.join(hostile, 'packages', 'app')
    mkdirSync(nested, { recursive: true })
    for (const cwd of [hostile, nested]) {
      const resolved = resolveTogiBinary({ cwd })
      expect(resolved).toBe(resolveTogiBinary())
      expect(resolved.startsWith(hostile)).toBe(false)
    }
  })
})

describe('workspaceBinaryAbove', () => {
  const makeCheckout = (files: Record<string, string>, profiles: string[]): string => {
    const root = writeTempProject(files)
    for (const profile of profiles) {
      mkdirSync(path.join(root, 'target', profile), { recursive: true })
      writeFileSync(path.join(root, 'target', profile, binaryName), '')
    }
    return root
  }

  it('finds the target binary of the checkout holding a directory', () => {
    const root = makeCheckout({ 'Cargo.toml': marker }, ['debug'])
    const nested = path.join(root, 'packages', 'togi', 'src')
    mkdirSync(nested, { recursive: true })
    expect(workspaceBinaryAbove(nested)).toBe(path.join(root, 'target', 'debug', binaryName))

    mkdirSync(path.join(root, 'target', 'release'), { recursive: true })
    writeFileSync(path.join(root, 'target', 'release', binaryName), '')
    expect(workspaceBinaryAbove(nested)).toBe(path.join(root, 'target', 'release', binaryName))
  })

  it('ignores a target binary outside a togi workspace', () => {
    const projects: Record<string, string>[] = [{}, { 'Cargo.toml': '[package]\nname = "unrelated"\n' }]
    for (const files of projects) {
      const root = makeCheckout(files, ['debug'])
      expect(workspaceBinaryAbove(root)).toBeUndefined()
    }
  })

  it('never leaves node_modules: an installed copy does not see its host project', () => {
    const root = makeCheckout({ 'Cargo.toml': marker }, ['debug', 'release'])
    for (const installed of [
      path.join(root, 'node_modules', '@togi-lang', 'togi', 'dist'),
      path.join(root, 'node_modules', '.pnpm', '@togi-lang+togi@0.1.0', 'node_modules', '@togi-lang', 'togi', 'dist'),
      path.join(root, 'packages', 'app', 'node_modules', '@togi-lang', 'togi', 'dist'),
    ]) {
      mkdirSync(installed, { recursive: true })
      expect(workspaceBinaryAbove(installed)).toBeUndefined()
    }
  })
})

describe('@togi-lang/togi', () => {
  it('exports its package name', () => {
    expect(name).toBe('@togi-lang/togi')
  })
})
