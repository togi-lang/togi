import path from 'node:path'

import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'

import { afterEach, describe, expect, it, vi } from 'vitest'

import { name, resolveSumuBinary, workspaceBinaryAbove } from '../src'

const packageDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const root = path.resolve(packageDir, '../..')
const binaryName = process.platform === 'win32' ? 'sumu.exe' : 'sumu'
const candidates = ['release', 'debug'].map(profile =>
  path.join(root, 'target', profile, binaryName),
)
const fromEnv = process.env.SUMU_BIN
const realBin = (fromEnv !== undefined && fromEnv !== '' && existsSync(fromEnv))
  ? fromEnv
  : candidates.find(candidate => existsSync(candidate))

const tempDirs: string[] = []

const makeWorkspace = (profile?: 'debug' | 'release', cargoToml = '[workspace]\nmembers = ["./crates/togi_cli"]\n'): string => {
  const dir = mkdtempSync(path.join(tmpdir(), 'sumu-resolve-'))
  tempDirs.push(dir)
  if (cargoToml !== '') {
    writeFileSync(path.join(dir, 'Cargo.toml'), cargoToml)
  }
  if (profile !== undefined) {
    const binDir = path.join(dir, 'target', profile)
    mkdirSync(binDir, { recursive: true })
    writeFileSync(path.join(binDir, binaryName), '')
  }
  return dir
}

afterEach(() => {
  vi.unstubAllEnvs()
  for (const dir of tempDirs.splice(0)) {
    rmSync(dir, { force: true, recursive: true })
  }
})

describe('sumu', () => {
  it('exports its package name', () => {
    expect(name).toBe('@togi-lang/sumu')
  })

  it('prefers an explicit sumuBin option', () => {
    expect(resolveSumuBinary({ sumuBin: '/opt/sumu/sumu' })).toBe('/opt/sumu/sumu')
  })

  it('prefers $SUMU_BIN over discovery', () => {
    vi.stubEnv('SUMU_BIN', '/env/sumu')
    expect(resolveSumuBinary()).toBe('/env/sumu')
    expect(resolveSumuBinary({ sumuBin: '' })).toBe('/env/sumu')
  })
})

describe('workspaceBinaryAbove', () => {
  it('finds the target binary of the checkout holding a directory', () => {
    const dir = makeWorkspace('debug')
    const nested = path.join(dir, 'packages', 'sumu', 'src')
    mkdirSync(nested, { recursive: true })
    expect(workspaceBinaryAbove(nested)).toBe(path.join(dir, 'target', 'debug', binaryName))
  })

  it('finds nothing without a built binary', () => {
    expect(workspaceBinaryAbove(makeWorkspace())).toBeUndefined()
  })

  it('ignores a target binary outside a togi workspace', () => {
    for (const cargoToml of ['', '[package]\nname = "unrelated"\n']) {
      expect(workspaceBinaryAbove(makeWorkspace('debug', cargoToml))).toBeUndefined()
    }
  })

  it('prefers release over debug in a workspace', () => {
    const dir = makeWorkspace('debug')
    mkdirSync(path.join(dir, 'target', 'release'), { recursive: true })
    writeFileSync(path.join(dir, 'target', 'release', binaryName), '')
    expect(path.basename(path.dirname(workspaceBinaryAbove(dir) ?? ''))).toBe('release')
  })

  it('never leaves node_modules: an installed copy does not see its host project', () => {
    const dir = makeWorkspace('release')
    for (const installed of [
      path.join(dir, 'node_modules', '@togi-lang', 'sumu', 'dist'),
      path.join(dir, 'packages', 'app', 'node_modules', '@togi-lang', 'sumu', 'dist'),
    ]) {
      mkdirSync(installed, { recursive: true })
      expect(workspaceBinaryAbove(installed)).toBeUndefined()
    }
  })
})

describe.skipIf(realBin === undefined)('bin/sumu.mjs', () => {
  it('runs the sumu binary with --help', () => {
    const bin = path.join(packageDir, 'bin', 'sumu.mjs')
    const result = spawnSync(process.execPath, [bin, '--help'], {
      cwd: root,
      encoding: 'utf8',
    })
    expect(result.error).toBeUndefined()
    expect(result.status).toBe(0)
    expect(result.stdout).toContain('Usage: sumu')
  })

  it('discovers the binary of the checkout this package lives in', () => {
    expect(resolveSumuBinary({ sumuBin: '' })).toBe(realBin)
  })
})
