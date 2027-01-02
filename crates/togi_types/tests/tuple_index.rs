//! Rust-style tuple indexing: `pair.0` / `nested.0.1` type-check against
//! the tuple's elements; `pair[0]` on a tuple is rejected with a fix.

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

fn tuple_index_diagnostics(source: &str) -> Vec<Diagnostic> {
  diagnostics(source)
    .into_iter()
    .filter(|diagnostic| diagnostic.code() == "togi/tuple-index")
    .collect()
}

#[test]
fn dot_indexing_type_checks() {
  let source = "export fn f(pair: (Int, String), pairs: Array<(Int, Int)>, nested: ((Int, Int), Int)) -> Int =\n  pair.0 + pairs[0].0 + nested.0.1\n\
                export fn g(pair: (Int, String)) -> String = pair.1\n";
  let found = tuple_index_diagnostics(source);
  assert!(found.is_empty(), "`.N` access must pass: {found:?}");
}

#[test]
fn bracket_indexing_a_tuple_is_rejected_with_a_fix() {
  let source = "export fn f(pair: (Int, String)) -> Int = pair[0]\n";
  let found = tuple_index_diagnostics(source);
  assert_eq!(found.len(), 1, "`pair[0]` must be reported once: {found:?}");
  let fixes = found[0].fixes();
  assert_eq!(fixes.len(), 1, "the diagnostic must carry a fix: {found:?}");
  assert_eq!(
    fixes[0].edits.len(),
    2,
    "the fix rewrites `[` and `]`: {fixes:?}"
  );
  assert_eq!(fixes[0].edits[0].replacement, ".");
  assert_eq!(fixes[0].edits[1].replacement, "");
}

#[test]
fn underscore_fields_are_identifiers_not_tuple_indexes() {
  let source = "struct R { _0: Int, _: Int }\n\
                export fn f(r: R) -> Int = r._0 + r._\n\
                export fn g() -> Int { let obj = { _: 7 }\n obj._ }\n\
                export fn h() -> Int { let r = R { _0: 1, _: 2 }\n r._0 + r._ }\n";
  let found = diagnostics(source);
  assert!(found.is_empty(), "`_`/`_0` fields must pass: {found:?}");
}

#[test]
fn non_literal_bracket_indexes_have_no_fix() {
  for source in [
    "export fn f(pair: (Int, String), i: Int) -> Int = pair[i]\n",
    "export fn f(pair: (Int, String)) -> Int = pair[0 + 1]\n",
    "export fn f(pair: (Int, String)) -> Int = pair[-1]\n",
    "export fn f(pair: (Int, String)) -> Int = pair['0']\n",
    "export fn f(pair: (Int, String)) -> Int = pair[1.0]\n",
  ] {
    let found = tuple_index_diagnostics(source);
    assert_eq!(found.len(), 1, "one tuple-index error expected: {source}");
    assert!(
      found[0].fixes().is_empty(),
      "non-literal index must carry no fix: {source}: {:?}",
      found[0].fixes()
    );
  }
}

#[test]
fn overflowing_tuple_index_is_an_error() {
  let source = "export fn f(pair: (Int, String)) -> Int = pair.999999999999999999999999999999\n";
  let found = tuple_index_diagnostics(source);
  assert_eq!(
    found.len(),
    1,
    "overflowing index must be reported: {found:?}"
  );
}

#[test]
fn deep_tuple_chain_type_checks() {
  let source = "export fn f(nested: ((Int, (Int, Int, Int)), String)) -> Int = nested.0.1.2\n";
  let found = tuple_index_diagnostics(source);
  assert!(found.is_empty(), "`nested.0.1.2` must pass: {found:?}");
  assert!(
    diagnostics(source).is_empty(),
    "deep chain must compile cleanly"
  );
}

fn array_pattern_diagnostics(source: &str) -> Vec<Diagnostic> {
  diagnostics(source)
    .into_iter()
    .filter(|diagnostic| diagnostic.code() == "togi/array-pattern-on-tuple")
    .collect()
}

#[test]
fn array_pattern_on_tuple_is_rejected_with_tuple_fix() {
  for source in [
    "export fn f(pair: (Int, String)) -> Int {\n  let [a, b] = pair\n  a\n}\n",
    "export fn f(m: Map<String, Int>) -> Int {\n  let mut total = 0\n  for [k, v] in m { total = total + v }\n  total\n}\n",
  ] {
    let found = array_pattern_diagnostics(source);
    assert_eq!(
      found.len(),
      1,
      "`[a, b]` on a tuple must be reported once: {source}: {found:?}"
    );
    assert!(
      found[0].message().contains("tuple pattern"),
      "the diagnostic must guide to `(a, b)`: {source}: {:?}",
      found[0].message()
    );
    let fixes = found[0].fixes();
    assert_eq!(
      fixes.len(),
      1,
      "the diagnostic must carry a fix: {source}: {found:?}"
    );
    assert_eq!(
      fixes[0].safety,
      togi_syntax::FixSafety::Exact,
      "{source}: {fixes:?}"
    );
    assert_eq!(
      fixes[0].edits.len(),
      2,
      "the fix rewrites `[` and `]`: {source}: {fixes:?}"
    );
    assert_eq!(fixes[0].edits[0].replacement, "(");
    assert_eq!(fixes[0].edits[1].replacement, ")");
  }
  // The tuple pattern itself is fine, in `for` and in `let`.
  for source in [
    "export fn f(m: Map<String, Int>) -> Int {\n  let mut total = 0\n  for (k, v) in m { total = total + v }\n  total\n}\n",
    "export fn f(pair: (Int, String)) -> Int {\n  let (a, b) = pair\n  a\n}\n",
  ] {
    let found = diagnostics(source);
    assert!(
      found.is_empty(),
      "`(k, v)` on a tuple must pass: {source}: {found:?}"
    );
  }
}

#[test]
fn array_pattern_with_rest_on_tuple_has_no_fix() {
  let source = "export fn f(pair: (Int, String)) -> Int = match pair { [a, ..rest] => a }\n";
  let found = array_pattern_diagnostics(source);
  assert_eq!(
    found.len(),
    1,
    "`[a, ..rest]` on a tuple must be reported: {found:?}"
  );
  assert!(
    found[0].fixes().is_empty(),
    "a rest pattern gets no bracket-swap fix: {:?}",
    found[0].fixes()
  );
}

#[test]
fn dot_zero_on_newtype_is_its_payload() {
  let source = "struct UserId(String)\n\
                struct Inner(String)\n\
                struct Outer(Inner)\n\
                export fn f(id: UserId) -> String = id.0\n\
                export fn g(outer: Outer) -> String = outer.0.0\n";
  let found = diagnostics(source);
  assert!(found.is_empty(), "`.0` on a newtype must pass: {found:?}");
}

#[test]
fn dot_one_on_newtype_is_out_of_range() {
  let source = "struct UserId(String)\n\
                export fn f(id: UserId) -> String = id.1\n";
  let found = tuple_index_diagnostics(source);
  assert_eq!(found.len(), 1, "`id.1` must be reported once: {found:?}");
  assert!(
    found[0].message().contains("has 1 field"),
    "the diagnostic must name the field count: {:?}",
    found[0].message()
  );
}

#[test]
fn out_of_range_and_non_tuple_indexes_are_errors() {
  let source = "export fn f(pair: (Int, String)) -> Int = pair.2\n\
                export fn g(n: Int) -> Int = n.0\n";
  let found = tuple_index_diagnostics(source);
  assert_eq!(found.len(), 2, "both indexes must be reported: {found:?}");
}
