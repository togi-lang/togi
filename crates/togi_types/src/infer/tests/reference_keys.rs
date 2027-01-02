use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{super::module_diagnostics, check};

const TYPES: &str = "\
#[derive(Eq)]
struct P { x: Int, y: Int }
struct One { x: Int }
struct UserId(String)
struct Wrapped(P)
struct Box<T>(T)
enum Color { Red, Green }
enum Shape { Empty, Circle(Int) }
";

/// The source text and message of each `togi/reference-key` in `body`,
/// which must have no other diagnostic.
fn reported(body: &str) -> Vec<(String, String)> {
  let source = format!("{TYPES}{body}");
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.clone(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| {
      assert_eq!(
        diagnostic.code().to_string(),
        "togi/reference-key",
        "{body}\n{}",
        diagnostic.message()
      );
      let range = diagnostic.range().expect("a range");
      (
        source[usize::from(range.start()) .. usize::from(range.end())].to_owned(),
        diagnostic.message().to_string(),
      )
    })
    .collect()
}

fn reported_at(body: &str) -> Vec<String> {
  reported(body).into_iter().map(|(text, _)| text).collect()
}

fn assert_accepted(body: &str) {
  assert_eq!(reported(body), Vec::new(), "{body}");
}

#[test]
fn keys_compared_by_value_are_allowed() {
  for key in [
    "String",
    "Number",
    "Int",
    "Bool",
    "BigInt",
    "()",
    "'left' | 'right'",
    "Int | String",
    "UserId",
    "Box<Int>",
    "Color",
    "Option<Int>",
    "Option<Color>",
    "URL",
  ] {
    let body = format!(
      "fn f(mut m: Map<{key}, Int>, mut s: Set<{key}>, k: {key}) {{\n  m.set(k, 1)\n  m.get(k)\n  s.add(k)\n  s.has(k)\n}}\n"
    );
    assert_accepted(&body);
  }
}

#[test]
fn keys_compared_by_reference_are_rejected() {
  for key in [
    "P",
    "One",
    "Wrapped",
    "Box<P>",
    "Shape",
    "(Int, Int)",
    "{ x: Int }",
    "Array<Int>",
    "Set<Int>",
    "Result<Int, String>",
    "Option<P>",
    "Int | P",
    "Option<Option<Int>>",
    "fn(Int) -> Int",
  ] {
    for collection in [format!("Map<{key}, Int>"), format!("Set<{key}>")] {
      let body = format!("fn f(c: {collection}) -> Int = c.size\n");
      let found = reported(&body);
      assert_eq!(found.len(), 1, "{collection}: {found:?}");
      assert!(
        found[0].1.contains(&format!("`{key}` cannot be a")),
        "{collection}: {found:?}"
      );
    }
  }
}

#[test]
fn a_key_error_suggests_a_string_key() {
  let found = reported("fn f(m: Map<P, Int>) -> Int = m.size\n");
  assert_eq!(found, [(
    "Map".to_owned(),
    "`P` cannot be a `Map` key: JavaScript compares it by reference, so two values that are `==` do not match; use a string that identifies the value as the key, such as `${p.x},${p.y}`".to_owned()
  )]);
  assert_accepted(
    "fn f(ps: Array<P>) -> Map<String, Int> {\n  let mut m: Map<String, Int> = Map::new()\n  for p in ps {\n    m.set(`${p.x},${p.y}`, 1)\n  }\n  m\n}\n",
  );
}

#[test]
fn construction_is_checked_after_the_key_is_inferred() {
  assert_eq!(
    reported_at("fn f() {\n  let mut m = Map::new()\n  m.set(P { x: 1, y: 2 }, 'a')\n}\n"),
    ["Map::new()"]
  );
  assert_eq!(reported_at("fn f() = Set::new([(1, 2)])\n"), [
    "Set::new([(1, 2)])"
  ]);
  // A key that is never determined is not reported.
  assert_accepted("fn f() {\n  let m = Map::new()\n  m.size\n}\n");
}

