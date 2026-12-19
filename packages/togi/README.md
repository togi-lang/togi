# @togi-lang/togi

Programmatic compiler API and CLI wrapper for togi `.tg` / `.tgx`
modules. Bundler plugins live in
[`@togi-lang/unplugin`](../unplugin); this package adds no bundler of
its own and has no runtime dependencies.

The binary is found from, in order: the `togiBin` option, `$TOGI_BIN`, a
workspace `target/release/togi` or `target/debug/togi` walking up from
the working directory, or `togi` on `PATH`. A `target/` directory counts
only in a togi checkout, that is, beside the workspace `Cargo.toml` that
lists the `togi_cli` crate.

## Programmatic API

```ts
import { compileFile } from '@togi-lang/togi'

const { code, dts, map } = compileFile('./src/main.tg', {
  // togiBin: '/path/to/togi',
})
```

`compileFile` normally runs `togi build` into a temporary directory and
returns the emitted `code`, parsed source `map`, and `dts`
declarations. On failure it throws `TogiCompileError` carrying the
compiler diagnostics, exit code, and a machine-readable `code`
(`BINARY_NOT_FOUND`, `COMPILE_FAILED`, `INVALID_EXTENSION`,
`INVALID_OUTPUT`, or `SOURCE_NOT_FOUND`).

`resolveTogiBinary` exposes the binary discovery described above.

## Optional native addon

When a `togi_napi` native addon is present — `$TOGI_NAPI_PATH`, a
`togi_napi.node` beside this package, or a togi workspace's
`target/{release,debug}/togi_napi.node` — `compileFile` uses it
in-process through one long-lived `Compiler` instance instead of
spawning the binary. Setting `togiBin` or `$TOGI_BIN` always selects
the binary path, as does the absence (or unloadability) of an addon.
`invalidateNativeCache` drops the cached compiler.
