use std::collections::BTreeSet;

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{
  BUILTIN_TYPES,
  JS_GLOBAL_TYPES,
  JS_GLOBALS,
  type_checks::{SuggestionIndex, did_you_mean, edit_distance, suggestion_threshold},
};
use crate::{Expr, ExprId, Item, ResolvedExpr, lowering::function_body_with_source_map};

#[test]
fn global_and_builtin_lists_are_sorted_without_duplicates() {
  for list in [JS_GLOBALS, BUILTIN_TYPES, JS_GLOBAL_TYPES] {
    assert!(list.windows(2).all(|pair| pair[0] < pair[1]), "{list:?}");
  }
  assert!(JS_GLOBALS.contains(&"console"));
  assert!(JS_GLOBALS.contains(&"Math"));
  assert!(BUILTIN_TYPES.contains(&"Number"));
  assert!(!JS_GLOBALS.contains(&"Int"));
  assert!(!JS_GLOBALS.contains(&"Bool"));
  // #13: the missing built-in value globals.
  for name in [
    "CustomEvent",
    "ReadableStream",
    "WritableStream",
    "TransformStream",
    "customElements",
  ] {
    assert!(JS_GLOBALS.contains(&name), "{name} missing from JS_GLOBALS");
  }
  // #7: every JS-global type name is a JS global, and the names with a
  // spec meaning (`BUILTIN_TYPES`) or no type at all (namespaces and
  // plain values) stay out.
  for name in JS_GLOBAL_TYPES {
    assert!(JS_GLOBALS.contains(name), "{name} is not a JS global");
    assert!(
      !BUILTIN_TYPES.contains(name),
      "{name} already has a built-in type meaning"
    );
    assert!(
      name.chars().next().is_some_and(char::is_uppercase),
      "{name}"
    );
  }
  for name in [
    "Atomics",
    "JSON",
    "Math",
    "Reflect",
    "customElements",
    "fetch",
  ] {
    assert!(!JS_GLOBAL_TYPES.contains(&name), "{name} must stay untyped");
  }
}

fn unresolved_type_diagnostics(source: &str) -> Vec<String> {
  module_diagnostics(source)
    .into_iter()
    .filter(|diagnostic| diagnostic.starts_with("togi/unresolved-type"))
    .collect()
}

#[test]
fn js_global_classes_resolve_as_types() {
  // #7: in signatures, declarations and body annotations alike.
  for source in [
    "fn f(r: Request, u: URL, d: Date, e: Error) -> Int = 0\n",
    "fn f(h: HTMLElement, c: AbortController, re: RegExp, hd: Headers) -> Int = 0\n",
    "fn f(r: Response, s: ReadableStream, w: WritableStream, t: TransformStream) -> Int = 0\n",
    "struct Box { req: Request }\n",
    "type H = Headers\n",
    "fn f() -> Int {\n  let g = (r: Request) => 0\n  0\n}\n",
    "fn f() -> Int {\n  let x: URL = new URL('https://example.invalid')\n  0\n}\n",
  ] {
    let diagnostics = unresolved_type_diagnostics(source);
    assert!(diagnostics.is_empty(), "{source:?}: {diagnostics:?}");
  }
  // Lowercase values and namespace objects are not types.
  for source in [
    "fn f(c: console) -> Int = 0\n",
    "fn f(m: Math) -> Int = 0\n",
    "fn f(j: JSON) -> Int = 0\n",
  ] {
    let diagnostics = unresolved_type_diagnostics(source);
    assert!(
      !diagnostics.is_empty(),
      "{source:?}: expected unresolved-type"
    );
  }
  // A user declaration of the same name wins and is no duplicate.
  let diagnostics =
    module_diagnostics("struct Request { url: String }\nfn f(r: Request) -> String = r.url\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn missing_js_globals_resolve_as_values() {
  // #13: bare value uses of the newly listed globals resolve.
  let diagnostics = module_diagnostics(
    "fn f() -> Int {\n  let a = CustomEvent\n  let b = ReadableStream\n  let c = WritableStream\n  let d = TransformStream\n  let e = customElements\n  0\n}\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/unresolved-name")),
    "{diagnostics:?}"
  );
}

