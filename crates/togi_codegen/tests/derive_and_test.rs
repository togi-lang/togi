//! `#[derive(Eq, Inspect, Decode, Encode)]`, `#[test]` and the
//! `inspect` built-in (ADR-0009, ADR-0032): derived functions emit as
//! `Type$encode` etc., `Eq` compares structurally, test functions
//! are omitted from normal emission and exported as `$test_<name>`
//! in test mode.

use std::{env, fs, path::PathBuf, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

const SOURCE: &str = "\
#[derive(Eq, Inspect, Decode, Encode)]
export struct User { id: Int, name: String }

#[derive(Eq, Inspect, Decode, Encode)]
export enum Status {
  Ready(String),
  Pending,
}

export fn sameUser(first: User, second: User) -> Bool = first == second

export fn checkId(user: User) -> String with Js {
  inspect(user.id, '7')
  User::inspect(user)
}

#[test]
fn userIdRoundTrips() {
  let user = User { id: 7, name: 'Ada' }
  inspect(user.id, '7')
}

#[test]
fn statusRoundTrips() {
  let ready = Status::Ready('yes')
  let decoded = Status::decode(Status::encode(ready))
  inspect(decoded.map(status => Status::inspect(status)).unwrapOr('bad'), 'Ready(yes)')
}
";

fn module(source: &str) -> (Database, Package, SourceFile) {
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  (db, package, file)
}

fn emit(source: &str, test_mode: bool) -> String {
  let (db, package, file) = module(source);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "source must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render("m.tg", source))
      .collect::<String>()
  );
  let output = if test_mode {
    togi_codegen::emit_js_test(&db, package, file)
  } else {
    togi_codegen::emit_js(&db, package, file)
  };
  output.code.expect("emission must produce code")
}

#[test]
fn derive_emits_functions_and_structural_equality() {
  let code = emit(SOURCE, false);
  // Derived associated functions for both types.
  for needle in [
    "function User$encode(value)",
    "function User$decode(raw)",
    "function User$inspect(value)",
    "function Status$encode(value)",
    "function Status$decode(raw)",
    "function Status$inspect(value)",
  ] {
    assert!(code.contains(needle), "missing {needle}:\n{code}");
  }
  // `Eq` compares fields structurally through the recursive
  // `User$eq` helper, not by reference.
  assert!(
    code.contains("User$eq(first, second)")
      && code.contains("function User$eq(a, b)")
      && code.contains("a.id === b.id")
      && code.contains("a.name === b.name"),
    "structural equality helper missing:\n{code}"
  );
  // Decode rejects a wrong-typed field at runtime.
  assert!(
    code.contains("Number.isSafeInteger(raw.id)") && code.contains("expected User.id to be Int"),
    "decode checks missing:\n{code}"
  );
  // `inspect` lowers inline to a conditional throw.
  assert!(
    code.contains("inspect failed: expected "),
    "inspect throw missing:\n{code}"
  );
  // Test functions are omitted from normal emission (ADR-0032).
  assert!(
    !code.contains("$test_") && !code.contains("userIdRoundTrips"),
    "test functions must not emit in normal mode:\n{code}"
  );
}

#[test]
fn test_mode_emits_test_functions() {
  let code = emit(SOURCE, true);
  assert!(
    code.contains("export function $test_userIdRoundTrips()")
      && code.contains("export function $test_statusRoundTrips()"),
    "test-mode exports missing:\n{code}"
  );
}

#[test]
fn recursive_eq_helper_bounds_neg_emission_and_runs() {
  if !has_node() {
    eprintln!("skipping node recursive-eq test: no node on PATH");
    return;
  }
  // Regression: inlining the `Neg` recursion emitted ~242KB for one
  // `==`; the recursive helper keeps the whole module small.
  let source = "\
#[derive(Eq)]\n\
export enum Expr {\n\
  Lit(Int),\n\
  Neg(Expr),\n\
}\n\
export fn same(a: Expr, b: Expr) -> Bool = a == b\n";
  let code = emit(source, false);
  assert!(
    code.len() < 5_000,
    "neg eq emission must stay small, got {} bytes:\n{code}",
    code.len()
  );
  assert!(
    code.contains("export function Expr$eq(a, b)") && code.contains("Expr$eq(a.value, b.value)"),
    "recursive Expr$eq helper missing:\n{code}"
  );
  let stdout = run_node(
    "recursive-eq",
    &code,
    "import * as m from './m.js';\n\
     const lit = (v) => ({ type: 'Lit', value: v });\n\
     const neg = (v) => ({ type: 'Neg', value: v });\n\
     console.log(m.same(neg(neg(lit(1))), neg(neg(lit(1)))));\n\
     console.log(m.same(neg(neg(lit(1))), neg(lit(1))));\n\
     console.log(m.same(lit(NaN), lit(NaN)));\n\
     console.log(m.same(lit(1), neg(lit(1))));\n",
  );
  // ADR-0025: the `Lit(Int)` field compares with plain `===` (an
  // `Int` excludes `NaN` in togi-typed code), so a raw NaN smuggled
  // in through a JS object literal is not equal to itself.
  assert_eq!(
    stdout.trim(),
    "true\nfalse\nfalse\nfalse",
    "neg eq results:\n{stdout}\n{code}"
  );
}

#[test]
fn branching_recursive_eq_compiles_and_runs() {
  if !has_node() {
    eprintln!("skipping node branching-eq test: no node on PATH");
    return;
  }
  // Regression: inlining the two-field `Add` recursion blew up
  // exponentially and OOM-killed the compiler; merely emitting is
  // the regression check, plus runtime spot-checks.
  let source = "\
#[derive(Eq)]\n\
export enum Expr {\n\
  Lit(Int),\n\
  Add { left: Expr, right: Expr },\n\
}\n\
export fn same(a: Expr, b: Expr) -> Bool = a == b\n";
  let code = emit(source, false);
  assert!(
    code.len() < 5_000,
    "add eq emission must stay small, got {} bytes:\n{code}",
    code.len()
  );
  assert!(
    code.contains("Expr$eq(a.left, b.left)") && code.contains("Expr$eq(a.right, b.right)"),
    "recursive Expr$eq calls missing:\n{code}"
  );
  let stdout = run_node(
    "branching-eq",
    &code,
    "import * as m from './m.js';\n\
     const lit = (v) => ({ type: 'Lit', value: v });\n\
     const add = (l, r) => ({ type: 'Add', left: l, right: r });\n\
     console.log(m.same(add(lit(1), add(lit(2), lit(3))), add(lit(1), add(lit(2), lit(3)))));\n\
     console.log(m.same(add(lit(1), add(lit(2), lit(3))), add(lit(1), add(lit(2), lit(4)))));\n\
     console.log(m.same(add(lit(1), lit(2)), lit(1)));\n",
  );
  assert_eq!(
    stdout.trim(),
    "true\nfalse\nfalse",
    "add eq results:\n{stdout}\n{code}"
  );
}

