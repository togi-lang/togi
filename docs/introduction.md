# Introduction

togi (研ぎ) is a statically typed language that compiles `.tg` and `.tgx` files to JavaScript and TypeScript declarations (`.d.ts`). It runs on Node, Deno, Bun, and browsers, and calls existing JavaScript and TypeScript packages directly.

Programs are checked before they run. There is no `any` and no `null`. Values from JavaScript arrive as `Unknown` and must be decoded before you use them. Effects are tracked in function types, so I/O, state, and async control flow stay visible at the call site.

```togi twoslash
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

fn title(task: Task) -> String = task.title

let task = Task { title: 'Write docs', status: Status::Open }
//  ^?
let summary = title(task)
//  ^?
console.log(summary)
```

## Language highlights

- **Static types.** `Int` is a `Number` known to be whole. `Unknown` values must be decoded before use, and decoding rejects an `Int` outside the safe integer range.
- **Value semantics.** `==` compares `Array`, `Map`, `Set`, and derived values structurally. Every write to a field, index, or collection needs a `let mut` binding. Shared mutable cells use `Ref<T>`.
- **Algebraic effects.** `effect`, `with`, `handle`, and `ctl` describe capabilities a function needs from its caller and code that interprets them. `Async` and `Js` are the two native effects that cannot be handled.
- **Nominal data types.** `struct` and `enum` types are nominal, `match` is exhaustive, and `|>` pipes values left to right. Built-in derives include `Eq`, `Hash`, `Default`, `Decode`, `Encode`, and `Inspect`.
- **Contracts.** `#[requires]`, `#[ensures]`, and `#[invariant]` are discharged statically by Z3 or checked at runtime.
- **JavaScript and TypeScript interop.** Call existing JS and TS packages directly, use JSX in `.tgx` files, and check against external `.d.ts` declarations in process. An extern type from JavaScript is a reference type, while a library type togi cannot represent becomes an opaque type.

## Tools

togi ships two binaries, versioned together:

- `togi` is the compiler (`togi parse`, `togi check`, `togi build`).
- `sumu` (澄む) is the project CLI (`sumu build`, `sumu check`, `sumu run`, `sumu test`, `sumu verify`, `sumu why`, `sumu fmt`, `sumu lint`, `sumu lsp`, `sumu migrate`).

[Tooling & CLI](/tooling) describes every command and the JavaScript packages under `packages/`.

## Where to go next

- [Getting started](/getting-started) builds the compiler and runs your first file.
- [TypeScript to togi cheatsheet](/cheatsheet) maps everyday TypeScript to togi.
- [Syntax reference](/syntax) documents the grammar and the compiler rules.
- [Error reference](/errors) lists every diagnostic code.

## Community

Ask questions and report bugs in the [GitHub repository](https://github.com/togi-lang/togi).
