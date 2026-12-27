# Every write needs a `let mut` root; the compiler copies only the paths a body writes

All togi values have value semantics: after `let b = a`, no later write to `a` changes `b`. There is no ownership or borrowing. Mutation is a property of the binding, not of the value (rewritten 2026-12-27):

- **`let`, parameters, `self`, `for` variables and pattern names are immutable all the way down.** They cannot be rebound, and nothing reached through them can be written: no field assignment, no index assignment, no mutating method.
- **`let mut x` allows every write whose path starts at `x`**: `x = v`, `x.a.b = v`, `x[i][j] = v`, `x.items.push(v)`. A path is fields and indexes only; it ends at a call, so `m.get(k).push(v)` is an error, and a `Map` entry is updated with `get`, then `set`. `mut` on a parameter or pattern name (`fn f(mut p: P)`) opts that name in; the caller's value never changes.
- **A closure may read an outer `let mut` binding but not write through it.** State shared with a closure is a `Ref<T>`.
- **`Ref<T>` and extern values are reference types.** Writing them needs no `mut`; writing an extern object performs `Js` (ADR-0016).

A write through an immutable root is `togi/assign-to-immutable`, with a fix that adds `mut` at the declaration when the root is a `let`.

## Where copies happen

Closures cannot write a captured binding and callees cannot write their parameters, so every write to `x` is in the body that declares it. The compiler therefore knows the *written shape* of `x`: the field paths written anywhere in that body, with every index counted as "all elements". `xs[i].n = 1` gives the shape `[*].n`, and `xs.push(1)` the shape of `xs` itself. A `mut` root owns its value along that shape, and a copy covers only the shape, sharing everything else:

- **Entering `x`** (initialising, assigning, storing into a field or element, `push`): the value is copied along the part of the shape below the place it enters. `let mut ys = xs` followed by `ys.push(1)` copies the outer array and shares its elements; followed by `ys[i].n = 1` it copies the array and its elements, once. A method that stores one argument in several slots (`fill`) copies per slot.
- **Leaving `x`** (binding, storing, returning from a closure that captured `x`, or passing to something that may keep it): the value is copied along the part of the shape below the place it leaves. `x.a = x.b` leaves and enters, so it is copied along both parts, and later writes to either side stay apart.
- **Never** for `let` to `let`, for immutable parameters, for closure parameters, or for a `mut` binding nothing is written through.

A copy is left out when it cannot be observed: on entering, when the value is new along that part of the shape; on leaving, when no write can follow, counting a later loop iteration as following (the build-then-return case). Newness is per path: `fn wrap(p: P) -> P = P { inner: p.inner, n: 0 }` returns a new `P` holding an old `inner`. For a togi function, a query (ADR-0035) summarises which parameter paths each result path may share and which parameters may be kept. Anything without a summary (a function value, an extern, a togi package whose interface tag carries none) is assumed to keep and return its arguments. Element reads (`xs[i]`, `at`, `find`, `Map.get`, iteration) return the stored value, never a new one; `slice`, `filter` and `toSorted` return a new array of old elements. A pedantic lint points at each copy.

## Considered Options

- **Rust-style ownership and borrowing**: rejected. The target has a garbage collector, so ownership would buy aliasing control at a large cost in learnability. Value semantics gives the same guarantee for togi values.
- **`mut` gates rebinding and mutating methods, but fields and indexes of a plain `let` stay writable** (togi until 2026-12): rejected after use. Any function might write its parameters, so every parameter had to be deep-copied on entry, closures passed to `filter` included (3.6 times slower than the same JavaScript over 100,000 rows). It was also inconsistent: `let c` allowed `c.n = 1`, while `let mut c` did not allow `c.items.push(1)`.
- **No mutation of records at all, updates by spread** (Gleam, ReScript's default): rejected; loops that fill arrays and tables are common in JavaScript code, and local mutation of an unshared value is not observable.
- **Copy on write at run time** (Swift's arrays): rejected; JavaScript has no reference counts to test uniqueness with, and a wrapper would break the plain-JavaScript representation (ADR-0014, ADR-0024). The surface rule is Swift's `let`/`var` for structs, and Rust's for `let`/`let mut` paths.

## Consequences

- `for x in xs { x.n += 1 }` is an error instead of a silent write into `xs`; write `for i in 0..xs.length { xs[i].n += 1 }` with `let mut xs`, or `map`.
- The cost of a write is visible in the source: code with no `mut` never copies.
- JavaScript that writes into a togi object it was given is not stopped. `.d.ts` files rarely mark parameters `readonly`, so copying every object passed to JavaScript would cost much and break object identity; arrays follow ADR-0024.
