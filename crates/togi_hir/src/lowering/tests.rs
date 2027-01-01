use std::sync::{Arc, Mutex};

use togi_db::{Package, SourceFile};
use togi_syntax::FileKind;

use super::{decode_jsx_entities, decode_string_literal, function_body, module_exports};
use crate::{BuiltinBound, Item, ItemId, Type};

/// A database that records salsa events, for the backdating test.
#[salsa::db]
#[derive(Clone)]
struct EventDatabase {
  storage: salsa::Storage<Self>,
  log: Arc<Mutex<Vec<String>>>,
}

impl Default for EventDatabase {
  fn default() -> Self {
    let log = Arc::new(Mutex::new(Vec::new()));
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

/// A consumer of the plain (position-free) `function_body` only: if the
/// plain body backdates, this never re-executes.
#[salsa::tracked(returns(clone))]
fn param_names(db: &dyn togi_db::Db, file: SourceFile, item: ItemId) -> Vec<String> {
  function_body(db, file, item)
    .params
    .iter()
    .map(|param| param.name.clone())
    .collect()
}

#[test]
fn comment_only_edit_backdates_plain_queries() {
  use salsa::Setter as _;

  let mut db = EventDatabase::default();
  let file = SourceFile::new(
    &db,
    "m.tg".to_owned(),
    "export fn greet(name) = name\ngreet('x')\n".to_owned(),
    FileKind::Tg,
  );
  let package = Package::new(&db, String::new(), vec![file]);
  let tree = crate::module_item_tree(&db, file);
  let item = tree.items[0].id();
  assert_eq!(param_names(&db, file, item), ["name"]);
  assert_eq!(module_exports(&db, package, file).names, ["greet"]);

  db.clear_log();
  // A comment above the function shifts every CST range below it but
  // changes no position-free HIR.
  file
    .set_text(&mut db)
    .to("// just a comment\nexport fn greet(name) = name\ngreet('x')\n".to_owned());

  assert_eq!(param_names(&db, file, item), ["name"]);
  assert_eq!(module_exports(&db, package, file).names, ["greet"]);
  let executed = db.will_execute();
  assert!(
    !executed.iter().any(|entry| entry.contains("param_names")),
    "param_names re-executed past the backdated plain body: {executed:?}"
  );
  assert!(
    !executed
      .iter()
      .any(|entry| entry.contains("module_exports")),
    "module_exports re-executed past the backdated plain tree: {executed:?}"
  );
  assert!(
    executed
      .iter()
      .any(|entry| entry.contains("module_item_tree_with_source_map")
        || entry.contains("function_body_with_source_map")),
    "the source-map queries should have re-checked after the edit: {executed:?}"
  );
}

/// Ticket 06 / ADR-0035: editing one module's function body must not
/// re-execute `module_exports` — neither the edited module's own (its
/// item tree is position-free and backdates) nor an importer's that
/// re-exports from it (its expansion reads only that backdated tree).
#[test]
fn body_edit_does_not_reexecute_module_exports() {
  use salsa::Setter as _;

  let mut db = EventDatabase::default();
  let exporter = SourceFile::new(
    &db,
    "a.tg".to_owned(),
    "export fn greet(name) = 'hello ' + name\n".to_owned(),
    FileKind::Tg,
  );
  let importer = SourceFile::new(
    &db,
    "b.tg".to_owned(),
    "export { greet } from './a.tg'\nexport fn wrap() = greet('x')\n".to_owned(),
    FileKind::Tg,
  );
  let package = Package::new(&db, String::new(), vec![exporter, importer]);
  assert_eq!(module_exports(&db, package, exporter).names, ["greet"]);
  assert_eq!(module_exports(&db, package, importer).names, [
    "greet", "wrap"
  ]);

  db.clear_log();
  exporter
    .set_text(&mut db)
    .to("export fn greet(name) = 'hi ' + name\n".to_owned());

  assert_eq!(module_exports(&db, package, exporter).names, ["greet"]);
  assert_eq!(module_exports(&db, package, importer).names, [
    "greet", "wrap"
  ]);
  let executed = db.will_execute();
  assert!(
    !executed
      .iter()
      .any(|entry| entry.contains("module_exports")),
    "module_exports re-executed after a body-only edit: {executed:?}"
  );
  assert!(
    executed
      .iter()
      .any(|entry| entry.contains("module_item_tree_with_source_map")),
    "the edited module's tree should still have re-checked: {executed:?}"
  );
}

#[test]
fn decodes_plain_strings() {
  assert_eq!(decode_string_literal("'plain'"), "plain");
  assert_eq!(decode_string_literal("'it\\'s'"), "it's");
  assert_eq!(
    decode_string_literal("'escaped \\{brace}'"),
    "escaped {brace}"
  );
  assert_eq!(decode_string_literal("''"), "");
  assert_eq!(decode_string_literal(r"'a\nb\t\\'"), "a\nb\t\\");
  assert_eq!(decode_string_literal(r"'Aé'"), "Aé");
  assert_eq!(decode_string_literal(r#"'\r\0\"\}'"#), "\r\0\"}");
  // A surrogate pair written as two escapes is the one astral
  // character (as in JavaScript), not two replacement characters.
  assert_eq!(decode_string_literal(r"'\uD83D\uDE00'"), "😀");
  assert_eq!(decode_string_literal(r"'\uD83D'"), "\u{fffd}");
}

#[test]
fn decodes_plain_and_backtick_strings() {
  // Plain strings decode escapes; braces are ordinary characters.
  assert_eq!(
    decode_string_literal(r#"'a\n{x} {"k": 1}'"#),
    "a\n{x} {\"k\": 1}"
  );
  assert_eq!(decode_string_literal(r"'it\'s \{fine}'"), "it's {fine}");
  assert_eq!(decode_string_literal(r"'\x41A'"), "AA");
  // A backtick literal without interpolations decodes the same way.
  assert_eq!(decode_string_literal(r"`a\nb`"), "a\nb");
  assert_eq!(decode_string_literal(r"`\d+`"), "d+");
  assert_eq!(decode_string_literal("''"), "");
}

#[test]
fn jsx_entities_decode_named_references() {
  assert_eq!(
    decode_jsx_entities("&nbsp;&copy;&amp;&lt;&CounterClockwiseContourIntegral;"),
    "\u{a0}©&<\u{2233}"
  );
  assert_eq!(decode_jsx_entities("&#65;&#x42;"), "AB");
  assert_eq!(decode_jsx_entities("&no-such-entity;"), "&no-such-entity;");
}

#[test]
fn generic_bounds_lower_onto_items_body_and_ord_derive() {
  let db = togi_db::Database::default();
  let file = SourceFile::new(
    &db,
    "m.tg".to_owned(),
    "fn contains<T: Eq + Ord, U>(xs: Array<T>, x: T) -> Bool = true\n\
     struct Pair<T: Hash> { first: T }\n\
     #[derive(Ord, Eq)]\n\
     struct Ordered { v: Int }\n"
      .to_owned(),
    FileKind::Tg,
  );
  let package = Package::new(&db, String::new(), vec![file]);
  let messages: Vec<String> = crate::module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect();
  assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");

  let tree = crate::module_item_tree(&db, file);
  let Item::Function(function) = &tree.items[0] else {
    panic!("expected a function, got {:?}", tree.items[0]);
  };
  assert_eq!(function.generic_params, ["T", "U"]);
  assert_eq!(function.generic_bounds, [
    vec![BuiltinBound::Eq, BuiltinBound::Ord],
    Vec::new()
  ]);
  let Item::Struct(pair) = &tree.items[1] else {
    panic!("expected a struct, got {:?}", tree.items[1]);
  };
  assert_eq!(pair.generic_bounds, [vec![BuiltinBound::Hash]]);
  let Item::Struct(ordered) = &tree.items[2] else {
    panic!("expected a struct, got {:?}", tree.items[2]);
  };
  assert!(
    ordered.derives.ord,
    "`#[derive(Ord)]` records the `ord` flag"
  );
  assert!(ordered.derives.eq, "`#[derive(Eq)]` still records `eq`");

  let body = function_body(&db, file, tree.items[0].id());
  assert_eq!(body.generic_bounds, [
    vec![BuiltinBound::Eq, BuiltinBound::Ord],
    Vec::new()
  ]);
}

#[test]
fn method_receiver_bounds_lower_onto_receiver() {
  let db = togi_db::Database::default();
  let file = SourceFile::new(
    &db,
    "m.tg".to_owned(),
    "struct Bag<T> { items: Array<T> }\n\
     fn Bag<T: Inspect>::describe(self) -> String = 'x'\n\
     fn Bag<Int>::sum(self) -> Int = 0\n\
     struct Pair<A, B> { first: A }\n\
     fn Pair<A: Eq + Ord, B: Hash>::check(self) -> Bool = true\n"
      .to_owned(),
    FileKind::Tg,
  );
  let package = Package::new(&db, String::new(), vec![file]);
  let messages: Vec<String> = crate::module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .collect();
  assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");

  let tree = crate::module_item_tree(&db, file);
  let Item::Function(describe) = &tree.items[1] else {
    panic!("expected a method, got {:?}", tree.items[1]);
  };
  let receiver = describe.receiver.as_ref().expect("a receiver");
  assert_eq!(receiver.base_name(), "Bag");
  assert_eq!(receiver.arg_bounds, [vec![BuiltinBound::Inspect]]);
  // The receiver type itself stays `Bag<T>`: the bound is not part of it.
  let Type::Reference { args, .. } = tree.ty(receiver.ty) else {
    panic!(
      "receiver ty must be a reference, got {:?}",
      tree.ty(receiver.ty)
    );
  };
  assert_eq!(receiver.args, *args);
  let Item::Function(sum) = &tree.items[2] else {
    panic!("expected a method, got {:?}", tree.items[2]);
  };
  let receiver = sum.receiver.as_ref().expect("a receiver");
  assert_eq!(receiver.arg_bounds, [Vec::new()]);
  let Item::Function(check) = &tree.items[4] else {
    panic!("expected a method, got {:?}", tree.items[4]);
  };
  let receiver = check.receiver.as_ref().expect("a receiver");
  assert_eq!(receiver.arg_bounds, [
    vec![BuiltinBound::Eq, BuiltinBound::Ord],
    vec![BuiltinBound::Hash]
  ]);
}

#[test]
fn unknown_receiver_bound_is_diagnosed_once() {
  let db = togi_db::Database::default();
  let file = SourceFile::new(
    &db,
    "m.tg".to_owned(),
    "struct Bag<T> { items: Array<T> }\n\
     fn Bag<T: Foo + Eq>::describe(self) -> String = 'x'\n"
      .to_owned(),
    FileKind::Tg,
  );
  let package = Package::new(&db, String::new(), vec![file]);
  // Force the body to lower too: re-lowering must not duplicate the
  // receiver's unknown-bound diagnostic.
  let tree = crate::module_item_tree(&db, file);
  let _body = crate::function_body(&db, file, tree.items[1].id());
  let diagnostics = crate::module_diagnostics(&db, package, file);
  let unknown = diagnostics
    .iter()
    .filter(|diagnostic| diagnostic.code() == "togi/unknown-bound")
    .count();
  assert_eq!(unknown, 1, "diagnostics: {diagnostics:?}");
  let Item::Function(describe) = &tree.items[1] else {
    panic!("expected a method, got {:?}", tree.items[1]);
  };
  assert_eq!(
    describe.receiver.as_ref().expect("a receiver").arg_bounds,
    [vec![BuiltinBound::Eq]]
  );
}

#[test]
fn unknown_generic_bound_is_diagnosed_and_skipped() {
  let db = togi_db::Database::default();
  let file = SourceFile::new(
    &db,
    "m.tg".to_owned(),
    "fn f<T: Foo + Eq>(x: T) = x\n".to_owned(),
    FileKind::Tg,
  );
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = crate::module_diagnostics(&db, package, file);
  let unknown: Vec<_> = diagnostics
    .iter()
    .filter(|diagnostic| diagnostic.code() == "togi/unknown-bound")
    .collect();
  assert_eq!(unknown.len(), 1, "diagnostics: {diagnostics:?}");
  assert!(
    unknown[0].message().contains("unknown bound `Foo`"),
    "message: {}",
    unknown[0].message()
  );
  let tree = crate::module_item_tree(&db, file);
  let Item::Function(function) = &tree.items[0] else {
    panic!("expected a function, got {:?}", tree.items[0]);
  };
  assert_eq!(function.generic_bounds, [vec![BuiltinBound::Eq]]);
}

/// F7: a tree truncated at the sink's depth cap (deep postfix chains
/// are iterative in the parser, so only the sink stops them) must
/// report the depth error through the whole check instead of
/// panicking in lowering on the missing list slots.
#[test]
fn truncated_trees_report_depth_instead_of_panicking() {
  let shapes: Vec<String> = vec![
    format!("let x = f{}()\n", "()".repeat(10_000 - 1)),
    format!("let x = a{}()\n", ".b()".repeat(5_000)),
    format!("let x = a{}\n", "[0]".repeat(10_000)),
    format!("let x = 1{}\n", " + 1".repeat(10_000)),
    format!("let x = 1{}\n", " |> f".repeat(10_000)),
    format!("let x = f({})\n", "[".repeat(3_000) + &"]".repeat(3_000)),
  ];
  // A big stack: dropping or walking a 3072-deep tree recurses, which
  // the default test-thread stack cannot hold (the CLI main thread can).
  let worker = std::thread::Builder::new()
    .stack_size(64 * 1024 * 1024)
    .spawn(move || {
      for (index, source) in shapes.iter().enumerate() {
        let db = togi_db::Database::default();
        let file = SourceFile::new(
          &db,
          format!("truncated{index}.tg"),
          source.clone(),
          FileKind::Tg,
        );
        let package = Package::new(&db, String::new(), vec![file]);
        let diagnostics = crate::module_diagnostics(&db, package, file);
        assert!(
          diagnostics.iter().any(|diagnostic| diagnostic
            .message()
            .contains("nesting exceeds maximum depth")),
          "shape {index} must report the depth error, got: {}",
          diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message().to_owned())
            .collect::<Vec<_>>()
            .join(" | ")
        );
      }
    })
    .expect("spawn the truncated-tree worker");
  worker
    .join()
    .expect("the truncated-tree worker must not panic");
}