#[test]
fn round5_js_globals_and_import_meta_resolve() {
  // A1: media/graphics/RTC/DOM-event classes are JS globals usable
  // as types as well as values.
  for name in [
    "AudioContext",
    "OfflineAudioContext",
    "GainNode",
    "WebGL2RenderingContext",
    "OffscreenCanvas",
    "DOMRect",
    "RTCPeerConnection",
    "MediaRecorder",
    "MouseEvent",
    "PointerEvent",
    "HTMLCanvasElement",
    "SVGElement",
  ] {
    assert!(JS_GLOBALS.contains(&name), "{name} missing from JS_GLOBALS");
    assert!(
      JS_GLOBAL_TYPES.contains(&name),
      "{name} missing from JS_GLOBAL_TYPES"
    );
  }
  // A3 (round 7): IndexedDB, CSS Typed OM and common DOM/Web
  // interfaces are JS globals usable as types; `indexedDB` itself
  // is a value only.
  for name in [
    "IDBRequest",
    "IDBOpenDBRequest",
    "IDBDatabase",
    "IDBTransaction",
    "IDBObjectStore",
    "IDBIndex",
    "IDBCursor",
    "IDBCursorWithValue",
    "IDBKeyRange",
    "IDBVersionChangeEvent",
    "CSSStyleValue",
    "CSSUnitValue",
    "CSSNumericValue",
    "CSSKeywordValue",
    "CSSTransformValue",
    "CSSTranslate",
    "CSSRotate",
    "CSSScale",
    "CSSSkew",
    "CSSPerspective",
    "CSSMatrixComponent",
    "CSSMathValue",
    "CSSMathSum",
    "CSSMathProduct",
    "CSSMathMin",
    "CSSMathMax",
    "CSSMathClamp",
    "CSSUnparsedValue",
    "CSSVariableReferenceValue",
    "Storage",
    "Clipboard",
    "Notification",
    "PerformanceObserver",
    "MutationRecord",
    "IntersectionObserverEntry",
    "ResizeObserverEntry",
  ] {
    assert!(JS_GLOBALS.contains(&name), "{name} missing from JS_GLOBALS");
    assert!(
      JS_GLOBAL_TYPES.contains(&name),
      "{name} missing from JS_GLOBAL_TYPES"
    );
  }
  assert!(JS_GLOBALS.contains(&"indexedDB"), "indexedDB missing");
  assert!(
    !JS_GLOBAL_TYPES.contains(&"indexedDB"),
    "indexedDB must stay a value only"
  );
  let diagnostics = module_diagnostics(
    "fn f(db: IDBDatabase, v: CSSUnitValue, s: Storage) -> Int {\n  let x = indexedDB\n  0\n}\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/unresolved-name") || d.contains("togi/unresolved-type")),
    "{diagnostics:?}"
  );
  // A7: `import.meta.url` resolves (no unresolved `import` name).
  let diagnostics = module_diagnostics("fn f() -> Int {\n  let u = import.meta.url\n  0\n}\n");
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/unresolved-name")),
    "{diagnostics:?}"
  );
}

/// The classifications of every bare `fetch` name in `source`, plus
/// the diagnostic codes of the bodies that use it.
fn fetch_classifications(source: &str) -> (Vec<Option<ResolvedExpr>>, Vec<String>) {
  fetch_classifications_in(&[("main.tg", source)], "main.tg")
}

