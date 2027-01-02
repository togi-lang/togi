//! ADR-0004 (`Unknown` soundness) and ADR-0032 (`#[test]`
//! hermeticity): an undecoded `Unknown` value must be rejected where
//! a concrete type is used, while `Extern` keeps passing through
//! the interim JavaScript hole unchanged; and a `#[test]` function
//! must declare the effects it performs, even when private.

use togi_db::{Database, Diagnostic, Package, SourceFile};
use togi_syntax::FileKind;

fn diagnostics(source: &str) -> Vec<Diagnostic> {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  togi_types::module_diagnostics(&db, package, file)
    .into_iter()
    .filter(|diagnostic| !diagnostic.is_warning())
    .collect()
}

fn rendered(source: &str) -> String {
  diagnostics(source)
    .iter()
    .map(|diagnostic| diagnostic.render("main.tg", source))
    .collect()
}

fn assert_has_code(source: &str, code: &str) {
  let found = diagnostics(source);
  assert!(
    found.iter().any(|d| d.code() == code),
    "expected a {code} diagnostic for {source:?}, got:\n{}",
    rendered(source)
  );
}

fn assert_clean(source: &str) {
  let found = diagnostics(source);
  assert!(
    found.is_empty(),
    "expected no diagnostics for {source:?}, got:\n{}",
    rendered(source)
  );
}

#[test]
fn unknown_arithmetic_is_rejected() {
  // ADR-0004: `u + 1` on an undecoded `Unknown` is a type error,
  // whichever side the `Unknown` is on.
  assert_has_code("fn f(u: Unknown) -> Int = u + 1\n", "togi/type-mismatch");
  assert_has_code("fn f(u: Unknown) -> Int = 1 + u\n", "togi/type-mismatch");
  assert_has_code("fn f(u: Unknown) -> Int = u * 2\n", "togi/type-mismatch");
  // The `Extern` hole is unchanged: arithmetic on an `Extern`
  // value (here, a JavaScript call result) still passes.
  assert_clean("fn f() -> Int = JSON.parse('1') + 1\n");
}

#[test]
fn unknown_call_is_rejected() {
  // ADR-0004: calling an undecoded `Unknown` is a type error.
  let source = "fn f(u: Unknown) -> Int = u()\n";
  assert_has_code(source, "togi/type-mismatch");
  assert!(
    rendered(source).contains("expected a function, found Unknown"),
    "{source:?}:\n{}",
    rendered(source)
  );
  // The `Extern` hole is unchanged: calling an `Extern` value
  // still passes.
  assert_clean("fn f() -> Int = JSON.parse('1')()\n");
}

#[test]
fn unknown_member_access_is_rejected() {
  // ADR-0004: member access on an undecoded `Unknown` is a type
  // error, both for a plain field and for an Option/Result method.
  let method = "fn f(u: Unknown) -> Int = u.unwrap()\n";
  assert_has_code(method, "togi/type-mismatch");
  assert!(
    rendered(method).contains("Unknown"),
    "{method:?}:\n{}",
    rendered(method)
  );
  let plain = "fn f(u: Unknown) -> Int = u.foo\n";
  assert_has_code(plain, "togi/type-mismatch");
  // The `Extern` hole is unchanged: member access on an `Extern`
  // value still passes.
  assert_clean("fn f() -> Int = JSON.parse('1').foo\n");
  assert_clean("fn f() -> Int = JSON.parse('1').unwrap()\n");
}

#[test]
fn unknown_index_is_rejected() {
  // ADR-0004: an undecoded `Unknown` cannot index an array — an
  // index must be an `Int`.
  assert_has_code(
    "fn f(arr: Array<Int>, u: Unknown) -> Int = arr[u]\n",
    "togi/int-expected",
  );
  // The `Extern` hole is unchanged: an `Extern` index still passes.
  assert_clean("fn f(arr: Array<Int>) -> Int = arr[JSON.parse('1')]\n");
  assert_clean("fn f(arr: Array<Int>) -> Int = arr[0]\n");
}

#[test]
fn test_function_performing_js_without_declaring_it_is_rejected() {
  // ADR-0032: a private `#[test]` is hermetic by default; touching
  // `Js` without `with Js` is a missing-effects error.
  let source = "#[test]\nfn touches_js() {\n  console.log('hi')\n}\n";
  assert_has_code(source, "togi/missing-effects");
}

#[test]
fn test_function_declaring_js_is_accepted() {
  // ADR-0032: saying `with Js` makes the same body legal.
  assert_clean("#[test]\nfn touches_js() with Js {\n  console.log('hi')\n}\n");
  // A pure `#[test]` needs no declaration.
  assert_clean("#[test]\nfn pure() {\n  inspect(1 + 1, '2')\n}\n");
}

#[test]
fn unsafe_int_literal_without_int_expectation_is_rejected() {
  // R1-1: inferred-as-`Int` literals are range-checked everywhere,
  // even with no `Int` expectation.
  for source in [
    "fn f() -> Int {\n  let x = 9007199254740993\n  x\n}\n",
    "fn f() -> Int = +9007199254740993\n",
    "fn f() -> Array<Int> = 0..9007199254740993\n",
    "fn f(x: Int) -> Int = match x {\n  9007199254740993 => 1\n  _ => 0\n}\n",
  ] {
    assert_has_code(source, "togi/int-expected");
  }
  assert_clean("fn f() -> Int {\n  let x = 9007199254740991\n  x\n}\n");
}

