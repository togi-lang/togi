# Concurrency primitives are operations of a handled effect

`Async` stays native (ADR-0016): it marks suspension and compiles to `async`/`await`. The primitives that decide ordering (`spawn`, `all`, `race` and sleeping) are operations of an ordinary `std` effect (working name `Task`), whose default handler, bound at the program entry, uses the JavaScript event loop and `Promise.all`/`Promise.race`. A test can install a seeded deterministic scheduler instead, or the exploring handler of ADR-0029, to replay or enumerate interleavings.

Because `Async` is direct style, calling an `Async` function already waits for it, so `ids.map(loadUser)` runs the loads one after another and yields results, not tasks. The operations therefore take closures, never promises:

```togi
fn all<T, e>(tasks: Array<fn() -> T with e>) -> Array<T> with Task + Async + e
fn race<T, e>(tasks: Array<fn() -> T with e>) -> T with Task + Async + e
fn allMap<A, B, e>(items: Array<A>, f: fn(A) -> B with e) -> Array<B> with Task + Async + e
fn spawn<e>(task: fn() -> () with Async + e) -> () with Task + e
fn sleep(ms: Number) -> () with Task + Async
```

Waiting for tasks or for time suspends, so every operation except `spawn` declares `Async` (ADR-0016) and is called with `.await`; the deterministic test scheduler returns promises too. The tasks are started before any is awaited, so `all` runs them concurrently. `spawn` starts its task without waiting, so the task's `Async` is not added to the caller's row. A handler that ran them synchronously was tried and rejected: it could not run an `Async` closure at all.

`allMap(ids, loadUser).await` is the common concurrent map; `all([() => loadUser(1), () => loadPosts(1)]).await` runs unrelated work side by side. Together with `Clock` and `Net` being handled effects, a computation without `Js` has no source of nondeterminism the test does not control, which is what deterministic simulation testing (FoundationDB, Antithesis) needs.

## Considered Options

- **Concurrency built into native `Async`**: rejected; a test could not control interleavings, so deterministic simulation and model checking of real code would be impossible.

## Consequences

- Determinism covers only computations without `Js`; extern promises resolve when JavaScript decides. Simulation tests require the absence of `Js`, as hermetic tests already do.
- The operations are `fn` operations, so they compile to parameter passing and work under `no_std` (ADR-0014).
