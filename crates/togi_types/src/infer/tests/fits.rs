//! Literals, patterns, operators and members checked against the type
//! they are used at. Each rejection has a correct program beside it.

use super::check;

#[track_caller]
fn accepts(source: &str) {
  let diagnostics = check(source);
  assert!(diagnostics.is_empty(), "{source}\n{diagnostics:#?}");
}

/// `source` has exactly one error for each of `expected`, in order.
#[track_caller]
fn rejects(source: &str, expected: &[&str]) {
  let diagnostics = check(source);
  assert_eq!(
    diagnostics.len(),
    expected.len(),
    "{source}\n{diagnostics:#?}"
  );
  for (diagnostic, part) in diagnostics.iter().zip(expected) {
    assert!(
      diagnostic.contains(part),
      "{part:?} not in {diagnostics:#?}"
    );
  }
}

#[test]
fn array_spread_elements_are_checked() {
  rejects("let xs: Array<Int> = [...['a'], 1]\n", &[
    "expected Int, found String",
  ]);
  rejects("let ys = ['a']\nlet xs: Array<Int> = [...ys]\n", &[
    "expected Array<Int>, found Array<String>",
  ]);
  rejects("let xs: Array<Int> = [...'abc']\n", &[
    "expected Array<Int>, found String",
  ]);
  rejects("let xs = [...5]\n", &["expected an iterable value"]);
  rejects("let o = Some([1])\nlet xs = [...o]\n", &["unwrapOr([])"]);
  accepts("let ys = [1]\nlet xs: Array<Number> = [...ys, 1.5, ...Set::new([1]), ...(1, 2)]\n");
  accepts("let xs: Array<'l' | 'r'> = [...['l'], ...(if true { ['r'] } else { [] })]\n");
  accepts("let xs: Array<Int> = [...JSON.parse('[1]')]\n");
}

#[test]
fn array_spread_of_an_unsolved_value_waits_for_its_type() {
  let source = |arg: &str| {
    format!(
      "fn f() -> Array<Int> {{\n  let copy = (xs) => {{\n    let ys: Array<Int> = [...xs]\n    ys\n  }}\n  copy({arg})\n}}\n"
    )
  };
  accepts(&source("[1]"));
  rejects(&source("['a']"), &[
    "expected Array<Int>, found Array<String>",
  ]);
}

#[test]
fn record_spread_fields_are_checked() {
  rejects("let q: { a: Int, b: Int } = { ...{ a: 'x' }, b: 1 }\n", &[
    "expected Int, found String",
  ]);
  rejects(
    "let r = { a: 'x' }\nlet q: { a: Int } = { a: 1, ...r }\n",
    &["expected Int, found String (field `a` of the spread value)"],
  );
  rejects(
    "let r = { a: 1 }\nlet q: { a: Int, b: Int } = { ...r }\n",
    &["missing field `b`"],
  );
  rejects("fn f(u: Unknown) -> { a: Int } = { ...u, a: 1 }\n", &[
    "cannot spread `Unknown`",
  ]);
  accepts("let r = { a: 'x', b: 1 }\nlet q: { a: Int, b: Int } = { ...r, a: 1 }\n");
  accepts("let q: { a: Int, b: Int } = { ...{ a: 'x' }, a: 1, b: 2 }\n");
  accepts("let q: { s: 'l' | 'r', a: Int } = { ...{ s: 'l' }, a: 1 }\n");
  accepts("let q: { a: Int } = { ...JSON.parse('1') }\n");
}

#[test]
fn record_spread_gives_the_literal_its_fields() {
  accepts(
    "let base = { a: 1, b: 2 }\nlet u = { ...base, b: 'x' }\nlet n: Int = u.a\nlet s: String = u.b\n",
  );
  rejects(
    "let base = { a: 'x' }\nlet u = { a: 1, ...base }\nlet n: Int = u.a\n",
    &["expected Int, found String"],
  );
}