#[test]
fn unsafe_int_literal_in_number_and_unannotated_positions_is_rejected() {
  // ADR-0017 / ledger 17.5: an integer literal that cannot be
  // represented exactly is a compile error unqualified by position
  // — not only in an `Int` position.
  for source in [
    // `Number` positions (return and annotated `let`).
    "fn f() -> Number = 9007199254740993\n",
    "fn f() -> Number {\n  let x: Number = 9007199254740993\n  x\n}\n",
    // Negated and plus forms in a `Number` position.
    "fn f() -> Number = -9007199254740993\n",
    "fn f() -> Number = +9007199254740993\n",
    // Unannotated `let`: inferred, never forced to `Int`.
    "fn f() -> Int {\n  let x = 9007199254740993\n  1\n}\n",
    // Hex spelling of 2^53.
    "fn f() -> Number = 0x20000000000000\n",
  ] {
    assert_has_code(source, "togi/int-expected");
  }
  // A negated unsafe literal is reported once, not once per layer.
  let negated = diagnostics("fn f() -> Number = -9007199254740993\n");
  assert_eq!(
    negated
      .iter()
      .filter(|d| d.code() == "togi/int-expected")
      .count(),
    1,
    "expected exactly one int-expected diagnostic, got:\n{}",
    rendered("fn f() -> Number = -9007199254740993\n")
  );
  // The boundary itself is representable exactly in every position.
  assert_clean("fn f() -> Number = 9007199254740991\n");
  assert_clean("fn f() -> Number = -9007199254740991\n");
  // Fraction/exponent spellings are `Number` literals, not integer
  // literals, and stay accepted.
  assert_clean("fn f() -> Number = 1.5\n");
  assert_clean("fn f() -> Number = 1e3\n");
  assert_clean("fn f() -> Number = 1.5e2\n");
  // The `…n` spelling is a `BigInt`, exact at any magnitude.
  assert_clean("fn f() -> BigInt = 9007199254740993n\n");
}

#[test]
fn unknown_does_not_leak_through_operators_index_or_iteration() {
  // R1-4: an undecoded `Unknown` is rejected in every concrete use.
  for source in [
    "fn f(u: Unknown) -> Int = -u\n",
    "fn f(u: Unknown) -> Int = +u\n",
    "fn f(u: Unknown) -> Bool = !u\n",
    "fn f(u: Unknown) -> Int {\n  if u { 1 } else { 2 }\n}\n",
    "fn f(u: Unknown) -> Bool = u < 1\n",
    "fn f(u: Unknown) -> Int = u[0]\n",
    "fn f(u: Unknown) -> Int {\n  let mut s = 0\n  for x in u {\n    s += 1\n  }\n  s\n}\n",
    "fn f(u: Unknown) -> Int {\n  let mut x = 1\n  x += u\n  x\n}\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
  }
  // The `Extern` hole is unchanged in the same positions.
  assert_clean("fn f() -> Int = -JSON.parse('1')\n");
  assert_clean("fn f() -> Int {\n  if JSON.parse('true') { 1 } else { 2 }\n}\n");
}

#[test]
fn unsafe_int_literals_in_negative_and_nested_patterns_are_rejected() {
  // Finding #5: a signed literal and literals nested inside
  // compound patterns are range-checked just like a bare one.
  for source in [
    "fn f(x: Int) -> Int = match x {\n  -9007199254740993 => 1\n  _ => 0\n}\n",
    "fn f(xs: Array<Int>) -> Int = match xs {\n  [9007199254740993] => 1\n  _ => 0\n}\n",
    "fn f(o: Option<Int>) -> Int = match o {\n  Some(9007199254740993) => 1\n  _ => 0\n}\n",
    "fn f(p: (Int, Int)) -> Int = match p {\n  (9007199254740993, _) => 1\n  _ => 0\n}\n",
    "fn f(o: Option<Int>) -> Int = match o {\n  Some(-9007199254740993) => 1\n  _ => 0\n}\n",
    "fn f() -> Int = -9007199254740993\n",
    "fn f() -> Int = +9007199254740993\n",
  ] {
    assert_has_code(source, "togi/int-expected");
  }
  assert_clean(
    "fn f(o: Option<Int>) -> Int = match o {\n  Some(9007199254740991) => 1\n  _ => 0\n}\n",
  );
  assert_clean("fn f() -> Int = -9007199254740991\n");
}

#[test]
fn unknown_equality_against_concrete_is_rejected() {
  // Finding #8: an undecoded `Unknown` cannot be compared to a
  // concrete value; decode it first. Nested `Unknown` inside an
  // otherwise equal shape (`Some(None) == Some(None)`) still works.
  for source in [
    "fn f(u: Unknown) -> Bool = u == 1\n",
    "fn f(u: Unknown) -> Bool = u == 'a'\n",
    "fn f(u: Unknown) -> Bool = 1 == u\n",
    "fn f(u: Unknown) -> Bool = u != true\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
  }
  assert_clean("fn f() -> Bool = Some(None) == Some(None)\n");
  assert_clean("fn f() -> Bool = Some(Some(3)) == Some(None)\n");
}

#[test]
fn int_from_spread_argument_is_rejected() {
  // Finding #6: `Int::from(...xs)` is a type error, not a silent
  // lowering of the whole collection as the argument.
  assert_has_code(
    "fn f(xs: Array<Number>) -> Option<Int> = Int::from(...xs)\n",
    "togi/type-mismatch",
  );
  assert_clean("fn f(n: Number) -> Option<Int> = Int::from(n)\n");
}

#[test]
fn closure_mutable_capture_via_mutating_method_is_rejected() {
  // Finding #11 / ADR-0006: a closure cannot capture a `let mut`
  // binding mutably, including through a mutating collection
  // method (`xs.push(…)`), not only through assignment.
  assert_has_code(
    "fn f() -> Int {\n  let mut xs = [1, 2]\n  let g = () => xs.push(3)\n  xs.length\n}\n",
    "togi/mutable-capture",
  );
  assert_has_code(
    "fn f(mut xs: Array<Int>) -> Int {\n  let g = () => xs.push(3)\n  xs.length\n}\n",
    "togi/mutable-capture",
  );
  // A mutating method on the closure's own `mut` parameter, and a
  // direct (non-closure) mutation of a `let mut`, stay legal.
  assert_clean("fn f() -> Int {\n  let g = (mut ys: Array<Int>) => ys.push(3)\n  g([1])\n}\n");
  assert_clean("fn f() -> Int {\n  let mut xs = [1, 2]\n  xs.push(3)\n}\n");
}

