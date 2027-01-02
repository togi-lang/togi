use super::{check, diagnostics_of};

#[test]
fn non_exhaustive_match_lists_missing_variants() {
  let diagnostics = check(
    "enum Shape {\n  Circle { radius: Number },\n  Rect { width: Number, height: Number },\n  Empty,\n}\n\nfn area(shape: Shape) -> Number = match shape {\n  Circle { radius } => radius\n}\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/non-exhaustive-match")
        && d.contains("`Rect { .. }`")
        && d.contains("`Empty`")),
    "{diagnostics:?}"
  );
}

#[test]
fn guarded_arm_does_not_cover_and_unknown_needs_a_catch_all() {
  // A guarded arm never counts towards coverage: `true` is still
  // missing here.
  let diagnostics = check(
    "fn f(flag: Bool) -> String = match flag {\n  v if v == true => 'on'\n  false => 'off'\n}\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/non-exhaustive-match") && d.contains("`true`")),
    "{diagnostics:?}"
  );
  // An `Unknown` subject needs a catch-all arm (`_`).
  let diagnostics = check(
    "fn f(value: Unknown) -> String = match value {\n  Ok(v) => 'ok'\n  Err(e) => 'err'\n}\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/non-exhaustive-match") && d.contains("`_`")),
    "{diagnostics:?}"
  );
  let diagnostics =
    check("fn f(value: Unknown) -> String = match value {\n  Ok(v) => 'ok'\n  _ => 'other'\n}\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn extern_subject_matches_option_arms() {
  // G3(b): an `Extern` subject (a `getElementById` result) matched
  // with `Some`/`None` reads as a nullable value: the two arms
  // cover it, where previously only a catch-all did.
  let diagnostics = check(
    "fn f() -> String with Js {\n  let el = document.getElementById('root')\n  match el {\n    Some(_) => 'some'\n    None => 'none'\n  }\n}\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");

  // `Some` alone still does not cover the absent case.
  let diagnostics = check(
    "fn f() -> String with Js {\n  let el = document.getElementById('root')\n  match el {\n    Some(_) => 'some'\n  }\n}\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/non-exhaustive-match") && d.contains("`None`")),
    "{diagnostics:?}"
  );
}

