# Error codes

Every diagnostic printed by `togi` and `sumu` carries a stable code. This page lists
each code and what it means; terminal diagnostics link here. Codes are a stable
interface: scripts and editors may match on them.

## Syntax

<a id="togi-syntax"></a>

### `togi/syntax`

A generic parse error with no more specific habit code.

Example message: expected … but instead found …

<a id="togi-habit-arm-record"></a>

### `togi/habit-arm-record`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: a `{` after `=>` starts a block, not a record

<a id="togi-habit-array-type"></a>

### `togi/habit-array-type`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `[]` after a type is not togi syntax

<a id="togi-habit-new-collection"></a>

### `togi/habit-new-collection`

A habit diagnostic: `new Map(...)` / `new Set(...)` borrowed from JavaScript.
Collections are built with `Map::new(...)` / `Set::new(...)` (tuple pairs for
`Map`, e.g. `Map::new([('a', 1)])`); `new` is only for JS extern classes
(`new URL(...)`, `new RegExp(...)`). An exact fix rewrites the constructor
when the arguments already have the `::new` form.

Example message: `new Map(...)` is not togi: build collections with `Map::new(...)` (with tuple pairs, e.g. `Map::new([('a', 1)])`); `new` is only for JS extern classes (e.g. `new URL(...)`)

<a id="togi-habit-as-cast"></a>

### `togi/habit-as-cast`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `as` casts are only allowed inside `unsafe { … }` or as an argument to an extern (JS) call

<a id="togi-habit-assignment-expression"></a>

### `togi/habit-assignment-expression`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: assignment is a statement, not a value

<a id="togi-habit-async"></a>

### `togi/habit-async`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `async` is not togi syntax

<a id="togi-habit-attribute"></a>

### `togi/habit-attribute`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `@` is not togi syntax

<a id="togi-habit-attribute-equals"></a>

### `togi/habit-attribute-equals`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: expected `:` for a named attribute argument, not `=`

<a id="togi-habit-await"></a>

### `togi/habit-await`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: prefix `await` is not togi syntax

<a id="togi-habit-brace-fields"></a>

### `togi/habit-brace-fields`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: fields use `( … )`, not `{ … }`

<a id="togi-habit-class"></a>

### `togi/habit-class`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: togi has no `class` declarations

<a id="togi-habit-default-parameter"></a>

### `togi/habit-default-parameter`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: togi has no default parameters

<a id="togi-habit-effect-comma"></a>

### `togi/habit-effect-comma`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: expected `+` between effects, not `,`

<a id="togi-habit-export-type"></a>

### `togi/habit-export-type`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `export type` is not togi syntax

<a id="togi-habit-fn-closure"></a>

### `togi/habit-fn-closure`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `fn` closures are not togi syntax

<a id="togi-habit-fn-record-body"></a>

### `togi/habit-fn-record-body`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: this `{` is a block, not a record body

<a id="togi-habit-for-loop"></a>

### `togi/habit-for-loop`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: C-style `for` loops are not togi syntax

<a id="togi-habit-for-of"></a>

### `togi/habit-for-of`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: expected `in` in a `for` loop, not `of`

<a id="togi-habit-impl"></a>

### `togi/habit-impl`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: togi has no `impl` blocks

<a id="togi-habit-import-type"></a>

### `togi/habit-import-type`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `import type` is not togi syntax

<a id="togi-habit-increment"></a>

### `togi/habit-increment`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: togi has no `++`

<a id="togi-habit-interface"></a>

### `togi/habit-interface`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `interface` is not togi syntax

<a id="togi-habit-leading-operator"></a>

### `togi/habit-leading-operator`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: a line starting with a unary operator is a new statement

<a id="togi-habit-let-keyword"></a>

### `togi/habit-let-keyword`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `const` is not togi syntax

<a id="togi-habit-loop"></a>

### `togi/habit-loop`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `loop` is not togi syntax

<a id="togi-habit-method-shorthand"></a>

### `togi/habit-method-shorthand`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: object method shorthand is not togi syntax

<a id="togi-habit-none-compare"></a>

### `togi/habit-none-compare`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `None` equality comparisons are not togi syntax

