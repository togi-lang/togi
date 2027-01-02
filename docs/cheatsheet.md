# TypeScript → togi Cheatsheet

A side-by-side reference for TypeScript developers picking up **togi** (`.tg` / `.tgx`). For full grammar and compiler rules, see [docs/syntax.md](./syntax.md).

---

## 1. Bindings & Equality

| Concept | TypeScript | togi |
| --- | --- | --- |
| Immutable binding | `const x = 1;` | `let x = 1` |
| Mutable binding | `let n = 0; n++;` | `let mut n = 0` then `n += 1` |
| Change a field, element or collection | `const c = …; c.n = 1; c.items.push(2);` | `let mut c = …` then `c.n = 1` and `c.items.push(2)`; fields/indexes of JS values (`Extern`, `JsArray`, `JsMap`) need no `mut`: `let el = document.querySelector('div')` then `el.textContent = 'hi'` |
| Equality | `a === b` (reference for objects/arrays) | `a == b` (SameValueZero for `Number`; structural for `Array`, `Tuple`, `Record`, `Set`, `Map`, `Option`, `Result`, `#[derive(Eq)]`) |
| Inequality | `a !== b` | `a != b` |
| NaN test | `Number.isNaN(x)` (or `x !== x`) | `Number.isNaN(x)` — `x != x` warns `togi/nan-self-comparison` and is always false under SameValueZero (`NaN == NaN`) |
| Primitives | `number`, `string`, `boolean`, `bigint`, `void`, `never` | `Number`, `Int`, `String`, `Bool`, `BigInt`, `()`, `Never` |
| Untrusted value | `unknown` (or unsafe `any`) | `Unknown` (no `any`, no `as` cast outside `unsafe`) |

---

## 2. Strings

| Concept | TypeScript | togi |
| --- | --- | --- |
| String literal | `"hello"` or `'hello'` | `'hello'` (single quotes only; never interpolates) |
| Interpolation | `` `hi ${name}, ${1 + 1}` `` | `` `hi ${name}, ${1 + 1}` `` |
| Tagged template | `` sql`SELECT ... ${id}` `` | `` sql`SELECT ... ${id}` `` (values pass to the tag unchecked) |
| Interpolate a generic | — | `<T: Inspect>` bound required for `` `${x}` `` in an untagged template (tagged templates pass values unchecked) |
| Raw string | `` String.raw`\d+\s+` `` | `` String.raw`\d+\s+` `` (no escapes processed) |
| Regex | `/\s+/` | `` new RegExp(String.raw`\s+`) `` or `new RegExp('\\s+')` |

---

## 3. Functions, Closures & Pipes

```ts
// TypeScript
export const add = (a: number, b: number): number => a + b
const out = items.filter(x => x > 0).map(x => add(1, x))

// Nested calls read inside-out in TS:
const score = format(clamp(parse(raw), 0, 100))
```

```togi build
// togi
export fn add(a: Int, b: Int) -> Int = a + b

let items = [3, -1, 2]
let out = items.filter(x => x > 0).map(add(1, _))      // `_` capture

// Free functions read left-to-right with `|>`:
fn parse(s: String) -> Int = Int::parse(s).unwrapOr(0)
fn clamp(n: Int, lo: Int, hi: Int) -> Int =
  if n < lo { lo } else if n > hi { hi } else { n }
fn format(n: Int) -> String = `${n}`
let raw = '42'
let score = raw |> parse |> clamp(_, 0, 100) |> format
console.log(out, score)
```

| Concept | TypeScript | togi |
| --- | --- | --- |
| Expression body | `const f = (x: number) => x + 1` | `fn f(x: Int) -> Int = x + 1` |
| Block body | `function f(x: number) { ... }` | `fn f(x: Int) -> Int { ... }` |
| Unit return | `function log(s: string): void { ... }` | `export fn log(s: String) -> () { ... }` |

