# togi syntax reference

togi compiles `.tg` and `.tgx` files to JavaScript (JS). A TypeScript
declaration file (`.d.ts`) is a file that gives TypeScript the types of
a JS file; `togi build` writes one alongside each `.js` file (as
`<stem>.d.ts`), so TypeScript users consume the result without knowing
togi exists (ADR-0001). A `.tg` file is a module: one file, one unit of
code that other files can import from.

This page is for a TypeScript or Rust programmer who meets togi for the
first time. Each code block shows one form.

Code blocks have three kinds:

- A block marked `togi build` compiles today, with no diagnostics. A
  diagnostic is a compiler error or warning message.
- A block marked `togi` only parses. The syntax is legal togi, but the
  compiler does not build it yet. The table at the end says which is
  which.
- A block marked `togi error` fails on purpose. It shows a common
  mistake from TypeScript or Rust, and the compiler reports it.

A test checks every block in this page, so the examples cannot go
stale. See "What the compiler supports today" at the end for the full
list, and the architecture decision records (ADRs) in `docs/adr/` for
the reasons behind each rule.

## Bindings

A binding is a name bound to a value. `let` makes a binding that
cannot be changed: neither the name nor anything inside its value.
`let mut` makes a binding that can. `_` binds and throws the value
away.

```togi build
let name = 'Ada'
let mut count = 1
count = count + 1
count += 1
let (first, second) = (1, 2)
console.log(`${name} ${count} ${first} ${second}`)
```

A type annotation after the name is allowed, and the compiler
checks it: a value of the wrong type is a compile error (see
Type checking below). Assignment is a
statement, never a value: `x = 1` cannot sit inside an expression.
Besides `=` there are `+=`, `-=`, `*=`, `/=`, and `%=`. There is no
`++` or `--`; write `x += 1`. A later `let` with the same name
shadows the earlier one. Shadowing means the new binding hides the
old one in the code after it.

Every write needs a `mut` name (ADR-0006). A write is an assignment
to the name (`count = 2`), to a field (`cart.n = 1`) or to an index
(`xs[0] = 7`), or a call of a mutating method on a core collection
(`xs.push(1)`, also `pop`, `sort`, `set`, `add` and the others of
ADR-0024). With `let mut cart` all writes along a path of fields and
indexes from `cart` are legal, such as `cart.items.push(1)` and
`cart.rows[0].n = 2`:

```togi build
struct Cart { items: Array<String>, total: Number }
let empty = Cart { items: [], total: 0 }
let mut cart = empty
cart.items.push('pen')
cart.total = 2.5
console.log(empty.items.length)
let mut grid = [[1], [2]]
let before = grid[0]
grid[0].push(9)
console.log(before.length)
```

Values never alias: after `let mut cart = empty`, a write to `cart`
does not change `empty`, and after `let before = grid[0]`, a write to
`grid` does not change `before`. The compiler makes the copies this
needs.

Parameters, a plain `self`, `for` variables and names in patterns
cannot be written, like a plain `let`:

```togi error
struct Point { x: Int }
let p = Point { x: 1 }
p.x = 2
fn reset(q: Point) {
  q.x = 0
}
for r in [p] {
  r.x = 3
}
```

Write `mut` before a parameter or pattern name to change it as a
local copy; the caller's value stays the same. A method's receiver is
no exception: `mut self` is a mutable local copy, so writes inside
the method never change the caller's value (see Methods). To change
the elements of an array, loop over its indexes, or build a new array
with `map`:

```togi build
struct Counter { n: Int }
fn Counter::bump(mut self) -> Counter {
  self.n += 1
  self
}
let counter = Counter { n: 1 }
let bumped = counter.bump()
console.log(counter.n)
console.log(bumped.n)
```

```togi build
struct Point { x: Int }
fn moved(mut q: Point) -> Point {
  q.x += 1
  q
}
let mut points = [Point { x: 1 }, Point { x: 2 }]
for i in 0..points.length {
  points[i].x += 1
}
console.log(points.map(moved).length)
```

A path ends at a call, so `m.get(k).push(v)` is an error. Get the
entry, change it, and set it back:

```togi build
let mut groups: Map<String, Array<Int>> = Map::new()
groups.set('a', [1])
if let Some(mut group) = groups.get('a') {
  group.push(2)
  groups.set('a', group)
}
console.log(groups.get('a').unwrapOr([]).length)
```

`Ref<T>` and values from JavaScript are references. Writing a field
or index of a JavaScript value (`Extern`, `JsArray`, `JsMap`) needs
no `mut` — `let el = document.querySelector('div')` then
`el.textContent = 'hi'` is legal, and the write performs `Js`.
Rebinding the name itself still does, so `let mut el` is needed for
`el = other`, and a plain local binding still needs `mut` for any
write along its path.

A closure may read a `let mut` binding from an enclosing function
or the module, but it cannot write to it (ADR-0006): neither
rebinding it (`count = 1`) nor writing through it (`count.items.push(1)`).
The same holds for a `fn`, a method, a local `fn` and a handler
clause writing to a `let mut` declared outside that body, at module
level as well. Top-level statements of the module itself may write
a top-level `let mut`, also inside top-level `if`, `for`, `while`
and `match` blocks. Return the new value, or keep shared state in
a `Ref<T>` and change it with `set`/`update`.

```togi error
let mut count = 0
let inc = () => {
  count = count + 1
}
```

## Functions and closures

A function is declared with `fn name(params)`. With `= expr` the body
is one expression. With `{ ... }` the body is a block, and the value
of a block is its last expression.

```togi build
fn double(x: Int) -> Int = x * 2

fn label(x: Int) {
  let doubled = double(x)
  `value: ${doubled}`
}

console.log(double(21))
console.log(label(3))
```

`-> Type` is the return type. A `:` return type is a TypeScript
habit; the compiler rejects it and suggests `->`. Named functions
declare their parameter types: a parameter without one is
`togi/missing-annotation`, with a fix that inserts the type when
the body determines it. An exported expression-body function
must also write `-> Type`; without one it is
`togi/missing-return-type`, again with a fix when the return
type can be inferred. An exported block-body function may
instead omit `-> ()` and defaults to `()` (its tail value, if
any, is discarded). A private
function may omit `-> Type`: the compiler infers it from the
body (a recursive private function must write one). Closures and
`let` bindings are inferred throughout. The unit type `()` is
the type with one value, written `()`; a block whose last item
is a statement returns JS `undefined` when called, which is the
runtime form of `()`. Where a `()` value is expected — a `-> ()`
function body, an `if` or `match` branch in `()` position, or a
handler clause for a `()` operation — a trailing value expression of
any type is simply discarded instead of leaking out as the result:
`fn f() -> () { 42 }` compiles and `f()` is `undefined`. Functions
can call themselves (recursion).

```togi build
fn discard() -> () { 42 }
fn label2(flag: Bool, mut xs: Array<Int>) -> () {
  if flag { xs.push(1) } else { xs.push(2) }
}
fn describe2(n: Int) -> () = match n {
  1 => 'one'
  _ => 'other'
}
console.log(discard())
console.log(describe2(1))
```

A closure is an arrow function value, written as in TypeScript:
`x => body`, `(a, b) => body`, `(x: Int) => body`, or `() => body`.
One plain parameter needs no parentheses. A `{` right after `=>`
starts a block body, like a match arm, so a record body is written
`x => ({ ... })`. The body extends as far as possible, pipes
included, and a newline right after `=>` continues the line.
Closures declare no return type or effect row; their
types are inferred from the body and from where they are used.

```togi build
let inc = x => x + 1
let greet = (name: String) => {
  `hi ${name}`
}
console.log(inc(41))
console.log(greet('Ada'))
```

A parameter may be a pattern (see Patterns below), not only a name:
`fn f((a, b): (Int, Int))`, `({ name }) => name`, `mut x`. The
pattern must match every value of the parameter type — an
irrefutable pattern — or it is `togi/refutable-parameter`: write a
plain name and `match` inside instead. A method's `self` is a plain
name (optionally `mut self`, a mutable local copy — see Methods). A
named function still needs an annotation on every
parameter, pattern or not; a closure takes its pattern's type from
where it is used. There are no optional parameters and no default
parameter values today.

```togi build
fn sumPair((a, b): (Int, Int)) -> Int = a + b
console.log(sumPair((19, 23)))
let nameOf = ({ name }) => name
console.log(nameOf({ name: 'Ada' }))
```

A call with `_` as a whole argument captures it: `f(a, _)` is a
one-parameter closure `x => f(a, x)`, as in Gleam. At most one `_`
per call (`togi/multiple-captures`); a whole-argument hole is not
under a spread and not in `new`. It works for plain, method,
qualified and constructor calls, named hole included
(`Point { x: _, y: 0 }`). The closure's parameter type is the hole's
parameter type. The other arguments are evaluated on each call of
the closure, not once when it is created: `add(f(), _)` calls `f`
every time the closure runs.

```togi build
fn add(a: Int, b: Int) -> Int = a + b
let inc = add(1, _)
console.log(inc(41))
```

A `_` inside an argument expression captures that argument instead,
as in Scala: `users.map(_.name)` is `users.map(x => x.name)`, and
`items.filter(_.kind == 'summary')` filters with
`x => x.kind == 'summary'`. The `_` may be the root of a member,
method call, index, binary or composition expression (`_.trim()`,
`_[0]`, `_ * 2`, `10 - _`, `_.text >> trim`); it lifts the innermost
argument (or pipe segment, below), never the outer call — contrast
`add(1, _)`, where the whole argument lifts the call itself. At most
one `_` per lifted closure (`_ + _` is `togi/multiple-captures`),
and capture does not cross a block, closure or `match` boundary, nor
nest inside a record, array or template, where `_` stays an ordinary
unresolved name.

```togi build
let items = [
  { name: 'pen', kind: 'summary' },
  { name: 'book', kind: 'other' },
]
console.log(items.map(_.name))
console.log(items.filter(_.kind == 'summary').map(_.name))
console.log([1, 2, 3].map(_ * 2))
```

Two one-argument functions compose left to right with `>>`:
`trim >> toLowerCase` is `x => toLowerCase(trim(x))`. `>>` binds
tighter than `|>` and looser than calls and the binary operators, so
`lines.map(trim >> toLowerCase)` and `x |> f >> g` need no
parentheses, and a line may start with `>>` to continue a composition
(see Newlines). A composition is an ordinary closure value: it
carries the operands' effects and evidence, and its operands may be
constructors and method values as well as plain functions.

```togi build
fn inc(n: Int) -> Int = n + 1
fn double(n: Int) -> Int = n * 2
console.log([1, 2].map(inc >> double))
console.log(10 |> inc >> double)
```

Because a capture lifts only the innermost argument, a `_` inside
an inner call does not capture the outer call's parameter:
`items.map(addTax(0.2, _.price))` lifts `_.price` at `addTax`, so
`addTax` receives the closure `x => x.price` where it expects a
`Number`. The compiler reports that mismatch at the capture and
names this boundary. To feed a field of the outer callback's
parameter into an inner call, compose the capture with the call's
hole — `items.map(_.price >> addTax(0.2, _))` — or write the arrow
out: `items.map(item => addTax(0.2, item.price))`. Both forms
below mean the same thing.

```togi build
struct Item { name: String, price: Number }
fn addTax(rate: Number, price: Number) -> Number = price + price * rate
let items = [Item { name: 'pen', price: 10 }]
console.log(items.map(_.price >> addTax(0.2, _)))
console.log(items.map(item => addTax(0.2, item.price)))
```

```togi error
struct Item { name: String, price: Number }
fn addTax(rate: Number, price: Number) -> Number = price + price * rate
let items = [Item { name: 'pen', price: 10 }]
console.log(items.map(addTax(0.2, _.price)))
```

Generic parameters use `<T>`: the letter `T` stands for a type that
the caller chooses. A parameter may carry a built-in bound, written
`<T: Eq>`; several bounds join with `+`, as in `<T: Eq + Ord>`. The
built-in bounds are `Eq` (admits `==`/`!=` on `T`), `Ord` (admits
`<`, `<=`, `>` and `>=` on `T`, and comparator-free `sort`/`toSorted`
below), `Hash` (the built-in generic bound checked where a generic
`Set`/`Map` is instantiated; `#[derive(Hash)]` derives `Type::hash`)
and `Inspect`
(admits `T` in an untagged template interpolation, `` `${x}` ``). A
call that instantiates `T` with a type that does not satisfy a bound
is `togi/unsatisfied-bound`; a bound name that is not one of the
four is `togi/unknown-bound`. Bounds also work on the parameters of
a generic `struct`/`enum`. On a method, a bound on a receiver
type's generic parameter goes directly on the receiver —
`fn Bag<T: Inspect>::describe(self) -> String`,
`fn Pair<A: Eq + Ord, B: Hash>::check(self)` — in the same uniform
shape as `fn Bag<T>::empty()`; a specialized receiver (`Bag<Int>`,
`Box<Array<Int>>`) keeps plain types. A method's own `<...>` list
may only add new parameters (`fn Bag<T>::map<U>(self, f: fn(T) ->
U)`); naming a receiver parameter there shadows it and is
`togi/invalid-method-receiver`, which points at putting the bound
on the receiver instead.

