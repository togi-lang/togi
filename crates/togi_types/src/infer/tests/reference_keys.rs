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

const GENERIC_KEY_TYPES: &str = "\
#[derive(Eq, Hash)]
struct Point { x: Int, y: Int }
#[derive(Eq, Hash)]
struct UserId(String)
#[derive(Eq, Hash)]
enum Priority { Low, High }
fn put_two<K: Eq + Hash>(k1: K, k2: K) -> Option<Int> {\n  let m = Map::new([(k1, 42)])\n  m.get(k2)\n}\n";

/// Whether `body` (after `GENERIC_KEY_TYPES`-style prelude in the
/// test's own text) draws any `togi/reference-key`.
fn has_reference_key(source: &str) -> bool {
  check(source)
    .iter()
    .any(|d| d.contains("togi/reference-key"))
}

/// Asserts `source` produces no diagnostics at all.
fn assert_no_diagnostics(source: &str) {
  let diagnostics = check(source);
  assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
}

#[test]
fn a_key_built_inside_a_generic_body_is_checked_at_its_calls() {
  let rejected = format!(
    "{GENERIC_KEY_TYPES}fn f() = put_two(Point {{ x: 1, y: 2 }}, Point {{ x: 1, y: 2 }})\n"
  );
  let diagnostics = check(&rejected);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/reference-key") && d.contains("`Point` cannot be a `Map` key")),
    "{diagnostics:?}"
  );
  for good in [
    "put_two(1, 1)",
    "put_two(UserId('a'), UserId('a'))",
    "put_two(Priority::Low, Priority::High)",
    "put_two('a', 'b')",
    "put_two(true, false)",
  ] {
    let body = format!("{GENERIC_KEY_TYPES}fn f() = {good}\n");
    assert_no_diagnostics(&body);
  }
}

#[test]
fn a_transitive_generic_wrapper_propagates_the_key_requirement() {
  let prelude = format!(
    "{GENERIC_KEY_TYPES}fn wrapper<T: Eq + Hash>(a: T, b: T) -> Option<Int> = put_two(a, b)\n"
  );
  let diagnostics = check(&format!(
    "{prelude}fn f() = wrapper(Point {{ x: 1, y: 2 }}, Point {{ x: 1, y: 2 }})\n"
  ));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/reference-key") && d.contains("`Point` cannot be a `Map` key")),
    "{diagnostics:?}"
  );
  for good in ["wrapper(1, 1)", "wrapper(UserId('a'), UserId('a'))"] {
    let body = format!("{prelude}fn f() = {good}\n");
    assert!(!has_reference_key(&body), "{good}: {:?}", check(&body));
  }
}

#[test]
fn a_generic_set_helper_is_checked_at_its_calls() {
  let prelude = "\
#[derive(Eq, Hash)]
struct Point { x: Int, y: Int }
#[derive(Eq, Hash)]
struct UserId(String)
#[derive(Eq, Hash)]
enum Priority { Low, High }
fn has_dup<T: Hash>(a: T, b: T) -> Bool {\n  let s = Set::new([a])\n  s.has(b)\n}\n";
  let diagnostics = check(&format!(
    "{prelude}fn f() = has_dup(Point {{ x: 1, y: 2 }}, Point {{ x: 1, y: 2 }})\n"
  ));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/reference-key") && d.contains("`Point` cannot be a `Set` key")),
    "{diagnostics:?}"
  );
  for good in [
    "has_dup(1, 2)",
    "has_dup(UserId('a'), UserId('b'))",
    "has_dup(Priority::Low, Priority::High)",
  ] {
    let body = format!("{prelude}fn f() = {good}\n");
    assert_no_diagnostics(&body);
  }
}

#[test]
fn a_generic_method_keying_on_its_receiver_parameter_is_checked() {
  let prelude = "\
#[derive(Eq, Hash)]
struct Point { x: Int, y: Int }
struct Bag<T: Eq + Hash> { xs: Array<T> }
fn Bag<T: Eq + Hash>::unique(self) -> Bool {\n  let s = Set::new(self.xs)\n  s.size > 0\n}\n";
  let diagnostics = check(&format!("{prelude}fn f(b: Bag<Point>) = b.unique()\n"));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/reference-key") && d.contains("`Point` cannot be a `Set` key")),
    "{diagnostics:?}"
  );
  let body = format!("{prelude}fn f(b: Bag<Int>) = b.unique()\n");
  assert!(!has_reference_key(&body), "{body}: {:?}", check(&body));
}

#[test]
fn a_self_recursive_generic_call_is_checked_against_its_own_summary() {
  let prelude = "\
#[derive(Eq, Hash)]
struct Point { x: Int, y: Int }
fn f<K: Eq + Hash>(k: K, flag: Bool) -> Int {\n  let m = Map::new([(k, 1)])\n  if flag {\n    f(Point { x: 1, y: 2 }, false)\n  } else {\n    m.size\n  }\n}\n";
  let diagnostics = check(prelude);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/reference-key") && d.contains("`Point` cannot be a `Map` key")),
    "{diagnostics:?}"
  );
  let good = prelude.replace("f(Point { x: 1, y: 2 }, false)", "f(1, false)");
  assert_no_diagnostics(&good);
}

#[test]
fn a_generic_array_search_is_checked_at_its_instantiations() {
  let prelude = "\
#[derive(Eq, Hash)]
struct Point { x: Int, y: Int }
fn has<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.includes(x)\n";
  let diagnostics = check(&format!(
    "{prelude}fn f() = has([Point {{ x: 1, y: 2 }}], Point {{ x: 1, y: 2 }})\n"
  ));
  assert!(
    diagnostics.iter().any(
      |d| d.contains("togi/reference-key") && d.contains("`includes` cannot search for `Point`")
    ),
    "{diagnostics:?}"
  );
  assert_no_diagnostics(&format!("{prelude}fn f() = has([1], 1)\n"));
}

#[test]
fn a_generic_function_passed_as_a_value_is_checked_at_its_instantiation() {
  let prelude =
    format!("{GENERIC_KEY_TYPES}fn apply<K, R>(f: fn(K, K) -> R, a: K, b: K) -> R = f(a, b)\n");
  let diagnostics = check(&format!(
    "{prelude}fn f() = apply(put_two, Point {{ x: 1, y: 2 }}, Point {{ x: 1, y: 2 }})\n"
  ));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/reference-key") && d.contains("`Point` cannot be a `Map` key")),
    "{diagnostics:?}"
  );
  assert_no_diagnostics(&format!("{prelude}fn f() = apply(put_two, 1, 1)\n"));
  // The requirement propagates through a generic wrapper that
  // passes its own parameter on to the wrapped function.
  let wrapper = format!(
    "{prelude}fn wrapper<T: Eq + Hash>(a: T, b: T) -> Option<Int> = apply(put_two, a, b)\n"
  );
  let diagnostics = check(&format!(
    "{wrapper}fn f() = wrapper(Point {{ x: 1, y: 2 }}, Point {{ x: 1, y: 2 }})\n"
  ));
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/reference-key") && d.contains("`Point` cannot be a `Map` key")),
    "{diagnostics:?}"
  );
  assert_no_diagnostics(&format!("{wrapper}fn f() = wrapper(1, 1)\n"));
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