#[test]
fn js_array_js_map_are_live_js_gated_references() {
  // ADR-0024 / ACS 32: `JsArray`/`JsMap` are distinct from the
  // value-semantics `Array`/`Map`; mutating them through an
  // immutable binding is allowed but performs `Js`.
  assert_clean("export fn f(a: JsArray<Int>) -> Int with Js {\n  a.push(1)\n  a.length\n}\n");
  assert_clean(
    "export fn f(m: JsMap<String, Int>) -> Int with Js {\n  m.set('k', 7)\n  m.size\n}\n",
  );
  // Without `with Js` the mutation is a missing-effects error
  // naming `Js`, not an assign-to-immutable error.
  let no_js = "export fn f(a: JsArray<Int>) -> Int {\n  a.push(1)\n  a.length\n}\n";
  assert_has_code(no_js, "togi/missing-effects");
  assert!(rendered(no_js).contains("Js"), "{}", rendered(no_js));
  assert_has_code(
    "export fn f(m: JsMap<String, Int>) -> Int {\n  m.set('k', 7)\n  m.size\n}\n",
    "togi/missing-effects",
  );
  // Distinctness: a `JsArray` is not an `Array` (and vice versa the
  // plain `Array` immutable gate below still applies).
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> = a\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "export fn f(a: Array<Int>) -> Int with Js {\n  a.push(1)\n  a.length\n}\n",
    "togi/assign-to-immutable",
  );
}

#[test]
fn to_js_and_from_conversions_are_typed_and_unchecked_is_unsafe_gated() {
  // ADR-0024 / ACS 34: `xs.toJs()` copies an `Array`/`Map` to the
  // live `JsArray`/`JsMap`; `Array::from`/`Map::from` copy back to
  // the value kind; the `fromJsUnchecked` forms reinterpret with
  // no copy and are only allowed inside `unsafe { ... }`. The
  // conversions are pure (like a non-mutating `slice` read), so
  // none of them needs a `with Js` row of its own.
  assert_clean("export fn f(xs: Array<Int>) -> JsArray<Int> = xs.toJs()\n");
  assert_clean("export fn f(m: Map<String, Int>) -> JsMap<String, Int> = m.toJs()\n");
  assert_clean("fn f(a: JsArray<Int>) -> Array<Int> = Array::from(a)\n");
  assert_clean("fn f(m: JsMap<String, Int>) -> Map<String, Int> = Map::from(m)\n");
  // The ACS 34 shape: pushing the `toJs()` result through an
  // immutable binding is the live-reference mutation ACS 32 pins.
  assert_clean(
    "export fn len(js: JsArray<Int>) -> Int with Js {\n  let xs = [1, 2]\n  let ys = xs.toJs()\n  ys.push(3)\n  ys.length\n}\n",
  );
  // A plain value-kind argument copies too (an extern `T[]` may
  // still project to `Array`).
  assert_clean("fn f(xs: Array<Int>) -> Array<Int> = Array::from(xs)\n");
  // Unchecked forms inside `unsafe`, tail and multi-statement.
  assert_clean("fn f(a: JsArray<Int>) -> Array<Int> = unsafe { Array::fromJsUnchecked(a) }\n");
  assert_clean(
    "fn f(m: JsMap<String, Int>) -> Map<String, Int> = unsafe { Map::fromJsUnchecked(m) }\n",
  );
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let xs = unsafe {\n    let copied = Array::fromJsUnchecked(a)\n    copied\n  }\n  xs\n}\n",
  );
  // Outside `unsafe` the unchecked forms are rejected, naming it.
  let outside = "fn f(a: JsArray<Int>) -> Array<Int> = Array::fromJsUnchecked(a)\n";
  assert_has_code(outside, "togi/type-mismatch");
  assert!(
    rendered(outside).contains("unsafe"),
    "{}",
    rendered(outside)
  );
  assert_has_code(
    "fn f(m: JsMap<String, Int>) -> Map<String, Int> = Map::fromJsUnchecked(m)\n",
    "togi/type-mismatch",
  );
  // Wrong argument kinds, and `toJs()` is not the value kind.
  assert_has_code(
    "fn f() -> Array<Int> = Array::from(3)\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Map<String, Int> = Map::from(a)\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(xs: Array<Int>) -> Array<Int> = xs.toJs()\n",
    "togi/type-mismatch",
  );
}

#[test]
fn unsafe_conversion_alias_escape_and_to_js_holes_are_rejected() {
  // F1: aliasing the unchecked conversion as a value inside
  // `unsafe` must not launder it: calling the alias outside
  // `unsafe` is rejected like a direct outside-`unsafe` use.
  let alias = "fn f(a: JsArray<Int>) -> Array<Int> {\n  let g = unsafe { Array::fromJsUnchecked }\n  g(a)\n}\n";
  assert_has_code(alias, "togi/type-mismatch");
  assert!(rendered(alias).contains("unsafe"), "{}", rendered(alias));
  // The alias chain and a closure derived inside `unsafe` are
  // tainted the same way.
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let g = unsafe { Array::fromJsUnchecked }\n  let h = g\n  h(a)\n}\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let g = unsafe { (x: JsArray<Int>) => Array::fromJsUnchecked(x) }\n  g(a)\n}\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(m: JsMap<String, Int>) -> Map<String, Int> {\n  let g = unsafe { Map::fromJsUnchecked }\n  g(m)\n}\n",
    "togi/type-mismatch",
  );
  // The pipe form through an alias is a call too.
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let g = unsafe { Array::fromJsUnchecked }\n  a |> g\n}\n",
    "togi/type-mismatch",
  );
  // Direct and pipe forms spelled at the use site stay rejected.
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> = a |> Array::fromJsUnchecked\n",
    "togi/type-mismatch",
  );
  // Calling the alias inside `unsafe`, or aliasing the checked
  // conversion, stays clean.
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let g = unsafe { Array::fromJsUnchecked }\n  unsafe { g(a) }\n}\n",
  );
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> = unsafe {\n  let g = Array::fromJsUnchecked\n  g(a)\n}\n",
  );
  assert_clean("fn f(a: JsArray<Int>) -> Array<Int> {\n  let g = Array::from\n  g(a)\n}\n");
  // F2: `toJs` is a call-form conversion on `Array`/`Map` only.
  // `Js*` (and `Extern`) receivers are rejected rather than
  // falling through the interim hole to a runtime
  // `a.toJs is not a function`.
  let js_array = "fn f(a: JsArray<Int>) -> JsArray<Int> = a.toJs()\n";
  assert_has_code(js_array, "togi/type-mismatch");
  assert!(
    rendered(js_array).contains("toJs"),
    "{}",
    rendered(js_array)
  );
  assert_has_code(
    "fn f(m: JsMap<String, Int>) -> JsMap<String, Int> = m.toJs()\n",
    "togi/type-mismatch",
  );
  assert_has_code("fn f(x: Extern) -> Int = x.toJs()\n", "togi/type-mismatch");
  // A bare member value is not the conversion either: there is
  // no copy arrow to bind.
  let bare = "fn f(xs: Array<Int>) -> Int {\n  let g = xs.toJs\n  xs.length\n}\n";
  assert_has_code(bare, "togi/type-mismatch");
  assert!(rendered(bare).contains("toJs"), "{}", rendered(bare));
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Int {\n  let g = a.toJs\n  a.length\n}\n",
    "togi/type-mismatch",
  );
}