#[test]
fn struct_spread_fields_are_checked() {
  let decl = "struct P { x: Int, y: Int }\n";
  rejects(
    &format!("{decl}let r = {{ x: 'a', y: 1 }}\nlet p = P {{ ...r }}\n"),
    &["field `x` of the spread value"],
  );
  rejects(
    &format!("{decl}let r = {{ x: 1 }}\nlet p = P {{ ...r }}\n"),
    &["`P` is missing field `y`"],
  );
  accepts(&format!(
    "{decl}let r = {{ x: 'a', y: 1 }}\nlet p = P {{ ...r, x: 1 }}\nlet q = P {{ ...p, y: 3 }}\nlet y = {{ x: 1, y: 1 }}\nlet s = P {{ ...y }}\n"
  ));
  // Extra fields in the spread record are not copied into the struct.
  accepts(&format!(
    "{decl}let r = {{ x: 1, y: 2, z: 3 }}\nlet p = P {{ ...r }}\n"
  ));
  // An update may change a type argument through the field it writes.
  accepts(
    "struct Box<T> { v: T, n: Int }\nlet a = Box { v: 1, n: 1 }\nlet b: Box<String> = Box { ...a, v: 'x' }\n",
  );
  let update = |arg: &str| {
    format!("{decl}fn f() -> P {{\n  let g = (v) => P {{ ...v, x: 1 }}\n  g({arg})\n}}\n")
  };
  accepts(&update("{ y: 2 }"));
  rejects(&update("{ y: 'a' }"), &["field `y` of the spread value"]);
}

#[test]
fn a_variant_of_another_enum_does_not_match() {
  let decls = "enum A { X { v: Int }, Y }\nenum B { X { v: String }, Z }\n";
  rejects(
    &format!("{decls}fn h(a: A) -> Int = match a {{ B::Z => 1, _ => 0 }}\n"),
    &["expected A, found B"],
  );
  rejects(
    &format!("{decls}fn h(a: A) -> Int = match a {{ B::X {{ v }} => v.length, _ => 0 }}\n"),
    &["write `A::X`"],
  );
  rejects(
    "fn h(a: Int) -> Int = match a { Some(v) => v, _ => 0 }\n",
    &["expected Int, found Option"],
  );
  rejects(
    "struct P { x: Int }\nfn h(r: { x: Int }) -> Int = match r { P { x } => x, _ => 0 }\n",
    &["(`P` is struct `P`)"],
  );
  accepts(&format!(
    "{decls}fn h(a: A) -> Int = match a {{ X {{ v }} => v, A::Y => 0 }}\nfn g(u: Unknown) -> Int = match u {{ A::Y => 1, _ => 0 }}\n"
  ));
}

#[test]
fn a_foreign_variant_on_an_unsolved_subject_is_found_later() {
  let source = |arg: &str| {
    format!(
      "enum A {{ Y, W }}\nenum B {{ Z, V }}\nfn f() -> Int {{\n  let g = (a) => match a {{ B::Z => 1, _ => 0 }}\n  g({arg})\n}}\n"
    )
  };
  accepts(&source("B::V"));
  rejects(&source("A::Y"), &["expected A, found B"]);
}

#[test]
fn an_option_pattern_fits_a_guarded_option() {
  // The guard gives `o` its payload's type, but `o` is still an Option.
  accepts(
    "fn f(o: Option<Int>) -> Int {\n  if o.isSome() { match o { Some(v) => v, None => 0 } } else { 0 }\n}\n",
  );
  accepts(
    "fn f(o: Option<Int>) -> Int {\n  if o.isNone() { return 0 }\n  let Some(v) = o else { return 1 }\n  v\n}\n",
  );
}

#[test]
fn a_type_test_names_a_javascript_class() {
  let arm =
    |pattern: &str| format!("fn f(u: Unknown) -> Int = match u {{ {pattern} => 1, _ => 0 }}\n");
  rejects(&arm("Foo(i)"), &["`Foo` is no variant"]);
  rejects(&arm("Math(i)"), &["`Math` is no variant"]);
  for pattern in [
    "String(s)",
    "Number(n)",
    "Int(i)",
    "Bool(b)",
    "Array(xs)",
    "Date(d)",
    "Map(m)",
    "CSSUnitValue(u)",
    "IDBDatabase(db)",
    "CSSStyleValue(v)",
  ] {
    accepts(&arm(pattern));
  }
  accepts(&format!("import {{ Foo }} from 'foo'\n{}", arm("Foo(x)")));
}

