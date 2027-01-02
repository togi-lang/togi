use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::module_diagnostics;

pub(super) fn check(source: &str) -> Vec<String> {
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect()
}

#[test]
fn return_mismatch_is_a_type_error() {
  let diagnostics = check("fn add(a: Int, b: Int) -> String = a + b\n");
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].contains("togi/type-mismatch"),
    "{diagnostics:?}"
  );
  assert!(diagnostics[0].contains("String"), "{diagnostics:?}");
  assert!(diagnostics[0].contains("Int"), "{diagnostics:?}");
}

#[test]
fn bogus_root_still_checks_well_formed_children() {
  // S21 (#81, sh_c1): a top-level `count++` bogus-parses the whole file
  // root, but the well-formed items around it are still checked.
  let diagnostics = check(
    "export fn foo() -> Int = 1\ncount++\nfn bad() -> Int = 'not an int'\nlet y: Int = undefinedName\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/habit-increment")),
    "{diagnostics:?}"
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("expected Int, found String")),
    "{diagnostics:?}"
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/unresolved-name") && d.contains("undefinedName")),
    "{diagnostics:?}"
  );
  // The bogus statement itself stays skipped: no cascade for `count`.
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/unresolved-name") && d.contains("`count`")),
    "{diagnostics:?}"
  );
}

#[test]
fn bogus_root_from_bad_export_still_checks_children() {
  // S21 (#81, sh_c3): `export const …` bogus-parses the root; the `fn`
  // after it is checked anyway.
  let diagnostics = check("export const x = 1\nfn bad() -> Int = 'not an int'\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("expected a declaration after")),
    "{diagnostics:?}"
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("expected Int, found String")),
    "{diagnostics:?}"
  );
}

#[test]
fn wholly_bogus_file_reports_only_the_root_diagnostic() {
  let diagnostics = check("count++\n");
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].contains("togi/habit-increment"),
    "{diagnostics:?}"
  );
}

#[test]
fn duplicate_names_surface_through_module_diagnostics() {
  // The emission gate reads `module_diagnostics`, so a duplicate must
  // appear there (and block `.d.ts`/`.js` emission) for every shape.
  for source in [
    "struct S { x: Int, x: String }\n",
    "enum E { A, A }\n",
    "fn k(a: Int, a: Int) -> Int = a\n",
    "let c = (x: Int, x: Int) => x\n",
    "fn gen<T, T>(a: T) -> T = a\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/duplicate-item")),
      "{source:?}: {diagnostics:?}"
    );
  }
}

#[test]
fn unit_block_tail_value_is_discarded() {
  // S5: a `-> ()` block (or `if`/`match` in `()` position) may end
  // in a value of any type; it is discarded, no `let _ = ...` needed.
  for source in [
    "fn f() -> () {\n  1\n}\n",
    "fn f() -> () = 1\n",
    "fn f(mut xs: Array<Int>) -> () {\n  xs.push(1)\n}\n",
    "fn f(c: Bool, mut xs: Array<Int>) -> Int {\n  if c {\n    xs.push(1)\n  } else {\n    xs.push(2)\n  }\n  0\n}\n",
    "fn f(c: Bool, mut xs: Array<Int>) -> () {\n  if c { xs.push(1) } else { xs.push(2) }\n}\n",
    "fn f(n: Int, mut xs: Array<Int>) -> Int {\n  match n {\n    1 => xs.push(1),\n    _ => xs.push(2)\n  }\n  0\n}\n",
    "fn f(mut xs: Array<Int>) {\n  match xs.length {\n    0 => xs.push(1),\n    _ => xs.push(2)\n  }\n}\n",
    "fn f() -> () {\n  let _ = 1\n}\n",
    "effect Audit { fn audit(m: String) -> () }\nfn stamp(m: String) -> Int = m.length\nfn work() -> () with Audit = audit('x')\nfn main2() -> () {\n  handle work() {\n    audit(m) => { stamp(m) }\n  }\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
  // A non-`()` expected type still rejects a discarded-looking tail.
  for source in [
    "fn f() -> Int {\n  'a'\n}\n",
    "fn f(c: Bool) -> Int = if c { 1 } else { 'a' }\n",
    "fn f() -> Int {\n  return 'a'\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
}

#[test]
fn mut_self_allows_writing_the_receiver_copy() {
  // S3: `mut self` is a mutable local copy (ADR-0006); plain `self`
  // stays immutable.
  for source in [
    "struct Counter { n: Int }\nfn Counter::inc(mut self) -> Counter {\n  self.n += 1\n  self\n}\n",
    "struct Counter { n: Int }\nfn Counter::inc(mut self) -> Counter {\n  self.n += 1\n  self\n}\n",
    "struct Bag { xs: Array<Int> }\nfn Bag::add(mut self, x: Int) -> Bag {\n  self.xs.push(x)\n  self\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
  let diagnostics = check(
    "struct Counter { n: Int }\nfn Counter::inc(self) -> Counter {\n  self.n += 1\n  self\n}\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("self") && d.contains("let mut copy = self")),
    "{diagnostics:?}"
  );
}

#[test]
fn global_call_type_mismatch_names_the_qualified_variant() {
  // `Number(…)` resolves to the JavaScript global even though enum
  // `E` has a `Number` variant; the resulting type error must name
  // the qualified variant form.
  let diagnostics = check("enum E { Number(Int) }\nfn f() -> E = Number(1)\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")
      && d.contains("expected E, found Number")
      && d.contains("E::Number")),
    "{diagnostics:?}"
  );
  // The qualified form itself checks cleanly.
  let diagnostics = check("enum E { Number(Int) }\nfn f() -> E = E::Number(1)\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn if_without_else_in_value_position_is_rejected() {
  // S23 (#50): an `if` without `else` used as a value yields
  // `undefined` on the untaken path, so it must not type as the
  // then-branch value.
  for source in [
    // Unannotated `let` binding later used as `Int`.
    "fn f(c: Bool) -> Int {\n  let x = if c { 1 }\n  x\n}\n",
    // Annotated `let` binding.
    "fn f(c: Bool) -> Int {\n  let x: Int = if c { 1 }\n  x\n}\n",
    // Function body (`= expr`) with a declared return type.
    "fn f(c: Bool) -> Int = if c { 1 }\n",
    // Block tail of a function with a declared return type.
    "fn f(c: Bool) -> Int {\n  if c { 1 }\n}\n",
    // Call argument.
    "fn g(n: Int) -> Int = n\nfn f(c: Bool) -> Int = g(if c { 1 })\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/type-mismatch") && d.contains("without `else`")),
      "{source:?}: {diagnostics:?}"
    );
  }
  // With an `else`, the same shapes are legal.
  let diagnostics = check("fn f(c: Bool) -> Int {\n  let x = if c { 1 } else { 2 }\n  x\n}\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // A unit then-branch is `()` on both paths, so it stays legal.
  let diagnostics = check("fn f(c: Bool) -> Int {\n  let u = if c { let z = 1 }\n  1\n}\n");
  assert!(
    !diagnostics.iter().any(|d| d.contains("without `else`")),
    "{diagnostics:?}"
  );
}