#[test]
fn a_key_type_is_reported_once_per_body() {
  let body = "\
fn f(m: Map<P, Int>, s: Set<P>, p: P) {
  m.get(p)
  s.has(p)
}
fn g(m: Map<P, Int>) = m.size
";
  assert_eq!(reported_at(body), ["Map", "Set", "Map"]);
}

#[test]
fn each_key_taking_method_is_checked() {
  let holder = "struct H<K> { m: Map<K, Int>, s: Set<K> }\n";
  for call in ["h.m.get(p)", "h.m.has(p)", "h.s.has(p)", "h.s.has"] {
    assert_eq!(
      reported_at(&format!(
        "{holder}fn f(h: H<P>, p: P) {{\n  let r = {call}\n}}\n"
      )),
      [call]
    );
  }
  assert_accepted(&format!("{holder}fn f(h: H<P>) = h.m.size\n"));
}

#[test]
fn a_generic_key_is_checked_where_it_is_instantiated() {
  // Bounds (Slice 2): the unbounded generic body itself is now
  // rejected where it builds the `Set`; the bounded form below is
  // the one whose instantiations this test checks.
  let unbounded = "fn unique<T>(xs: Array<T>) -> Set<T> = Set::new(xs)\n";
  let diagnostics = check(unbounded);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/unsatisfied-bound") && d.contains("`Hash`")),
    "{diagnostics:?}"
  );
  let unique = "fn unique<T: Hash>(xs: Array<T>) -> Set<T> = Set::new(xs)\n";
  assert_accepted(&format!("{unique}fn f() = unique([1, 2])\n"));
  let diagnostics = check(&format!("{TYPES}{unique}fn f(ps: Array<P>) = unique(ps)\n"));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/reference-key") && d.contains("cannot be a `Set` key")),
    "{diagnostics:?}"
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/unsatisfied-bound")),
    "{diagnostics:?}"
  );
}

#[test]
fn declarations_are_checked() {
  assert_eq!(reported_at("struct S { n: Int, seen: Array<Set<P>> }\n"), [
    "seen"
  ]);
  assert_eq!(reported_at("enum E { A, B { n: Int, seen: Set<P> } }\n"), [
    "seen"
  ]);
  assert_eq!(reported_at("type Seen = Set<P>\n"), ["Seen"]);
  assert_eq!(reported_at("effect Store { fn all() -> Set<P> }\n"), [
    "Store"
  ]);
  assert_accepted("struct S<K> { seen: Set<K> }\n");
}

#[test]
fn array_search_methods_reject_the_same_elements() {
  for (method, predicate) in [
    ("includes", "some"),
    ("indexOf", "findIndex"),
    ("lastIndexOf", "findLastIndex"),
  ] {
    let found = reported(&format!("fn f(xs: Array<P>, p: P) = xs.{method}(p)\n"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, format!("xs.{method}(p)"));
    assert!(
      found[0]
        .1
        .ends_with(&format!("write `xs.{predicate}(x => x == value)`")),
      "{found:?}"
    );
    // The suggestion itself compiles.
    assert_accepted(&format!(
      "fn f(xs: Array<P>, value: P) = xs.{predicate}(x => x == value)\n"
    ));
  }
  assert_accepted("fn f(xs: Array<Int>) = xs.includes(1)\n");
  assert_accepted("fn f(xs: Array<P>) = xs.map(p => p.x)\n");
  // `String` has methods with the same names.
  assert_accepted("fn f(s: String) = s.includes('a')\n");
}

#[test]
fn an_unresolved_key_type_is_reported_only_as_unresolved() {
  let diagnostics = check("fn f(m: Map<Missing, Int>) -> Int = m.size\n");
  assert!(
    diagnostics
      .iter()
      .all(|diagnostic| !diagnostic.contains("togi/reference-key")),
    "{diagnostics:?}"
  );
}
