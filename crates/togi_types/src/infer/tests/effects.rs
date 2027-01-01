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
fn ctl_clause_mismatch_hints_at_resume_but_fn_clause_does_not() {
  // A5: returning from a `ctl` clause without `resume(...)` aborts
  // the whole `handle`; the mismatch hint says so.
  let diagnostics = check(
    "effect Charge { ctl charge(cost: Int) -> Bool }\n\
     fn run(left: Int) -> Array<String> with Charge {\n  \
       handle charge(1) {\n  \
         charge(cost) => { if cost <= left { resume(true) } else { false } }\n  \
       }\n\
     }\n",
  );
  assert!(
    diagnostics.iter().any(|d| {
      d.contains("togi/type-mismatch")
        && d.contains("expected Array<String>, found Bool")
        && d
          .contains("returning from a `ctl` clause without `resume(...)` aborts the whole `handle`")
    }),
    "{diagnostics:?}"
  );
  // An `fn` clause returns to its caller, so its mismatch carries
  // no `resume(...)` hint.
  let diagnostics = check(
    "effect Check { fn check(cost: Int) -> Bool }\n\
     fn run(left: Int) -> Bool with Check {\n  \
       handle check(1) {\n  \
         check(cost) => { if cost <= left { true } else { 'x' } }\n  \
       }\n\
     }\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")
      && d.contains("expected Bool, found String")
      && !d.contains("resume(...)")),
    "{diagnostics:?}"
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("aborts the whole `handle`")),
    "{diagnostics:?}"
  );
  // An unrelated mismatch inside a `ctl` clause body (not its tail)
  // must NOT get the abort/resume hint.
  let diagnostics = check(
    "effect Charge { ctl charge(cost: Int) -> Bool }\n\
     fn run() -> Array<String> with Charge {\n  \
       handle charge(1) {\n  \
         charge(cost) => { let n: Int = 'x'\n resume(true) }\n  \
       }\n\
     }\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("expected Int, found String")),
    "{diagnostics:?}"
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("aborts the whole `handle`")),
    "{diagnostics:?}"
  );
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
  // (a) ctl callback via literal spread: the spread expands
  // exactly like the positional argument, and an `Array` method
  // loops over it in codegen (ADR-0007, ticket 04), so the f's
  // declared `Abort` row makes it clean.
  let diagnostics = check(
    "effect Abort { ctl abort() -> Never }\n\
     fn f(xs: Array<Int>) -> Array<Int> with Abort = xs.map(...[x => Abort::abort()])\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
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
fn operation_rows_declare_async_and_js() {
  // ADR-0016: performing an operation that declares `with Async`
  // performs `Async`, so the call needs `.await` like any other
  // `Async` call; a declared `with Js` joins the performer's row.
  let declared = "\
effect Http { fn get(url: String) -> String with Async }
fn page() -> String with Http + Async = get('u').await
export fn main() -> String with Async + Js = handle page().await {
  get(url) => Promise.resolve(url).await
}
console.log(main().await)
";
  let diagnostics = check(declared);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");

  let unawaited = "\
effect Http { fn get(url: String) -> String with Async }
export fn page() -> String with Http + Async = get('u')
";
  let diagnostics = check(unawaited);
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/missing-await")),
    "{diagnostics:?}"
  );

  let js = "\
effect Http { fn get(url: String) -> String with Js }
export fn page() -> String with Http = get('u')
";
  let diagnostics = check(js);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-effects") && d.contains("Js")),
    "{diagnostics:?}"
  );
}

#[test]
fn fn_clause_performing_undeclared_async_is_an_effect_mismatch() {
  // ADR-0016: an `fn` clause returns to the operation's caller, so
  // it may perform `Async` only when the operation declares it.
  let diagnostics = check(
    "effect Http { fn get(url: String) -> String }\n\
     fn page() -> String with Http = get('u')\n\
     fn main() -> String with Async + Js = handle page() {\n\
       get(url) => Promise.resolve(url).await\n\
     }\n\
     console.log(main().await)\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch")
        && d.contains("`get`")
        && d.contains("with Async")),
    "{diagnostics:?}"
  );
}

