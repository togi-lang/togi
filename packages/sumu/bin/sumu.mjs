#!/usr/bin/env node
import path from 'node:path'
import process from 'node:process'

import { spawn } from 'node:child_process'
import { accessSync, constants, existsSync, readFileSync, realpathSync, statSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const binaryFileName = () =>
  process.platform === 'win32' ? 'sumu.exe' : 'sumu'

// The directories from `start` upward that can belong to the same
// checkout as `start`: the walk stops below the first `node_modules`,
// so an installed copy never looks at the project it is installed in.
const checkoutAncestorsOf = (start) => {
  const dirs = []
  let dir = path.resolve(start)
  for (;;) {
    if (path.basename(dir) === 'node_modules') {
      return dirs
    }
    dirs.push(dir)
    const parent = path.dirname(dir)
    if (parent === dir) {
      return dirs
    }
    dir = parent
  }
}

// A `target/` directory counts only at the root of a togi checkout: the
// directory must hold the workspace `Cargo.toml` that lists the `togi_cli`
// crate.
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

// Package managers put this wrapper on PATH as `sumu` (`node_modules/.bin`),
// ahead of any real binary, so a bare `sumu` lookup would run the wrapper
// again, without end. The wrapper therefore searches PATH itself and skips
// its own file. Wrappers already tried travel in $SUMU_WRAPPER_SKIP, so two
// installed copies cannot hand off to each other either.
const skipEnv = 'SUMU_WRAPPER_SKIP'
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

// Follows `resolveSumuBinary` in ../src/index.ts: $SUMU_BIN, then the
// `target/{release,debug}/sumu` of the togi checkout this wrapper is part
// of, then the first `sumu` on PATH that is not this wrapper.
//
// The checkout is found from this file's own location, never from the
// working directory: the directory a command runs in is data, and a
// project that ships its own `Cargo.toml` and `target/` must not get to
// choose the binary. Only a wrapper that itself lives in a togi checkout
// (`packages/sumu/bin` during development) finds one.
const resolveSumuBinary = () => {
  const fromEnv = process.env.SUMU_BIN
  if (fromEnv !== undefined && fromEnv !== '') {
    return fromEnv
  }
  const ownDir = path.dirname(realpathOrSelf(fileURLToPath(import.meta.url)))
  for (const dir of checkoutAncestorsOf(ownDir)) {
    const found = workspaceBinaryIn(dir)
    if (found !== undefined) {
      return found
    }
  }
  return binaryOnPath()
}

const bin = resolveSumuBinary()
if (bin === undefined) {
  console.error('sumu: no sumu binary found on PATH')
  console.error('sumu: install sumu or set SUMU_BIN')
  process.exit(127)
}

const child = spawn(bin, process.argv.slice(2), {
  env: { ...process.env, [skipEnv]: [...skipped].join(path.delimiter) },
  stdio: 'inherit',
})

child.on('error', (error) => {
  console.error(`sumu: cannot run ${bin}: ${error.message}`)
  console.error('sumu: install sumu or set SUMU_BIN')
  process.exit(127)
})

child.on('exit', (code, signal) => {
  if (signal !== null) {
    process.kill(process.pid, signal)
    return
  }
  process.exit(code ?? 127)
})
