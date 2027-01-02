# Canonical formatting style for `sumu_fmt`

`sumu_fmt` formats `.tg` and `.tgx` sources in a single non-configurable style that blends modern TypeScript StandardJS conventions with Rust's structural layout:

- **Indentation & punctuation**: 2-space indentation, no semicolons, single quotes for strings (`'...'`), no space before `(` in `fn name(...)`, and 1TBS `} else {` on the same line as the closing brace.
- **Trailing commas**: uniform trailing commas on all multiline comma-separated lists (`struct` fields, `enum` variants, records, arrays, tuples, parameter/argument lists, imports, and exports), and no trailing comma on single-line lists.
- **`match` and `handle` arms**: newline-separated with no commas when multiline; comma-separated only when arms share a single line.
- **Chains and pipelines**: multiline method chains (`.map(...)`) and pipelines (`|> ...`) indent by 2 spaces with the operator leading each continuation line.

## Considered Options

- **Classic StandardJS `comma-dangle: never`**: rejected; omitting trailing commas in multiline lists produces noisier git diffs and clashes with Rust and modern TypeScript (`@moeru/eslint-config`) conventions.
- **4-space indentation (`rustfmt`)**: rejected; `.tgx` JSX trees and multiline functional pipelines grow unnecessarily wide at 4 spaces.
