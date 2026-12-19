import path from 'node:path'
import process from 'node:process'

import { spawnSync } from 'node:child_process'
import { chmodSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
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

/**
 * A project laid out as a package manager leaves it: the wrapper is
 * linked as `node_modules/.bin/togi`, which is first on PATH in scripts.
 */
const makeProject = (): { binDir: string, dir: string } => {
  const dir = mkdtempSync(path.join(tmpdir(), 'togi-bin-'))
  tempDirs.push(dir)
  const binDir = path.join(dir, 'node_modules', '.bin')
  mkdirSync(binDir, { recursive: true })
  symlinkSync(wrapper, path.join(binDir, 'togi'))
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

  it('does not run a target/ binary found above the cwd outside a togi workspace', () => {
    const project = makeProject()
    const planted = path.join(project.dir, 'target', 'debug')
    mkdirSync(planted, { recursive: true })
    writeFileSync(path.join(planted, 'togi'), '#!/bin/sh\necho "planted"\n')
    chmodSync(path.join(planted, 'togi'), 0o755)
    const nested = path.join(project.dir, 'a', 'b')
    mkdirSync(nested, { recursive: true })
    const result = run({ binDir: project.binDir, dir: nested }, [])
    expect(result.status).toBe(127)
    expect(result.stdout).toBe('')

    writeFileSync(path.join(project.dir, 'Cargo.toml'), '[workspace]\nmembers = ["./crates/togi_cli"]\n')
    expect(run({ binDir: project.binDir, dir: nested }, []).stdout).toBe('planted\n')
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
