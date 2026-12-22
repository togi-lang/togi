# Togi for VS Code

Language support for `.tg` and `.tgx` files: diagnostics (with quick fixes),
formatting, hover, go-to-definition, references, rename, completion, and
document symbols. All language intelligence comes from the `sumu lsp` server
in this repository; this package is the editor client plus the TextMate
grammars.

## Running locally (no global install)

Inside this repository's nix dev shell (`nix develop`, or direnv via the
repo's `.envrc`), the shell's `code` is a shim provided by `flake.nix`: it
builds the extension bundle and `sumu` on demand and launches your
machine's own VS Code with `--extensionDevelopmentPath` pointing at this
package. Nothing is installed globally and no system configuration
changes; outside a togi checkout the shim is a transparent pass-through
to the next `code` on `PATH`. Just run:

```sh
code .
```

Without the dev shell, the extension runs inside an isolated Extension
Development Host window, loaded straight from this checkout — nothing is
installed into your VS Code profile either:

1. Build it: `pnpm --filter togi build`
2. In this repository, press F5 with the **Debug Togi Extension** launch
   configuration (`.vscode/launch.json`), or from a terminal:

   ```sh
   code --extensionDevelopmentPath=packages/vscode
   ```

   The development host opens a separate VS Code window with the extension
   loaded. Open a folder containing `.tg` files there and the language
   server starts automatically.

To package a `.vsix` for sideloading into a single editor instead of
publishing:

```sh
pnpm --filter togi build
pnpm --filter togi run ext:package
code --install-extension togi-lang.togi-0.1.0.vsix
```

## Which `sumu` binary runs

The client resolves the server binary in this order (`togi.sumu.path`
setting first, then `@togi-lang/sumu` discovery): the setting when set,
then `$SUMU_BIN`, then a togi workspace's `target/release/sumu` or
`target/debug/sumu` walking up from the workspace folder, then `sumu` on
`PATH`. In this repository that is the locally built `target/debug/sumu`.

The **Togi: Build** and **Togi: Check** commands run the same binary in the
integrated terminal (`sumu build` / `sumu check` in the workspace folder).

## Settings

| Setting          | Default | Meaning                                             |
| ---------------- | ------- | --------------------------------------------------- |
| `togi.sumu.path` | `""`    | Path to the `sumu` binary; empty means auto-detect. |

`togi.sumu.path` names a program the extension runs, so it is a
machine-scoped setting: it is read from user (or remote) settings only,
and a `.vscode/settings.json` checked into a repository cannot set it.
For the same reason the extension stays off in
[Restricted Mode](https://code.visualstudio.com/docs/editor/workspace-trust)
until the folder is trusted.

## Tests

- Unit tests (binary resolution, manifest sanity): `pnpm --filter togi test`
- Integration test in a real VS Code instance
  (`@vscode/test-cli` + `@vscode/test-electron`):
  `pnpm --filter togi run test:e2e`. It downloads VS Code on first run
  (or uses `$VSCODE_EXECUTABLE_PATH` when set) and needs a built
  `sumu` binary discoverable from the fixture workspace — in this
  repository, `cargo build -p sumu_cli` first.

## Limitations

- The server's package is the set of files you have open, so cross-file
  go-to-definition and diagnostics cover open documents. Files you close
  leave the package; reopening restores them.
- No semantic-token highlighting yet; syntax coloring comes from the
  bundled TextMate grammars.
