# Language rules live in togi; sumu is tooling and cannot relax them

togi (compiler core) decides what a legal program is; sumu (formatter, linter, LSP, codemods) makes programs nicer and editing faster. Anti-slop guarantees such as "no `any`", "no `as` outside `unsafe`/`extern`", exhaustive matching and effect checking are compile errors in togi, not lints, so no suppression comment can switch them off. Both ship from one monorepo in lockstep versions and share one incremental database, so tooling never disagrees with the compiler.

The CLIs mirror `rustc` vs `cargo`. `togi` (`crates/togi_cli`) is the lean compiler: `togi parse <file>`, `togi check <path> [--types] [--json]`, and `togi build <path> [--out-dir <dir>] [--json]` — used by the `@togi-lang/togi` bundler plugin, scripts, and compiler debugging. `sumu` (`crates/sumu_cli`) is the single everyday developer CLI: `sumu build [--watch]`, `check`, `run`, `test`, `verify`, `why`, `fmt`, `lint`, `lsp`, and `migrate`, with no package management and no bundling (those stay in the JS ecosystem, ADR-0036). `sumu` reuses the shared compiler-driver modules (`build`, `check`, `json`, `paths`, `workspace`) exposed by `crates/togi_cli/src/lib.rs`, so there is exactly one implementation of compilation and checking.

## Consequences

- sumu lint suppressions must carry a reason (`#[allow(lint, reason: '...')]`), and the formatter has no options.
- sumu can never relax togi compiler errors: `sumu check`/`build` run the same driver as `togi check`/`build`, and sumu tooling reports compiler diagnostics rather than downgrading them.
- Package management and bundling are never added to sumu; they belong to the JS toolchain (ADR-0036).
