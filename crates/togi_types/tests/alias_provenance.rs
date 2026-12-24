//! Provenance through aliases: namespace-import aliases/destructures
//! held to the entry-export set (HIGH-2), and extern objects extracted
//! from a JS dependency held to their `.d.ts` escape verdicts (HIGH-3).

use std::sync::atomic::{AtomicUsize, Ordering};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn diagnostics_of(dir: &std::path::Path, main: &str) -> Vec<String> {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), main.to_owned(), FileKind::Tg);
  let package = Package::new(&db, dir.to_string_lossy().into_owned(), vec![file]);
  togi_types::module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect()
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> std::path::PathBuf {
  let dir = std::env::temp_dir().join(format!(
    "togi-alias-prov-{tag}-{}-{}",
    std::process::id(),
    COUNTER.fetch_add(1, Ordering::Relaxed)
  ));
  std::fs::create_dir_all(&dir).expect("temp dir");
  dir
}

/// Diagnostics of `main` beside a togi-source bare package `aa` whose
/// entry exports only `pubFn` (`secret` lives in a non-entry sibling).
fn check_with_aa_source(main: &str) -> Vec<String> {
  let dir = temp_dir("ns");
  let pkg = dir.join("node_modules/aa");
  std::fs::create_dir_all(&pkg).expect("pkg dir");
  std::fs::write(
    pkg.join("package.json"),
    "{\n  \"name\": \"aa\",\n  \"type\": \"module\",\n  \"exports\": { \".\": \"./index.tg\", \"./*.tg\": \"./*.tg\" }\n}\n",
  )
  .expect("package.json");
  std::fs::write(pkg.join("index.tg"), "export fn pubFn() -> Int = 1\n").expect("index.tg");
  std::fs::write(pkg.join("internal.tg"), "export fn secret() -> Int = 2\n").expect("internal.tg");
  let diagnostics = diagnostics_of(&dir, main);
  let _ = std::fs::remove_dir_all(&dir);
  diagnostics
}

/// Diagnostics of `main` with a bare `dep-togi` resolving to `dts`.
fn check_with_bare_dep(dts: &str, main: &str) -> Vec<String> {
  let dir = temp_dir("bare");
  let pkg = dir.join("node_modules/dep-togi/dist");
  std::fs::create_dir_all(&pkg).expect("pkg dir");
  std::fs::write(
    dir.join("node_modules/dep-togi/package.json"),
    "{\n  \"name\": \"dep-togi\",\n  \"types\": \"./missing.d.ts\",\n  \"main\": \"./dist/index.js\",\n\
     \n  \"exports\": {\n    \".\": {\n      \"types\": \"./dist/index.d.ts\",\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  )
  .expect("package.json");
  std::fs::write(pkg.join("index.d.ts"), dts).expect("index.d.ts");
  std::fs::write(
    pkg.join("index.js"),
    "export const api = {};\nexport const el = {};\n",
  )
  .expect("index.js");
  let diagnostics = diagnostics_of(&dir, main);
  let _ = std::fs::remove_dir_all(&dir);
  diagnostics
}

/// Diagnostics of `main` with a relative `./lib.d.ts` holding `lib`.
fn check_with_lib_dts(lib: &str, main: &str) -> Vec<String> {
  let dir = temp_dir("lib");
  std::fs::write(dir.join("lib.d.ts"), lib).expect("lib.d.ts");
  let diagnostics = diagnostics_of(&dir, main);
  let _ = std::fs::remove_dir_all(&dir);
  diagnostics
}

fn assert_missing_export(diagnostics: &[String], member: &str) {
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-export") && d.contains(member)),
    "{diagnostics:?}"
  );
}

fn assert_async_rejected(diagnostics: &[String]) {
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
}

#[test]
fn namespace_call_results_are_checked_against_entry_exports() {
  // Direct call result: `get().secret()` where `get` returns the
  // namespace itself.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       fn get() = aa\n\
       export fn go() -> Int with Js = get().secret()\n",
    ),
    "secret",
  );
  // Through a binding: `let x = get(); x.secret()`.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       fn get() = aa\n\
       export fn go() -> Int with Js {\n\
         let x = get()\n\
         x.secret()\n\
       }\n",
    ),
    "secret",
  );
  // The callee builds the namespace through its own local alias.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       fn get() {\n\
         let x = aa\n\
         x\n\
       }\n\
       export fn go() -> Int with Js = get().secret()\n",
    ),
    "secret",
  );
  // Two hops through same-module functions.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       fn inner() = aa\n\
       fn outer() = inner()\n\
       export fn go() -> Int with Js = outer().secret()\n",
    ),
    "secret",
  );
  // Destructured from a call result.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       fn get() = aa\n\
       export fn go() -> Int with Js {\n\
         let { secret } = get()\n\
         secret()\n\
       }\n",
    ),
    "secret",
  );
  // Clean controls: entry members through call results pass.
  for main in [
    "import * as aa from 'aa'\n\
     fn get() = aa\n\
     export fn go() -> Int with Js = get().pubFn()\n",
    "import * as aa from 'aa'\n\
     fn get() = aa\n\
     export fn go() -> Int with Js {\n\
       let x = get()\n\
       x.pubFn()\n\
     }\n",
  ] {
    let diagnostics = check_with_aa_source(main);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/missing-export")),
      "{diagnostics:?} for {main:?}"
    );
  }
  // Shadowing control: a local closure bound under the callee name
  // is not the module `fn`, so no tracing (and no diagnostic).
  let diagnostics = check_with_aa_source(
    "import * as aa from 'aa'\n\
     fn get() = aa\n\
     export fn go() -> Int with Js {\n\
       let get = () => { secret: 1 }\n\
       get().secret\n\
     }\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-export")),
    "{diagnostics:?}"
  );
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn namespace_alias_member_accesses_are_checked_against_entry_exports() {
  // Plain alias: `let x = aa; x.secret()`.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let x = aa\n\
         x.secret()\n\
       }\n",
    ),
    "secret",
  );
  // Alias chain: `let y = x`.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let x = aa\n\
         let y = x\n\
         y.secret()\n\
       }\n",
    ),
    "secret",
  );
  // Assignment alias: `x = aa`.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let mut x = aa\n\
         x = aa\n\
         x.secret()\n\
       }\n",
    ),
    "secret",
  );
  // Destructured member: `let { secret } = aa; secret()`.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let { secret } = aa\n\
         secret()\n\
       }\n",
    ),
    "secret",
  );
  // Renamed destructure: `let { secret: s } = aa; s()`.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let { secret: s } = aa\n\
         s()\n\
       }\n",
    ),
    "secret",
  );
  // Top-level alias: `let ss = aa` at module level.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       let ss = aa\n\
       export fn go() -> Int with Js = ss.secret()\n",
    ),
    "secret",
  );
  // Top-level destructure used from a function body.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       let { secret } = aa\n\
       export fn go() -> Int with Js = secret()\n",
    ),
    "secret",
  );
  // Extracted member access: `let s = aa.secret; s()`.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let s = aa.secret\n\
         s()\n\
       }\n",
    ),
    "secret",
  );
  // Clean controls: entry members through every aliasing form pass.
  for main in [
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let x = aa\n\
       x.pubFn()\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let { pubFn } = aa\n\
       pubFn()\n\
     }\n",
    "import * as aa from 'aa'\n\
     let ss = aa\n\
     export fn go() -> Int with Js = ss.pubFn()\n",
  ] {
    let diagnostics = check_with_aa_source(main);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/missing-export")),
      "{diagnostics:?} for {main:?}"
    );
  }
  // Shadowing control: a local record's own `secret` field, and a
  // parameter shadowing the namespace name, are not entry accesses.
  let diagnostics = check_with_aa_source(
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let x = { secret: 1 }\n\
       x.secret\n\
     }\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-export")),
    "{diagnostics:?}"
  );
}