```togi build
#[derive(Eq, Ord)]
struct Point { x: Int, y: Int }
fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)
fn larger<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }
fn show<T: Inspect>(x: T) -> String = `value=${x}`
fn uniq<T: Hash>(xs: Array<T>) -> Set<T> = new Set(xs)
console.log(contains([Point { x: 1, y: 2 }], Point { x: 1, y: 2 }))
console.log(larger(3, 9))
console.log(show(42))
console.log(uniq([1, 1, 2]).size)
console.log(Point::cmp(Point { x: 1, y: 2 }, Point { x: 1, y: 3 }))
```

`Hash` is only that generic bound: it does not make a concrete
`Set<Struct>` or `Map<Struct, V>` legal. Native JavaScript `Map`/`Set`
still compare structs, tuples and records by reference (ADR-0025), so a
concrete key type is checked by `togi/reference-key` and accepted only
when JavaScript compares it by value (see `Map` and `Set` below) —
even when the struct carries `#[derive(Hash)]`. Instantiating
`uniq<T: Hash>` with such a struct is rejected at the call site,
despite the bound being satisfied.

A bound written on a method receiver is in scope for the method
body, exactly as a bound on the type itself would be:

```togi build
struct Bag<T> { items: Array<T> }
fn Bag<T: Inspect>::describe(self) -> String = `${self.items}`
fn Bag<T: Eq>::contains(self, x: T) -> Bool = self.items.some(y => y == x)
fn Bag<T>::map<U>(self, f: fn(T) -> U) -> Array<U> = self.items.map(f)
console.log(Bag { items: [1, 2] }.describe())
console.log(Bag { items: [1, 2] }.contains(2))
console.log(Bag { items: [1, 2] }.map(n => n * 2))
```

```togi error
struct Bag<T> { v: T }
fn Bag::describe<T: Inspect>(self) -> String = 'x'
```

`#[derive(Ord)]` on a `struct` or `enum` orders its values field by
field (for an `enum`, by variant in declaration order, then by
fields), synthesizes `Type::cmp(a, b)`, and makes the type satisfy
`Ord`, so `<` and friends and comparator-free sorting work on it
directly. Without a derive or a bound, ordering a struct is a type
error, and `==` on one needs `#[derive(Eq)]` as before. Sorting
needs no `Ord` when a comparator is given: `xs.sort((a, b) => a.x -
b.x)` never asks for the bound.

`return expr` leaves the function early with a value. `return` with
no value leaves with `()`.

A `fn` declaration may also appear inside a block. It is hoisted
within its block — callable before its line and mutually recursive
with its sibling `fn`s — and captures reads of outer bindings like
a closure, so it may read an outer `let mut` but not write to it
(ADR-0006). The annotation rules are those of a private function:
parameter types are required, and the return type is inferred
unless the function is recursive. A local `fn` cannot be exported.

```togi build
fn demo() -> Int {
  let a = fact(5)
  fn fact(n: Int) -> Int = if n <= 1 { 1 } else { n * fact(n - 1) }
  a
}
console.log(demo())
```

`return`, `break`, and `continue` are also expressions. Their type
is `Never`: the type with no values, for code that never produces
one. A `Never` expression can be a `match` arm body or an `= expr`
body, so the early-exit idiom needs no braces:

```togi build
fn check(result: Result<Int, String>) {
  match result {
    Ok(value) =>
      value + 1
    Err(error) => return Err(error)
  }
}
console.log(check(Ok(41)))
```

`x => return x` is pointless but legal, for the same reason. In
any other expression position a `Never` expression is flattened to
the statement it stands for.

## Strings

