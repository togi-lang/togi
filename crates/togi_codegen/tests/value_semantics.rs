//! ADR-0006/ADR-0024 value semantics: writes (fields, indexes and
//! mutating collection methods) need a `let mut` root,
//! and binding or assigning a collection read from an existing
//! binding copies it, so mutating the source never leaks into the
//! alias. Fresh literals stay uncopied.

mod common;

use std::{env, fs, path::PathBuf, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn node_path() -> PathBuf {
  if let Some(paths) = env::var_os("PATH") {
    for dir in env::split_paths(&paths) {
      let candidate = dir.join("node");
      if candidate.is_file() {
        return candidate;
      }
    }
  }
  panic!(
    "node is not on PATH: this harness runs emitted JavaScript with node; \
     install Node.js or run the tests through the nix dev shell (`nix develop`)"
  );
}

fn diagnostics(source: &str) -> Vec<togi_db::Diagnostic> {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  togi_types::module_diagnostics(&db, package, file)
}

fn compile_and_run(case: &str, source: &str) -> String {
  let diags = diagnostics(source);
  assert!(
    diags.is_empty(),
    "{case} must compile cleanly, got:\n{}",
    diags
      .iter()
      .map(|d| d.render("main.tg", source))
      .collect::<Vec<_>>()
      .join("\n")
  );
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted
    .code
    .unwrap_or_else(|| panic!("{case} must emit code"));
  let dir = env::temp_dir().join(format!(
    "togi-value-semantics-{case}-{}",
    std::process::id()
  ));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let js_path = dir.join("main.js");
  fs::write(&js_path, &code).unwrap();
  let output = Command::new(node_path()).arg(&js_path).output().unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).expect("node stdout is UTF-8")
}

fn assert_immutable(source: &str) {
  let diags = diagnostics(source);
  assert!(
    diags
      .iter()
      .any(|d| d.code() == togi_db::ASSIGN_TO_IMMUTABLE_CODE),
    "expected togi/assign-to-immutable for {source:?}, got: {}",
    diags
      .iter()
      .map(|d| format!("{}: {}", d.code(), d.message()))
      .collect::<Vec<_>>()
      .join("; ")
  );
}

#[test]
fn mutating_method_on_immutable_binding_is_rejected() {
  for source in [
    "let xs = [1, 2]\nlet _ = xs.push(3)\n",
    "let m: Map<String, Int> = Map::new()\nlet _ = m.set('a', 1)\n",
    "let s: Set<Int> = Set::new()\nlet _ = s.add(1)\n",
    "fn f(xs: Array<Int>) -> Int = xs.pop().unwrapOr(0)\nconsole.log(f([1]))\n",
  ] {
    let diags = diagnostics(source);
    assert!(
      diags
        .iter()
        .any(|d| d.code() == togi_db::ASSIGN_TO_IMMUTABLE_CODE),
      "expected togi/assign-to-immutable for {source:?}, got: {}",
      diags
        .iter()
        .map(|d| format!("{}: {}", d.code(), d.message()))
        .collect::<Vec<_>>()
        .join("; ")
    );
  }
}

#[test]
fn tail_if_without_else_in_inferred_unit_closure_runs() {
  // The tail `if` of an inferred-`()` closure discards its value:
  // taken and untaken paths both run cleanly.
  let stdout = compile_and_run(
    "tail-if-unit",
    "fn f(flag: Bool) {\n  let onKey = () => { if flag { console.log('pressed') } }\n  onKey()\n}\nf(true)\nf(false)\nconsole.log('done')\n",
  );
  assert_eq!(stdout.trim(), "pressed\ndone");
}

#[test]
fn mutating_method_on_mut_binding_is_allowed() {
  let stdout = compile_and_run(
    "mut-push",
    "let mut xs = [1, 2]\nlet _ = xs.push(3)\nconsole.log(xs.length)\n",
  );
  assert_eq!(stdout.trim(), "3");
}

#[test]
fn aliased_array_binding_copies_on_bind() {
  let stdout = compile_and_run(
    "alias-array",
    "let mut a = [1, 2]\nlet b = a\nlet _ = a.push(3)\nconsole.log(b.length)\nconsole.log(a.length)\n",
  );
  assert_eq!(stdout, "2\n3\n");
}

#[test]
fn aliased_map_and_set_bindings_copy_on_bind() {
  let stdout = compile_and_run(
    "alias-map-set",
    "let mut m: Map<String, Int> = Map::new()\nlet m2 = m\nlet _ = m.set('a', 1)\nconsole.log(m2.size)\nconsole.log(m.size)\nlet mut s: Set<Int> = Set::new()\nlet s2 = s\nlet _ = s.add(1)\nconsole.log(s2.size)\nconsole.log(s.size)\n",
  );
  assert_eq!(stdout, "0\n1\n0\n1\n");
}

#[test]
fn builtin_new_with_initial_entries_and_items_runs() {
  // `Map::new(entries)` / `Set::new(items)` emit
  // `new Map(entries)` / `new Set(items)`; the empty forms emit
  // `new Map()` / `new Set()`.
  let stdout = compile_and_run(
    "builtin-new-entries",
    "let m = Map::new([('a', 1), ('b', 2)])\n\
     console.log(m.size)\n\
     console.log(m.get('a').unwrapOr(0))\n\
     console.log(m.get('b').unwrapOr(0))\n\
     let s = Set::new([1, 2, 3])\n\
     console.log(s.size)\n\
     console.log(s.has(2))\n\
     let emptyMap: Map<String, Int> = Map::new()\n\
     console.log(emptyMap.size)\n\
     let emptySet: Set<Int> = Set::new()\n\
     console.log(emptySet.size)\n",
  );
  assert_eq!(stdout, "2\n1\n2\n3\ntrue\n0\n0\n");
}

#[test]
fn builtin_new_piped_entries_and_items_run() {
  // Piping into `Map::new` / `Set::new` emits `new Map(lhs)` /
  // `new Set(lhs)` directly, carrying the piped entries/items.
  let stdout = compile_and_run(
    "builtin-new-pipe",
    "let m = [('a', 1)] |> Map::new\n\
     console.log(m.get('a').unwrapOr(0))\n\
     let s = [1, 2] |> Set::new\n\
     console.log(s.size)\n",
  );
  assert_eq!(stdout, "1\n2\n");
}