#[test]
fn ieee_equals_and_rounding_arity_are_checked() {
  // R1-3 / ADR-0025: pure `ieeeEquals(other: Number) -> Bool` on
  // `Number` and `Int`; rounding methods take no arguments.
  assert_clean("fn f(n: Number) -> Bool = n.ieeeEquals(1.5)\n");
  assert_clean("fn f(n: Int) -> Bool = n.ieeeEquals(2)\n");
  assert_clean("fn f(n: Number) -> Int = n.floor()\n");
  assert_has_code("fn f() -> Int = (3.7).floor(1)\n", "togi/type-mismatch");
  assert_has_code(
    "fn f(n: Number) -> Bool = n.ieeeEquals()\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(n: Number) -> Bool = n.ieeeEquals(1, 2)\n",
    "togi/type-mismatch",
  );
  // ADR-0017: pure `Int.div(other: Int) -> Int` (no effect row),
  // exactly one argument; literal receivers are `Int`s.
  assert_clean("fn f(a: Int, b: Int) -> Int = a.div(b)\n");
  assert_clean("fn f() -> Int = 7.div(2)\n");
  assert_has_code("fn f(a: Int) -> Int = a.div()\n", "togi/type-mismatch");
  assert_has_code("fn f(a: Int) -> Int = a.div(1, 2)\n", "togi/type-mismatch");
}

#[test]
fn ref_cell_is_mutable_through_immutable_binding_in_closures() {
  // `Ref<T>`: an immutable `let r = Ref::new(…)` cell mutated
  // through its pure `get`/`set`/`update` methods, including from
  // a closure capturing `r` (the `let mut` mutable-capture
  // deadlock this solves).
  assert_clean(
    "fn f() -> Int {\n  let r = Ref::new(0)\n  r.set(41)\n  r.update((n) => n + 1)\n  r.get()\n}\n",
  );
  assert_clean(
    "fn f() -> Int {\n  let r = Ref::new(0)\n  let inc = () => r.update((n) => n + 1)\n  inc()\n  inc()\n  r.get()\n}\n",
  );
  // `Ref<T>` in annotation position, and `set`/`update` are
  // type-checked against the cell's `T`.
  assert_clean("fn f(r: Ref<Int>) -> Int = r.get()\n");
  assert_has_code(
    "fn f() -> Int {\n  let r = Ref::new(0)\n  r.set('x')\n  r.get()\n}\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f() -> Int = Ref::new(0, 1).get()\n",
    "togi/type-mismatch",
  );
}

#[test]
fn mutable_capture_hint_mentions_ref_new() {
  let source =
    "fn f() -> Int {\n  let mut xs = [1, 2]\n  let g = () => xs.push(3)\n  xs.length\n}\n";
  assert_has_code(source, "togi/mutable-capture");
  assert!(
    rendered(source).contains("Ref::new"),
    "{source:?}:\n{}",
    rendered(source)
  );
}

#[test]
fn imported_extern_class_is_usable_in_type_annotations() {
  // `import { Hono } from 'hono'` puts `Hono` in the value
  // namespace; used as a return type it resolves to the extern
  // (`Extern`) type, not `togi/unresolved-type`.
  assert_clean("import { Hono } from 'hono'\nexport fn createApp() -> Hono with Js = new Hono()\n");
  // A namespace import's member type (`THREE.Mesh`) is extern too.
  assert_clean("import * as THREE from 'three'\nfn f(m: THREE.Mesh) -> Int = 1\n");
}

#[test]
fn unknown_interpolation_in_string_is_rejected() {
  let source = "fn f(u: Unknown) -> String = `val=${u}`\n";
  assert_has_code(source, "togi/type-mismatch");
  assert!(
    rendered(source).contains("decode it first"),
    "{source:?}:\n{}",
    rendered(source)
  );
  // The `Extern` hole still interpolates unchecked.
  assert_clean("fn f() -> String = `val=${JSON.parse('1')}`\n");
  assert_clean("fn f(n: Int) -> String = `val=${n}`\n");
}

#[test]
fn derived_trait_method_call_suggests_associated_function() {
  let source = "#[derive(Hash)]\nstruct Counter { n: Int }\nfn f(c: Counter) -> Int = c.hash()\n";
  assert_has_code(source, "togi/no-method");
  assert!(
    rendered(source).contains("Counter::hash"),
    "{source:?}:\n{}",
    rendered(source)
  );
}

#[test]
fn handle_clause_naming_unknown_operation_hints_at_unhandled_effects() {
  // The clause names no operation in scope; the handled
  // expression performs `TodoStore`, so the diagnostic hints at it
  // (the import of the effect is the usual thing missing).
  let source = "effect TodoStore {\n  fn loadAll() -> String\n}\nfn f() -> String with TodoStore = handle loadAll() {\n  load() => 'x'\n}\n";
  assert_has_code(source, "togi/type-mismatch");
  let text = rendered(source);
  assert!(
    text.contains("handled expression performs effect(s) TodoStore"),
    "{source:?}:\n{text}"
  );
}

#[test]
fn pure_number_parse_int_and_parse_float_return_number() {
  assert_clean("fn f(s: String) -> Number = parseInt(s)\n");
  assert_clean("fn f(s: String) -> Number = parseInt(s, 16)\n");
  assert_clean("fn f(s: String) -> Number = parseFloat(s)\n");
  assert_clean("fn f(s: String) -> Number = Number(s)\n");
  // No `Js` effect is performed, and the `Number` result composes
  // with other pure numeric code without a declaration.
  assert_clean("fn f(s: String) -> Int = Int::from(parseInt(s)).unwrapOr(0)\n");
  assert_clean("fn f(s: String) -> Number = Number(s) + parseFloat(s)\n");
}

