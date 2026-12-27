//! Bare `fetch` classification against the resolved effect row
//! (ADR-0016): alias rows containing `std` `Net` bind the `Net`
//! operation, a user `Net` shadows `std` whole, and a local `fn`'s
//! own declared row (not the enclosing function's) governs its body.

use togi_db::{Database, Diagnostic, Package, SourceFile};
use togi_syntax::FileKind;

fn diagnostics(source: &str) -> Vec<Diagnostic> {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  togi_types::module_diagnostics(&db, package, file)
    .into_iter()
    .filter(|diagnostic| !diagnostic.is_warning())
    .collect()
}

fn rendered(source: &str) -> String {
  diagnostics(source)
    .iter()
    .map(|diagnostic| diagnostic.render("main.tg", source))
    .collect()
}

/// The (non-warning) diagnostics of module `b.tg` in a two-file
/// package whose `a.tg` is `lib`, plus the `b.tg` source for rendering.
fn diagnostics_two_files(lib: &str, main: &str) -> Vec<Diagnostic> {
  let db = Database::default();
  let file_a = SourceFile::new(&db, "a.tg".to_owned(), lib.to_owned(), FileKind::Tg);
  let file_b = SourceFile::new(&db, "b.tg".to_owned(), main.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file_a, file_b]);
  togi_types::module_diagnostics(&db, package, file_b)
    .into_iter()
    .filter(|diagnostic| !diagnostic.is_warning())
    .collect()
}

fn rendered_two_files(lib: &str, main: &str) -> String {
  diagnostics_two_files(lib, main)
    .iter()
    .map(|diagnostic| diagnostic.render("b.tg", main))
    .collect()
}

#[test]
fn fetch_under_alias_row_type_checks_as_net() {
  let source = "effect App = Net + Async + Js\n\
                fn f() -> String with App { fetch('data:,x').await }\n";
  let found = diagnostics(source);
  assert!(found.is_empty(), "{}", rendered(source));
}

#[test]
fn inner_fn_with_net_checks_clean_inside_js_fn() {
  let source = "fn outer() -> String with Js {\n  fn inner() -> String with Net + Async = fetch('data:,x').await\n  'y'\n}\n";
  let found = diagnostics(source);
  assert!(found.is_empty(), "{}", rendered(source));
}

#[test]
fn user_net_alias_does_not_bind_std_fetch() {
  // The user's `Net` is `Async + Js`: `fetch` is the JavaScript
  // global there, not the `std` `Net` operation (which would not fit
  // the declared row and would perform `Net`).
  let source = "effect Net = Async + Js\n\
                fn f(url: String) -> String with Net { fetch(url).await }\n";
  let found = diagnostics(source);
  assert!(found.is_empty(), "{}", rendered(source));
}

#[test]
fn aliased_user_net_fetch_binds_the_user_operation() {
  // The user's `fetch` returns `String`; the JavaScript global would
  // return a `Promise` (and demand a `Js` the row does not declare).
  let lib = "export effect Net { fn fetch(url: String) -> String }\n";
  let main = "import { Net as N } from './a.tg'\n\
              fn t() -> String with N { fetch('data:,x') }\n";
  let found = diagnostics_two_files(lib, main);
  assert!(found.is_empty(), "{}", rendered_two_files(lib, main));
}

#[test]
fn aliased_user_net_fetch_binds_the_user_operation_beside_async_js() {
  let lib = "export effect Net { fn fetch(url: String) -> String }\n";
  let main = "import { Net as N } from './a.tg'\n\
              fn t() -> String with N + Async + Js { fetch('data:,x') }\n";
  let found = diagnostics_two_files(lib, main);
  assert!(found.is_empty(), "{}", rendered_two_files(lib, main));
}

#[test]
fn aliased_user_net_without_fetch_operation_errors() {
  let lib = "export effect Net { fn ping() -> String }\n";
  let main = "import { Net as N } from './a.tg'\n\
              fn t() -> String with N { fetch('data:,x') }\n";
  let found = diagnostics_two_files(lib, main);
  assert!(
    found.iter().any(|d| d.code() == "togi/unresolved-name"),
    "expected an unresolved-name diagnostic, got:\n{}",
    rendered_two_files(lib, main)
  );
}

#[test]
fn user_net_without_fetch_operation_errors() {
  let source = "effect Net { fn ping() -> String }\n\
                fn f() -> String with Net { fetch('data:,x') }\n";
  let found = diagnostics(source);
  assert!(
    found.iter().any(|d| d.code() == "togi/unresolved-name"),
    "expected an unresolved-name diagnostic, got:\n{}",
    rendered(source)
  );
}