#[test]
fn int_type_test_binds_int_under_number_and_unknown_subjects() {
  // `Int(n)` binds `n: Int` (not `Number`/`Unknown`).
  accepts(
    "fn take(n: Int) -> Int = n\nfn f(u: Unknown) -> Int = match u { Int(n) => take(n), _ => 0 }\n",
  );
  rejects(
    "fn f(u: Unknown) -> Int = match u { Int(n) => { let s: String = n\n s.length }, _ => 0 }\n",
    &["expected String, found Int"],
  );
  // On a `Number` subject it is a specific test, not a cover-all arm
  // and not an unreachable one.
  accepts("fn f(n: Number) -> Int = match n { Int(i) => i, _ => 0 }\n");
  accepts("fn f(n: Int) -> Int = match n { Int(i) => i }\n");
}

#[test]
fn map_iteration_binds_key_and_value_types() {
  // Both the tuple and the 2-element array pattern bind `K` and `V`
  // when iterating a `Map<K, V>` (entries are `[k, v]` at runtime).
  for pattern in ["[k, v]", "(k, v)"] {
    let source = format!(
      "fn f(m: Map<String, Number>) -> Number {{\n  let mut total = 0\n  for {pattern} in m {{\n    let key: String = k\n    let value: Number = v\n    total = total + value\n    console.log(key)\n  }}\n  total\n}}\n"
    );
    accepts(&source);
    let swapped = format!(
      "fn f(m: Map<String, Number>) -> Int {{\n  for {pattern} in m {{\n    let key: String = v\n  }}\n  0\n}}\n"
    );
    rejects(&swapped, &["expected String, found Number"]);
  }
  // The same holds for a plain tuple/array destructuring of an entry.
  accepts(
    "fn f(m: Map<String, Number>) -> Number {\n  for entry in m {\n    let [k, v] = entry\n    let key: String = k\n    v\n  }\n  0\n}\n",
  );
}

#[test]
fn ordering_needs_numbers_or_strings() {
  for (operands, found) in [
    ("true < false", "found Bool"),
    ("{ a: 1 } < { a: 2 }", "found { a: Int }"),
    ("Some(1) < Some(2)", "found Option<Int>"),
    ("(1, 2) <= (1, 3)", "found (Int, Int)"),
    ("1 < 2n", "expected Int, found BigInt"),
    ("1 < 'a'", "expected Int, found String"),
  ] {
    rejects(&format!("let a = {operands}\n"), &[found]);
  }
  accepts(
    "type Side = 'l' | 'r'\nfn f(s: Side, t: String, c: Number, d: Int, e: BigInt) -> Bool = s < t && c < d && e >= 2n\nlet j = JSON.parse('1') < 2\n",
  );
  let less = |arg: &str| {
    format!("fn f() -> Bool {{\n  let less = (x, y) => x < y\n  less({arg}, {arg})\n}}\n")
  };
  accepts(&less("1"));
  rejects(&less("true"), &["found Bool"]);
  rejects("fn f<T>(x: T, y: T) -> Bool = x < y\n", &["found T"]);
}

#[test]
fn equality_of_a_container_needs_derived_equality_inside() {
  let source = |operands: &str| {
    format!(
      "struct P {{ x: Int }}\n#[derive(Eq)]\nstruct Q {{ p: P }}\nfn f(p: P, q: Q) -> Bool = {operands}\n"
    )
  };
  for operands in [
    "[p] == [p]",
    "Some(p) != Some(p)",
    "{ p } == { p }",
    "(1, p) == (1, p)",
    "q == q",
  ] {
    rejects(&source(operands), &["`==` on `P` requires `#[derive(Eq)]`"]);
  }
  rejects("fn f<T>(a: Array<T>, b: Array<T>) -> Bool = a == b\n", &[
    "generic type `T`",
  ]);
  accepts(
    "#[derive(Eq)]\nstruct Q<T> { v: T }\n#[derive(Eq)]\nenum Tree { Leaf, Node { kids: Array<Tree> } }\nfn f(a: Array<Q<Int>>, t: Tree) -> Bool = a == a && [t] == [t] && Some(None) == Some(None)\n",
  );
  let same = |arg: &str| {
    format!(
      "struct P {{ x: Int }}\nfn f() -> Bool {{\n  let same = (x, y) => [x] == [y]\n  same({arg}, {arg})\n}}\n"
    )
  };
  accepts(&same("1"));
  rejects(&same("P { x: 1 }"), &["`==` on `P`"]);
}