There are two string forms. A plain string uses single quotes and
never interpolates: `{` and `}` are ordinary characters, so JSON
text like `'{"a": 1}'` is just a string. A template literal uses
backticks (JavaScript's syntax) and interpolates `${expr}`; it may
span lines, and templates can nest inside an interpolation.

```togi build
fn up(text: String) = text
let name = 'Ada'
console.log(`hi ${name}`)
console.log(`hi ${up('ada')}`)
```

A template literal directly after a tag expression is a tagged
template: `sql`SELECT ${id}``, `` styled.div`color: ${c};` ``,
`` String.raw`\d+` ``. The tag receives the literal chunks as
strings and the interpolated values themselves — no `Inspect`
formatting is applied, and `` String.raw`…` `` keeps backslashes
raw.

The escape character is `\`. An escape writes a character that
cannot be written directly. The known escapes are:

| Escape | Writes |
|---|---|
| `\n` | a line break |
| `\r` | a carriage return |
| `\t` | a tab |
| `\0` | a NUL character |
| `\b` | a backspace |
| `\f` | a form feed |
| `\v` | a vertical tab |
| `\'` | a single quote |
| `\"` | a double quote |
| `\\` | a backslash |
| `\xNN` | the character with hex code `NN`, for example `\x41` |
| `\uNNNN` | the Unicode character with hex code `NNNN` |
| `\u{...}` | the Unicode character, for example `\u{41}` writes `A` |

```togi build
console.log('it\'s')
console.log('tab\there')
console.log('A is \u{41}')
console.log('json: {"a": 1}')
```

An unknown escape is an error, so `'\d'` fails instead of silently
becoming `d`. Write `\\d` for a literal backslash and a `d`, or use
`String.raw` for a regular-expression pattern.

```togi error
console.log('\d')
```

A plain string ends on the line it starts. Use `\n` for a line break
inside a plain string. There are no regular-expression literals today:
write a pattern as a string, for example `new RegExp('\\d+')`.

```togi build
console.log(JSON.parse('{"a": 1}'))
console.log(new RegExp('\\d{2,3}').test('a12'))
console.log('it\'s {fine}')
```

A backtick template may span lines; its line breaks are part of the
value (with the usual JavaScript line-terminator normalization).

```togi build
let name = 'you'
let poem = `
roses are red
for ${name}`
console.log(poem)
console.log(String.raw`
{"a": 1}`)
```

For an untagged template, an interpolation is formatted like
JavaScript's template literals, except values of a non-scalar type
go through their `Inspect` evidence instead of printing
`[object Object]`; interpolating a type without `Inspect` is an
error (`togi/unsatisfied-bound`). On a type parameter the bound is
written on the parameter — `` `${x}` `` needs `<T: Inspect>` — and
scalars (`Int`, `String`, …) satisfy `Inspect` without any derive. A
tagged template imposes no such bound: values pass to the tag as
they are.

```togi build
#[derive(Inspect)]
struct Point { x: Int, y: String }
fn showPoint(p: Point) -> String = `point=${p}`
fn showValue<T: Inspect>(x: T) -> String = `value=${x}`
console.log(showPoint(Point { x: 1, y: 'a' }))
console.log(showValue(42))
```

```togi error
struct Point { x: Int }
fn showPoint(p: Point) -> String = `point=${p}`
console.log(showPoint(Point { x: 1 }))
```

```togi error
let css = `.btn ${ display }`
```

## Numbers

There is one number type, `Number`. `Int` is a refinement of it: an
`Int` is a `Number` that is known to be a whole number. `BigInt` is
a separate type, as in JS. Underscores in a literal are ignored, so
`1_000` is one thousand.

```togi build
fn show(value: Unknown) = console.log(value)
show(42)
show(1_000)
show(3.25)
show(1e-9)
show(0xFF)
show(0o17)
show(0b1010)
show(10n)
```

`==` on numbers is SameValueZero: `NaN == NaN` is true, and
`0 == -0` is true. Writing `x == x` or `x != x` on a `Number` or
`Int` name is therefore a trap — the classic `n != n` NaN test is
always false here — so the compiler warns with
`togi/nan-self-comparison` (a warning, not an error) and points at
`Number.isNaN(x)`, which is how the test is written. `NaN` is the JS
value for "not a number"; `Infinity` is the JS value for a number
too large to write as a literal. `===` and `!==` are not togi
syntax: write `==` and `!=`.

```togi error
console.log(1 === 1)
```

`**` is exponentiation, as in JS. It is right-associative
(`2 ** 3 ** 2` is `2 ** (3 ** 2)`, which is 512) and binds tighter
than `*`. As in JS, a unary expression cannot sit on its left:
`-2 ** 2` is an error, so write `(-2) ** 2` or `-(2 ** 2)`. A unary
right operand is fine: `2 ** -1` is 0.5.

```togi build
console.log(2 ** 3 ** 2)
console.log(2 * 3 ** 2)
console.log((-2) ** 2)
console.log(2 ** -1)
```

`Int::from(n: Number) -> Option<Int>` narrows a `Number` to an
`Int` when it is a safe integer, and is a failure (`None`) otherwise.
`Int::parse(s: String) -> Option<Int>` parses a string the strict
way: an optional `-`, then digits, and nothing else — whitespace,
decimals, scientific notation, a `+` prefix, trailing characters and
out-of-safe-range integers are all `None`:

```togi build
console.log(Int::from(42).unwrapOr(0))
console.log(Int::from(1.5).unwrapOr(-1))
console.log(Int::parse('-42').unwrapOr(0))
console.log(Int::parse(' 42').unwrapOr(-1))
console.log(Int::parse('+42').unwrapOr(-1))
console.log(Int::parse('1.5').unwrapOr(-1))
console.log(Int::parse('9007199254740993').unwrapOr(-1))
```

## Records, arrays, and tuples

A record is a set of named fields in braces. A field with no value
is shorthand: `{ name }` means `{ name: name }`. A field name can
also be a string, as in `{ 'Content-Type': 'json' }`.

An array is a list of values in square brackets. A tuple is a fixed
list of values in parentheses; at runtime a tuple is a JS array, so
`(1, 'a')` becomes `[1, 'a']`. `(x)` is grouping, not a tuple.
`(1,)` is a one-element tuple. `()` is the unit value.

```togi build
let user = { name: 'Ada', age: 36 }
let scores = [1, 2, 3]
let pair = (user.name, scores[0])
console.log(user.name)
console.log(pair.1)
console.log({ user }.user.name)
```

Member access uses `.` (`user.name`). Indexing uses `[ ]`
(`scores[0]`). Tuples use Rust-style numeric members (`pair.1`,
`pairs[0].0`, `nested.0.1`); `pair[1]` on a tuple is an error whose
fix rewrites it to `pair.1`, and an out-of-range index (`pair.2` on a
2-tuple) is a type error. Types and values are in separate namespaces, so the
type `String` and the JS global `String` never clash.

Indexing an `Array<T>` (or `JsArray<T>`) with `xs[i]` is checked:
an out-of-range index — negative, or at or past `xs.length` —
panics (`index out of bounds`) instead of yielding `undefined`, for
reads and writes alike. Use `xs.at(i)` when absence is expected: it
stays `Option<T>` and never panics. The check is elided only inside
a `for i in 0..xs.length` loop over an array the loop body does not
write, where the index is in range by construction.

```togi build
let xs = [10, 20, 30]
let mut total = 0
for i in 0..xs.length {
  total = total + xs[i]
}
console.log(xs[1])
console.log(total)
console.log(xs.at(9).unwrapOr(0))
```

Sorting an array needs no comparator when the element type
satisfies `Ord`: `sort()` sorts in place (it is a mutating method,
so the binding must be `mut`), `toSorted()` returns a sorted copy,
and both order by `Ord` rather than JavaScript's default string
conversion — `[10, 9, 1].toSorted()` is `[1, 9, 10]`, never
`[1, 10, 9]`. An element type without `Ord` is
`togi/unsatisfied-bound` unless a comparator is passed.

```togi build
let mut xs = [10, 9, 1]
xs.sort()
console.log(xs)
console.log([10, 9, 1].toSorted())
fn sorted<T: Ord>(items: Array<T>) -> Array<T> = items.toSorted()
console.log(sorted(['pear', 'apple']))
```

`Map` and `Set` are the JavaScript collections, built with
`Map::new()` and `Set::new()`. A key must have a type that
JavaScript compares by value: `String`, `Number`, `Int`, `Bool`,
`BigInt`, a literal, a union of these, a struct with one unnamed
field of such a type (`struct UserId(String)`), an `enum` whose
variants carry no data, or an `Option` of one of these. Values
from JavaScript (`Extern`) are also allowed and compare by
reference. Any other key type is an error, `togi/reference-key`:
two structs or tuples can be `==` and still be two keys. This holds
even for a struct with `#[derive(Hash)]`: `Hash` is the built-in
generic bound (and `#[derive(Hash)]` derives `Type::hash`), checked
where a generic `Set`/`Map` is instantiated, but it cannot change
how native JavaScript `Map`/`Set` compare concrete keys — only the
value-compared types above are accepted. Use a string that
identifies the value:

```togi build
struct Point { x: Int, y: Int }
let p = Point { x: 1, y: 2 }
let mut names: Map<String, String> = Map::new()
names.set(`${p.x},${p.y}`, 'start')
console.log(names.get('1,2').unwrapOr('none'))
```

```togi error
let mut seen: Set<(Int, Int)> = Set::new()
seen.add((1, 2))
```

The `Array` methods `includes`, `indexOf`, and `lastIndexOf`
compare in the same way and reject the same element types. Write
`xs.some(x => x == value)` or `xs.findIndex(x => x == value)`.

## Spread

Spread copies elements. `...` in a record makes a new record with
the fields of the old one, with later fields replaced. The base
record is unchanged. Spread in an array adds elements. Spread in a
call passes array elements as arguments.

```togi build
let base = { a: 1, b: 2 }
let updated = { ...base, b: 3 }
console.log(JSON.stringify(updated))
console.log(JSON.stringify(base))
console.log([...[1, 2], 3])
fn join(a: Int, b: Int, c: Int) = a + b + c
console.log(join(...[1, 2, 3]))
```

Rust writes `{ ..base }` here. togi rejects it and suggests `...`.

Spread also updates a struct value in its construction: one leading
spread copies the other fields, and later named fields replace them.
`Point { ...p, x: 5 }` emits `{ ...p, x: 5 }`, and `p` is unchanged.
There is at most one spread, and it must be first. The spread value
is a struct or a record that has every field not written after it,
each with a fitting type; a missing or ill-typed one is an error. A
spread in an enum-variant or single-field constructor is an error,
because a variant update would copy its tag.

```togi build
struct Point { x: Number, y: Number }
let p = Point { x: 1, y: 2 }
let moved = Point { ...p, x: 5 }
console.log(JSON.stringify(moved))
console.log(JSON.stringify(p))
```

## Braces

Braces mean different things in different positions:

| Position | Meaning |
|---|---|
| after `=` or in an expression, `{ ... }` | a record |
| after a constructor name, `Point { ... }` | named-field construction |
| as a function body, loop body, or `if` body, `{ ... }` | a block |
| right after `handle`, `handle { ... } { ... }` | a block subject |
| right after `=>` (a `match` arm or an arrow closure body), `{ ... }` | a block |

In ordinary expression position `{ ... }` always starts a record;
there is no bare block expression and no `do { ... }` keyword,
except directly after `handle` (`handle { ... } { ... }`), where
`{ ... }` opens a statement block subject (a record literal as the
`handle` subject is written `handle ({ ... }) { ... }`, just like
a record after `=>`). A bare struct literal is not allowed
directly in an `if`, `while`, `for`, `match`, or `handle` header
expression, where its `{` would clash with the body block:
parenthesize it, as in `(Point { x: 1, y: 2 })`. A record after
`=>` must be wrapped in parentheses, as in JS arrow functions that
return an object. When another multi-statement computation needs
its own scope or a postfix operator such as `.try`, extract a
local `fn` or use `(() => { ... })()`; a record that holds
statements is an error. `do`, `requires`, and `ensures` are
ordinary identifiers, not keywords.

```togi build
fn box() = { x: 1 }
fn three() { 42 }
fn total() {
  let price = 10
  price + 2
}
let wrapped: Result<Int, Unknown> = (() => {
  let price = 10
  price + 2
})().try
console.log(JSON.stringify(box()))
console.log(three())
console.log(total())
console.log(JSON.stringify(wrapped))
```

```togi build
fn wrap(result: Result<Int, Unknown>) = match result {
  Ok(value) => ({ value: value })
  Err(_) => ({ value: 0 })
}
console.log(JSON.stringify(wrap(Ok(3))))
```

## `if`

`if` is an expression: it produces a value and can be bound with
`let`. `else` can sit on the line after the closing `}`. Used as a
value, an `if` needs an `else`: without one the untaken path
produces `undefined`, not the then-branch value, so the compiler
rejects it (`togi/type-mismatch`) — `let x = if cond { 1 }` is an
error. As a statement, where the value is thrown away, no `else` is
needed. The same holds at the tail of an inferred-return function
or closure, where the expected type is `()`: a tail `if` without
`else` types as `()` and the then-branch value is discarded, even
when the branch diverges with `return` or `panic`. An expected
concrete non-`()` return type still rejects it:

```togi build
fn sign(x: Int) {
  if x > 0 {
    'positive'
  } else if x == 0 {
    'zero'
  }
  else {
    'negative'
  }
}
console.log(sign(1))
console.log(sign(0))
console.log(sign(-1))
```

```togi build
fn maybeLog(flag: Bool) {
  if flag { console.log('on') }
}
fn bail(flag: Bool) {
  if flag { panic('off') }
}
maybeLog(true)
bail(false)
console.log('done')
```

```togi error
let x = if true { 1 }
console.log(x)
```

`if let pattern = expr { ... } else { ... }` runs the first block
only when the pattern matches (see patterns below). `let pattern =
expr else { ... }` is the same idea for a binding: the `else` block
must leave the function or loop (with `return`, `break`, or
`continue`).

```togi build
fn label(opt: Option<Int>) {
  if let Some(value) = opt {
    `got ${value}`
  } else {
    'none'
  }
}
fn heading(opt: Option<String>) {
  let Some(text) = opt else {
    return 'anon'
  }
  text
}
console.log(label(Some(1)))
console.log(label(None))
console.log(heading(Some('Ada')))
console.log(heading(None))
```

## `match` and patterns

A pattern is a shape that a value is tested against, with names
bound where the shape matches. A binding is any camelCase name: a
name that starts with a small letter. A PascalCase name (a name
that starts with a capital letter) in a pattern always names an
enum variant or a constant, never a new binding. A misspelled
variant is therefore an error, not a catch-all that binds
everything. `_` matches anything and binds nothing.

`match subject { arms }` is an expression. Each arm is
`pattern => body`. Arms are separated by line breaks; a comma
after an arm is allowed, so arms can also sit on one line. A line
that ends with `=>` continues on the next line, like a line that
ends with `=`: the body may start there. (In the example under
Functions, the `Ok(value)` arm's body starts on the line after its
`=>`.)

```togi build
fn sign(x: Int) = match x {
  0 => 'zero'
  -1 => 'minus one'
  _ => 'other'
}
console.log(sign(0))
console.log(sign(-1))
console.log(match 2 { 1 => 'one', _ => 'many' })
```

Pattern forms:

- A literal: `0`, `-1`, `'yes'`, `true`. A negative literal is its
  own arm, never glued to the arm above.
- A binding: `n` binds the whole value. With a guard, `n if n > 0`,
  the arm matches only when the guard expression is true. A guard
  can be any expression, including a type-predicate call (a
  function that tests a value and returns `true` or `false`).
- A variant or struct pattern: `Rect { width, height }` binds the
  fields named `width` and `height` (punning: the field name is
  used as the binding name). `Rect { width: w, height: h }` binds
  fields to other names. A bare name must be a field name; any
  other binding is written `field: name`. `Rect { width, .. }`
  ignores the rest of the fields. A single-field unnamed variant
  binds positionally in parentheses: `Some(x)`, `Circle(r)`,
  `UserId(raw)` bind the one field whatever the name is.
- A record pattern: `{ name, age: years, .. }`.
- A tuple pattern: `(a, b)`. A tuple is an array at runtime, so
  tuple patterns destructure arrays.
- An array pattern: `[first, second]`, `[only]`, `[]`, and
  `[first, ..rest]` with a rest binding, or `[first, ..]` to ignore
  the tail. An array pattern without rest also checks the length.
- An or-pattern: `1 | 2`, `Ok(value) | Err(value)`. Every
  alternative must bind the same names.
- A range pattern: `1..3` matches 1 and 2; `3..=5` matches 3, 4,
  and 5. The endpoints are literals.
- A type-test pattern: `String(s)`, `Number(n)`, `Int(n)`,
  `Bool(b)`, `Array(xs)`. These test the runtime type of a value, as
  when decoding an `Unknown` (an untrusted value whose type is not
  known). `Int(n)` is the integer test: it matches only whole
  numbers in the safe-integer range (`Number.isSafeInteger`
  semantics, the same test `Int::from` makes) and binds the value
  as an `Int`. A JavaScript class in scope works too, such as
  `Date(d)` or an imported one; any other name is an error.
- A numeric constant: `Number::NaN` and `Number::Infinity`. A bare
  `NaN` would bind a new name and match every value, so the
  qualified `::` form is required.

```togi build
enum Shape {
  Circle { radius: Number },
  Rect { width: Number, height: Number },
  Empty,
}
fn describe(shape: Shape) = match shape {
  Circle { radius } => `circle ${radius}`
  Rect { width, height } => `rect ${width} by ${height}`
  Shape::Empty => 'empty'
}
fn widthOf(shape: Shape) = match shape {
  Rect { width: w, .. } => w
  Circle { radius } => radius
  _ => 0
}
console.log(describe(Circle { radius: 1 }))
console.log(describe(Rect { width: 2, height: 3 }))
console.log(widthOf(Rect { width: 2, height: 3 }))
```

```togi build
fn classify(n: Int) = match n {
  1 | 2 => 'small'
  3..=5 => 'mid'
  6..10 => 'big'
  _ => 'other'
}
fn firstOf(xs: Array<Int>) = match xs {
  [] => 'empty'
  [only] => `one ${only}`
  [head, ..tail] => `head ${head}, tail ${tail.length}`
}
fn big(x: Int) = match x {
  v if v > 10 => 'big'
  _ => 'small'
}
fn kindOf(value: Unknown) = match value {
  String(text) => `string ${text}`
  Number::NaN => 'nan'
  Number(n) => `number ${n}`
  _ => 'other'
}
console.log(classify(4))
console.log(firstOf([7, 8]))
console.log(big(20))
console.log(kindOf(NaN))
```

```togi build
fn classifyValue(value: Unknown) = match value {
  Int(n) => `int ${n}`
  _ => 'other'
}
console.log(classifyValue(42))
console.log(classifyValue(1.5))
console.log(classifyValue('42'))
```

A `match` must cover every value of its subject type: a
non-exhaustive `match` is a compile error (`togi/non-exhaustive-match`)
naming the missing patterns, and an arm that earlier arms already
cover is a warning (`togi/unreachable-arm`). Enum variants, `Bool`,
tuples, records, and array lengths are checked exhaustively
(`[]`, `[only]`, and `[head, ..tail]` together cover every array);
`Number` and `String` literals are infinite domains, so they need a
catch-all arm. A subject of type `Unknown` or `Extern` (a value that
comes from JavaScript) always needs a catch-all `_` arm. A guarded
arm (`v if v > 0`) never counts towards covering.

Patterns appear in `let`, `match`, `if let`, `while let`, `let ...
else`, and `for`. A plain `let` requires an irrefutable pattern —
one that matches every value of the type, like a parameter
pattern: `let Some(x) = None` is an error (`togi/refutable-
parameter`, "refutable `let`"), because the names would otherwise
bind from an absent value. Handle the failing case with
`let ... else`, `if let`, or `match` instead. A `mut` name in a
pattern makes that binding mutable: `let (mut a, b) = pair`.

```togi error
fn heading(opt: Option<String>) -> String {
  let Some(text) = opt
  text
}
console.log(heading(None))
```

## Loops and ranges

`for pattern in expr { ... }` runs the block once per element.
`while expr { ... }` runs while the condition is true. `break`
leaves a loop; `continue` goes to the next round. `break` takes no
value, and loops have no labels. An endless loop is `while true`.
`break` and `continue` are `Never` expressions (see Functions), so
they can be a `match` arm body inside a loop:

```togi build
let mut total = 0
for i in 1..6 {
  match i {
    3 => continue
    5 => break
    _ => { total = total + i }
  }
}
console.log(total)
```

A range is `a..b` (the end is excluded) or `a..=b` (the end is
included). A range is legal in a `for` loop, in a pattern, and as a
value: `let r = 1..3` is an `Array<Int>` (see the support table).

```togi build
let mut total = 0
for i in 1..=3 {
  total = total + i
}
for [key, value] in [('a', 1), ('b', 2)] {
  console.log(`${key}=${value}`)
}
let mut n = 0
while n < 2 {
  if n == 1 {
    break
  }
  n = n + 1
}
console.log(total)
console.log(n)
```

Iterating a typed `Map<K, V>` binds each entry as a `(K, V)` pair,
typed — never `Unknown` — whether the entry is written as an array
pattern or a tuple pattern:

```togi build
let mut counts: Map<String, Int> = Map::new()
counts.set('ada', 3)
counts.set('ben', 4)
let mut total = 0
for [name, count] in counts {
  console.log(name)
  total = total + count
}
for (name, count) in counts {
  console.log(count)
}
console.log(total)
```

## Newlines and continuation

There are no semicolons. A line break ends a statement, unless:

- the break is inside brackets (`( )`, `[ ]`, or `{ }`), or
- the next line starts with a binary-only operator: `*`, `/`, `%`,
  `==`, `!=`, `&&`, `||`, `>`, `>=`, `|>`, `>>`, `.`, or `?`.

A line that starts with `<`, `+`, `-`, or `!` always starts a new
statement. That keeps a negative literal pattern (`-1 =>`) and a
closing JSX tag from gluing to the line above. To split an
arithmetic expression, end the line with the operator instead:

```togi build
let total = 1 +
  2 * 3
let xs = [1, 2]
  .map(x => x + 1)
  |> ys => ys.length
console.log(total)
console.log(xs)
```

A statement that starts with `+`, `-`, or `!` and does nothing is
an error, because it almost always means the line above was meant
to continue. An expression on the line after a bare `return` is an
error for the same reason: write `return value` on one line.

```togi error
let a = 1
let b = 2
let total = a
  + b
console.log(total)
```

Comments: `//` to the end of the line, and `/* ... */` for a block.
A documentation comment is `/** ... */` (TSDoc). Documentation
comments pass through unchanged into the emitted `.d.ts` declaration
file (ADR-0010, ADR-0001), so TypeScript users see them on hover.

```togi build
// A greeting.
/** Says hello.
 *
 * @example
 * ```
 * greet('Ada')
 * ```
 */
fn greet(name: String) = 'hi {name}'
console.log(greet('Ada'))
```

## Pipes

The pipe operator `|>` inserts the left value as the first
argument of the right side. `x |> f(a)` is `f(x, a)`. It is not
the `%` placeholder of the Hack-style proposal. The right side can
be a function name, a call, or a closure.

```togi build
fn sub(a: Int, b: Int) = a - b
console.log(10 |> sub(3))
console.log([1, 2] |> xs => xs.length)
```

A pipe can also fill a capture hole (see Functions and closures):
`x |> f(a, _)` puts `x` in the hole's position and emits the plain
call `f(a, x)` — no closure is created.

```togi build
fn sub(a: Int, b: Int) = a - b
console.log(10 |> sub(_, 3))
```

A pipe segment may also be a `_` placeholder expression: `xs |>
_.length` applies `x => x.length`, and the placeholder lifts only
that segment (see Functions and closures). A closure or lifted
segment applied to the piped value takes the piped value's type as
its parameter type, so both `|> _.map(…)` and `|> xs => xs.map(…)`
resolve their methods on the type of the value on the left.

```togi build
enum ContentPart { Text(String), Summary { text: String, kind: String } }
fn texts(parts: Array<ContentPart>) -> Array<String> {
  parts
    .filter(part => match part { Summary { text, kind } => true, Text(_) => false })
    |> _.map(part => match part { Summary { text, kind } => text, Text(_) => '' })
}
console.log(texts([Summary { text: 'hi', kind: 'summary' }]))
console.log([1, 2] |> xs => xs.map(n => n + 1))
```

A pipe can feed a `match` directly: `expr |> match { ... }` passes
the left value as the match subject, with no subject written. The
form works across lines, like any pipe. A `match` with no subject
anywhere else is an error.

```togi build
let label = 3
  |> match {
    1 => 'one'
    _ => 'other'
  }
console.log(label)
console.log(' summary ' |> _.trim())
```

An arrow closure body extends as far as possible, pipes included:
`1 |> a => a + 1 |> b => b * 2` reads as
`1 |> (a => (a + 1) |> (b => b * 2))`, so the second pipe is inside
the first closure's body and both closures apply in turn. A named
function's `= expr` body likewise extends as far as possible:
`fn g(x) = x |> f` pipes inside `g`.

```togi build
console.log(1 |> a => a + 1 |> b => b * 2)
```

## Types: `struct`, `enum`, and `type`

A type annotation names the type of a parameter, a binding, or a
return value. Types and values are separate namespaces.

`struct` declares a nominal record type: a record with a name of
its own. It compiles to a plain JS object with no tag. A one-field
struct is a newtype: the value itself at runtime. A branded type
keeps that value distinct, in types only, from the plain underlying
type: `struct UserId(String)` is `string & { readonly __togi_brand:
'UserId' }` in the emitted `.d.ts` (ADR-0021).

`enum` declares a nominal algebraic data type: a type with named
variants. A variant without data is its name as a string at
runtime (`'Empty'`). A variant with data is an object whose tag
field is `type` by default: `{ type: 'Circle', radius: 1 }`. A
variant with data holds its fields by name when there is more than
one field. A variant whose single field has no name stores it
under `value`: `Parse(String)` is `{ type: 'Parse', value: '…' }`
at runtime, in construction and in matching alike — never under
`'0'`.

`type` declares a structural alias: another name for a shape, with
no runtime form of its own. A structural record type is written
`{ name: String }`, like a TypeScript object type. A union of
literals is written `'left' | 'center'`. There are no untagged
unions of named types in togi's own types.

Generic type parameters use `<T>`, as on functions.

```togi build
struct Point { x: Number, y: Number }
struct UserId(String)
enum Color {
  Red,
  Green,
}
type Align = 'left' | 'center'
type Pair<T> = { first: T, second: T }
let point = Point { x: 1, y: 2 }
let id = UserId('u-1')
let align: Align = 'left'
console.log(point.x)
console.log(id)
console.log(align)
console.log(Red)
```

A field named like the tag is an error in a default-tagged enum;
`#[tag('kind')]` picks another tag field (see attributes below).
Every field of a multi-field struct, variant, or record type must
have a name. Named fields use braces, as in
`struct Point { x: Number, y: Number }`; a single unnamed field
uses parentheses, as in `struct UserId(String)`.

## Construction

Construction means making a value of a `struct` or `enum` type by
calling its name. The rules:

- More than one field: construction uses braces, and every field
  is named, in any order. `Point { y: 2, x: 1 }` is legal. A bare
  identifier argument whose name equals a field name is that field
  (punning, as in patterns and records), in any order: with locals
  `host`, `port`, and `debug` in scope, `Config { host, port,
  debug }` is `Config { host: host, port: port, debug: debug }`.
  Any other positional argument to a multi-field constructor is an
  error. Writing a named-field constructor with parentheses, as
  in `Point(x: 1, y: 2)`, is an error whose fix rewrites them to
  braces.
- One field: an unnamed field takes its argument positionally in
  parentheses, as in `UserId('a')` and `Some(x)`. A named field
  uses braces, as in `Circle { radius: 4 }` for a `Circle { radius:
  Number }` variant, with punning (`Circle { radius }`) or an
  explicit name (`Circle { radius: r }` in a pattern).
- A multi-field struct can be updated with one leading spread:
  `Point { ...p, x: 5 }` is `{ ...p, x: 5 }` (see Spread above). A
  spread in an enum-variant or single-field constructor is an
  error. Rust's `{ ..p }` spread spelling is an error whose fix is
  `...p`.
- A bare struct literal is not allowed directly in an `if`,
  `while`, `for`, `match`, or `handle` header expression, where
  its `{` would clash with the body block: parenthesize it, as in
  `(Point { x: 1, y: 2 })`.
- A bare variant whose name is a JavaScript global — `Error`,
  `Event`, `Map`, `Response`, and the rest — is the global in
  value position with parentheses, so `Error('x')` and
  `new Error('x')` mean the JS `Error` even when an enum in
  scope has an `Error` variant. Braces never mean the global:
  `Node { left, value, right }` is the `Tree::Node` variant
  everywhere, although `Node` is a DOM global. Declaring such a
  variant is fine; write it qualified (`Event::Error`) to mean
  the variant with parentheses or as a bare value. When a
  parenthesized call does resolve to the global and a type
  error follows, the error names the qualified form. In a
  pattern a bare name still means the variant. `new` applied to
  a togi struct or variant constructor is an error: call it
  without `new`.
- A positional argument after a named one is an error.
- A variant can be written qualified (`Shape::Circle { radius: 1 }`)
  or bare (`Circle { radius: 1 }`) — with braces, even when the
  name is a JavaScript global (above). Wherever bidirectional checking knows an expected
  type — a pattern against its subject, an argument, a return
  value, an annotated `let` — the bare name resolves against it
  (ADR-0023), so two enums may share a variant name: `Circle { radius: 1 }`
  means `Shape::Circle` where a `Shape` is expected and
  `Coin::Circle` where a `Coin` is. Where no expected type exists,
  a bare variant resolves only when exactly one enum in scope has
  the name: `let mut state = Idle` at top level and
  `console.log(Red)` both work. If several enums in scope have the
  name and no expected type disambiguates, the use is an
  ambiguous-variant error and the name must be qualified.
- A constructor is also a function value: `items.map(UserId)`
  needs no closure. A variant without data is a value, not a
  function: write `Red`, not `Red()`.

```togi build
struct Item { name: String, price: Number }
struct UserId(String)
let pen = Item { price: 2, name: 'pen' }
console.log(pen.name)
console.log(UserId('u-1'))
console.log(['a', 'b'].map(UserId))
```

```togi error
struct P { x: Int, y: Int }
console.log(P { 1, 2 })
```

```togi build
struct Config { host: String, port: Number, debug: Bool }
let host = 'localhost'
let port = 8080
let debug = true
console.log(JSON.stringify(Config { debug, host, port }))
```

```togi error
struct UserId(String)
let id = new UserId('u-1')
```

## Methods

A method is a function on a type (ADR-0005): `fn Type::name(self, …)`.
There is no `impl` block and no `class`. The rules:

- Methods attach only to nominal types — a `struct` or an `enum`
  (ADR-0021) — and a method must be declared in the module that
  declares its type, as in Rust and MoonBit. A method on a `type`
  alias, on a built-in type such as `Int`, or in another module is
  an error (`togi/invalid-method-receiver`) pointing at the receiver.
- `self` is the first parameter and may be written without an
  annotation (its type is the receiver type) or with one, as in
  `fn Point::lengthSq(self: Point)`. It may also be written
  `mut self` (with or without the annotation): the method then
  writes a local copy of the receiver, and the caller's value is
  unchanged (ADR-0006), as in `fn Type::moved(mut self) -> Type`.
  An associated function has no `self` parameter and is called
  qualified: `Point::origin()`.
- A dot call on a struct or enum value resolves to the method by
  the receiver's nominal type: `shape.area()`. The qualified form
  passes the receiver explicitly: `Shape::area(shape)`. A dot call
  on a record or on a value from JavaScript (`Extern`) stays an
  ordinary member call.
- A method is also a function value: `Shape::area` can be passed
  where a function is expected, as in `shapes.map(Shape::area)`.
  A member value, `shape.area`, binds the receiver.
- When a method and a field of a struct share a name, the method
  wins for calls (`counter.value()` calls the method) and the field
  wins for plain access (`counter.value` is the field).
- A call that names no method and no field of function type is
  `togi/no-method`, with a did-you-mean suggestion over the type's
  methods when one is close.
- Generic types carry their parameters into their methods: with
  `struct Pair<T> { first: T, second: T }`, the declaration
  `fn Pair::swap(self) -> Pair<T>` sees `T` in scope; the receiver
  may also be written `fn Pair<T>::swap(self)` or specialized, as
  in `fn Bag<Int>::sum(self)` and `fn Box<Array<Int>>::f(self)`. A
  bound on a receiver parameter goes directly on the receiver:
  `fn Bag<T: Inspect>::describe(self) -> String`,
  `fn Pair<A: Eq + Ord, B: Hash>::check(self)` — the same shape as
  `fn Bag<T>::empty()`. A method adds its own parameters after the
  name only to introduce new ones, as in
  `fn Bag<T>::map<U>(self, f: fn(T) -> U)`; its own `<...>` cannot
  shadow a receiver parameter's name — that is
  `togi/invalid-method-receiver`, which points at putting the
  bound on the receiver instead.
- In JavaScript a method is a module-level function named
  `Type$name` (for example `Shape$area`), and a call becomes
  `Shape$area(shape)`. The methods of an exported type are exported
  under that name, and a call in another module imports it.

```togi build
enum Shape {
  Circle { radius: Number },
  Rect { width: Number, height: Number },
  Empty,
}
fn Shape::area(self) -> Number = match self {
  Circle { radius } => radius * radius
  Rect { width, height } => width * height
  Empty => 0
}
struct Point { x: Number, y: Number }
fn Point::origin() -> Point = Point { x: 0, y: 0 }
fn Point::lengthSq(self) -> Number = self.x * self.x + self.y * self.y
let circle = Shape::Circle { radius: 2 }
console.log(circle.area())
console.log(Shape::area(circle))
console.log([circle, Shape::Empty].map(Shape::area))
console.log(Point::origin().lengthSq())
```

```togi error
struct Point { x: Number, y: Number }
fn Point::length(self) -> Number = self.x
let p = Point { x: 1, y: 2 }
console.log(p.lenght())
```

## `Option` and `Result`

`Option<T>` is a value that may be absent. `Some(x)` is `x` itself
at runtime, and `None` is `undefined`. `Result<T, E>` is a value
that succeeded (`Ok(value)`, runtime `{ ok: true, value: ... }`)
or failed (`Err(error)`, runtime `{ ok: false, error: ... }`).

```togi build
fn first(opt: Option<Int>) = match opt {
  Some(value) => value
  None => 0
}
fn show(result: Result<Unknown, String>) = match result {
  Ok(value) => `ok ${value}`
  Err(error) => `err ${error}`
}
console.log(first(Some(42)))
console.log(first(None))
console.log(JSON.stringify(Ok(1)))
console.log(show(Err('bad')))
```

When the payload type may itself be empty — an `Option`, `()`,
`Unknown`, or a type parameter — `Some(None)` is stored as a
registered symbol (`Symbol.for('togi.none:1')`, deeper nesting
one level up per layer, ADR-0015), and construction and matching
wrap and unwrap it symmetrically. So `Some(None)`, matching
`Some(None)`, and a `Map` lookup that distinguishes a present
`None` from a missing key all work.

```togi build
fn label(opt: Option<Option<Int>>) -> String = match opt {
  Some(None) => 'present none'
  Some(Some(value)) => `present ${value}`
  None => 'missing'
}
let nested: Option<Option<Int>> = Some(None)
console.log(label(nested))
console.log(label(None))
```

`Option` and `Result` have methods with Rust's names in
camelCase (ADR-0024): `unwrapOr`, `unwrapOrElse`, `map`,
`mapErr`, `andThen`, `orElse`, `isSome`, `isNone`, `isOk`,
`isErr`, `ok`, `err`, `okOr`, `expect`, and `unwrap`. The
compiler emits each call inline — no runtime helpers
(ADR-0014) — and `expect` and `unwrap` panic with
`throw new Error(...)`, like `panic`.

```togi build
fn firstOrZero(opt: Option<Int>) -> Int = opt.unwrapOr(0)
fn doubled(opt: Option<Int>) -> Option<Int> = opt.map(x => x * 2)
console.log(firstOrZero(None))
console.log(doubled(Some(21)).unwrapOr(0))
```

The five combinators that invoke a callback — `map`, `mapErr`,
`andThen`, `orElse` and `unwrapOrElse` — are effect-polymorphic,
like the `Array` higher-order methods (see Effects): the callback
may perform `Async`, `Js`, a handled `fn` effect, a `ctl` effect,
or an effect variable `<e>`, and the call carries those effects
instead of storing a promise or generator as the payload. An
`Async` callback makes the call need `.await`; a `ctl` callback
performs in place, inside the enclosing `handle`. The callback runs
only on the branch that needs it: `None` skips `map`/`andThen` on an
`Option`, `Err` skips them on a `Result`. `unwrapOr` and `okOr` take
plain values, not callbacks, so their rows are unaffected:

```togi build
fn load(n: Int) -> Int with Async + Js = Promise.resolve(n * 2).await
console.log(Some(21).map(load).await.unwrapOr(-1))
console.log(Err('abcd').mapErr(e => e.length).unwrapOr(0))
```

The field `result.ok` says which one a `Result` is. Its `value` can
be read only after a check with `isOk()` or `.ok`, and its `error`
only after `isErr()`, unless the payload type is `Unknown`. A field
of an enum value can be read without `match` when every variant has
it with the same type.

`isSome()` and `isNone()` are the guard idiom for an `Option`:
inside `if opt.isSome() { ... }` (or after an
`if opt.isNone() { return ... }` early exit) the value is present,
so `opt.unwrap()` is the inner use. The same predicates guard a
nullable JavaScript value — `document.getElementById(...)` returns
`null` when the element is absent — and narrow it for later use.
Comparing against `None` directly (`opt == None`) is rejected:
test presence with the predicates instead.

```togi build
fn show(opt: Option<Int>) -> String {
  if opt.isSome() && opt.unwrap() > 0 { 'positive' } else { 'other' }
}
console.log(show(Some(1)))
console.log(show(None))
```

## Type checking

The compiler checks togi's own types and reports mismatches as
compile errors (ADR-0003). The rules in short:

- A named function parameter needs a `: Type` annotation, and an
  exported function needs `-> Type`. When the body determines the
  type, the diagnostic carries a fix that inserts it. A private
  function's return type is inferred; closures and `let` bindings
  are inferred, and a closure's parameters come from the expected
  function type when one is known.
- A mismatch names the expected and found types
  (`togi/type-mismatch`). At a call it also names the parameter:
  `expected String, found Int (parameter \`name\` of \`greet\`)`.
- Records are structural, with TypeScript's rule: a parameter's
  record type is open (a value with more fields is accepted), but
  a fresh record literal with an unknown field is
  `togi/excess-field`, and one missing a declared field — or a
  construction missing a field of its struct or variant — is
  `togi/no-field`. Reading a field the type does not declare is
  the same error. A record is never a `struct`: write the
  constructor.
- `match` exhaustiveness is checked at compile time (see `match`
  and patterns): missing patterns are listed, and an unreachable
  arm is a warning. Methods resolve by the receiver's nominal
  type; a call naming no method is `togi/no-method`, with a
  did-you-mean when one is close.
- `Int` is a whole `Number`: integer literals are `Int`, an `Int`
  fits where a `Number` is expected, `/` produces a `Number`,
  and an index or range bound must be `Int`
  (`togi/int-expected`). `==` needs both sides to have the same
  type (ADR-0025), and a `struct` or `enum` in it, also inside a
  container, needs `#[derive(Eq)]` (or an `Eq` bound on the type
  parameter). `<`, `<=`, `>` and `>=` compare two `Number`s, two
  `BigInt`s or two `String`s, or two values whose type satisfies
  `Ord` — a `#[derive(Ord)]` type, or `T: Ord` on a type parameter.
  The four built-in bounds (`Eq`, `Ord`, `Hash`, `Inspect`) are
  checked at every call that instantiates a bounded parameter:
  `togi/unsatisfied-bound` when the type does not satisfy one, and
  `togi/unknown-bound` for a bound name that is none of the four.
- `?` is typed by its operand and checked against the enclosing
  function's return type (see Postfix below).

Five mistakes a first-time user makes, and what the compiler says:

```togi error
fn greet(name: String) -> String = `hi ${name}`
console.log(greet(42))
```

```togi error
struct User { name: String, age: Int }
let user = User { name: 'Ada' }
console.log(user.name)
```

```togi error
enum Shape {
  Circle { radius: Number },
  Rect { width: Number, height: Number },
  Empty,
}
fn area(shape: Shape) -> Number = match shape {
  Circle { radius } => radius * radius
}
console.log(area(Shape::Empty))
```

```togi error
fn add(a: Int, b) -> Int = a + b
console.log(add(1, 2))
```

```togi error
fn load(opt: Option<Int>) -> Result<Int, String> {
  let value = opt?
  Ok(value)
}
console.log(JSON.stringify(load(None)))
```

Values that come from JavaScript are checked by TypeScript
itself (ADR-0019): togi values stay `Extern` inside togi, but
every member, call, index, and `new` on an `Extern` value —
JS globals such as `Math`, `JSON`, `URL`, `Headers`, `fetch`,
`RegExp`, `Promise`, and `console`, the MDN Web APIs (`CSS`,
`Intl`, `Temporal`, `Worker`, `BroadcastChannel`, `WebSocket`, the
typed arrays, Web Audio (`AudioContext`, `GainNode`,
`OscillatorNode`), Canvas2D/WebGL (`CanvasRenderingContext2D`,
`WebGLRenderingContext`, `WebGL2RenderingContext`), WebRTC
(`RTCPeerConnection`, `MediaStream`, `MediaRecorder`), and the
DOM event/element classes (`MouseEvent`, `KeyboardEvent`,
`HTMLCanvasElement`, `SVGElement`), and the rest of the standard
library), and the runtime globals `Bun` and `Deno` — are recognized
by their bare names, with no `globalThis.` workaround — plus npm and `node:`
imports — is re-checked as shadow TypeScript against the
bundled standard libraries and the installed `node_modules`
(including `@types/*`). A mismatch is reported back at the
togi expression as `togi/extern-type-error` with the TypeScript
code and message (for example `Math.max('bad')`, or
`readFile(123, true)` against an installed `readFile` whose
overloads take strings). Togi types passed to JavaScript keep
their exact shapes in the shadow file (records, discriminated
unions, `T | undefined`, literals), so overload selection sees
what the JavaScript would. Packages that are not installed are
not checked: an import of an absent package (`zod` with no
`node_modules`) compiles without a "cannot find module" error
until the package is installed. `undefined` is `Extern` too, and
so is `import.meta` (see Modules): an `Extern` expression that
performs `Js`, so `new URL('./worker.mjs', import.meta.url)` and
its members (`url`, `dirname`) work wherever a JS value does.
A member of an `Array`, `String`, `Map`, or `Set` outside the
built-in table (the common JS members are typed, including
`length`, `size`, `map`, `find`, `get`, `has`) is likewise
`Extern` at the togi level and shadow-checked when used.
`Unknown` — a value whose type is not known, such as a caught
error from `.try` — stays strict: only patterns and type tests
narrow it. The table at the end repeats this split.

An unannotated callback parameter passed directly to an `Extern`
call, a `new`, or an intrinsic/`Extern` JSX attribute — or assigned
to an `Extern` member, as in `channel.onmessage = e => ...` or
`pc.onicecandidate = e => ...` — is inferred from the callback
body when the body pins it (`x => x + 1`) and binds to `Extern`
when nothing pins it, so JS, DOM and framework callbacks need no
fake structural annotations. A member assignment on a plain togi
struct is not such a slot, and a concrete target type is still
checked even on a JS value (`a.length = 1.5` on a `JsArray<Int>`
mismatches). The inference does not cross a nested togi call or
component boundary, where parameters infer normally. In the shadow
check, an unannotated parameter in such a direct `Extern` callback
slot does not trigger TS7006 (its implicit-`any` finding is
dropped) when the callee's package or types are absent or untyped,
so no fake annotation is owed; the parameter stays bare, so when
`.d.ts` files are installed TypeScript still contextually types it
and reports real errors inside the callback:

```togi build
fn watch(el: HTMLElement) {
  el.addEventListener('click', e => console.log(e.type))
  requestAnimationFrame(t => console.log(t))
}
fn wire(channel: BroadcastChannel, pc: RTCPeerConnection) {
  channel.onmessage = e => console.log(e.data)
  pc.onicecandidate = e => console.log(e.type)
}
```

## Postfix `?`, `.try`, and `.await`

Three operators sit after an expression. Order matters: the
leftmost operator applies first.

| Operator | Meaning |
|---|---|
| `expr.try` | Runs `expr`; a thrown JS exception becomes `Err(error)`. A success becomes `Ok(value)`. The error type is `Unknown`, because JS can throw any value. |
| `expr?` | Unwraps an `Option` or `Result`. On `None` or `Err(...)`, the enclosing function returns at once (with `undefined`, or with the `Err`). On `Some` or `Ok`, the value is the unwrapped value. Legal only inside a function or closure, and the enclosing function's return type must match: `?` on an `Option` returns from an `Option` function, `?` on a `Result<T, E>` from a `Result<_, E>` function (convert first with `.okOr(...)` or `.mapErr(...)` otherwise). |
| `expr.await` | Waits for a promise. The enclosing function becomes a JS `async` function. This marks a suspension point: a place where other tasks can run. |

```togi build
let parsed: Result<Unknown, Unknown> = JSON.parse('\{"a": 1}').try
console.log(parsed.ok)
fn valueOf(opt: Option<Int>) -> Option<Int> {
  let value = opt?
  Some(value + 1)
}
console.log(valueOf(Some(41)))
console.log(valueOf(None))
fn load() {
  let text = fetch('/users').await.try?
  text
}
console.log('ok')
```

`?.` is not optional chaining. Written without a space, `?.` is
`?` followed by a member access, and the compiler rejects it with
a diagnostic that points at the alternatives: a method such as
`user.map(u => u.city)`, or `match` first:
`match user { Some(u) => u.city, None => … }`.
`x?.try` and `x?.await` are legal chains: propagate first, then
`.try` or `.await`.

```togi error
fn city(user) {
  let city = user?.city
  city
}
```

Prefix `await` and prefix `try` are not togi syntax; the compiler
suggests the postfix forms.

## Failing hard: `panic` and `unreachable`

There is no `throw` statement, and no `try`/`catch` blocks or
`switch` either: write `value.try` for a caught failure (see
Postfix) and `match` for `switch`. To fail hard, call the built-ins
`panic(message)` or `unreachable()`. Both have type `Never` (see
Functions), so they can be a statement, an arm body, or an `= expr`
body. `unreachable` takes no argument, or an optional message;
`panic` takes exactly one message. Each compiles to an inline
`throw new Error(message)` — with `Error('unreachable')` when no
message is given — and no helper function is emitted. A panic
never comes back as a value, so `.try` can still catch it where a
failure is expected:

```togi build
fn fail(flag: Bool) {
  if flag {
    panic('kaboom')
  }
  'fine'
}
console.log(fail(false))
let caught: Result<String, Unknown> = fail(true).try
console.log(caught.ok)
console.log(caught.error.message)
```

Writing `throw e` is an error whose fix rewrites it to
`panic(e)`. Where a failure is expected, return an `Err(…)` value
instead of panicking.

```togi error
throw 'oops'
```

## Modules, imports, and exports

Each file is a module. An item is private to its file unless it is
exported. What other packages can see is decided by the `exports`
field of `package.json`.

A relative import must carry its source extension: `./math.tg`,
`./view.tgx`, or `./ffi.js`. The compiler rewrites `.tg` and
`.tgx` to `.js` in the output. An extensionless relative import
(`'./math'`) is an error; the fix adds `.tg` when that file exists.
A package specifier (`'react'`, `'node:fs/promises'`) resolves by
Node's rules.

One import brings in both the type and the value of a name. There
is no `import type` and no `export type *`; both get a diagnostic
whose fix drops `type`.

```togi
import { clamp, round } from './math.tg'
import { abs as absolute } from './math.tg'
import Math from './math.tg'
import React from 'react'
import * as shapes from './shapes.tg'
import './styles.css'
```

```togi
export fn helper(x) = x + 1
export struct Point { x: Number, y: Number }
export { localThing }
export { Size } from './shape.tg'
export * from './shapes.tg'
export * as shapes from './shapes.tg'
export default handler
```

`export fn`, `export struct`, `export enum`, `export type`, and
`export default expr` build today. A relative re-export builds
when the target file is in the package; on its own it cannot link,
so the block above is parse-only in this page. Import cycles
between togi modules are errors.

`import.meta` is the JS module metadata object: an expression,
typed `Extern` and performing `Js` (so a function that reads it
declares `with Js`; module top level may perform `Js`). It is not
an import declaration, so it works in statement position as well
as in an expression, and inside a block:

```togi build
console.log(new URL('./worker.mjs', import.meta.url).pathname)
import.meta.url |> console.log
```

## Attributes

An attribute is `#[...]` before an item. A named attribute
argument uses `:`, like a record field: `reason: 'demo'`. Rust
writes `=`; togi rejects it and suggests `:`.

Three attributes build today: `#[tag('kind')]` on an enum, which
picks the tag field name; `#[derive(Eq, Ord, Hash, Inspect, Decode,
Encode)]` on a `struct` or `enum`, which synthesizes `Type::encode`,
`Type::decode`, `Type::inspect` and (for `Ord`) `Type::cmp`
(`Type$encode` and friends in JavaScript, declared in the `.d.ts`
for an exported type), structural `==`/`!=` for `Eq`, ordering
field by field (enum variants in declaration order) for `Ord`, and
the `Inspect` form an untagged template interpolation prints; and
`#[test]` on a function, which
marks a test: `togi build` omits it, and `sumu test <path>` runs it
(with the built-in `inspect(value, 'expected')` assertion). Every
other attribute parses but does not build yet. Verification contracts are attributes too,
not keywords: `#[requires(...)]` and `#[ensures(...)]` on
functions (with optional clause names, as in
`#[requires(valid: index < xs.length)]` and
`#[ensures(hit: result == Some(index))]`, where `result` is the
return value), `#[invariant(...)]` and `#[decreases(...)]` on
loops, and `#[total]` for termination guarantees (ADR-0029).
`requires`, `ensures`, and `total` stay ordinary names.

```togi build
#[tag('kind')]
enum Asset {
  Image { type: String, src: String },
}
console.log(JSON.stringify(Asset::Image { type: 'image/png', src: 'a.png' }))
```

```togi
#[derive(Eq, Inspect, Decode)]
#[allow(unused, reason: 'demo')]
#[extern('loadThing')]
#[test]
fn demo() = 1
```

```togi
#[requires(valid: index < xs.length)]
#[ensures(hit: result == Some(index))]
#[total]
fn find(xs: Array<Int>, index: Int) = index
```

## Effects

An effect is a capability a function needs from its caller, such
as logging or waiting. A handler is code that supplies that
capability. Effects are checked and emitted today: `fn`
operations and `handle` compile by evidence passing (see below),
and `ctl` operations compile to generators driven by the
`handle` (see below).

An effect declaration lists operations, in the type namespace.
`fn` operations are plain functions in the handler; `ctl`
operations receive a one-shot `resume`. The operations are also
values: `log('x')` performs `Log.log`, `Log::log('x')` works too,
and two effects in scope with one operation name make the bare
call ambiguous (qualify it). An effect alias names a whole row
once, expanded where used. Effects may be generic. Effects in a
row are joined with `+`, in rows and in aliases alike.

```togi build
effect Log {
  fn log(message: String) -> ()
}
effect State<S> {
  fn get() -> S
  fn set(s: S) -> ()
}
effect App = Async + Js + Log

fn greet(name: String) -> String with Log {
  log(`hello ${name}`)
  `hi ${name}`
}

console.log(handle greet('Ada') {
  log(message) => {
    console.log(`LOG: ${message}`)
  }
})
```

A `ctl` operation is declared the same way, with `ctl` in place
of `fn`. A higher-order function propagates an effect variable
from its parameter type, and works with plain, `Async` and `ctl`
closures alike:

```togi build
fn twice<e>(f: fn(Int) -> Int with e) -> Int with e = f(1) + f(2)
fn load(id: Int) -> Int with Async + Js = Promise.resolve(id * 10).await
let plain = twice(x => x + 1)
let loaded = twice(load).await
console.log(plain, loaded)
```

Such a function is emitted once per calling convention (ADR-0007):
`twice` is the plain function, and `twice$async`, `twice$gen` and
`twice$asyncGen` serve the other closures. A call names its variant
at compile time. A private function gets only the variants its
module uses; an exported one gets all four, and a bundler drops the
ones nobody imports.

The nine non-mutating `Array` methods — `map`, `filter`, `forEach`,
`find`, `findIndex`, `some`, `every`, `flatMap` and `reduce` — are
effect-polymorphic in the same way. With a plain closure they are
the JavaScript method, unchanged. With an `Async` or `ctl` closure
they are an inline loop in the enclosing convention, one element at
a time, in order:

```togi build
fn load(id: Int) -> Int with Async + Js = Promise.resolve(id * 10).await
console.log([1, 2].map(load).await)
```

An `Async` closure makes the call itself need `.await`, like any
`Async` call; a `ctl` closure performs its effect in place, inside
the enclosing `handle`. The loop follows JavaScript: the receiver
expression and the callback evaluate once, the length is read once
before the loop, elements are read at their turn, and the callback
receives `(element, index, array)` — `(accumulator, element, index,
array)` for `reduce` — as far as it declares parameters.
Short-circuiting methods (`find`, `findIndex`, `some`, `every`) stop
early. `reduce` without a seed starts from element 0, and on an
empty array throws the `TypeError` the native method throws. Inside
an effect-polymorphic function each variant gets its own form: the
plain variant calls the native method, the others loop. An
effectful closure handed to `sort` or to `Map`/`Set` `forEach` is
still `togi/effect-mismatch` — those are not among the nine — and
`xs.map` taken as a value and called later with an effectful closure
stays an error: there is no loop to lower the detached call to.

The five `Option`/`Result` combinators that invoke a callback —
`map`, `mapErr`, `andThen`, `orElse` and `unwrapOrElse` — are
effect-polymorphic in the same way (see `Option` and `Result`):
their callbacks may perform `Async`, `Js`, a handled `fn` effect, a
`ctl` effect, or an effect variable `<e>`, and the call carries
those effects. Pure callbacks keep the compact inline emission;
`unwrapOr`/`okOr` take values, not callbacks, and are unaffected.

An operation may declare the native effects its handler can
perform, after its return type. Only `Async` and `Js` may be
declared; anything else is an error at the row term.
Performing the operation adds the declared effects to the
caller's row, so the call is written `get(url).await` like any
other `Async` call, and in `.d.ts` the handler returns a
`Promise`. An `fn` clause may perform `Async` only when its
operation declares it, and may not perform an outer `ctl`
effect or an effect variable; these are `togi/effect-mismatch` on the clause, with
help naming the operation (add `with Async`, or make the
operation `ctl`). `Js` and outer `fn` effects need no
declaration: they join the row of the function containing the
`handle`.

```togi build
effect Http { fn get(url: String) -> String with Async }

fn page(id: Int) -> String with Http + Async = get(`u${id}`).await

fn main() -> String with Async + Js = handle page(1).await {
  get(url) => Promise.resolve(`got ${url}`).await
}

console.log(main().await)
```

A function type carries an effect row: `fn(T) -> U with e`. The
empty row is pure, and a type written without `with` is pure —
passing an effectful closure there is an error that names the
extra effects. A lowercase name is an effect variable, declared
in `<…>` like a type parameter, and a call through it propagates
it. Rows are unordered sets; duplicates collapse. A function type
in a return type must name every effect variable of the signature
(`togi/return-effect-var`): `fn pick<e1, e2>(f: fn(Int) -> Int with e1,
g: fn(Int) -> Int with e2) -> fn(Int) -> Int with e1` is an error,
because the returned function could be called at `e1`'s convention
while `e2` is still free; write `-> fn(Int) -> Int with e1 + e2`.
The rule covers every function type the signature produces — the
returned function itself, one nested in its return type, or one in
a container element — including one naming no variable beside `e`
(`fn first<e>(p: fn(Int) -> Int, f: fn(Int) -> Int with e) ->
fn(Int) -> Int`): the variant selected at the call is built for
the join of the signature, so a plain call would receive a
generator. Function types the signature merely takes (a callback
parameter of the returned function, `-> fn(fn(Int) -> Int) -> Int
with e`) and a pure record field beside an effectful one
(`{ pure: fn() -> Int, run: fn(Int) -> Int with e }`) are exempt:
no produced function's convention depends on the variables there.

Private functions infer their row, a recursive group shares one.
An exported function must declare its row when it is not empty;
the error carries a fix that writes the inferred row (natives
last: `with Log + Async + Js`). Declaring more than the body
needs is allowed.

```togi build
export fn greet(name: String) -> String with Js {
  console.log(`hello ${name}`)
  `hi ${name}`
}
```

```togi error
export fn greet(name: String) -> String {
  console.log(`hello ${name}`)
  `hi ${name}`
}
```

Two effects are native and cannot be handled: `Async` (waiting)
and `Js` (touching the JS world). A call, `new`, member write or
member call on an `Extern` value performs `Js` — `console.log`
included — except the pure built-ins: `Math.*`,
`JSON.stringify`, `Number.isNaN` and friends, and the
non-mutating `String`/`Array` methods. Reading a member does
not perform `Js`, and `Option`/`Result` method calls are pure
apart from the effects their callbacks perform.
Module top-level code may perform `Js` and `Async`; anything
else at top level must be handled.

Every call whose row definitely includes `Async` must be
followed by `.await`, with a fix that inserts it; a call through
an effect variable is not marked. `.await` on a value that is
neither a `Promise`/`Extern` nor such a call is needless, and
its fix removes it. `.await` itself performs `Async`.

`handle expr { ... }` (or `handle { stmts } { ... }`, with a
statement block directly as the subject; wrap a record literal
subject in parentheses as `handle ({ ... }) { ... }`) runs a
computation with handlers installed. Each clause names an operation of a handled effect,
and every operation of a handled effect must have a clause. A
`return(value) => ...` clause transforms the result (identity
by default). The expression's row is its own row minus the
handled effects, plus the clause bodies' rows: a handler clause
that calls `console.log` performs `Js` in the enclosing
function. Clause bodies run with the handlers that were in scope
at the `handle`, not the new ones, and a nested `handle` shadows
the outer one for the effects it handles. A clause for an operation
declared `-> ()` may end in a value of any type: like a `-> ()`
block, it discards the trailing value instead of returning it to
the operation's caller. A `ctl` operation's clause instead
receives a one-shot `resume`: calling `resume(value)` continues
the handled computation with `value` as the operation's result
and yields the `handle`'s final result, while returning without
calling it aborts the `handle` with the clause's value. A `ctl`
clause — the `return` clause included — is code of the enclosing
function: it may perform that function's outer `ctl` effects, and
`return`, `?`, `break` and `continue` in it, or in the handled
expression, act on that function or loop. Such
functions emit as JavaScript generators (`function*`). When every
path through a `ctl` clause either ends in a tail `resume(…)` (the
last thing on the path) or never resumes, the `handle` is an inline
loop over the generator in the enclosing function and needs no
runtime code, so it is allowed under `noStd`. A clause that uses
`resume` in any other way — computing with its result, calling it in
a loop or a closure, binding it, passing it on — needs the general
driver from `@togi-lang/std`, imported once: under `noStd` that is
the `togi/no-std` error at the `resume` use, and in a `std` package
where `@togi-lang/std` is not installed it is `togi/missing-std`.

```togi build
effect Log {
  fn log(message: String) -> ()
}

fn greet(name: String) -> String with Log {
  log(`hello ${name}`)
  `hi ${name}`
}

fn runTransformed() -> Result<String, String> with Js = handle greet('Cy') {
  return(text) => Ok(text)
  log(message) => {
    console.log(`T ${message}`)
  }
}

console.log(JSON.stringify(runTransformed()))
```

```togi build
effect Audit { fn audit(m: String) -> () }
fn stamp(m: String) -> Int = m.length
fn work() -> () with Audit = audit('x')
let audited = handle work() {
  audit(m) => { stamp(m) }
}
console.log(audited)
```

In the emitted JavaScript, a function whose row contains a
handled effect (or an effect variable) takes one extra trailing
parameter: a handlers object keyed by effect name, holding one
object of operation functions per effect. Performing `log(x)`
emits `$h.Log.log(x)`, a call to such a function passes the
handlers object in scope, and `handle` builds the object —
extending the one in scope — and runs its expression with it.
Two different effects with the same name in one row are
`togi/effect-name-clash`, because the object is keyed by name.
Methods and local `fn`s follow the same rule. The emitted `.d.ts`
declares this parameter as `handlers: { Log: Log }`, where the
effect itself is declared as an interface (`interface Log { log(message: string): void }`).

A closure is a function like any other: when its row has handled
effects (or an effect variable) it takes the trailing handlers
parameter, so an operation reaches the handler nearest to the
*call* of the closure, not the one in scope where it was created.
Only a function value handed to JavaScript — an extern argument,
a native array method's callback, a JSX attribute — is bound
there to the handlers in scope at that moment, so it keeps them
when JavaScript calls it later:

```togi build
effect Log {
  fn log(message: String) -> ()
}

fn shoutAll(names: Array<String>) -> Array<String> with Log {
  names.map(name => {
    log(`shout ${name}`)
    name
  })
}

console.log(JSON.stringify(handle shoutAll(['Di', 'Ed']) {
  log(message) => {
    console.log(`M ${message}`)
  }
}))
```

### Standard effects

Five effects are in scope without an import: `Clock` (`now`),
`Console` (`log`, `warn`, `error`), `Net` (`fetch`), `Random`
(`randomInt`) and `Task`. `Net.fetch` and every `Task` operation
except `spawn` wait, so they declare `Async` and are called with
`.await`. `Task` takes closures, never promises, and starts all
of them before it waits for any (ADR-0030):

```text
fn all<T, e>(tasks: Array<fn() -> T with e>) -> Array<T> with Task + Async + e
fn allMap<A, B, e>(items: Array<A>, f: fn(A) -> B with e) -> Array<B> with Task + Async + e
fn race<T, e>(tasks: Array<fn() -> T with e>) -> T with Task + Async + e
fn sleep(ms: Number) -> () with Task + Async
fn spawn<e>(task: fn() -> () with Async + e) -> () with Task + e
```

`race` settles with the first task to settle, whether it succeeds
or fails, and ignores how the others end. An expected failure is an
`Err` value and so a success here; what fails a task is a panic.
`spawn` returns without waiting, so the `Async` of its task is
not added to the caller's row. A closure that performs a `ctl`
effect cannot be passed to a `Task` operation
(`togi/effect-mismatch`); handle the effect inside the closure.

```togi build
fn load(id: Int) -> Int with Task + Async {
  sleep(50).await
  id * 10
}

export fn main() -> Int with Task + Async + Js {
  spawn(() => console.log('started'))
  let loaded = allMap([1, 2], load).await
  let pair = all([() => load(3).await, () => 4]).await
  loaded.length + pair[0]
}
```

A `handle` replaces `Clock`, `Console`, `Net` or `Random` like any
other effect, with a clause for each of its operations. An operation
of an effect that the module declares or imports wins over a standard
one of the same name in a clause, as it does in a call. Only the
clause for `Net.fetch` may wait. In the handled expression of a
`handle` with a `fetch` clause, `fetch` is the operation and not the
JavaScript global. The operations of `Task` are generic, so a clause
for one is an error (`togi/type-mismatch`).

```togi build
fn stamp(label: String) -> String with Clock = `${label} at ${now()}`

fn size(url: String) -> Int with Net + Async = fetch(url).await.length

console.log(handle stamp('built') { now() => 0 })
console.log(handle size('/a').await {
  fetch(url) => Promise.resolve(`body of ${url}`).await
})
```

These effects cannot be performed at top level without a `handle`.
A program gets the handlers for the rest from the JavaScript that
calls it: export the entry function, and
pass it `defaultHandlers` from `@togi-lang/std` as the last
argument.

```js
// start.js, next to the built main.js
import { defaultHandlers } from '@togi-lang/std'

import { main } from './main.js'

console.log(await main(defaultHandlers))
```

To replace one of them, spread the rest, as in
`main({ ...defaultHandlers, Net: { fetch: async url => cache.get(url) } })`.
The default handlers are the real ones:

- `Task` runs on the event loop, and `sleep` waits in real time.
  A spawned task that fails is an unhandled promise rejection,
  which Node prints before it exits with code 1.
- `Clock` reads the system time.
- `Net` performs the request with the JavaScript `fetch` and returns
  the body text. An HTTP error status is not a failure; a request
  that gets no response is.

The `sumu` commands supply handlers themselves:

- `sumu test` passes each test a seeded scheduler over virtual
  time: `sleep` takes no real time, and the seed chooses the
  order of tasks that are ready at the same moment, so `--seed`
  replays one order. When the test function returns, spawned
  tasks that are ready still run, but no more virtual time
  passes. A failed spawned task is reported on stderr and does
  not fail the test. `Net` refuses every request, so a test of code
  that performs it uses a `handle`.
- `sumu run --record` supplies the default handlers to top-level
  code too, and writes what `Clock`, `Net`, `Random` and `sleep`
  answered to the trace file, including the bodies and the failures
  of `fetch`. `--replay` answers from that file alone, without
  waiting or using the network, and refuses a file with a result its
  operation cannot return. Plain `sumu run` supplies no handlers.

## `unsafe` and `as`

`unsafe { ... }` is a block that takes responsibility for what the
compiler cannot check. Inside it, `value as Type` is a cast. The
cast has no runtime form: the value passes through unchanged, so
the caller vouches for the type. Outside `unsafe`, `as` is an
error whose message points to `unsafe { ... }`; write a conversion
function instead.

```togi build
fn widen(value: Int) = unsafe { value as Int }
console.log(widen(5))
```

```togi error
fn label(value) = value as String
```

## TypeScript habit → togi

The compiler reports a diagnostic with a fix for most of these.
Apply the fix and the code parses.

| You wrote (TypeScript) | Write (togi) |
|---|---|
| `let x = 1;` | `let x = 1` (a line break ends the statement) |
| `"text"` | `'text'` |
| `` `hi ${name}` `` (backtick template) | `` `hi ${name}` `` — togi templates are backtick templates; plain `'...'` strings never interpolate |
| `fn(x) = x * 2` | `x => x * 2` (closures are arrows) |
| `\|x\| x * 2` (Rust) | `x => x * 2` |
| `x++`, `++x` | `x += 1` |
| `a === b`, `a !== b` | `a == b`, `a != b` |
| `throw e` | `panic(e)`, or return `Err(…)` where failure is expected |
| `-2 ** 2` | `(-2) ** 2` or `-(2 ** 2)` (`**` itself is togi syntax) |
| `async fn f() { ... }` | `fn f() { ... }` with `.await` inside |
| `await p` | `p.await` |
| `try JSON.parse(s)` | `JSON.parse(s).try` |
| `const x = 1`, `var x = 2` | `let x = 1`; `let mut x = 2` when it changes |
| `fn add(a: Int): Int` | `fn add(a: Int) -> Int` |
| `interface Bar { x: Number }` | `type Bar = { x: Number }` |
| `class Animal { ... }` | a `struct`, with methods as `fn Animal::name(self)` |
| `impl Point { ... }` (Rust) | `fn Point::name(self) { ... }` |
| `pub fn f() ...` (Rust) | `export fn f() ...` |
| `import type { Size } from ...` | `import { Size } from ...` (drop `type`) |
| `export type { Size } from ...` | `export { Size } from ...` |
| `a ?? b` | `value.unwrapOr(default)` for an `Option`, or `match` first: `match value { Some(v) => v, None => default }` |
| `c ? x : y` | `if c { x } else { y }` |
| `user?.city` | `user.map(u => u.city)` for an `Option`, or `match` first: `match user { Some(u) => u.city, None => … }` — `?.` is not optional chaining |
| `switch (x) { case 1: … }` | `match x { 1 => … }` |
| `typeof x == 'string'` | a type-test pattern: `match x { String(s) => …, _ => … }` |
| `x == null` | `x.isNone()` for an absent `Option` value (`undefined` is accepted as a JS global; togi has no `null` value) |
| `fn f(a, b = 2)`, `fn f(a?: Int)` | no default or optional parameters: take an `Option` (`b: Option<Int>`) and pass `None` for absent |
| `fn f() { x: 1 }` | a record body is `= { x: 1 }` |
| `{ greet() { … } }` | `greet: () => { … }` (a field holding a closure) |
| `struct P(x: Number, y: Number)`, `Point(x: 1, y: 2)`, `Rect(width, height)` in a pattern | braces for named fields: `struct P { x: Number, y: Number }`, `Point { x: 1, y: 2 }`, `Rect { width, height }` |
| `/\s+/` | no regex literals: `` new RegExp(String.raw`\s+`) `` or `new RegExp('\\s+')` |
| `type T = { a: Int; b: String }` | fields are separated by `,`: `{ a: Int, b: String }` |
| `{ a: 1` then `b: 2 }` on the next line | add a `,` after each field: `{ a: 1, b: 2 }` |
| `let y = (x = 2)` | assignment is a statement, not a value: write `x = 2` on its own line |
| `id<Int>(3)` | `id::<Int>(3)` (turbofish pins the type arguments) |
| `for (let k = 0; k < 3; k++) { ... }` | `for k in 0..3 { ... }` |
| `for x of xs { ... }` | `for x in xs { ... }` |
| `boolean`, `void`, `null` (types) | `Bool`, `()`, `None` |
| `number`, `string` (types) | `Number`, `String` |
| `Int[]` | `Array<Int>` |
| `String?` | `Option<String>` |
| `@test` | `#[test]` (run it with `sumu test <path>`) |
| `{ ...base, b: 3 }` written in Rust as `{ ..base }` | `{ ...base, b: 3 }` |
| `Ok(v) => { value: v }` | `Ok(v) => ({ value: v })` |
| a record that holds statements | extract a local `fn`, or use a block body / closure: `(() => { ... })()` |
| `struct P(x: Number)` | `struct P { x: Number }` (named fields use braces; a single unnamed field keeps parentheses: `struct UserId(String)`) |
| `effect App = Async, Log` | `effect App = Async + Log` |
| `#[allow(unused, reason = 'x')]` | `#[allow(unused, reason: 'x')]` |

## Rust habit → togi

| You wrote (Rust) | Write (togi) |
|---|---|
| `pub fn f()`, `pub struct P { ... }` | `export fn f()`, `export struct P { ... }` |
| `pub(crate) fn f()` | private (no `export`) or `export` — there is no crate visibility |
| `impl Point { fn length(self) { ... } }` | `fn Point::length(self) { ... }` |
| `class`/`this` | no classes and no `this`; a `struct`, methods as functions, `self` in a method |
| `let mut x = 1` | `let mut x = 1` (the same) |
| `vec![]`, `println!(...)` | array literals and `console.log(...)`; togi has no macros |
| `panic!("...")` | `panic('...')` (the built-in, ADR-0013) |
| `snake_case` function names | camelCase for values; PascalCase for types and variants |
| `x as Int` | a conversion function, or `unsafe { x as Int }` |
| `{ ..base, b: 3 }` | `{ ...base, b: 3 }` |
| `#[allow(unused, reason = 'x')]` | `#[allow(unused, reason: 'x')]` |
| `enum E { V(x: Int) }` | `enum E { V { x: Int } }` |
| `E::V { x }` in a pattern, `Config { x }` in construction | the same (named fields use braces) |
| `loop { ... }` | `while true { ... }` |
| `match x { ... }` with `->` arms | arms use `=>`; `->` is for return types |
| `\|x\| x * 2` closures | `x => x * 2` (arrows) |
| `Option<T>`, `Result<T, E>`, `if let`, `let ... else`, `a..b`, `a..=b` | the same |
| `Vec<T>`, `HashMap<K, V>` | `Array<T>`, `Map<K, V>` (JS names; `Map::new()` / `Set::new()` construct them) |
| `String::from(...)` | qualified constructor paths and associated functions on user types build (`Shape::Circle { ... }`, `Point::origin()`); the built-in associated paths `Map::new()` / `Set::new()` and the built-in `Int::from` / `Int::parse` build too |

## Project lint rules and codemods (ast-grep YAML)

Projects can add lint rules of their own as ast-grep YAML rule files
(ADR-0040), listed in the `togi.lint.rules` field of the nearest
`package.json`:

```json
{
  "togi": {
    "lint": {
      "rules": [
        "./rules/no-panic.yaml",
        { "file": "./rules/old-api.yaml", "code": "custom/deprecated-old", "severity": "warning" }
      ]
    }
  }
}
```

A rule file is one ast-grep rule: a `rule:` matcher (patterns like
`panic($MSG)`, relational `inside:`/`has:`/`all:`, constraints) and a
`message:` that becomes the diagnostic, with `$VAR` references
interpolated from the match. `sumu migrate <file>.yaml` applies the
same files as codemods when the rule carries a `fix:` template:

```yaml
id: no-panic
message: 'no panic: $MSG'
rule:
  pattern: panic($MSG)
```

```yaml
id: old-to-new
message: use newApi
rule:
  pattern: oldApi($X)
fix: newApi($X)
```

`language:` may be omitted (it defaults to `Togi`). Plain string
entries get the code `custom/<file stem>`; findings default to
errors and, like built-in error rules, suppression with
`#[allow(<code>, reason: '…')]` needs a reason. Rules see syntax
only: rules that need types stay built-in `sumu` rules.

## What the compiler supports today

"Compiles" means the construct builds to JS with no diagnostics.
"Parses only" means the syntax is legal, but building reports
`not supported yet: ...`. "Not syntax" means the parser rejects
the form (usually with a diagnostic that shows the togi form).

| Construct | Today |
|---|---|
| Bindings (`let`, `let mut`, `_`, patterns in `let` — a plain `let` requires an irrefutable pattern; a refutable one is an error, use `let ... else`/`match`), assignment, shadowing | Compiles |
| Functions (`fn name = expr`, block bodies), closures, recursion, generic `<T>` parameters on functions, structs, enums, and type aliases; `mut self` in methods (a mutable local copy); `()`-expected block, `if`/`match` branch and handler-clause tails discard a trailing value | Compiles |
| Built-in type parameter bounds (`<T: Eq>`, `<T: Eq + Ord>`, `Hash`, `Inspect`) on functions, methods and generic types — on a method, a bound on a receiver type's parameter goes directly on the receiver (`fn Bag<T: Inspect>::describe(self)`, `fn Pair<A: Eq + Ord, B: Hash>::check(self)`, the same shape as `fn Bag<T>::empty()`), and a method's own `<...>` may only add new parameters (`fn Bag<T>::map<U>(self, f: fn(T) -> U)`), never shadow a receiver parameter; `#[derive(Ord)]` (`Type::cmp`, ordering comparisons); comparator-free `Array.sort()`/`toSorted()` ordered by `Ord` (`[10, 9, 1].toSorted()` is `[1, 9, 10]`); `Inspect` bound on untagged `` `${x}` `` interpolation | Compiles — an unsatisfied bound is `togi/unsatisfied-bound`, an unknown bound name `togi/unknown-bound`, a shadowed receiver parameter is `togi/invalid-method-receiver` pointing at the receiver bounds |
| Strings (plain `'...'` with no interpolation, backtick templates with `${expr}`, tagged templates), escapes (`\n`, `\r`, `\t`, `\0`, `\b`, `\f`, `\v`, `\'`, `\"`, `\\`, `\xNN`, `\uNNNN`, `\u{...}`) | Compiles |
| Numbers (`1_000`, hex/octal/binary, `3.25`, `1e-9`, `10n`), `NaN == NaN` (SameValueZero; `x == x`/`x != x` on a number warns `togi/nan-self-comparison` — use `Number.isNaN(x)`), `**` (right-associative; a unary left operand is an error), `Number::NaN` / `Number::Infinity` in patterns and values, `Int::from(n: Number) -> Option<Int>`, `Int::parse(s: String) -> Option<Int>` (strict base-10 safe-integer parsing) | Compiles (one warning) |
| Records, arrays, tuples (tuples are arrays at runtime), spread (`...`) in records, arrays, calls, and struct construction (`Point { ...p, x: 5 }`) | Compiles |
| Braces: record after `=`; block as a body or after `=>`; `({ ... })` for a record body | Compiles |
| `if` expressions (a value `if` needs `else`; a tail `if` without `else` in an inferred-return function or closure types as `()`), `if let`, `let ... else`, `while let` | Compiles |
| `match` arms on one line (commas) or many lines, a body starting on the line after `=>`, `return`/`break`/`continue` as arm bodies; patterns: literals, bindings, punning, `field: name`, single-field positional, `..` rest, record, tuple, array with `..rest`, or-patterns, ranges `a..b` / `a..=b`, guards, type tests (`String(s)`, `Int(n)` with `Number.isSafeInteger` semantics), `Number::NaN` | Compiles |
| Loops: `for x in xs`, `for i in 0..n`, `for i in 1..=n`, `while`, `while let`, `break`, `continue` (also as arm bodies inside a loop); typed `Map<K, V>` iteration (`for [k, v] in map`, `for (k, v) in map` bind `(K, V)`) | Compiles |
| Indexing `xs[i]` on `Array<T>`/`JsArray<T>` (panics out of range; the check is elided in `for i in 0..xs.length` when the array is not written in the loop), `xs.at(i)` returning `Option<T>` | Compiles |
| Pipes (`x \|> f(a)` is `f(x, a)`; an arrow closure body extends as far as possible, pipes included), member access, indexing, calls, `new` for extern classes (`new` on a togi constructor is an error) | Compiles |
| Pipe into `match` (`expr \|> match { ... }` passes the left value as the subject); a subjectless `match` anywhere else is an error | Compiles |
| Composition (`f >> g` is `x => g(f(x))`, binding tighter than `\|>`; a line may start with `>>`) | Compiles |
| `_` capture: a whole-argument hole lifts the call (`add(1, _)`; a pipe fills it directly, `x \|> add(1, _)`), and a `_` inside an argument or pipe segment lifts that segment (`_.name`, `_.trim()`, `_ * 2`, `_.text >> trim`); at most one per lifted closure (`togi/multiple-captures`); no capture across a block, closure or `match` boundary, under a spread, or in `new` | Compiles |
| `struct`, `enum`, `type` declarations; construction (braces for named fields (multi-field and single named), punning a bare field-named argument, parentheses positional for a single unnamed field, a leading spread updating a multi-field struct, an unnamed single variant field stored under `value`, constructor as a value, qualified `Shape::Circle { ... }`; a bare variant named like a JS global is the global with parentheses, but the variant with braces) | Compiles |
| `panic(message)` / `unreachable()` (inline `throw new Error(…)`; `return`/`break`/`continue` as `Never` expressions in arm and `= expr` bodies) | Compiles |
| `Option` / `Result` construction and matching (`Some`, `None`, `Ok`, `Err`) | Compiles |
| `Option` / `Result` methods (`.unwrapOr`, `.unwrapOrElse`, `.unwrap`, `.expect`, `.map`, `.mapErr`, `.andThen`, `.orElse`, `.isSome`, `.isNone`, `.isOk`, `.isErr`, `.ok`, `.err`, `.okOr`) | Compiles — pure calls are emitted inline (temporaries and conditionals, no helpers, ADR-0014); the five invoking combinators (`map`, `mapErr`, `andThen`, `orElse`, `unwrapOrElse`) are effect-polymorphic like the `Array` higher-order methods (`Async`, `Js`, handled `fn`, `ctl`, `<e>`); `expect`/`unwrap` panic with `throw new Error(...)` |
| Value semantics / copying (ADR-0006: mutating `a` after `let b = a` never changes `b`) | Compiles — arrays, maps, sets, records and plain-object structs are copied when they are bound or stored; every write needs a `mut` name (see Bindings) |
| `.d.ts` output (TypeScript declaration files, ADR-0001) | Compiles — `togi build` writes `<stem>.d.ts` alongside each `.js` (and `.js.map`), for a single file and for a package; a failed build removes the stale `.d.ts` too. Types map as `Number`/`Int` → `number`, `Option<T>` → `T \| undefined`, `Result<T, E>` → `{ readonly ok: true; readonly value: T } \| { readonly ok: false; readonly error: E }`, a one-field `struct` → a branded type, an `enum` → a discriminated union, `Async` → `Promise<…>`, handled effects → a trailing `handlers` parameter; `Extern` becomes `unknown` (never `any`) |
| Postfix `.try`, `.await`, and `?` inside a function; chains such as `fetch(...).await.try?` | Compiles |
| Relative imports with `.tg` / `.tgx` / `.js` (in a package), package imports (`'react'`, `'node:fs/promises'`), namespace/default/side-effect imports, `export` declarations, `export default`, re-exports in a package | Compiles |
| `#[tag('kind')]` on an enum; `#[derive(Eq, Ord, Hash, Inspect, Decode, Encode)]` on a `struct`/`enum` (derived `Type::encode`/`Type::decode`/`Type::inspect`/`Type::cmp` emitted as `Type$encode` etc. and declared in the `.d.ts` for an exported type; `Eq` gives structural `==`/`!=`, `Ord` gives `Type::cmp` and ordering by fields/variant order); `#[test]` on a `fn` plus the `inspect(value, expected)` built-in and the `sumu test <path>` runner (prints `ok <name>` / `FAIL <name>: <error>` and `<passed> passed, <failed> failed`, exits 1 on any failure; `togi build` omits test functions); `unsafe { ... }` and `as` inside it; `//`, `/* ... */`, `/** ... */` comments | Compiles |
| Methods (`fn Type::name(self)`) and associated functions (`fn Type::new(…)`) on `struct`/`enum` types, dot calls, qualified calls and method values | Compiles — a method is emitted as a module-level `Type$name` function (the methods of an exported type are exported under that name); a method must be declared in the module that declares its type, and only on a `struct`/`enum` (see Methods) |
| Effect declarations, effect aliases, effect rows (`with Async + Log`), effect rows in function types, inference (private functions; exported functions must declare), native `Async`/`Js`, the `.await` rules, `handle` | Compiles — `fn` operations and `handle` emit by evidence passing (a trailing `$h` handlers object keyed by effect name; a closure takes it as a parameter, so the handler nearest its call wins, except a function value handed to JavaScript, which keeps the handlers in scope there); `ctl` operations compile to generators with a one-shot `resume` (a `ctl` operation used as a value still reports `togi/unsupported`) |
| JSX in `.tgx` files (in `.tg` files it does not parse): elements, self-closing elements, fragments (`<>…</>`), attributes (string, `{expr}`, shorthand boolean, `{...spread}`), `{expr}` and text children (standard JSX whitespace collapsing), intrinsic tags (`div`) and component tags (`Badge`, `UI.Card`); `key` is passed as the third argument; components return the built-in `Jsx` type | Compiles — each element emits a standard automatic-runtime call (`_jsx` / `_jsxs` / `_Fragment` imported from `'<jsxImportSource>/jsx-runtime'` — the `compilerOptions.jsxImportSource` of the nearest `tsconfig.json`, defaulting to `react` — only the helpers used; no custom runtime), and `.d.ts` renders `Jsx` as `unknown` so declarations stay valid without React types |
| `#[allow(rule, reason: '…')]` suppressions on any item (consumed by `sumu lint`; compilation ignores them) | Compiles — a suppression never stops a build |
| Other attributes (`#[extern(...)]`, `#[total]`) | Parses only |
| Refinement types (`Int where 0 <= self`, on parameters, return types, and through `export type Count = Int where 0 <= self` aliases) | Compiles — the predicate must be a pure `Bool` with `self` at the base type; a refined type behaves as its base type elsewhere, and a violated predicate throws `Error("refinement violation: …")` at runtime (at entry, resp. on return) |
| Function contracts as attributes (`#[requires(...)]`, `#[ensures(...)]`, with optional `name:` clause labels; `result` in `ensures` is the return value) | Compiles — each clause must be a pure `Bool` expression in the function's parameter scope (`result` additionally bound in `ensures`); a violated clause throws `Error("contract violation: requires/ensures …")` at runtime (at entry, resp. every return) |
| Turbofish type arguments (`id::<Int>(3)`) on functions and on methods of user types | Compiles |
| Named arguments for ordinary functions | Parses only |
| Associated paths on built-in types (`Map::new()`, `Set::new()` — turbofish included) | Compiles |
| Ranges as values (`let r = 1..3` is an `Array<Int>`; `1..=3` includes the end; in a `for` they stay counting loops) | Compiles |
| Nested `None` (`Some(None)`, matching `Some(None)`, `Map<K, Option<V>>` lookups, a generic `wrap<T>(x: T) -> Option<T>`) | Compiles — a nested absence is stored as `Symbol.for('togi.none:n')` and wrapped/unwrapped inline (ADR-0015, see the `Option` section) |
| Type checking of togi's own types: parameter annotations required, exported expression-body return types required (exported block-body functions may omit `-> ()` and default to `()`; private returns inferred), mismatches (`togi/type-mismatch`, naming the parameter at a call), record excess/missing fields and unknown field access (`togi/excess-field`, `togi/no-field`), nominal `struct`/`enum` construction and patterns, generics and turbofish, `Int` rules, `==` same-type rule, compile-time `match` exhaustiveness, method resolution, `?` against the return type | Compiles — a violation is a compile error (see Type checking) |
| Values from JavaScript: JS globals (MDN Web APIs such as `CSS`, `Intl`, `Temporal`, `Worker`, `BroadcastChannel`, `WebSocket` and the typed arrays, Web Audio (`AudioContext`, `GainNode`), Canvas2D/WebGL (`CanvasRenderingContext2D`, `WebGLRenderingContext`), WebRTC (`RTCPeerConnection`, `MediaStream`), and DOM event/element classes (`MouseEvent`, `HTMLCanvasElement`, `SVGElement`), plus `Bun`/`Deno`, recognized bare with no `globalThis.` workaround), npm and `node:` imports, `import.meta` (an `Extern` expression performing `Js`, including in statement position: `new URL('./worker.mjs', import.meta.url)`), and members, calls, indexes, and `new` on such values; `Array`/`String`/`Map`/`Set` members outside the built-in table; `undefined`; direct field/index writes on `Extern`/`JsArray`/`JsMap` values need no `let mut`; unannotated callback parameters passed directly to `Extern` calls, `new`, or intrinsic/`Extern` JSX attributes, or assigned to `Extern` members (`channel.onmessage = e => ...`, `pc.onicecandidate = e => ...`), infer from the body or bind to `Extern` | Compiles — typed `Extern` inside togi, but every such interaction is shadow-checked by TypeScript (ADR-0019, `togi/extern-type-error`) against the bundled libraries and installed `node_modules`/`@types/*`; a package that is not installed is skipped until it is, and its untyped callbacks do not trigger shadow TS7006 (full contextual typing still applies once `.d.ts` files are installed); `Unknown` is checked strictly (only patterns and type tests narrow it) |
| Optional or default parameters | Not syntax |
| Irrefutable patterns as function parameters (`fn f((a, b): (Int, Int))`); a refutable one is `togi/refutable-parameter` | Compiles |
| Local `fn` declarations inside a block (hoisted; `export` there is an error) | Compiles |
| Regular-expression literals, `null` as a value, `throw` statements, `try`/`catch` blocks, `switch`, `typeof`, `===`/`!==`, a unary left operand of `**`, `class`, `impl`, `interface`, macros | Not syntax |

Two limits are worth knowing. First, type checking covers
togi's own types (see Type checking), and values that come
from JavaScript (globals, package imports, and members of such
values) are typed `Extern` inside togi but shadow-checked by
TypeScript (ADR-0019): interactions with JS built-ins and with
packages installed in `node_modules` are checked against their
TypeScript declarations, while a package that is not installed
is skipped until it is installed. Second,
`match` exhaustiveness is checked at compile time over
togi's own types (see `match` and patterns); a `match` over an
`Extern` or `Unknown` subject still needs a catch-all `_` arm and
keeps a runtime throw behind it.

## Naming

Values and functions are camelCase. Types, enum variants, structs,
and components are PascalCase. Associated items use `::`
(`Shape::Circle`); members of a value use `.` (`user.name`).