#[test]
fn if_without_else_as_statement_is_legal() {
  // Statement position discards the value, so no `else` is needed:
  // as a statement in a block, and as a block tail discarded by an
  // enclosing discarded `if`/`match`.
  for source in [
    "fn f(c: Bool) -> Int {\n  if c { 1 }\n  0\n}\n",
    "fn f(c: Bool) {\n  while c {\n    if c { 1 }\n  }\n}\n",
    "fn f(c: Bool) -> Int {\n  if c { if c { 1 } }\n  0\n}\n",
    "fn f(c: Bool) -> Int {\n  let _ = if c { 1 }\n  0\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      !diagnostics.iter().any(|d| d.contains("without `else`")),
      "{source:?}: {diagnostics:?}"
    );
  }
}

#[test]
fn extern_callback_parameters_are_extern_not_unknown() {
  // An unannotated closure passed straight to an `Extern` call, `new`,
  // a record of options for one, or a JSX attribute types its
  // parameters `Extern` (the shadow TS checker validates them against
  // the real `@types/*` signatures), not `Unknown` holes that would
  // demand an annotation.
  for source in [
    "fn f() {\n  requestAnimationFrame(t => console.log(t))\n}\n",
    "fn f(el: HTMLElement) {\n  el.addEventListener('click', e => console.log(e.type))\n}\n",
    "fn f() {\n  Bun.serve({ fetch: req => new Response(req.url) })\n}\n",
    "fn f() {\n  let p = new Promise(resolve => resolve(1))\n}\n",
    "fn f() -> Jsx = <input onChange={e => console.log(e.target.value)} />\n",
  ] {
    let diagnostics = check(source);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/needs-type-annotation") || d.contains("togi/unresolved-name")),
      "{source:?}: {diagnostics:?}"
    );
  }
}

#[test]
fn extern_on_property_assignment_callbacks_infer_without_annotation() {
  // A4: `on*=` property assignment on an `Extern` object is an
  // extern callback slot, like `addEventListener`: the closure's
  // unannotated parameter binds to `Extern` when the body leaves
  // it unsolved, so no `togi/needs-type-annotation` is owed.
  for source in [
    "fn f() {\n  let channel = new BroadcastChannel('x')\n  channel.onmessage = e => console.log(e.data)\n}\n",
    "fn f(pc: RTCPeerConnection) {\n  pc.onicecandidate = e => console.log(e.type)\n}\n",
    "fn f(el: HTMLElement) {\n  el.onclick = e => console.log(e.bogus)\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/needs-type-annotation") || d.contains("togi/unresolved-name")),
      "{source:?}: {diagnostics:?}"
    );
  }
  // A plain togi struct field is not a JS callback slot: the same
  // shape still owes a type annotation for `e` (an `Extern` binding
  // would wave `e.bogus` through, as above).
  let diagnostics =
    check("struct S { cb: Unknown }\nfn f(mut s: S) {\n  s.cb = e => console.log(e.bogus)\n}\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/needs-type-annotation") && d.contains("`e`")),
    "{diagnostics:?}"
  );
}

#[test]
fn js_array_concrete_member_write_still_checks_expected_type() {
  // Regression (B2): `extern_member_write` (A4) must not bypass
  // concrete target-type checking on `JsArray`/`JsMap` objects:
  // `length` has the concrete type `Int`, so `1.5` mismatches
  // instead of being inferred as an extern callback argument.
  let diagnostics = check("fn f() with Js {\n  let a = [1].toJs()\n  a.length = 1.5\n}\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  // The `on*=` extern callback slot that A4 exists for still
  // infers its closure parameter as `Extern` (no annotation owed).
  let diagnostics = check(
    "fn f() {\n  let channel = new BroadcastChannel('x')\n  channel.onmessage = e => console.log(e.data)\n}\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/needs-type-annotation") || d.contains("togi/unresolved-name")),
    "{diagnostics:?}"
  );
}

#[test]
fn import_meta_is_extern_and_performs_js() {
  // `import.meta` is the JS module metadata object: it types as
  // `Extern` and reading it performs `Js`, so a `with Js` reader
  // is clean while a pure reader is an effect mismatch.
  let diagnostics = check("fn f() with Js {\n  let u = import.meta.url\n  console.log(u)\n}\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check("fn f() -> Int with Async {\n  let u = import.meta.url\n  0\n}\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-effects") && d.contains("performs effects Js")),
    "{diagnostics:?}"
  );
}

#[test]
fn tail_if_without_else_in_inferred_unit_closure_is_legal() {
  // A tail `if` without `else` in a closure/function whose return type
  // is inferred (not a concrete non-`()` type) types as `()` instead
  // of erroring, discarding the then-branch value.
  for source in [
    "fn f(flag: Bool) {\n  let onKey = () => { if flag { console.log('x') } }\n  onKey()\n}\n",
    "fn f(c: Bool) {\n  if c { console.log('x') }\n}\n",
    // A diverging then-branch (`return`/`panic`, type `Never`)
    // still falls through to `()` on the untaken path.
    "fn f(c: Bool) {\n  let onKey = () => { if c { return } }\n  onKey()\n}\n",
    "fn f(c: Bool) {\n  if c { panic('x') }\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      !diagnostics.iter().any(|d| d.contains("without `else`")),
      "{source:?}: {diagnostics:?}"
    );
  }
  // A concrete non-`()` expectation still rejects it.
  let diagnostics = check("fn f(c: Bool) -> Int {\n  if c { 1 }\n}\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("without `else`")),
    "{diagnostics:?}"
  );
}

#[test]
fn extern_field_writes_need_no_mut() {
  // `Ref`/JS values are references: writing a field of an `Extern`
  // value through an immutable binding is legal (it performs `Js`),
  // while rebinding the name and writing a plain record still need
  // `mut`.
  for source in [
    "fn f(canvas: HTMLElement) {\n  let ctx = canvas.getContext('2d')\n  ctx.fillStyle = 'red'\n}\n",
    "fn f(el: HTMLElement) {\n  el.textContent = 'hi'\n}\n",
    "fn f(canvas) {\n  let ctx = canvas.getContext('2d')\n  ctx.fillStyle = 'red'\n}\n",
    "fn f() {\n  let el = document.querySelector('div')\n  el.textContent = 'hi'\n}\n",
    "let el = document.querySelector('div')\nel.textContent = 'hi'\n",
    "fn f(canvas: HTMLElement) {\n  canvas.getContext('2d').fillStyle = 'red'\n}\n",
    "fn f(el: HTMLElement) {\n  el['data-x'] = '1'\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/assign-to-immutable")),
      "{source:?}: {diagnostics:?}"
    );
  }
  let diagnostics = check("fn f() -> Int {\n  let p = { x: 1 }\n  p.x = 2\n  p.x\n}\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/assign-to-immutable")),
    "{diagnostics:?}"
  );
  // Through an unannotated togi helper the JS value's inferred
  // return prunes to `Unknown` (`Extern` fits a return variable
  // without binding it in `assignable`), so the write needs `mut`
  // like any other non-reference binding — never a soundness hole,
  // just no exemption. (The Round 4a draft waved this through by
  // treating every unsolved `Var` as a JS reference; reverted.)
  let diagnostics = check(
    "fn firstEl(selector: String) {\n  let el = document.querySelector(selector)\n  if el.isSome() { el } else { panic('none') }\n}\nfn f() {\n  let status = firstEl('#status')\n  status.textContent = 'hi'\n}\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/assign-to-immutable")),
    "{diagnostics:?}"
  );
}

