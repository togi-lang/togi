use std::sync::atomic::{AtomicUsize, Ordering};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{super::module_diagnostics, check};

/// Diagnostics of `main` in a package rooted at a temp directory
/// holding `lib.d.ts` with `lib` (the `.d.ts` extern-import seam).
fn check_with_lib_dts(lib: &str, main: &str) -> Vec<String> {
  static COUNTER: AtomicUsize = AtomicUsize::new(0);
  let dir = std::env::temp_dir().join(format!(
    "togi-s9a-{}-{}",
    std::process::id(),
    COUNTER.fetch_add(1, Ordering::Relaxed)
  ));
  std::fs::create_dir_all(&dir).expect("temp dir");
  std::fs::write(dir.join("lib.d.ts"), lib).expect("lib.d.ts");
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), main.to_owned(), FileKind::Tg);
  let package = Package::new(&db, dir.to_string_lossy().into_owned(), vec![file]);
  let diagnostics = module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect();
  let _ = std::fs::remove_dir_all(&dir);
  diagnostics
}

fn check_package(files: &[(&str, &str)], entry: &str) -> Vec<String> {
  let db = Database::default();
  let source_files: Vec<SourceFile> = files
    .iter()
    .map(|(path, source)| {
      SourceFile::new(&db, (*path).to_owned(), (*source).to_owned(), FileKind::Tg)
    })
    .collect();
  let entry_file = source_files
    .iter()
    .copied()
    .find(|file| file.path(&db) == entry)
    .expect("entry file present");
  let package = Package::new(&db, String::new(), source_files);
  module_diagnostics(&db, package, entry_file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect()
}

#[test]
fn propagate_in_a_plain_function_says_how_to_handle_it() {
  let diagnostics =
    check("fn load(result: Result<Int, String>) -> Int {\n  let value = result?\n  value\n}\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")
      && d.contains("must return a Result")
      && d.contains("handle the error here")),
    "{diagnostics:?}"
  );
  let diagnostics = check("fn load(opt: Option<Int>) -> Int {\n  let value = opt?\n  value\n}\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")
      && d.contains("must return an Option")
      && d.contains("handle the absent case here")),
    "{diagnostics:?}"
  );
}

#[test]
fn ctl_closure_handed_to_javascript_is_rejected() {
  // ADR-0016: a closure still performing a `ctl` effect cannot be
  // handed to JavaScript (it would emit a `function*` JavaScript
  // never drives). Handling the effect inside the callback is the
  // valid counterpart.
  let diagnostics = check(
    "effect Abort { ctl abort() -> Never }\n\
     export fn bad() -> () with Js + Abort {\n  setTimeout(() => abort(), 0)\n}\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch")
        && d.contains("ctl effect Abort")
        && d.contains("handle the effect inside the callback")),
    "{diagnostics:?}"
  );
  let diagnostics = check(
    "effect Abort { ctl abort(reason: String) -> Never }\n\
     fn attempt() -> Int with Abort = Abort::abort('x')\n\
     export fn good() -> () with Js {\n\
       setTimeout(() => {\n\
         let _ = handle attempt() { abort(r) => 1 }\n\
       }, 0)\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn ctl_and_async_closures_handed_to_extern_imports_are_rejected() {
  // The `.d.ts` extern seam (ADR-0016): `ctl` never crosses;
  // `Async` crosses only where the declared return accepts a
  // `Promise`.
  let void_lib = "export declare function register(h: () => void): void;\n";
  let diagnostics = check_with_lib_dts(
    void_lib,
    "effect Abort { ctl abort(reason: String) -> Never }\n\
     import { register } from './lib.d.ts'\n\
     export fn go() -> () with Js + Abort = register(() => Abort::abort('x'))\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
  let diagnostics = check_with_lib_dts(
    void_lib,
    "import { register } from './lib.d.ts'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js = register(() => {\n\
       let p = later().await\n\
       p\n\
     })\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch")
        && d.contains("`Async`")
        && d.contains("`Promise`")),
    "{diagnostics:?}"
  );
  // Valid counterparts: a `Promise`-returning extern parameter, a
  // pure callback, and a `fn`-effect callback (which binds its
  // handlers at hand-off) all cross.
  let promise_lib = "export declare function register(h: () => Promise<Int>): void;\n";
  let diagnostics = check_with_lib_dts(
    promise_lib,
    "import { register } from './lib.d.ts'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js = register(() => {\n\
       let p = later().await\n\
       p\n\
     })\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check_with_lib_dts(
    void_lib,
    "effect Log { fn log(message: String) -> () }\n\
     import { register } from './lib.d.ts'\n\
     export fn go() -> () with Js + Log = register(() => Log::log('x'))\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check_with_lib_dts(
    void_lib,
    "import { register } from './lib.d.ts'\n\
     export fn go() -> () with Js = register(() => {\n\
       let _ = 1\n\
     })\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn async_closure_fits_a_promise_returning_parameter() {
  // ADR-0016 inside togi: an `Async` function fits a parameter
  // whose return accepts a `Promise` of its return (directly, as a
  // named function, and through a `let` annotation); a pure
  // function returning the inner type does not, and neither does
  // an `Async` function returning the wrong inner type.
  let diagnostics = check(
    "fn later() -> Int with Async = 1\n\
     fn wrap(f: fn() -> Promise<Int>) -> Promise<Int> = f()\n\
     export fn go() -> Promise<Int> = wrap(() => later().await)\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check(
    "fn later() -> Int with Async = 1\n\
     fn handler() -> Int with Async = later().await\n\
     fn wrap(f: fn() -> Promise<Int>) -> Promise<Int> = f()\n\
     export fn go() -> Promise<Int> = wrap(handler)\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check(
    "fn later() -> Int with Async = 1\n\
     export fn go() -> Promise<Int> {\n\
       let h: fn() -> Promise<Int> = () => later().await\n\
       h()\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check(
    "fn wrap(f: fn() -> Promise<Int>) -> Promise<Int> = f()\n\
     export fn go() -> Promise<Int> = wrap(() => 1)\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("expected Promise<Int>, found Int")),
    "{diagnostics:?}"
  );
  let diagnostics = check(
    "fn later() -> String with Async = 's'\n\
     fn wrap(f: fn() -> Promise<Int>) -> Promise<Int> = f()\n\
     export fn go() -> Promise<Int> = wrap(() => later().await)\n",
  );
  assert!(
    diagnostics.iter().any(
      |d| d.contains("togi/type-mismatch") && d.contains("expected Promise<Int>, found String")
    ),
    "{diagnostics:?}"
  );
}

