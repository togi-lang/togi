//! P0-1: effect-polymorphic higher-order functions (`with e`) called
//! with a `ctl` callback must not leak unstarted generators. The same
//! `mapEff` runs with a `ctl` callback inside a `handle` (abort and
//! resumed paths), a pure callback from plain code, and a `fn`-effect
//! callback inside a `fn` handler — all under node.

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
  common::link_std(&dir);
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

const SOURCE: &str = "effect Fail {\n  ctl fail(msg: String) -> Never\n  ctl ask() -> Int\n}\n\neffect Log {\n  fn log(message: String) -> ()\n}\n\nfn mapEff<A, B, e>(xs: Array<A>, f: fn(A) -> B with e) -> Array<B> with e {\n  let mut out: Array<B> = []\n  for x in xs {\n    out.push(f(x))\n  }\n  out\n}\n\nfn check(n: Int) -> Int with Fail {\n  if n < 0 {\n    Fail::fail(`neg ${n}`)\n  } else {\n    n * 10\n  }\n}\n\nfn askOr(n: Int) -> Int with Fail {\n  if n < 0 {\n    ask()\n  } else {\n    n * 10\n  }\n}\n\nconsole.log(JSON.stringify(handle mapEff([-1, 2], check) {\n  fail(msg) => {\n    console.log(`failed: ${msg}`)\n    [-1]\n  }\n  ask() => resume(0)\n}))\n\nconsole.log(JSON.stringify(handle mapEff([2, -1], askOr) {\n  ask() => resume(99)\n  fail(_) => [-1]\n}))\n\nconsole.log(JSON.stringify(mapEff([1, 2, 3], x => x * 2)))\n\nconsole.log(JSON.stringify(handle mapEff([1, 2], x => {\n  log(`got ${x}`)\n  x * 3\n}) {\n  log(message) => {\n    console.log(`LOG: ${message}`)\n  }\n}))\n";

#[test]
fn poly_ctl_abort_resume_pure_and_fn_log() {
  let (code, stdout) = compile_and_run("main", SOURCE);
  assert_eq!(
    stdout, "failed: neg -1\n[-1]\n[20,99]\n[2,4,6]\nLOG: got 1\nLOG: got 2\n[3,6]\n",
    "abort, resumed, pure and Log instantiations of mapEff"
  );
  assert!(
    code.contains("function* mapEff$gen"),
    "the ctl instantiation must name the $gen variant statically, got:\n{code}"
  );
  assert!(
    !code.contains("_togi_poly") && !code.contains("asyncIterator"),
    "no runtime generator probe may remain, got:\n{code}"
  );
  assert!(
    code.contains("function mapEff("),
    "the plain variant must exist for the pure call site, got:\n{code}"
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
  common::link_std(&dir);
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
  let main = "import { mapEff } from './lib.tg'\n\neffect Fail {\n  ctl fail(msg: String) -> Never\n  ctl ask() -> Int\n}\n\nfn check(n: Int) -> Int with Fail {\n  if n < 0 {\n    Fail::fail(`neg ${n}`)\n  } else {\n    n * 10\n  }\n}\n\nconsole.log(JSON.stringify(mapEff([1, 2, 3], x => x * 2)))\n\nconsole.log(JSON.stringify(handle mapEff([-1, 2], check) {\n  fail(msg) => {\n    console.log(`failed: ${msg}`)\n    [-1]\n  }\n  ask() => resume(0)\n}))\n";
  let (_code, stdout) =
    compile_and_run_files("xmodule", &[("lib.tg", lib), ("main.tg", main)], "main.tg");
  assert_eq!(stdout, "[2,4,6]\nfailed: neg -1\n[-1]\n");
}

/// Finding #2: an alias of a polymorphic function has one row
/// for all its uses (ADR-0007): used at one convention it behaves
/// as that variant, and the same function coerced to a concrete
/// pure function type behaves as that plain function. Used at two
/// conventions it is a check-time error telling the user to call
/// the function directly.
#[test]
fn poly_alias_and_typed_coercion() {
  let source = format!(
    "{SOURCE_PREFIX}\
let myMap = mapEff

console.log(JSON.stringify(myMap([1, 2, 3], x => x * 2)))

let cb: fn(Array<Int>, fn(Int) -> Int) -> Array<Int> = mapEff

console.log(JSON.stringify(cb([3, 4], x => x * 2)))
"
  );
  let (_code, stdout) = compile_and_run("alias", &source);
  assert_eq!(stdout, "[2,4,6]\n[6,8]\n");
}

#[test]
fn poly_alias_at_two_conventions_is_an_error() {
  let source = format!(
    "{SOURCE_PREFIX}\
let myMap = mapEff

console.log(JSON.stringify(myMap([1, 2, 3], x => x * 2)))

console.log(JSON.stringify(handle myMap([2, -1], askOr) {{
  ask() => resume(7)
  fail(_) => [-1]
}}))
"
  );
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source, FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let mut diagnostics = togi_types::module_diagnostics(&db, package, file);
  diagnostics.extend(togi_codegen::effect_codegen_diagnostics(&db, package, file));
  let rendered = diagnostics
    .iter()
    .map(|d| format!("{}: {}", d.code(), d.message()))
    .collect::<Vec<_>>()
    .join("\n");
  assert!(
    rendered.contains("multiple calling conventions")
      && rendered.contains("call the function directly"),
    "the alias at two conventions must be diagnosed with help, got:\n{rendered}"
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  assert!(
    emitted.code.is_none(),
    "emission must refuse while diagnosed"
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
    !code.contains("_togi_ctl_handle"),
    "the simple async handle inlines (the async variant delegates directly), got:\n{code}"
  );
  assert!(
    !code.contains("__togi_async_gen"),
    "the unbranded string-key marker must not be emitted, got:\n{code}"
  );
}

/// A JavaScript generator passed as the callback to a
/// polymorphic callee: the static variants no longer drive or
/// probe it (the cast lies about the callback's type), so the
/// plain variant's result holds the generator object itself. The
/// pure togi calls still compute their values.
#[test]
fn poly_first_yield_js_generator_raises_done_error() {
  let source = format!(
    "{SOURCE_PREFIX}let genFn: fn(Int) -> Int = eval(`(function* (x) {{ yield x + 100; return x + 2 }})`)\n\nlet r: Result<Array<Int>, Unknown> = mapEff([1], genFn).try\nconsole.log(r.ok)\nif r.isOk() {{ console.log(JSON.stringify(r.value)) }}\n\nconsole.log(JSON.stringify(mapEff([1, 2], x => x * 2)))\n"
  );
  let (code, stdout) = compile_and_run("first-yield", &source);
  assert_eq!(
    stdout, "true\n[{}]\n[2,4]\n",
    "a JS generator callback is passed through as a value; pure calls still work"
  );
  assert!(
    !code.contains("_togi_poly") && !code.contains("_togi_ctl_done"),
    "no probe or drive helper may be emitted, got:\n{code}"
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