> Note: exported block-body functions may omit `-> ()` and default to `()`; exported expression-body functions still require an explicit `-> Type` (`togi/missing-return-type` otherwise), and private functions may omit `-> Type` entirely with the return type inferred from the body.
| Pipe into match | `switch (compute(x)) { ... }` | `compute(x) \|> match { ... }` |
| Optional / default param | `fn(a: number, b = 2)` | `fn f(a: Int, b: Option<Int>)` (pass `None`) |
| Generic bound | `<T extends object>` | `<T: Eq>`, `<T: Eq + Ord>`, `<T: Hash>`, `<T: Inspect>` (built-in bounds; unsatisfied is `togi/unsatisfied-bound`). On a method the bound goes on the receiver: `fn Bag<T: Inspect>::describe(self)` — a method's own `<U>` only adds new parameters and cannot shadow a receiver parameter (`togi/invalid-method-receiver`) |

---

## 4. Data Types: `struct`, `enum`, `type` & Methods

No `class`, no `this`, no inheritance. Use `struct` for nominal data, `enum` for tagged unions, and `fn Type::method(self)` for methods.

```ts
// TypeScript
export interface Point { x: number, y: number }
export type Shape
  = | { height: number, type: 'Rect', width: number }
    | { radius: number, type: 'Circle' }
    | { type: 'Empty' }
export type UserId = string & { readonly __brand: 'UserId' }

const p: Point = { x: 1, y: 2 }
const p2: Point = { ...p, x: 5 }
```

```togi build
// togi
export struct Point { x: Number, y: Number }
export struct UserId(String)               // zero-cost newtype (branded in .d.ts)

#[derive(Eq, Inspect, Decode, Encode)]
export enum Shape {
  Circle { radius: Number },
  Rect { width: Number, height: Number },
  Empty,
}

fn Point::lengthSq(self) -> Number = self.x * self.x + self.y * self.y

let p = Point { x: 1, y: 2 }
let p2 = Point { ...p, x: 5 }
let id = UserId('u_1')                     // single-field newtype uses ()
```

| Concept | TypeScript | togi |
| --- | --- | --- |
| Structural type alias | `type Pair = { a: number; b: string }` | `type Pair = { a: Int, b: String }` (commas) |
| Ordering | — | `#[derive(Ord)]` gives `Type::cmp(a, b)` and `<`/`<=`/`>`/`>=` (fields in order; enum variants in declaration order) |
| Mutable receiver copy | `this.x = 1` (mutates the object) | `fn Type::moved(mut self) -> Type` — `mut self` writes a local copy; the caller's value is unchanged |
| Bound on a receiver parameter | `impl<T: Bound> Bag<T> { … }` (Rust) / generic method | `fn Bag<T: Inspect>::describe(self) -> String` (same shape as `fn Bag<T>::empty()`); `fn Pair<A: Eq + Ord, B: Hash>::check(self)`; a method's own `<...>` may only add new parameters (`fn Bag<T>::map<U>(self, f: fn(T) -> U)`), never shadow one (`togi/invalid-method-receiver`); specialized receivers (`fn Bag<Int>::sum(self)`) keep plain types |
| Custom enum tag key | `{ kind: 'Image', ... }` | `#[tag('kind')] enum Asset { ... }` |
| Class instantiation (JS FFI) | `new URL('https://example.com')` | `new URL('https://example.com')` (`new` is extern-only) |

---

## 5. Control Flow, Patterns & Loops

`if` and `match` are expressions; `match` is exhaustively checked.

```ts
// TypeScript
const label = n > 0 ? 'pos' : 'non-pos'

let area: number
switch (shape.type) {
  case 'Circle':
    area = Math.PI * shape.radius ** 2
    break
  case 'Empty':
    area = 0
    break
  case 'Rect':
    area = shape.width * shape.height
    break
}

for (let i = 0; i < 5; i++)
  process(i)
for (const x of xs)
  process(x)
```