<a id="togi-habit-null-value"></a>

### `togi/habit-null-value`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `null` is not a togi value

<a id="togi-habit-nullish"></a>

### `togi/habit-nullish`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `??` is not togi syntax

<a id="togi-habit-optional-chain"></a>

### `togi/habit-optional-chain`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `?.` is not optional chaining in togi

<a id="togi-habit-optional-parameter"></a>

### `togi/habit-optional-parameter`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: togi has no optional parameters

<a id="togi-habit-optional-type"></a>

### `togi/habit-optional-type`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `?` after a type is not togi syntax

<a id="togi-habit-pipe-closure"></a>

### `togi/habit-pipe-closure`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `|x|` closures are not togi syntax

<a id="togi-habit-pub"></a>

### `togi/habit-pub`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `pub` is not togi syntax

<a id="togi-habit-record-block"></a>

### `togi/habit-record-block`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: records cannot contain statements

<a id="togi-habit-record-comma"></a>

### `togi/habit-record-comma`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: expected `,` between record fields

<a id="togi-habit-record-spread"></a>

### `togi/habit-record-spread`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `..` is not spread syntax in a record

<a id="togi-habit-regex-literal"></a>

### `togi/habit-regex-literal`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: regular-expression literals are not togi syntax

<a id="togi-habit-return-newline"></a>

### `togi/habit-return-newline`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: an expression on the line after `return` is a new statement

<a id="togi-habit-return-type"></a>

### `togi/habit-return-type`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: expected `->` for a return type, not `:`

<a id="togi-habit-semicolon"></a>

### `togi/habit-semicolon`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: unexpected `;`: togi ends statements with a line break

<a id="togi-habit-string-quote"></a>

### `togi/habit-string-quote`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: backtick template strings are not togi syntax

<a id="togi-habit-struct-literal-header"></a>

### `togi/habit-struct-literal-header`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: a struct literal here would clash with the body block

<a id="togi-habit-switch"></a>

### `togi/habit-switch`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `switch` is not togi syntax

<a id="togi-habit-tagged-template"></a>

### `togi/habit-tagged-template`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: tagged template strings are not togi syntax

<a id="togi-habit-template-brace"></a>

### `togi/habit-template-brace`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `{{` starts a record interpolation in a togi string

<a id="togi-habit-template-dollar"></a>

### `togi/habit-template-dollar`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `${` is not togi syntax in a togi string

<a id="togi-habit-ternary"></a>

### `togi/habit-ternary`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `? :` is not togi syntax

<a id="togi-habit-try"></a>

### `togi/habit-try`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: prefix `try` is not togi syntax

<a id="togi-habit-turbofish"></a>

### `togi/habit-turbofish`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: expected `::` before the type arguments

<a id="togi-habit-type-comma"></a>

### `togi/habit-type-comma`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: expected `,` between type fields

<a id="togi-habit-type-names"></a>

### `togi/habit-type-names`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `boolean` is not a togi type

<a id="togi-habit-typeof"></a>

### `togi/habit-typeof`

A habit diagnostic: syntax borrowed from another language that togi deliberately rejects, with a hint naming the togi form.

Example message: `typeof` is not togi syntax

## Compiler

<a id="togi-unsupported"></a>

### `togi/unsupported`

The construct is valid-looking but outside the supported subset yet.

<a id="togi-unresolved-name"></a>

### `togi/unresolved-name`

A name is used that is not declared in scope.

Example message: name

<a id="togi-unresolved-type"></a>

### `togi/unresolved-type`

A type name cannot be found.

Example message: type

<a id="togi-duplicate-item"></a>

### `togi/duplicate-item`

Two items in a module share one name.

Example message: duplicate item name `{display}`

<a id="togi-assign-to-immutable"></a>

### `togi/assign-to-immutable`

A write through a name declared without `mut`: an assignment to the name, a field or an index, or a call of a mutating method such as `push`.

Example message: cannot write to `{name}.{field}` because `{name}` is not declared `mut`; declare it with `let mut`

For a `let`, add `mut`. A parameter or a name in a pattern can also be declared `mut`, which changes a local copy. A path that goes through a call, such as `m.get(k).push(v)`, cannot be written: get the value into a `let mut` name, change it, and set it back.

