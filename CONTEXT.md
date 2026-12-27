# togi

Glossary for togi and sumu: togi compiles `.tg` / `.tgx` sources to `.js` + `.d.ts` and interoperates with JS/TS; sumu is the tooling brand (formatter, linter, LSP, codemods), versioned in lockstep with togi.

## Language

**togi**:
The language and its compiler core: what is a legal program; also the lean `rustc`-style compiler CLI (`togi parse`/`check`/`build`). Lives in `crates/togi_{syntax,hir,types,dts,codegen,verify,db,cli}`.

**sumu**:
The developer tooling and the everyday `cargo`-style CLI (`sumu build [--watch]`/`check`/`run`/`test`/`verify`/`why`/`fmt`/`lint`/`lsp`/`migrate`): formatter, linter, LSP, and codemods. Lives in `crates/sumu_{fmt,lint,lsp,migrate,cli}`.

**Effect**:
A capability a function needs from its caller, tracked in its type (`-> T with Async + Log`) and interpreted by a handler. See ADR-0007.

**Handler**:
Code that interprets an effect's operations for a computation. For an `fn` operation it is a plain function; for a `ctl` operation it receives a one-shot `resume`. See ADR-0016.

**Calling convention**:
How a compiled function is called, decided by its effect row: plain, `async`, generator, or async generator. An effect-polymorphic function has one variant per convention. See ADR-0007.

**Root**:
The binding a write's path of fields and indexes starts at. A write is legal when its root is declared `mut` in the same body. See ADR-0006.

**Native effect**:
One of the two effects that cannot be handled: `Async` and `Js` (may touch the JavaScript world). Avoid: "ambient effect".

**Suspension point**:
A place where an `Async` computation may yield to the event loop; always marked with postfix `.await`.

**Extern type**:
A type that comes from JavaScript/TypeScript (for example a three.js class). It is a reference type: togi can construct it, call its methods and write its fields, but not define or subclass it.

**Opaque type**:
A library type that togi cannot represent (for example a conditional type). It can be passed through but not inspected. Avoid: "unsupported type".

**Unknown**:
The type of untrusted values, including every `any` from `.d.ts`. Usable only after decoding. See ADR-0004.

**Projection**:
Translating a library's `.d.ts` types into togi types, producing full, partial or opaque results.

## Conventions

- JS-side packages live in `packages/{togi,sumu,std}` (`@togi-lang/std` holds effect handlers and the state-machine model checker).
- Architecture decision records live in `docs/adr/`; see `docs/agents/domain.md` for how to consume them.
