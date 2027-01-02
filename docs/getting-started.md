# Getting started

This page builds the toolchain from a checkout and runs a first togi program. [Introduction](/introduction) explains what togi is and how the pieces fit together.

## Build the toolchain

You need the Rust toolchain pinned in `rust-toolchain.toml` and Node.js 26 or newer for `sumu run`, `sumu test`, and the JavaScript packages.

```sh
git clone https://github.com/togi-lang/togi.git
cd togi
cargo build --workspace
```

The binaries are written to `target/debug/togi` and `target/debug/sumu`. Add `target/debug` to `PATH`, or run them by path.

`just build` runs `cargo build --workspace` and builds the JavaScript packages with pnpm as well.

## Write and run a program

Create `src/main.tg`:

```togi
struct Task {
  title: String,
  done: Bool,
}

let tasks = [
  Task { title: 'Write docs', done: false },
  Task { title: 'Ship release', done: true },
]
let open = tasks.filter(t => !t.done)
console.log(`${open.length} open of ${tasks.length}`)
```

Type-check it, then run it with Node:

```sh
sumu check src/main.tg
sumu run src/main.tg
```

`sumu build src/main.tg` writes `src/main.js` and `src/main.d.ts` beside the source. `sumu build --watch` runs the same build and re-emits on change. A package directory builds every `.tg` and `.tgx` file under `src/` into `dist/`.

## Use the compiler directly

The `togi` binary is the compiler driver. It has three subcommands:

```sh
togi parse src/main.tg
togi check src/main.tg
togi build src/main.tg --out-dir out
```

[Tooling & CLI](/tooling) covers every flag and the JavaScript packages.

## Next steps

- [TypeScript to togi cheatsheet](/cheatsheet) shows togi next to the TypeScript you already write.
- [Syntax reference](/syntax) explains every construct and marks what the compiler supports today.
- [Error reference](/errors) explains each diagnostic code.