<a id="togi-mutable-capture"></a>

### `togi/mutable-capture`

A closure, `fn`, method, local `fn` or handler clause writes to a `let mut` binding declared outside that body — rebinds it or writes through it — including a top-level one. Return the new value, or share the state through a `Ref`.

<a id="togi-ambiguous-variant"></a>

### `togi/ambiguous-variant`

A bare variant name matches several enums in scope; qualify it.

<a id="togi-tag-field-clash"></a>

### `togi/tag-field-clash`

A record field clashes with the enum's `#[tag]` discriminant field.

Example message: variant field `{}` clashes with the discriminant tag `{}`

<a id="togi-missing-export"></a>

### `togi/missing-export`

An import names something the target module does not export.

<a id="togi-export-star-clash"></a>

### `togi/export-star-clash`

Two `export *` re-exports export the same name.

Example message: `{name}` is brought in by both `export *` from `{first_source}` and `{source}`; export it explicitly to resolve the clash

<a id="togi-import-cycle"></a>

### `togi/import-cycle`

Module imports form a cycle.

Example message: import cycle among togi modules: {}

<a id="togi-unresolved-module"></a>

### `togi/unresolved-module`

A relative module specifier does not resolve to a file in the package.

Example message: module `{source}` was not found in this package

<a id="togi-or-pattern"></a>

### `togi/or-pattern`

`or` patterns are not supported; split the arm instead.

Example message: or-pattern alternatives must bind the same names (the first binds {}; this one binds {})

<a id="togi-unknown-variant"></a>

### `togi/unknown-variant`

A variant or constructor name does not exist on the type.

Example message: variant

<a id="togi-pattern-field"></a>

### `togi/pattern-field`

A destructuring pattern names a field the value does not have (or misses one).

Example message: `{display}` has no field `{key_name}`{suffix}

<a id="togi-unnamed-construction"></a>

### `togi/unnamed-construction`

A multi-field constructor is being built positionally; name the fields.

Example message: `{display}` has one named field `{field_name}`, so write it by name: `{display} {{ {field_name}: … }}`

<a id="togi-positional-after-named"></a>

### `togi/positional-after-named`

A positional argument follows named arguments.

Example message: positional argument after named arguments in `{display}` construction; name the argument

<a id="togi-unnamed-field"></a>

### `togi/unnamed-field`

A named-pattern field is missing its name.

Example message: `{display}` has more than one field, so every field must have a name

<a id="togi-multiline-indent"></a>

### `togi/multiline-indent`

Continuation lines must be indented past the statement start.

Example message: this line does not start with the indentation of the closing `'''`

<a id="togi-never-call"></a>

### `togi/never-call`

A `Never`-typed value is being called or used as a value.

<a id="togi-constructor-spread"></a>

### `togi/constructor-spread`

Spread update (`...p`) applied to something that is not a struct.

<a id="togi-new-constructor"></a>

### `togi/new-constructor`

`new` applied to a togi constructor; call it directly.

Example message: `new` cannot construct a togi value: `{display}` is a togi constructor; call it without `new`: `{display}`

<a id="togi-missing-extension"></a>

### `togi/missing-extension`

A `.tg` module is imported without its extension resolving, or the specifier lacks one.

<a id="togi-tuple-index"></a>

### `togi/tuple-index`

A tuple is indexed with `.N` (Rust-style), not with brackets: write `pair.0` / `pair.1`
for the first and second elements, chain them for nested tuples (`nested.0.1.2`), or
destructure with `let (a, b) = …`. Tuples are not arrays, so `pair[0]` is rejected in
favor of `pair.0` — unlike an `Array`, a tuple has a fixed length and known element
types, and a bracket index could be any runtime value. The same error covers a `.N`
index that is out of range for the tuple (or too large to represent), and a `.N` index
applied to a value that is not a tuple (for example `n.0` on an `Int`). The one
exception is `.0` on a single-field unnamed newtype struct (`struct UserId(String)`):
a newtype is its payload at runtime, so `id.0` reads (and writes) the payload itself.

<a id="togi-array-pattern-on-tuple"></a>