#[test]
fn plain_var_field_writes_need_mut() {
  // An unsolved inference variable is not a JS reference: a plain
  // togi value arriving through a helper, or an unannotated
  // parameter, still needs `mut` for a field write (ADR-0006),
  // exactly like a concrete record binding.
  for source in [
    "fn id(x) {\n  x\n}\nfn f() {\n  let p = id({ x: 1 })\n  p.x = 2\n}\n",
    "fn g(p) {\n  p.x = 1\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/assign-to-immutable")),
      "{source:?}: {diagnostics:?}"
    );
  }
  // With `mut` the same writes are legal.
  let diagnostics =
    check("fn id(x) {\n  x\n}\nfn f() {\n  let mut p = id({ x: 1 })\n  p.x = 2\n}\n");
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/assign-to-immutable")),
    "{diagnostics:?}"
  );
}

#[test]
fn unit_tail_if_binds_expected_var_to_unit() {
  // A tail `if` without `else` in a closure checked against
  // `() -> T` produces `()`, so `T` binds to `Unit` — it must not
  // stay open for the sibling argument to pin to `Int` while the
  // closure discards its `1` and returns `undefined`.
  let diagnostics = check(
    "fn call<T>(f: fn() -> T, x: T) {\n}\nfn main(c: Bool) {\n  call(() => { if c { 1 } }, 5)\n}\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  // With an `else` the closure really returns `Int`, and `T = Int`
  // accepts the sibling argument.
  let diagnostics = check(
    "fn call<T>(f: fn() -> T, x: T) {\n}\nfn main(c: Bool) {\n  call(() => { if c { 1 } else { 2 } }, 5)\n}\n",
  );
  assert!(
    !diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn omitted_return_block_fn_discards_differing_branch_types() {
  // A block-body function with an omitted return type returns `()`:
  // a tail `if`/`match` discards differing branch values, exactly
  // like an explicit `-> ()`.
  for source in [
    "fn g(b: Bool) {\n  let mut xs = [1]\n  let mut m: Map<String, Int> = Map::new()\n  if b { xs.push(2) } else { m.set('k', 1) }\n}\n",
    "fn g(n: Int) {\n  let mut xs = [1]\n  let mut m: Map<String, Int> = Map::new()\n  match n { 1 => xs.push(2), _ => m.set('k', 1) }\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
  // Expression-body functions keep their inferred return type, as
  // do closures.
  for source in [
    "fn f(x: Int) = x + 1\nfn g() -> Int = f(41)\n",
    "fn apply(f: fn(Int) -> Int) -> Int = f(41)\nfn g() -> Int = apply(x => x + 1)\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn omitted_return_tail_if_match_infers_when_branches_agree() {
  // A private block function with an omitted return type whose tail
  // `if`/`match` branches agree keeps the branches' type as its
  // return type (only disagreeing branches discard to `()`).
  for source in [
    "fn pick(b: Bool) {\n  if b { 1 } else { 2 }\n}\nfn main() -> Int {\n  let n: Int = pick(true)\n  n\n}\n",
    "fn sign(x: Int) {\n  if x >= 0 { 'positive' } else { 'negative' }\n}\nfn main() -> String {\n  let s: String = sign(1)\n  s\n}\n",
    "fn pick(n: Int) {\n  match n { 1 => 1, _ => 2 }\n}\nfn main() -> Int {\n  let n: Int = pick(1)\n  n\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn omitted_return_tail_if_honors_explicit_return() {
  // An explicit `return <value>` pins the return variable before
  // the tail, so the tail branches are checked against it: agreeing
  // branches pass, disagreeing branches still error.
  let diagnostics = check(
    "fn f(b: Bool) {\n  if b { return 1 }\n  if b { 2 } else { 3 }\n}\nfn main() -> Int {\n  let n: Int = f(true)\n  n\n}\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check("fn f(b: Bool) {\n  if b { return 1 }\n  if b { 2 } else { 'no' }\n}\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn omitted_return_tail_if_after_comment_discards_differing_branches() {
  // A comment before the tail `if` does not stop the tail from
  // discarding to `()` when its branches disagree.
  let diagnostics = check(
    "fn g(b: Bool) {\n  let mut xs = [1]\n  let mut m: Map<String, Int> = Map::new()\n  // comment\n  if b { xs.push(2) } else { m.set('k', 1) }\n}\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn expression_body_tail_mismatch_still_errors() {
  for source in [
    "fn pick(flag: Bool) = if flag { 1 } else { 'one' }\n",
    "fn pick(n: Int) = match n { 1 => 1, _ => 'one' }\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
}

#[test]
fn generic_expression_body_closure_tail_mismatch_still_errors() {
  // `call` is generic in its callback's result type, so the closure
  // has no concrete expected return to pin (or discard) against.
  let diagnostics = check(
    "fn call<T>(f: fn(Bool) -> T) -> T = f(true)\nlet x = call(b => if b { 1 } else { 'no' })\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn omitted_return_nested_else_if_chain_discards() {
  let diagnostics = check(
    "fn g(a: Bool, b: Bool) {\n  let mut xs = [1]\n  let mut m: Map<String, Int> = Map::new()\n  if a { xs.push(2) } else if b { m.set('k', 1) } else { xs.push(3) }\n}\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // Agreeing nested branches keep the inferred return type.
  let diagnostics = check(
    "fn sign(x: Int) {\n  if x > 0 { 'pos' } else if x < 0 { 'neg' } else { 'zero' }\n}\nfn main() -> String {\n  let s: String = sign(1)\n  s\n}\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn omitted_return_nested_match_arm_if_discards() {
  let diagnostics = check(
    "fn g(n: Int, b: Bool) {\n  let mut xs = [1]\n  let mut m: Map<String, Int> = Map::new()\n  match n { 1 => if b { xs.push(2) } else { m.set('k', 1) }, _ => xs.push(3) }\n}\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn omitted_return_explicit_return_pins_nested_else_if() {
  let diagnostics = check(
    "fn f(a: Bool, b: Bool) {\n  if a { return 1 }\n  if a { 2 } else if b { 3 } else { 'no' }\n}\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn extern_callback_typing_does_not_leak_across_calls() {
  // A closure handed to a nested *togi* call is not a JS callback,
  // even when that call is itself an argument of an `Extern` call:
  // `x` must not silently become `Extern` (which would wave
  // `x.bogus()` through and owe no annotation).
  let diagnostics =
    check("fn consume(f) {\n  f(1)\n}\nfn f() {\n  console.log(consume(x => x.bogus()))\n}\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/needs-type-annotation") && d.contains("`x`")),
    "{diagnostics:?}"
  );
  // Likewise an unresolved togi component's callback attribute:
  // `props` has no known type, but the component is togi code, so
  // `x` infers normally instead of becoming `Extern` (an `Extern`
  // `x` would owe no annotation and wave `x.bogus()` through).
  let source = "fn Card(props) {\n  props\n}\nfn f() -> Jsx = <Card onClick={x => x.bogus()} />\n";
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tgx".to_owned(), source.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect::<Vec<_>>();
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/needs-type-annotation") && d.contains("`x`")),
    "{diagnostics:?}"
  );
}

#[test]
fn extern_jsx_render_prop_child_closure_is_extern_but_togi_child_is_not() {
  // A7: an imported (Extern) component's direct closure child is a
  // JS callback slot (`<For>{task => …}</For>`), so `task` is
  // `Extern` and needs no annotation.
  let source = "import { For } from 'solid-js'\n\
fn f(xs: Array<{ title: String }>) -> Jsx = <For each={xs}>{task => <li>{task.title}</li>}</For>\n";
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tgx".to_owned(), source.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect::<Vec<_>>();
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // A togi component's closure child is togi code: `x` still owes
  // an annotation (unresolved `fn Card(props)` like the attribute
  // case above).
  let source = "fn Card(props) {\n  props\n}\nfn f() -> Jsx = <Card>{x => x.bogus()}</Card>\n";
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tgx".to_owned(), source.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect::<Vec<_>>();
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/needs-type-annotation") && d.contains("`x`")),
    "{diagnostics:?}"
  );
}

#[test]
fn plain_refutable_let_is_rejected() {
  // Owner-approved soundness rule: a plain `let` pattern must match
  // every value of its type (see `patterns.rs` for the full matrix);
  // `let … else` / `match` handle the failing case.
  let diagnostics = check("fn f(opt: Option<Int>) -> Int {\n  let Some(x) = opt\n  x\n}\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/refutable-parameter") && d.contains("let … else")),
    "{diagnostics:?}"
  );
}

#[test]
fn derive_eq_allows_equality_and_structural_compare() {
  // `#[derive(Eq)]` admits `==` on the type (ADR-0009).
  let diagnostics = check(
    "#[derive(Eq)]\nstruct User { id: Int, name: String }\n\
     fn same(a: User, b: User) -> Bool = a == b\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // Without the derive, `==` on a nominal type is an error.
  let diagnostics = check(
    "struct User { id: Int, name: String }\n\
     fn same(a: User, b: User) -> Bool = a == b\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("requires `#[derive(Eq)]`")),
    "{diagnostics:?}"
  );
}

#[test]
fn nested_unknown_equality() {
  // Bare `None` has type `Unknown`; nested inside `Option`/`Result`
  // it must still compare against a concrete payload type.
  for text in [
    "fn f() -> Bool = Some(None) == Some(None)\n",
    "fn f() -> Bool = Ok(None) == Ok(None)\n",
    "fn f() -> Bool = Some(Some(3)) == Some(None)\n",
    "fn f() -> Bool = [None, Some(1)] == [None, Some(1)]\n",
    "fn f() -> Bool = Some([1]) == Some([1])\n",
    "fn f() -> Bool = (1, 'a') == (1, 'a')\n",
  ] {
    let diagnostics = check(text);
    assert!(diagnostics.is_empty(), "{text}: {diagnostics:?}");
  }
  // Genuinely different shapes still mismatch.
  let diagnostics = check("fn f() -> Bool = Some(1) == Some('a')\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn derive_encode_decode_inspect_signatures() {
  // `encode: fn(Type) -> Unknown`, `decode: fn(Unknown) ->
  // Result<Type, String>`, `inspect: fn(Type) -> String` (pure).
  let diagnostics = check(
    "#[derive(Eq, Inspect, Decode, Encode)]\nstruct User { id: Int, name: String }\n\
     fn roundTrip(u: User) -> String with Js {\n\
       let raw: Unknown = User::encode(u)\n\
       let text: String = User::inspect(u)\n\
       match User::decode(raw) {\n\
         Ok(decoded) => text\n\
         Err(error) => error\n\
       }\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // A derived function its type does not derive is no method.
  let diagnostics = check("struct User { id: Int }\nfn f(u: User) -> Unknown = User::encode(u)\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("paths with ::")),
    "{diagnostics:?}"
  );
  // An unknown derive name is a diagnostic of its own.
  let diagnostics = check("#[derive(Frobnicate)]\nstruct User { id: Int }\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/unknown-derive")),
    "{diagnostics:?}"
  );
}

#[test]
fn decode_builtin_decodes_inline_types() {
  // A record type decodes inline from an `Extern` boundary value.
  let diagnostics = check(
    "fn parse(raw: String) -> Result<{ id: Int, name: String }, String> =\n\
       decode::<{ id: Int, name: String }>(JSON.parse(raw))\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // Exactly one raw argument: `Unknown` itself accepts any value.
  let diagnostics =
    check("fn parse(raw: Unknown) -> Result<Int, String> = decode::<Int>(raw, raw)\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("expected 1 arguments")),
    "{diagnostics:?}"
  );
  // Unsupported shapes are rejected like a derived codec's fields.
  for text in [
    "fn parse(raw: Unknown) -> Result<Extern, String> = decode::<Extern>(raw)\n",
    "fn parse(raw: Unknown) -> Result<Map<Int, String>, String> =\n\
       decode::<Map<Int, String>>(raw)\n",
    "fn parse(raw: Unknown) -> Result<fn(Int) -> Int, String> =\n\
       decode::<fn(Int) -> Int>(raw)\n",
  ] {
    let diagnostics = check(text);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/unsupported-derive")),
      "{text}: {diagnostics:?}"
    );
  }
  // A user-defined `decode` shadows the built-in: the turbofish is
  // the user's generic parameter, so `Extern` is not rejected.
  let diagnostics = check(
    "fn decode<T>(value: Unknown) -> Result<T, String> = Err('no')\n\
     fn parse(raw: Unknown) -> Result<Unknown, String> = decode::<Extern>(raw)\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn jsx_component_props_are_type_checked() {
  fn check_tgx(source: &str) -> Vec<String> {
    let db = Database::default();
    let file = SourceFile::new(&db, "m.tgx".to_owned(), source.to_owned(), FileKind::Tgx);
    let package = Package::new(&db, String::new(), vec![file]);
    module_diagnostics(&db, package, file)
      .iter()
      .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
      .collect()
  }
  let badge = "\
export struct Props { title: String, count: Int }\n\
export fn Badge({ title, count }: Props) -> Jsx = <span>{title}</span>\n";
  // Correct props (struct parameter) pass.
  let diagnostics = check_tgx(&format!(
    "{badge}export fn App() -> Jsx = <Badge title=\"hi\" count={{1}} />\n"
  ));
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // A wrong-typed prop is a type mismatch.
  let diagnostics = check_tgx(&format!(
    "{badge}export fn App() -> Jsx = <Badge title={{123}} count={{1}} />\n"
  ));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("String") && d.contains("Int")),
    "{diagnostics:?}"
  );
  // A missing required prop is diagnosed.
  let diagnostics = check_tgx(&format!(
    "{badge}export fn App() -> Jsx = <Badge title=\"hi\" />\n"
  ));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/no-field") && d.contains("missing required prop `count`")),
    "{diagnostics:?}"
  );
  // An unknown prop is diagnosed.
  let diagnostics = check_tgx(&format!(
    "{badge}export fn App() -> Jsx = <Badge title=\"hi\" count={{1}} extra={{2}} />\n"
  ));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/no-field") && d.contains("has no prop `extra`")),
    "{diagnostics:?}"
  );
  // `key` is not a prop and never diagnosed.
  let diagnostics = check_tgx(&format!(
    "{badge}export fn App() -> Jsx = <Badge title=\"hi\" count={{1}} key=\"b\" />\n"
  ));
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // Individual parameters are props by name.
  let chip = "export fn Chip(title: String) -> Jsx = <span>{title}</span>\n";
  let diagnostics = check_tgx(&format!(
    "{chip}export fn App() -> Jsx = <Chip title=\"hi\" />\n"
  ));
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check_tgx(&format!(
    "{chip}export fn App() -> Jsx = <Chip title={{1}} />\n"
  ));
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  // A record parameter's fields are the props.
  let tag = "export fn Tag(props: { label: String }) -> Jsx = <span>{props.label}</span>\n";
  let diagnostics = check_tgx(&format!(
    "{tag}export fn App() -> Jsx = <Tag label={{2}} />\n"
  ));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("String") && d.contains("Int")),
    "{diagnostics:?}"
  );
}

#[test]
fn inspect_builtin_takes_any_value_and_a_string() {
  let diagnostics = check("#[test]\nfn t() {\n  inspect(42, '42')\n  inspect('x', 'x')\n}\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // The expected string must be a String.
  let diagnostics = check("#[test]\nfn t() {\n  inspect(42, 42)\n}\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn annotated_let_mismatch_is_a_type_error() {
  let diagnostics = check("let x: Int = 'a'\n");
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].contains("togi/type-mismatch"),
    "{diagnostics:?}"
  );
}

#[test]
fn pipe_placeholder_segment_infers_the_left_type() {
  // `parts.filter(…) |> _.map(…)`: the lifted segment's parameter
  // must be the filtered array's type before its body is checked,
  // or `.map` on the unconstrained parameter defaults to
  // `Option::map`.
  let diagnostics = check(
    "enum ContentPart { Text(String), Summary { text: String, kind: String } }\n\
     fn extractSummary(parts: Array<ContentPart>) -> Array<String> {\n\
       parts\n\
         .filter(part => match part { Summary { text, kind } => true, Text(_) => false })\n\
         |> _.map(part => match part { Summary { text, kind } => text, Text(_) => '' })\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn pipe_arrow_segment_infers_the_left_type() {
  let diagnostics = check(
    "enum ContentPart { Text(String), Summary { text: String, kind: String } }\n\
     fn extractSummary(parts: Array<ContentPart>) -> Array<String> {\n\
       parts\n\
         |> x => x.map(part => match part { Summary { text, kind } => text, Text(_) => '' })\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn directly_called_closure_infers_its_argument_type() {
  let diagnostics = check("let ys: Array<Int> = (xs => xs.map(n => n + 1))([1, 2])\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // The inference must not merely silence mismatches.
  let diagnostics = check("let ys: Array<String> = (xs => xs.map(n => n + 1))([1, 2])\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn closure_param_annotation_checked_against_expected() {
  // #43: an annotated closure parameter that does not fit the
  // expected function type is a type error (and nothing else).
  for source in [
    "let f: fn(Int) -> Int = (s: String) => s.length\n",
    "let f: fn(Int) -> Int = (a, b) => a + b.length\n",
    "fn ap(f: fn(Int) -> Int) -> Int = f(1)\nlet r = ap((xs: Array<Int>) => xs.length)\n",
    "fn apply<A, B>(f: fn(A) -> B, a: A) -> B = f(a)\nlet n: Int = apply((s: String) => s.length, 5)\n",
    "fn compose<A, B, C>(f: fn(A) -> B, g: fn(B) -> C) -> fn(A) -> C = a => g(f(a))\nlet h = compose((n: Int) => 'x', (n: Int) => n + 1)\n",
    "let xs: Array<Int> = [1]\nlet ys = xs.map((s: String) => s.length)\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
  // Matching annotations, supertype annotations, and fewer
  // parameters than the expected type stay legal.
  for source in [
    "let f: fn(Int) -> Int = (n: Int) => n + 1\n",
    "let f: fn(Int) -> Number = (n: Number) => n + 1\n",
    "let f: fn(Int, Int) -> Int = (a: Int) => a\n",
    "fn apply<A, B>(f: fn(A) -> B, a: A) -> B = f(a)\nlet n: Int = apply((s: String) => s.length, 'hi')\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn top_level_let_binding_type_is_stored_not_fresh_per_use() {
  // S6b (Rust-style B′): a top-level `let` type is resolved once at
  // its declaration and stored; every later use reads that type.
  // An undetermined binding (an `Unknown` hole outside a function
  // type) is diagnosed at the declaration instead of being
  // re-typed freshly per use (#44: `xs.push(1)` then `xs[0]` read
  // as `String` used to check clean and print `undefined`).
  for source in [
    // `s` derives from `xs[0]` after `xs.push(1)`: `s.length` must
    // no longer check clean (the declarations are undetermined).
    "let mut xs = []\nxs.push(1)\nlet s = xs[0]\nconsole.log(s.length)\n",
    "let mut xs = []\nxs.push(1)\nlet t: Array<String> = xs\nlet s: String = t[0]\nconsole.log(s.length)\n",
    "let mut cache = None\ncache = Some(1)\nlet s: Option<String> = cache\nlet n: Int = match s { Some(v) => v.length, None => 0 }\nconsole.log(n)\n",
    "let mut m = Map::new()\nm.set('a', 1)\nlet v: Option<String> = m.get('a')\nconsole.log(v)\n",
    "let mut xs = []\nfn useIt() -> String {\n  xs.push(1)\n  let s: String = xs[0]\n  s\n}\nconsole.log(useIt())\n",
    // Undetermined let used incompatibly twice, in one function.
    "let hole = []\nfn f() -> Int {\n  hole.push(1)\n  let s: String = hole[0]\n  s.length\n}\nconsole.log(f())\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/needs-type-annotation")),
      "{source}: {diagnostics:?}"
    );
  }
  // Annotated and fully determined bindings keep one stored type
  // at every use and stay legal.
  for source in [
    "let mut xs: Array<Int> = []\nxs.push(1)\nlet n: Int = xs[0]\nconsole.log(n)\n",
    "let mut xs = [1]\nxs.push(2)\nlet n: Int = xs[0]\nconsole.log(n)\n",
    "let x = 'a'\nlet n: Int = x.length\nconsole.log(n)\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn top_level_try_hole_needs_dynamic_annotation() {
  // ADR-0013 exception (S6b): a `.try` error payload is a deliberate
  // dynamic hole, but an unannotated top-level `.try` binding is
  // still undetermined at declaration; annotating the error slot
  // dynamic (`Extern`) makes the binding (and `.error.message`)
  // legal.
  let unannotated = "let caught = JSON.parse('x').try\nconsole.log(caught.error.message)\n";
  let diagnostics = check(unannotated);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/needs-type-annotation") && d.contains("caught")),
    "{diagnostics:?}"
  );
  let annotated = "fn fail() -> String = 'x'\nlet caught: Result<String, Unknown> = fail().try\nconsole.log(caught.error.message)\nconsole.log(caught.ok)\n";
  let diagnostics = check(annotated);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn top_level_generic_fn_binding_instantiates_per_use() {
  // S6b exception: a binding whose value is a generic fn item
  // keeps per-use generic instantiation (holes inside the fn type).
  for source in [
    "let g = Array::from\nfn f(a: JsArray<Int>) -> Array<Int> = g(a)\n",
    "let g = Array::from\nfn f(a: JsArray<String>) -> Array<String> = g(a)\nfn h(b: JsArray<Int>) -> Array<Int> = g(b)\nconsole.log(f(['a']), h([1]))\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn array_from_with_mapper_types_by_source() {
  // `Array::from(source, map)` is `Array<B>` with
  // `map: fn(A, Int) -> B` over string, array and iterable sources.
  for source in [
    "fn up(c: String, i: Int) -> String = c\nfn f() -> Array<String> = Array::from('ab', up)\n",
    "fn f() -> Array<String> = Array::from('ab', (c, i) => c)\n",
    "fn f() -> Array<Int> = Array::from([1, 2], (n, i) => n + i)\n",
    "fn f(s: Set<Int>) -> Array<Int> = Array::from(s, (n, i) => n)\n",
    "fn f() -> Array<Int> = Array.from([1, 2], (n, i) => n + i)\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
  // The mapper's result drives `B`: returning the index where a
  // `String` element is declared mismatches.
  let diagnostics = check("fn f() -> Array<String> = Array::from('ab', (c, i) => i)\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  // The mapper may ignore the index, but gets no third argument.
  let diagnostics = check("fn f() -> Array<String> = Array::from('ab', c => c)\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check("fn f() -> Array<String> = Array::from('ab', (c, i, xs) => c)\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  // A non-iterable source and a third argument are rejected.
  for source in [
    "fn f() -> Array<Int> = Array::from(3, (n, i) => n)\n",
    "fn f() -> Array<Int> = Array::from([1], (n, i) => n, 2)\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
}

#[test]
fn top_level_shadowing_resolves_to_nearest_binding() {
  // #45: a later top-level `let` shadows the earlier one for every
  // later reference (top-level statements and function bodies).
  for source in [
    "let x: Int = 1\nlet x = 'a'\nlet y: Int = x\nfn f() -> Int = x\nconsole.log(y, f())\n",
    "let x = 'a'\nlet x = x.length\nfn f() -> String = x\nconsole.log(f())\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
  // Shadowing with a compatible type stays legal, and the second
  // binding's own initializer sees the first binding.
  let diagnostics = check("let x: Int = 1\nlet x = 2\nlet y: Int = x\nconsole.log(y)\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check("let x = 'a'\nlet x = x.length\nlet n: Int = x\nconsole.log(n)\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn many_module_bindings_still_resolve_and_shadow() {
  // Scaling guard for `module_binding`: ~1,000 items whose bodies look
  // up module-level names. The indexed lookup must keep this fast
  // (no per-lookup scan/clone of every item) and preserve the
  // sequential/shadowing rules: a top-level statement sees earlier
  // `let`s, a `fn` body sees all of them, last binding wins.
  use std::fmt::Write as _;

  let mut source = String::from("let counter: Int = 0\nlet shadowed: Int = 1\n");
  for i in 0 .. 800 {
    let _ = writeln!(source, "fn f{i}(x: Int) -> Int = x + counter + {}", i % 7);
  }
  source.push_str("let a0: Int = 1\n");
  for i in 1 .. 200 {
    let _ = writeln!(source, "let a{i}: Int = a{} + f{i}(0)", i - 1);
  }
  source.push_str(
    "let shadowed = 's'\nfn use_shadowed() -> String = shadowed\nconsole.log(use_shadowed())\n",
  );
  let diagnostics = check(&source);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn generic_parameter_operations_are_checked() {
  // #46: arithmetic and member access on a rigid generic `T` are
  // errors — `T` promises nothing (no numeric or member structure),
  // whatever the instantiation later turns out to be.
  for source in [
    "fn bad<T>(x: T) -> Int = x + 1\nconsole.log(bad('s'))\n",
    "fn bad<T>(x: T) -> Int = x.length\nconsole.log(bad(1))\n",
    "fn bad<T>(x: T) -> Int = x[0]\n",
    "fn bad<T>(x: T) -> Int = x.foo()\n",
    "fn bad<T>(x: T) -> Bool = x < x\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
  // The generic parameter itself still flows at type `T`.
  for source in [
    "fn id<T>(x: T) -> T = x\nlet n: Int = id(1)\n",
    "fn fst<A, B>(p: (A, B)) -> A = match p { (a, _) => a }\n",
    "fn bad<T>(x: T) -> Int = 1\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn open_record_param_cannot_widen_to_wider_record() {
  // #42: a parameter annotated `{ a: Int }` (an open row) does not
  // possess a `b` field; returning/passing it where
  // `{ a: Int, b: String }` is expected is a mismatch.
  for source in [
    "fn widen(p: { a: Int }) -> { a: Int, b: String } = p\nlet q = widen({ a: 1 })\nlet n: Int = q.b.length\nconsole.log(n)\n",
    "fn widen(p: { a: Int }) -> { a: Int, b: String } {\n  let q: { a: Int, b: String } = p\n  q\n}\n",
    "fn take(p: { a: Int, b: String }) -> Int = p.a\nfn widen(p: { a: Int }) -> Int = take(p)\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
  // Width subtyping the other way stays legal: a record with more
  // fields fits a narrower open expectation, and an open parameter
  // fits the same open expectation.
  for source in [
    "fn widen(p: { a: Int }) -> { a: Int } = p\nlet r = { a: 1, b: 'x' }\nlet q = widen(r)\nconsole.log(q.a)\n",
    "fn widen(p: { a: Int }) -> { a: Int } = p\nfn again(p: { a: Int }) -> { a: Int } = widen(p)\n",
    "fn take(p: { a: Int }) -> Int = p.a\nlet r = { a: 1, extra: true }\nlet n = take(r)\nconsole.log(n)\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn nested_capture_in_an_inner_call_names_the_trap_and_the_fix() {
  // `_.price` lifts at `addTax`, not at the outer `map`: the error
  // must say so and point at the arrow spelling.
  let diagnostics = check(
    "struct Item { name: String, price: Number }\n\
     fn addTax(rate: Number, price: Number) -> Number = price + price * rate\n\
     let items = [Item { name: 'pen', price: 10 }]\n\
     let taxes = items.map(addTax(0.2, _.price))\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains(
      "lifts only the \
         innermost call argument"
    ) && d.contains("x => f(..., x.field)")),
    "{diagnostics:?}"
  );
  // The spelling the hint names does type-check.
  let diagnostics = check(
    "struct Item { name: String, price: Number }\n\
     fn addTax(rate: Number, price: Number) -> Number = price + price * rate\n\
     let items = [Item { name: 'pen', price: 10 }]\n\
     let b = items.map(item => addTax(0.2, item.price))\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// Applies a diagnostic's (first) fix to `source`, returning the
/// edited text.
pub(super) fn apply_fix(source: &str, diagnostics: &[togi_db::Diagnostic], code: &str) -> String {
  let diagnostic = diagnostics
    .iter()
    .find(|diagnostic| diagnostic.code() == code)
    .unwrap_or_else(|| panic!("no {code} diagnostic in {diagnostics:?}"));
  let fix = diagnostic
    .fixes()
    .first()
    .unwrap_or_else(|| panic!("{code} diagnostic carries no fix: {diagnostic:?}"));
  let mut edited = source.to_owned();
  for edit in fix.edits.iter().rev() {
    let start = u32::from(edit.range.start()) as usize;
    let end = u32::from(edit.range.end()) as usize;
    edited.replace_range(start .. end, &edit.replacement);
  }
  edited
}

pub(super) fn diagnostics_of(source: &str) -> Vec<togi_db::Diagnostic> {
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  module_diagnostics(&db, package, file)
}

#[test]
fn missing_annotation_fix_inserts_the_inferred_parameter_type() {
  let source = "fn add(a: Int, b) -> Int = a + b\n";
  let diagnostics = diagnostics_of(source);
  let edited = apply_fix(source, &diagnostics, "togi/missing-annotation");
  assert_eq!(edited, "fn add(a: Int, b: Int) -> Int = a + b\n");
  let after = diagnostics_of(&edited);
  assert!(
    after.is_empty(),
    "after the fix the program must type-check: {after:?}"
  );
}

#[test]
fn missing_return_type_fix_inserts_the_inferred_return_type() {
  let source = "export fn greet(name: String) = `hi ${name}`\n";
  let diagnostics = diagnostics_of(source);
  let edited = apply_fix(source, &diagnostics, "togi/missing-return-type");
  assert_eq!(
    edited,
    "export fn greet(name: String) -> String = `hi ${name}`\n"
  );
  let after = diagnostics_of(&edited);
  assert!(
    after.is_empty(),
    "after the fix the program must type-check: {after:?}"
  );
}

#[test]
fn new_collection_is_rejected_with_exact_fix() {
  for (source, expected) in [
    (
      "let m: Map<String, Int> = new Map()\n",
      "let m: Map<String, Int> = Map::new()\n",
    ),
    (
      "let s: Set<Int> = new Set([1, 2])\n",
      "let s: Set<Int> = Set::new([1, 2])\n",
    ),
    (
      "let m: Map<String, Int> = new Map([('a', 1)])\n",
      "let m: Map<String, Int> = Map::new([('a', 1)])\n",
    ),
    (
      "let xs = [1, 2]\nlet s: Set<Int> = new Set(xs)\n",
      "let xs = [1, 2]\nlet s: Set<Int> = Set::new(xs)\n",
    ),
  ] {
    let diagnostics = diagnostics_of(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.code() == "togi/habit-new-collection"),
      "{source:?}: {diagnostics:?}"
    );
    let edited = apply_fix(source, &diagnostics, "togi/habit-new-collection");
    assert_eq!(edited, expected, "{source:?}");
    let after = diagnostics_of(&edited);
    assert!(
      after.is_empty(),
      "after the fix the program must type-check: {after:?}"
    );
  }
  // JavaScript nested-array entries are not rewritable exactly:
  // `Map::new` wants tuple pairs, so no fix is offered.
  let source = "let m = new Map([['a', 1]])\n";
  let diagnostics = diagnostics_of(source);
  let diagnostic = diagnostics
    .iter()
    .find(|d| d.code() == "togi/habit-new-collection")
    .unwrap_or_else(|| panic!("no habit diagnostic: {diagnostics:?}"));
  assert!(
    diagnostic.fixes().is_empty(),
    "nested-array entries must not get an exact fix: {diagnostic:?}"
  );
}

#[test]
fn shadowed_map_does_not_trigger_new_collection_habit() {
  let diagnostics = check("fn f() with Js { let Map = new Error('x'); let y = new Map(); y }\n");
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/habit-new-collection")),
    "{diagnostics:?}"
  );
}

#[test]
fn generic_method_receiver_must_declare_type_parameters() {
  let diagnostics = check(
    "struct Pair<T> { first: T, second: T }\nfn Pair::swap(self) -> Pair<T> = Pair { first: self.second, second: self.first }\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/invalid-method-receiver") && d.contains("fn Pair<T>::swap")),
    "{diagnostics:?}"
  );
  // An associated fn (no `self`) omits `(self)` from the example.
  let diagnostics = check("struct Bag<T> { v: T }\nfn Bag::empty() -> Bag<Int> = Bag { v: 1 }\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/invalid-method-receiver")
        && d.contains("`fn Bag<T>::empty`")
        && !d.contains("(self)")),
    "{diagnostics:?}"
  );
  // A colliding own generic parameter reports only the shadowing
  // error, not also the missing-receiver-arguments error.
  let diagnostics =
    check("struct Pair<T> { first: T, second: T }\nfn Pair::empty<T>() -> Int = 1\n");
  assert_eq!(
    diagnostics
      .iter()
      .filter(|d| d.contains("togi/invalid-method-receiver"))
      .count(),
    1,
    "{diagnostics:?}"
  );
  // The canonical form and specialized/non-generic receivers are fine.
  for source in [
    "struct Pair<T> { first: T, second: T }\nfn Pair<T>::swap(self) -> Pair<T> = Pair { first: self.second, second: self.first }\n",
    "struct Bag<T> { v: T }\nfn Bag<Int>::sum(self) -> Int = self.v\n",
    "struct Point { x: Int }\nfn Point::len(self) -> Int = self.x\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source:?}: {diagnostics:?}");
  }
}

#[test]
fn method_self_annotation_is_forbidden_with_exact_fix() {
  for (source, expected) in [
    (
      "struct Point { x: Int }\nfn Point::len(self: Point) -> Int = self.x\n",
      "struct Point { x: Int }\nfn Point::len(self) -> Int = self.x\n",
    ),
    (
      "struct Counter { n: Int }\nfn Counter::inc(mut self: Counter) -> Counter {\n  self.n += 1\n  self\n}\n",
      "struct Counter { n: Int }\nfn Counter::inc(mut self) -> Counter {\n  self.n += 1\n  self\n}\n",
    ),
    (
      "struct Pair<T> { first: T }\nfn Pair<T>::first(self: Pair<T>) -> T = self.first\n",
      "struct Pair<T> { first: T }\nfn Pair<T>::first(self) -> T = self.first\n",
    ),
    (
      "struct Point { x: Int }\nfn Point::len(self:\n  Point) -> Int = self.x\n",
      "struct Point { x: Int }\nfn Point::len(self) -> Int = self.x\n",
    ),
    (
      "struct Counter { n: Int }\nfn Counter::inc(mut\n  self: Counter) -> Counter {\n  self.n += 1\n  self\n}\n",
      "struct Counter { n: Int }\nfn Counter::inc(mut self) -> Counter {\n  self.n += 1\n  self\n}\n",
    ),
  ] {
    let diagnostics = diagnostics_of(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.code() == "togi/invalid-method-receiver"
          && d.message().contains("takes no type annotation")),
      "{source:?}: {diagnostics:?}"
    );
    let edited = apply_fix(source, &diagnostics, "togi/invalid-method-receiver");
    assert_eq!(edited, expected, "{source:?}");
    let after = diagnostics_of(&edited);
    assert!(
      after.is_empty(),
      "after the fix the program must type-check: {after:?}"
    );
  }
  // A free function whose first parameter is named `self` is not a
  // method: its annotation is required, never forbidden.
  let diagnostics = check("fn f(self: Int) -> Int = self\n");
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("takes no type annotation")),
    "{diagnostics:?}"
  );
}

#[test]
fn inferred_return_type_propagates_through_private_calls() {
  // `inner`/`outer` have no return annotations: the mismatch at the
  // top-level `let` is only visible if `outer`'s inferred return
  // type reaches the caller (ticket 02's SCC propagation).
  let diagnostics = check(
    "fn inner(x: Int) = x + 1\n\nfn outer(y: Int) = inner(y) * 2\n\nlet z: String = outer(1)\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("String") && d.contains("Int")),
    "{diagnostics:?}"
  );
}

#[test]
fn recursive_private_function_without_return_type_is_an_error() {
  let diagnostics = check("fn f(n: Int) = if n <= 0 { 0 } else { f(n - 1) }\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/recursive-inference")),
    "{diagnostics:?}"
  );
  // With an annotation the same recursion is fine.
  let diagnostics = check("fn f(n: Int) -> Int = if n <= 0 { 0 } else { f(n - 1) }\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn exported_block_body_without_return_type_defaults_to_unit() {
  // An omitted return type on an exported block-body function is
  // `-> ()`: no missing-return-type issue, and the body is checked
  // against `()` just like an explicit `-> ()`.
  for source in [
    "export fn log(s: String) with Js {\n  console.log(s)\n}\n",
    "export fn log(s: String) with Js { console.log(s) }\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
  // Returning a value is an error against the defaulted `()`.
  let diagnostics = check("export fn bad() { return 1 }\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("expected (), found Int") || d.contains("expected `()`")),
    "{diagnostics:?}"
  );
  // A tail expression is discarded exactly as with an explicit
  // `-> ()` (the unit discard slot): identical diagnostics.
  let tail = check("export fn bad() {\n  1\n}\n");
  let explicit = check("export fn bad() -> () {\n  1\n}\n");
  assert_eq!(tail, explicit, "tail vs explicit -> ()");
  // An exported expression-body function must still write `-> Type`.
  let diagnostics = check("export fn f(x: Int) = x + 1\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-return-type")),
    "{diagnostics:?}"
  );
}

#[test]
fn missing_annotations_are_errors() {
  let diagnostics = check("fn add(a: Int, b) -> Int = a\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-annotation")),
    "{diagnostics:?}"
  );
  let diagnostics = check("export fn greet(name: String) = `hi ${name}`\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-return-type")),
    "{diagnostics:?}"
  );
}

#[test]
fn extern_is_some_is_a_bool_predicate_guard() {
  // G3(c): `isSome()`/`isNone()` on a nullable extern value are
  // `Bool` predicates (the Option<Extern> guard idiom), usable as
  // `if`/`&&` conditions and early exits with the inner use after.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
    \x20 let el = document.getElementById('root')\n\
    \x20 if el.isSome() && el.id == 'x' { el.id } else { 'no' }\n\
    }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");

  let diagnostics = check(
    "export fn f() -> String with Js {\n\
    \x20 let el = document.getElementById('root')\n\
    \x20 if el.isNone() { return 'no' }\n\
    \x20 el.id\n\
    }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");

  // The predicate is zero-argument: extra arguments report.
  let diagnostics = check(
    "export fn f() -> Bool with Js {\n\
    \x20 let el = document.getElementById('root')\n\
    \x20 el.isSome(1)\n\
    }\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("expected 0 arguments, found 1")),
    "{diagnostics:?}"
  );

  // A non-Option/extern receiver still rejects the method.
  let diagnostics = check("fn f(x: Int) -> Bool = x.isSome()\n");
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].contains("`isSome` is an Option/Result method, found Int"),
    "{diagnostics:?}"
  );
}

mod bounds;
mod calls;
mod collections;
mod effects;
mod fits;
mod incrementality;
mod inference;
mod origins;
mod patterns;
mod reference_keys;
mod why;

#[test]
fn perf_recursive_fn_four_self_calls_completes() {
  // S9/#13: a recursive fn without a return type with several
  // self-calls used to replay its body per call site (branching
  // 4^depth in the taint/provenance scans) and never finish; it
  // must report `recursive-inference` promptly instead.
  let start = std::time::Instant::now();
  let diagnostics = check(
    "fn fail(flag: Bool) {\n  let c1 = fail(true)\n  let c2 = fail(true)\n  let c3 = fail(true)\n  let c4 = fail(true)\n}\n",
  );
  assert!(
    start.elapsed() < std::time::Duration::from_secs(10),
    "recursive shape took {:?}",
    start.elapsed()
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/recursive-inference")),
    "{diagnostics:?}"
  );
}

#[test]
fn perf_module_let_chain_completes() {
  // S9/#15-P1: a 60-deep module `let` alias chain.
  let mut source = String::from("let g0 = 1\n");
  for i in 1 ..= 60 {
    use std::fmt::Write as _;
    let _ = writeln!(source, "let g{i} = g{}", i - 1);
  }
  source.push_str("export fn f() -> Int = g60\n");
  let start = std::time::Instant::now();
  let diagnostics = check(&source);
  assert!(
    start.elapsed() < std::time::Duration::from_secs(10),
    "let-chain shape took {:?}",
    start.elapsed()
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn perf_module_closure_chain_completes() {
  // S9/#15-P2: a 24-deep module closure chain `f{i} = (x) => f{i-1}(x)`.
  let mut source = String::from("let f0 = (x: Int) => x\n");
  for i in 1 ..= 24 {
    use std::fmt::Write as _;
    let _ = writeln!(source, "let f{i} = (x: Int) => f{}(x)", i - 1);
  }
  source.push_str("export fn go() -> Int = f24(1)\n");
  let start = std::time::Instant::now();
  let diagnostics = check(&source);
  assert!(
    start.elapsed() < std::time::Duration::from_secs(10),
    "module-closure shape took {:?}",
    start.elapsed()
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn perf_nested_closure_chain_completes() {
  // S9/#15-P3: a 12-deep local doubling closure chain
  // `f{i} = (x) => f{i-1}(f{i-1}(x))` inside one body.
  let mut source = String::from("export fn go() -> Int {\n  let f0 = (x: Int) => x\n");
  for i in 1 ..= 12 {
    use std::fmt::Write as _;
    let _ = writeln!(source, "  let f{i} = (x: Int) => f{}(f{}(x))", i - 1, i - 1);
  }
  source.push_str("  f12(1)\n}\n");
  let start = std::time::Instant::now();
  let diagnostics = check(&source);
  assert!(
    start.elapsed() < std::time::Duration::from_secs(10),
    "nested-closure shape took {:?}",
    start.elapsed()
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn mutable_containers_and_ref_are_invariant() {
  // Item #1: `Ref<T>`, `Array<T>`, `Map<K, V>` and `Set<T>` are
  // mutable, so their type arguments are invariant — widening
  // `Ref<Int>` to `Ref<Number>` would let `set(1.5)` corrupt the
  // cell. `Promise<T>` is read-only and stays covariant.
  for source in [
    "fn widen(r: Ref<Int>) -> Ref<Number> = r\n",
    "fn narrow(r: Ref<Number>) -> Ref<Int> = r\n",
    "fn bad(r: Ref<Int>) {\n  let w: Ref<Number> = r\n  w.set(1.5)\n}\n",
    "fn widen(xs: Array<Int>) -> Array<Number> = xs\n",
    "fn narrow(xs: Array<Number>) -> Array<Int> = xs\n",
    "fn widen(m: Map<Int, String>) -> Map<Number, String> = m\n",
    "fn widen(s: Set<Int>) -> Set<Number> = s\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source:?}: {diagnostics:?}"
    );
  }
  for source in [
    "fn same(r: Ref<Int>) -> Ref<Int> = r\n",
    "fn same(xs: Array<Int>) -> Array<Int> = xs\n",
    "fn same(m: Map<Int, String>) -> Map<Int, String> = m\n",
    "fn widen(p: Promise<Int>) -> Promise<Number> = p\n",
    "fn setNum(r: Ref<Number>) {\n  r.set(1.5)\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source:?}: {diagnostics:?}");
  }
}

#[test]
fn diverging_match_tail_only_unreachable_when_exhaustive() {
  // Items #25/#26: a match whose arms all diverge makes the
  // following tail unreachable only when the match is exhaustive;
  // an unreachable tail is not checked against the expected type.
  let diagnostics = check(
    "enum E { A, B }\n\
     fn f(e: E) -> Int {\n\
       match e { A => return 1, B => return 2 }\n\
       'x'\n\
     }\n",
  );
  assert!(
    !diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  // Non-exhaustive: control falls through, so the tail is checked
  // (and the non-exhaustive match itself is diagnosed).
  let diagnostics = check(
    "enum E { A, B }\n\
     fn f(e: E) -> Int {\n\
       match e { A => return 1 }\n\
       'x'\n\
     }\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}