#[test]
fn or_pattern_bindings_must_agree_on_type() {
  // #47: one name bound by several or-alternatives at different
  // types is a mismatch, not the last alternative's type.
  for source in [
    "let r: Result<Int, String> = Ok(1)\nlet k: String = match r { Ok(v) | Err(v) => v }\nconsole.log(k.length)\n",
    "enum E { A { v: Int }, B { v: String } }\nfn f(e: E) -> String = match e { A { v } | B { v } => v }\n",
    "fn g(t: (Int, String)) -> String = match t { (a, _) | (_, a) => a }\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
  // Alternatives binding the same name at the same type stay legal.
  for source in [
    "fn f(r: Result<Int, Int>) -> Int = match r { Ok(v) | Err(v) => v }\n",
    "fn f(t: (Int, Int)) -> Int = match t { (a, _) | (_, a) => a }\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn refutable_for_constructor_patterns_are_rejected() {
  // #47: a `for` pattern must match every element. (An array
  // pattern over a 2-tuple element — `Map` iteration — stays
  // legal; plain `let` is checked by
  // `plain_refutable_let_patterns_are_rejected`.)
  let source =
    "let opts: Array<Option<Int>> = [Some(1), None]\nfor Some(x) in opts {\n  console.log(x)\n}\n";
  let diagnostics = check(source);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/refutable-parameter")),
    "{source}: {diagnostics:?}"
  );
  // Irrefutable patterns (and refutable ones under `let … else`
  // / `match`) stay legal.
  for source in [
    "let opts: Array<Option<Int>> = [Some(1), None]\nfor o in opts {\n  match o { Some(x) => console.log(x), None => console.log(0) }\n}\n",
    "fn f(o: Option<Int>) -> Int {\n  let Some(x) = o else { return 0 }\n  x\n}\n",
    "let (a, b) = (1, 'x')\nconsole.log(a, b)\n",
    "for x in [1, 2] {\n  console.log(x)\n}\n",
    "let m: Map<String, Int> = Map::new()\nfor (key, value) in m {\n  console.log(key, value)\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn plain_refutable_let_patterns_are_rejected() {
  // Owner-approved soundness rule: a plain `let` pattern must match
  // every value of its type — a mismatch binds `undefined`, so
  // refutable shapes need `let … else` or `match`.
  for source in [
    "fn f(opt: Option<Int>) -> Int {\n  let Some(x) = opt\n  x\n}\n",
    "fn f(res: Result<Int, String>) -> Int {\n  let Ok(v) = res\n  v\n}\n",
    "fn f(xs: Array<Int>) -> Int {\n  let [a, b] = xs\n  a + b\n}\n",
    "fn f(n: Number) -> Int {\n  let Int(k) = n\n  k\n}\n",
    "fn f(u: Unknown) -> String {\n  let String(s) = u\n  s\n}\n",
    "fn f(n: Int) -> Int {\n  let 0 = n\n  n\n}\n",
    "struct Point { n: Number }\nfn f(p: Point) -> Int {\n  let Point { n: Int(k) } = p\n  k\n}\n",
    "struct Point { n: Number }\nfn f(p: Point) -> Int {\n  let { n: Int(k) } = p\n  k\n}\n",
    "struct UserId(Number)\nfn f(id: UserId) -> Int {\n  let UserId(Int(k)) = id\n  k\n}\n",
    "fn f(xs: Array<Int>) -> Int {\n  let (a, b) = xs\n  a + b\n}\n",
    "fn f(u: Unknown) -> Int {\n  let 0 = u\n  0\n}\n",
    "fn f(u: Unknown) -> Int {\n  let 1..5 = u\n  0\n}\n",
    "fn f() -> String with Js {\n  let jsVal = document.getElementById('root')\n  let String(s) = jsVal\n  s\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/refutable-parameter") && d.contains("refutable `let`")),
      "{source}: {diagnostics:?}"
    );
  }
  // Irrefutable destructuring, `let … else`, and `match` stay legal.
  for source in [
    "fn f(p: { x: Int, y: Int }) -> Int {\n  let { x, y } = p\n  x + y\n}\n",
    "fn f(t: (Int, String)) -> Int {\n  let (a, _) = t\n  a\n}\n",
    "fn f(opt: Option<Int>) -> Int {\n  let Some(x) = opt else { return 0 }\n  x\n}\n",
    "fn f(xs: Array<Int>) -> Int {\n  let [first, ..rest] = xs else { return 0 }\n  first + rest.length\n}\n",
    "fn f(n: Number) -> Int {\n  match n {\n    Int(k) => k,\n    _ => 0\n  }\n}\n",
    "fn f(n: Int) -> Int {\n  let Int(k) = n\n  k\n}\n",
    "struct Point { n: Int }\nfn f(p: Point) -> Int {\n  let Point { n: Int(k) } = p\n  k\n}\n",
    "struct UserId(Int)\nfn f(id: UserId) -> Int {\n  let UserId(Int(k)) = id\n  k\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn let_else_block_must_diverge() {
  // #47: the `else` block of a `let … else` must not fall through
  // to the binding it guards — with or without a tail expression.
  for source in [
    "fn f(o: Option<Int>) -> Int {\n  let Some(x) = o else { console.log('none') }\n  x\n}\n",
    "fn f(o: Option<Int>) -> Int {\n  let Some(x) = o else { }\n  x + 1\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
  // A diverging `else` (return, panic, break-shaped tail values)
  // stays legal.
  for source in [
    "fn f(o: Option<Int>) -> Int {\n  let Some(x) = o else { return 0 }\n  x\n}\n",
    "fn f(o: Option<Int>) -> Int {\n  let Some(x) = o else { panic('none') }\n  x\n}\n",
    "fn f(o: Option<Int>) -> Int {\n  let Some(x) = o else {\n    console.log('none')\n    return 0\n  }\n  x\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn empty_match_is_non_exhaustive() {
  // #47: `match x { }` covers nothing; the runtime throw it
  // produces must be a compile diagnostic instead.
  for source in [
    "fn h(n: Int) -> Int = match n { }\n",
    "enum E { A, B }\nfn k(e: E) -> Int = match e { }\n",
    "fn f(o: Option<Int>) -> Int = match o { }\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/non-exhaustive-match")),
      "{source}: {diagnostics:?}"
    );
  }
  // A `Never` subject (e.g. the result of `panic`) is vacuously
  // exhaustive, and ordinary exhaustive matches are untouched.
  for source in [
    "fn f(o: Option<Int>) -> Int = match o { Some(v) => v, None => 0 }\n",
    "fn f(n: Int) -> Int = match n { _ => 0 }\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn unreachable_arm_is_a_warning() {
  let diagnostics = diagnostics_of(
    "fn f(flag: Bool) -> String = match flag {\n  true => 'on'\n  false => 'off'\n  _ => 'other'\n}\n",
  );
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/unreachable-arm");
  assert!(diagnostics[0].is_warning(), "{diagnostics:?}");
}