#[test]
fn type_argument_counts_are_checked() {
  let decls = "struct Box<T> { v: T }\nenum E<T> { A { v: T }, B }\ntype Two<T> = Map<T, T>\n";
  for (ty, message) in [
    (
      "Box",
      "`Box` takes 1 type argument, found 0; write `Box<T>`",
    ),
    ("E<Int, Int>", "`E` takes 1 type argument, found 2"),
    ("Two", "`Two` takes 1 type argument, found 0"),
    (
      "Int<String>",
      "`Int` takes 0 type arguments, found 1; write `Int`",
    ),
    ("Result<Int>", "`Result` takes 2 type arguments, found 1"),
    ("Array", "`Array` takes 1 type argument, found 0"),
  ] {
    rejects(&format!("{decls}fn f(x: {ty}) -> Int = 1\n"), &[message]);
  }
  rejects(
    &format!("{decls}fn f() -> Int {{\n  let a: Box = Box {{ v: 1 }}\n  1\n}}\n"),
    &["`Box` takes 1 type argument"],
  );
  // A mistake in an alias is reported once, at the alias.
  rejects(
    &format!("{decls}type Bad = Box\nfn f(x: Bad) -> Int = 1\n"),
    &["`Box` takes 1 type argument"],
  );
  accepts(&format!(
    "{decls}fn Box<T>::get(self) -> T = self.v\nfn f(x: Box<Int>, y: E<Int>, z: Two<Int>) -> Int = x.get()\n"
  ));
}

#[test]
fn a_handler_clause_takes_what_its_operation_passes() {
  let source = |clause: &str| {
    format!(
      "effect Log {{ fn log(m: String) -> () }}\nfn f() -> Int with Log {{\n  log('a')\n  1\n}}\nlet r = handle f() {{\n  {clause} => ()\n}}\n"
    )
  };
  rejects(&source("log(m, extra)"), &["`log` has 2 parameters"]);
  accepts(&source("log(m)"));
  accepts(&source("log()"));
}

#[test]
fn a_destructuring_pattern_fits_its_value() {
  rejects(
    "fn f(t: (Int, Int)) -> String {\n  let (a, b, c) = t\n  c\n}\n",
    &["tuple pattern with 3 elements; the value has 2"],
  );
  rejects(
    "fn f(t: (Int, Int)) -> String {\n  let [a, b, c] = t\n  c\n}\n",
    &["array pattern with 3 elements; the value has 2"],
  );
  rejects("fn f(n: Int) -> String {\n  let (a, b) = n\n  b\n}\n", &[
    "expected Int, found a tuple pattern",
  ]);
  rejects(
    "struct P { x: Int }\nfn f(p: P) -> String {\n  let { x, y } = p\n  y\n}\n",
    &["`P` has no field `y`"],
  );
  rejects(
    "fn f(xs: Array<Int>) -> Int {\n  let { length, nope } = xs\n  length\n}\n",
    &["Array<Int> has no field `nope`"],
  );
  rejects("fn f<T>(x: T) -> Int {\n  let { a } = x\n  a\n}\n", &[
    "expected T, found a record pattern",
  ]);
  accepts(
    "struct P { x: Int }\nfn f(t: (Int, String), p: P, r: { a: Int, b: Int }, xs: Array<Int>) -> Int {\n  let (n, s) = t\n  let [m, _] = t\n  let { x } = p\n  let { a: z } = r\n  let { length } = xs\n  let [first, ..rest] = xs else { return 0 }\n  n + x + z + length + first + s.length\n}\n",
  );
}

#[test]
fn record_patterns_add_fields_to_an_unsolved_value() {
  accepts(
    "fn f() -> Int {\n  let g = (r) => {\n    let { a } = r\n    let { b } = r\n    let { c, d } = r\n    a + b + c + d\n  }\n  g({ a: 1, b: 2, c: 3, d: 4 })\n}\n",
  );
  // Fields added by later patterns are readable on the value itself.
  accepts(
    "fn f() -> Int {\n  let g = (r) => {\n    let { a } = r\n    let { b } = r\n    r.a + r.b\n  }\n  g({ a: 1, b: 2 })\n}\n",
  );
  let diagnostics = check("fn f() -> Int {\n  let g = ({ a, b }) => a + b\n  g({ a: 1 })\n}\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("missing field `b`")),
    "{diagnostics:#?}"
  );
}