```togi build
// togi
struct User { name: String }
enum Shape {
  Circle { radius: Number },
  Rect { width: Number, height: Number },
  Empty,
}
fn findUser(id: Int) -> Option<User> =
  if id == 0 { None } else { Some(User { name: 'Ada' }) }
fn process(x: Int) { console.log(x) }

let n = 1
let id = 1
let shape = Shape::Circle { radius: 2 }
let xs = [1, 2, 3]

let label = if n > 0 { 'pos' } else { 'non-pos' }

let area = match shape {
  Circle { radius } => Math.PI * radius ** 2,
  Rect { width, height } => width * height,
  Empty => 0,
}

fn firstUser() -> Option<String> {
  let Some(user) = findUser(id) else { return None }   // refutable let-else
  Some(user.name)
}

for i in 0..5 { process(i) }                         // exclusive; 0..=5 is inclusive
for x in xs { process(x) }
let squares = (1..=4).map(n => n * n)                // ranges are values
console.log(label, area, squares, firstUser())
```

Plain `let` needs an irrefutable pattern (one matching every value): a refutable one (`let Some(x) = opt`) is an error — use `let ... else`, `if let`, or `match`. A `-> ()` body, an `if`/`match` branch in `()` position, and a handler clause for a `()` operation may end in a value of any type; it is discarded. A tail `if` without `else` at the end of an inferred-return function or closure types as `()` (diverging `return`/`panic` branches included); in a value position (`let x = if cond { 1 }`) or against a concrete non-`()` return type it is still an error.

```togi build
let mut counts: Map<String, Int> = Map::new()
counts.set('ada', 3)
for (name, count) in counts { console.log(name, count) }  // typed (String, Int) entries
let pair = ('a', 1)
console.log(pair.0, pair.1)                            // Rust-style tuple indexing (not pair[0])
struct UserId(String)
console.log(UserId('u-1').0)                           // .0 on a newtype is its payload

fn classify(value: Unknown) -> String = match value {
  Int(n) => `int ${n}`,   // Number.isSafeInteger semantics
  _ => 'other',
}
console.log(classify(42))
console.log(classify(1.5))
```

---

## 6. Collections

Native JavaScript `Array`, `Map`, `Set` — zero wrapper runtime, with structural `==`.

| Concept | TypeScript | togi |
| --- | --- | --- |
| Array type | `number[]` / `Array<number>` | `Array<Int>` |
| Tuple | `[number, string]` | `(Int, String)` |
| Map | `new Map<string, number>([['a', 1]])` | `Map::new()` or `Map::new([('a', 1)])` (plain `new Map(...)` is `togi/habit-new-collection`) |
| Set | `new Set<number>([1, 2])` | `Set::new()` or `Set::new([1, 2])` (plain `new Set(...)` is `togi/habit-new-collection`) |
| Structural equality | manual deep-equal helper | `[1, 2] == [1, 2]`, `Set::new([1, 2]) == Set::new([1, 2])` |
| Checked index | `xs[i]` is `undefined` out of range | `xs[i]` panics out of range (`Array`/`JsArray`; elided in `for i in 0..xs.length` when not mutated); `xs.at(i)` stays `Option<T>` |
| Sort by `Ord` | `xs.sort()` (string order!) | `xs.sort()` / `xs.toSorted()` with no comparator order by `Ord`: `[10, 9, 1].toSorted()` is `[1, 9, 10]` |

---

## 7. Nullability & Errors (`Option`, `Result`, `?`, `.try`)

No `null`, no `?.`, no `??`, no `try { ... } catch`.

```ts
// TypeScript
const loadName = async (url: string): Promise<string | undefined> => {
  try {
    const res = await fetch(url)
    const data = await res.json()
    return typeof data?.name === 'string' ? data.name : undefined
  }
  catch {
    return undefined
  }
}
```

```togi build
// togi
export fn loadName(url: String) -> Result<String, String> with Async + Js {
  let res = fetch(url).await.try.mapErr(_ => 'fetch failed')?
  let raw = res.json().await.try.mapErr(_ => 'invalid json')?
  let parsed = decode::<{ name: String }>(raw)?
  Ok(parsed.name)
}
```

