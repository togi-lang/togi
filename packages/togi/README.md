# @togi-lang/togi

Programmatic compiler API and CLI wrapper for togi `.tg` / `.tgx`
modules. Bundler plugins live in
[`@togi-lang/unplugin`](../unplugin); this package adds no bundler of
its own and has no runtime dependencies.

The binary is found from, in order: the `togiBin` option, `$TOGI_BIN`,
the `target/release/togi` or `target/debug/togi` of the togi checkout
this package is part of, or `togi` on `PATH`.

The checkout is found from this package's own location, never from the
working directory or the file being compiled: a project that ships a
`Cargo.toml` and a `target/` of its own does not get to choose the
binary. In practice only the copy under `packages/togi` of a togi
checkout (one whose root `Cargo.toml` lists the `togi_cli` crate) finds
a `target/` binary; an installed copy uses `$TOGI_BIN` or `PATH`.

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
`togi_napi.node` beside this package, or the
`target/{release,debug}/togi_napi.node` of the togi checkout this
package is part of (found as above) — `compileFile` uses it
in-process through one long-lived `Compiler` instance instead of
spawning the binary. Setting `togiBin` or `$TOGI_BIN` always selects
the binary path, as does the absence (or unloadability) of an addon.
`invalidateNativeCache` drops the cached compiler.
