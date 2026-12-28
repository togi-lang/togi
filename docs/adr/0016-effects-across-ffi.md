# Effects across the JavaScript boundary: `fn` and `ctl` operations, native `Js` and `Async`

A togi closure handed to JavaScript runs whenever JavaScript decides, synchronously (`Array.prototype.map`, React render) or later (event handlers, `setTimeout`). Whether that is safe depends on how the effect is implemented, not on when the callback runs, so effect declarations say it, as in Koka:

- **`fn` operations** (`effect Log { fn log(message: String) -> () }`): the handler clause is a plain function whose return value is the operation's result, with no `resume`. Such effects compile to parameter passing, need no runtime (so they work under `no_std`, ADR-0014), and may cross into JavaScript: when a closure is handed to an extern, it binds the handlers in scope at that moment, so a fake clock or logger installed by a test still applies when JavaScript calls back later.
- **`ctl` operations** (`effect Abort { ctl abort(reason: String) -> Never }`): the handler receives a one-shot `resume`. They need an unbroken stack of togi generator frames, so a closure that still performs one cannot be handed to JavaScript (a compile error says to handle the effect inside the callback), and a `handle` that uses `resume` in full generality belongs to `std` (see below).

An operation may declare the native effects its handlers can perform: `fn load(id: Int) -> Task with Async`. Performing it adds them to the caller's row, so the call is written `load(1).await` like any other `Async` call, and its `.d.ts` type returns a `Promise`. An `fn` clause whose body performs `Async` for an operation that does not declare it is an error, since the function that performed the operation is not suspended; so is an `fn` clause that performs an outer `ctl` effect, or an effect variable, which may stand for either. `Js` and outer `fn` effects need no declaration: they join the row of the function that contains the `handle` (ADR-0007). Only `Async` and `Js` may be declared.

A `ctl` clause is code of the function that contains the `handle`, so it may perform that function's `ctl` effects and use `.await`, and `return`, `?`, `break` and `continue` in it, or in the handled expression, act on that function. In an `fn` clause they are errors: the clause returns to the operation's caller, and leaving the `handle` is what `ctl` is for. Leaving a `handle` early skips its `return` clause, and each enclosing `handle` on the way out passes the exit on unchanged; a `break` or `continue` whose loop is inside the handled expression is an ordinary one. A clause that calls `resume` in tail position is driven by a loop, so the number of operations is not limited by the stack; `resume` in any other position nests one frame per operation.

How a `handle` compiles depends on its `ctl` clauses (decided 2026-12-28). When every path through every clause either ends in a tail `resume` or never resumes, the `handle` is an inline loop over the generator, with the clause bodies in the loop: a tail `resume(v)` sends `v` and continues, any other end leaves the loop with the clause's value. This is code of the enclosing function, needs no helper, and is allowed under `no_std`. A clause that uses `resume` in any other way (computing with its result, calling it in a loop or a closure, passing it on) needs a driver that re-enters the generator, and that driver is a function of `@togi-lang/std`, imported once. Under `no_std` such a clause is an error that names the use of `resume` and suggests a tail `resume`. The driver used to be injected into every module that had a `handle`: about 2.4 KB minified each, 8 times slower per operation than a hand-written generator loop, and against ADR-0014.

`Async` may cross only where the callback's declared return type accepts a `Promise`; handing an `Async` closure to a parameter that returns plain `void` is an error, because that is how JavaScript's floating-promise bugs happen (`onClick={async () => ...}`). Fire-and-forget must be written explicitly with `spawn`.

There are only two native effects, which cannot be handled: `Async` and `Js` (the call may touch the JavaScript world, including writing extern objects). `Clock`, `Random`, `Console` and `Net` are ordinary `fn` effects declared by `std`, bound to the JavaScript implementations at the program entry and swappable in tests.

Every extern call performs `Js` unless it is known to be pure, from, in order: togi's list of pure built-ins (`Math.*`, non-mutating `String` and `Array` methods), a `/* @__NO_SIDE_EFFECTS__ */` annotation on the function in the library's JavaScript (read with oxc), or a declaration in the project config. A function without `Js` is plain togi code, which the verifier can reason about and hermetic tests can require.

## Considered Options

- **Separate `Mut` effect for writing extern objects**: folded into `Js`; mutation is one way of touching the JavaScript world.
- **Treating extern calls as pure by default**: rejected; nothing in `.d.ts` says so, and it would make the verifier and hermetic tests unsound.
- **Using `package.json` `sideEffects` as the purity source**: rejected. It describes side effects of *importing* a module, not of *calling* its functions: `lodash-es` and `immer` declare `sideEffects: false` yet export functions that mutate arguments or global state.

## Consequences

- togi emits ecosystem metadata from what it knows: the compiler computes each package's `sideEffects` field from which modules have effectful top-level code, and adds `/* @__NO_SIDE_EFFECTS__ */` to exported functions without `Js`, so downstream bundlers tree-shake more.
- A closure called after its `handle` block has ended still uses the handler it bound when it was handed to JavaScript. This is documented behaviour.
