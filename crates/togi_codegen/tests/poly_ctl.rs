//! P0-1: effect-polymorphic higher-order functions (`with e`) called
//! with a `ctl` callback must not leak unstarted generators. The same
//! `mapEff` runs with a `ctl` callback inside a `handle` (abort and
//! resumed paths), a pure callback from plain code, and a `fn`-effect
//! callback inside a `fn` handler — all under node.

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
  panic!("node is not on PATH: install Node.js or run through the nix dev shell (`nix develop`)");
}

fn rendered(diagnostics: &[togi_db::Diagnostic], name: &str, source: &str) -> String {
  diagnostics
    .iter()
    .map(|diagnostic| diagnostic.render(name, source))
    .collect()
}

fn compile_and_run(case: &str, source: &str) -> (String, String) {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "{case} must compile cleanly, got:\n{}",
    rendered(&diagnostics, "main.tg", source)
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted
    .code
    .unwrap_or_else(|| panic!("{case} must emit code"));
  let source_map = emitted.source_map.expect("emission includes a source map");

  let dir = env::temp_dir().join(format!("togi-poly-ctl-{}-{case}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let js_path = dir.join("main.js");
  fs::write(&js_path, &code).unwrap();
  fs::write(dir.join("main.js.map"), &source_map).unwrap();
  let output = Command::new(node_path()).arg(&js_path).output().unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  (
    code,
    String::from_utf8(output.stdout).expect("node stdout is UTF-8"),
  )
}

const SOURCE: &str = "\
effect Fail {
  ctl fail(msg: String) -> Never
  ctl ask() -> Int
}

effect Log {
  fn log(message: String) -> ()
}

fn mapEff<A, B, e>(xs: Array<A>, f: fn(A) -> B with e) -> Array<B> with e {
  let mut out: Array<B> = []
  for x in xs {
    out.push(f(x))
  }
  out
}

fn check(n: Int) -> Int with Fail {
  if n < 0 {
    Fail::fail('neg {n}')
  } else {
    n * 10
  }
}

fn askOr(n: Int) -> Int with Fail {
  if n < 0 {
    ask()
  } else {
    n * 10
  }
}

console.log(JSON.stringify(handle mapEff([-1, 2], check) {
  fail(msg) => {
    console.log('failed: {msg}')
    [-1]
  }
  ask() => resume(0)
}))

console.log(JSON.stringify(handle mapEff([2, -1], askOr) {
  ask() => resume(99)
  fail(_) => [-1]
}))

console.log(JSON.stringify(mapEff([1, 2, 3], x => x * 2)))

console.log(JSON.stringify(handle mapEff([1, 2], x => {
  log('got {x}')
  x * 3
}) {
  log(message) => {
    console.log('LOG: {message}')
  }
}))
";

#[test]
fn poly_ctl_abort_resume_pure_and_fn_log() {
  let (code, stdout) = compile_and_run("main", SOURCE);
  assert_eq!(
    stdout, "failed: neg -1\n[-1]\n[20,99]\n[2,4,6]\nLOG: got 1\nLOG: got 2\n[3,6]\n",
    "abort, resumed, pure and Log instantiations of mapEff"
  );
  assert!(
    code.contains("function* mapEff"),
    "the polymorphic function must emit as a generator, got:\n{code}"
  );
  assert!(
    code.contains("typeof _togi_poly.next === 'function'"),
    "the var-row callee must be runtime-checked, got:\n{code}"
  );
  assert!(
    code.contains("_togi_ctl_done(") && code.contains(".next()"),
    "the pure call site must drive the generator to its return, got:\n{code}"
  );
  assert!(
    !stdout.contains("undefined::undefined"),
    "no leaked generator may reach the ctl trampoline, got:\n{stdout}"
  );
}

/// A polymorphic caller (`with e` calling `mapEff`) instantiated with
/// a `ctl` callback: the inner call delegates inside the outer
/// generator.
#[test]
fn poly_nested_caller_with_ctl_callback() {
  let source = format!(
    "{SOURCE_PREFIX}\
fn twice<A, B, e>(xs: Array<A>, f: fn(A) -> B with e) -> Array<B> with e =
  mapEff(xs, f)

console.log(JSON.stringify(handle twice([2, -1], askOr) {{
  ask() => resume(7)
  fail(_) => [-1]
}}))

console.log(JSON.stringify(twice([1, 2], x => x + 1)))
"
  );
  let (_code, stdout) = compile_and_run("nested", &source);
  assert_eq!(stdout, "[20,7]\n[2,3]\n", "nested polymorphic caller");
}

/// Compiles a multi-module package (`files` as `(path, source)`
/// pairs), emits every module, runs `entry` (a path like `main.tg`)
/// under node, and returns `(entry code, stdout)`.
fn compile_and_run_files(case: &str, files: &[(&str, &str)], entry: &str) -> (String, String) {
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
      rendered(&diagnostics, path, source)
    );
  }
  let dir = env::temp_dir().join(format!("togi-poly-ctl-{case}-{}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let mut entry_code = String::new();
  for file in &sources {
    let emitted = togi_codegen::emit_js(&db, package, *file);
    let code = emitted
      .code
      .unwrap_or_else(|| panic!("{case}: {} must emit code", file.path(&db)));
    let source_map = emitted.source_map.expect("emission includes a source map");
    let js_name = file.path(&db).replace(".tg", ".js");
    fs::write(dir.join(&js_name), &code).unwrap();
    fs::write(dir.join(format!("{js_name}.map")), &source_map).unwrap();
    if file.path(&db) == entry {
      entry_code = code;
    }
  }
  let output = Command::new(node_path())
    .arg(dir.join(entry.replace(".tg", ".js")))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  (
    entry_code,
    String::from_utf8(output.stdout).expect("node stdout is UTF-8"),
  )
}

/// Finding #1: an imported polymorphic function is recognized
/// cross-module, both driven purely and delegated under `ctl`.
#[test]
fn poly_cross_module_import() {
  let lib = "\
export fn mapEff<A, B, e>(xs: Array<A>, f: fn(A) -> B with e) -> Array<B> with e {
  let mut out: Array<B> = []
  for x in xs {
    out.push(f(x))
  }
  out
}
";
  let main = "\
import { mapEff } from './lib.tg'

effect Fail {
  ctl fail(msg: String) -> Never
  ctl ask() -> Int
}

fn check(n: Int) -> Int with Fail {
  if n < 0 {
    Fail::fail('neg {n}')
  } else {
    n * 10
  }
}

console.log(JSON.stringify(mapEff([1, 2, 3], x => x * 2)))

console.log(JSON.stringify(handle mapEff([-1, 2], check) {
  fail(msg) => {
    console.log('failed: {msg}')
    [-1]
  }
  ask() => resume(0)
}))
";
  let (_code, stdout) =
    compile_and_run_files("xmodule", &[("lib.tg", lib), ("main.tg", main)], "main.tg");
  assert_eq!(stdout, "[2,4,6]\nfailed: neg -1\n[-1]\n");
}

