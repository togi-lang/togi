import path from 'node:path'
import process from 'node:process'

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'

import { resolveSumuBinary } from '@togi-lang/sumu'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { resolveServerCommand, resolveSumuPath, shellQuote } from '../src/serverOptions'

const binaryName = process.platform === 'win32' ? 'sumu.exe' : 'sumu'

const tempDirs: string[] = []

afterEach(() => {
  vi.unstubAllEnvs()
  for (const dir of tempDirs.splice(0)) {
    rmSync(dir, { force: true, recursive: true })
  }
})

const makeWorkspace = (): string => {
  const dir = mkdtempSync(path.join(tmpdir(), 'togi-vscode-test-'))
  tempDirs.push(dir)
  writeFileSync(path.join(dir, 'Cargo.toml'), '[workspace]\nmembers = ["crates/togi_cli"]\n')
  const target = path.join(dir, 'target', 'debug')
  mkdirSync(target, { recursive: true })
  writeFileSync(path.join(target, binaryName), '')
  return dir
}

describe('resolveSumuPath', () => {
  it('prefers the configured path over discovery', () => {
    vi.stubEnv('SUMU_BIN', '/env/sumu')
    expect(resolveSumuPath({ configuredPath: '/opt/sumu' })).toBe('/opt/sumu')
  })

  it('trims a blank configured path and falls back to $SUMU_BIN', () => {
    vi.stubEnv('SUMU_BIN', '/env/sumu')
    expect(resolveSumuPath({ configuredPath: '  ' })).toBe('/env/sumu')
  })

  it('never picks a binary out of the opened folder', () => {
    // The folder looks exactly like a togi checkout with a built sumu.
    vi.stubEnv('SUMU_BIN', '')
    const dir = makeWorkspace()
    vi.spyOn(process, 'cwd').mockReturnValue(dir)
    const resolved = resolveSumuPath()
    vi.restoreAllMocks()
    expect(resolved).toBe(resolveSumuBinary())
    expect(resolved.startsWith(dir)).toBe(false)
  })
})

describe('resolveServerCommand', () => {
  it('runs sumu lsp', () => {
    expect(resolveServerCommand({ configuredPath: '/opt/sumu' })).toEqual({
      args: ['lsp'],
      command: '/opt/sumu',
    })
  })
})

describe('shellQuote', () => {
  it('leaves plain paths alone', () => {
    expect(shellQuote('/opt/sumu')).toBe('/opt/sumu')
  })

  it('single-quotes paths with spaces or quotes', () => {
    expect(shellQuote('/opt/my tools/sumu')).toBe('\'/opt/my tools/sumu\'')
    expect(shellQuote('/opt/it\'s/sumu')).toBe('\'/opt/it\'\\\'\'s/sumu\'')
  })
})