#[test]
fn generic_eq_helper_substitutes_composite_argument() {
  if !has_node() {
    eprintln!("skipping node generic-eq test: no node on PATH");
    return;
  }
  // `Box<Array<Int>>` must compare its field element-wise through
  // the comparator passed to `Box$eq`, not by reference.
  let source = "\
#[derive(Eq)]\n\
export struct Box<T> { value: T }\n\
export fn sameBox(first: Box<Array<Int>>, second: Box<Array<Int>>) -> Bool = first == second\n";
  let code = emit(source, false);
  assert!(
    code.contains("function Box$eq(a, b, $eq_T)") && code.contains("Box$eq(first, second,"),
    "generic Box$eq helper missing:\n{code}"
  );
  let stdout = run_node(
    "generic-eq",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.sameBox({ value: [1, 2] }, { value: [1, 2] }));\n\
     console.log(m.sameBox({ value: [1, 2] }, { value: [1, 3] }));\n",
  );
  assert_eq!(
    stdout.trim(),
    "true\nfalse",
    "generic eq results:\n{stdout}\n{code}"
  );
}

#[test]
fn nested_option_and_collection_eq_compiles_and_runs() {
  if !has_node() {
    eprintln!("skipping node nested-option-eq test: no node on PATH");
    return;
  }
  // #41: a nested `Some(None)` is a `togi.none:n` marker, not
  // `undefined`, so the inner payload comparison must decode it
  // (inline `Option`, derived-helper field, and generic comparator
  // alike); `Set`/`Map` equality must compare newtype keys with the
  // derived helper, in both directions.
  let source = "\
#[derive(Eq)]\n\
struct P { x: Option<Int> }\n\
#[derive(Eq)]\n\
struct R { y: Option<Option<P>> }\n\
#[derive(Eq)]\n\
struct N(Int)\n\
#[derive(Eq)]\n\
struct S { items: Set<N> }\n\
#[derive(Eq)]\n\
struct Bag<T> { v: T }\n\
#[derive(Eq)]\n\
struct K(Int)\n\
let a: Option<Option<P>> = Some(None)\n\
let b: Option<Option<P>> = Some(Some(P { x: None }))\n\
console.log('inline some-none vs some-some:', a == b)\n\
console.log('inline some-none vs some-none:', a == Some(None))\n\
let c: Option<Option<Array<Int>>> = Some(None)\n\
console.log('some-none array pair:', c == Some(None))\n\
console.log('helper some-none vs some-some:', R { y: Some(None) } == R { y: Some(Some(P { x: None })) })\n\
console.log('helper some-none vs some-none:', R { y: Some(None) } == R { y: Some(None) })\n\
let s1 = S { items: Set::new([N(1), N(3)]) }\n\
let s2 = S { items: Set::new([N(1), N(2)]) }\n\
console.log('helper set sym:', s1 == s2, s2 == s1)\n\
let bagNone: Bag<Option<Option<Array<Int>>>> = Bag { v: Some(None) }\n\
let bagSome: Bag<Option<Option<Array<Int>>>> = Bag { v: Some(Some([1])) }\n\
console.log('generic some-none vs some-some:', bagNone == bagSome)\n\
console.log('generic some-none vs some-none:', bagNone == Bag { v: Some(None) })\n\
let m1: Map<K, Int> = Map::new([(K(1), 1), (K(2), 1)])\n\
let m2: Map<K, Int> = Map::new([(K(1), 1), (K(2), 2)])\n\
console.log('map sym:', m1 == m2, m2 == m1)\n";
  let code = emit(source, false);
  let stdout = run_node("nested-option-eq", &code, "import './m.js';\n");
  assert_eq!(
    stdout.trim(),
    "inline some-none vs some-some: false\n\
     inline some-none vs some-none: true\n\
     some-none array pair: true\n\
     helper some-none vs some-some: false\n\
     helper some-none vs some-none: true\n\
     helper set sym: false false\n\
     generic some-none vs some-some: false\n\
     generic some-none vs some-none: true\n\
     map sym: false false",
    "nested option/collection eq results:\n{stdout}\n{code}"
  );
}

#[test]
fn extern_option_equality_and_round_trip_runs_on_node() {
  if !has_node() {
    eprintln!("skipping node extern-option-eq test: no node on PATH");
    return;
  }
  // G3e (audit sites #5/#10/#11/#12): an extern value is JS `null`
  // when absent, while `None` encodes `undefined`. Testing an
  // extern with the `isSome()`/`isNone()` predicates (G3d bans the
  // `== None` spellings) and comparing it against `Some(..)` must
  // therefore read absence loosely (`== null`, as a `match` pattern
  // does), and a `null` extern payload must round-trip through
  // `Some(..).unwrap()` as `null`, not collapse to `undefined`.
  let source = "\
export fn elIsNone() -> Bool with Js {\n\
  let el = document.getElementById('root')\n\
  el.isNone()\n\
}\n\
export fn elNotNone() -> Bool with Js {\n\
  let el = document.getElementById('root')\n\
  el.isSome()\n\
}\n\
export fn reversedIsNone() -> Bool with Js {\n\
  let el = document.getElementById('root')\n\
  el.isNone()\n\
}\n\
export fn guardDeref() -> String with Js {\n\
  let el = document.getElementById('root')\n\
  if el.isSome() { el.id } else { 'no' }\n\
}\n\
export fn eqSomeInt(n: Int) -> Bool with Js {\n\
  let el = document.getElementById('root')\n\
  el == Some(n)\n\
}\n\
export fn eqSomeExtern() -> Bool with Js {\n\
  let el = document.getElementById('root')\n\
  let w = document.getElementById('root')\n\
  el == Some(w)\n\
}\n\
export fn roundTripPreserves() -> Bool with Js {\n\
  let el = document.getElementById('root')\n\
  Some(el).unwrap() == el\n\
}\n\
export fn optIsNone(o: Option<Int>) -> Bool = o.isNone()\n\
export fn optEqSome(o: Option<Int>, n: Int) -> Bool = o == Some(n)\n";
  let code = emit(source, false);
  let stdout = run_node(
    "extern-option-eq",
    &code,
    "import * as m from './m.js';\n\
     globalThis.document = { getElementById: () => globalThis.__v };\n\
     globalThis.__v = null;\n\
     console.log(m.elIsNone(), m.elNotNone(), m.reversedIsNone());\n\
     console.log(m.eqSomeInt(null), m.eqSomeExtern(), m.roundTripPreserves());\n\
     console.log(m.guardDeref());\n\
     globalThis.__v = 0;\n\
     console.log(m.elIsNone(), m.elNotNone());\n\
     globalThis.__v = { id: 'x1' };\n\
     console.log(m.elIsNone(), m.elNotNone(), m.guardDeref());\n\
     globalThis.__v = 5;\n\
     console.log(m.eqSomeInt(5), m.roundTripPreserves());\n\
     console.log(m.optIsNone(undefined), m.optEqSome(5, 5), m.optEqSome(undefined, 5));\n",
  );
  assert_eq!(
    stdout.trim(),
    "true false true\nfalse false true\nno\nfalse true\nfalse true x1\ntrue true\ntrue true false",
    "extern/Option equality results:\n{stdout}\n{code}"
  );
}