### `togi/array-pattern-on-tuple`

The `[a, b]` array pattern is applied to a tuple: tuples destructure with the tuple
pattern instead — write `let (a, b) = pair` (fixed length, known element types), not
`let [a, b] = pair`. The array pattern is only for `Array` values, whose length is
known at runtime rather than by type.

<a id="togi-type-mismatch"></a>

### `togi/type-mismatch`

A value's type does not match the expected type.

<a id="togi-reference-key"></a>

### `togi/reference-key`

A `Map` or `Set` key, or an element that `includes`, `indexOf` or `lastIndexOf` looks for
in an `Array`, has a type that JavaScript compares by reference (ADR-0025): a struct with
named fields, a tuple, record, array, `Map`, `Set`, `Result`, function or promise, or an
enum with a variant that carries data. Two such values can be `==` and still be two keys.
An `Option` whose payload may itself be empty is not a key either. This applies even to a
struct with `#[derive(Hash)]`: `Hash` is the built-in generic bound (and `#[derive(Hash)]`
derives `Type::hash`), but native JavaScript `Map`/`Set` still compare concrete structs,
tuples and records by reference, so only value-compared key types (primitives, unit enums,
single-field newtypes over them) are accepted. For a key, use a string
that identifies the value (`` `${p.x},${p.y}` ``); in an `Array`, search with
`xs.some(x => x == value)` or `findIndex`.

Example message: `P` cannot be a `Map` key: JavaScript compares it by reference, so two values that are `==` do not match; use a string that identifies the value as the key, such as `${p.x},${p.y}`

<a id="togi-missing-annotation"></a>

### `togi/missing-annotation`

A parameter or binding that needs an annotation has none (and cannot be inferred).

<a id="togi-missing-return-type"></a>

### `togi/missing-return-type`

An exported expression-body function has no declared return type. (An exported block-body function may omit `-> ()` and defaults to `()`; only the expression-body form still requires `-> Type`.)

<a id="togi-cyclic-alias"></a>

### `togi/cyclic-alias`

A type alias refers to itself in a cycle.

<a id="togi-excess-field"></a>

### `togi/excess-field`

A record construction or pattern supplies a field the type does not have.

<a id="togi-int-expected"></a>

### `togi/int-expected`

An `Int` is required where a refinement or operation needs one.

<a id="togi-depth-exceeded"></a>

### `togi/depth-exceeded`

An expression (or pattern) is nested deeper than the type checker's or
name resolution's recursion limit, so checking stopped there instead of
silently treating the subtree as unchecked. Split it into smaller
expressions.

<a id="togi-recursive-inference"></a>

### `togi/recursive-inference`

Type inference recurses through the declaration being inferred.

<a id="togi-non-exhaustive-match"></a>

### `togi/non-exhaustive-match`

A `match` does not cover every variant/case of the scrutinee type.

<a id="togi-unreachable-arm"></a>

### `togi/unreachable-arm`

A `match` arm can never be reached (warning).

<a id="togi-refutable-parameter"></a>

### `togi/refutable-parameter`

A pattern parameter can fail to match; bind first, then match in the body.

<a id="togi-multiple-captures"></a>

### `togi/multiple-captures`

A call or constructor uses more than one `_` whole-argument placeholder (`add(_, _)`):
a call can capture at most one argument. Write an explicit arrow closure when more than
one parameter is needed (`(a, b) => add(a, b)`).

Example message: multiple `_` captures in one call: a call can capture at most one argument

<a id="togi-no-method"></a>

### `togi/no-method`

No method with that name exists on the receiver type.

<a id="togi-no-field"></a>

### `togi/no-field`

No field with that name exists on the type.

<a id="togi-missing-effects"></a>

### `togi/missing-effects`

The declared effect row omits effects the body performs. The related locations show
the steps from the function to the origin of each missing effect. For more than
eight steps, they show the first four and the last four.

<a id="togi-effect-mismatch"></a>

### `togi/effect-mismatch`