/// Finding #2: an alias of a polymorphic function (`let myMap =
/// mapEff`) stays polymorphic (driven purely, delegated under
/// `ctl`), while the same function coerced to a concrete pure
/// function type behaves as that plain function.
#[test]
fn poly_alias_and_typed_coercion() {
  let source = format!(
    "{SOURCE_PREFIX}\
let myMap = mapEff

console.log(JSON.stringify(myMap([1, 2, 3], x => x * 2)))

console.log(JSON.stringify(handle myMap([2, -1], askOr) {{
  ask() => resume(7)
  fail(_) => [-1]
}}))

let cb: fn(Array<Int>, fn(Int) -> Int) -> Array<Int> = mapEff

console.log(JSON.stringify(cb([3, 4], x => x * 2)))
"
  );
  let (code, stdout) = compile_and_run("alias", &source);
  assert_eq!(stdout, "[2,4,6]\n[20,7]\n[6,8]\n");
  assert!(
    code.contains("_togi_ctl_done(") && code.contains(".next()"),
    "the coerced callback must drive the generator to its return, got:\n{code}"
  );
}

/// Finding #3: a parameter shadow­ing a polymorphic function's
/// name is an ordinary parameter, never driven as a generator.
#[test]
fn poly_shadowed_parameter_name() {
  let source = format!(
    "{SOURCE_PREFIX}\
fn callParam(mapEff: fn(Int) -> Int, x: Int) -> Int = mapEff(x)

console.log(callParam(x => x + 1, 41))
"
  );
  let (_code, stdout) = compile_and_run("shadow", &source);
  assert_eq!(stdout, "42\n");
}

