# Tooling and CLI

togi ships two binaries, versioned together. `togi` is the compiler. `sumu` is the everyday project CLI, and it reuses the compiler driver modules instead of wrapping the binary.

## `togi` compiler

| Command | What it does |
| --- | --- |
| `togi parse <file>` | Parse a `.tg` or `.tgx` file and print its syntax tree. Diagnostics go to stderr. |
| `togi check <path>` | Type-check a file or a package directory without writing output. `--types` prints the inferred type of every signature and `let` binding. |
| `togi build <path>` | Compile a file or package to `.js` and `.d.ts`. `--out-dir <dir>` writes elsewhere. |

`--json` on `check` and `build` prints diagnostics as a JSON array with the same shape as `sumu lint --json`.

For a package directory, `check` and `build` cover every `.tg` and `.tgx` file under `src/` and mirror the output into `dist/`. A build that reports diagnostics writes nothing and removes stale outputs from an earlier build. Exit code 1 means diagnostics were reported, and exit code 2 means a usage or I/O error.

## `sumu` project CLI

| Command | What it does |
| --- | --- |
| `sumu build [--watch] <path>` | Compile to `.js` and `.d.ts`, optionally on every change. |
| `sumu check <path>` | Type-check a file or package. |
| `sumu run <path>` | Compile and run with Node. `--record <trace>` and `--replay <trace>` record or replay `std` effect calls as JSONL. |
| `sumu test [path]` | Run `#[test]` functions and property tests with Node. |
| `sumu verify <path>` | Check contracts. |
| `sumu why <path> [<file>#]<symbol>` | Print why a function performs each effect, as a chain to the origin. `--effect <Name>`, `--all`, and `--json` narrow or format the answer. |
| `sumu fmt [--check] <path>` | Format `.tg` and `.tgx` files in place. `--check` reports drift and exits 1. |
| `sumu lint [--json] [--deny-warnings] <path>` | Lint `.tg` and `.tgx` files. `--deny-warnings` makes warnings fail the run. |
| `sumu lsp [--stdio]` | Run the stdio language server. |
| `sumu migrate <name> <path>` | Apply a codemod in place. `--list` shows built-in migrations, `--check` reports drift, and `--from` / `--to` rename symbols. |

`sumu migrate` also discovers and applies `@deprecated` replacements when you pass no migration name. Built-in migrations include `double-quotes-to-single`, `rename-ident` (alias `rename`), `remove-redundant-closure`, and `deprecated-replacements`.

## JavaScript packages

The TypeScript workspace packages live under `packages/`:

| Package | Role |
| --- | --- |
| `@togi-lang/togi` | Programmatic `compileFile` API and `togi` CLI wrapper. `compileFile` runs `togi build` into a temporary directory and returns `code`, `map`, and `dts`, or throws `TogiCompileError` with diagnostics. |
| `@togi-lang/sumu` | `sumu` CLI wrapper. |
| `@togi-lang/unplugin` | Bundler plugin for `.tg` and `.tgx` modules. Use `togi.vite()`, `togi.rollup()`, `togi.esbuild()`, or the other unplugin adaptors. |
| `@togi-lang/std` | Effect handlers (`Clock`, `Console`, `Net`, `Random`, `Task`) and a deterministic state-machine model checker. |

```ts
import { compileFile } from '@togi-lang/togi'

const { code, dts, map } = compileFile('./src/main.tg')
```

```ts
import togi from '@togi-lang/unplugin'

export default {
  plugins: [togi.vite()],
}
```

Both wrappers find the binary from `$TOGI_BIN` or `$SUMU_BIN` and `PATH`, or from `target/release` and `target/debug` of the togi checkout they belong to. `compileFile` uses the optional `togi_napi` addon in process when one is present.

## Editor support

`packages/vscode` contains the VS Code extension. It starts `sumu lsp` for diagnostics, formatting, hover, go-to-definition, references, rename, completion, and document symbols, and it ships the TextMate grammars for `.tg` and `.tgx` files.