#[test]
fn unknown_alias_interpolation_in_string_is_rejected() {
  // `let v = u` aliases the `Unknown` parameter; interpolating the
  // alias must be rejected just like interpolating `u` directly.
  let source = "export fn f(u: Unknown) -> String {\n  let v = u\n  `val=${v}`\n}\n";
  assert_has_code(source, "togi/type-mismatch");
  assert!(
    rendered(source).contains("decode it first"),
    "{source:?}:\n{}",
    rendered(source)
  );
  // A second alias hop stays tainted.
  let chained = "fn f(u: Unknown) -> String {\n  let v = u\n  let w = v\n  `val=${w}`\n}\n";
  assert_has_code(chained, "togi/type-mismatch");
}

#[test]
fn top_level_let_shadows_pure_parse_int() {
  // A module-level `let parseInt = 5` shadows the pure built-in, so
  // calling it is calling a number — not the pure coercion.
  let source = "let parseInt = 5\nfn g() -> Number = parseInt('41')\n";
  assert_has_code(source, "togi/type-mismatch");
  // The unshadowed built-in stays pure and clean.
  assert_clean("fn g(s: String) -> Number = parseInt(s)\n");
}

#[test]
fn imported_parse_int_stays_extern_with_js() {
  // An imported (non-togi) `parseInt` shadows the pure built-in and
  // is an extern JavaScript call, not the pure `Number`-returning
  // coercion: its result is the `Extern` hole, assignable to `Int`
  // (the pure result `Number` would need an `Int` conversion), and
  // it declares `Js` when used from an exported function.
  assert_clean("import { parseInt } from './ext.js'\nfn g() -> Int = parseInt('41')\n");
  assert_clean(
    "import { parseInt } from './ext.js'\nexport fn g() -> Number with Js = parseInt('41')\n",
  );
}

#[test]
fn unsafe_taint_escapes_via_assignment_module_level_and_containers() {
  // HIGH-1a: assignment (not shadow `let`) sets taint, and a clean
  // reassignment clears it — both directions flow through the
  // binding, not the `let` that introduced it.
  let assign_set = "fn f(a: JsArray<Int>) -> Array<Int> {\n  let mut g = Array::from\n  g = unsafe { Array::fromJsUnchecked }\n  g(a)\n}\n";
  assert_has_code(assign_set, "togi/type-mismatch");
  assert!(
    rendered(assign_set).contains("unsafe"),
    "{}",
    rendered(assign_set)
  );
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let mut g = unsafe { Array::fromJsUnchecked }\n  g = Array::from\n  g(a)\n}\n",
  );
  // A clean shadow `let` still clears taint (existing behavior).
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let g = unsafe { Array::fromJsUnchecked }\n  let g = Array::from\n  g(a)\n}\n",
  );
  // HIGH-1b: a module-level tainted binding is visible inside
  // functions; a clean module binding, and a clean local shadow of
  // a tainted module binding, stay clean.
  let module_level =
    "let g = unsafe { Array::fromJsUnchecked }\nfn f(a: JsArray<Int>) -> Array<Int> = g(a)\n";
  assert_has_code(module_level, "togi/type-mismatch");
  assert_clean("let g = Array::from\nfn f(a: JsArray<Int>) -> Array<Int> = g(a)\n");
  assert_clean(
    "let g = unsafe { Array::fromJsUnchecked }\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let g = Array::from\n  g(a)\n}\n",
  );
  // HIGH-2a: taint stored in a record field / array element is
  // caught at the member/index call, and when aliased out first.
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { g: unsafe { Array::fromJsUnchecked } }\n  o.g(a)\n}\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { g: unsafe { Array::fromJsUnchecked } }\n  let h = o.g\n  h(a)\n}\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [unsafe { Array::fromJsUnchecked }]\n  arr[0](a)\n}\n",
    "togi/type-mismatch",
  );
  // Stores into a clean container taint it (field, index, push).
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let mut o = { g: Array::from }\n  o.g = unsafe { Array::fromJsUnchecked }\n  o.g(a)\n}\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let mut arr = [Array::from]\n  arr[0] = unsafe { Array::fromJsUnchecked }\n  arr[0](a)\n}\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let mut arr = [Array::from]\n  arr.push(unsafe { Array::fromJsUnchecked })\n  arr[0](a)\n}\n",
    "togi/type-mismatch",
  );
  // Clean containers stay clean.
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { g: Array::from }\n  o.g(a)\n}\n",
  );
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [Array::from]\n  arr[0](a)\n}\n",
  );
  // HIGH-2b: a call result carrying the unchecked conversion — via
  // a same-module function returning it, bound or called directly —
  // is tainted; the checked conversion returned the same way is not.
  assert_has_code(
    "fn leak() = unsafe { Array::fromJsUnchecked }\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let g = leak()\n  g(a)\n}\n",
    "togi/type-mismatch",
  );
  assert_has_code(
    "fn leak() = unsafe { Array::fromJsUnchecked }\nfn f(a: JsArray<Int>) -> Array<Int> = leak()(a)\n",
    "togi/type-mismatch",
  );
  assert_clean(
    "fn leak() = Array::from\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let g = leak()\n  g(a)\n}\n",
  );
  // Method calls on a conversion *result* value stay clean: the
  // `unsafe` grant covered producing the value, and `push`/`set`
  // on it reads no stored conversion out of a container.
  assert_clean(
    "fn f(a: JsArray<Int>) -> Int {\n  let mut aliased = unsafe { Array::fromJsUnchecked(a) }\n  aliased.push(9)\n  aliased.length\n}\n",
  );
  assert_clean(
    "fn f(m: JsMap<String, Int>) -> Int {\n  let mut aliased = unsafe { Map::fromJsUnchecked(m) }\n  aliased.set('k', 9)\n  9\n}\n",
  );
}

