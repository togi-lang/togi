//! ADR-0016 escape-to-JS: a `ctl`/`Async` function stored into a
//! member of an extern-typed object, or handed to a member call on a
//! named-import object, escapes to JavaScript exactly like a direct
//! extern-call argument does — both spellings must be rejected (when
//! the declared member type does not accept a `Promise` for `Async`),
//! while handled/pure/Promise-accepting counterparts stay clean.

use std::sync::atomic::{AtomicUsize, Ordering};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

/// Diagnostics of `main` in a package whose bare `dep-togi` resolves
/// (via `exports.types` to `dist/index.d.ts`, past a stale top-level
/// `types`) to `dts`.
fn check_with_bare_dep(dts: &str, main: &str) -> Vec<String> {
  static COUNTER: AtomicUsize = AtomicUsize::new(0);
  let dir = std::env::temp_dir().join(format!(
    "togi-escape-bare-{}-{}",
    std::process::id(),
    COUNTER.fetch_add(1, Ordering::Relaxed)
  ));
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
  let file = SourceFile::new(&db, "main.tg".to_owned(), main.to_owned(), FileKind::Tg);
  let package = Package::new(&db, dir.to_string_lossy().into_owned(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect();
  let _ = std::fs::remove_dir_all(&dir);
  diagnostics
}

/// Diagnostics of `main` in a package rooted at a temp directory
/// holding `lib.d.ts` with `lib` (the `.d.ts` extern-import seam).
fn check_with_lib_dts(lib: &str, main: &str) -> Vec<String> {
  static COUNTER: AtomicUsize = AtomicUsize::new(0);
  let dir = std::env::temp_dir().join(format!(
    "togi-escape-{}-{}",
    std::process::id(),
    COUNTER.fetch_add(1, Ordering::Relaxed)
  ));
  std::fs::create_dir_all(&dir).expect("temp dir");
  std::fs::write(dir.join("lib.d.ts"), lib).expect("lib.d.ts");
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), main.to_owned(), FileKind::Tg);
  let package = Package::new(&db, dir.to_string_lossy().into_owned(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect();
  let _ = std::fs::remove_dir_all(&dir);
  diagnostics
}

#[test]
fn ctl_function_assigned_to_extern_member_is_rejected() {
  let lib = "export declare const el: { onclick: () => void };\n";
  let diagnostics = check_with_lib_dts(
    lib,
    "effect Abort { ctl abort(reason: String) -> Never }\n\
     import { el } from './lib.d.ts'\n\
     export fn go() -> () with Js + Abort {\n\
       el.onclick = () => Abort::abort('x')\n\
     }\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
  // Handled inside the callback: clean.
  let diagnostics = check_with_lib_dts(
    lib,
    "effect Abort { ctl abort(reason: String) -> Never }\n\
     fn attempt() -> Int with Abort = Abort::abort('x')\n\
     import { el } from './lib.d.ts'\n\
     export fn go() -> () with Js {\n\
       el.onclick = () => {\n\
         let _ = handle attempt() { abort(r) => 1 }\n\
       }\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // Pure callback: clean.
  let diagnostics = check_with_lib_dts(
    lib,
    "import { el } from './lib.d.ts'\n\
     export fn go() -> () with Js {\n\
       el.onclick = () => {\n\
         let _ = 1\n\
       }\n\
     }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn async_function_assigned_to_extern_member_is_rejected_unless_promise() {
  let main = "import { el } from './lib.d.ts'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       el.onclick = () => later().await\n\
     }\n";
  let diagnostics = check_with_lib_dts("export declare const el: { onclick: () => void };\n", main);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
  // A member whose declared return accepts a `Promise`: clean.
  let diagnostics = check_with_lib_dts(
    "export declare const el: { onclick: () => Promise<void> };\n",
    main,
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // A named interface behind the const: also rejected.
  let diagnostics = check_with_lib_dts(
    "export interface El {\n  onclick: () => void;\n}\n\
     export declare const el: El;\n",
    main,
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
}

#[test]
fn async_function_to_named_import_member_call_is_rejected_unless_promise() {
  let main = "import { api } from './lib.d.ts'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js = api.register(() => later().await)\n";
  let diagnostics = check_with_lib_dts(
    "export declare const api: { register: (h: () => void) => void };\n",
    main,
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
  // Method-syntax member declaration: also rejected.
  let diagnostics = check_with_lib_dts(
    "export declare const api: {\n  register(h: () => void): void;\n};\n",
    main,
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
  // A named interface behind the const: also rejected.
  let diagnostics = check_with_lib_dts(
    "export interface Api {\n  register(h: () => void): void;\n}\n\
     export declare const api: Api;\n",
    main,
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
  // A member whose parameter accepts a `Promise`: clean.
  let diagnostics = check_with_lib_dts(
    "export declare const api: { register: (h: () => Promise<void>) => void };\n",
    main,
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // Pure callback to a void member: clean.
  let diagnostics = check_with_lib_dts(
    "export declare const api: { register: (h: () => void) => void };\n",
    "import { api } from './lib.d.ts'\n\
     export fn go() -> () with Js = api.register(() => {\n\
       let _ = 1\n\
     })\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // ctl callback to a named-import member: rejected outright.
  let diagnostics = check_with_lib_dts(
    "export declare const api: { register: (h: () => void) => void };\n",
    "effect Abort { ctl abort(reason: String) -> Never }\n\
     import { api } from './lib.d.ts'\n\
     export fn go() -> () with Js + Abort = api.register(() => Abort::abort('x'))\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
}

#[test]
fn async_escape_through_identity_call_on_named_import_is_rejected() {
  let later = "fn later() -> Int with Async = 1\n";
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (x) => x\n\
     f(api).register(() => later().await)\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(
    "export declare const api: { register: (f: () => void) => void };\n",
    &main,
  ));
  // Literal identity closure over the named import.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js = ((x) => x)(api).register(() => later().await)\n"
  );
  assert_async_rejected(&check_with_lib_dts(
    "export declare const api: { register: (f: () => void) => void };\n",
    &main,
  ));
  // `Promise`-accepting member through the same spelling: clean.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (x) => x\n\
     f(api).register(() => later().await)\n\
     }}\n"
  );
  let diagnostics = check_with_lib_dts(
    "export declare const api: { register: (f: () => Promise<void>) => void };\n",
    &main,
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn assert_async_rejected(diagnostics: &[String]) {
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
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
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn async_callback_forwarded_through_a_traced_closure_parameter_is_rejected() {
  let later = "fn later() -> Int with Async = 1\n";
  let void_dts = "export declare const api: { register: (f: () => void) => void };\n\
      export declare const el: { onclick: () => void };\n";
  let promise_dts = "export declare const api: { register: (f: () => Promise<void>) => void };\n\
      export declare const el: { onclick: () => Promise<void> };\n";
  // Forwarded to a void member call.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (cb) => api.register(cb)\n\
     f(() => later().await)\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Forwarded to a void member assignment.
  let main = format!(
    "import {{ el }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (cb) => {{ el.onclick = cb }}\n\
     f(() => later().await)\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // `Promise`-accepting members forwarded the same way: clean.
  for main in [
    format!(
      "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
       let f = (cb) => api.register(cb)\n\
       f(() => later().await)\n\
       }}\n"
    ),
    format!(
      "import {{ el }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
       let f = (cb) => {{ el.onclick = cb }}\n\
       f(() => later().await)\n\
       }}\n"
    ),
  ] {
    let diagnostics = check_with_lib_dts(promise_dts, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
  // Pure callback forwarded the same way to a void member: clean.
  for main in [
    "import { api } from './lib.d.ts'\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => api.register(cb)\n\
       f(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
    "import { el } from './lib.d.ts'\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => { el.onclick = cb }\n\
       f(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
  ] {
    let diagnostics = check_with_lib_dts(void_dts, main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn wrapped_and_identity_forwarded_callbacks_keep_their_effects_at_the_escape_site() {
  let later = "fn later() -> Int with Async = 1\n";
  let void_dts = "export declare const api: { register: (f: () => void) => void };\n\
      export declare const el: { onclick: () => void };\n";
  let promise_dts = "export declare const api: { register: (f: () => Promise<void>) => void };\n\
      export declare const el: { onclick: () => Promise<void> };\n";
  // Wrapped forward through both `if` arms.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (cb, c) => api.register(if c {{ cb }} else {{ cb }})\n\
     f(() => later().await, true)\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Wrapped forward through `match` arms.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (cb, c) => api.register(match c {{\n\
       true => cb\n\
       false => cb\n\
     }})\n\
     f(() => later().await, true)\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Wrapped forward through a block tail with a `let` transfer.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (cb) => {{\n\
       let g = cb\n\
       api.register(g)\n\
     }}\n\
     f(() => later().await)\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Identity call as the forwarded argument.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (cb) => api.register(cb)\n\
     let id = (x) => x\n\
     f(id(() => later().await))\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Identity call directly at the escape site.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let id = (x) => x\n\
     api.register(id(() => later().await))\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Pipe through an identity closure at the escape site.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let id = (x) => x\n\
     (() => later().await) |> id |> api.register\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // `ctl` twin through an identity call at the escape site.
  let main = "effect Abort { ctl abort(reason: String) -> Never }\n\
       import { api } from './lib.d.ts'\n\
       export fn go() -> () with Js + Abort {\n\
         let id = (x) => x\n\
         api.register(id(() => Abort::abort('x')))\n\
       }\n";
  let diagnostics = check_with_lib_dts(void_dts, main);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
  // Clean controls: `Promise`-accepting members through the wrapped
  // and identity spellings.
  for main in [
    format!(
      "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
       let f = (cb, c) => api.register(if c {{ cb }} else {{ cb }})\n\
       f(() => later().await, true)\n\
       }}\n"
    ),
    format!(
      "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
       let f = (cb) => api.register(cb)\n\
       let id = (x) => x\n\
       f(id(() => later().await))\n\
       }}\n"
    ),
  ] {
    let diagnostics = check_with_lib_dts(promise_dts, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
  // Clean controls: pure callbacks selected by `if` and forwarded
  // through an identity call stay clean on a void member.
  for main in [
    "import { api } from './lib.d.ts'\n\
     export fn go() -> () with Js {\n\
       let f = (cb, c) => api.register(if c { cb } else { cb })\n\
       f(() => {\n\
         let _ = 1\n\
       }, true)\n\
     }\n",
    "import { api } from './lib.d.ts'\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => api.register(cb)\n\
       let id = (x) => x\n\
       f(id(() => {\n\
         let _ = 1\n\
       }))\n\
     }\n",
  ] {
    let diagnostics = check_with_lib_dts(void_dts, main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one spelling per repro form, kept together for the audit trail"
)]
fn factory_captured_callbacks_keep_their_effects_at_the_escape_site() {
  let later = "fn later() -> Int with Async = 1\n";
  let void_dts = "export declare const api: { register: (f: () => void) => void };\n\
      export declare const el: { onclick: () => void };\n";
  let promise_dts = "export declare const api: { register: (f: () => Promise<void>) => void };\n\
      export declare const el: { onclick: () => Promise<void> };\n";
  // Callback captured through a returned closure.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let make = (cb) => () => api.register(cb)\n\
     let g = make(() => later().await)\n\
     g()\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Callback returned by a block-local closure inside the traced body.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let f = (cb) => {{\n\
       let g = () => cb\n\
       api.register(g())\n\
     }}\n\
     f(() => later().await)\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Composition through nested factories of depth two.
  let main = format!(
    "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
     let make = (cb) => () => () => api.register(cb)\n\
     let h = make(() => later().await)\n\
     let g = h()\n\
     g()\n\
     }}\n"
  );
  assert_async_rejected(&check_with_lib_dts(void_dts, &main));
  // Clean controls: `Promise`-accepting member through the factory
  // spellings, and pure callbacks through them on a void member.
  for main in [
    format!(
      "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
       let make = (cb) => () => api.register(cb)\n\
       let g = make(() => later().await)\n\
       g()\n\
       }}\n"
    ),
    format!(
      "import {{ api }} from './lib.d.ts'\n{later}export fn go() -> () with Js {{\n\
       let make = (cb) => () => () => api.register(cb)\n\
       let h = make(() => later().await)\n\
       let g = h()\n\
       g()\n\
       }}\n"
    ),
  ] {
    let diagnostics = check_with_lib_dts(promise_dts, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
  for main in [
    "import { api } from './lib.d.ts'\n\
     export fn go() -> () with Js {\n\
       let make = (cb) => () => api.register(cb)\n\
       let g = make(() => {\n\
         let _ = 1\n\
       })\n\
       g()\n\
     }\n",
    "import { api } from './lib.d.ts'\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => {\n\
         let g = () => cb\n\
         api.register(g())\n\
       }\n\
       f(() => {\n\
         let _ = 1\n\
       })\n\
     }\n",
  ] {
    let diagnostics = check_with_lib_dts(void_dts, main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
}

#[test]
fn async_escape_via_bare_exports_types_and_deep_chains_is_rejected() {
  let void_dts = "export declare const api: {\n\
    register: (f: () => void) => void,\n\
    sub: { register: (f: () => void) => void }\n\
    };\n\
    export declare const el: { onclick: () => void };\n";
  let promise_dts = "export declare const api: {\n\
    register: (f: () => Promise<void>) => void,\n\
    sub: { register: (f: () => Promise<void>) => void }\n\
    };\n\
    export declare const el: { onclick: () => Promise<void> };\n";
  let later = "fn later() -> Int with Async = 1\n";
  // Named-import root resolved through `exports.types`.
  assert_async_rejected(&check_with_bare_dep(
    void_dts,
    &format!(
      "import {{ api }} from 'dep-togi'\n{later}export fn go() -> () with Js = api.register(() => later().await)\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    void_dts,
    &format!(
      "import {{ el }} from 'dep-togi'\n{later}export fn go() -> () with Js {{\n el.onclick = () => later().await\n}}\n"
    ),
  ));
  // Deep named chains walk member by member.
  assert_async_rejected(&check_with_bare_dep(
    void_dts,
    &format!(
      "import {{ api }} from 'dep-togi'\n{later}export fn go() -> () with Js = api.sub.register(() => later().await)\n"
    ),
  ));
  // Namespace chains of any depth (bare and relative `.d.ts`).
  assert_async_rejected(&check_with_bare_dep(
    void_dts,
    &format!(
      "import * as dep from 'dep-togi'\n{later}export fn go() -> () with Js = dep.api.register(() => later().await)\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    void_dts,
    &format!(
      "import * as dep from 'dep-togi'\n{later}export fn go() -> () with Js = dep.api.sub.register(() => later().await)\n"
    ),
  ));
  assert_async_rejected(&check_with_bare_dep(
    void_dts,
    &format!(
      "import * as dep from 'dep-togi'\n{later}export fn go() -> () with Js {{\n dep.el.onclick = () => later().await\n}}\n"
    ),
  ));
  assert_async_rejected(&check_with_lib_dts(
    void_dts,
    &format!(
      "import * as dep from './lib.d.ts'\n{later}export fn go() -> () with Js = dep.api.register(() => later().await)\n"
    ),
  ));
  // `Promise`-accepting declarations stay clean at every depth.
  for main in [
    format!(
      "import {{ api }} from 'dep-togi'\n{later}export fn go() -> () with Js = api.sub.register(() => later().await)\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{later}export fn go() -> () with Js = dep.api.sub.register(() => later().await)\n"
    ),
    format!(
      "import * as dep from 'dep-togi'\n{later}export fn go() -> () with Js {{\n dep.el.onclick = () => later().await\n}}\n"
    ),
  ] {
    let diagnostics = check_with_bare_dep(promise_dts, &main);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {main:?}");
  }
}

#[test]
fn bare_exports_js_entry_resolves_sibling_and_top_level_dts() {
  static COUNTER: AtomicUsize = AtomicUsize::new(0);
  let dts = "/** @togi-interface 1 */\n\n\
    /** @togi fn double(x: Int) -> Int */\n\
    export function double(x: number): number;\n\
    export declare const api: { register: (f: () => void) => void };\n";
  let run = |pkg_json: &str, dts_rel: &str, main: &str| -> Vec<String> {
    let dir = std::env::temp_dir().join(format!(
      "togi-escape-js-export-{}-{}",
      std::process::id(),
      COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let pkg = dir.join("node_modules/dep-togi");
    std::fs::create_dir_all(pkg.join("dist")).expect("dist dir");
    std::fs::write(pkg.join("package.json"), pkg_json).expect("package.json");
    let dts_path = pkg.join(dts_rel);
    std::fs::create_dir_all(dts_path.parent().unwrap()).expect("dts dir");
    std::fs::write(&dts_path, dts).expect("dts");
    std::fs::write(
      pkg.join("dist/index.js"),
      "export function double(x) { return x * 2; }\nexport const api = {};\n",
    )
    .expect("index.js");
    let db = Database::default();
    let file = SourceFile::new(&db, "main.tg".to_owned(), main.to_owned(), FileKind::Tg);
    let package = Package::new(&db, dir.to_string_lossy().into_owned(), vec![file]);
    let diagnostics = togi_types::module_diagnostics(&db, package, file)
      .iter()
      .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
      .collect();
    let _ = std::fs::remove_dir_all(&dir);
    diagnostics
  };

  let cases = [
    (
      "{\n  \"name\": \"dep-togi\",\n  \"exports\": { \".\": { \"import\": \"./dist/index.js\" } }\n}\n",
      "dist/index.d.ts",
    ),
    (
      "{\n  \"name\": \"dep-togi\",\n  \"types\": \"./types/index.d.ts\",\n  \"exports\": \"./dist/index.js\"\n}\n",
      "types/index.d.ts",
    ),
  ];

  for (pkg_json, dts_rel) in cases {
    // `@togi` interface typechecking must reject a String passed to `Int`.
    let type_diags = run(
      pkg_json,
      dts_rel,
      "import { double } from 'dep-togi'\nexport fn go() -> Int = double('bad')\n",
    );
    assert!(
      type_diags.iter().any(|d| d.contains("togi/type-mismatch")),
      "expected @togi interface type-mismatch for {dts_rel}, got {type_diags:?}"
    );
    // `Async` escape checking must read the declaration, not `dist/index.js`.
    let escape_diags = run(
      pkg_json,
      dts_rel,
      "import { api } from 'dep-togi'\n\
       fn later() -> Int with Async = 1\n\
       export fn go() -> () with Js = api.register(() => later().await)\n",
    );
    assert_async_rejected(&escape_diags);
  }
}

#[test]
fn ctl_and_async_callbacks_to_new_extern_class_are_rejected() {
  // U5 (c): `new` on a genuine extern (JS) class runs the same
  // escape check as a direct extern call — a `ctl` callback is
  // rejected unconditionally, an `Async` callback when the
  // constructor parameter's declared return does not accept a
  // `Promise` — exactly once per argument.
  let void_ctor = "export declare class Foo { constructor(f: () => void); }\n";
  let ctl_main = "import * as dep from 'dep-togi'\n\
       effect Abort { ctl abort(reason: String) -> Never }\n\
       export fn go() -> () with Js + Abort {\n\
       let _ = new dep.Foo(() => Abort::abort('x'))\n\
       }\n";
  let diagnostics = check_with_bare_dep(void_ctor, ctl_main);
  assert_eq!(
    diagnostics
      .iter()
      .filter(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort"))
      .count(),
    1,
    "{diagnostics:?}"
  );
  let async_main = "import * as dep from 'dep-togi'\n\
       fn later() -> Int with Async = 1\n\
       export fn go() -> () with Js {\n\
       let _ = new dep.Foo(() => later().await)\n\
       }\n";
  assert_async_rejected(&check_with_bare_dep(void_ctor, async_main));
  // A named-import class decides the same way.
  let diagnostics = check_with_lib_dts(
    void_ctor,
    "import { Foo } from './lib.d.ts'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
     let _ = new Foo(() => later().await)\n\
     }\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("`Async`")),
    "{diagnostics:?}"
  );
  // Handled inside the callback, pure, and `Promise`-accepting
  // constructor parameters stay clean.
  for (dts, main) in [
    (
      void_ctor,
      "import * as dep from 'dep-togi'\n\
       fn later() -> Int with Async = 1\n\
       export fn go() -> () with Js {\n\
       let _ = new dep.Foo(() => { let _ = handle later() { return(v) => v }; 1 })\n\
       }\n",
    ),
    (
      void_ctor,
      "import * as dep from 'dep-togi'\n\
       export fn go() -> () with Js {\n\
       let _ = new dep.Foo(() => { let _ = 1 })\n\
       }\n",
    ),
    (
      "export declare class Foo { constructor(f: () => Promise<void>); }\n",
      async_main,
    ),
  ] {
    assert_no_async_rejected(&check_with_bare_dep(dts, main));
  }
  // `new` on a non-genuine (generic-parameter) receiver is not a
  // JS escape: no ctl verdict.
  let diagnostics = check_with_bare_dep(
    void_ctor,
    "effect Abort { ctl abort(reason: String) -> Never }\n\
     export fn go<T>(g: T) -> () with Js + Abort {\n\
     let _ = new g.Foo(() => Abort::abort('x'))\n\
     }\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
}

#[test]
fn s7_56_extern_as_value_carries_js_effect() {
  // Audit #56/E-1: passing an extern function as a value to a togi
  // higher-order function must not launder the `Js` effect.
  let diagnostics = check_with_lib_dts(
    "export {};\n",
    "fn apply(g: fn(String) -> (), s: String) -> () = g(s)\n\
     export fn go() -> () = apply(console.log, 'hello')\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("Js")),
    "extern-as-value call site must require `Js`, got {diagnostics:?}"
  );
}

#[test]
fn s7_56_extern_bound_to_fn_type_carries_js_effect() {
  let diagnostics = check_with_lib_dts(
    "export {};\n",
    "export fn go() -> () {\n\
     \x20 let f: fn(String) -> () = console.log\n\
     \x20 f('hello')\n\
     }\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("Js")),
    "extern coerced to fn type must require `Js`, got {diagnostics:?}"
  );
}

#[test]
fn spread_args_to_extern_calls_and_new_are_escape_checked() {
  let dts = "export declare const api: { register: (f: () => void) => void };\n\
      export declare const promiseApi: { register: (f: () => Promise<void>) => void };\n\
      export declare class Foo { constructor(f: () => void); }\n\
      export declare class PromiseFoo { constructor(f: () => Promise<void>); }\n";
  // Direct extern call with literal spread: both `ctl` and `Async`
  // are rejected.
  let ctl_spread = "import * as dep from 'dep-togi'\n\
      effect Abort { ctl abort(reason: String) -> Never }\n\
      export fn go() -> () with Js + Abort {\n\
        dep.api.register(...[() => Abort::abort('x')])\n\
      }\n";
  let diagnostics = check_with_bare_dep(dts, ctl_spread);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
  // Direct extern call with non-literal spread: `ctl` still rejected.
  let ctl_non_lit = "import * as dep from 'dep-togi'\n\
      effect Abort { ctl abort(reason: String) -> Never }\n\
      export fn go() -> () with Js + Abort {\n\
        let args = [() => Abort::abort('x')]\n\
        dep.api.register(...args)\n\
      }\n";
  let diagnostics = check_with_bare_dep(dts, ctl_non_lit);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
  // Literal spread `Async` callback to void extern call: rejected.
  assert_async_rejected(&check_with_bare_dep(
    dts,
    "import * as dep from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       dep.api.register(...[() => later().await])\n\
     }\n",
  ));
  // Literal spread `Async` callback to Promise-accepting extern call: clean.
  assert_no_async_rejected(&check_with_bare_dep(
    dts,
    "import * as dep from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       dep.promiseApi.register(...[() => later().await])\n\
     }\n",
  ));
  // Literal spread `Async` callback to `new`: rejected on void, clean on Promise.
  assert_async_rejected(&check_with_bare_dep(
    dts,
    "import * as dep from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       let _ = new dep.Foo(...[() => later().await])\n\
     }\n",
  ));
  assert_no_async_rejected(&check_with_bare_dep(
    dts,
    "import * as dep from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       let _ = new dep.PromiseFoo(...[() => later().await])\n\
     }\n",
  ));
}

#[test]
fn traced_closure_new_and_spread_calls_are_escape_checked() {
  let dts = "export declare const api: { register: (f: () => void) => void };\n\
      export declare class Foo { constructor(f: () => void); }\n\
      export declare class PromiseFoo { constructor(f: () => Promise<void>); }\n";
  // Traced closure forwarding callback or class into `new`, or
  // forwarding a spread argument: both `Async` and `ctl` rejected.
  for main in [
    "import * as dep from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => new dep.Foo(cb)\n\
       let _ = f(() => later().await)\n\
     }\n",
    "import * as dep from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       let f = (cls) => new cls(() => later().await)\n\
       let _ = f(dep.Foo)\n\
     }\n",
    "import * as dep from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       let f = (x) => x.register(...[() => later().await])\n\
       f(dep.api)\n\
     }\n",
  ] {
    assert_async_rejected(&check_with_bare_dep(dts, main));
  }
  let traced_ctl_new = "import * as dep from 'dep-togi'\n\
      effect Abort { ctl abort(reason: String) -> Never }\n\
      export fn go() -> () with Js + Abort {\n\
        let f = (cb) => new dep.Foo(cb)\n\
        let _ = f(() => Abort::abort('x'))\n\
      }\n";
  let diagnostics = check_with_bare_dep(dts, traced_ctl_new);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/effect-mismatch") && d.contains("ctl effect Abort")),
    "{diagnostics:?}"
  );
  // Clean controls: traced `new` with Promise-accepting ctor or pure callback.
  for main in [
    "import * as dep from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => new dep.PromiseFoo(cb)\n\
       let _ = f(() => later().await)\n\
     }\n",
    "import * as dep from 'dep-togi'\n\
     export fn go() -> () with Js {\n\
       let f = (cb) => new dep.Foo(cb)\n\
       let _ = f(() => { let _ = 1 })\n\
     }\n",
  ] {
    assert_no_async_rejected(&check_with_bare_dep(dts, main));
  }
}

#[test]
fn parenthesized_promise_return_union_allows_async_callbacks() {
  let main_member = "import { api } from './lib.d.ts'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js = api.register(() => later().await)\n";
  for dts in [
    "export declare const api: { register: (h: () => (void | Promise<void>)) => void };\n",
    "export declare const api: { register: (h: () => (void | Promise<void>) | undefined) => void };\n",
    "export declare const api: { register: (h: () => (void | Custom) | number) => void };\n",
  ] {
    let diagnostics = check_with_lib_dts(dts, main_member);
    assert!(diagnostics.is_empty(), "{diagnostics:?} for {dts}");
  }
  // Parenthesized void-only union still rejects `Async` callbacks.
  assert_async_rejected(&check_with_lib_dts(
    "export declare const api: { register: (h: () => (void | undefined)) => void };\n",
    main_member,
  ));
  // Bare package direct function call (`AnyPromiseFirst` path) also accepts.
  let main_bare = "import { onClick } from 'dep-togi'\n\
     fn later() -> Int with Async = 1\n\
     export fn go() -> () with Js = onClick(() => later().await)\n";
  assert_no_async_rejected(&check_with_bare_dep(
    "export declare function onClick(h: () => (void | Promise<void>)): void;\n",
    main_bare,
  ));
}
