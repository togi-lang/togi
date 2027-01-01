//! Runtime bounds checks on `Array`/`JsArray` indexing (Decision 2
//! of `.scratch/bounds/spec.md`): `xs[i]` throws out of range,
//! `xs.at(i)` stays `Option`, writes check too, and the check is
//! elided only for a `for i in 0..xs.length` loop over an array
//! the body does not write.

use std::{
  io::Write as _,
  process::{Command, Stdio},
};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn emit(source: &str) -> String {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render("main.tg", source))
      .collect::<String>()
  );
  togi_codegen::emit_js(&db, package, file)
    .code
    .expect("a clean module emits code")
}

/// Runs `code` (plus `script`) with node as an ES module and returns
/// its stdout; the script itself must handle any throw it provokes.
fn run(code: &str, script: &str) -> String {
  let mut child = Command::new("node")
    .args(["--input-type=module", "-"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("node is on PATH");
  let mut input = child.stdin.take().expect("stdin");
  let payload = format!("{code}\n{script}\n");
  let writer = std::thread::spawn(move || {
    let _ = input.write_all(payload.as_bytes());
  });
  let output = child.wait_with_output().expect("run node");
  let _ = writer.join();
  assert!(
    output.status.success(),
    "node failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8_lossy(&output.stdout).into_owned()
}

const GET: &str = "export fn get(xs: Array<Int>, i: Int) -> Int = xs[i]\n";

#[test]
fn in_range_read_returns_element() {
  let code = emit(GET);
  let out = run(&code, "console.log(get([10, 20, 12], 2))");
  assert_eq!(out, "12\n");
}

#[test]
fn read_past_the_end_throws() {
  let code = emit(GET);
  let out = run(
    &code,
    "try { get([10, 20], 2); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
  assert!(out.contains('2'), "{out}");
}

#[test]
fn negative_read_throws() {
  let code = emit(GET);
  let out = run(
    &code,
    "try { get([10, 20], -1); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
}

#[test]
fn at_stays_option_and_never_throws() {
  let source = "export fn atOr(xs: Array<Int>, i: Int) -> Int = match xs.at(i) {\n\
                Some(v) => v,\n\
                None => -1,\n\
                }\n";
  let code = emit(source);
  let out = run(&code, "console.log(atOr([10], 9), atOr([10], 0))");
  assert_eq!(out, "-1 10\n");
}

#[test]
fn write_in_range_stores_and_out_of_range_throws() {
  let source = "export fn put(xs: Array<Int>, i: Int, v: Int) -> Array<Int> {\n\
                let mut ys = xs\n\
                ys[i] = v\n\
                ys\n\
                }\n";
  let code = emit(source);
  let out = run(&code, "console.log(JSON.stringify(put([1, 2, 3], 1, 9)))");
  assert_eq!(out, "[1,9,3]\n");
  // A write past the end must not silently extend the array.
  let out = run(
    &code,
    "try { put([1, 2], 2, 9); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
}

const ELIDED_LOOP: &str = "export fn total(xs: Array<Int>) -> Int {\n\
                           let mut s = 0\n\
                           for i in 0..xs.length {\n\
                             s = s + xs[i]\n\
                           }\n\
                           s\n\
                           }\n";

#[test]
fn loop_over_length_elides_the_check() {
  let code = emit(ELIDED_LOOP);
  assert!(
    !code.contains("index out of bounds"),
    "the elided loop must not emit a bounds check:\n{code}"
  );
  let out = run(&code, "console.log(total([10, 20, 12]))");
  assert_eq!(out, "42\n");
}

#[test]
fn mutated_array_loop_keeps_the_check() {
  let source = "export fn f(mut xs: Array<Int>) -> Int {\n\
                let mut s = 0\n\
                for i in 0..xs.length {\n\
                  s = s + xs[i]\n\
                  xs.pop()\n\
                }\n\
                s\n\
                }\n";
  let code = emit(source);
  assert!(
    code.contains("index out of bounds"),
    "a loop that pops the array must keep the check:\n{code}"
  );
  // The pop shrinks the array under the loop variable, so the
  // guarded read is what stops the run.
  let out = run(
    &code,
    "try { f([10, 20, 12]); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
}

#[test]
fn inclusive_and_counted_loops_keep_the_check() {
  let inclusive = "export fn f(xs: Array<Int>) -> Int {\n\
                   let mut s = 0\n\
                   for i in 0..=xs.length {\n\
                     if i < xs.length {\n\
                       s = s + xs[i]\n\
                     }\n\
                   }\n\
                   s\n\
                   }\n";
  let code = emit(inclusive);
  assert!(
    code.contains("index out of bounds"),
    "an inclusive range must keep the check:\n{code}"
  );
  let out = run(&code, "console.log(f([10, 20, 12]))");
  assert_eq!(out, "42\n");

  let counted = "export fn f(xs: Array<Int>, n: Int) -> Int {\n\
                 let mut s = 0\n\
                 for i in 0..n {\n\
                   s = s + xs[i]\n\
                 }\n\
                 s\n\
                 }\n";
  let code = emit(counted);
  assert!(
    code.contains("index out of bounds"),
    "a `0..n` loop must keep the check:\n{code}"
  );
  let out = run(
    &code,
    "try { f([10, 20], 3); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
}

#[test]
fn closure_in_loop_keeps_the_check() {
  let source = "export fn f(xs: Array<Int>) -> Int {\n\
                let mut s = 0\n\
                for i in 0..xs.length {\n\
                  let read = () => xs[i]\n\
                  s = s + read()\n\
                }\n\
                s\n\
                }\n";
  let code = emit(source);
  assert!(
    code.contains("index out of bounds"),
    "a read inside a closure must keep the check:\n{code}"
  );
  let out = run(&code, "console.log(f([10, 20, 12]))");
  assert_eq!(out, "42\n");
}

#[test]
fn js_array_alias_mutation_keeps_the_check() {
  // A `JsArray` alias shares the live JS array, so popping through
  // the alias shrinks what the loop variable indexes.
  let source = "export fn f(xs: JsArray<Int>) -> Int with Js {\n\
                let ys = xs\n\
                let mut s = 0\n\
                for i in 0..xs.length {\n\
                  ys.pop()\n\
                  s = s + xs[i]\n\
                }\n\
                s\n\
                }\n";
  let code = emit(source);
  assert!(
    code.contains("index out of bounds"),
    "a loop mutating a JsArray alias must keep the check:\n{code}"
  );
}

#[test]
fn local_fn_in_loop_keeps_the_check() {
  // A local `fn` is a new function boundary: the enclosing loop's
  // elision frame must not leak into its body, so a call after
  // the array shrank still throws.
  let source = "export fn f(mut xs: Array<Int>) -> Int {\n  let mut s = 0\n  for i in 0..xs.length {\n    fn readAt() -> Int = xs[i]\n    xs.pop()\n    s = s + readAt()\n  }\n  s\n}\n";
  let code = emit(source);
  assert!(
    code.contains("index out of bounds"),
    "a read inside a local fn in a loop must keep the check:\n{code}"
  );
  let out = run(
    &code,
    "try { f([10, 20, 12]); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
}

#[test]
fn js_array_loop_never_elides_the_check() {
  // A `JsArray` is a live reference an outer closure can shrink
  // mid-loop without any write the body scan can see, so a
  // `for i in 0..xs.length` loop over one never elides.
  let source = "export fn f(xs: JsArray<Int>) -> Int with Js {\n  fn shrink() -> Int with Js {\n    xs.pop()\n    0\n  }\n  let mut s = 0\n  for i in 0..xs.length {\n    shrink()\n    s = s + xs[i]\n  }\n  s\n}\n";
  let code = emit(source);
  assert!(
    code.contains("index out of bounds"),
    "a JsArray loop must keep the check:\n{code}"
  );
  let out = run(
    &code,
    "try { f([10, 20, 12]); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
}

#[test]
fn non_loop_index_in_length_loop_keeps_the_check() {
  // Only `xs[i]` for the loop variable itself elides; any other
  // index in the same body keeps its check.
  let source = "export fn f(xs: Array<Int>, j: Int) -> Int {\n  let mut s = 0\n  for i in 0..xs.length {\n    s = s + xs[j]\n  }\n  s\n}\n";
  let code = emit(source);
  assert!(
    code.contains("index out of bounds"),
    "a non-loop index must keep the check:\n{code}"
  );
  let out = run(
    &code,
    "try { f([10, 20], 5); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
}

#[test]
fn assignment_target_evaluates_object_before_index() {
  // `getArr()[xs[getIdx()]] = 9`: the object side evaluates
  // before the index side, even though lowering the checked
  // index emits statements.
  let source = "fn getArr(a: JsArray<Int>) -> JsArray<Int> with Js {\n  console.log('obj')\n  a\n}\nexport fn f() -> Int with Js {\n  let ys: JsArray<Int> = [0, 0, 0]\n  let xs = [1, 2]\n  fn getIdx() -> Int with Js {\n    console.log('idx')\n    0\n  }\n  getArr(ys)[xs[getIdx()]] = 9\n  ys[0]\n}\n";
  let code = emit(source);
  let out = run(&code, "f()");
  assert_eq!(out, "obj\nidx\n");
}

#[test]
fn ref_get_index_evaluates_receiver_before_index() {
  // `makeRef().get()[xs[getIdx()]]`: the `Ref.get()` peephole
  // receiver evaluates before the index side.
  let source = "fn makeRef() -> Ref<Array<Int>> with Js {\n  console.log('ref')\n  Ref::new([0, 0, 0])\n}\nexport fn f() -> Int with Js {\n  let xs = [1, 2]\n  fn getIdx() -> Int with Js {\n    console.log('idx')\n    0\n  }\n  makeRef().get()[xs[getIdx()]]\n}\n";
  let code = emit(source);
  let out = run(&code, "console.log(f())");
  assert_eq!(out, "ref\nidx\n0\n");
}

#[test]
fn js_array_reads_are_checked_too() {
  let source = "export fn get(xs: JsArray<Int>, i: Int) -> Int = xs[i]\n";
  let code = emit(source);
  assert!(code.contains("index out of bounds"), "{code}");
  let out = run(
    &code,
    "try { get([10, 20], 2); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("index out of bounds"), "{out}");
}