#[test]
fn unsafe_taint_may_merge_module_writes_and_field_sensitivity() {
  // HIGH-1 (round 3): a clean assignment on only one path must not
  // clear taint for the other path — may-analysis merge at branch
  // and loop boundaries (taint after = taint before OR branch end).
  let conditional_clear = "fn f(a: JsArray<Int>, cond: Bool) -> Array<Int> {\n  let mut g = unsafe { Array::fromJsUnchecked }\n  if cond { g = Array::from }\n  g(a)\n}\n";
  assert_has_code(conditional_clear, "togi/type-mismatch");
  assert!(
    rendered(conditional_clear).contains("unsafe"),
    "{}",
    rendered(conditional_clear)
  );
  let loop_clear = "fn f(a: JsArray<Int>, cond: Bool) -> Array<Int> {\n  let mut g = unsafe { Array::fromJsUnchecked }\n  while cond { g = Array::from }\n  g(a)\n}\n";
  assert_has_code(loop_clear, "togi/type-mismatch");
  // Both paths clean stay clean: a conditional clean assignment to
  // a clean binding, and the straight-line unconditional clear.
  assert_clean(
    "fn f(a: JsArray<Int>, cond: Bool) -> Array<Int> {\n  let mut g = Array::from\n  if cond { g = Array::from }\n  g(a)\n}\n",
  );
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let mut g = unsafe { Array::fromJsUnchecked }\n  g = Array::from\n  g(a)\n}\n",
  );
  // HIGH-2: module taint unions every may-write anywhere in the
  // module — a write inside a function body, and a write inside a
  // top-level conditional block, both taint the module binding.
  let fn_body_write = "let mut g = Array::from\nfn set() with Js { g = unsafe { Array::fromJsUnchecked } }\nexport fn f(a: JsArray<Int>) -> Array<Int> = g(a)\n";
  assert_has_code(fn_body_write, "togi/type-mismatch");
  assert!(
    rendered(fn_body_write).contains("unsafe"),
    "{}",
    rendered(fn_body_write)
  );
  let top_if_write = "let mut g = Array::from\nif true { g = unsafe { Array::fromJsUnchecked } }\nexport fn f(a: JsArray<Int>) -> Array<Int> = g(a)\n";
  assert_has_code(top_if_write, "togi/type-mismatch");
  // MED: field sensitivity — a record literal taints only the field
  // carrying the unchecked conversion; calling the clean sibling
  // field is allowed, calling the tainted field is not.
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let state = { items: unsafe { Array::fromJsUnchecked }, onDone: Array::from }\n  state.onDone(a)\n}\n",
  );
  assert_has_code(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let state = { items: unsafe { Array::fromJsUnchecked }, onDone: Array::from }\n  state.items(a)\n}\n",
    "togi/type-mismatch",
  );
}

#[test]
fn unsafe_taint_unified_propagation_closes_multi_hop_destructure_pattern_and_scan_escapes() {
  // HIGH-1: multi-hop slots agree both ways — a store through
  // `o.a.b` (and `arr[0][0]`) is read back through the same chain,
  // and a nested record literal read at depth is caught.
  for source in [
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { a: { b: unsafe { Array::fromJsUnchecked } } }\n  o.a.b(a)\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let mut o = { a: { b: Array::from } }\n  o.a.b = unsafe { Array::fromJsUnchecked }\n  o.a.b(a)\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let mut arr = [[Array::from]]\n  arr[0][0] = unsafe { Array::fromJsUnchecked }\n  arr[0][0](a)\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [[unsafe { Array::fromJsUnchecked }]]\n  arr[0][0](a)\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { a: { b: unsafe { Array::fromJsUnchecked } } }\n  let h = o.a.b\n  h(a)\n}\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
    assert!(rendered(source).contains("unsafe"), "{}", rendered(source));
  }
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { a: { b: Array::from } }\n  o.a.b(a)\n}\n",
  );
  // HIGH-2: destructuring binds (shorthand, renamed, array) take
  // their source slot's taint as a whole-name taint.
  for source in [
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let { g } = { g: unsafe { Array::fromJsUnchecked } }\n  g(a)\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let { g: f2 } = { g: unsafe { Array::fromJsUnchecked } }\n  f2(a)\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let [g] = [unsafe { Array::fromJsUnchecked }] else { panic('empty') }\n  g(a)\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { g: unsafe { Array::fromJsUnchecked } }\n  let { g } = o\n  g(a)\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [unsafe { Array::fromJsUnchecked }]\n  let [g] = arr else { panic('empty') }\n  g(a)\n}\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
    assert!(rendered(source).contains("unsafe"), "{}", rendered(source));
  }
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let { g, h } = { g: unsafe { Array::fromJsUnchecked }, h: Array::from }\n  h(a)\n}\n",
  );
  // HIGH-3: match / if-let / for pattern binds inherit subject
  // taint (the subject here is an element read off a tainted
  // container, or the container iterated itself).
  for source in [
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [unsafe { Array::fromJsUnchecked }]\n  match arr[0] { g => g(a) }\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [unsafe { Array::fromJsUnchecked }]\n  match arr { [g] => g(a) }\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [unsafe { Array::fromJsUnchecked }]\n  if let g = arr[0] { g(a) } else { a }\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [unsafe { Array::fromJsUnchecked }]\n  let mut out = Array::from(a)\n  for g in arr { out = g(a) }\n  out\n}\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
    assert!(rendered(source).contains("unsafe"), "{}", rendered(source));
  }
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let arr = [Array::from]\n  match arr[0] { g => g(a) }\n}\n",
  );
  // HIGH-4: a conditional/loop assignment inside a scanned fn
  // body taints its return (may-merge in the cross-body scan).
  for source in [
    "fn leak(c: Bool) {\n  let mut x = Array::from\n  if c { x = unsafe { Array::fromJsUnchecked } }\n  x\n}\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let g = leak(true)\n  g(a)\n}\n",
    "fn leak(c: Bool) {\n  let mut x = Array::from\n  while c { x = unsafe { Array::fromJsUnchecked } }\n  x\n}\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let g = leak(true)\n  g(a)\n}\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
    assert!(rendered(source).contains("unsafe"), "{}", rendered(source));
  }
  assert_clean(
    "fn leak(c: Bool) {\n  let mut x = Array::from\n  if c { x = Array::from }\n  x\n}\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let g = leak(true)\n  g(a)\n}\n",
  );
  // MED-5: leaking-fn recognition through a local alias and
  // through a record member holding the function.
  for source in [
    "fn leak() = unsafe { Array::fromJsUnchecked }\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let h = leak\n  let g = h()\n  g(a)\n}\n",
    "fn leak() = unsafe { Array::fromJsUnchecked }\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let g = { leak }.leak()\n  g(a)\n}\n",
    "fn leak() = unsafe { Array::fromJsUnchecked }\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let r = { leak }\n  let g = r.leak()\n  g(a)\n}\n",
    "fn leak() = unsafe { Array::fromJsUnchecked }\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let mut h = Array::from\n  h = leak\n  let g = h()\n  g(a)\n}\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
    assert!(rendered(source).contains("unsafe"), "{}", rendered(source));
  }
  assert_clean(
    "fn leak() = Array::from\nfn f(a: JsArray<Int>) -> Array<Int> {\n  let h = leak\n  let g = h()\n  g(a)\n}\n",
  );
}