| Concept | TypeScript | togi |
| --- | --- | --- |
| Optional value | `T \| undefined` | `Option<T>` (`Some(v)` / `None`; flat `v` / `undefined` at runtime) |
| Fallback value | `opt ?? fallback` | `opt.unwrapOr(fallback)` or `match opt { Some(v) => v, None => fallback }` |
| Map optional | `user?.city` | `user.map(u => u.city)` |
| Parse an integer | `parseInt(s, 10)` | `Int::parse(s)` → `Option<Int>` (strict base-10 safe integer: no whitespace, decimals, `+` prefix, or out-of-range values); `Int::from(n)` narrows a `Number` |
| Effectful combinator callback | `opt.map(async x => …)` | `opt.map(load).await`: `map`/`mapErr`/`andThen`/`orElse`/`unwrapOrElse` callbacks may perform `Async`, `Js`, handled `fn`, `ctl`, or `<e>` effects, like `Array` methods |
| Catch JS throw | `try { JSON.parse(s) } catch (e) { ... }` | `JSON.parse(s).try` → `Result<Unknown, Unknown>` |
| Early error return | `if (!r.ok) return r` | `r?` (works on both `Option` and `Result`) |
| Unrecoverable bug | `throw new Error('bug')` | `panic('bug')` / `unreachable()` |

---

## 8. Decoding Untrusted Data (No `isRecord` Slop)

Instead of `as unknown as User` or hand-written `isRecord` type guards:

```ts
// TypeScript (manual or Zod)
const raw: unknown = JSON.parse(text)
const user = UserSchema.parse(raw)
```

```togi build
// togi — derived nominal codec
#[derive(Decode, Encode, Eq, Inspect)]
export struct User { id: Int, name: String, email: Option<String> }

let text = '{"id": 1, "name": "Ada", "email": null}'
let user: Result<User, String> = User::decode(JSON.parse(text))

// togi — inline structural decode (no throwaway struct needed)
let payload = decode::<{ id: Int, name: String }>(JSON.parse(text))
```

---

## 9. Async & Algebraic Effects

No `async` keyword — using `.await` adds `Async` to the function's effect row automatically. Exported functions declare their effects with `with ...`.

```ts
// TypeScript
export const fetchUser = async (id: number): Promise<Response> => {
  return await fetch(`/users/${id}`)
}
```

```togi build
// togi — native effects (`Async`, `Js`)
export fn fetchUser(id: Int) -> Response with Async + Js =
  fetch(`/users/${id}`).await
```

```togi
// togi — `Task` runs closures concurrently (`Promise.all` → `all` / `allMap`)
fn load(id: Int) -> Int with Task + Async {
  sleep(50).await
  id
}

export fn loadAll(ids: Array<Int>) -> Array<Int> with Task + Async =
  allMap(ids, load).await
```

`spawn(() => load(1).await)` starts a task without waiting and needs no `.await`. The JavaScript entry supplies the handlers: `await loadAll([1, 2], defaultHandlers)` with `defaultHandlers` from `@togi-lang/std` (the real clock, network and event loop); `sumu test` supplies a seeded scheduler over virtual time and refuses `Net`. `race` settles with the first task to settle, as `Promise.race`.

```togi
// togi — `handle` replaces `Clock`, `Console`, `Net` or `Random` (not `Task`)
fn stamp(label: String) -> String with Clock = `${label} at ${now()}`

let fixed = handle stamp('built') { now() => 0 }
```

```togi build
// togi — user-defined `fn` effect (compiles to evidence passing, no runtime)
effect Log {
  fn log(message: String) -> ()
}

export fn greet(name: String) -> String with Log {
  Log::log(`hello ${name}`)
  `hi ${name}`
}

let out = handle greet('togi') {
  log(msg) => { /* capture or ignore in tests */ },
}
```

```togi build
// togi — `ctl` effect with abort or one-shot `resume`
effect Raise {
  ctl raise(msg: String) -> Never
}

fn check(ok: Bool) -> Int with Raise = if ok { 42 } else { Raise::raise('boom') }

let value = handle check(false) {
  raise(_) => -1,
}
```

---

## 10. Contracts, Refinements & Verification (ADR-0029)

