# togi

togi (研ぎ) is a statically typed language that compiles `.tg` and `.tgx` files to JavaScript (`.js` / `.jsx`) and TypeScript declarations (`.d.ts`). It runs on Node, Deno, Bun, and browsers, and calls existing JavaScript and TypeScript packages directly.

```togi
#[derive(Eq, Decode, Inspect)]
enum Status {
  Open,
  Done,
}

#[derive(Eq, Decode)]
#[invariant(self.title.length > 0)]
struct Task {
  title: String,
  status: Status,
}

effect Log {
  fn write(msg: String) -> ()
}

fn summarize(tasks: Array<Task>) -> Int with Log {
  let open = tasks.filter(t => t.status == Status::Open)
  write('{open.length} open of {tasks.length}')
  open.length
}

let tasks = [
  Task { title: 'Write docs', status: Status::Done },
  Task { title: 'Ship release', status: Status::Open },
]

handle summarize(tasks) {
  write(msg) => console.log(msg)
}
```

## Language highlights

- Static types without `any` or `null`. `Unknown` values must be decoded before use, and `Int` is a `Number` known to be whole. Decoding rejects an `Int` outside the safe integer range.
- Structural equality (`==`) and value semantics for `Array`, `Map`, and `Set`. Every write (a field, an index, or a mutating method such as `push`) requires a `let mut` binding, and shared mutable cells use `Ref<T>`.
- Algebraic effects (`effect`, `with`, `handle`, `ctl`) for testable I/O, state, and async control flow.
- Nominal `struct` and `enum` types, exhaustive `match`, pipes (`|>`), and built-in derives (`Eq`, `Hash`, `Default`, `Decode`, `Encode`, `Inspect`).
- Contracts (`#[requires]`, `#[ensures]`, `#[invariant]`) discharged statically by Z3 or checked at runtime.
- JavaScript and TypeScript interop, including JSX (`.tgx`) and in-process `.d.ts` type checking for external libraries.

## CLI tools

togi ships two binaries, versioned together:

- `togi` is the compiler (`togi check`, `togi build`, `togi parse`).
- `sumu` (澄む) is the project CLI (`sumu run`, `sumu test`, `sumu build --watch`, `sumu check`, `sumu verify`, `sumu why`, `sumu fmt`, `sumu lint`, `sumu lsp`, `sumu migrate`).

```bash
sumu check src/main.tg     # type-check a file or package
sumu run src/main.tg       # compile and run with Node
sumu test                  # run #[test] and property tests
sumu why src/main.tg main  # show why a function performs an effect
sumu build --watch         # emit .js and .d.ts on change
sumu fmt && sumu lint      # format and lint sources
```

## Documentation

- [TypeScript to togi cheatsheet](./docs/cheatsheet.md)
- [Syntax reference](./docs/syntax.md)

## JavaScript packages

- [`@togi-lang/togi`](./packages/togi) provides the `togi` CLI wrapper and programmatic `compileFile` API.
- [`@togi-lang/sumu`](./packages/sumu) provides the `sumu` CLI wrapper.
- [`@togi-lang/unplugin`](./packages/unplugin) integrates `.tg` and `.tgx` compilation with Vite, Rollup, Webpack, and esbuild.
- [`@togi-lang/std`](./packages/std) provides standard effect handlers (`Console`, `Clock`, `Task`) and a state-machine model checker.

## Building from source

The compiler is written in Rust. Run `just` tasks from the repository root:

```bash
just build        # cargo build --workspace && pnpm build
just test         # cargo test --workspace + pnpm test
just lint         # cargo clippy -D warnings + pnpm lint
just fmt          # cargo fmt + eslint --fix
just typecheck    # pnpm typecheck
```

### Repository layout

- `crates/` holds the Rust compiler and tooling crates (`togi_syntax`, `togi_hir`, `togi_types`, `togi_dts`, `togi_codegen`, `togi_verify`, `togi_db`, `togi_cli`, `sumu_*`).
- `packages/` holds the TypeScript workspace packages (`@togi-lang/{togi,sumu,unplugin,std}`).