#[test]
fn unsafe_taint_or_pattern_union_and_callee_expression_taint() {
  // HIGH-1: a name bound by several or-pattern alternatives is
  // tainted when ANY alternative binds it from a tainted slot
  // (may-analysis), in either alternative order.
  for source in [
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { x: Array::from, y: unsafe { Array::fromJsUnchecked } }\n  match o { { y: g } | { x: g } => g(a) }\n}\n",
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { x: Array::from, y: unsafe { Array::fromJsUnchecked } }\n  match o { { x: g } | { y: g } => g(a) }\n}\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
    assert!(rendered(source).contains("unsafe"), "{}", rendered(source));
  }
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> {\n  let o = { x: Array::from, y: Array::from }\n  match o { { y: g } | { x: g } => g(a) }\n}\n",
  );
  // HIGH-2: a callee expression (not just a name/member/index/call)
  // carrying taint is rejected at depth 0 — parenthesized or
  // conditional `unsafe` values alike.
  for source in [
    "fn f(a: JsArray<Int>) -> Array<Int> = (unsafe { Array::fromJsUnchecked })(a)\n",
    "fn f(a: JsArray<Int>, c: Bool) -> Array<Int> = (if c { unsafe { Array::fromJsUnchecked } } else { unsafe { Array::fromJsUnchecked } })(a)\n",
    "fn f(a: JsArray<Int>, c: Bool) -> Array<Int> = (match c { true => unsafe { Array::fromJsUnchecked }, false => unsafe { Array::fromJsUnchecked } })(a)\n",
  ] {
    assert_has_code(source, "togi/type-mismatch");
    assert!(rendered(source).contains("unsafe"), "{}", rendered(source));
  }
  // Controls: the same call inside `unsafe` passes, as do clean
  // parenthesized/conditional callees.
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> = unsafe { (unsafe { Array::fromJsUnchecked })(a) }\n",
  );
  assert_clean("fn f(a: JsArray<Int>) -> Array<Int> = unsafe { Array::fromJsUnchecked(a) }\n");
  assert_clean("fn f(a: JsArray<Int>) -> Array<Int> = (Array::from)(a)\n");
  assert_clean(
    "fn f(a: JsArray<Int>, c: Bool) -> Array<Int> = (if c { Array::from } else { Array::from })(a)\n",
  );
  assert_clean(
    "fn f(a: JsArray<Int>, c: Bool) -> Array<Int> = (match c { true => Array::from, false => Array::from })(a)\n",
  );
}

#[test]
fn handler_clause_params_carry_unsafe_conversion_taint() {
  // U5 (a): a plain handler-clause parameter receives the
  // unified facts transfer from the values it can receive — the
  // handled expression for a `return` clause, the operation call
  // sites for an operation clause — so an unchecked-conversion
  // value handed to a clause stays tainted inside the clause.
  let ret = "fn f(a: JsArray<Int>) -> Array<Int> with Js {\n\
       let _ = handle unsafe { Array::fromJsUnchecked } { return(g) => g(a) }\n\
       []\n\
       }\n";
  assert_has_code(ret, "togi/type-mismatch");
  assert!(rendered(ret).contains("unsafe"), "{}", rendered(ret));
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> with Js {\n\
     let _ = handle unsafe { Array::fromJsUnchecked } { return(g) => unsafe { g(a) } }\n\
     []\n\
     }\n",
  );
  let op = "effect Feed { fn feed(x: fn(JsArray<Int>) -> Array<Int>) -> Int }\n\
       fn f(a: JsArray<Int>) -> Array<Int> with Js + Feed {\n\
       let _ = handle feed(unsafe { Array::fromJsUnchecked }) { feed(g) => g(a) }\n\
       []\n\
       }\n";
  assert_has_code(op, "togi/type-mismatch");
  assert!(rendered(op).contains("unsafe"), "{}", rendered(op));
}

#[test]
fn handler_clause_pattern_params_resolve_and_carry_taint() {
  // U6: a destructuring handler-clause parameter lowers to a
  // synthetic `let <pattern> = $param<index>` at the top of the
  // clause body (operation and return clauses alike), so the
  // bound names resolve (no `togi/unresolved-name`) and the
  // seeded `$param<index>` facts replay through the pattern:
  // the tainted field stays tainted, a clean sibling does not.
  assert_clean(
    "effect Feed {\n  fn feed(x: { a: Int, b: Int }) -> Int\n}\n\
     fn f() -> Int with Feed = handle feed({ a: 1, b: 2 }) {\n\
       feed({ a, b }) => a + b\n\
     }\n\
     fn g() -> Int = handle ({ a: 1, b: 2 }) {\n\
       return({ a, b }) => a + b\n\
     }\n",
  );
  let ret = "fn f(a: JsArray<Int>) -> Array<Int> with Js {\n\
       let _ = handle unsafe { { g: Array::fromJsUnchecked } } { return({ g }) => g(a) }\n\
       []\n\
       }\n";
  assert_has_code(ret, "togi/type-mismatch");
  assert!(
    !diagnostics(ret)
      .iter()
      .any(|d| d.code() == "togi/unresolved-name"),
    "{}",
    rendered(ret)
  );
  assert!(rendered(ret).contains("unsafe"), "{}", rendered(ret));
  // Clean sibling field: only the tainted selector taints.
  assert_clean(
    "fn f(a: JsArray<Int>) -> Array<Int> with Js {\n\
     let _ = handle unsafe { { g: Array::fromJsUnchecked, h: Array::from } } { return({ g, h }) => h(a) }\n\
     []\n\
     }\n",
  );
  // Operation clause, block body: the synthetic let prepends to
  // the clause block.
  let op = "effect Feed { fn feed(x: { g: fn(JsArray<Int>) -> Array<Int> }) -> Int }\n\
       fn f(a: JsArray<Int>) -> Array<Int> with Js + Feed {\n\
       let _ = handle feed({ g: unsafe { Array::fromJsUnchecked } }) { feed({ g }) => { g(a) } }\n\
       []\n\
       }\n";
  assert_has_code(op, "togi/type-mismatch");
  assert!(rendered(op).contains("unsafe"), "{}", rendered(op));
}