#[test]
fn namespace_call_to_pure_togi_function_has_no_js_effect_and_checks_types() {
  let a = "export fn pure(x: Int) -> Int = x + 1\n";
  let ok = check_package(
    &[
      ("a.tg", a),
      (
        "main.tg",
        "import * as a from './a.tg'\nexport fn run() -> Int = a.pure(1)\n",
      ),
    ],
    "main.tg",
  );
  assert!(ok.is_empty(), "{ok:?}");

  let bad = check_package(
    &[
      ("a.tg", a),
      (
        "main.tg",
        "import * as a from './a.tg'\nexport fn run() -> Int = a.pure('bad')\n",
      ),
    ],
    "main.tg",
  );
  assert!(
    bad
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("expected Int, found String")),
    "{bad:?}"
  );
}

#[test]
fn namespace_call_propagates_declared_effect_without_js() {
  let a = "\
export effect Log {
  fn log(msg: String) -> ()
}
export fn withLog(x: Int) -> Int with Log {
  Log::log('tick')
  x
}
";
  let missing = check_package(
    &[
      ("a.tg", a),
      (
        "main.tg",
        "import * as a from './a.tg'\nexport fn run() -> Int = a.withLog(1)\n",
      ),
    ],
    "main.tg",
  );
  assert!(
    missing
      .iter()
      .any(|d| d.contains("togi/missing-effects") && d.contains("Log") && !d.contains("Js")),
    "{missing:?}"
  );

  let declared = check_package(
    &[
      ("a.tg", a),
      (
        "main.tg",
        "import * as a from './a.tg'\nimport { Log } from './a.tg'\nexport fn run() -> Int with Log = a.withLog(1)\n",
      ),
    ],
    "main.tg",
  );
  assert!(declared.is_empty(), "{declared:?}");
}

#[test]
fn namespace_function_value_preserves_purity_and_types() {
  let a = "export fn pure(x: Int) -> Int = x + 1\n";
  let main = "\
import * as a from './a.tg'
export fn callViaLocal() -> Int {
  let f = a.pure
  f(1)
}
export fn mapViaValue(xs: Array<Int>) -> Array<Int> = xs.map(a.pure)
";
  let diagnostics = check_package(&[("a.tg", a), ("main.tg", main)], "main.tg");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn namespace_call_resolves_reexported_private_helper() {
  let a = "\
fn helper(x: Int) = x + 1
fn noisyHelper(x: Int) {
  console.log(x)
  x
}
export { helper, noisyHelper }
";
  let ok = check_package(
    &[
      ("a.tg", a),
      (
        "main.tg",
        "import * as a from './a.tg'\nexport fn run() -> Int = a.helper(1)\n",
      ),
    ],
    "main.tg",
  );
  assert!(ok.is_empty(), "{ok:?}");

  let noisy = check_package(
    &[
      ("a.tg", a),
      (
        "main.tg",
        "import * as a from './a.tg'\nexport fn run() -> Int = a.noisyHelper(1)\n",
      ),
    ],
    "main.tg",
  );
  assert!(
    noisy
      .iter()
      .any(|d| d.contains("togi/missing-effects") && d.contains("Js")),
    "{noisy:?}"
  );
}

#[test]
fn local_binding_shadows_namespace_import() {
  let a = "export fn pure(x: Int) -> Int = x + 1\n";
  let main = "\
import * as a from './a.tg'
export fn run() -> String {
  let a = { pure: (s: String) => s }
  a.pure('ok')
}
";
  let diagnostics = check_package(&[("a.tg", a), ("main.tg", main)], "main.tg");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn js_namespace_import_call_still_performs_js() {
  let main = "\
import * as jsMod from 'some-pkg'
export fn run() -> () {
  jsMod.foo()
}
";
  let diagnostics = check_package(&[("main.tg", main)], "main.tg");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-effects") && d.contains("Js")),
    "{diagnostics:?}"
  );
}

#[test]
fn top_level_alias_of_effect_polymorphic_fn_stays_polymorphic() {
  // S27: a top-level `let` alias of an effect-polymorphic function
  // re-instantiates its effect row at each use (a pure call first,
  // then a handled `Fail` call), like the direct name does; the
  // stored binding must not be closed to the pure row. An alias of
  // a plain function still rejects an effectful callback.
  let prefix = "\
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
  let source = format!(
    "{prefix}\
let myMap = mapEff

console.log(JSON.stringify(myMap([1, 2, 3], x => x * 2)))

console.log(JSON.stringify(handle myMap([2, -1], askOr) {{
  ask() => resume(7)
  fail(_) => [-1]
}}))
"
  );
  let diagnostics = check(&source);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");

  let source = format!(
    "{prefix}\
fn twice(xs: Array<Int>, f: fn(Int) -> Int) -> Array<Int> {{
  let mut out: Array<Int> = []
  for x in xs {{
    out.push(f(x))
  }}
  out
}}

let plain = twice

console.log(JSON.stringify(plain([1], askOr)))
"
  );
  let diagnostics = check(&source);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("Fail")),
    "{diagnostics:?}"
  );
}