#[test]
fn nan_self_comparison_is_a_warning() {
  // `Number` (and a union containing it) can hold `NaN`: the warning
  // names the SameValueZero trap and `Number.isNaN`.
  for source in [
    "fn f(n: Number) -> Bool = n != n\n",
    "fn f(n: Number) -> Bool = n == n\n",
    "fn f(n: Int | Number) -> Bool = n != n\n",
  ] {
    let diagnostics = diagnostics_of(source);
    assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    assert_eq!(diagnostics[0].code(), "togi/nan-self-comparison");
    assert!(diagnostics[0].is_warning(), "{source}: {diagnostics:?}");
    assert!(
      diagnostics[0].message().contains("SameValueZero")
        && diagnostics[0].message().contains("Number.isNaN(n)"),
      "{source}: {diagnostics:?}"
    );
  }
  // An `Int` can never hold `NaN`: a plain tautology warning, with
  // no mention of `NaN`, SameValueZero or `Number.isNaN`.
  for (source, expected) in [
    (
      "fn f(k: Int) -> Bool = k == k\n",
      "`k == k` on Int is always true",
    ),
    (
      "fn f(k: Int) -> Bool = k != k\n",
      "`k != k` on Int is always false",
    ),
  ] {
    let diagnostics = diagnostics_of(source);
    assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    assert_eq!(diagnostics[0].code(), "togi/nan-self-comparison");
    assert!(diagnostics[0].is_warning(), "{source}: {diagnostics:?}");
    assert!(
      diagnostics[0].message().contains(expected)
        && !diagnostics[0].message().contains("NaN")
        && !diagnostics[0].message().contains("SameValueZero")
        && !diagnostics[0].message().contains("Number.isNaN"),
      "{source}: {diagnostics:?}"
    );
  }
  // Distinct operands, and non-numeric self-comparisons, stay quiet.
  for source in [
    "fn f(n: Number, m: Number) -> Bool = n != m\n",
    "fn f(s: String) -> Bool = s == s\n",
    "fn f(n: Number) -> Bool = n != 0\n",
  ] {
    assert!(check(source).is_empty(), "{source}: {:?}", check(source));
  }
}

#[test]
fn shared_variant_names_resolve_by_expected_type() {
  let source = "enum Shape {\n  Circle { radius: Number },\n}\n\nenum Coin {\n  Circle { label: String },\n}\n\nfn takeShape(shape: Shape) -> Shape = shape\n\nfn takeCoin(coin: Coin) -> Coin = coin\n\nlet a = takeShape(Circle { radius: 1 })\n\nlet b = takeCoin(Circle { label: 'x' })\n";
  let diagnostics = check(source);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // Without an expected type the same name is ambiguous.
  let diagnostics = check(
    "enum Shape {\n  Circle { radius: Number },\n}\n\nenum Coin {\n  Circle { label: String },\n}\n\nconsole.log(Circle { radius: 1 })\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/ambiguous-variant")),
    "{diagnostics:?}"
  );
}

#[test]
fn string_literal_escapes_match_literal_types() {
  // A pattern written with an escape (`'\x41'`, `'\u0041'`, `'\n'`,
  // `'\u{41}'`, `'\b'`) must cover a literal type written with the
  // plain character (and vice versa): the HIR decodes pattern
  // literals, and the literal-type text goes through
  // `unescape_string_literal`, so both must agree on every escape.
  for source in [
    "fn f(c: 'A') -> Int = match c { '\\x41' => 1 }\n",
    "fn f(c: '\\x41') -> Int = match c { 'A' => 1 }\n",
    "fn f(c: 'A') -> Int = match c { '\\u0041' => 1 }\n",
    "fn f(c: 'A') -> Int = match c { '\\u{41}' => 1 }\n",
    "fn f(c: '\\n') -> Int = match c { '\\n' => 1 }\n",
    "fn f(c: '\\b') -> Int = match c { '\\b' => 1 }\n",
    "fn f(c: '\\f') -> Int = match c { '\\f' => 1 }\n",
    "fn f(c: '\\v') -> Int = match c { '\\v' => 1 }\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
  // A different escaped character does not cover the literal type.
  let diagnostics = check("fn f(c: 'A') -> Int = match c { '\\x42' => 1 }\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/non-exhaustive-match")),
    "{diagnostics:?}"
  );
}

