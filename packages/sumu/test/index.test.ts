import path from 'node:path'

import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'

import { afterEach, describe, expect, it } from 'vitest'

import { name, resolveSumuBinary } from '../src'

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

  it('falls back to bare sumu on PATH', () => {
    const dir = makeWorkspace()
    const original = process.env.SUMU_BIN
    delete process.env.SUMU_BIN
    try {
      expect(resolveSumuBinary({ cwd: dir })).toBe('sumu')
    }
    finally {
      if (original !== undefined) {
        process.env.SUMU_BIN = original
      }
    }
  })

  it('finds a workspace binary walking up from cwd', () => {
    const dir = makeWorkspace('debug')
    const nested = path.join(dir, 'crates', 'sumu_cli')
    mkdirSync(nested, { recursive: true })
    expect(resolveSumuBinary({ cwd: nested, sumuBin: '' })).toBe(
      path.join(dir, 'target', 'debug', binaryName),
    )
  })

  it('ignores a target binary outside a togi workspace', () => {
    for (const cargoToml of ['', '[package]\nname = "unrelated"\n']) {
      const dir = makeWorkspace('debug', cargoToml)
      expect(resolveSumuBinary({ cwd: dir, sumuBin: '' })).toBe('sumu')
    }
  })

  it('prefers release over debug in a workspace', () => {
    const dir = makeWorkspace('debug')
    mkdirSync(path.join(dir, 'target', 'release'), { recursive: true })
    writeFileSync(path.join(dir, 'target', 'release', binaryName), '')
    expect(path.basename(path.dirname(resolveSumuBinary({ cwd: dir })))).toBe('release')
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
    expect(result.stdout).toContain('usage: sumu')
  })

  it('discovers the workspace binary from the repo root', () => {
    expect(resolveSumuBinary({ cwd: root, sumuBin: '' })).toBe(realBin)
  })
})