/// The bare-`fetch` classifications of the functions in module `main`
/// of a multi-file package (`files` as `(name, source)` pairs), plus
/// their diagnostic codes.
fn fetch_classifications_in(
  files: &[(&str, &str)],
  main: &str,
) -> (Vec<Option<ResolvedExpr>>, Vec<String>) {
  let db = Database::default();
  let sources: Vec<SourceFile> = files
    .iter()
    .map(|(name, source)| {
      SourceFile::new(&db, (*name).to_owned(), (*source).to_owned(), FileKind::Tg)
    })
    .collect();
  let file = *sources
    .iter()
    .find(|candidate| candidate.path(&db) == main)
    .expect("main module in files");
  let package = Package::new(&db, String::new(), sources);
  let tree = crate::lowering::module_item_tree(&db, file);
  let mut classified = Vec::new();
  let mut codes = Vec::new();
  for item in &tree.items {
    let Item::Function(_) = item else {
      continue;
    };
    let body = function_body_with_source_map(&db, file, item.id());
    let resolved = crate::resolve_body(&db, package, file, item.id());
    codes.extend(
      resolved
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code().to_owned()),
    );
    let by_id: std::collections::BTreeMap<_, _> = resolved.exprs.iter().cloned().collect();
    for (index, expr) in body.body.exprs.iter().enumerate() {
      if let Expr::Name(name) = expr
        && name == "fetch"
      {
        let id = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
        classified.push(by_id.get(&id).cloned());
      }
    }
  }
  (classified, codes)
}

#[test]
fn fetch_under_alias_row_is_the_std_net_operation() {
  let source = "effect App = Net + Async + Js\n\
                fn t() -> String with App { fetch('data:text/plain,leak') }\n";
  let (classified, codes) = fetch_classifications(source);
  assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
  assert_eq!(classified.len(), 1, "expected one bare fetch");
  match &classified[0] {
    Some(ResolvedExpr::Operation(target)) => {
      assert_eq!(target.effect, "Net");
      assert_eq!(target.operation, "fetch");
      assert_eq!(target.module, "core");
    },
    other => panic!("fetch under an alias row must be the std Net operation, got: {other:?}"),
  }
}

#[test]
fn fetch_in_inner_fn_uses_the_inner_row() {
  let source = "fn outer() -> String with Js {\n  fn inner() -> String with Net = fetch('data:,x')\n  'y'\n}\n";
  let (classified, _) = fetch_classifications(source);
  assert_eq!(classified.len(), 1, "expected one bare fetch");
  match &classified[0] {
    Some(ResolvedExpr::Operation(target)) => {
      assert_eq!(target.effect, "Net");
      assert_eq!(target.module, "core");
    },
    other => panic!("fetch in the inner Net fn must be the std Net operation, got: {other:?}"),
  }
}

#[test]
fn user_net_alias_shadows_std_for_fetch() {
  let source = "effect Net = Async + Js\n\
                fn f(url: String) -> String with Net { fetch(url).await }\n";
  let (classified, codes) = fetch_classifications(source);
  assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
  assert_eq!(classified.len(), 1, "expected one bare fetch");
  assert!(
    !matches!(classified[0], Some(ResolvedExpr::Operation(_))),
    "a user `effect Net` alias must not bind fetch to the std Net operation, got: {:?}",
    classified[0]
  );
}

#[test]
fn user_net_without_fetch_operation_is_an_error() {
  let source = "effect Net { fn ping() -> String }\n\
                fn f() -> String with Net { fetch('data:,x') }\n";
  let (classified, codes) = fetch_classifications(source);
  assert_eq!(classified.len(), 1, "expected one bare fetch");
  assert!(
    !matches!(classified[0], Some(ResolvedExpr::Operation(_))),
    "fetch must not silently bind to a nonexistent Net operation, got: {:?}",
    classified[0]
  );
  assert!(
    codes.iter().any(|code| code == "togi/unresolved-name"),
    "expected an unresolved-name diagnostic, got: {codes:?}"
  );
}