// G3f: predicate guards refine the subject variable (not only
// pattern bindings). `Option<T>` uses the identity encoding, so
// under a present-guard the subject itself has type `T`. Bare
// `x.a` member access on an `Option` is lenient today, so the
// shapes pass `x` where a `Rec` is required instead.
const REC_DECL: &str = "struct Rec { a: Int }\nfn take(r: Rec) -> Int = r.a\n";

#[test]
fn predicate_guard_refines_subject_in_branch() {
  for source in [
    // Intrinsic true branch.
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Int = if x.isSome() {{ take(x) }} else {{ 0 }}\n"),
    // Intrinsic negated.
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Int = if !x.isNone() {{ take(x) }} else {{ 0 }}\n"),
    // False-branch polarity via `isNone` (the `== None` spellings
    // are a syntax habit since G3d).
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Int = if x.isNone() {{ 0 }} else {{ take(x) }}\n"),
  ] {
    let diagnostics = check(&source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn predicate_guard_early_exit_refines_after() {
  for source in [
    format!(
      "{REC_DECL}fn f(x: Option<Rec>) -> Int {{\n  if x.isNone() {{ return 0 }}\n  take(x)\n}}\n"
    ),
    format!(
      "{REC_DECL}fn f(x: Option<Rec>) -> Int {{\n  if !x.isSome() {{ return 0 }}\n  take(x)\n}}\n"
    ),
  ] {
    let diagnostics = check(&source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn predicate_guard_refines_short_circuit_rhs() {
  for source in [
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Bool = x.isSome() && take(x) == 1\n"),
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Bool = x.isNone() || take(x) == 1\n"),
  ] {
    let diagnostics = check(&source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn predicate_guard_absent_side_still_errors() {
  for source in [
    // No guard at all.
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Int = take(x)\n"),
    // Wrong branch of the guard.
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Int = if x.isSome() {{ 0 }} else {{ take(x) }}\n"),
    // Non-diverging early exit does not refine afterwards.
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Int {{\n  if x.isNone() {{ 0 }}\n  take(x)\n}}\n"),
    // The rhs of `&&` is not refined by the lhs's false side.
    format!("{REC_DECL}fn f(x: Option<Rec>) -> Bool = x.isNone() && take(x) == 1\n"),
    // A `let mut` subject is not refined (a later assignment
    // could invalidate the guard's fact).
    format!(
      "{REC_DECL}fn f() -> Int {{\n  let mut x = Some(Rec {{ a: 1 }})\n  if x.isSome() {{ take(x) }} else {{ 0 }}\n}}\n"
    ),
    // Refinement does not leak into the next function.
    format!(
      "{REC_DECL}fn f(x: Option<Rec>) -> Int = if x.isSome() {{ take(x) }} else {{ 0 }}\nfn g(x: Option<Rec>) -> Int = take(x)\n"
    ),
  ] {
    let diagnostics = check(&source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
}

// G3g: intrinsic classification consults the DECLARED receiver
// type under a G3f refinement, so `x.map(...)` inside
// `if x.isSome()` is still an `Option` intrinsic (not a literal
// call on the refined payload type), while ordinary uses keep
// the refined type.
#[test]
fn predicate_guard_intrinsic_uses_declared_receiver_type() {
  for source in [
    // The picked shape: `map` in the guard's true branch.
    "fn f(x: Option<Int>) -> Option<Int> = if x.isSome() { x.map(v => v + 10) } else { None }\n",
    // Other combinators on the refined receiver.
    "fn f(x: Option<Int>) -> Int = if x.isSome() { x.unwrapOr(0) } else { 0 }\n",
    "fn f(x: Option<Int>) -> Option<Int> = if x.isSome() { x.andThen(v => Some(v + 1)) } else { None }\n",
    "fn f(x: Option<Int>) -> Int = if !x.isNone() { x.expect('here') } else { 0 }\n",
    // A nested predicate on the refined receiver.
    "fn f(x: Option<Int>) -> Option<Int> = if x.isSome() && x.isSome() { x.map(v => v + 1) } else { None }\n",
    // Short-circuit rhs under the guard.
    "fn f(x: Option<Int>) -> Bool = x.isSome() && x.map(v => v + 1).isSome()\n",
    // Early exit: the intrinsic after the diverging guard.
    "fn f(x: Option<Int>) -> Option<Int> {\n  if x.isNone() { return None }\n  x.map(v => v + 1)\n}\n",
    // A top-level `let` subject (the picktest shape).
    "let someOpt: Option<Int> = Some(7)\nfn f() -> Option<Int> = if someOpt.isSome() { someOpt.map(v => v + 10) } else { None }\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
}

#[test]
fn predicate_guard_intrinsic_shadowed_binding_still_errors() {
  for source in [
    // A genuine `Int` binding shadowing the refined subject is no
    // `Option` receiver.
    "fn f(x: Option<Int>) -> Int {\n  let x = 5\n  x.unwrapOr(0)\n}\n",
    // A binding derived from the refined subject has the payload
    // type, not the declared one.
    "fn f(x: Option<Int>) -> Int {\n  if x.isSome() { let x = x + 1\n    x.unwrapOr(0) }\n}\n",
    // A pipeline param shadowing the subject is no receiver either.
    "fn f(x: Option<Int>) -> Int = if x.isSome() { [1].map(x => x.unwrapOr(0)).unwrapOr(0) } else { 0 }\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{source}: {diagnostics:?}"
    );
  }
  // The `Result` analog needs no refinement (and none is built):
  // `map` on a `Result` inside `isOk()` classifies as before.
  let diagnostics = check(&format!(
    "{REC_DECL}fn f(r: Result<Rec, String>) -> Result<Int, String> = if r.isOk() {{ r.map(v => v.a) }} else {{ Err('no') }}\n"
  ));
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn predicate_guard_result_subject_is_not_refined() {
  // Scope (G3f): a `Result` subject is not the payload at runtime
  // (no identity encoding), so `isOk()` must not refine it to `T`.
  let diagnostics = check(&format!(
    "{REC_DECL}fn f(r: Result<Rec, String>) -> Int = if r.isOk() {{ take(r) }} else {{ 0 }}\n"
  ));
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn refutable_parameter_type_tests_are_rejected() {
  // `Int(n)` on a `Number` parameter is a runtime test that can
  // fail (binding a float into `Int`); a constructor pattern on an
  // `Unknown` parameter binds `undefined` on mismatch. Both go
  // through the unified irrefutability check shared with `let`.
  for source in [
    "fn bad(Int(n): Number) -> Int = n\n",
    "fn bad(Some(x): Unknown) -> Int = x\n",
    "fn bad([a, b]: Array<Int>) -> Int = a\n",
    "fn bad(1: Int) -> Int = 1\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/refutable-parameter")),
      "{source}: {diagnostics:?}"
    );
  }
  for source in [
    "fn ok(Int(n): Int) -> Int = n\n",
    "fn ok((a, b): (Int, String)) -> Int = a\n",
  ] {
    let diagnostics = check(source);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/refutable-parameter")),
      "{source}: {diagnostics:?}"
    );
  }
}

#[test]
fn refutable_for_array_literal_and_type_test_patterns_are_rejected() {
  for source in [
    "let grid: Array<Array<Int>> = [[1, 2]]\nfor [a, b] in grid {\n  console.log(a)\n}\n",
    "let xs: Array<Int> = [1, 2]\nfor 1 in xs {\n  console.log(1)\n}\n",
    "let nums: Array<Number> = [1.5]\nfor Int(n) in nums {\n  console.log(n)\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/refutable-parameter") && d.contains("refutable `for`")),
      "{source}: {diagnostics:?}"
    );
  }
  // `(k, v)` over a 2-tuple element (`Map` iteration) stays
  // irrefutable; `[k, v]` on a tuple is rejected instead (see
  // `array_pattern_on_tuple_is_rejected_with_tuple_fix`).
  for source in [
    "let m: Map<String, Int> = Map::new()\nfor (k, v) in m {\n  console.log(k, v)\n}\n",
    "let pairs: Array<(String, Int)> = []\nfor (k, v) in pairs {\n  console.log(k, v)\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/refutable-parameter")),
      "{source}: {diagnostics:?}"
    );
  }
}