#[test]
fn aliased_record_binding_copies_on_bind() {
  // ADR-0006 records half (ACS 30): `let s = r` copies, so mutating
  // `r` afterwards leaves `s` alone.
  let stdout = compile_and_run(
    "alias-record",
    "let mut r = { x: 1 }\nlet s = r\nr.x = 2\nconsole.log(s.x)\nconsole.log(r.x)\n",
  );
  assert_eq!(stdout, "1\n2\n");
}

#[test]
fn aliased_record_assignment_copies() {
  let stdout = compile_and_run(
    "alias-record-assign",
    "let mut r = { x: 1 }\nlet mut s = { x: 0 }\ns = r\nr.x = 2\nconsole.log(s.x)\nconsole.log(r.x)\n",
  );
  assert_eq!(stdout, "1\n2\n");
}

#[test]
fn aliased_struct_binding_copies_on_bind() {
  // A struct is a nominal record: binding it copies the object.
  let stdout = compile_and_run(
    "alias-struct",
    "struct Point { x: Int, y: Int }\nlet mut p = Point { x: 1, y: 2 }\nlet s = p\np.x = 9\nconsole.log(s.x)\nconsole.log(p.x)\n",
  );
  assert_eq!(stdout, "1\n9\n");
}

#[test]
fn inner_shadowing_let_does_not_corrupt_outer_mut() {
  // R2-4: an inner immutable `let xs` must not leak its
  // immutability to the outer `let mut xs` after the block exits.
  let stdout = compile_and_run(
    "shadow-outer-mut",
    "fn f() -> Int {\n  let mut xs = [1, 2]\n  let n = if true {\n    let xs = [9]\n    xs.length\n  } else {\n    0\n  }\n  let _ = xs.push(3)\n  xs.length\n}\nconsole.log(f())\n",
  );
  assert_eq!(stdout.trim(), "3");
}

#[test]
fn inner_mut_let_does_not_leak_to_outer_immutable() {
  // R2-4: an inner `let mut xs` must not make the outer immutable
  // `let xs` mutable after the block exits.
  let diags = diagnostics(
    "fn f() -> Int {\n  let xs = [1, 2]\n  let n = if true {\n    let mut xs = [9]\n    xs.push(10)\n    xs.length\n  } else {\n    0\n  }\n  xs.push(3)\n}\n",
  );
  assert!(
    diags
      .iter()
      .any(|d| d.code() == togi_db::ASSIGN_TO_IMMUTABLE_CODE),
    "expected togi/assign-to-immutable, got: {}",
    diags
      .iter()
      .map(|d| format!("{}: {}", d.code(), d.message()))
      .collect::<Vec<_>>()
      .join("; ")
  );
}

#[test]
fn sibling_closures_do_not_share_param_mutability() {
  // R2-4: a mutating closure parameter is fine; its immutable
  // sibling (same parameter name) is still rejected.
  let stdout = compile_and_run(
    "sibling-closures-ok",
    "let f = (mut xs: Array<Int>) => xs.push(1)\nlet g = (xs: Array<Int>) => xs.length\nconsole.log(f([1]))\nconsole.log(g([1, 2]))\n",
  );
  assert_eq!(stdout, "2\n2\n");
  let diags = diagnostics(
    "let f = (mut xs: Array<Int>) => xs.push(1)\nlet g = (xs: Array<Int>) => xs.push(2)\n",
  );
  assert!(
    diags
      .iter()
      .any(|d| d.code() == togi_db::ASSIGN_TO_IMMUTABLE_CODE),
    "expected togi/assign-to-immutable, got: {}",
    diags
      .iter()
      .map(|d| format!("{}: {}", d.code(), d.message()))
      .collect::<Vec<_>>()
      .join("; ")
  );
}

#[test]
fn mut_parameter_does_not_clobber_the_caller() {
  // Finding #10: a `mut` collection parameter is copied on entry.
  let stdout = compile_and_run(
    "mut-param-clobber",
    "fn clobber(mut xs: Array<Int>) -> Int {\n  xs.push(9)\n  xs.length\n}\nlet mut a = [1]\nconsole.log(clobber(a))\nconsole.log(a.length)\n",
  );
  assert_eq!(stdout, "2\n1\n");
}

#[test]
fn js_array_parameter_is_a_live_reference() {
  // ADR-0024 / ACS 32: a `JsArray` parameter is never copied on
  // entry or aliasing — the caller observes the push (contrast
  // `mut_parameter_does_not_clobber_the_caller` for `Array`).
  let stdout = compile_and_run(
    "js-array-live-reference",
    "export fn pushOne(a: JsArray<Int>) -> Int with Js {\n  a.push(9)\n  a.length\n}\nlet xs: JsArray<Int> = [1]\nconsole.log(pushOne(xs))\nconsole.log(xs.length)\n",
  );
  assert_eq!(stdout, "2\n2\n");
}

#[test]
fn to_js_result_is_a_copy() {
  // ADR-0024 / ACS 34: `xs.toJs()` copies, so pushing the result
  // does not grow `xs`.
  let stdout = compile_and_run(
    "tojs-copy",
    "export fn go() -> Int with Js {\n  let xs = [1, 2]\n  let ys = xs.toJs()\n  ys.push(3)\n  xs.length * 10 + ys.length\n}\nconsole.log(go())\n",
  );
  assert_eq!(stdout, "23\n");
}

#[test]
fn array_from_copies_and_from_js_unchecked_aliases() {
  // ADR-0024 / ACS 34: `Array::from` copies (the source length is
  // unchanged by the copy's push) and
  // `unsafe { Array::fromJsUnchecked(...) }` aliases (the push is
  // visible through the source).
  let stdout = compile_and_run(
    "array-from-unchecked",
    "export fn go(a: JsArray<Int>) -> Int with Js {\n  let mut copy = Array::from(a)\n  copy.push(9)\n  let before = a.length\n  let mut aliased = unsafe { Array::fromJsUnchecked(a) }\n  aliased.push(9)\n  before * 10 + a.length\n}\nlet xs: JsArray<Int> = [1]\nconsole.log(go(xs))\n",
  );
  assert_eq!(stdout, "12\n");
}