#[test]
fn a_literal_pattern_has_its_values_type() {
  let arm = |ty: &str, pattern: &str| {
    format!("struct P {{ x: Int }}\nfn f(v: {ty}) -> Int = match v {{ {pattern} => 1, _ => 0 }}\n")
  };
  for (ty, pattern, message) in [
    ("Int", "'a'", "expected Int, found String"),
    ("Int", "true", "expected Int, found Bool"),
    ("Int", "1.5", "expected Int, found Number"),
    ("P", "P { x: 'a' }", "expected Int, found String"),
    ("Option<Int>", "Some('a')", "expected Int, found String"),
    ("'l' | 'r'", "'up'", "found 'up'"),
    ("String", "1..3", "found a range of numbers"),
    ("String", "Number::NaN", "expected String, found Number"),
  ] {
    let diagnostics = check(&arm(ty, pattern));
    assert!(
      diagnostics.iter().any(|d| d.contains(message)),
      "{ty} {pattern}: {diagnostics:#?}"
    );
  }
  for (ty, pattern) in [
    ("Int", "1"),
    ("Number", "1.5"),
    ("Number", "Number::NaN"),
    ("Number", "1..=3"),
    ("P", "P { x: 1 }"),
    ("'l' | 'r'", "'l'"),
    ("Unknown", "'a'"),
  ] {
    accepts(&arm(ty, pattern));
  }
}

#[test]
fn built_in_members_need_their_arguments() {
  rejects("let mut m: Map<String, Int> = Map::new()\nm.set('a')\n", &[
    "expected 2 arguments, found 1; `set` takes (String, Int)",
  ]);
  rejects("let mut s: Set<Int> = Set::new()\ns.add()\n", &[
    "expected 1 argument, found 0; `add` takes (Int)",
  ]);
  rejects("let s = 'abc'.charAt()\n", &["`charAt` takes (Int)"]);
  accepts(
    "let xs = [3, 1]\nlet a = xs.join()\nlet b = xs.slice()\nlet c = xs.slice(1)\nlet d = xs.toSorted()\nlet e = 'a'.padStart(2)\nlet f = 'abc'.substring(1)\nlet g: Int = xs.reduce((x, y) => x + y)\nlet h = xs.map(...[(x: Int) => x])\n",
  );
  // Without a start value the accumulator is an element.
  rejects("let xs = ['a']\nlet n: Int = xs.reduce((x, y) => x)\n", &[
    "expected Int, found String",
  ]);
}

#[test]
fn a_field_of_only_some_variants_is_not_readable() {
  let decl = "enum Shape { Circle { r: Int, n: Int }, Rect { w: Int, n: Int } }\n";
  rejects(&format!("{decl}fn f(s: Shape) -> Int = s.r\n"), &[
    "only `Circle` of `Shape` has the field `r`",
  ]);
  rejects(&format!("{decl}fn f(s: Shape) -> Int = s.zzz\n"), &[
    "`Shape` has no field `zzz`",
  ]);
  rejects(
    "enum E { A { v: Int }, B { v: String } }\nfn f(e: E) -> Int = e.v\n",
    &["has a different type in each variant"],
  );
  accepts(&format!(
    "{decl}fn f(s: Shape) -> Int = s.n\nfn g(s: Shape) -> String = s.type\n"
  ));
  // The field types agree once the enum's argument is in place.
  accepts("enum E<T> { A { v: T }, B { v: Int } }\nfn f(e: E<Int>) -> Int = e.v\n");
}

#[test]
fn a_result_payload_needs_a_check() {
  let body = |body: &str| format!("fn f(r: Result<Int, String>) -> Int {{\n  {body}\n}}\n");
  for unchecked in [
    "r.value",
    "if r.isErr() { r.value } else { 0 }",
    "if r.isOk() { r.error.length } else { 0 }",
    "if r.isOk() { let r: Result<Int, String> = Err('a')\n  r.value } else { 0 }",
  ] {
    rejects(&body(unchecked), &["may be absent; check"]);
  }
  for checked in [
    "if r.isOk() { r.value } else { r.error.length }",
    "if r.ok && r.value > 1 { 1 } else { 0 }",
    "if r.isErr() { return 0 }\n  r.value",
  ] {
    accepts(&body(checked));
  }
  // A `let mut` can change after the check.
  rejects(
    &body("let mut m = r\n  if m.isOk() { m.value } else { 0 }"),
    &["may be absent"],
  );
  // `undefined` is an `Unknown`, so a caught error needs no check.
  accepts(
    "let caught: Result<Int, Unknown> = panic('x').try\nlet e = caught.error.message\nlet ok: Bool = caught.ok\n",
  );
}