#[test]
fn aliased_user_net_fetch_is_the_user_operation() {
  let (classified, codes) = fetch_classifications_in(
    &[
      ("a.tg", "export effect Net { fn fetch() -> String }\n"),
      (
        "b.tg",
        "import { Net as N } from './a.tg'\n\
         fn t() -> String with N { fetch('data:,x') }\n",
      ),
    ],
    "b.tg",
  );
  assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
  assert_eq!(classified.len(), 1, "expected one bare fetch");
  match &classified[0] {
    Some(ResolvedExpr::Operation(target)) => {
      assert_eq!(target.effect, "Net");
      assert_eq!(target.operation, "fetch");
      assert_eq!(target.module, "a.tg");
    },
    other => panic!("fetch under an aliased user Net must be the user operation, got: {other:?}"),
  }
}

#[test]
fn aliased_user_net_without_fetch_operation_is_an_error() {
  let (classified, codes) = fetch_classifications_in(
    &[
      ("a.tg", "export effect Net { fn ping() -> String }\n"),
      (
        "b.tg",
        "import { Net as N } from './a.tg'\n\
         fn t() -> String with N { fetch('data:,x') }\n",
      ),
    ],
    "b.tg",
  );
  assert_eq!(classified.len(), 1, "expected one bare fetch");
  assert!(
    !matches!(classified[0], Some(ResolvedExpr::Operation(_))),
    "fetch must not silently bind to a nonexistent Net operation, got: {:?}",
    classified[0]
  );
  assert!(
    codes.iter().any(|code| code == "togi/unresolved-name"),
    "expected an unresolved-name diagnostic, got: {codes:?}"
  );
}

/// The `code: message` diagnostics of one module through the whole HIR
/// pipeline (module and body resolution included).
fn module_diagnostics(source: &str) -> Vec<String> {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  crate::module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect()
}

fn duplicate_diagnostics(source: &str) -> Vec<String> {
  module_diagnostics(source)
    .into_iter()
    .filter(|diagnostic| diagnostic.starts_with("togi/duplicate-item"))
    .collect()
}

#[test]
fn duplicate_parameter_names_are_rejected() {
  for source in [
    "fn k(a: Int, a: Int) -> Int = a\n",
    "fn k(mut a: Int, a: Int) -> Int = a\n",
    "let c = (x: Int, x: Int) => x\n",
    "let c = (x, x) => x\n",
  ] {
    let diagnostics = duplicate_diagnostics(source);
    assert_eq!(diagnostics.len(), 1, "{source:?}: {diagnostics:?}");
    assert!(
      diagnostics[0].contains("duplicate item name"),
      "{diagnostics:?}"
    );
  }
}

#[test]
fn duplicate_pattern_bindings_are_rejected() {
  for source in [
    "fn h(p: (Int, Int)) -> Int = match p {\n  (a, a) => a,\n}\n",
    "struct S { x: Int }\nfn m(s: S) -> Int = match s { S { x, x } => x }\n",
    "fn f() -> Int {\n  let (a, a) = (1, 2)\n  a\n}\n",
    "fn f() -> Int {\n  let [a, a] = [1, 2]\n  a\n}\n",
  ] {
    let diagnostics = duplicate_diagnostics(source);
    assert_eq!(diagnostics.len(), 1, "{source:?}: {diagnostics:?}");
  }
}

#[test]
fn duplicate_fields_variants_and_generics_are_rejected() {
  for (source, name) in [
    ("struct S { x: Int, x: String }\n", "`x`"),
    ("enum E { A, A }\n", "`A`"),
    ("enum E { A { x: Int, x: String } }\n", "`x`"),
    ("enum E { A(Int, Int) }\n", ""), // unnamed: no duplicate possible
    ("fn gen<T, T>(a: T) -> T = a\n", "`T`"),
    ("struct S<T, T> { x: T }\n", "`T`"),
    ("type R = { x: Int, x: String }\n", "`x`"),
    ("fn f(r: { x: Int, x: String }) -> Int = r.x\n", "`x`"),
  ] {
    let diagnostics = duplicate_diagnostics(source);
    if name.is_empty() {
      assert!(diagnostics.is_empty(), "{source:?}: {diagnostics:?}");
    } else {
      assert_eq!(diagnostics.len(), 1, "{source:?}: {diagnostics:?}");
      assert!(diagnostics[0].contains(name), "{source:?}: {diagnostics:?}");
    }
  }
}