#[test]
fn array_from_with_mapper_applies_it() {
  // `Array::from(source, map)` runs the real `Array.from`: a
  // string source maps its characters with their indexes.
  let stdout = compile_and_run(
    "array-from-mapper",
    "export fn go() -> String with Js {\n  let letters = Array::from('ab', (c: String, i: Int) => `${c}${i}`)\n  let doubled = Array::from([1, 2], (n: Int, i: Int) => n * 10 + i)\n  letters.join(',') + '/' + doubled.join(',')\n}\nconsole.log(go())\n",
  );
  assert_eq!(stdout, "a0,b1/10,21\n");
}

#[test]
fn map_conversions_copy_and_alias() {
  // ADR-0024: the `Map` twins of the array conversions —
  // `toJs()` and `Map::from` copy, `Map::fromJsUnchecked` aliases.
  let stdout = compile_and_run(
    "map-conversions",
    "export fn go() -> Int with Js {\n  let mut base = Map::new()\n  base.set('a', 1)\n  let m = base.toJs()\n  let mut copy = Map::from(m)\n  copy.set('b', 2)\n  let before = m.size\n  let mut aliased = unsafe { Map::fromJsUnchecked(m) }\n  aliased.set('c', 3)\n  before * 10 + m.size\n}\nconsole.log(go())\n",
  );
  assert_eq!(stdout, "12\n");
}

#[test]
fn mut_struct_parameter_does_not_clobber_the_caller() {
  // Ember MEDIUM: a `mut` struct parameter copies on entry like an
  // anonymous record parameter, so field assignment inside the
  // callee never leaks into the caller's struct.
  let stdout = compile_and_run(
    "mut-struct-param-clobber",
    "struct Point { x: Int, y: Int }\nfn bump(mut p: Point) -> Int {\n  p.x = 9\n  p.x\n}\nlet mut p = Point { x: 1, y: 2 }\nconsole.log(bump(p))\nconsole.log(p.x)\n",
  );
  assert_eq!(stdout, "9\n1\n");
}

#[test]
fn mut_record_parameter_does_not_clobber_the_caller() {
  // Twin of the struct case: an anonymous record `mut` parameter
  // already copies on entry.
  let stdout = compile_and_run(
    "mut-record-param-clobber",
    "fn bump(mut p: { x: Int }) -> Int {\n  p.x = 9\n  p.x\n}\nlet mut p = { x: 1 }\nconsole.log(bump(p))\nconsole.log(p.x)\n",
  );
  assert_eq!(stdout, "9\n1\n");
}

#[test]
fn docs_bindings_example_matches_shipped_copy_semantics() {
  // `let alias = counter` copies the record, so mutating `counter`
  // leaves `alias.value` at 0; the array alias likewise stays
  // length 1, while the closure updating the `tally` cell prints 1.
  let stdout = compile_and_run(
    "docs-bindings-example",
    "let mut counter = { value: 0 }\nlet alias = counter\ncounter.value = 2\nconsole.log(alias.value)\nlet mut xs = [1]\nlet ys = xs\nxs.push(2)\nconsole.log(ys.length)\nlet tally = Ref::new(0)\nlet bump = () => {\n  tally.update(n => n + 1)\n}\nbump()\nconsole.log(tally.get())\n",
  );
  assert_eq!(stdout, "0\n1\n1\n");
}

#[test]
fn function_result_alias_does_not_leak_to_the_source() {
  // Finding #10: `let b = id(a)` copies the returned collection,
  // so mutating `a` afterwards leaves `b` alone.
  let stdout = compile_and_run(
    "function-result-alias",
    "fn id(xs: Array<Int>) -> Array<Int> = xs\nlet mut a = [1]\nlet b = id(a)\nlet _ = a.push(2)\nconsole.log(b.length)\n",
  );
  assert_eq!(stdout.trim(), "1");
}

#[test]
fn some_payload_alias_does_not_leak_through_unwrap_or() {
  // Finding #10: `Some(a)` payloads alias `a`, but binding the
  // `unwrapOr` result copies it, so mutating `a` leaves `b` alone.
  let stdout = compile_and_run(
    "some-unwrap-alias",
    "let mut a = [1]\nlet opt = Some(a)\nlet b = opt.unwrapOr([])\nlet _ = a.push(2)\nconsole.log(b.length)\n",
  );
  assert_eq!(stdout.trim(), "1");
}

#[test]
fn extern_unwrap_or_binding_aliases_the_extern_value() {
  // Pinned behavior for the recorded-classification clone check:
  // `unwrapOr` on a nullable `Extern` receiver is recorded as the
  // intrinsic, but its result type is `Extern` (not a collection
  // type), so binding it does not copy — mutating the bound value
  // still aliases the extern source. (A togi `Option<Array<_>>`
  // receiver records the same intrinsic with an `Array` result
  // type and does copy: `some_payload_alias_does_not_leak_…`.)
  let stdout = compile_and_run(
    "extern-unwrap-alias",
    "let src = JSON.parse('[1]')\nlet b = src.unwrapOr([])\nlet _ = b.push(2)\nconsole.log(src.length)\n",
  );
  assert_eq!(stdout.trim(), "2");
}

#[test]
fn struct_field_collection_copies_on_construction() {
  // P0: `Holder { xs: s_arr }` must not alias `s_arr`.
  let stdout = compile_and_run(
    "struct-field-alias",
    "struct Holder { xs: Array<Int> }\nlet mut s_arr = [1, 2]\nlet h = Holder { xs: s_arr }\nlet _ = s_arr.push(3)\nconsole.log(h.xs.length)\nconsole.log(s_arr.length)\n",
  );
  assert_eq!(stdout, "2\n3\n");
}

#[test]
fn tuple_and_array_elements_copy_on_construction() {
  // P0: `let t = (a, a)` copies both slots; `[a]` does too.
  let stdout = compile_and_run(
    "tuple-element-alias",
    "let mut a = [1, 2]\nlet t = (a, a)\nlet arr = [a]\nlet _ = a.push(3)\nconsole.log(t.0.length)\nconsole.log(t.1.length)\nconsole.log(arr[0].length)\n",
  );
  assert_eq!(stdout, "2\n2\n2\n");
}