/// Compiles a multi-module package, emits every module to a temp
/// dir, runs `entry` under node, and returns `(codes by path, stdout)`.
fn compile_and_run_files(
  case: &str,
  files: &[(&str, &str)],
  entry: &str,
) -> (std::collections::BTreeMap<String, String>, String) {
  let db = Database::default();
  let sources: Vec<SourceFile> = files
    .iter()
    .map(|(path, source)| {
      SourceFile::new(&db, (*path).to_owned(), (*source).to_owned(), FileKind::Tg)
    })
    .collect();
  let package = Package::new(&db, String::new(), sources.clone());
  for (path, source) in files {
    let file = sources
      .iter()
      .find(|file| file.path(&db) == *path)
      .expect("package contains the file");
    let diagnostics = togi_types::module_diagnostics(&db, package, *file);
    assert!(
      diagnostics.is_empty(),
      "{case}: {path} must compile cleanly, got:\n{}",
      diagnostics
        .iter()
        .map(|d| d.render(path, source))
        .collect::<String>()
    );
  }
  let dir = env::temp_dir().join(format!("togi-{case}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  let mut codes = std::collections::BTreeMap::new();
  for file in &sources {
    let emitted = togi_codegen::emit_js(&db, package, *file);
    let code = emitted
      .code
      .unwrap_or_else(|| panic!("{case}: {} must emit code", file.path(&db)));
    codes.insert(file.path(&db).to_owned(), code.clone());
    let js_name = file.path(&db).replace(".tg", ".js");
    fs::write(dir.join(&js_name), &code).unwrap();
    if let Some(source_map) = emitted.source_map {
      fs::write(dir.join(format!("{js_name}.map")), source_map).unwrap();
    }
  }
  let output = Command::new("node")
    .arg(dir.join(entry.replace(".tg", ".js")))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  (
    codes,
    String::from_utf8(output.stdout).expect("node stdout is UTF-8"),
  )
}

#[test]
fn cross_module_eq_on_unexported_type_links_and_runs() {
  if !has_node() {
    eprintln!("skipping node cross-module-eq test: no node on PATH");
    return;
  }
  // Regression: `Secret` is not exported, but its `Eq` helper was
  // imported by the using module while the declaring module emitted
  // it unexported, so node failed to link `Secret$eq`.
  let a = "\
#[derive(Eq)]\n\
struct Secret { n: Int }\n\
export fn make() -> Secret = Secret { n: 7 }\n";
  let b = "\
import { make } from './a.tg'\n\
console.log(make() == make())\n";
  let (codes, stdout) = compile_and_run_files("xmodule-eq", &[("a.tg", a), ("b.tg", b)], "b.tg");
  assert_eq!(stdout.trim(), "true", "cross-module eq result:\n{stdout}");
  assert!(
    codes["a.tg"].contains("export function Secret$eq(a, b)"),
    "defining module must export Secret$eq:\n{}",
    codes["a.tg"]
  );
  assert!(
    codes["b.tg"].contains("import { Secret$eq }") && codes["b.tg"].contains("Secret$eq(_t0, _t1)"),
    "using module must import and call the helper:\n{}",
    codes["b.tg"]
  );
}

#[test]
fn same_named_eq_types_in_two_modules_keep_distinct_helper_bindings() {
  if !has_node() {
    eprintln!("skipping node same-named-eq test: no node on PATH");
    return;
  }
  // Regression: `a` and `b` both declare `Point` with `#[derive(Eq)]`;
  // importing both `Point$eq` helpers under one local name is a JS
  // duplicate-declaration SyntaxError. The first import keeps the
  // plain name; the later collision is aliased (`Point$eq_2`).
  let a = "\
#[derive(Eq)]\n\
export struct Point { x: Int, y: Int }\n\
export fn makeA() -> Point = Point { x: 1, y: 2 }\n";
  let b = "\
#[derive(Eq)]\n\
export struct Point { x: Int, y: Int }\n\
export fn makeB() -> Point = Point { x: 1, y: 3 }\n";
  let main = "\
import { makeA } from './a.tg'\n\
import { makeB } from './b.tg'\n\
console.log(makeA() == makeA())\n\
console.log(makeB() == makeB())\n";
  let (codes, stdout) = compile_and_run_files(
    "same-named-eq",
    &[("a.tg", a), ("b.tg", b), ("main.tg", main)],
    "main.tg",
  );
  assert_eq!(
    stdout.trim(),
    "true\ntrue",
    "same-named eq results:\n{stdout}"
  );
  assert!(
    codes["main.tg"].contains("import { Point$eq } from './a.js';")
      && codes["main.tg"].contains("import { Point$eq as Point$eq_2 } from './b.js';"),
    "later same-named helper import must be aliased:\n{}",
    codes["main.tg"]
  );
}

#[test]
fn same_named_eq_and_hash_fields_do_not_collide_in_local_derived_type() {
  if !has_node() {
    eprintln!("skipping node same-named-eq-hash test: no node on PATH");
    return;
  }
  // Same collision through the string-generated derived helpers: a
  // local `Wrap` deriving `Eq`/`Hash` over both modules' `Point`
  // fields references both `Point$eq` and both `Point$hash` imported
  // helpers; the aliases must agree with the direct comparisons.
  let a = "\
#[derive(Eq, Hash)]\n\
export struct Point { x: Int, y: Int }\n\
export fn makeA() -> Point = Point { x: 1, y: 2 }\n";
  let b = "\
#[derive(Eq, Hash)]\n\
export struct Point { x: Int, y: Int }\n\
export fn makeB() -> Point = Point { x: 1, y: 3 }\n";
  let main = "\
import { makeA, Point as APoint } from './a.tg'\n\
import { makeB, Point as BPoint } from './b.tg'\n\
#[derive(Eq, Hash)]\n\
export struct Wrap { a: APoint, b: BPoint }\n\
export fn makeWrap() -> Wrap = Wrap { a: makeA(), b: makeB() }\n\
export fn wrapHash(w: Wrap) -> Int = Wrap::hash(w)\n\
console.log(makeWrap() == makeWrap())\n\
console.log(wrapHash(makeWrap()) == wrapHash(makeWrap()))\n";
  let (codes, stdout) = compile_and_run_files(
    "same-named-eq-hash",
    &[("a.tg", a), ("b.tg", b), ("main.tg", main)],
    "main.tg",
  );
  assert_eq!(
    stdout.trim(),
    "true\ntrue",
    "same-named eq/hash results:\n{stdout}"
  );
  assert!(
    codes["main.tg"].contains("Point$eq as Point$eq_2")
      && codes["main.tg"].contains("Point$hash as Point$hash_2"),
    "later same-named eq/hash helper imports must be aliased:\n{}",
    codes["main.tg"]
  );
}

#[test]
fn unexported_type_hash_helper_is_exported_for_cross_module_use() {
  // `$hash` shares the `$eq` emission prefix: both helpers are
  // always exported so a cross-module reference can never import a
  // name the defining module did not export. (Naming `Secret` in
  // another module is a `missing-export` diagnostic, so the
  // reachable cross-module case is `$eq` on a leaked type; this
  // locks the shared always-export emission for `$hash`.)
  let source = "\
#[derive(Hash)]\n\
struct Secret { n: Int }\n\
export fn fingerprint() -> Int = Secret::hash(Secret { n: 7 })\n";
  let code = emit(source, false);
  assert!(
    code.contains("export function Secret$hash(value)"),
    "defining module must export Secret$hash:\n{code}"
  );
}

fn has_node() -> bool {
  Command::new("node")
    .arg("--version")
    .output()
    .is_ok_and(|output| output.status.success())
}

const NEWTYPE_SOURCE: &str = "\
#[derive(Eq, Inspect, Decode, Encode)]
export struct UserId(String)

export fn sameId(first: UserId, second: UserId) -> Bool = first == second
";

#[test]
fn newtype_decode_validates_inner_value() {
  if !has_node() {
    eprintln!("skipping node newtype test: no node on PATH");
    return;
  }
  let code = emit(NEWTYPE_SOURCE, false);
  // A newtype is the raw inner value: decode must not demand an object.
  assert!(
    !code.contains("typeof raw !== 'object'"),
    "newtype decode must not object-check the raw value:\n{code}"
  );
  let dir = env::temp_dir().join(format!("togi-derive-newtype-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), &code).unwrap();
  fs::write(
    dir.join("run.mjs"),
    "import * as m from './m.js';\n\
     console.log(JSON.stringify(m.UserId$decode('u-1')));\n\
     console.log(JSON.stringify(m.UserId$decode(42)));\n\
     console.log(JSON.stringify(m.UserId$encode('u-1')));\n\
     console.log(m.UserId$inspect('u-1'));\n\
     console.log(m.sameId('a', 'a'));\n\
     console.log(m.sameId('a', 'b'));\n",
  )
  .unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node newtype test failed: {stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("{\"ok\":true,\"value\":\"u-1\"}"),
    "decode('u-1') must succeed with the raw string:\n{stdout}"
  );
  assert!(
    stdout.contains("\"ok\":false"),
    "decode(42) must fail the inner String check:\n{stdout}"
  );
  assert!(stdout.contains("\"u-1\""), "encode is identity:\n{stdout}");
  assert!(stdout.contains("true"), "sameId equal:\n{stdout}");
  assert!(stdout.contains("false"), "sameId differs:\n{stdout}");
}

#[test]
fn none_markers_are_cached_once_per_module() {
  // Three `Some(None)` literals intern `togi.none:1` once: the const
  // declaration is the only `Symbol.for('togi.none:1')` in the module.
  let code = emit(
    "\
export fn f() -> Option<Option<Int>> = Some(None)\n\
export fn g() -> Option<Option<Int>> = Some(None)\n\
export fn h() -> Option<Option<Int>> = Some(None)\n",
    false,
  );
  let calls = code.matches("Symbol.for('togi.none:1')").count();
  assert_eq!(calls, 1, "one cached declaration:\n{code}");
  assert!(
    code.contains("const _togi_none_1 = Symbol.for('togi.none:1');"),
    "the cached const is declared:\n{code}"
  );
  assert!(
    code.matches("_togi_none_1").count() >= 4,
    "the declaration and every site reference the const:\n{code}"
  );
}

#[test]
fn none_marker_inside_string_literal_is_untouched() {
  if !has_node() {
    eprintln!("skipping node none-literal test: no node on PATH");
    return;
  }
  // The string literal contains the very text the old post-processor
  // rewrote; with AST emission it must survive verbatim while the
  // real `Some(None)` sites reference the cached const.
  let source = "export fn label() -> String = 'Symbol.for(\\'togi.none:1\\')'\nexport fn nested() -> Option<Option<Int>> = Some(None)\nexport fn isNested(v: Option<Option<Int>>) -> Bool = v == Some(None)\n";
  let code = emit(source, false);
  assert_eq!(
    code
      .matches("const _togi_none_1 = Symbol.for('togi.none:1');")
      .count(),
    1,
    "exactly one cached declaration:\n{code}"
  );
  let stdout = run_node(
    "none-literal",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.label());\n\
     console.log(m.nested() === Symbol.for('togi.none:1'));\n\
     console.log(m.isNested(Symbol.for('togi.none:1')));\n\
     console.log(m.isNested(undefined));\n",
  );
  assert_eq!(
    stdout.lines().collect::<Vec<_>>(),
    ["Symbol.for('togi.none:1')", "true", "true", "false"],
    "the literal is untouched and the marker sites work:\n{stdout}\n{code}"
  );
}

#[test]
fn quoted_record_key_access_runs_on_node() {
  if !has_node() {
    eprintln!("skipping node quoted-key test: no node on PATH");
    return;
  }
  // A quoted record key cannot be spelled in a record *type*
  // (the syntax crate's field names are plain identifiers), so
  // the codecs' computed-access paths are exercised through the
  // reachable inferred-record routes: structural equality and
  // record patterns. The codec generators share the same
  // `js_prop` spelling (unit-tested in `derive::mod`).
  let source = "\
export fn sameHeaders() -> Bool {\n\
  let a = { 'content-type': 'x' }\n\
  let b = { 'content-type': 'x' }\n\
  a == b\n\
}\n\
\n\
export fn differentHeaders() -> Bool {\n\
  let a = { 'content-type': 'x' }\n\
  let b = { 'content-type': 'y' }\n\
  a == b\n\
}\n\
\n\
export fn headerValue() -> String {\n\
  let r = { 'content-type': 'text/html' }\n\
  match r {\n\
    { 'content-type': v } => v\n\
  }\n\
}\n";
  let code = emit(source, false);
  assert!(
    code.contains("['content-type']") && !code.contains(".content-type"),
    "quoted keys use computed access, never dot access:\n{code}"
  );
  let stdout = run_node(
    "quoted-key",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.sameHeaders(), m.differentHeaders(), m.headerValue());\n",
  );
  assert_eq!(
    stdout.trim(),
    "true false text/html",
    "quoted-key results:\n{stdout}\n{code}"
  );
}

#[test]
fn inline_decode_builtin_runs_on_node() {
  if !has_node() {
    eprintln!("skipping inline-decode node test: no node on PATH");
    return;
  }
  // `decode::<T>(raw)` reuses the derived codec generator for the
  // pinned `T`: Ok and Err both surface, for records and `Option`s.
  let source = "\
export fn parse(raw: String) -> Result<{ id: Int, name: String }, String> {\n\
  decode::<{ id: Int, name: String }>(JSON.parse(raw))\n\
}\n\
export fn parseBoxed(raw: String) -> Result<{ v: Option<Int> }, String> {\n\
  decode::<{ v: Option<Int> }>(JSON.parse(raw))\n\
}\n";
  let code = emit(source, false);
  assert!(
    code.contains("function _togi_decode(raw)") && code.contains("_togi_decode("),
    "the inline decode helper is emitted:\n{code}"
  );
  let dir = env::temp_dir().join(format!("togi-inline-decode-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), &code).unwrap();
  fs::write(
    dir.join("run.mjs"),
    "import * as m from './m.js';\n\
     console.log(JSON.stringify(m.parse('{\"id\": 7, \"name\": \"Ada\"}')));\n\
     console.log(JSON.stringify(m.parse('{\"id\": \"x\", \"name\": \"Ada\"}')));\n\
     console.log(JSON.stringify(m.parse('{\"id\": 7}')));\n\
     console.log(JSON.stringify(m.parseBoxed('{\"v\": null}')));\n\
     console.log(JSON.stringify(m.parseBoxed('{\"v\": 3}')));\n\
     console.log(JSON.stringify(m.parseBoxed('{\"v\": \"x\"}')));\n",
  )
  .unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node inline-decode test failed: {stdout}\n{stderr}"
  );
  let lines: Vec<&str> = stdout.lines().collect();
  assert_eq!(
    lines,
    [
      "{\"ok\":true,\"value\":{\"id\":7,\"name\":\"Ada\"}}",
      "{\"ok\":false,\"error\":\"expected { id: Int, name: String }.id to be Int\"}",
      "{\"ok\":false,\"error\":\"expected { id: Int, name: String }.name to be String\"}",
      "{\"ok\":true,\"value\":{}}",
      "{\"ok\":true,\"value\":{\"v\":3}}",
      "{\"ok\":false,\"error\":\"expected { v: Option<Int> }.v to be Int\"}",
    ],
    "decode results:\n{stdout}"
  );
}

#[test]
fn decode_error_names_int_and_enum_variant_field() {
  if !has_node() {
    eprintln!("skipping node decode-error-path test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Decode)]\nexport struct Box { n: Int }\n\
#[derive(Decode)]\nexport enum Shape { Rect { w: Int, h: Int }, Empty }\n";
  let code = emit(source, false);
  let stdout = run_node(
    "derive-decode-error-paths",
    &code,
    "import * as m from './m.js';\n\
     console.log(JSON.stringify(m.Box$decode({ n: '42' })));\n\
     console.log(JSON.stringify(m.Shape$decode({ type: 'Rect', w: 1.5, h: 2 })));\n",
  );
  assert_eq!(
    stdout,
    "{\"ok\":false,\"error\":\"expected Box.n to be Int\"}\n\
     {\"ok\":false,\"error\":\"expected Shape.Rect.w to be Int\"}\n",
    "decode error paths:\n{stdout}"
  );
}

#[test]
fn generic_derive_codec_runs_on_node() {
  if !has_node() {
    eprintln!("skipping node generic-derive test: no node on PATH");
    return;
  }
  // `Box<T>` derives `Eq`/`Inspect`: instantiation at `Box<Int>`
  // must typecheck (`emit` asserts a clean compile) and run.
  // (`Encode`/`Decode` on a generic parameter is diagnosed
  // instead; see `derive_codec_diagnoses_unsupported_field_shapes`.)
  let source = "#[derive(Eq, Inspect)]\nexport struct Box<T> { value: T }\n\nexport fn sameBox(first: Box<Int>, second: Box<Int>) -> Bool = first == second\n\nexport fn check() -> String {\nlet b = Box { value: 42 }\ninspect(Box::inspect(b), 'Box { value: 42 }')\nBox::inspect(b)\n}\n";
  let code = emit(source, false);
  let dir = env::temp_dir().join(format!("togi-derive-generic-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), &code).unwrap();
  fs::write(
    dir.join("run.mjs"),
    "import * as m from './m.js';\n\
     console.log(m.Box$inspect({ value: 42 }));\n\
     console.log(m.check());\n\
     console.log(m.sameBox({ value: 42 }, { value: 42 }));\n\
     console.log(m.sameBox({ value: 42 }, { value: 7 }));\n",
  )
  .unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node generic-derive test failed: {stdout}\n{stderr}"
  );
  assert_eq!(
    stdout.matches("Box { value: 42 }").count(),
    2,
    "inspect (direct and via check):\n{stdout}"
  );
  assert!(stdout.contains("true"), "sameBox equal:\n{stdout}");
  assert!(stdout.contains("false"), "sameBox differs:\n{stdout}");
}

#[test]
fn inspect_as_value_emits_callable_arrow() {
  if !has_node() {
    eprintln!("skipping node inspect-value test: no node on PATH");
    return;
  }
  let source = "\
export fn check() -> Bool {\n\
  let f = inspect\n\
  f(41, '41')\n\
  true\n\
}\n\
export fn checkBad() -> Bool {\n\
  let f = inspect\n\
  f(41, '42')\n\
  true\n\
}\n";
  let code = emit(source, false);
  assert!(
    !code.contains("const f = undefined") && !code.contains("f = void 0"),
    "inspect as a value must never be undefined:\n{code}"
  );
  assert!(
    code.contains("(value, expected) =>"),
    "inspect as a value must be an inline arrow:\n{code}"
  );
  let dir = env::temp_dir().join(format!("togi-inspect-value-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), &code).unwrap();
  fs::write(
    dir.join("run.mjs"),
    "import * as m from './m.js';\n\
     console.log(m.check());\n\
     try { m.checkBad(); console.log('no-throw'); } catch (e) { console.log(e.message); }\n",
  )
  .unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node inspect-value test failed: {stdout}\n{stderr}"
  );
  assert!(stdout.contains("true"), "check() passes:\n{stdout}");
  assert!(
    stdout.contains("inspect failed: expected 42, got 41"),
    "checkBad() throws the inspect error:\n{stdout}"
  );
}

#[test]
fn derived_round_trip_runs_on_node() {
  if !has_node() {
    eprintln!("skipping node round-trip test: no node on PATH");
    return;
  }
  let code = emit(SOURCE, true);
  let dir = env::temp_dir().join(format!("togi-derive-roundtrip-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), &code).unwrap();
  fs::write(
    dir.join("run.mjs"),
    "import * as m from './m.js';\n\
     m.$test_userIdRoundTrips();\n\
     m.$test_statusRoundTrips();\n\
     const user = { id: 7, name: 'Ada' };\n\
     const decoded = m.User$decode(m.User$encode(user));\n\
     console.log(JSON.stringify(decoded));\n\
     console.log(m.User$inspect(user));\n\
     console.log(m.sameUser(user, { id: 7, name: 'Ada' }));\n\
     console.log(m.sameUser(user, { id: 8, name: 'Ada' }));\n\
     const bad = m.User$decode({ id: 'x', name: 'Ada' });\n\
     console.log(bad.ok, bad.error);\n",
  )
  .unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node round-trip failed: {stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("{\"ok\":true,\"value\":{\"id\":7,\"name\":\"Ada\"}}"),
    "decode(encode(user)) must round-trip, got:\n{stdout}"
  );
  assert!(stdout.contains("User { id: 7, name: Ada }"), "{stdout}");
  assert!(stdout.contains("true"), "sameUser structural: {stdout}");
  assert!(stdout.contains("false"), "sameUser differs: {stdout}");
  assert!(
    stdout.contains("false expected User.id to be Int"),
    "bad decode must error, got:\n{stdout}"
  );
  let _ = PathBuf::from(&dir);
}

/// Runs `script` against the emitted module `code` under Node and
/// returns its stdout, asserting the run succeeded.
fn run_node(name: &str, code: &str, script: &str) -> String {
  let dir = env::temp_dir().join(format!("togi-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), code).unwrap();
  fs::write(dir.join("run.mjs"), script).unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node {name} test failed: {stdout}\n{stderr}"
  );
  stdout
}

/// A struct field named `__proto__` decodes to an own field (computed
/// key), not a replaced prototype: the decoded value's keys include
/// `__proto__` and its value is the decoded array.
#[test]
fn decode_proto_field_round_trips_on_node() {
  if !has_node() {
    eprintln!("skipping node proto-field test: no node on PATH");
    return;
  }
  let source = "#[derive(Decode)]\nstruct K { __proto__: Array<Int>, constructor: Int }\n\nmatch K::decode(JSON.parse('{\"__proto__\": [2], \"constructor\": 3}')) {\n  Ok(k) => {\n    console.log(Object.keys(k))\n    console.log(k.__proto__)\n  },\n  Err(e) => console.log(e),\n}\n";
  let code = emit(source, false);
  let stdout = run_node("derive-proto-field", &code, "import './m.js';\n");
  assert_eq!(stdout, "[ '__proto__', 'constructor' ]\n[ 2 ]\n");
}

#[test]
fn nested_option_map_set_json_round_trip_runs_on_node() {
  if !has_node() {
    eprintln!("skipping node nested-option/map/set test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Decode, Encode)]\n\
export struct Nested { v: Option<Option<Int>> }\n\
\n\
#[derive(Decode, Encode)]\n\
export struct Bag { counts: Map<String, Int>, tags: Set<String> }\n";
  let code = emit(source, false);
  let stdout = run_node(
    "derive-nested",
    &code,
    "import * as m from './m.js';\n\
     const fails = [];\n\
     const check = (name, cond) => { if (!cond) fails.push(name); };\n\
     const rtNested = (x) => m.Nested$decode(JSON.parse(JSON.stringify(m.Nested$encode(x))));\n\
     const none = rtNested({ v: undefined });\n\
     check('none-encodes-null', JSON.stringify(m.Nested$encode({ v: undefined })) === '{\"v\":null}');\n\
     check('none-round-trips', none.ok && none.value.v === undefined);\n\
     const someNoneRt = rtNested({ v: Symbol.for('togi.none:1') });\n\
     check('some-none-encodes-tagged', JSON.stringify(m.Nested$encode({ v: Symbol.for('togi.none:1') })) === '{\"v\":{\"some\":null}}');\n\
     check('some-none-round-trips', someNoneRt.ok && someNoneRt.value.v === Symbol.for('togi.none:1'));\n\
     const someSome = rtNested({ v: 5 });\n\
     check('some-some-encodes-tagged', JSON.stringify(m.Nested$encode({ v: 5 })) === '{\"v\":{\"some\":5}}');\n\
     check('some-some-round-trips', someSome.ok && someSome.value.v === 5);\n\
     check('json-null-is-none', m.Nested$decode({ v: null }).value.v === undefined);\n\
     check('missing-is-none', m.Nested$decode({}).value.v === undefined);\n\
     const bag = { counts: new Map([['a', 1], ['b', 2]]), tags: new Set(['x', 'y']) };\n\
     check('bag-encodes-json', JSON.stringify(m.Bag$encode(bag)) === '{\"counts\":{\"a\":1,\"b\":2},\"tags\":[\"x\",\"y\"]}');\n\
     const bagRt = m.Bag$decode(JSON.parse(JSON.stringify(m.Bag$encode(bag))));\n\
     check('bag-round-trips', bagRt.ok && bagRt.value.counts instanceof Map && bagRt.value.counts.get('b') === 2 && bagRt.value.tags instanceof Set && bagRt.value.tags.has('x'));\n\
     check('bag-rejects-array-map', m.Bag$decode({ counts: [], tags: [] }).ok === false);\n\
     check('bag-rejects-object-set', m.Bag$decode({ counts: {}, tags: {} }).ok === false);\n\
     check('bag-rejects-bad-value', m.Bag$decode({ counts: { a: 'no' }, tags: [] }).ok === false);\n\
     console.log(fails.length === 0 ? 'ALL_OK' : 'FAIL ' + fails.join(','));\n",
  );
  assert!(
    stdout.contains("ALL_OK"),
    "round-trip checks failed:\n{stdout}"
  );
}

/// Regression (audit P1#15): `Map` decode used to discard the key
/// type and read `Object.entries`, so a JavaScript `Map` input
/// decoded to an empty map and non-`String` keys passed unchecked.
/// Keys now decode through the key type in both paths, and a JS
/// `Map` input is accepted alongside plain objects (the result is
/// a `Map` either way).
#[test]
fn map_decode_accepts_js_map_and_validates_keys() {
  if !has_node() {
    eprintln!("skipping node map-decode test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Decode, Encode)]\n\
export struct Bag { counts: Map<String, Int> }\n";
  let code = emit(source, false);
  let stdout = run_node(
    "derive-map-decode",
    &code,
    "import * as m from './m.js';\n\
     const fails = [];\n\
     const check = (name, cond) => { if (!cond) fails.push(name); };\n\
     const plain = m.Bag$decode({ counts: { a: 1, b: 2 } });\n\
     check('plain-object', plain.ok && plain.value.counts instanceof Map && plain.value.counts.get('b') === 2);\n\
     const fromMap = m.Bag$decode({ counts: new Map([['a', 1], ['b', 2]]) });\n\
     check('js-map', fromMap.ok && fromMap.value.counts instanceof Map && fromMap.value.counts.size === 2 && fromMap.value.counts.get('a') === 1);\n\
     check('js-map-bad-key', m.Bag$decode({ counts: new Map([[1, 1]]) }).ok === false);\n\
     check('plain-bad-value', m.Bag$decode({ counts: { a: 'no' } }).ok === false);\n\
     check('set-rejected', m.Bag$decode({ counts: new Set([['a', 1]]) }).ok === false);\n\
     check('array-rejected', m.Bag$decode({ counts: [['a', 1]] }).ok === false);\n\
     console.log(fails.length === 0 ? 'ALL_OK' : 'FAIL ' + fails.join(','));\n",
  );
  assert!(
    stdout.contains("ALL_OK"),
    "map decode checks failed:\n{stdout}\n{code}"
  );
}

/// Regression (audit P2#27): the `Eq`/`Hash` derive fallbacks used
/// to degrade silently (`a === b` past depth 64, `JSON.stringify`
/// hashing for a field type without `Hash`). The string generators
/// have no diagnostic channel, so both now throw an explicit
/// `Error` instead of returning a structurally wrong result.
#[test]
fn eq_depth_and_hash_fallbacks_throw_explicit_errors() {
  if !has_node() {
    eprintln!("skipping node eq/hash fallback test: no node on PATH");
    return;
  }
  let deep_ty = format!("{}Int{}", "Array<".repeat(70), ">".repeat(70));
  let source = format!(
    "#[derive(Eq)]\nexport struct Deep({deep_ty})\n\
     export fn sameDeep(a: Deep, b: Deep) -> Bool = a == b\n\
     struct Inner {{ n: Int }}\n\
     #[derive(Hash)]\nexport struct Outer {{ inner: Inner }}\n"
  );
  let code = emit(&source, false);
  assert!(
    code.contains("maximum nesting depth (64)"),
    "eq depth throw missing:\n{code}"
  );
  assert!(
    code.contains("does not derive Hash") && !code.contains("JSON.stringify(value.inner)"),
    "hash throw missing / JSON.stringify fallback remains:\n{code}"
  );
  let stdout = run_node(
    "derive-eq-hash-fallbacks",
    &code,
    "import * as m from './m.js';\n\
     const fails = [];\n\
     const nest = (n, v) => n === 0 ? v : [nest(n - 1, v)];\n\
     let eqThrew = '';\n\
     try { m.sameDeep(nest(70, 1), nest(70, 1)); } catch (e) { eqThrew = String(e.message); }\n\
     if (!eqThrew.includes('maximum nesting depth')) fails.push('eq-depth:' + eqThrew);\n\
     let hashThrew = '';\n\
     try { m.Outer$hash({ inner: { n: 1 } }); } catch (e) { hashThrew = String(e.message); }\n\
     if (!hashThrew.includes('does not derive Hash')) fails.push('hash:' + hashThrew);\n\
     console.log(fails.length === 0 ? 'ALL_OK' : 'FAIL ' + fails.join(','));\n",
  );
  assert!(
    stdout.contains("ALL_OK"),
    "eq/hash fallback checks failed:\n{stdout}\n{code}"
  );
}

#[test]
fn export_list_exports_derived_functions() {
  let source = "\
#[derive(Encode, Decode, Inspect)]\n\
struct User { id: Int, name: String }\n\
\n\
export { User }\n";
  let code = emit(source, false);
  for needle in [
    "export function User$encode(value)",
    "export function User$decode(raw)",
    "export function User$inspect(value)",
  ] {
    assert!(code.contains(needle), "missing {needle}:\n{code}");
  }
}

#[test]
fn range_bounds_evaluate_once_runs_on_node() {
  if !has_node() {
    eprintln!("skipping node range test: no node on PATH");
    return;
  }
  let source = "\
export fn build(next: fn() -> Int) -> Array<Int> = next()..5\n\
\n\
export fn buildEnd(next: fn() -> Int) -> Array<Int> = 0..next()\n";
  let code = emit(source, false);
  let stdout = run_node(
    "range-once",
    &code,
    "import * as m from './m.js';\n\
     let startCalls = 0;\n\
     const range = m.build(() => { startCalls += 1; return 2; });\n\
     console.log(JSON.stringify(range), startCalls);\n\
     let endCalls = 0;\n\
     const rangeEnd = m.buildEnd(() => { endCalls += 1; return 3; });\n\
     console.log(JSON.stringify(rangeEnd), endCalls);\n",
  );
  assert!(stdout.contains("[2,3,4] 1"), "start once:\n{stdout}");
  assert!(stdout.contains("[0,1,2] 1"), "end once:\n{stdout}");
}

#[test]
fn exported_option_return_normalizes_null_runs_on_node() {
  if !has_node() {
    eprintln!("skipping node option-return test: no node on PATH");
    return;
  }
  let source = "\
export fn ident(v: Option<Int>) -> Option<Int> = v\n\
\n\
export fn fromFlag(flag: Bool) -> Option<Int> = match flag { true => Some(1), false => None }\n";
  let code = emit(source, false);
  assert!(
    code.contains("?? undefined"),
    "exported Option return must normalise null:\n{code}"
  );
  let stdout = run_node(
    "option-return",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.ident(null) === undefined, m.ident(3) === 3, m.ident(undefined) === undefined);\n\
     console.log(m.fromFlag(false) === undefined, m.fromFlag(true) === 1);\n",
  );
  assert_eq!(
    stdout.matches("true").count(),
    5,
    "null must become undefined at the boundary:\n{stdout}"
  );
}

#[test]
fn derive_codec_diagnoses_unsupported_field_shapes() {
  let cases: &[(&str, &str)] = &[
    (
      "#[derive(Encode, Decode)]\nstruct Bad { m: Map<Int, String> }\n",
      "Map",
    ),
    (
      "#[derive(Encode, Decode)]\nstruct Bad { x: Extern }\n",
      "Extern",
    ),
    (
      "#[derive(Encode, Decode)]\nstruct Bad { x: Unknown }\n",
      "Unknown",
    ),
    (
      "#[derive(Encode, Decode)]\nstruct Bad { f: fn(Int) -> Int }\n",
      "function",
    ),
    (
      "#[derive(Encode)]\nstruct Box<T> { value: T }\n",
      "generic parameter `T`",
    ),
    (
      "struct Inner { a: Int }\n#[derive(Encode, Decode)]\nstruct Bad { inner: Inner }\n",
      "does not derive",
    ),
    (
      "#[derive(Encode)]\nstruct Bad { u: Int | Map<String, Int> }\n",
      "whose encoded form differs",
    ),
  ];
  for (source, needle) in cases {
    let (db, package, file) = module(source);
    let rendered: String = togi_types::module_diagnostics(&db, package, file)
      .iter()
      .map(|d| d.render("m.tg", source))
      .collect();
    assert!(
      rendered.contains("togi/unsupported-derive") && rendered.contains(needle),
      "expected unsupported-derive diagnostic mentioning {needle:?} for:\n{source}\ngot:\n{rendered}"
    );
  }
}

#[test]
fn result_decodes_to_a_result_value_and_round_trips() {
  if !has_node() {
    eprintln!("skipping node result-decode test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Decode, Encode)]\n\
export struct R { r: Result<Int, String> }\n\
export fn list(raw: Unknown) -> Result<Array<Result<Int, String>>, String> =\n  \
  decode::<Array<Result<Int, String>>>(raw)\n";
  let stdout = run_node(
    "result-decode",
    &emit(source, false),
    "import * as m from './m.js';\n\
     const show = (v) => console.log(JSON.stringify(v));\n\
     show(m.R$decode({ r: { ok: true, value: 1 } }));\n\
     show(m.R$decode({ r: { ok: false, error: 'boom' } }));\n\
     show(m.R$decode(m.R$encode({ r: { ok: false, error: 'boom' } })));\n\
     show(m.R$decode({ r: { ok: true, value: 'x' } }).ok);\n\
     show(m.R$decode({ r: { ok: false, error: 1 } }).ok);\n\
     show(m.R$decode({ r: { value: 1 } }).ok);\n\
     show(m.list([{ ok: true, value: 5 }, { ok: false, error: 'e' }]));\n",
  );
  assert_eq!(stdout.lines().collect::<Vec<_>>(), [
    r#"{"ok":true,"value":{"r":{"ok":true,"value":1}}}"#,
    r#"{"ok":true,"value":{"r":{"ok":false,"error":"boom"}}}"#,
    r#"{"ok":true,"value":{"r":{"ok":false,"error":"boom"}}}"#,
    "false",
    "false",
    "false",
    r#"{"ok":true,"value":[{"ok":true,"value":5},{"ok":false,"error":"e"}]}"#,
  ]);
}

#[test]
fn union_decode_accepts_only_its_members() {
  if !has_node() {
    eprintln!("skipping node union-decode test: no node on PATH");
    return;
  }
  let source = "\
type Align = 'left' | 'it\\'s' | 200 | true\n\
export fn align(raw: Unknown) -> Result<Align, String> = decode::<Align>(raw)\n\
export fn mixed(raw: Unknown) -> Result<Int | String | Array<Int>, String> =\n  \
  decode::<Int | String | Array<Int>>(raw)\n\
export fn nested(raw: Unknown) -> Result<{ size: Option<'s' | 'm'> }, String> =\n  \
  decode::<{ size: Option<'s' | 'm'> }>(raw)\n";
  let stdout = run_node(
    "union-decode",
    &emit(source, false),
    "import * as m from './m.js';\n\
     const show = (...vs) => console.log(vs.map((v) => JSON.stringify(v)).join(' '));\n\
     show(...['left', \"it's\", 200, true].map((v) => m.align(v).value));\n\
     show(...['Left', 42, false, null, undefined, {}].map((v) => m.align(v).ok));\n\
     show(m.align(42));\n\
     show(...[1, 'a', [1, 2]].map((v) => m.mixed(v).value));\n\
     show(...[true, 1.5, ['a'], null].map((v) => m.mixed(v).ok));\n\
     show(m.mixed(true));\n\
     show(...[{ size: 's' }, {}, { size: 'xl' }].map((v) => m.nested(v).ok));\n",
  );
  assert_eq!(stdout.lines().collect::<Vec<_>>(), [
    r#""left" "it's" 200 true"#,
    "false false false false false false",
    r#"{"ok":false,"error":"expected 'left' | 'it\\'s' | 200 | true to be 'left' | 'it\\'s' | 200 | true"}"#,
    r#"1 "a" [1,2]"#,
    "false false false false",
    r#"{"ok":false,"error":"expected Int | String | Array<Int> to be Int | String | Array<Int>"}"#,
    "true true false",
  ]);
}