#[test]
fn spread_args_to_builtin_hofs_are_escape_and_effect_checked() {
  // Item #2: a literal-array spread into a built-in HOF (`map`)
  // expands element-wise, so the callback is escape-checked and
  // its row performed exactly like a positional argument. A
  // non-literal spread fails closed on the whole container type.
  // (a) ctl callback via literal spread: rejected (escape).
  let diagnostics = check(
    "effect Abort { ctl abort() -> Never }\n\
     fn f(xs: Array<Int>) -> Array<Int> with Abort = xs.map(...[x => Abort::abort()])\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
  // (b) effectful callback via literal spread in a pure function:
  // its row is performed by the call (the exported `f` declares
  // no effects, so performing `Boom` is diagnosed).
  let diagnostics = check(
    "effect Boom { fn boom() -> Int }\n\
     fn go() -> Int with Boom = Boom::boom()\n\
     export fn f(xs: Array<Int>) -> Array<Int> = xs.map(...[x => go()])\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("Boom")),
    "{diagnostics:?}"
  );
  // (c) non-literal spread: the container's function element is
  // escape-checked whole (ctl diagnosed).
  let diagnostics = check(
    "effect Abort { ctl abort() -> Never }\n\
     fn f(xs: Array<Int>, cbs: Array<fn(Int) -> Int with Abort>) -> Array<Int> with Abort =\n\
       xs.map(...cbs)\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
  // (d) the positional and literal-spread pure forms stay clean.
  let diagnostics = check(
    "fn f(xs: Array<Int>) -> Array<Int> = xs.map(...[x => x + 1])\n\
     fn g(xs: Array<Int>) -> Array<Int> = xs.map(x => x + 1)\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn resume_carries_the_residual_unhandled_row() {
  // Item #11: `resume` continues the handled computation, so its
  // type carries the residual row (effects the handled expression
  // performs that this handle does not handle) instead of pure.
  // Binding `resume` where a pure `fn(Int) -> Int` is expected
  // therefore mismatches on `Boom`.
  let diagnostics = check(
    "effect Ask { ctl ask() -> Int }\n\
     effect Boom { fn boom() -> Int }\n\
     fn compute() -> Int with Ask + Boom {\n\
       let a = ask()\n\
       let b = Boom::boom()\n\
       a + b\n\
     }\n\
     fn f() -> Int with Boom {\n\
       handle compute() {\n\
         ask() => {\n\
           let g: fn(Int) -> Int = resume\n\
           g(1)\n\
         }\n\
       }\n\
     }\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("Boom")),
    "{diagnostics:?}"
  );
  // The same shape with no residual effect stays clean.
  let diagnostics = check(
    "effect Ask { ctl ask() -> Int }\n\
     fn compute() -> Int with Ask {\n\
       let a = ask()\n\
       a + 1\n\
     }\n\
     fn f() -> Int {\n\
       handle compute() {\n\
         ask() => resume(1)\n\
       }\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn calling_an_unbound_callee_variable_stays_effect_polymorphic() {
  // Item #12: calling a value whose type is still an unbound
  // variable binds a fresh row variable, not a pure row, so an
  // effectful function passed for it performs its effects in the
  // enclosing (pure) function.
  let diagnostics = check(
    "effect Boom { fn boom() -> Int }\n\
     fn go() -> Int with Boom = Boom::boom()\n\
     export fn f() -> Int {\n\
       let applyIt = (g) => g(1)\n\
       applyIt(go)\n\
     }\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("Boom")),
    "{diagnostics:?}"
  );
}