#[test]
fn fn_clause_performing_an_outer_ctl_effect_is_an_effect_mismatch() {
  // ADR-0016: an `fn` clause cannot yield to an outer `ctl` handler;
  // the operation must be `ctl` for its clause to run as enclosing
  // code. A `ctl` effect handled inside the clause itself is fine.
  let diagnostics = check(
    "effect Abort { ctl abort(reason: String) -> Never }\n\
     effect Log { fn log(message: String) -> String }\n\
     fn work() -> String with Log = log('x')\n\
     fn main() -> String =\n\
       handle handle work() {\n\
         log(message) => abort('inner')\n\
       } {\n\
         abort(reason) => reason\n\
       }\n\
     console.log(main())\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch")
        && d.contains("`log`")
        && d.contains("ctl")
        && d.contains("Abort")),
    "{diagnostics:?}"
  );

  let diagnostics = check(
    "effect Abort { ctl abort(reason: String) -> Never }\n\
     effect Log { fn log(message: String) -> String }\n\
     fn work() -> String with Log = log('x')\n\
     fn main() -> String = handle work() {\n\
       log(message) => handle abort('x') { abort(r) => r }\n\
     }\n\
     console.log(main())\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn fn_clause_performing_an_effect_variable_is_an_effect_mismatch() {
  // `e` may be `Async` or `ctl`, which the clause cannot perform.
  let diagnostics = check(
    "effect Http { fn get(url: String) -> String }\n\
     fn page() -> Int with Http = get('abc').length\n\
     export fn withGet<e>(f: fn(String) -> String with e) -> Int with e =\n\
       handle page() { get(u) => f(u) }\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("effect variable `e`")),
    "{diagnostics:?}"
  );
}

#[test]
fn fn_clause_calling_a_pure_closure_parameter_is_accepted() {
  let diagnostics = check(
    "effect Http { fn get(url: String) -> String }\n\
     fn page() -> Int with Http = get('abc').length\n\
     export fn withGet(f: fn(String) -> String) -> Int = handle page() { get(u) => f(u) }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn operation_row_terms_other_than_async_and_js_are_rejected() {
  // ADR-0016: only the native effects may be declared on an operation.
  let diagnostics = check(
    "effect Log { fn log(message: String) -> () }\n\
     effect Http { fn get(url: String) -> String with Log }\n\
     fn page() -> String with Http = get('u')\n\
     console.log(handle page() { get(url) => url })\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch")
        && d.contains("`Log`")
        && d.contains("`Async`")
        && d.contains("`Js`")),
    "{diagnostics:?}"
  );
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

#[test]
fn waiting_std_operations_declare_async() {
  // ADR-0030: every `Task` operation but `spawn`, and `Net.fetch`,
  // performs `Async`, so the call is awaited and the row says so.
  for (row, call) in [
    ("Task", "sleep(1)"),
    ("Task", "all([() => 1])"),
    ("Task", "race([() => 1])"),
    ("Task", "allMap([1], x => x)"),
    ("Net", "Net::fetch('data:,x')"),
  ] {
    let awaited = check(&format!(
      "export fn f() -> () with {row} + Async {{\n  let _ = {call}.await\n}}\n"
    ));
    assert!(awaited.is_empty(), "{call}: {awaited:?}");
    let bare = check(&format!(
      "export fn f() -> () with {row} + Async {{\n  let _ = {call}\n}}\n"
    ));
    assert!(
      bare.iter().any(|d| d.contains("togi/missing-await")),
      "{call}: {bare:?}"
    );
    let undeclared = check(&format!(
      "export fn f() -> () with {row} {{\n  let _ = {call}.await\n}}\n"
    ));
    assert!(
      undeclared
        .iter()
        .any(|d| d.contains("togi/missing-effects") && d.contains("Async")),
      "{call}: {undeclared:?}"
    );
  }
}