const VOID_DTS: &str = "export declare const api: {\n\
  register: (f: () => void) => void,\n\
  sub: { register: (f: () => void) => void }\n\
  };\n\
  export declare const el: { onclick: () => void };\n\
  export declare function getApi(): { register: (f: () => void) => void };\n";
const PROMISE_DTS: &str = "export declare const api: {\n\
  register: (f: () => Promise<void>) => void,\n\
  sub: { register: (f: () => Promise<void>) => void }\n\
  };\n\
  export declare const el: { onclick: () => Promise<void> };\n\
  export declare function getApi(): { register: (f: () => Promise<void>) => void };\n";
const LATER: &str = "fn later() -> Int with Async = 1\n";

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn extracted_extern_objects_keep_their_escape_verdicts() {
  // Member call on an extracted namespace object.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Member assignment on an extracted namespace object.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let el = dep.el\n\
       el.onclick = () => later().await\n\
       }}\n"
    ),
  ));
  // Deep member chain through an extracted object.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       api.sub.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Extracted sub-object: `let sub = dep.api.sub`.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let sub = dep.api.sub\n\
       sub.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Destructured namespace member, then member call.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let {{ api }} = dep\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Destructured member function called directly.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let {{ register }} = dep.api\n\
       register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Extracted member function called by its alias name.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let register = dep.api.register\n\
       register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Alias chain through another provenance-tracked binding.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let a1 = dep.api\n\
       let a2 = a1\n\
       a2.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Named-import object extracted into a local alias.
  assert_async_rejected(&check_with_lib_dts(
    VOID_DTS,
    &format!(
      "import {{ api, el }} from './lib.d.ts'\n{LATER}export fn go() -> () with Js {{\n\
       let a2 = api\n\
       a2.register(() => later().await)\n\
       }}\n"
    ),
  ));
  assert_async_rejected(&check_with_lib_dts(
    VOID_DTS,
    &format!(
      "import {{ api, el }} from './lib.d.ts'\n{LATER}export fn go() -> () with Js {{\n\
       let el2 = el\n\
       el2.onclick = () => later().await\n\
       }}\n"
    ),
  ));
  // Call result on a genuine dep root.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.getApi()\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Top-level extracted object used from a function body.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}let api = dep.api\n\
       export fn go() -> () with Js = api.register(() => later().await)\n"
    ),
  ));
  // `Promise`-accepting declarations stay clean through extraction.
  for main in [
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let el = dep.el\n\
       el.onclick = () => later().await\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.getApi()\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
  ] {
    let diagnostics = check_with_bare_dep(PROMISE_DTS, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
  // Pure callback through an extracted object: clean.
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    "import * as dep from 'dep-togi'\n\
     export fn go() -> () with Js {\n\
       let api = dep.api\n\
       api.register(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // Local-object control: the same shape on a parameter-derived
  // value carries no dep provenance and no Async escape diagnostic.
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    &format!(
      "{LATER}export fn go(p: Int) -> () with Js {{\n\
       let _ = p\n\
       }}\n"
    ),
  );
  assert!(
    !diagnostics.iter().any(|d| d.contains("`Async`")),
    "{diagnostics:?}"
  );
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn extern_objects_keep_escape_verdicts_through_calls_closures_and_pipes() {
  // Closure-returned object, member call on the call result.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = () => api\n\
       f().register(() => later().await)\n\
       }}\n"
    ),
  ));
  // The same through a binding of the call result.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = () => api\n\
       let a2 = f()\n\
       a2.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Same-module function returning the extracted object.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}fn getApi() = dep.api\n\
       export fn go() -> () with Js = getApi().register(() => later().await)\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}fn getApi() {{\n\
         let api = dep.api\n\
         api\n\
       }}\n\
       export fn go() -> () with Js = getApi().register(() => later().await)\n"
    ),
  ));
  // Pipe-capture member call on the piped receiver.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       api |> _.register(() => later().await)\n\
       }}\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js = dep.api |> _.register(() => later().await)\n"
    ),
  ));
  // `Promise`-accepting declarations stay clean through every form.
  for main in [
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = () => api\n\
       f().register(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}fn getApi() = dep.api\n\
       export fn go() -> () with Js = getApi().register(() => later().await)\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js = dep.api |> _.register(() => later().await)\n"
    ),
  ] {
    let diagnostics = check_with_bare_dep(PROMISE_DTS, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
  // Pure callbacks through the same forms: clean.
  for main in [
    "import * as dep from 'dep-togi'\n\
     export fn go() -> () with Js {\n\
       let api = dep.api\n\
       let f = () => api\n\
       f().register(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
    "import * as dep from 'dep-togi'\n\
     export fn go() -> () with Js {\n\
       let api = dep.api\n\
       api |> _.register(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
  ] {
    let diagnostics = check_with_bare_dep(VOID_DTS, main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
  // Genuine dep direct forms still reject as before (control).
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js = dep.api.register(() => later().await)\n"
    ),
  ));
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn namespace_origins_flow_through_identity_call_arguments_and_pipes() {
  // Same-module generic identity `fn`: the caller's argument
  // origin substitutes for the return-position parameter.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       fn id<T>(x: T) -> T = x\n\
       export fn go() -> Int with Js = id(aa).secret()\n",
    ),
    "secret",
  );
  // Local identity closure bound to a name.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => x\n\
         f(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Literal identity closure applied at the call site.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js = ((x) => x)(aa).secret()\n",
    ),
    "secret",
  );
  // Nested identity applications substitute through both calls.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => x\n\
         f(f(aa)).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Through a binding of the identity call result.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => x\n\
         let y = f(aa)\n\
         y.secret()\n\
       }\n",
    ),
    "secret",
  );
  // Pipe chain: the piped namespace flows as the first argument
  // through the identity closure, then into the capture member.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => x\n\
         aa |> f |> _.secret()\n\
       }\n",
    ),
    "secret",
  );
  // Direct pipe capture member call.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js = aa |> _.secret()\n",
    ),
    "secret",
  );
  // Clean controls: entry members through every identity/pipe
  // spelling pass.
  for main in [
    "import * as aa from 'aa'\n\
     fn id<T>(x: T) -> T = x\n\
     export fn go() -> Int with Js = id(aa).pubFn()\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = (x) => x\n\
       f(aa).pubFn()\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js = ((x) => x)(aa).pubFn()\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = (x) => x\n\
       aa |> f |> _.pubFn()\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js = aa |> _.pubFn()\n",
  ] {
    let diagnostics = check_with_aa_source(main);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/missing-export")),
      "{diagnostics:?} for {main:?}"
    );
  }
  // Identity over a clean local object: its own `secret` field is
  // no entry access, so nothing reports.
  let diagnostics = check_with_aa_source(
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = (x) => x\n\
       let o = { secret: 1 }\n\
       f(o).secret\n\
     }\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-export")),
    "{diagnostics:?}"
  );
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn pipe_captures_resolve_per_pipe_without_poisoning_each_other() {
  // Namespace: an innocent pipe first, then the secret capture.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let x = 1\n\
         let _ = x |> _.pubFn\n\
         aa |> _.secret()\n\
       }\n",
    ),
    "secret",
  );
  // Clean control: entry member capture after an innocent pipe.
  let diagnostics = check_with_aa_source(
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let x = 1\n\
       let _ = x |> _.pubFn\n\
       aa |> _.pubFn()\n\
     }\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-export")),
    "{diagnostics:?}"
  );
  // Extern: an innocent pipe first, then the async escape capture.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let _ = 1 |> _.register(() => 1)\n\
       api |> _.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Clean control: `Promise`-accepting declaration after an innocent pipe.
  let diagnostics = check_with_bare_dep(
    PROMISE_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let _ = 1 |> _.register(() => 1)\n\
       api |> _.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert!(
    !diagnostics.iter().any(|d| d.contains("`Async`")),
    "{diagnostics:?}"
  );
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn traced_closure_bodies_transfer_provenance_through_block_locals() {
  // Namespace: block-local transfer inside a bound closure.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => {\n          let y = x\n          y\n        }\n\
         f(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Namespace: literal closure with a block local.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js = ((x) => {\n        let y = x\n        y\n      })(aa).secret()\n",
    ),
    "secret",
  );
  // Namespace: assignment transfer inside the block.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => {\n          let mut y = 1\n          y = x\n          y\n        }\n\
         f(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Clean controls: entry members through block-local transfers pass.
  for main in [
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = (x) => {\n          let y = x\n          y\n        }\n\
       f(aa).pubFn()\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js = ((x) => {\n        let y = x\n        y\n      })(aa).pubFn()\n",
  ] {
    let diagnostics = check_with_aa_source(main);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/missing-export")),
      "{diagnostics:?} for {main:?}"
    );
  }
  // Extern: block-local transfer inside a bound closure.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => {{\n        let y = x\n        y\n        }}\n\
       f(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => {{\n        let mut y = 1\n        y = x\n        y\n        }}\n\
       f(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Clean control: `Promise`-accepting declaration through a block local.
  let diagnostics = check_with_bare_dep(
    PROMISE_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => {{\n        let y = x\n        y\n        }}\n\
       f(api).register(() => later().await)\n\
       }}\n"
    ),
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn identity_bindings_and_factories_trace_through_alias_chains() {
  // Namespace: alias chain to a bound identity closure.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => x\n\
         let g = f\n\
         g(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Namespace: factory call result applied directly.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let mk = () => (x) => x\n\
         mk()(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Namespace: factory result bound, then applied.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let mk = () => (x) => x\n\
         let g = mk()\n\
         g(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Namespace: module-level alias chain.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       let f = (x) => x\n\
       let g = f\n\
       export fn go() -> Int with Js = g(aa).secret()\n",
    ),
    "secret",
  );
  // Namespace: factory returning a block-bodied closure.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let mk = () => (x) => {\n\
           let y = x\n\
           y\n\
         }\n\
         mk()(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Clean controls: entry members through every alias/factory spelling.
  for main in [
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = (x) => x\n\
       let g = f\n\
       g(aa).pubFn()\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let mk = () => (x) => x\n\
       mk()(aa).pubFn()\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let mk = () => (x) => x\n\
       let g = mk()\n\
       g(aa).pubFn()\n\
     }\n",
  ] {
    let diagnostics = check_with_aa_source(main);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/missing-export")),
      "{diagnostics:?} for {main:?}"
    );
  }
  // Extern: alias chain to a bound identity closure.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       let g = f\n\
       g(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Extern: module-level alias chain and module-level bound factory.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}let f = (x) => x\n\
       let g = f\n\
       export fn go() -> () with Js = g(dep.api).register(() => later().await)\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}let mk = () => (x) => x\n\
       let g = mk()\n\
       export fn go() -> () with Js = g(dep.api).register(() => later().await)\n"
    ),
  ));
  // Extern: factory call result applied directly.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let mk = () => (x) => x\n\
       mk()(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Extern: factory result bound, then applied.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let mk = () => (x) => x\n\
       let g = mk()\n\
       g(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Clean controls: `Promise`-accepting declarations through the spellings.
  for main in [
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       let g = f\n\
       g(api).register(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let mk = () => (x) => x\n\
       mk()(api).register(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let mk = () => (x) => x\n\
       let g = mk()\n\
       g(api).register(() => later().await)\n\
       }}\n"
    ),
  ] {
    let diagnostics = check_with_bare_dep(PROMISE_DTS, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn extern_escape_verdicts_flow_through_identity_call_arguments_and_pipes() {
  // Local identity closure over the extracted object.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       f(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Literal identity closure applied at the call site.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       ((x) => x)(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Same-module generic identity `fn`.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}fn id<T>(x: T) -> T = x\n\
       export fn go() -> () with Js {{\n\
         let api = dep.api\n\
         id(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Nested identity applications substitute through both calls.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       f(f(api)).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Through a binding of the identity call result.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       let a2 = f(api)\n\
       a2.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Module-level identity closure.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}let f = (x) => x\n\
       export fn go() -> () with Js = f(dep.api).register(() => later().await)\n"
    ),
  ));
  // Pipe chain: the extracted object flows as the first argument
  // through the identity closure, then into the capture call.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       api |> f |> _.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Through a binding of a pipe into the identity closure.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       let a2 = api |> f\n\
       a2.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // `Promise`-accepting declarations stay clean through the
  // identity/pipe spellings.
  for main in [
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       f(api).register(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}fn id<T>(x: T) -> T = x\n\
       export fn go() -> () with Js {{\n\
         let api = dep.api\n\
         id(api).register(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       api |> f |> _.register(() => later().await)\n\
       }}\n"
    ),
  ] {
    let diagnostics = check_with_bare_dep(PROMISE_DTS, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
  // Pure callback through an identity call on a void declaration:
  // clean (no false positive from the substituted provenance).
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    "import * as dep from 'dep-togi'\n\
     export fn go() -> () with Js {\n\
       let api = dep.api\n\
       let f = (x) => x\n\
       f(api).register(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn substituted_provenance_reaches_receivers_pipes_returns_and_block_locals() {
  // F4 namespace: a member call on the substituted parameter inside
  // the traced closure body.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => x.secret()\n\
         f(aa)\n\
       }\n",
    ),
    "secret",
  );
  // F4 namespace: a destructured field of the substituted parameter.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => {\n\
           let { secret } = x\n\
           secret()\n\
         }\n\
         f(aa)\n\
       }\n",
    ),
    "secret",
  );
  // F1 namespace: a pipe capture on the substituted parameter.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = (x) => x |> _.secret()\n\
         f(aa)\n\
       }\n",
    ),
    "secret",
  );
  // F2 namespace: a block-local closure returned by a factory.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let mk = () => {\n\
           let h = (x) => x\n\
           h\n\
         }\n\
         mk()(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // F3 namespace: a block-local closure returned by `return`.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let mk = () => {\n\
           let h = (x) => x\n\
           return h\n\
         }\n\
         mk()(aa).secret()\n\
       }\n",
    ),
    "secret",
  );
  // Clean controls: entry members through every spelling pass.
  for main in [
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = (x) => x.pubFn()\n\
       f(aa)\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = (x) => {\n\
         let { pubFn } = x\n\
         pubFn()\n\
       }\n\
       f(aa)\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = (x) => x |> _.pubFn()\n\
       f(aa)\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let mk = () => {\n\
         let h = (x) => x\n\
         h\n\
       }\n\
       mk()(aa).pubFn()\n\
     }\n",
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let mk = () => {\n\
         let h = (x) => x\n\
         return h\n\
       }\n\
       mk()(aa).pubFn()\n\
     }\n",
  ] {
    let diagnostics = check_with_aa_source(main);
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/missing-export")),
      "{diagnostics:?} for {main:?}"
    );
  }
  // F4 extern: a member call on the substituted parameter.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x.register(() => later().await)\n\
       f(api)\n\
       }}\n"
    ),
  ));
  // F4 extern: a destructured field of the substituted parameter.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => {{\n\
         let {{ register }} = x\n\
         register(() => later().await)\n\
       }}\n\
       f(api)\n\
       }}\n"
    ),
  ));
  // F1 extern: a pipe capture on the substituted parameter.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x |> _.register(() => later().await)\n\
       f(api)\n\
       }}\n"
    ),
  ));
  // F2 extern: a block-local closure returned by a factory.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let mk = () => {{\n\
         let h = (x) => x\n\
         h\n\
       }}\n\
       mk()(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // F3 extern: a block-local closure returned by `return`.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let mk = () => {{\n\
         let h = (x) => x\n\
         return h\n\
       }}\n\
       mk()(api).register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Clean controls: `Promise`-accepting declarations through every
  // spelling pass.
  for main in [
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x.register(() => later().await)\n\
       f(api)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let f = (x) => x |> _.register(() => later().await)\n\
       f(api)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.api\n\
       let mk = () => {{\n\
         let h = (x) => x\n\
         return h\n\
       }}\n\
       mk()(api).register(() => later().await)\n\
       }}\n"
    ),
  ] {
    let diagnostics = check_with_bare_dep(PROMISE_DTS, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn pattern_parameters_keep_caller_provenance() {
  // Namespace: a destructured pattern parameter calls the member.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = ({ secret }) => secret()\n\
         f(aa)\n\
       }\n",
    ),
    "secret",
  );
  // Namespace: renamed destructure in the pattern parameter.
  assert_missing_export(
    &check_with_aa_source(
      "import * as aa from 'aa'\n\
       export fn go() -> Int with Js {\n\
         let f = ({ secret: s }) => s()\n\
         f(aa)\n\
       }\n",
    ),
    "secret",
  );
  // Clean control: entry member through a pattern parameter passes.
  let diagnostics = check_with_aa_source(
    "import * as aa from 'aa'\n\
     export fn go() -> Int with Js {\n\
       let f = ({ pubFn }) => pubFn()\n\
       f(aa)\n\
     }\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/missing-export")),
    "{diagnostics:?}"
  );
  // Extern: a destructured pattern parameter field receives `Async`.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = ({{ register }}) => register(() => later().await)\n\
       f(dep.api)\n\
       }}\n"
    ),
  ));
  // Clean controls: `Promise`-accepting declaration and pure callback
  // through a pattern parameter stay clean.
  let diagnostics = check_with_bare_dep(
    PROMISE_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = ({{ register }}) => register(() => later().await)\n\
       f(dep.api)\n\
       }}\n"
    ),
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    "import * as dep from 'dep-togi'\n\
     export fn go() -> () with Js {\n\
       let f = ({ register }) => register(() => {\n\
         let _ = 1\n\
       })\n\
       f(dep.api)\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn forwarded_callback_arguments_keep_their_effects_at_traced_sites() {
  // Member call: the callback parameter forwards the caller's
  // `Async` closure to a void-returning member.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (cb) => dep.api.register(cb)\n\
       f(() => later().await)\n\
       }}\n"
    ),
  ));
  // Literal closure applied at the call site forwards the same way.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       ((cb) => dep.api.register(cb))(() => later().await)\n\
       }}\n"
    ),
  ));
  // Member assignment: forwarding `cb` to `dep.el.onclick`.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (cb) => {{ dep.el.onclick = cb }}\n\
       f(() => later().await)\n\
       }}\n"
    ),
  ));
  // Named-import root forwards the same way (relative `.d.ts`).
  assert_async_rejected(&check_with_lib_dts(
    VOID_DTS,
    &format!(
      "import {{ api, el }} from './lib.d.ts'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (cb) => api.register(cb)\n\
       f(() => later().await)\n\
       }}\n"
    ),
  ));
  assert_async_rejected(&check_with_lib_dts(
    VOID_DTS,
    &format!(
      "import {{ api, el }} from './lib.d.ts'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (cb) => {{ el.onclick = cb }}\n\
       f(() => later().await)\n\
       }}\n"
    ),
  ));
  // Clean controls: `Promise`-accepting declaration forwards cleanly.
  for main in [
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (cb) => dep.api.register(cb)\n\
       f(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (cb) => {{ dep.el.onclick = cb }}\n\
       f(() => later().await)\n\
       }}\n"
    ),
  ] {
    let diagnostics = check_with_bare_dep(PROMISE_DTS, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
  // Clean controls: a pure callback forwarded the same way stays clean
  // on a void declaration.
  for main in [
    "import * as dep from 'dep-togi'\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => dep.api.register(cb)\n\
       f(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
    "import * as dep from 'dep-togi'\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => { dep.el.onclick = cb }\n\
       f(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
  ] {
    let diagnostics = check_with_bare_dep(VOID_DTS, main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
}

#[test]
fn for_element_over_dep_array_keeps_provenance_for_member_call() {
  // U1 (provenance-unification): a `for` element extracted from a
  // dep array carries the iterable's dep provenance, so a member
  // call on the element is held to the element type's `.d.ts`
  // escape verdicts exactly like an extracted `let` alias.
  let dts = "export declare const apis: {\n\
    register: (f: () => void) => void\n\
    }[];\n";
  assert_async_rejected(&check_with_bare_dep(
    dts,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       for api in dep.apis {{\n\
         api.register(() => later().await)\n\
       }}\n\
       }}\n"
    ),
  ));
}