#[test]
fn a_type_without_the_member_is_an_error() {
  for (ty, member, message) in [
    ("Option<Int>", "foo", "Option<Int> has no field `foo`"),
    ("Option<Int>", "isSome", "`isSome` is a method"),
    ("Result<Int, Int>", "isOk", "`isOk` is a method"),
    ("Ref<Int>", "value", "read the value with `get()`"),
    ("Int", "foo", "Int has no member `foo`"),
    ("()", "foo", "() has no member `foo`"),
  ] {
    rejects(
      &format!("fn f(v: {ty}) -> () {{\n  let x = v.{member}\n}}\n"),
      &[message],
    );
  }
  accepts("fn f(v: Int, w: Array<Int>) -> () {\n  let x = v.toFixed\n  let y = w.length\n}\n");
}

#[test]
fn a_generic_record_field_keeps_its_inferred_type() {
  // The expected record's field is the generic `T` variable: it must
  // bind to the literal's type, not finish to `Unknown` while the
  // record literal is inferred.
  let decl = "fn get<T>(r: { a: T }) -> T = r.a\n";
  accepts(&format!(
    "{decl}fn f() -> Int {{\n  let s = get({{ a: 'x' }})\n  s.length\n}}\nfn g() -> String {{\n  let s = get({{ a: 'x' }})\n  s\n}}\nfn h() -> Int {{\n  let s: String = get({{ a: 'x' }})\n  s.length\n}}\n"
  ));
  rejects(
    &format!("{decl}fn f() -> String {{\n  let s = get({{ a: 1 }})\n  s.length\n}}\n"),
    &["has no member `length`"],
  );
}

#[test]
fn an_array_spread_of_a_union_checks_every_member() {
  rejects(
    "type U = Array<Int> | Array<String>\nfn f(u: U) -> Array<Int> = [...u]\n",
    &["expected Array<Int>, found Array<String>"],
  );
  rejects(
    "type V = Array<Int> | Int\nfn f(v: V) -> Array<Int> = [...v]\n",
    &["expected an iterable value to spread into an array, found Int"],
  );
  accepts("type U = Array<Int> | Array<Number>\nfn f(u: U) -> Array<Number> = [...u]\n");
}

#[test]
fn a_spread_solved_later_to_a_non_record_is_reported() {
  let decl = "struct P { x: Int, y: Int }\n";
  rejects(
    &format!("{decl}fn f() -> P {{\n  let g = (r) => P {{ ...r }}\n  g(5)\n}}\n"),
    &["expected a record or struct to spread, found Int"],
  );
  rejects(
    "fn f() -> { a: Int } {\n  let g = (r) => {\n    let q: { a: Int } = { ...r }\n    q\n  }\n  g(5)\n}\n",
    &["expected a record or struct to spread, found Int"],
  );
  accepts(&format!(
    "{decl}fn f() -> P {{\n  let g = (r) => P {{ ...r }}\n  g({{ x: 1, y: 2 }})\n}}\n"
  ));
}

#[test]
fn a_pattern_against_a_union_fits_only_when_every_member_does() {
  accepts(
    "fn h(s: 'a' | 'b') -> Int {\n  let { length } = s\n  length\n}\ntype U = { a: Int } | { a: String }\nfn k(u: U) -> Int {\n  let { a } = u\n  1\n}\nfn m(u: (Int, Int) | (String, String)) -> Int {\n  let (a, b) = u\n  1\n}\nfn n(s: String) -> Int {\n  let [x] = s\n  1\n}\n",
  );
  // A literal type is no container type for an array pattern,
  // even a string literal's.
  rejects("fn f(s: 'a' | 'b') -> Int {\n  let [x] = s\n  1\n}\n", &[
    "found an array pattern",
  ]);
  rejects("fn g(s: 'ab') -> Int {\n  let [x] = s\n  1\n}\n", &[
    "found an array pattern",
  ]);
  rejects(
    "fn f(u: Int | String) -> Int {\n  let [x] = u\n  1\n}\n",
    &["found an array pattern"],
  );
  rejects(
    "fn f(u: Int | String) -> Int {\n  let (a, b) = u\n  1\n}\n",
    &["found a tuple pattern"],
  );
  rejects("fn f(u: 1 | 2) -> Int {\n  let [x] = u\n  1\n}\n", &[
    "found an array pattern",
  ]);
}