#[test]
fn option_result_combinators_are_effect_polymorphic() {
  let delayed = "fn delayed(v: Int) = new Promise(resolve => { setTimeout(() => resolve(v), 1) })\n\
    fn load(n: Int) -> Int with Async + Js = delayed(n * 2).await\n";
  // A named `Async` callback: the combinator call performs `Async`
  // and must be awaited, like an `Array` hom call.
  let awaited = check(&format!(
    "{delayed}export fn f(opt: Option<Int>) -> Option<Int> with Async + Js = opt.map(load).await\n"
  ));
  assert!(awaited.is_empty(), "{awaited:?}");
  let bare = check(&format!(
    "{delayed}export fn f(opt: Option<Int>) -> Option<Int> with Async + Js = opt.map(load)\n"
  ));
  assert!(
    bare.iter().any(|d| d.contains("togi/missing-await")),
    "{bare:?}"
  );
  let undeclared = check(&format!(
    "{delayed}export fn f(opt: Option<Int>) -> Option<Int> = opt.map(load).await\n"
  ));
  assert!(
    undeclared
      .iter()
      .any(|d| d.contains("togi/missing-effects") && d.contains("Async")),
    "{undeclared:?}"
  );
  // A literal `Async` closure and an `Async` `unwrapOrElse` fallback.
  let literal = check(&format!(
    "{delayed}export fn f(opt: Option<Int>) -> Int with Async + Js = opt.unwrapOrElse(() => delayed(9).await).await\n\
     export fn g(res: Result<Int, String>) -> Int with Async + Js = res.unwrapOrElse(e => delayed(e.length).await).await\n\
     export fn h(opt: Option<Int>) -> Option<Int> with Async + Js = opt.andThen(x => Some(delayed(x).await)).await\n"
  ));
  assert!(literal.is_empty(), "{literal:?}");
  // A `ctl` callback (named and literal) performed by the combinator
  // inside its handle.
  let ctl = check(
    "effect Ask { ctl ask() -> Int }\n\
     fn step(n: Int) -> Int with Ask = n + ask()\n\
     export fn f(opt: Option<Int>) -> Option<Int> with Ask = handle opt.map(step) { ask() => resume(10) }\n\
     export fn g(opt: Option<Int>) -> Option<Int> with Ask = handle opt.map(x => x + ask()) { ask() => resume(10) }\n\
     export fn h(res: Result<Int, String>) -> Result<Int, String> with Ask = handle res.andThen(x => Ok(x + ask())) { ask() => resume(10) }\n\
     export fn i(res: Result<Int, String>) -> Result<Int, Int> with Ask = handle res.mapErr(e => e.length + ask()) { ask() => resume(10) }\n",
  );
  assert!(ctl.is_empty(), "{ctl:?}");
  // Unhandled, the `ctl` effect is reported at the combinator.
  let unhandled = check(
    "effect Ask { ctl ask() -> Int }\n\
     fn step(n: Int) -> Int with Ask = n + ask()\n\
     export fn f(opt: Option<Int>) -> Option<Int> = opt.map(step)\n",
  );
  assert!(unhandled.iter().any(|d| d.contains("Ask")), "{unhandled:?}");
  // An effect variable flows through the combinator.
  let poly = check(
    "export fn f<e>(opt: Option<Int>, g: fn(Int) -> Int with e) -> Option<Int> with e = opt.map(g)\n\
     export fn h<e>(res: Result<Int, String>, g: fn(Int) -> Result<Int, String> with e) -> Result<Int, String> with e = res.andThen(g)\n",
  );
  assert!(poly.is_empty(), "{poly:?}");
}

#[test]
fn unwrap_or_and_ok_or_do_not_propagate_a_value_rows() {
  // `unwrapOr`/`okOr` take a plain value, not a callback they
  // invoke: an `Async` function stored as the payload/default must
  // not make the combinator call itself require `.await`.
  let diagnostics = check(
    "export fn f(opt: Option<fn() -> Int with Async>, fallback: fn() -> Int with Async) -> fn() -> Int with Async = opt.unwrapOr(fallback)\n\
     export fn g(opt: Option<Int>, err: fn() -> Int with Async) -> Result<Int, fn() -> Int with Async> = opt.okOr(err)\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  assert!(
    !diagnostics.iter().any(|d| d.contains("togi/missing-await")),
    "{diagnostics:?}"
  );
}