An effect row does not match the handled/declared row. Also on operation
rows: an operation declaring anything but the native effects `Async` and
`Js`; an `fn` handler clause performing `Async` its operation does not
declare (add `with Async` to the operation); an `fn` clause performing an
outer `ctl` effect (make the operation `ctl`); a `return`, `?`, `break`
or `continue` in an `fn` clause that tries to leave the enclosing
function or loop (make the operation `ctl`, so its clause runs as code
of the enclosing function); a `break`, `continue` or `?` in the
`return` clause of a handle with no `ctl` operation (the clause is an
ordinary function applied when the handled expression completes, so
it cannot leave the enclosing loop or function). Also when an `Async` or
`ctl` closure is handed to a call that would pass it to JavaScript or
store its promise/generator as a value: a `sort` comparator, a
`Map`/`Set` `forEach` callback, or an `Option`/`Result` combinator
callback. The nine `Array` higher-order methods (`map`, `filter`,
`forEach`, `find`, `findIndex`, `some`, `every`, `flatMap`, `reduce`)
are exempt: codegen loops over them in the enclosing convention
instead of handing the closure to JavaScript.

<a id="togi-return-effect-var"></a>

### `togi/return-effect-var`

A function type the signature produces in its return type does not name every
effect variable the signature declares, so the returned function's calling
convention is not known at its call sites: the caller selects the variant for
the join of the whole signature, but reads the produced function at the named
row. Write its row with all of them (`with e1 + e2`). This includes a produced
function type naming no variable (a plain `fn(Int) -> Int` return beside `e`,
an array element, or a concrete `with Ask` beside `e`); the exceptions are a
function type inside another function type's parameters (a callback the caller
supplies) and a pure record field beside an effectful one.

<a id="togi-missing-await"></a>

### `togi/missing-await`

An effectful call is used where its value is needed without `.await`.

<a id="togi-needless-await"></a>

### `togi/needless-await`

`.await` on a value that performs no effect (warning).

<a id="togi-unhandled-effect"></a>

### `togi/unhandled-effect`

An effect is performed where no handler for it is in scope. The related locations
show the steps from the top-level code to the origin of the effect. For more than
eight steps, they show the first four and the last four.

<a id="togi-missing-handler-clause"></a>

### `togi/missing-handler-clause`

A `handle` expression lacks a clause for an operation of a handled effect.

<a id="togi-ambiguous-operation"></a>

### `togi/ambiguous-operation`

A bare operation name belongs to several effects in scope; qualify it (`A::ping`).

Example message: ambiguous operation `{name}`: it belongs to several effects in scope ({listing}); qualify it

<a id="togi-effect-name-clash"></a>

### `togi/effect-name-clash`

Two effects in scope share a name.

<a id="togi-invalid-method-receiver"></a>

### `togi/invalid-method-receiver`

A method declaration whose receiver is not usable: the receiver is not a
`struct`/`enum` declared in this module, a generic receiver omits its type
parameters (`fn Pair::swap(self)` — write `fn Pair<T>::swap(self)`), or the
first parameter carries a redundant type annotation (`self: Point` — write
plain `self` / `mut self`).

Example message: method `swap` on generic type `Pair` must declare its type parameter on the receiver: write `fn Pair<T>::swap` (e.g. `fn Pair<T>::swap(self)`), or specialize the receiver with concrete types

<a id="togi-termination"></a>

### `togi/termination`

A `#[total]` / `#[decreases(p)]` termination contract (ADR-0029) the
body does not show: a direct recursive call whose `p` argument is not
written as `p - …`, or a `#[total]` function that calls itself without
any `#[decreases(...)]`.

Example message: recursive call to `f` does not decrease `n` as required by `#[decreases(n)]` (termination)

<a id="togi-unproven-contract"></a>

### `togi/unproven-contract`

A `#[requires]` / `#[ensures]` / `#[invariant]` contract obligation
(ADR-0029) the verification receipt does not report as proven —
runtime-guarded only — while strictContracts mode
(`togi.strictContracts` in `package.json`) is enabled, so unproven
contracts are errors instead of warnings.

Example message: unproven `ensures` obligation on `f` is runtime-guarded: strictContracts mode is enabled (`togi.strictContracts` in package.json), so unproven contracts are errors

<a id="togi-invariant-counterexample"></a>

### `togi/invariant-counterexample`