#[test]
fn provenance_assigned_in_one_branch_only_drops_after_merge() {
  // U1 (provenance-unification): provenance is a must-fact. The
  // outer binding carries no dep provenance until one branch
  // assigns a dep object, so after the `if` the branches disagree:
  // must-agree-or-drop merges to no provenance and no `.d.ts`
  // verdict applies (rather than last-write-wins keeping the
  // `then` branch's dep provenance).
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go(api0: Unknown, c: Bool) -> () with Js {{\n\
       let mut api = api0\n\
       if c {{ api = dep.api }}\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "branch-only provenance must drop, not verdict: {diagnostics:?}"
  );
}

/// Diagnostics of a `.tgx` `main` with a bare `dep-togi` resolving to `dts`.
fn check_tgx_with_bare_dep(dts: &str, main: &str) -> Vec<String> {
  let dir = temp_dir("tgx");
  let pkg = dir.join("node_modules/dep-togi/dist");
  std::fs::create_dir_all(&pkg).expect("pkg dir");
  std::fs::write(
    dir.join("node_modules/dep-togi/package.json"),
    "{\n  \"name\": \"dep-togi\",\n  \"types\": \"./missing.d.ts\",\n  \"main\": \"./dist/index.js\",\n\
     \n  \"exports\": {\n    \".\": {\n      \"types\": \"./dist/index.d.ts\",\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  )
  .expect("package.json");
  std::fs::write(pkg.join("index.d.ts"), dts).expect("index.d.ts");
  std::fs::write(
    pkg.join("index.js"),
    "export const api = {};\nexport const el = {};\n",
  )
  .expect("index.js");
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tgx".to_owned(), main.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, dir.to_string_lossy().into_owned(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect();
  let _ = std::fs::remove_dir_all(&dir);
  diagnostics
}

fn assert_no_async_rejected(diagnostics: &[String]) {
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
}

#[test]
fn dep_element_through_index_keeps_its_escape_verdict() {
  // U4: `dep.apis[0]` carries the array member's provenance, so a
  // member call on the element (direct or through a binding) is held
  // to the element type's `.d.ts` verdicts.
  let dts = "export declare const apis: {\n\
    register: (f: () => void) => void\n\
    }[];\n";
  assert_async_rejected(&check_with_bare_dep(
    dts,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js = dep.apis[0].register(() => later().await)\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    dts,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = dep.apis[0]\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Clean control: a `Promise`-accepting element declaration stays clean.
  let promise_dts = "export declare const apis: {\n\
    register: (f: () => Promise<void>) => void\n\
    }[];\n";
  let diagnostics = check_with_bare_dep(
    promise_dts,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js = dep.apis[0].register(() => later().await)\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn awaited_dep_promise_result_keeps_its_escape_verdict() {
  // U4: awaiting an `Async` call that resolves to a dep object
  // unwraps to that object, which keeps the call result's
  // provenance (an `Inline` provenance's `Promise<…>` wrapper is
  // stripped by the arm). The awaited value's own verdicts then
  // apply exactly as for the un-awaited object.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n\
       fn getApiP() with Async = dep.api\n\
       {LATER}export fn go() -> () with Js + Async {{\n\
         let api = getApiP().await\n\
         api.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Clean control: a `Promise`-accepting declaration on the
  // awaited object stays clean.
  let diagnostics = check_with_bare_dep(
    PROMISE_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n\
       fn getApiP() with Async = dep.api\n\
       {LATER}export fn go() -> () with Js + Async {{\n\
         let api = getApiP().await\n\
         api.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
  // Known gap, not the fold's: a dep call whose declared return is
  // `Promise<…>` produces no call-result provenance upstream
  // (`call_result_provenance` cannot resolve a `Promise<…>` return
  // to an object inner), so awaiting it carries none either.
  let diagnostics = check_with_bare_dep(
    "export declare function getApiP(): Promise<{\n\
     register: (f: () => void) => void\n\
     }>;\n",
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js + Async {{\n\
       let api = dep.getApiP().await\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn propagated_dep_result_keeps_its_escape_verdict() {
  // U4: `?` unwraps a `Result`/`Option` to the value inside, which
  // keeps the wrapped value's provenance.
  let dts = "export declare function getR(): {\n\
    register: (f: () => void) => void\n\
    };\n";
  assert_async_rejected(&check_with_bare_dep(
    dts,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> Result<Unknown, String> with Js {{\n\
       let api = dep.getR()?\n\
       api.register(() => later().await)\n\
       Ok(())\n\
       }}\n"
    ),
  ));
  // Clean control: a `Promise`-accepting declaration stays clean.
  let promise_dts = "export declare function getR(): {\n\
    register: (f: () => Promise<void>) => void\n\
    };\n";
  let diagnostics = check_with_bare_dep(
    promise_dts,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> Result<Unknown, String> with Js {{\n\
       let api = dep.getR()?\n\
       api.register(() => later().await)\n\
       Ok(())\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn handled_dep_value_keeps_provenance_only_without_a_return_clause() {
  // U4: `handle expr { … }` with no `return` clause evaluates to
  // `expr`'s value, so its provenance flows through; a `return`
  // clause transforms the value, so the provenance does not carry.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n\
       effect Touch {{ fn touch() -> Unknown }}\n\
       fn withApi() with Touch + Js {{\n\
         let _ = touch()\n\
         dep.api\n\
       }}\n\
       {LATER}export fn go() -> () with Js {{\n\
         let api = handle withApi() {{ touch() => 1 }}\n\
         api.register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Return-clause control: the transformed value carries no
  // provenance, so no `Async` escape verdict applies to it.
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let api = handle dep.getApi() {{ return(v) => v }}\n\
       api.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn whole_record_and_array_values_propagate_only_on_must_agree() {
  // U4: a record/array literal whose slots all carry the same dep
  // provenance carries that provenance as a whole value; mixed
  // literals carry none (must-agree).
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let a = [dep.api, dep.api]\n\
       let b = a\n\
       b[0].register(() => later().await)\n\
       }}\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let r = {{ p: dep.api, q: dep.api }}\n\
       let f = (x) => x.register(() => later().await)\n\
       f(r)\n\
       }}\n"
    ),
  ));
  // Mixed-literal controls: the whole value disagrees, so neither
  // spelling reaches an `Async` verdict.
  for main in [
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let a = [dep.api, {{ x: 1 }}]\n\
       a[0].register(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let r = {{ p: dep.api, q: 1 }}\n\
       let f = (x) => x.register(() => later().await)\n\
       f(r)\n\
       }}\n"
    ),
  ] {
    assert_no_async_rejected(&check_with_bare_dep(VOID_DTS, &main));
  }
}

#[test]
fn spread_elements_keep_the_whole_array_provenance() {
  // U4: `...dep.apis` spliced into an array literal contributes the
  // spread value's provenance as that element's candidate for the
  // whole-array must-agree.
  let dts = "export declare const apis: {\n\
    register: (f: () => void) => void\n\
    }[];\n";
  assert_async_rejected(&check_with_bare_dep(
    dts,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let a = [...dep.apis]\n\
       a[0].register(() => later().await)\n\
       }}\n"
    ),
  ));
  // Mixed control: a clean element alongside the spread drops the
  // whole-array provenance.
  let diagnostics = check_with_bare_dep(
    dts,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let a = [...dep.apis, {{ x: 1 }}]\n\
       a[0].register(() => later().await)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn handler_clause_plain_params_receive_dep_provenance() {
  // U5 (a): plain handler-clause parameters receive the unified
  // all-facts transfer from the values they can receive — the
  // handled expression for a `return` clause, the operation call
  // sites in the handled expression for an operation clause — so
  // a dep object reaching a clause body keeps its `.d.ts` escape
  // verdicts inside the clause.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let _ = handle dep.api {{ return(api) => api.register(() => later().await) }}\n\
       }}\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}effect Feed<T> {{ fn feed(x: T) -> Unknown }}\n\
       export fn go() -> () with Js {{\n\
       let _ = handle feed(dep.api) {{ feed(api) => api.register(() => later().await) }}\n\
       }}\n"
    ),
  ));
  // Promise-accepting control: the same shapes stay clean when
  // the declared `register` accepts a `Promise`.
  let diagnostics = check_with_bare_dep(
    PROMISE_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let _ = handle dep.api {{ return(api) => api.register(() => later().await) }}\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
  // Must-agree control: two operation call sites disagreeing on
  // provenance (and a cross-body call with no same-body site)
  // carry none into the clause.
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}effect Feed<T> {{ fn feed(x: T) -> Unknown }}\n\
       export fn go() -> () with Js {{\n\
       let _ = handle (if true {{ feed(dep.api) }} else {{ feed(dep.el) }}) {{ feed(api) => api.register(() => later().await) }}\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}effect Feed<T> {{ fn feed(x: T) -> Unknown }}\n\
       fn src() -> Unknown with Feed<Unknown> + Js = feed(dep.api)\n\
       export fn go() -> () with Js {{\n\
       let _ = handle src() {{ feed(api) => api.register(() => later().await) }}\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn handler_clause_pattern_params_receive_dep_provenance() {
  // U6: a destructuring handler-clause parameter is seeded
  // under `$param<index>` (U5 (a)) and the synthetic
  // `let <pattern> = $param<index>` at the top of the clause
  // body replays the transfer per bound name, so a dep object
  // destructured in a clause keeps its `.d.ts` escape verdict.
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let _ = handle dep.api {{ return({{ register }}) => register(() => later().await) }}\n\
       }}\n"
    ),
  ));
  // (The operation shape uses a concrete `Unknown` parameter:
  // with a generic `T` the bound name's type stays a fresh
  // variable and no extern verdict applies, exactly as for a
  // destructured generic `fn` parameter.)
  assert_async_rejected(&check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}effect Feed {{ fn feed(x: Unknown) -> Unknown }}\n\
       export fn go() -> () with Js {{\n\
       let _ = handle feed(dep.api) {{ feed({{ register }}) => register(() => later().await) }}\n\
       }}\n"
    ),
  ));
  // Promise-accepting control for the return-clause shape.
  let diagnostics = check_with_bare_dep(
    PROMISE_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let _ = handle dep.api {{ return({{ register }}) => register(() => later().await) }}\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn spread_call_args_propagate_single_source_provenance() {
  // U5 (b): a spread call argument propagates provenance when
  // its source is one provenance-known value — per element for
  // an array/tuple literal source, whole-collection (must-agree)
  // for any other source — and stays `None` for an unknown or
  // disagreeing source.
  for main in [
    // Non-literal source bound to a must-agree dep array.
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (x) => x.register(() => later().await)\n\
       let args = [dep.api, dep.api]\n\
       f(...args)\n\
       }}\n"
    ),
    // Literal source, single parameter.
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (x) => x.register(() => later().await)\n\
       f(...[dep.api])\n\
       }}\n"
    ),
    // Literal source, second parameter from the second element.
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (a, b) => b.register(() => later().await)\n\
       f(...[1, dep.api])\n\
       }}\n"
    ),
    // The traced result keeps the spread element's provenance.
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (x) => x\n\
       let y = f(...[dep.api])\n\
       y.register(() => later().await)\n\
       }}\n"
    ),
  ] {
    assert_async_rejected(&check_with_bare_dep(VOID_DTS, &main));
  }
  // Controls: an unknown source and a mixed (disagreeing)
  // non-literal source carry no provenance to any parameter.
  for main in [
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (x) => x.register(() => later().await)\n\
       let args = [{{ x: 1 }}]\n\
       f(...args)\n\
       }}\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let f = (x) => x.register(() => later().await)\n\
       let args = [dep.api, {{ x: 1 }}]\n\
       f(...args)\n\
       }}\n"
    ),
  ] {
    assert_no_async_rejected(&check_with_bare_dep(VOID_DTS, &main));
  }
}