#[test]
fn duplicate_record_and_named_argument_keys_are_rejected() {
  for source in [
    "fn f() -> Int {\n  let r = { x: 1, x: 2 }\n  r.x\n}\n",
    "struct S { x: Int, y: Int }\nfn f() -> S = S { x: 1, x: 2 }\n",
  ] {
    let diagnostics = duplicate_diagnostics(source);
    assert_eq!(diagnostics.len(), 1, "{source:?}: {diagnostics:?}");
  }
}

#[test]
fn shadowing_and_distinct_names_stay_legal() {
  for source in [
    // Sequential `let` shadowing in one block.
    "fn f() -> Int {\n  let x = 1\n  let x = 2\n  x\n}\n",
    // A closure parameter shadowing the enclosing parameter.
    "fn f(x: Int) -> Int {\n  let g = (x: Int) => x + 1\n  g(x)\n}\n",
    // A parameter shadowing a module-level name.
    "fn g() -> Int = 1\nfn f(g: Int) -> Int = g\n",
    // Or-pattern alternatives binding the same name.
    "enum E { A(Int), B(Int) }\nfn f(e: E) -> Int = match e {\n  A(a) | B(a) => a,\n}\n",
    // Wildcard parameters bind nothing.
    "fn f(_: Int, _: Int) -> Int = 0\n",
    // Distinct names everywhere.
    "struct S { x: Int, y: String }\nenum E { A, B(Int) }\nfn f(a: Int, b: Int) -> Int = a + b\n",
    // Repeated nullary variant pattern binds nothing.
    "enum E { A, B }\nfn f(e: (E, E)) -> Int = match e {\n  (A, A) => 1,\n  _ => 0,\n}\n",
  ] {
    let diagnostics = module_diagnostics(source);
    assert!(
      diagnostics.is_empty(),
      "{source:?}: expected no diagnostics, got {diagnostics:?}"
    );
  }
}

#[test]
fn brace_construction_of_js_global_named_variant_resolves_to_variant() {
  // Braces after a name never mean the JavaScript global: `Node` is a
  // DOM global, but `Node { … }` is the `Tree` variant everywhere.
  let diagnostics = module_diagnostics(
    "enum Tree {\n  Leaf,\n  Node { left: Tree, value: Int, right: Tree },\n}\n\
     fn f(left: Tree, value: Int, right: Tree) -> Tree = Node { left, value, right }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  // A nested use in a return position is the variant too.
  let diagnostics = module_diagnostics(
    "enum Tree {\n  Leaf,\n  Node { left: Tree, value: Int, right: Tree },\n}\n\
     fn f() -> Tree = Node { left: Leaf, value: 1, right: Leaf }\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn suggestions_find_close_names() {
  let candidates: BTreeSet<String> = ["message", "count", "Number"]
    .iter()
    .map(|name| (*name).to_owned())
    .collect();
  assert_eq!(
    did_you_mean("mesage", &candidates).as_deref(),
    Some("message")
  );
  assert_eq!(did_you_mean("zzzzzz", &candidates), None);
  assert_eq!(edit_distance("kitten", "sitting"), 3);
  assert_eq!(edit_distance("", "abc"), 3);
  let index = SuggestionIndex::new(candidates.iter().map(String::as_str));
  for name in [
    "mesage", "zzzzzz", "messag", "message1", "coun", "Numberr", "numb",
  ] {
    let trimmed = name.trim();
    let actual = suggestion_threshold(trimmed)
      .and_then(|threshold| index.best_trimmed(trimmed, threshold))
      .map(|(_, candidate)| candidate);
    assert_eq!(actual, did_you_mean(name, &candidates), "{name}");
  }
}