Specifications are pure togi `Bool` expressions — checked by Z3 SMT (`sumu verify`) with automatic runtime assertion fallback when unproven.

```togi build
export type NonNeg = Int where 0 <= self

#[requires(valid: min <= max)]
#[ensures(bounded: min <= result && result <= max)]
export fn clamp(value: Int, min: Int, max: Int) -> Int =
  if value < min { min } else if value > max { max } else { value }
```

```bash
sumu verify src/math.tg --strict              # prove with Z3 or fail on unproven/counterexample
sumu verify src/math.tg --emit-smt out/smt    # dump .smt2 obligations
sumu verify src/math.tg --emit-lean out/lean  # dump Lean 4 theorems + axioms.json
```

For concurrent state machines, `@togi-lang/std` provides `exploreModel` and `exploreInterleavings` (deterministic BFS invariant checking with minimal counterexample traces).

---

## 11. JSX (`.tgx`)

Component props and effect rows are type-checked; `jsxImportSource` is read from the nearest `tsconfig.json` (default `react`).

```togi build
struct Props { title: String }

export fn Badge(props: Props) -> Jsx = <span>{props.title}</span>

export fn App() -> Jsx = <Badge title="togi" />
```

JS globals are recognized by their bare names — the MDN Web APIs (`CSS`, `Intl`, `Temporal`, `Worker`, `BroadcastChannel`, `WebSocket`, the typed arrays, Web Audio (`AudioContext`, `GainNode`), Canvas2D/WebGL (`CanvasRenderingContext2D`, `WebGLRenderingContext`), WebRTC (`RTCPeerConnection`, `MediaStream`), and DOM event/element classes (`MouseEvent`, `HTMLCanvasElement`, `SVGElement`), etc.) and the runtime globals `Bun`/`Deno` included — with no `globalThis.` workaround. `import.meta` is an `Extern` expression performing `Js`, including in statement position: `new URL('./worker.mjs', import.meta.url)`. Unannotated callback parameters passed directly to `Extern` calls, `new`, or intrinsic/`Extern` JSX attributes — or assigned to `Extern` members (`channel.onmessage = e => …`, `pc.onicecandidate = e => …`) — infer from the callback body when it pins them (`x => x + 1`) and otherwise bind to `Extern`, so no fake structural annotations are needed on JS/DOM/framework callbacks; untyped or absent-package JS callbacks do not trigger shadow TS7006, while `.d.ts` files, when installed, still contextually type them.

---

## 12. Modules, Testing & CLI

| Task | TypeScript / Node ecosystem | togi / sumu |
| --- | --- | --- |
| Import / export | `import { a } from './m.js'` / `import type { T }` | `import { a, T } from './m.tg'` (no `import type`) |
| Build `.js` + `.d.ts` | `tsc` | `sumu build <path> [--out-dir dir] [--watch]` (compiler-only: `togi build <path> [--out-dir dir]`) |
| Type-check | `tsc --noEmit` | `sumu check <path> [--types] [--json]` (compiler-only: `togi check <path> [--types] [--json]`) |
| Run directly | `tsx file.ts` | `sumu run <file.tg> [args...]` |
| Unit & property tests | `vitest` + `fast-check` | `#[test] fn name() { inspect(got, 'expected') }` / `#[test] fn prop(x: Int) -> Bool = ...` → `sumu test <path> [--filter pat]` |
| Formal verification | external SMT / TLA+ | `sumu verify <path> [--strict] [--only prefix] [--emit-smt dir] [--emit-lean dir]` |
| Find the origin of an effect | — | `sumu why <path> [<file>#]<symbol> [--effect <Name>] [--all] [--json]` |
| Format | `prettier` / `dprint` | `sumu fmt [--check] [--stdin] <path>...` |
| Lint (incl. anti-slop) | `eslint` / `oxlint` | `sumu lint [--json] [--deny-warnings] <path>...` (suppress with `#[allow('rule', reason: '...')]`) |
| Language server | `tsserver` | `sumu lsp` |
| Codemods | `jscodeshift` | `sumu migrate <name> [--check] <path>...` |