/// Finding #4: a sync effect-polymorphic caller (`function*`)
/// whose callback instantiation is `Async + ctl` (an async
/// generator) must not `yield*` the async generator; the async
/// handle drives it and resumes the sync caller with its result.
#[test]
fn poly_async_ctl_through_sync_caller() {
  let source = "\
effect Fail {
  ctl ask() -> Int
}

fn delayed(value: Int) = new Promise(resolve => {
  setTimeout(() => resolve(value), 1)
})

fn callEff<A, e>(f: fn(A) -> A with e, v: A) -> A with e = f(v)

console.log(handle callEff((n: Int) => {
  let v = delayed(n).await
  if n == 1 {
    ask() + v
  } else {
    v
  }
}, 1).await {
  ask() => resume(21)
})
";
  let (code, stdout) = compile_and_run("async-poly", source);
  assert_eq!(stdout, "22\n");
  assert!(
    code.contains("Symbol.for('togi.ctl.asyncGen')"),
    "the async generator hand-off marker must be emitted branded, got:\n{code}"
  );
  assert!(
    !code.contains("__togi_async_gen"),
    "the unbranded string-key marker must not be emitted, got:\n{code}"
  );
}

/// Step-done assert: a JavaScript generator passed as the callback
/// to a polymorphic callee yields on its first step, so the pure
/// (non-generator) drive of `mapEff` must raise the done error
/// instead of leaking the yielded value as the mapped result.
#[test]
fn poly_first_yield_js_generator_raises_done_error() {
  let source = format!(
    "{SOURCE_PREFIX}\
let genFn: fn(Int) -> Int = eval(r'(function* (x) {{ yield x + 100; return x + 2 }})')

let r: Result<Array<Int>, Unknown> = mapEff([1], genFn).try
console.log(r.ok)
console.log(r.error.message)

console.log(JSON.stringify(mapEff([1, 2], x => x * 2)))
"
  );
  let (code, stdout) = compile_and_run("first-yield", &source);
  assert_eq!(
    stdout, "false\ntogi: generator yielded instead of returning\n[2,4]\n",
    "a first-yield JS generator raises the done error; pure calls still work"
  );
  assert!(
    code.contains("function _togi_ctl_done($step)"),
    "the done-assert helper must be emitted once, got:\n{code}"
  );
  assert_eq!(
    code.matches("function _togi_ctl_done($step)").count(),
    1,
    "the done-assert helper must be defined exactly once, got:\n{code}"
  );
}

const SOURCE_PREFIX: &str = "\
effect Fail {
  ctl fail(msg: String) -> Never
  ctl ask() -> Int
}

fn mapEff<A, B, e>(xs: Array<A>, f: fn(A) -> B with e) -> Array<B> with e {
  let mut out: Array<B> = []
  for x in xs {
    out.push(f(x))
  }
  out
}

fn askOr(n: Int) -> Int with Fail {
  if n < 0 {
    ask()
  } else {
    n * 10
  }
}

";