A `#[invariant(...)]` clause on a `while` loop (ADR-0029) is false:
the SMT solver found a counterexample to its initiation (it does not
hold before the first iteration) or preservation (it does not hold
after one execution of the loop body, assuming it held before).

Example message: loop invariant `s < 0` is false: initiation has a counterexample

<a id="togi-invalid-invariant"></a>

### `togi/invalid-invariant`

A `#[invariant(...)]` attribute is misused on a `while` loop
(ADR-0029): either another attribute annotates the loop (only
`#[invariant(...)]` may), or the `#[invariant(...)]` clause does not
take exactly one invariant argument.

Example message: `#[invariant(…)]` on a `while` loop takes exactly one invariant argument

<a id="togi-extern-type-error"></a>

### `togi/extern-type-error`

Shadow TypeScript checking found a type error at a JavaScript boundary (the TS code is in the message).

Example message: TS2345: Argument of type …

<a id="togi-no-std"></a>

### `togi/no-std`

A std feature is used in a package that sets `togi.noStd: true` in
`package.json` (ADR-0014): an `@togi-lang/std` import or re-export, a
`std` prelude effect (`Clock`, `Console`, `Net`, `Random`, `Task`) in
an effect row, one of their operations, or a `ctl` clause that uses
`resume` in any way other than ending each path in a tail `resume`
(or never resuming), which needs the general driver from
`@togi-lang/std` (ADR-0016). The error points at the `resume` use and
suggests making `resume(…)` the last thing on each path, or setting
`togi.noStd: false`. A user effect of the same name shadows the `std`
one and is not gated.

Example message: `Random` is a std effect, but this package sets `togi.noStd: true` in package.json, so std features are not available under noStd

<a id="togi-missing-std"></a>

### `togi/missing-std`

A `ctl` clause needs the general driver from `@togi-lang/std`
(ADR-0016: it does more than end in `resume`, or the handle otherwise
cannot be an inline loop), the package is a `std` package, and
`@togi-lang/std` cannot be resolved from the file. Install it (for
example `npm install @togi-lang/std`).

Example message: this `ctl` clause does more than end in `resume`, so it needs the general driver from `@togi-lang/std`, but `@togi-lang/std` is not installed or cannot be resolved from this file

## Lint

<a id="sumu-naming"></a>

### `sumu/naming`

A binding name does not follow the case convention for its kind (camelCase values, PascalCase types).

<a id="sumu-unused-binding"></a>

### `sumu/unused-binding`

A `let` binding is never used; prefix it with `_` if intentional.

<a id="sumu-unused-import"></a>

### `sumu/unused-import`

An imported name is never referenced.

<a id="sumu-unnecessary-mut"></a>

### `sumu/unnecessary-mut`

`let mut` where the binding is never reassigned or mutated.

<a id="sumu-architecture"></a>

### `sumu/architecture`

A `togi.rules` architecture rule is violated (denied import or effect).

<a id="sumu-no-unwrap"></a>

### `sumu/no-unwrap`

`.unwrap()`, `.expect(...)` or `panic(...)` outside a `#[test]` function.

<a id="sumu-swallowed-error"></a>

### `sumu/swallowed-error`

An error is discarded (`Err(_)` arm, or `.try.unwrapOr(...)` on a fallible expression).

<a id="sumu-wildcard-match"></a>

### `sumu/wildcard-match`

A bare `_` arm hides variant cases a `match` should enumerate.

<a id="sumu-empty-test"></a>

### `sumu/empty-test`

A `#[test]` function asserts nothing.

<a id="sumu-suspicious-op"></a>

### `sumu/suspicious-op`

Both operands of an operation are the same expression (`a.x == a.x`).

<a id="sumu-redundant-closure"></a>

### `sumu/redundant-closure`

A single-parameter closure only forwards its argument (`x => f(x)`).

<a id="sumu-unused-must-use"></a>

### `sumu/unused-must-use`

A fallible/`Option` result is discarded as a statement.

<a id="sumu-placeholder-reason"></a>

### `sumu/placeholder-reason`

An `#[allow(...)]` reason is a placeholder (`TODO`, `FIXME`, …) instead of a real reason.