#[test]
fn a_method_is_not_a_field_to_destructure() {
  rejects(
    "fn f(v: Int) -> Int {\n  let { toString } = v\n  1\n}\n",
    &["has no field `toString`"],
  );
  rejects(
    "fn f(x: Int | String) -> Int {\n  let { foo } = x\n  1\n}\n",
    &["has no member `foo`"],
  );
  accepts(
    "fn f(xs: Array<Int>) -> Int {\n  let { length } = xs\n  length\n}\nfn g(s: String) -> Int {\n  let { length } = s\n  length\n}\nfn h(v: Int) -> () {\n  let x = v.toFixed\n}\n",
  );
}

#[test]
fn a_literal_pattern_never_matches_a_container() {
  let decl = "struct P { x: Int }\n";
  rejects(
    &format!("{decl}fn f(p: P) -> Int = match p {{ 1 => 1, _ => 0 }}\n"),
    &["expected P, found Int"],
  );
  rejects(
    "fn g(xs: Array<Int>) -> Int = match xs { 'a' => 1, _ => 0 }\n",
    &["expected Array<Int>, found String"],
  );
  rejects(
    "fn h(t: (Int, Int)) -> Int = match t { true => 1, _ => 0 }\n",
    &["expected (Int, Int), found Bool"],
  );
  rejects(
    "fn k(r: { a: Int }) -> Int = match r { 1 => 1, _ => 0 }\n",
    &["found Int"],
  );
  accepts("fn g(xs: Array<Int>) -> Int = match xs { [x] => x, _ => 0 }\n");
  // Nested in an array pattern the element type may hide an
  // `Extern` value, so a literal element pattern can match there.
  accepts(&format!(
    "{decl}fn f() -> Int {{\n  let pair = [P {{ x: 1 }}, JSON.parse('1')]\n  let [q, 1] = pair\n  q.x\n}}\n"
  ));
}

#[test]
fn an_operation_on_an_unannotated_parameter_is_not_dropped() {
  // The closures are called from other items, so their parameters
  // never solve where they are written: each unchecked operation
  // is reported at the parameter, once per parameter.
  let diagnostics = check("let same = (x, y) => x == y\nfn use() -> Bool = same(1, 1)\n");
  assert_eq!(diagnostics.len(), 2, "{diagnostics:#?}");
  assert!(
    diagnostics
      .iter()
      .all(|d| d.contains("togi/needs-type-annotation")),
    "{diagnostics:#?}"
  );
  assert!(
    diagnostics
      .iter()
      .all(|d| d.contains("equality comparison")),
    "{diagnostics:#?}"
  );
  rejects(
    "let less = (x, y) => x < y\nfn use() -> Bool = less(1, 2)\n",
    &[
      "parameter `x` needs a type annotation",
      "ordering comparison",
    ],
  );
  rejects(
    "let getY = (x) => x.y\nfn use() -> Int = getY({ y: 1 })\n",
    &["parameter `x` needs a type annotation"],
  );
  rejects(
    "let arrPat = (x) => {\n  let [a] = x\n  a\n}\nfn use() -> Int = arrPat([1])\n",
    &["parameter `x` needs a type annotation"],
  );
  rejects(
    "struct P { x: Int }\nlet spreader = (r) => {\n  let q: { a: Int } = { ...r }\n  q\n}\nfn use() -> { a: Int } = spreader({ a: 1 })\n",
    &["parameter `r` needs a type annotation"],
  );
  // A closure only used where it is written, annotated parameters,
  // and a deliberate dynamic annotation all stay valid.
  accepts("let f = x => x.a\nconsole.log(f({ a: 1 }))\n");
  accepts("let less = (x: Int, y: Int) => x < y\nfn use() -> Bool = less(1, 2)\n");
  accepts("let same = (x: Unknown, y: Unknown) => x == y\nfn use() -> Bool = same(1, 1)\n");
  accepts("fn f() -> Bool {\n  let less = (x, y) => x < y\n  less(1, 2)\n}\n");
}

