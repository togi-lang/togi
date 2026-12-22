# Effect diagnostics include shortest origin chains, and `sumu why` queries them on demand

When a function performs an undeclared effect (`togi/missing-effects`) or top-level code performs a handled effect (`togi/unhandled-effect`), the compiler attaches the shortest call chain from the failing item to an effect origin (an effect operation, an `.await` suspension point, an extern call, a callback parameter, an effect variable, or an external package `@togi` call). Origin tracing runs on demand through a salsa query in `togi_types` over per-body direct effect edges; effects handled by an enclosing `handle` expression stop propagating, and breadth-first search breaks ties by `(file, byte_offset)` to keep output reproducible (ADR-0033).

`togi_db::RelatedLocation` carries an optional file path so cross-file origin chains render as full source frames in terminal output (falling back to naming the file without a code frame when source text is unavailable, because a line and a column need that text) and serialize into a `related` array on every diagnostic in `togi check --json` and `togi build --json`. `sumu why <path> <symbol> [--effect <Name>] [--all] [--json]` exposes the same query on demand for any function, including private or already-declared functions, reusing `togi_cli` workspace loading without duplicating type inference (ADR-0002).

## Considered Options

- **Report only the first hop inside the failing function**: rejected; effects that propagate through multiple private helpers still force developers and agents to trace files manually.
- **Keep `declare the row with ...` at `FixSafety::Exact`**: rejected; `togi/missing-effects` has two opposite intents (widening the signature or removing an accidental extern call), so automated tools must not apply the signature edit blindly.
- **Render cross-file related locations as `path:line:col` summaries only**: rejected; `togi_cli` already loads package source text in memory, and full source frames match `rustc`, `biome`, and `oxc`.
- **Print every origin chain by default**: rejected; large packages can have many paths to `Js`, so the default prints one shortest chain and `--all` opts into deduplicated, capped multi-path output.

## Consequences

- `togi/missing-effects` downgrades its `declare the row with ...` fix from `FixSafety::Exact` to `FixSafety::Suggestion`; the edit remains available in `--json` while agents inspect `related` before choosing whether to widen a signature or remove the origin.
- `togi check --json` and `build --json` add a backward-compatible `related` array to every diagnostic object without changing existing fields.
- Future `sumu_lint` `denyEffects` checks (ADR-0031) and Effect Diff tooling can consume the same `togi_types` origin query instead of scanning syntax trees separately.
