# AGENTS.md

## Overview

togi (研ぎ) compiles `.tg` / `.tgx` sources to `.js` + `.d.ts` and interoperates with JS/TS. sumu (澄む) is the tooling brand (formatter, linter, LSP, codemods), versioned in lockstep with togi.

- togi = what is a legal program and the lean `rustc`-style compiler CLI (`togi parse`/`check`/`build`): compiler core in `crates/togi_{syntax,hir,types,dts,codegen,verify,db,cli}`. `crates/togi_cli/src/lib.rs` exposes the shared driver modules (`build`, `check`, `json`, `paths`, `workspace`).
- sumu = developer tooling and the everyday `cargo`-style CLI (`sumu build [--watch]`/`check`/`run`/`test`/`verify`/`why`/`fmt`/`lint`/`lsp`/`migrate`, no package management or bundling) in `crates/sumu_{fmt,lint,lsp,migrate,cli}`; it reuses `togi_cli`'s driver modules, never duplicating or subprocess-spawning them, and can never relax togi compiler errors.
- JS side: `packages/{togi,sumu,unplugin,std}` (`@togi-lang/togi` CLI wrapper & programmatic `compileFile` API with an optional `togi_napi` native addon hook falling back to the binary, `@togi-lang/sumu` CLI shim, `@togi-lang/unplugin` bundler plugins, `@togi-lang/std` effect handlers & model checker).

## Commands

```bash
cargo build --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm install
pnpm lint          # moeru-lint . (supports --fix)
pnpm typecheck     # tsc -b tsconfig.lib.json tsconfig.node.json
pnpm test          # vitest run
TOGI_FUZZ_CASES=2000 cargo test -p togi_codegen --test value_semantics_fuzz  # random value-semantics programs (default: a fixed 48)
just build         # cargo build --workspace && pnpm build
just test          # cargo test --workspace + pnpm test
just lint          # cargo clippy -D warnings + pnpm lint
just codegen       # regenerate togi_syntax from crates/togi_syntax/togi.ungram
```

## Conventions

- Rust toolchain: pinned monthly nightly in `rust-toolchain.toml` (read by rustup, CI and the nix dev shell via fenix). Bump it to the first nightly of the month; it must stay at or above the Rust version tsrs requires.
- Rust: edition 2024, workspace-inherited fields (`version.workspace = true`, etc.) and `[lints] workspace = true` in every crate. Clippy pedantic + nursery are `warn` workspace-wide and must pass with `-D warnings`; `unsafe_code` is forbidden. Wire inter-crate dependencies through `[workspace.dependencies]` (`<prefix>_<name>.path = "./crates/<prefix>_<name>"`).
- Crate directories match their package names, brand prefix included: `crates/togi_syntax` -> `togi_syntax`. The two CLIs are `crates/togi_cli` (binary `togi`, the `rustc`) and `crates/sumu_cli` (binary `sumu`, the `cargo`).
- JSON: parse JSON with `serde_json` (`jsonc-parser` preprocessing only where already used for tsconfig leniency); do not hand-roll JSON value enums or parsers (the `no_hand_written_json_value_types` scan test in `togi_syntax_codegen` enforces this).
- TypeScript: ESM only, strict, shared `@moeru/tsconfig`, ESLint via `@moeru/eslint-config` (`moeru-lint`), Vitest with shared root config, tests in `test/`. Follow the installed `kwaa-typescript` skill under `.agents/skills/`.
- pnpm: pinned via root `packageManager` (`pnpm@12.3.4`), dependencies from the root catalog in `pnpm-workspace.yaml`, `workspace:` for internal deps, Turborepo only orchestrates package `build` scripts.
- Packages export source (`./src/index.ts`) in the workspace and built files (`dist/`) via `publishConfig`.
- Codegen uses oxc (ADR-0026's JS side): `oxc_ast`, `oxc_allocator`, `oxc_codegen` and `oxc_span`, pinned exactly to one version in `[workspace.dependencies]`, as are salsa (ADR-0035) and the Biome crates; version bumps are deliberate.
- Syntax kinds, typed AST nodes and node factories in `crates/togi_syntax/src/generated/` are generated from `crates/togi_syntax/togi.ungram`; edit the grammar and run `just codegen`, never the generated files. A test fails when they are stale.

## Agent skills

### Issue tracker

Issues and specs are tracked as local Markdown files under `.scratch/<feature-slug>/` (local-only and gitignored). See `docs/agents/issue-tracker.md`.

### Triage labels

Use the default canonical labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, and `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: root `CONTEXT.md` and `docs/adr/`. See `docs/agents/domain.md`.
