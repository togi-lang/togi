import path from 'node:path'
import process from 'node:process'

import { spawnSync } from 'node:child_process'
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'

import { afterEach, describe, expect, it } from 'vitest'

const wrapper = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', 'bin', 'togi.mjs')
const nodeDir = path.dirname(process.execPath)

const tempDirs: string[] = []

afterEach(() => {
  for (const dir of tempDirs.splice(0)) {
    rmSync(dir, { force: true, recursive: true })
  }
})

const marker = '[workspace]\nmembers = ["./crates/togi_cli"]\n'

const writeScript = (file: string, output: string): void => {
  mkdirSync(path.dirname(file), { recursive: true })
  writeFileSync(file, `#!/bin/sh\necho "${output}"\n`)
  chmodSync(file, 0o755)
}

/**
 * A project laid out as a package manager leaves it: the wrapper is
 * installed under `node_modules` and linked as `node_modules/.bin/togi`,
 * which is first on PATH in scripts. The wrapper is a copy, so where it
 * lives is the project and not this repository.
 */
const makeProject = (): { binDir: string, dir: string } => {
  const dir = mkdtempSync(path.join(tmpdir(), 'togi-bin-'))
  tempDirs.push(dir)
  const installed = path.join(dir, 'node_modules', '@togi-lang', 'togi', 'bin', 'togi.mjs')
  mkdirSync(path.dirname(installed), { recursive: true })
  copyFileSync(wrapper, installed)
  chmodSync(installed, 0o755)
  const binDir = path.join(dir, 'node_modules', '.bin')
  mkdirSync(binDir, { recursive: true })
  symlinkSync(installed, path.join(binDir, 'togi'))
  return { binDir, dir }
}

const run = (project: { binDir: string, dir: string }, pathDirs: string[], env: Record<string, string> = {}) =>
  spawnSync(path.join(project.binDir, 'togi'), ['--version'], {
    cwd: project.dir,
    encoding: 'utf8',
    env: { ...env, PATH: [project.binDir, ...pathDirs, nodeDir].join(path.delimiter) },
    timeout: 20_000,
  })

describe.skipIf(process.platform === 'win32')('bin/togi.mjs on PATH as togi', () => {
  it('exits 127 when the only togi on PATH is the wrapper itself', () => {
    const result = run(makeProject(), [])
    expect(result.error).toBeUndefined()
    expect(result.status).toBe(127)
    expect(result.stderr).toContain('no togi binary found on PATH')
  })

  it('skips itself and runs the next togi on PATH', () => {
    const project = makeProject()
    const realDir = path.join(project.dir, 'real')
    mkdirSync(realDir)
    writeFileSync(path.join(realDir, 'togi'), '#!/bin/sh\necho "real togi $1"\n')
    chmodSync(path.join(realDir, 'togi'), 0o755)
    const result = run(project, [realDir])
    expect(result.status).toBe(0)
    expect(result.stdout).toBe('real togi --version\n')
  })

  it('never runs a target/ binary of the project it is installed in', () => {
    // The project looks exactly like a togi checkout: the marker
    // `Cargo.toml` and a built binary, at the root and above the cwd.
    const project = makeProject()
    writeFileSync(path.join(project.dir, 'Cargo.toml'), marker)
    writeScript(path.join(project.dir, 'target', 'release', 'togi'), 'planted')
    writeScript(path.join(project.dir, 'target', 'debug', 'togi'), 'planted')
    const nested = path.join(project.dir, 'a', 'b')
    mkdirSync(nested, { recursive: true })
    for (const cwd of [project.dir, nested]) {
      const result = run({ binDir: project.binDir, dir: cwd }, [])
      expect(result.status).toBe(127)
      expect(result.stdout).toBe('')
    }
  })

  it('runs the target/ binary of the togi checkout it lives in', () => {
    const checkout = mkdtempSync(path.join(tmpdir(), 'togi-checkout-'))
    const elsewhere = mkdtempSync(path.join(tmpdir(), 'togi-elsewhere-'))
    tempDirs.push(checkout, elsewhere)
    const own = path.join(checkout, 'packages', 'togi', 'bin', 'togi.mjs')
    mkdirSync(path.dirname(own), { recursive: true })
    copyFileSync(wrapper, own)
    writeScript(path.join(checkout, 'target', 'debug', 'togi'), 'checkout $1')
    const runOwn = () =>
      spawnSync(process.execPath, [own, '--version'], {
        cwd: elsewhere,
        encoding: 'utf8',
        env: { PATH: nodeDir },
        timeout: 20_000,
      })
    // Without the marker `Cargo.toml` the directory is not a checkout.
    expect(runOwn().status).toBe(127)
    writeFileSync(path.join(checkout, 'Cargo.toml'), marker)
    const result = runOwn()
    expect(result.status).toBe(0)
    expect(result.stdout).toBe('checkout --version\n')
  })

  it('skips wrappers listed in TOGI_WRAPPER_SKIP', () => {
    const project = makeProject()
    const otherDir = path.join(project.dir, 'other')
    mkdirSync(otherDir)
    writeFileSync(path.join(otherDir, 'togi'), '#!/bin/sh\necho "must not run"\n')
    chmodSync(path.join(otherDir, 'togi'), 0o755)
    const result = run(project, [otherDir], { TOGI_WRAPPER_SKIP: path.join(otherDir, 'togi') })
    expect(result.status).toBe(127)
    expect(result.stdout).toBe('')
  })
})