#[test]
fn map_and_set_struct_fields_copy_on_construction() {
  let stdout = compile_and_run(
    "struct-map-set-alias",
    "struct Bag { m: Map<String, Int>, s: Set<Int> }\nlet mut m: Map<String, Int> = Map::new()\nlet mut s: Set<Int> = Set::new()\nlet bag = Bag { m: m, s: s }\nlet _ = m.set('a', 1)\nlet _ = s.add(1)\nconsole.log(bag.m.size)\nconsole.log(bag.s.size)\nconsole.log(m.size)\nconsole.log(s.size)\n",
  );
  assert_eq!(stdout, "0\n0\n1\n1\n");
}

/// Multi-file variant of `compile_and_run`: emits every file in the
/// package to a temp dir and runs the entry module.
fn compile_and_run_multi(case: &str, files: &[(&str, &str)], entry: &str) -> String {
  let db = Database::default();
  let sources: Vec<SourceFile> = files
    .iter()
    .map(|(name, source)| {
      SourceFile::new(&db, (*name).to_owned(), (*source).to_owned(), FileKind::Tg)
    })
    .collect();
  let package = Package::new(&db, String::new(), sources.clone());
  for file in &sources {
    let name = file.path(&db).to_owned();
    let diags = togi_types::module_diagnostics(&db, package, *file);
    assert!(
      diags.is_empty(),
      "{case}: {name} must compile cleanly, got:\n{}",
      diags
        .iter()
        .map(|d| d.render(&name, file.text(&db)))
        .collect::<Vec<_>>()
        .join("\n")
    );
  }
  let dir = env::temp_dir().join(format!(
    "togi-value-semantics-multi-{case}-{}",
    std::process::id()
  ));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  for file in &sources {
    let code = togi_codegen::emit_js(&db, package, *file)
      .code
      .unwrap_or_else(|| panic!("{case}: {} must emit code", file.path(&db)));
    let js_name = file.path(&db).trim_end_matches(".tg").to_owned() + ".js";
    let js_path = dir.join(&js_name);
    if let Some(parent) = js_path.parent() {
      fs::create_dir_all(parent).unwrap();
    }
    fs::write(&js_path, &code).unwrap();
  }
  let output = Command::new(node_path())
    .arg(dir.join(entry.trim_end_matches(".tg").to_owned() + ".js"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).expect("node stdout is UTF-8")
}

#[test]
fn same_name_newtype_param_is_not_copied() {
  // HIGH-1: a local one-field newtype sharing its bare name with an
  // imported plain-object struct must not be record-copied.
  let stdout = compile_and_run_multi(
    "same-name-newtype",
    &[
      ("shapes.tg", "export struct Point { x: Int, y: Int }\n"),
      (
        "main.tg",
        "import * as shapes from './shapes.tg'\nstruct Point(Int)\nfn show(mut p: Point) -> Point {\n  let origin = shapes.Point { x: 0, y: 0 }\n  p\n}\nconsole.log(show(Point(3)))\nconsole.log(shapes.Point { x: 1, y: 2 }.x)\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(stdout, "3\n1\n");
}

#[test]
fn same_name_enum_param_is_not_copied() {
  // HIGH-1 (enum twin): a local enum sharing its bare name with an
  // imported plain-object struct must not be record-copied.
  let stdout = compile_and_run_multi(
    "same-name-enum",
    &[
      ("shapes.tg", "export struct Point { x: Int, y: Int }\n"),
      (
        "main.tg",
        "import * as shapes from './shapes.tg'\nenum Point {\n  Dot,\n  Line { n: Int },\n}\nfn show(mut p: Point) -> Point {\n  let origin = shapes.Point { x: 0, y: 0 }\n  p\n}\nconsole.log(show(Dot))\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(stdout, "Dot\n");
}

#[test]
fn aliased_and_qualified_record_params_copy() {
  // MED: a written alias (`type P = Point`) and a qualified written
  // type (`shapes.Point`) resolve to the same plain-object struct
  // identity as the bare name.
  let stdout = compile_and_run_multi(
    "alias-qualified-param",
    &[
      ("shapes.tg", "export struct Point { x: Int, y: Int }\n"),
      (
        "main.tg",
        "import * as shapes from './shapes.tg'\ntype P = shapes.Point\nfn bumpAlias(mut p: P) -> Int {\n  p.x = 9\n  p.x\n}\nfn bumpQualified(mut p: shapes.Point) -> Int {\n  p.x = 9\n  p.x\n}\nlet mut a = shapes.Point { x: 1, y: 2 }\nlet mut b = shapes.Point { x: 1, y: 2 }\nconsole.log(bumpAlias(a))\nconsole.log(bumpQualified(b))\nconsole.log(a.x)\nconsole.log(b.x)\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(stdout, "9\n9\n1\n1\n");
}

#[test]
fn closure_and_local_fn_mut_params_copy_on_entry() {
  // HIGH-2: arrow closures and local `fn`s copy `mut` parameters on
  // entry like top-level functions.
  let stdout = compile_and_run(
    "closure-localfn-mut-param",
    "struct Point { x: Int, y: Int }\nlet bumpClosure = (mut p: Point) => {\n  p.x = 9\n}\nbumpClosure(Point { x: 1, y: 2 })\nlet mut p = Point { x: 1, y: 2 }\nbumpClosure(p)\nconsole.log(p.x)\nfn outer() -> Int {\n  fn bump(mut q: Point) -> Int {\n    q.x = 9\n    q.x\n  }\n  let mut r = Point { x: 1, y: 2 }\n  let _ = bump(r)\n  r.x\n}\nconsole.log(outer())\nlet f = (mut xs: Array<Int>) => xs.push(9)\nlet mut a = [1]\nconsole.log(f(a))\nconsole.log(a.length)\n",
  );
  assert_eq!(stdout, "1\n1\n2\n1\n");
}

#[test]
fn untyped_mut_closure_param_does_not_clobber_the_caller() {
  // Untyped `mut` closure parameters still copy on entry when the
  // inferred parameter type is a record/struct (or, mut-only, a
  // collection): the copy keys on the inferred type, not only on a
  // written annotation.
  let stdout = compile_and_run(
    "untyped-mut-closure-param",
    "let mut p = { x: 1 }\nlet g = (mut q) => { q.x = 9 }\ng(p)\nconsole.log(p.x)\nstruct Point { x: Int, y: Int }\nlet h = (mut r) => { r.x = 9 }\nlet mut pt = Point { x: 1, y: 2 }\nh(pt)\nconsole.log(pt.x)\nlet f = (mut xs) => xs.push(9)\nlet mut a = [1]\nconsole.log(f(a))\nconsole.log(a.length)\n",
  );
  assert_eq!(stdout, "1\n1\n2\n1\n");
}

#[test]
fn writes_through_plain_record_params_are_rejected() {
  // ADR-0006: a plain parameter cannot be written. (Until 2026-12 this
  // was legal and changed a local copy.)
  let point = "struct Point { x: Int, y: Int }\n";
  for source in [
    "fn bump(p: Point) -> Int {\n  p.x = 9\n  p.x\n}\n",
    "fn bump(p: { x: Int }) -> Int {\n  p.x = 9\n  p.x\n}\n",
    "let bump = (p: Point) => {\n  p.x = 9\n}\n",
  ] {
    assert_immutable(&format!("{point}{source}"));
  }
}

#[test]
fn mut_record_params_copy_on_entry() {
  // HIGH-3: a `mut` record/struct parameter is a local copy, for
  // top-level fns and closures alike.
  let stdout = compile_and_run(
    "mut-record-param",
    "struct Point { x: Int, y: Int }\nfn bump(mut p: Point) -> Int {\n  p.x = 9\n  p.x\n}\nlet p = Point { x: 1, y: 2 }\nconsole.log(bump(p))\nconsole.log(p.x)\nfn bumpAnon(mut p: { x: Int }) -> Int {\n  p.x = 9\n  p.x\n}\nlet q = { x: 1 }\nconsole.log(bumpAnon(q))\nconsole.log(q.x)\nlet bumpClosure = (mut p: Point) => {\n  p.x = 9\n}\nlet r = Point { x: 1, y: 2 }\nbumpClosure(r)\nconsole.log(r.x)\n",
  );
  assert_eq!(stdout, "9\n1\n9\n1\n1\n");
}

#[test]
fn ref_update_clones_closure_result() {
  // MED: `Ref::update` clones the closure result like `set`, so the
  // cell never aliases the value the closure returned.
  let stdout = compile_and_run(
    "ref-update-clone",
    "struct Point { x: Int, y: Int }\nlet r = Ref::new(Point { x: 1, y: 2 })\nlet mut ext = Point { x: 5, y: 6 }\nr.update((old) => ext)\next.x = 9\nconsole.log(r.get().x)\n",
  );
  assert_eq!(stdout.trim(), "5");
}

#[test]
fn handler_clause_params_copy_on_entry() {
  // HIGH-1: handler-clause params copy on entry like `mut`
  // fn params, for records and collections. Params here are
  // unannotated, so the body-use fallback decides the shape.
  let stdout = compile_and_run(
    "handler-param-copy",
    "struct Point { x: Int, y: Int }\neffect Bump { fn bump(p: Point) -> Int }\nlet mut p = Point { x: 1, y: 2 }\nconsole.log(handle bump(p) {\n  bump(mut q) => {
  q.x = 9
  q.x
}\n})\nconsole.log(p.x)\neffect PushAll { fn pushAll(ys: Array<Int>) -> Int }\nlet mut ys = [1]\nconsole.log(handle pushAll(ys) {\n  pushAll(mut zs) => {
  zs.push(9)
  zs.length
}\n})\nconsole.log(ys.length)\n",
  );
  assert_eq!(stdout, "9\n1\n2\n1\n");
}

#[test]
fn handler_clause_immutable_param_rejects_mutating_call() {
  // MED: an immutable handler-clause param rejects mutating calls
  // like an immutable fn param (handler params declared without
  // `mut` are immutable; `mut` ones copy on entry, see above).
  let diags = diagnostics(
    "effect BumpArr { fn bump(ys: Array<Int>) -> Int }\nlet mut a = [1]\nlet _ = handle bump(a) {\n  bump(ys: Array<Int>) => ys.push(9)\n}\n",
  );
  assert!(
    diags
      .iter()
      .any(|d| d.code() == togi_db::ASSIGN_TO_IMMUTABLE_CODE),
    "expected togi/assign-to-immutable, got: {}",
    diags
      .iter()
      .map(|d| format!("{}: {}", d.code(), d.message()))
      .collect::<Vec<_>>()
      .join("; ")
  );
}

#[test]
fn option_result_combinator_params_copy_on_entry() {
  // HIGH-2: inlined Option/Result combinator closures copy their
  // `mut` parameter on entry, so mutating it never clobbers the receiver's payload.
  let stdout = compile_and_run(
    "combinator-param-copy",
    "struct Point { x: Int, y: Int }\nlet opt = Some(Point { x: 1, y: 2 })\nlet _ = opt.map((mut q) => {
  q.x = 9
  q.x
})\nconsole.log(opt.unwrapOr(Point { x: 0, y: 0 }).x)\nlet arrOpt = Some([1, 2])\nlet _ = arrOpt.map((mut xs) => xs.push(9))\nconsole.log(arrOpt.unwrapOr([]).length)\nstruct Holder { x: Int }\nlet res: Result<Point, String> = Ok(Point { x: 3, y: 4 })\nlet _ = res.map((mut q) => {
  q.x = 9
  q.x
})\nconsole.log(res.unwrapOr(Point { x: 0, y: 0 }).x)\nlet resArr: Result<Array<Int>, String> = Ok([5])\nlet _ = resArr.map((mut xs) => xs.push(9))\nconsole.log(resArr.unwrapOr([]).length)\n",
  );
  assert_eq!(stdout, "1\n2\n3\n1\n");
}

#[test]
fn pattern_param_and_destructured_record_bindings_copy() {
  // HIGH-3: pattern parameters and destructuring bindings of
  // record/struct values copy on bind like aliasing bindings.
  let stdout = compile_and_run(
    "pattern-param-copy",
    "struct Point { x: Int, y: Int }\nfn card({ mut p }: { p: Point }) -> Int {\n  p.x = 9\n  p.x\n}\nlet props = { p: Point { x: 1, y: 2 } }\nconsole.log(card(props))\nconsole.log(props.p.x)\nlet { mut p } = props\np.x = 7\nconsole.log(props.p.x)\n",
  );
  assert_eq!(stdout, "9\n1\n1\n");
}

#[test]
fn imported_handler_clause_params_copy_on_entry() {
  // S4 round-2 HIGH: a handler-clause param whose written type is an
  // imported, qualified, or aliased plain-object struct copies on
  // entry like a same-module one (the written-type fallback resolves
  // through imports/aliases to the declaration identity), while an
  // imported one-field newtype does not copy.
  let stdout = compile_and_run_multi(
    "handler-imported-struct-param",
    &[
      (
        "shapes.tg",
        "export struct Point { x: Int, y: Int }\nexport struct Wrap(Int)\n",
      ),
      (
        "main.tg",
        "import { Point, Wrap } from './shapes.tg'\nimport * as shapes from './shapes.tg'\ntype P = shapes.Point\neffect Bump { fn bump(p: Point) -> Int }\neffect WrapIt { fn wrapIt(w: Wrap) -> Wrap }\nlet mut a = Point { x: 1, y: 2 }\nconsole.log(handle bump(a) {\n  bump(mut q: Point) => {\n    q.x = 9\n    q.x\n  }\n})\nconsole.log(a.x)\nlet mut b = shapes.Point { x: 1, y: 2 }\nconsole.log(handle bump(b) {\n  bump(mut q: shapes.Point) => {\n    q.x = 9\n    q.x\n  }\n})\nconsole.log(b.x)\nlet mut c = shapes.Point { x: 1, y: 2 }\nconsole.log(handle bump(c) {\n  bump(mut q: P) => {\n    q.x = 9\n    q.x\n  }\n})\nconsole.log(c.x)\nconsole.log(handle wrapIt(Wrap(3)) {\n  wrapIt(w: Wrap) => w\n})\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(stdout, "9\n1\n9\n1\n9\n1\n3\n");
}

#[test]
fn or_pattern_record_bindings_copy() {
  // S4 round-2 MED: an or-pattern record binding copies like the
  // single-bind branch, so mutating it leaves the subject alone.
  // S6b: the second element is a deliberate dynamic hole
  // (`JSON.parse('1')`, typed `Extern`) rather than the literal `1`
  // it was — a literal joins `Point`/`Int` to `Unknown`, S6b stores
  // that type, and field access on `Unknown` is rejected. The
  // `Extern` leaf stays uninformed, so the body-use fallback this
  // test exercises still decides the copy; `first` (read-only,
  // never field-assigned) aliases the subject's element.
  let stdout = compile_and_run(
    "or-pattern-record-copy",
    "struct Point { x: Int, y: Int }\nlet pair = [Point { x: 1, y: 2 }, JSON.parse('1')]\nlet [first, _] = pair else { panic('len') }\nlet result = match pair {\n  [mut p, 1] | [mut p, 2] => {\n    p.x = 9\n    p.x\n  }\n  _ => 0\n}\nconsole.log(result)\nconsole.log(first.x)\n",
  );
  assert_eq!(stdout, "9\n1\n");
}

#[test]
fn reexported_namespace_handler_params_copy_on_entry() {
  // S4 round-3 HIGH: a named import of a namespace re-export
  // (`import { shapes as sp } from './barrel.tg'`, barrel:
  // `export * as shapes from './shapes.tg'`) expands into
  // `written_ref_kinds` candidates like a direct namespace import,
  // renamed and unrenamed alike, so a handler param written
  // `sp.Point`/`shapes.Point` copies on entry.
  let stdout = compile_and_run_multi(
    "reexported-namespace-handler-param",
    &[
      ("shapes.tg", "export struct Point { x: Int, y: Int }\n"),
      ("barrel.tg", "export * as shapes from './shapes.tg'\n"),
      (
        "main.tg",
        "import { shapes as sp } from './barrel.tg'\nimport { shapes } from './barrel.tg'\neffect Bump { fn bump(p: sp.Point) -> Int }\neffect Bump2 { fn bump2(p: shapes.Point) -> Int }\nlet mut a = sp.Point { x: 1, y: 2 }\nconsole.log(handle bump(a) {\n  bump(mut q: sp.Point) => {\n    q.x = 9\n    q.x\n  }\n})\nconsole.log(a.x)\nlet mut b = shapes.Point { x: 1, y: 2 }\nconsole.log(handle bump2(b) {\n  bump2(mut q: shapes.Point) => {\n    q.x = 9\n    q.x\n  }\n})\nconsole.log(b.x)\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(stdout, "9\n1\n9\n1\n");
}

#[test]
fn uninformed_pattern_leaves_copy_in_let_and_if_let() {
  // S4 round-3 MED: an uninformed pattern leaf (a record element of
  // a heterogeneous array subject) falls back to how the enclosing
  // body uses it in `let` (following statements) and `if let`
  // (then-branch) too, not only in match arms. S6b: the dynamic
  // second element is `JSON.parse('1')` (`Extern`, uninformed but
  // field-accessible) instead of a literal `1` (joins to `Unknown`,
  // which S6b stores and rejects field access on); the subject is
  // read back through the read-only `first`/`first2` leaves.
  let stdout = compile_and_run(
    "uninformed-pattern-let-iflet",
    "struct Point { x: Int, y: Int }\nlet pair = [Point { x: 1, y: 2 }, JSON.parse('1')]\nlet [first, _] = pair else { panic('len') }\nlet [mut q, 1] = pair else { panic('len') }\nq.x = 8\nconsole.log(first.x)\nlet pair2 = [Point { x: 1, y: 2 }, JSON.parse('1')]\nlet [first2, _] = pair2 else { panic('len') }\nif let [mut p, 1] | [mut p, 2] = pair2 {\n  p.x = 7\n}\nconsole.log(first2.x)\n",
  );
  assert_eq!(stdout, "1\n1\n");
}

#[test]
fn writes_to_a_top_level_pattern_name_in_a_fn_are_rejected() {
  // ADR-0006: a write is legal only in the body that declares the name,
  // so a `fn` cannot write through a top-level binding, `mut` or not.
  // (Until 2026-12 this was legal.)
  let source = |name: &str| {
    format!(
      "struct Point {{ x: Int, y: Int }}\nlet [{name}] = [Point {{ x: 1, y: 2 }}] else {{ panic('len') }}\nfn bump() -> Int {{\n  q.x = 8\n  q.x\n}}\nconsole.log(bump())\n"
    )
  };
  assert_immutable(&source("q"));
  assert!(
    diagnostics(&source("mut q"))
      .iter()
      .any(|d| d.code() == togi_db::MUTABLE_CAPTURE_CODE)
  );
}

#[test]
fn uninformed_pattern_leaves_copy_in_for_and_while_let() {
  // S4 round-3 MED (loop twins): the same body-use fallback decides
  // copies for uninformed leaves of `for` and `while let` patterns.
  // S6b: the dynamic second element is `JSON.parse('1')` (`Extern`
  // leaf, still uninformed) instead of a literal `1` (joins to
  // `Unknown`, stored by S6b and rejected on field access); the
  // subjects are read back through the read-only `first` leaves.
  let stdout = compile_and_run(
    "uninformed-pattern-for-whilelet",
    "struct Point { x: Int, y: Int }\nlet pair = [Point { x: 1, y: 2 }, JSON.parse('1')]\nlet [first, _] = pair else { panic('len') }\nlet pairs = [pair]\nfor [mut p, 1] in pairs {\n  p.x = 6\n}\nconsole.log(first.x)\nlet pair2 = [Point { x: 1, y: 2 }, JSON.parse('1')]\nlet [first2, _] = pair2 else { panic('len') }\nwhile let [mut p, 1] = pair2 {\n  p.x = 5\n  break\n}\nconsole.log(first2.x)\n",
  );
  assert_eq!(stdout, "1\n1\n");
}

#[test]
fn deep_copy_struct_array_field_mut_param() {
  // P0 #1(a): `Bag { items }` copied on `mut`-by-value entry must
  // deep-copy `items`, so `b.items[0] = 777` leaves the caller at 1.
  let stdout = compile_and_run(
    "deep-bag-items",
    "struct Bag { items: Array<Int> }\nfn smash(mut b: Bag) -> Int {\n  b.items[0] = 777\n  b.items[0]\n}\nlet bag = Bag { items: [1, 2] }\nconsole.log(smash(bag))\nconsole.log(bag.items[0])\n",
  );
  assert_eq!(stdout, "777\n1\n");
}

#[test]
fn deep_copy_nested_struct_mut_param() {
  // P0 #1(b): nested struct field copies deeply, so
  // `o.inner.val = 999` leaves the caller's `val` at 1.
  let stdout = compile_and_run(
    "deep-nested-struct",
    "struct Inner { val: Int }\nstruct Outer { inner: Inner }\nfn smash(mut o: Outer) -> Int {\n  o.inner.val = 999\n  o.inner.val\n}\nlet o = Outer { inner: Inner { val: 1 } }\nconsole.log(smash(o))\nconsole.log(o.inner.val)\n",
  );
  assert_eq!(stdout, "999\n1\n");
}

#[test]
fn deep_copy_nested_array_mut_param() {
  // P0 #1(c): `Array<Array<Int>>` copied on `mut`-by-value entry
  // must deep-copy inner arrays, so `grid[0][0] = 888` leaves the
  // caller's element at 1.
  let stdout = compile_and_run(
    "deep-nested-array",
    "fn smash(mut grid: Array<Array<Int>>) -> Int {\n  grid[0][0] = 888\n  grid[0][0]\n}\nlet grid = [[1, 2], [3, 4]]\nconsole.log(smash(grid))\nconsole.log(grid[0][0])\n",
  );
  assert_eq!(stdout, "888\n1\n");
}

#[test]
fn deep_copy_nested_map_mut_param() {
  // A nested `Map<String, Array<Int>>` copied on `mut`-by-value
  // entry must deep-copy the value arrays, so mutating the copy's
  // inner array leaves the caller's at 1.
  let stdout = compile_and_run(
    "deep-nested-map",
    "fn smash(mut m: Map<String, Array<Int>>) -> Int {\n  let mut v = m.get('k').unwrapOr([])\n  v[0] = 888\n  v[0]\n}\nlet mut m: Map<String, Array<Int>> = Map::new()\nlet _ = m.set('k', [1, 2])\nconsole.log(smash(m))\nconsole.log(m.get('k').unwrapOr([])[0])\n",
  );
  assert_eq!(stdout, "888\n1\n");
}

#[test]
fn deep_copy_nested_set_mut_param() {
  // A nested `Array<Set<Int>>` copied on `mut`-by-value entry must
  // copy the element sets, so adding to the copy's element leaves
  // the caller's with one member.
  let stdout = compile_and_run(
    "deep-nested-set",
    "fn smash(mut xs: Array<Set<Int>>) -> Int {\n  let mut out = 0\n  for mut s in xs {\n    let _ = s.add(2)\n    out = s.size\n  }\n  out\n}\nlet mut s: Set<Int> = Set::new()\nlet _ = s.add(1)\nlet xs = [s]\nconsole.log(smash(xs))\nfor s in xs {\n  console.log(s.size)\n}\n",
  );
  assert_eq!(stdout, "2\n1\n");
}

#[test]
fn nested_map_set_deep_clone_emits_single_pass_iife_loops() {
  // ADR-0006 plan: a `mut` Map parameter copies shallowly on entry
  // (`new Map(m)`); values read out of it (`m.get('k')`) copy only
  // where they enter a `mut` root along its written shape. No
  // spread-and-map composition and no pair arrays are emitted.
  let source = "fn smash_map(mut m: Map<String, Array<Int>>) -> Int {\n  let mut v = m.get('k').unwrapOr([])\n  v[0]\n}\nfn smash_set(mut xs: Array<Set<Int>>) -> Int {\n  let mut out = 0\n  for s in xs {\n    out = s.size\n  }\n  out\n}\nlet mut m: Map<String, Array<Int>> = Map::new()\nlet _ = m.set('k', [1, 2])\nlet mut s: Set<Int> = Set::new()\nlet _ = s.add(1)\nconsole.log(smash_map(m))\nconsole.log(smash_set([s]))\n";
  let diags = diagnostics(source);
  assert!(
    diags.is_empty(),
    "source must compile cleanly, got:\n{}",
    diags
      .iter()
      .map(|d| d.render("main.tg", source))
      .collect::<Vec<_>>()
      .join("\n")
  );
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let code = togi_codegen::emit_js(&db, package, file)
    .code
    .expect("emission must produce code");
  assert!(
    !code.contains("new Map([...") && !code.contains("new Set([..."),
    "nested Map/Set clones must not spread-and-map:\n{code}"
  );
  assert!(
    !code.contains(".map((_togi_dc) => ["),
    "nested Map clone must not build pair arrays:\n{code}"
  );
  assert!(
    code.contains("new Map(m)"),
    "a mut Map parameter copies shallowly on entry:\n{code}"
  );
  assert_eq!(compile_and_run("nested-map-set-plan", source), "1\n1\n");
}

#[test]
fn ctl_generator_returning_its_parameter_copies_the_driven_result() {
  // A `ctl` generator returning its own array parameter: the
  // result copy must wrap the driven result, not the generator
  // object (`probeTake(...).map is not a function`), and mutating
  // the caller's `rows[0].xs` afterwards must not leak into `a`.
  let stdout = compile_and_run(
    "ctl-take-return-param",
    "struct S { n: Int, xs: Array<Int>, ys: Array<Int> }\neffect TakeAS { ctl takeAS(p: Array<S>) -> Int }\nfn probeTake(p: Array<S>) -> Array<S> with TakeAS {\n  let k = takeAS(p)\n  p\n}\nlet mut rows = [S { n: 1, xs: [1], ys: [] }]\nlet a = handle probeTake(rows) {\n  takeAS(pa) => resume(pa.length)\n}\nrows[0].xs.push(5)\nconsole.log('take-retp', JSON.stringify(a), JSON.stringify(rows))\n",
  );
  assert_eq!(
    stdout,
    "take-retp [{\"n\":1,\"xs\":[1],\"ys\":[]}] [{\"n\":1,\"xs\":[1,5],\"ys\":[]}]\n"
  );
}

#[test]
fn mut_self_mutates_only_the_local_copy() {
  // S3: `mut self` writes the receiver copy made on entry; the
  // caller's struct and its nested array stay unchanged (ADR-0006).
  let stdout = compile_and_run(
    "mut-self-copy",
    "struct Counter { n: Int, xs: Array<Int> }\nfn Counter::bump(mut self, x: Int) -> Counter {\n  self.n += 1\n  self.xs.push(x)\n  self\n}\nlet c = Counter { n: 1, xs: [10] }\nlet d = c.bump(20)\nconsole.log(d.n, d.xs.length)\nconsole.log(c.n, c.xs.length)\n",
  );
  assert_eq!(stdout, "2 2\n1 1\n");
}

#[test]
fn unit_expected_tails_are_discarded_not_returned() {
  // S5: a `-> ()` function whose tail (or `if`/`match` branch in
  // `()` position) evaluates to a value returns `undefined`, never
  // the discarded value.
  let stdout = compile_and_run(
    "unit-discard",
    "fn f() -> () { 42 }\nconsole.log(f())\nfn g(c: Bool, mut xs: Array<Int>) -> () {\n  if c { xs.push(1) } else { xs.push(2) }\n}\nlet xs = [0]\nconsole.log(g(true, xs))\nconsole.log(xs.length)\nfn h(n: Int) -> () = match n {\n  1 => 'one',\n  _ => 'other'\n}\nconsole.log(h(1))\nfn k() -> () = 42\nconsole.log(k())\n",
  );
  assert_eq!(stdout, "undefined\nundefined\n1\nundefined\nundefined\n");
  // A handler clause for a `()` operation likewise discards its
  // tail value instead of returning it to the operation's caller.
  let stdout = compile_and_run(
    "unit-discard-handler",
    "effect Audit { fn audit(m: String) -> () }\nfn stamp(m: String) -> Int = m.length\nfn work() -> () with Audit = audit('x')\nlet r = handle work() {\n  audit(m) => { stamp(m) }\n}\nconsole.log(r)\n",
  );
  assert_eq!(stdout, "undefined\n");
}

#[test]
fn unit_returning_tail_self_call_keeps_tco() {
  // A `()`-returning recursive function keeps its TCO loop: the
  // `if` tail flattens under the unit return, so the self-call in
  // the `else` branch loops instead of recursing (200k deep would
  // overflow the stack without TCO).
  let stdout = compile_and_run(
    "unit-tco",
    "fn down(n: Int) -> () { if n == 0 { () } else { down(n - 1) } }\ndown(200000)\nconsole.log('done')\n",
  );
  assert_eq!(stdout, "done\n");
}

#[test]
fn newtype_zero_projection_copies_like_the_payload() {
  // `.0` on a one-field newtype wrapping a struct is a transparent
  // (zero-step) projection: writes through it copy like writes
  // through the payload, so the alias `b` keeps its own value.
  let stdout = compile_and_run(
    "newtype-zero-copy",
    "struct Point { x: Int, items: Array<Int> }\nstruct W(Point)\nlet mut a = W(Point { x: 1, items: [1] })\nlet b = a\na.0.x = 2\na.0.items.push(2)\nconsole.log(b.0.x)\nconsole.log(b.0.items.length)\nconsole.log(a.0.items.length)\n",
  );
  assert_eq!(stdout, "1\n1\n2\n");
}

#[test]
fn newtype_zero_assignment_with_match_rhs() {
  // A statement-producing right-hand side must not assign to the
  // captured `const` temp of the newtype object.
  let stdout = compile_and_run(
    "newtype-zero-match-assign",
    "struct UserId(Int)\nstruct Holder { id: UserId }\nlet mut mid = UserId(3)\nmid.0 = match 1 { 1 => 7, _ => 9 }\nconsole.log(mid.0)\nlet mut s = Holder { id: UserId(3) }\ns.id.0 = match 1 { 1 => 7, _ => 9 }\nconsole.log(s.id.0)\n",
  );
  assert_eq!(stdout, "7\n7\n");
}

#[test]
fn mutating_method_on_a_path_needs_a_mut_root() {
  // ADR-0006: `a[0].push(3)` writes along a path from `a`.
  assert_immutable("let a = [[1, 2]]\nlet _ = a[0].push(3)\n");
  let stdout = compile_and_run(
    "mut-path-push",
    "let mut a = [[1]]\nlet b = a\nlet _ = a[0].push(2)\nconsole.log(a[0].length)\nconsole.log(b[0].length)\n",
  );
  assert_eq!(stdout, "2\n1\n");
}
