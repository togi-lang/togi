#!/usr/bin/env node
import path from 'node:path'
import process from 'node:process'

import { spawn } from 'node:child_process'
import { accessSync, constants, existsSync, readFileSync, realpathSync, statSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const binaryFileName = () =>
  process.platform === 'win32' ? 'togi.exe' : 'togi'

const ancestorsOf = (start) => {
  const dirs = []
  let dir = path.resolve(start)
  for (;;) {
    dirs.push(dir)
    const parent = path.dirname(dir)
    if (parent === dir) {
      return dirs
    }
    dir = parent
  }
}

// A `target/` directory counts only inside a togi checkout: the directory
// must hold the workspace `Cargo.toml` that lists the `togi_cli` crate. An
// unrelated `target/togi` above the cwd is never run.
const isTogiWorkspace = (dir) => {
  try {
    return /\btogi_cli\b/.test(readFileSync(path.join(dir, 'Cargo.toml'), 'utf8'))
  }
  catch {
    return false
  }
}

const workspaceBinaryIn = (dir) => {
  if (!isTogiWorkspace(dir)) {
    return undefined
  }
  for (const profile of ['release', 'debug']) {
    const candidate = path.join(dir, 'target', profile, binaryFileName())
    if (existsSync(candidate)) {
      return candidate
    }
  }
  return undefined
}

const realpathOrSelf = (file) => {
  try {
    return realpathSync(file)
  }
  catch {
    return file
  }
}

// Package managers put this wrapper on PATH as `togi` (`node_modules/.bin`),
// ahead of any real binary, so a bare `togi` lookup would run the wrapper
// again, without end. The wrapper therefore searches PATH itself and skips
// its own file. Wrappers already tried travel in $TOGI_WRAPPER_SKIP, so two
// installed copies cannot hand off to each other either.
const skipEnv = 'TOGI_WRAPPER_SKIP'
const skipped = new Set([
  realpathOrSelf(fileURLToPath(import.meta.url)),
  ...(process.env[skipEnv] ?? '').split(path.delimiter).filter(entry => entry !== ''),
])

const isExecutableFile = (file) => {
  try {
    if (!statSync(file).isFile()) {
      return false
    }
    accessSync(file, constants.X_OK)
    return true
  }
  catch {
    return false
  }
}

const binaryOnPath = () => {
  for (const dir of (process.env.PATH ?? '').split(path.delimiter)) {
    if (dir === '') {
      continue
    }
    const candidate = path.join(dir, binaryFileName())
    if (isExecutableFile(candidate) && !skipped.has(realpathOrSelf(candidate))) {
      return candidate
    }
  }
  return undefined
}

// Follows `resolveTogiBinary` in ../src/binary.ts: $TOGI_BIN, then a
// workspace `target/{release,debug}/togi` walking up from the cwd, then
// the first `togi` on PATH that is not this wrapper.
const resolveTogiBinary = () => {
  const fromEnv = process.env.TOGI_BIN
  if (fromEnv !== undefined && fromEnv !== '') {
    return fromEnv
  }
  for (const dir of ancestorsOf(process.cwd())) {
    const found = workspaceBinaryIn(dir)
    if (found !== undefined) {
      return found
    }
  }
  return binaryOnPath()
}

const bin = resolveTogiBinary()
if (bin === undefined) {
  console.error('togi: no togi binary found on PATH')
  console.error('togi: install togi, build it in this workspace, or set TOGI_BIN')
  process.exit(127)
}

const child = spawn(bin, process.argv.slice(2), {
  env: { ...process.env, [skipEnv]: [...skipped].join(path.delimiter) },
  stdio: 'inherit',
})

child.on('error', (error) => {
  console.error(`togi: cannot run ${bin}: ${error.message}`)
  console.error('togi: install togi, build it in this workspace, or set TOGI_BIN')
  process.exit(127)
})

child.on('exit', (code, signal) => {
  if (signal !== null) {
    process.kill(process.pid, signal)
    return
  }
  process.exit(code ?? 127)
})