#[test]
fn spawn_keeps_the_async_of_its_task() {
  // ADR-0030: the task's `Async` stops at `spawn`; its other effects
  // reach the caller, and there is nothing to await.
  let diagnostics = check(
    "fn load() with Task + Async + Js {\n  sleep(1).await\n  console.log('x')\n}\n\
     export fn named() -> () with Task + Js = spawn(load)\n\
     export fn arrow() -> () with Task + Js = spawn(() => load().await)\n\
     export fn sync() -> () with Task = spawn(() => 1)\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check(
    "fn load() with Task + Async + Js {\n  sleep(1).await\n  console.log('x')\n}\n\
     export fn f() -> () with Task = spawn(load)\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-effects") && d.contains("Js") && !d.contains("Async")),
    "{diagnostics:?}"
  );
  let diagnostics = check("export fn f() -> () with Task + Async {\n  spawn(() => 1).await\n}\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/needless-await")),
    "{diagnostics:?}"
  );
}

#[test]
fn ctl_closure_passed_to_a_task_operation_is_rejected() {
  for call in [
    "spawn(risky)",
    "all([risky]).await",
    "race([risky]).await",
    "allMap([1], x => raise('q')).await",
  ] {
    let diagnostics = check(&format!(
      "effect Raise {{ ctl raise(message: String) -> Int }}\n\
       fn risky() -> Int with Raise = raise('x')\n\
       export fn f() -> () with Task + Async + Raise {{\n  let _ = {call}\n}}\n"
    ));
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/effect-mismatch")
          && d.contains("ctl effect `Raise`")
          && d.contains("Task::")),
      "{call}: {diagnostics:?}"
    );
  }
  let diagnostics = check(
    "effect Raise { ctl raise(message: String) -> Int }\n\
     fn risky() -> Int with Raise = raise('x')\n\
     export fn f() -> Array<Int> with Task + Async =\n\
       all([() => handle risky() { raise(_) => 1 }]).await\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// The `BodyTypes` of the function item named `name` in `main.tg`.
fn body_types_named(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: SourceFile,
  name: &str,
) -> super::super::BodyTypes {
  let tree = togi_hir::module_item_tree(db, file);
  for item in &tree.items {
    if let togi_hir::Item::Function(f) = item
      && f.name == name
    {
      let id = f.id;
      return super::super::infer_body(db, package, file, id).clone();
    }
  }
  panic!("no function named {name}");
}

fn single_file(source: &str) -> (togi_db::Database, togi_db::Package, SourceFile) {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  (db, package, file)
}

#[test]
fn call_conventions_record_instantiated_and_enclosing_rows() {
  // ADR-0007 (ticket 03): after solving, a call to `twice` with an
  // `Async` callback records Async with no enclosing variable,
  // while the call through the parameter inside `twice` records
  // the enclosing function's variable.
  let source = "\
fn load(n: Int) -> Int with Async = n\n\
fn twice<e>(f: fn(Int) -> Int with e) -> Int with e = f(1) + f(2)\n\
fn main() -> Int with Async {\n  twice(load).await\n}\n\
fn pure() -> Int = twice(x => x)\n";
  let (db, package, file) = single_file(source);
  assert!(check(source).is_empty(), "{:?}", check(source));

  let main = body_types_named(&db, package, file, "main");
  let twice_call = main
    .call_conventions
    .iter()
    .find(|(_, convention)| convention.is_async && !convention.is_ctl && !convention.enclosing)
    .expect("the `twice(load)` call records Async");
  let _ = twice_call;

  let twice = body_types_named(&db, package, file, "twice");
  assert!(
    twice
      .call_conventions
      .iter()
      .any(|(_, convention)| convention.enclosing),
    "calls through `f` record the enclosing variant: {:?}",
    twice.call_conventions
  );

  let pure = body_types_named(&db, package, file, "pure");
  assert!(
    pure.call_conventions.iter().any(|(_, convention)| {
      !convention.is_async && !convention.is_ctl && !convention.enclosing
    }),
    "a pure instantiation records Direct: {:?}",
    pure.call_conventions
  );
}

#[test]
fn value_conventions_record_own_and_slot_rows() {
  // A pure closure in a `ctl` slot and a pure function passed to a
  // `ctl` parameter both record own=Direct, slot=Gen (ADR-0007).
  let source = "\
effect Ask { ctl ask() -> Int }\n\
fn runGen(f: fn(Int) -> Int with Ask) -> Int with Ask = f(1)\n\
fn inc(x: Int) -> Int = x + 1\n\
fn main() -> Int with Ask {\n  let cb: fn(Int) -> Int with Ask = x => x + 1\n  runGen(inc) + cb(2)\n}\n";
  let (db, package, file) = single_file(source);
  assert!(check(source).is_empty(), "{:?}", check(source));
  let main = body_types_named(&db, package, file, "main");
  let slots = main
    .value_conventions
    .iter()
    .filter(|(_, vc)| {
      !vc.own.is_async
        && !vc.own.is_ctl
        && !vc.own.enclosing
        && vc
          .slot
          .is_some_and(|slot| slot.is_ctl && !slot.is_async && !slot.enclosing)
    })
    .count();
  assert!(
    slots >= 2,
    "the closure and `inc` record a Gen slot: {:?}",
    main.value_conventions
  );
}

#[test]
fn two_effect_variables_join_in_one_call_convention() {
  let source = "\
effect Ask { ctl ask() -> Int }\n\
fn load(n: Int) -> Int with Async = n\n\
fn ask1(n: Int) -> Int with Ask = ask() + n\n\
fn both<e1, e2>(f: fn(Int) -> Int with e1, g: fn(Int) -> Int with e2) -> Int with e1 + e2 = f(1) + g(2)\n\
fn main() -> Int with Async + Ask {\n  both(load, ask1).await\n}\n";
  let (db, package, file) = single_file(source);
  assert!(check(source).is_empty(), "{:?}", check(source));
  let main = body_types_named(&db, package, file, "main");
  assert!(
    main
      .call_conventions
      .iter()
      .any(|(_, c)| c.is_async && c.is_ctl && !c.enclosing),
    "Async and ctl join to AsyncGen: {:?}",
    main.call_conventions
  );
}

#[test]
fn method_effect_variables_instantiate_at_calls() {
  // F9: a `ctl` closure fits a method's effect variable (the
  // nested `with e` freshens like a plain function's).
  let source = "\
effect Ask { ctl ask() -> Int }\n\
struct Box { v: Int }\n\
fn Box::apply<e>(self, f: fn(Int) -> Int with e) -> Int with e = f(self.v)\n\
fn incAsk(x: Int) -> Int with Ask = x + ask()\n\
fn main() -> Int with Ask {\n  let b = Box { v: 1 }\n  b.apply(incAsk) + Box::apply(b, incAsk)\n}\n";
  assert!(check(source).is_empty(), "{:?}", check(source));
}

#[test]
fn namespace_member_calls_record_their_rows() {
  // F22: `ns.member` calls record the member's row, including
  // through a re-exported namespace.
  let lib = "\
export effect Ask { ctl ask() -> Int }\n\
export fn getAsk() -> Int with Ask = ask() + 1\n\
export fn mapEff<A, B, e>(xs: Array<A>, f: fn(A) -> B with e) -> Array<B> with e {\n  let mut out: Array<B> = []\n  for x in xs { out.push(f(x)) }\n  out\n}\n";
  let barrel = "export * from './lib.tg'\nexport * as libNs from './lib.tg'\n";
  let main = "\
import * as lib from './lib.tg'\n\
import { libNs, Ask, ask } from './barrel.tg'\n\
import { getAsk } from './lib.tg'\n\
fn incAsk(x: Int) -> Int with Ask = x + ask()\n\
fn go() -> Int with Ask {\n  handle lib.getAsk() { ask() => resume(1) } + handle libNs.getAsk() { ask() => resume(1) }\n}\n\
fn go2() -> Array<Int> with Ask {\n  handle lib.mapEff([1], incAsk) { ask() => resume(1) }\n}\n";
  let diagnostics = check_package(
    &[("lib.tg", lib), ("barrel.tg", barrel), ("main.tg", main)],
    "main.tg",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn handle_replaces_the_std_effects() {
  let diagnostics = check(
    "fn work() -> Number with Clock = now()\n\
     fn page() -> String with Net + Async = fetch('u').await\n\
     export fn main() -> Number with Async + Js {\n\
       let body = handle page().await { fetch(url) => Promise.resolve(url).await }\n\
       handle work() { now() => body.length }\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn std_handler_clauses_are_checked_like_user_ones() {
  let missing = check(
    "fn work() with Console { log('x') }\n\
     handle work() { log(message) => () }\n",
  );
  for operation in ["error", "warn"] {
    assert!(
      missing
        .iter()
        .any(|d| d.contains("togi/missing-handler-clause")
          && d.contains("`Console`")
          && d.contains(&format!("operation `{operation}`"))),
      "{missing:?}"
    );
  }
  let wrong = check(
    "fn work() -> Number with Clock = now()\n\
     handle work() { now() => 'noon' }\n",
  );
  assert!(
    wrong.iter().any(|d| d.contains("togi/type-mismatch")),
    "{wrong:?}"
  );
  // Only `Net.fetch` declares `Async`.
  let waits = check(
    "fn work() -> Number with Clock = now()\n\
     handle work() { now() => Promise.resolve(1).await }\n",
  );
  assert!(
    waits
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`now`")),
    "{waits:?}"
  );
}

#[test]
fn a_clause_for_a_task_operation_says_task_cannot_be_handled() {
  for (operation, params) in [
    ("all", "tasks"),
    ("allMap", "items, f"),
    ("race", "tasks"),
    ("sleep", "ms"),
    ("spawn", "task"),
  ] {
    let diagnostics = check(&format!(
      "fn work() with Task + Async {{ sleep(1).await }}\n\
       export fn main() with Task + Async = handle work().await {{ {operation}({params}) => () }}\n"
    ));
    assert!(
      diagnostics.iter().any(|d| d.contains(&format!(
        "`{operation}` is an operation of the std effect `Task`, which `handle` cannot replace"
      ))),
      "{diagnostics:?}"
    );
  }
}

#[test]
fn a_declared_effect_shadows_the_std_one_in_a_handle() {
  let diagnostics = check(
    "effect Clock { fn now() -> String }\n\
     fn work() -> String with Clock = now()\n\
     export fn main() -> String = handle work() { now() => 'noon' }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn return_function_type_must_name_every_effect_variable() {
  // `pick` returns `f` at `e1`'s row while `e2` is still free: the
  // returned function's convention is unknowable at its call sites.
  let diagnostics = check(
    "fn pick<e1, e2>(f: fn(Int) -> Int with e1, g: fn(Int) -> Int with e2) -> fn(Int) -> Int with e1 = f\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/return-effect-var") && d.contains("e2")),
    "{diagnostics:?}"
  );
  // Naming the whole join is accepted, as is a non-function return.
  let ok = check(
    "fn pick<e1, e2>(f: fn(Int) -> Int with e1, g: fn(Int) -> Int with e2) -> fn(Int) -> Int with e1 + e2 = f\n\
     fn both<e1, e2>(f: fn(Int) -> Int with e1, g: fn(Int) -> Int with e2) -> Int with e1 + e2 = f(1) + g(2)\n",
  );
  assert!(ok.is_empty(), "{ok:?}");
}

#[test]
fn a_mut_function_keeps_the_row_it_started_with() {
  // Calls before the assignment (or in a loop, or in a closure) were
  // compiled for a plain function.
  let asks = "effect Ask { ctl ask() -> Int }\nfn asks(x: Int) -> Int with Ask = x + ask()\n";
  for value in ["(x: Int) => x", "Some((x: Int) => x)"] {
    let assigned = value.replace("(x: Int) => x", "asks");
    let diagnostics = check(&format!(
      "{asks}fn m() {{\n  let mut f = {value}\n  f = {assigned}\n}}\n"
    ));
    assert!(
      diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
      "{value}: {diagnostics:?}"
    );
  }
  let ok = check(&format!(
    "{asks}fn m() {{\n  let mut f: fn(Int) -> Int with Ask = x => x\n  f = asks\n  let mut g = asks\n  g = x => x\n  let mut n = 1\n  n = 2.5\n}}\n"
  ));
  assert!(ok.is_empty(), "{ok:?}");
}