#[test]
fn handler_op_clause_captures_call_site_facts_across_scopes_pipes_and_nested_handles() {
  // Block-local binding inside handled expression must stay tainted
  // when passed to an operation (captured while its scope is live).
  let block_local = "effect Feed { fn feed(x: fn(JsArray<Int>) -> Array<Int>) -> Array<Int> }\n\
       fn f(arr: JsArray<Int>) -> Array<Int> with Js {\n\
         handle (if true {\n\
           let g0 = unsafe { Array::fromJsUnchecked }\n\
           feed(g0)\n\
         } else { [] }) {\n\
           feed(g) => g(arr)\n\
         }\n\
       }\n";
  assert_has_code(block_local, "togi/type-mismatch");
  assert!(
    rendered(block_local).contains("unsafe"),
    "{}",
    rendered(block_local)
  );
  // Shadowing an outer tainted binding with a clean inner binding
  // inside the handled expression must NOT taint the clause param.
  assert_clean(
    "effect Feed { fn feed(x: fn(JsArray<Int>) -> Array<Int>) -> Array<Int> }\n\
     fn f(arr: JsArray<Int>) -> Array<Int> with Js {\n\
       let g0 = unsafe { Array::fromJsUnchecked }\n\
       handle (if true {\n\
         let g0 = Array::from\n\
         feed(g0)\n\
       } else { [] }) {\n\
         feed(g) => g(arr)\n\
       }\n\
     }\n",
  );
  // Piped operation call delivers the piped value as argument 0.
  let piped = "effect Feed { fn feed(x: fn(JsArray<Int>) -> Array<Int>) -> Array<Int> }\n\
       fn f(arr: JsArray<Int>) -> Array<Int> with Js {\n\
         handle (unsafe { Array::fromJsUnchecked } |> feed) {\n\
           feed(g) => g(arr)\n\
         }\n\
       }\n";
  assert_has_code(piped, "togi/type-mismatch");
  assert!(rendered(piped).contains("unsafe"), "{}", rendered(piped));
  // Operation performed inside a nested handle's clause body
  // reaches the outer handler for that effect.
  let nested = "effect Ping { fn ping() -> Array<Int> }\n\
       effect Feed { fn feed(x: fn(JsArray<Int>) -> Array<Int>) -> Array<Int> }\n\
       fn f(arr: JsArray<Int>) -> Array<Int> with Js {\n\
         handle (handle ping() { ping() => feed(unsafe { Array::fromJsUnchecked }) }) {\n\
           feed(g) => g(arr)\n\
         }\n\
       }\n";
  assert_has_code(nested, "togi/type-mismatch");
  assert!(rendered(nested).contains("unsafe"), "{}", rendered(nested));
  // Inner handle intercepting the same effect does not leak its
  // tainted call to an outer handler for that effect.
  assert_clean(
    "effect Feed { fn feed(x: fn(JsArray<Int>) -> Array<Int>) -> Array<Int> }\n\
     fn f(arr: JsArray<Int>) -> Array<Int> with Js {\n\
       handle (if true {\n\
         let _ = handle feed(unsafe { Array::fromJsUnchecked }) { feed(_) => [] }\n\
         feed(Array::from)\n\
       } else { [] }) {\n\
         feed(g) => g(arr)\n\
       }\n\
     }\n",
  );
}

#[test]
fn non_callable_template_tag_is_rejected() {
  // A tagged template's tag must be callable: a literal `Int` tag
  // and a `let`-bound `Int` tag are not.
  let literal = "fn f() -> String = 123`hi`\n";
  assert_has_code(literal, "togi/not-callable");
  assert!(
    rendered(literal).contains("expected a function (template tag), found Int"),
    "{}",
    rendered(literal)
  );
  let bound = "fn f() -> String {\n  let x = 123\n  x`hi`\n}\n";
  assert_has_code(bound, "togi/not-callable");
}

#[test]
fn unknown_template_tag_is_rejected() {
  // ADR-0004: an undecoded `Unknown` cannot be a template tag,
  // exactly as it cannot be called.
  let source = "fn f(u: Unknown) -> String = u`hi`\n";
  assert_has_code(source, "togi/not-callable");
  assert!(
    rendered(source).contains("expected a function (template tag), found Unknown"),
    "{}",
    rendered(source)
  );
}

#[test]
fn effectful_togi_template_tag_propagates_its_row() {
  // A togi tag's effect row is performed by the tagged template:
  // an exported caller must declare `with Log`, and declaring it
  // is clean.
  let undeclared = "effect Log { fn log(message: String) -> () }\n\
                    fn label(strings: Array<String>, v: Int) -> String with Log {\n\
                    \x20 log('x')\n\
                    \x20 strings[0] + `v=${v}`\n\
                    }\n\
                    export fn make() -> String = label`v=${1}`\n";
  assert_has_code(undeclared, "togi/missing-effects");
  let declared = undeclared.replace(
    "export fn make() -> String =",
    "export fn make() -> String with Log =",
  );
  assert_clean(&declared);
}

#[test]
fn tagged_template_interpolations_get_contextual_parameter_types() {
  // A closure inside `${...}` is inferred against the tag's
  // parameter type, so its unannotated parameter is an `Int`.
  let source = "fn applyTag(strings: Array<String>, f: fn(Int) -> Int) -> Int = f(41) + 1\n\
                export fn make() -> Int = applyTag`x=${x => x + 1}`\n";
  assert_clean(source);
}