#[test]
fn wrapping_shapes_do_not_inherit_dep_provenance() {
  // U4 documented-None arms: `Try` wraps its value in a `Result`,
  // `New` builds a fresh instance, a `Template` is a string, and a
  // `Jsx` element is a fresh element value — none of them *is* the
  // dep object, so none inherits its provenance (no `Async` verdict
  // may fire on the wrapped value as if it were the object).
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let r = dep.api.try\n\
       r.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
  let diagnostics = check_with_bare_dep(
    "export declare const Widget: {\n  register: (f: () => void) => void\n};\n",
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let w = new dep.Widget()\n\
       w.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
  let diagnostics = check_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let s = 'api: {{dep.api}}'\n\
       s.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
  let diagnostics = check_tgx_with_bare_dep(
    VOID_DTS,
    &format!(
      "import * as dep from 'dep-togi'\n{LATER}export fn go() -> () with Js {{\n\
       let el = <div>{{dep.api}}</div>\n\
       el.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("unsupported") || d.contains("parse")),
    "jsx shape must lower in .tgx: {diagnostics:?}"
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn s7_57_relative_path_into_other_package_is_gated() {
  // Audit #57/B-1: a relative specifier reaching into another
  // package's non-entry module bypasses the bare-specifier gate.
  let diagnostics = check_with_aa_source(
    "import { secret } from './node_modules/aa/internal.tg'\n\
                          fn main() -> Int = secret()\n",
  );
  assert_missing_export(&diagnostics, "secret");
}

#[test]
fn s7_57_export_from_bare_package_is_gated() {
  // Audit #57/B-2: `export { name } from 'pkg'` must be checked
  // against the entry exports exactly like an import.
  let diagnostics = check_with_aa_source("export { secret } from 'aa'\n");
  assert_missing_export(&diagnostics, "secret");
}

#[test]
fn handler_op_clause_captures_block_local_and_pre_reassign_provenance() {
  let dual_dts = "export declare const voidApi: { register: (f: () => void) => void };\n\
      export declare const promiseApi: { register: (f: () => Promise<void>) => void };\n";
  // Block-local binding inside handled expression keeps dep
  // provenance when passed to the handled operation.
  assert_async_rejected(&check_with_bare_dep(
    dual_dts,
    &format!(
      "import * as dep from 'dep-togi'\n\
       effect Feed<T> {{ fn feed(x: T) -> () }}\n\
       {LATER}export fn go() -> () with Js {{\n\
         handle (if true {{\n\
           let api = dep.voidApi\n\
           feed(api)\n\
         }} else {{ () }}) {{\n\
           feed(x) => x.register(() => later().await)\n\
         }}\n\
       }}\n"
    ),
  ));
  // Reassigning a mutable variable AFTER the operation call does
  // not erase the provenance captured at the call site.
  assert_async_rejected(&check_with_bare_dep(
    dual_dts,
    &format!(
      "import * as dep from 'dep-togi'\n\
       effect Feed<T> {{ fn feed(x: T) -> () }}\n\
       {LATER}export fn go() -> () with Js {{\n\
         let mut api = dep.voidApi\n\
         handle (if true {{\n\
           feed(api)\n\
           api = dep.promiseApi\n\
           ()\n\
         }} else {{ () }}) {{\n\
           feed(x) => x.register(() => later().await)\n\
         }}\n\
       }}\n"
    ),
  ));
}

#[test]
fn non_literal_spread_does_not_misalign_subsequent_positional_args() {
  let dual_dts = "export declare const voidApi: { register: (f: () => void) => void };\n\
      export declare const promiseApi: { register: (f: () => Promise<void>) => void };\n";
  // `prefix` has 2 elements at runtime, so `b` receives
  // `dep.promiseApi` (safe), NOT `dep.voidApi`.
  let diagnostics = check_with_bare_dep(
    dual_dts,
    &format!(
      "import * as dep from 'dep-togi'\n\
       {LATER}export fn go() -> () with Js {{\n\
         let f = (a, b, c) => b.register(() => later().await)\n\
         let prefix = [dep.promiseApi, dep.promiseApi]\n\
         f(...prefix, dep.voidApi)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
  // Same guard for a nested spread inside a literal spread.
  let diagnostics = check_with_bare_dep(
    dual_dts,
    &format!(
      "import * as dep from 'dep-togi'\n\
       {LATER}export fn go() -> () with Js {{\n\
         let f = (a, b, c) => b.register(() => later().await)\n\
         let prefix = [dep.promiseApi, dep.promiseApi]\n\
         f(...[...prefix, dep.voidApi])\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn if_let_pattern_bindings_do_not_leak_into_else_branch() {
  let dual_dts = "export declare const voidApi: { register: (f: () => void) => void };\n\
      export declare const promiseApi: { register: (f: () => Promise<void>) => void };\n";
  // False negative guard: outer `p` is `voidApi`, `if let Some(p)`
  // shadows `p` only in `then`; `else` still sees outer `p`.
  assert_async_rejected(&check_with_bare_dep(
    dual_dts,
    &format!(
      "import * as dep from 'dep-togi'\n\
       {LATER}export fn go() -> () with Js {{\n\
         let f = (p, q) => if let Some(p) = q {{ () }} else {{ p.register(() => later().await) }}\n\
         f(dep.voidApi, Some({{ x: 1 }}))\n\
       }}\n"
    ),
  ));
  // False positive guard: outer `p` is `promiseApi`, `if let Some(p)`
  // binds `voidApi` only in `then`; `else` still sees `promiseApi`.
  let diagnostics = check_with_bare_dep(
    dual_dts,
    &format!(
      "import * as dep from 'dep-togi'\n\
       {LATER}export fn go() -> () with Js {{\n\
         let f = (p, q) => if let Some(p) = q {{ () }} else {{ p.register(() => later().await) }}\n\
         f(dep.promiseApi, Some(dep.voidApi))\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
}

#[test]
fn handle_provenance_accounts_for_aborting_ctl_clauses() {
  let dual_dts = "export declare const voidApi: { register: (f: () => void) => void };\n\
      export declare const promiseApi: { register: (f: () => Promise<void>) => void };\n";
  // `ctl abort` aborts with `promiseApi` while `body` ends with
  // `voidApi`: exits disagree, so must-agree drops provenance
  // instead of falsely blaming `voidApi`.
  let diagnostics = check_with_bare_dep(
    dual_dts,
    &format!(
      "import * as dep from 'dep-togi'\n\
       effect Abort {{ ctl abort(reason: String) -> Never }}\n\
       fn body() with Abort + Js {{\n\
         Abort::abort('x')\n\
         dep.voidApi\n\
       }}\n\
       {LATER}export fn go() -> () with Js {{\n\
         let api = handle body() {{\n\
           abort(r) => dep.promiseApi\n\
         }}\n\
         api.register(() => later().await)\n\
       }}\n"
    ),
  );
  assert_no_async_rejected(&diagnostics);
  // When `body` and the `ctl` clause both agree on `voidApi`, the
  // provenance survives and rejects the `Async` escape.
  assert_async_rejected(&check_with_bare_dep(
    dual_dts,
    &format!(
      "import * as dep from 'dep-togi'\n\
       effect Abort {{ ctl abort(reason: String) -> Never }}\n\
       fn body() with Abort + Js {{\n\
         Abort::abort('x')\n\
         dep.voidApi\n\
       }}\n\
       {LATER}export fn go() -> () with Js {{\n\
         let api = handle body() {{\n\
           abort(r) => dep.voidApi\n\
         }}\n\
         api.register(() => later().await)\n\
       }}\n"
    ),
  ));
}
