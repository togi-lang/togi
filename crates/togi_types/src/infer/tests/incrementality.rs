use salsa::Setter as _;
use togi_db::{Package, SourceFile};
use togi_syntax::FileKind;

use super::super::{infer_body, infer_body_diagnostics};
use crate::signatures::item_signature;

/// A database that records salsa events, for the incrementality test.
#[salsa::db]
#[derive(Clone)]
struct EventDatabase {
  storage: salsa::Storage<Self>,
  log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Default for EventDatabase {
  fn default() -> Self {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    Self {
      storage: salsa::Storage::new(Some(Box::new({
        let log = log.clone();
        move |event| {
          log
            .lock()
            .expect("log lock")
            .push(format!("{:?}", event.kind));
        }
      }))),
      log,
    }
  }
}

#[salsa::db]
impl togi_db::Db for EventDatabase {}

#[salsa::db]
impl salsa::Database for EventDatabase {}

impl EventDatabase {
  fn clear_log(&self) {
    self.log.lock().expect("log lock").clear();
  }

  fn will_execute(&self) -> Vec<String> {
    self
      .log
      .lock()
      .expect("log lock")
      .iter()
      .filter(|entry| entry.contains("WillExecute"))
      .cloned()
      .collect()
  }
}

#[test]
fn body_edit_does_not_reexecute_other_signatures_or_bodies() {
  let source = "fn first(x: Int) -> Int = x + 1\n\nfn second(y: Int) -> Int = y + 2\n";
  let mut db = EventDatabase::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let tree = togi_hir::module_item_tree(&db, file);
  let first = tree.items[0].id();
  let second = tree.items[1].id();
  assert_eq!(item_signature(&db, package, file, first).name, "first");
  let _ = infer_body(&db, package, file, first);
  assert_eq!(item_signature(&db, package, file, second).name, "second");

  db.clear_log();
  file
    .set_text(&mut db)
    .to("fn first(x: Int) -> Int = x + 1\n\nfn second(y: Int) -> Int = y + 3\n".to_owned());

  assert_eq!(item_signature(&db, package, file, first).name, "first");
  let _ = infer_body(&db, package, file, first);
  let executed = db.will_execute();
  // Neither signature query re-executes (the plain queries read only
  // the position-free item tree, which a body edit leaves equal), and
  // inferring the untouched first body does not re-execute either.
  assert!(
    !executed
      .iter()
      .any(|entry| entry.contains("item_signature")),
    "a signature query re-executed after a body edit: {executed:?}"
  );
  assert!(
    !executed.iter().any(|entry| entry.contains("infer_body")),
    "infer_body re-executed for the untouched item after a body edit: {executed:?}"
  );
}

#[test]
fn private_body_edit_with_unchanged_return_reruns_no_other_body() {
  // `outer` sees `inner`'s inferred return type through
  // `fn_return_type`; editing `inner`'s body without changing that
  // type must not re-run `outer`'s inference (ticket 02).
  let source = "fn inner(x: Int) = x + 1\n\nfn outer(y: Int) -> Int = inner(y) * 2\n";
  let mut db = EventDatabase::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let tree = togi_hir::module_item_tree(&db, file);
  let inner = tree.items[0].id();
  let outer = tree.items[1].id();
  let _ = infer_body(&db, package, file, inner);
  let _ = infer_body(&db, package, file, outer);

  db.clear_log();
  file
    .set_text(&mut db)
    .to("fn inner(x: Int) = x + 2\n\nfn outer(y: Int) -> Int = inner(y) * 2\n".to_owned());

  let _ = infer_body(&db, package, file, outer);
  let executed = db.will_execute();
  let infer_executions = executed
    .iter()
    .filter(|entry| entry.contains("infer_body"))
    .count();
  assert_eq!(
    infer_executions, 1,
    "only inner's body should re-run after its edit (outer's inferred input is unchanged): \
     {executed:?}"
  );
}

#[test]
fn a_callee_body_edit_does_not_rerun_the_diagnostics_of_a_clean_caller() {
  let library = "export fn say() -> () with Js {\n  console.log(1)\n}\n";
  let mut db = EventDatabase::default();
  let main = SourceFile::new(
    &db,
    "m.tg".to_owned(),
    "import { say } from './lib.tg'\nfn f() {\n  say()\n}\n".to_owned(),
    FileKind::Tg,
  );
  let lib = SourceFile::new(&db, "lib.tg".to_owned(), library.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![main, lib]);
  let caller = togi_hir::module_item_tree(&db, main).items[1].id();
  assert_eq!(infer_body_diagnostics(&db, package, main, caller), []);

  db.clear_log();
  lib
    .set_text(&mut db)
    .to(library.replace("console.log(1)", "console.warn(22)"));

  assert_eq!(infer_body_diagnostics(&db, package, main, caller), []);
  let executed = db.will_execute();
  assert!(
    !executed
      .iter()
      .any(|entry| entry.contains("infer_body_diagnostics")),
    "the caller's diagnostics re-ran: {executed:?}"
  );
}

#[test]
fn a_callee_body_edit_updates_the_chain_of_a_caller_with_an_effect_diagnostic() {
  let library = "fn say() {\n  console.log(1)\n}\nexport { say }\n";
  let mut db = EventDatabase::default();
  let main = SourceFile::new(
    &db,
    "m.tg".to_owned(),
    "import { say } from './lib.tg'\nexport fn f() -> () {\n  say()\n}\n".to_owned(),
    FileKind::Tg,
  );
  let lib = SourceFile::new(&db, "lib.tg".to_owned(), library.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![main, lib]);
  let caller = togi_hir::module_item_tree(&db, main).items[1].id();
  let origin = |db: &EventDatabase| {
    let diagnostics = infer_body_diagnostics(db, package, main, caller);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let last = diagnostics[0].related().last().expect("a chain").clone();
    (last.message().to_owned(), u32::from(last.range().start()))
  };
  assert_eq!(
    origin(&db),
    (
      "`Js` originates here: extern call `console.log`".to_owned(),
      13
    )
  );

  lib
    .set_text(&mut db)
    .to(library.replace("console.log(1)", "let x = 1\n  console.warn(x)"));

  assert_eq!(
    origin(&db),
    (
      "`Js` originates here: extern call `console.warn`".to_owned(),
      25
    )
  );
}