#[test]
fn exported_or_later_used_closure_parameters_still_need_annotations() {
  // An exported closure escapes whether or not this file calls it:
  // importers instantiate its holes per use, so the ordering inside
  // is never checked there without an annotation.
  rejects("let less = (x, y) => x < y\nexport { less }\n", &[
    "parameter `x` needs a type annotation",
    "parameter `y` needs a type annotation",
  ]);
  rejects(
    "let less = (x, y) => x < y\nexport { less as smaller }\n",
    &[
      "parameter `x` needs a type annotation",
      "parameter `y` needs a type annotation",
    ],
  );
  accepts("let less = (x: Int, y: Int) => x < y\nexport { less }\n");
  // Export escapes for every operation, not only ordering.
  rejects("let f = x => x.a\nexport { f }\n", &[
    "parameter `x` needs a type annotation",
  ]);
  // A parameter only passed on has no unchecked operation to report.
  accepts("let id = (x) => x\nexport { id }\n");
  // A call from a later top-level statement instantiates the stored
  // type's holes per use instead of binding the parameters, so the
  // call cannot supply their types: the annotation is reported at
  // the closure, as for a `fn` item's call.
  rejects(
    "let less = (x, y) => x < y\nconsole.log(less(true, false))\n",
    &[
      "parameter `x` needs a type annotation",
      "parameter `y` needs a type annotation",
    ],
  );
  accepts("let id = (x) => x\nconsole.log(id(1))\n");
  // The two-file form: the error is reported in the defining file,
  // at the closure's parameters, not at the importer's call.
  let db = togi_db::Database::default();
  let source_a = "let less = (x, y) => x < y\nexport { less }\n";
  let a = togi_db::SourceFile::new(
    &db,
    "a.tg".to_owned(),
    source_a.to_owned(),
    togi_syntax::FileKind::Tg,
  );
  let b = togi_db::SourceFile::new(
    &db,
    "b.tg".to_owned(),
    "import { less } from './a.tg'\nconsole.log(less(true, false))\n".to_owned(),
    togi_syntax::FileKind::Tg,
  );
  let package = togi_db::Package::new(&db, String::new(), vec![a, b]);
  let diagnostics = crate::module_diagnostics(&db, package, a);
  assert_eq!(diagnostics.len(), 2, "{diagnostics:#?}");
  assert!(
    diagnostics
      .iter()
      .all(|d| d.code() == togi_db::NEEDS_TYPE_ANNOTATION_CODE),
    "{diagnostics:#?}"
  );
  let starts: Vec<u32> = diagnostics
    .iter()
    .map(|d| u32::from(d.range().expect("issue range").start()))
    .collect();
  // Both parameters report at the closure's parameter list (11..26).
  assert_eq!(starts, [11, 11], "{diagnostics:#?}");
}

#[test]
fn a_method_call_on_an_unsolved_value_is_an_error() {
  // A dot call compiles to a JavaScript member call while the
  // receiver's type is unknown, and methods are not members.
  let source = |param: &str| {
    format!(
      "struct B {{ n: String }}\nfn B::show(self) -> String = self.n\nfn f() -> String with Js {{\n  let g = ({param}) => x.show()\n  g(B {{ n: 's' }})\n}}\n"
    )
  };
  rejects(&source("x"), &["annotate the value with its type"]);
  accepts(&source("x: B"));
  accepts("fn f() -> Int {\n  let g = (x) => x.name\n  g({ name: 1 })\n}\n");
}

#[test]
fn repeated_arguments_of_a_built_in_member_are_checked() {
  let source = |call: &str| {
    format!(
      "fn f(ns: Array<Int>, ss: Array<String>) {{\n  let mut xs = [1, 2]\n  let r = {call}\n}}\n"
    )
  };
  for call in [
    "xs.push(3, 'a')",
    "xs.push(...ss)",
    "xs.unshift(1, 'a')",
    "xs.splice(0, 1, 5, 'a')",
    "xs.concat(ns, ss)",
  ] {
    rejects(&source(call), &["togi/type-mismatch"]);
  }
  for call in [
    "xs.push(3, 4, ...ns, 5)",
    "xs.unshift(...ns.map(n => n + 1))",
    "xs.splice(1)",
    "xs.splice(1, 2)",
    "xs.splice(1, 2, 3, ...ns)",
    "xs.concat()",
    "xs.concat(ns, ns)",
    "xs.concat(...[ns, ns])",
    "xs.fill(7, 1)",
  ] {
    accepts(&source(call));
  }
}
