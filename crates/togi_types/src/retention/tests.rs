use salsa::Setter as _;
use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{
  PathStep,
  ResultShare,
  RetentionSummary,
  ShareSource,
  Shares,
  ValuePath,
  builtin_method,
  fn_retention,
  interface_attribute,
  tag,
};
use crate::ty::Type;

const TYPES: &str = "struct In { v: Int, list: Array<Int> }\n\
   struct P { inner: In, n: Int, items: Array<In> }\n\
   enum Tree { Leaf(In), Fork { left: Tree, right: Tree, extra: In } }\n";

fn module(db: &dyn togi_db::Db, source: &str) -> (Package, SourceFile) {
  let file = SourceFile::new(
    db,
    "m.tg".to_owned(),
    format!("{TYPES}{source}"),
    FileKind::Tg,
  );
  (Package::new(db, String::new(), vec![file]), file)
}

fn item(db: &dyn togi_db::Db, file: SourceFile, name: &str) -> togi_hir::ItemId {
  togi_hir::module_item_tree(db, file)
    .items
    .iter()
    .find_map(|item| match item {
      togi_hir::Item::Function(item) if item.name == name => Some(item.id),
      _ => None,
    })
    .expect("the function exists")
}

fn summary(source: &str) -> RetentionSummary {
  let db = Database::default();
  let (package, file) = module(&db, source);
  let errors: Vec<String> = crate::module_diagnostics(&db, package, file)
    .iter()
    .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
    .filter(|text| !text.contains("assign-to-immutable"))
    .collect();
  assert!(errors.is_empty(), "{source}\n{errors:?}");
  fn_retention(&db, package, file, item(&db, file, "f")).clone()
}

/// Asserts the summary of `f`, in the spelling of the interface tag.
#[track_caller]
fn check(source: &str, expected: &str) {
  let written = tag::write(&summary(source));
  let text = written
    .strip_prefix("#[retention(")
    .and_then(|text| text.strip_suffix(")]"))
    .expect("the attribute");
  assert_eq!(text, expected, "{source}");
}

#[test]
fn identity_shares_the_root_and_keeps_nothing() {
  check("fn f(p: P) -> P = p\n", "result: 0");
  check("fn f<T>(x: T) -> T = x\n", "result: 0");
  check(
    "fn f(a: P, b: P, c: Bool) -> P = if c { a } else { b }\n",
    "result: 0; result: 1",
  );
  check(
    "fn f(p: P) -> P {\n  let q = p\n  return q\n}\n",
    "result: 0",
  );
}

#[test]
fn projection_shares_the_projected_path() {
  check("fn f(p: P) -> In = p.inner\n", "result: 0.inner");
  check("fn f(p: P) -> In = p.items[0]\n", "result: 0.items.*");
  check(
    "fn f(t: (In, In)) -> In {\n  let (_, b) = t\n  b\n}\n",
    "result: 0.*",
  );
  check(
    "fn f(p: P) -> In {\n  let { inner, .. } = p\n  inner\n}\n",
    "result: 0.inner",
  );
}

#[test]
fn primitives_are_neither_kept_nor_shared() {
  check("fn f(p: P) -> Int = p.n + p.inner.v\n", "");
  check(
    "fn f(p: P, name: String) -> () with Js {\n  console.log(name)\n  console.log(p.n)\n}\n",
    "",
  );
  check(
    "enum Color { Red, Green }\nfn f(c: Color) -> Color = c\n",
    "",
  );
  check("struct Id(String)\nfn f(id: Id) -> Id = id\n", "");
}

#[test]
fn a_returned_container_keeps_what_is_stored_in_it() {
  check(
    "fn f(p: P) -> P = P { inner: p.inner, n: 0, items: [] }\n",
    "kept: 0; result.inner: 0.inner",
  );
  check("fn f(a: In) -> Array<In> = [a]\n", "kept: 0; result.*: 0");
  check(
    "fn f(a: In) -> Array<In> {\n  let mut xs: Array<In> = []\n  xs.push(a)\n  xs\n}\n",
    "kept: 0; result.*: 0",
  );
  check(
    "fn f(a: In) -> Result<In, String> = Ok(a)\n",
    "kept: 0; result.value: 0",
  );
  check("fn f(a: In) -> Option<In> = Some(a)\n", "result: 0");
  check(
    "fn f(p: P, a: In) -> P = P { ...p, inner: a }\n",
    "kept: 0, 1; result.inner: 1; result.items: 0.items",
  );
  // A container that does not leave keeps nothing.
  check(
    "fn f(a: In) -> Int {\n  let mut xs: Array<In> = []\n  xs.push(a)\n  xs.length\n}\n",
    "",
  );
}

#[test]
fn a_store_outside_the_call_keeps() {
  check(
    "let cache: Ref<Array<In>> = Ref::new([])\nfn f(a: In) -> () {\n  cache.set([a])\n}\n",
    "kept: 0",
  );
  check(
    "fn f(r: Ref<In>, a: In) -> () {\n  r.set(a)\n}\n",
    "kept: 1",
  );
  check(
    "fn f(a: In) -> Int {\n  let r = Ref::new(a)\n  r.get().v\n}\n",
    "kept: 0",
  );
  // What was stored in a kept container is kept with it.
  check(
    "fn f(r: Ref<Array<In>>, a: In) -> () {\n  let xs = [a]\n  r.set(xs)\n}\n",
    "kept: 1",
  );
  check(
    "fn f(xs: JsArray<In>, a: In) -> () with Js {\n  let _ = xs.push(a)\n}\n",
    "kept: 1",
  );
}

#[test]
fn a_value_from_outside_may_be_a_kept_argument() {
  check(
    "fn f(r: Ref<In>, a: In) -> In {\n  r.set(a)\n  r.get()\n}\n",
    "kept: 1; result: 0.*; result..: 1..; result..: outside",
  );
  // Not new, though no parameter is involved.
  check(
    "let shared: Array<Int> = [1]\nfn f() -> Array<Int> = shared\n",
    "result..: outside",
  );
  check(
    "let shared: Array<Int> = [1]\nfn get() -> Array<Int> = shared\nfn f() -> Array<Int> = get()\n",
    "result..: outside",
  );
  check("fn f() -> Array<Int> = [1]\n", "");
}

#[test]
fn a_returned_closure_keeps_its_captures() {
  check(
    "fn f(p: P) -> fn() -> In = () => p.inner\n",
    "kept: 0; result..: 0..",
  );
  check(
    "fn f(p: P) -> fn() -> In {\n  let g = () => p.inner\n  let h = () => g()\n  h\n}\n",
    "kept: 0; result..: 0..",
  );
  check(
    "fn f(p: P) -> fn() -> In {\n  fn g() -> In = p.inner\n  g\n}\n",
    "kept: 0; result..: 0..",
  );
  // A returned closure may be called with, and return, anything.
  check(
    "fn f(p: P) -> fn(In) -> In = x => if x.v > 0 { x } else { p.inner }\n",
    "kept: 0; result..: 0..",
  );
  // A closure that is only called here keeps nothing.
  check(
    "fn f(p: P) -> In {\n  let g = () => p.inner\n  g()\n}\n",
    "result: 0.inner",
  );
  check(
    "fn f(p: P) -> In {\n  let g = (q: P) => q.inner\n  g(p)\n}\n",
    "result: 0.inner",
  );
  check("fn f(p: P) -> In = p |> x => x.inner\n", "result: 0.inner");
}

#[test]
fn function_values_keep_and_return_everything() {
  check(
    "fn f(g: fn(In) -> In, a: In) -> In = g(a)\n",
    // What `g` returns may hold `g` itself.
    "kept: 0, 1; result..: 0..; result..: 1..; result..: outside",
  );
  // So does what a closure passed to one has captured.
  check(
    "fn f(g: fn(fn() -> Int) -> Int, a: In) -> Int = g(() => a.v + a.list.length)\n",
    "kept: 1",
  );
}

#[test]
fn externs_keep_and_return_everything() {
  check(
    "fn f(p: P) -> () with Js {\n  console.log(p)\n}\n",
    "kept: 0",
  );
  check(
    "fn f(p: P) -> () with Js {\n  setTimeout(() => console.log(p), 1)\n}\n",
    "kept: 0",
  );
  check(
    "import { ext } from 'dep'\nfn f(a: In) -> In with Js = ext(a)\n",
    "kept: 0; result..: 0..; result..: outside",
  );
}

#[test]
fn effect_operations_keep_their_arguments() {
  check(
    "effect Store { fn put(a: In) -> () }\nfn f(a: In) -> () with Store {\n  put(a)\n}\n",
    "kept: 0",
  );
  // A clause hands its value to whoever performed the operation.
  check(
    "effect Get { fn get() -> In }\nfn read() -> In with Get = get()\n\
     fn f(a: In) -> In = handle read() { get() => a }\n",
    "kept: 0; result..: 0..; result..: outside",
  );
}

#[test]
fn calls_use_the_summary_of_the_callee() {
  check(
    "fn f(p: P) -> In = inner(p)\nfn inner(p: P) -> In = p.inner\n",
    "result: 0.inner",
  );
  check(
    "let cache: Ref<Array<In>> = Ref::new([])\nfn keep(a: In) -> () {\n  cache.set([a])\n}\n\
     fn f(p: P, a: In) -> () {\n  keep(p.inner)\n}\n",
    "kept: 0",
  );
  check(
    "fn wrap(a: In) -> Array<In> = [a]\nfn f(a: In) -> In = wrap(a)[0]\n",
    // `wrap` keeps `a` in what it returns, so `f` cannot tell it is let go.
    "kept: 0; result: 0",
  );
  check(
    "fn id(a: In) -> In = a\nfn f(p: P) -> Array<In> = p.items.map(id)\n",
    "kept: 0; result.*: 0.items.*",
  );
}

#[test]
fn methods_count_self_as_the_first_parameter() {
  check(
    "fn P::pick(self, other: In) -> In = if self.n > 0 { self.inner } else { other }\n\
     fn f(a: In, p: P) -> In = p.pick(a)\n",
    "result: 0; result: 1.inner",
  );
  check(
    "fn P::pick(self, other: In) -> In = self.inner\nfn f(a: In, p: P) -> In = P::pick(p, a)\n",
    "result: 1.inner",
  );
}

#[test]
fn built_in_methods_follow_the_table() {
  // Element reads share the element.
  for call in [
    "xs[0]",
    "xs.at(0).unwrap()",
    "xs.find(x => x.v > 0).unwrap()",
  ] {
    check(
      &format!("fn f(xs: Array<In>) -> In = {call}\n"),
      "result: 0.*",
    );
  }
  check(
    "fn f(m: Map<String, In>) -> Option<In> = m.get('k')\n",
    "result: 0.*",
  );
  // New arrays of old elements.
  for call in [
    "xs.slice(0, 1)",
    "xs.filter(x => x.v % 2 == 1)",
    "xs.toSorted((a, b) => a.v - b.v)",
    "xs.toReversed()",
    "xs.map(x => x)",
    "[...xs]",
  ] {
    check(
      &format!("fn f(xs: Array<In>) -> Array<In> = {call}\n"),
      "kept: 0; result.*: 0.*",
    );
  }
  check(
    "fn f(xs: Array<In>, ys: Array<In>) -> Array<In> = xs.concat(ys)\n",
    "kept: 0, 1; result.*: 0.*; result.*: 1.*",
  );
  check(
    "fn f(xs: Array<In>) -> Array<Array<Int>> = xs.map(x => x.list)\n",
    "kept: 0; result.*: 0.*.list",
  );
  check(
    "fn f(xs: Array<Array<In>>) -> Array<In> = xs.flat()\n",
    "kept: 0; result.*: 0.*.*",
  );
  // Nothing of the receiver survives.
  check("fn f(xs: Array<In>) -> Array<Int> = xs.map(x => x.v)\n", "");
  check("fn f(xs: Array<In>) -> Bool = xs.some(x => x.v == 1)\n", "");
  check(
    "fn f(xs: Array<In>, zero: In) -> In = xs.reduce((a, x) => if x.v > a.v { x } else { a }, zero)\n",
    "result: 0.*; result: 1",
  );
  // The callback is a function value.
  check(
    "fn f(xs: Array<In>, g: fn(In, Int, Array<In>) -> Bool) -> Array<In> = xs.filter(g)\n",
    "kept: 0; result.*: 0.*",
  );
  assert_eq!(
    builtin_method(&Type::array(Type::int()), "frobnicate"),
    None
  );
}

#[test]
fn iterating_shares_the_elements() {
  check(
    "fn f(xs: Array<In>, d: In) -> In {\n  let mut last = d\n  for x in xs {\n    last = x\n  }\n  last\n}\n",
    "result: 0.*; result: 1",
  );
  // A `Map` yields new pairs of old keys and values.
  check(
    "fn f(m: Map<String, In>, d: In) -> In {\n  let mut last = d\n  for (_, v) in m {\n    last = v\n  }\n  last\n}\n",
    "result: 0.*; result: 1",
  );
}

#[test]
fn propagation_returns_only_the_error() {
  check(
    "fn f(r: Result<In, Array<Int>>) -> Result<Int, Array<Int>> {\n  let a = r?\n  Ok(a.v)\n}\n",
    "result: 0",
  );
}

#[test]
fn a_recursive_enum_is_cut_where_its_type_repeats() {
  check(
    "fn f(t: Tree, d: In) -> In = match t {\n  Leaf(v) => v,\n  Fork { left, .. } => f(left, d),\n}\n",
    "result: 0.left..; result: 0.value",
  );
  // Building one, too.
  check(
    "fn f(n: Int, a: In) -> Tree =\n  if n == 0 { Leaf(a) } else { Fork { left: f(n - 1, a), right: Leaf(a), extra: a } }\n",
    "kept: 1; result.extra: 1; result.left..: 1; result.right..: 1; result.value: 1",
  );
}

#[test]
fn deep_paths_are_cut() {
  check(
    "struct A { b: B }\nstruct B { c: C }\nstruct C { d: D }\nstruct D { e: E }\n\
     struct E { g: In }\nfn f(a: A) -> In = a.b.c.d.e.g\n",
    "result: 0.b.c.d.e..",
  );
}

#[test]
fn recursive_functions_reach_a_fixpoint() {
  check(
    "fn f(n: Int, a: In, b: In) -> In = if n == 0 { a } else { f(n - 1, b, a) }\n",
    "result: 1; result: 2",
  );
  // A cycle of two, where the sharing is only seen in the other one.
  check(
    "fn f(n: Int, p: P) -> In = if n == 0 { g(n, p) } else { f(n - 1, p) }\n\
     fn g(n: Int, p: P) -> In = if n == 0 { p.inner } else { f(n - 1, p) }\n",
    "result: 1.inner",
  );
  check("fn f(p: P) -> P = f(p)\n", "");
}

#[test]
fn sources_answer_per_place() {
  let field = |name: &str| PathStep::Field(name.to_owned());
  let summary = summary("fn f(p: P) -> P = P { inner: p.inner, n: 0, items: [] }\n");
  let inner = ValuePath::root().then(field("inner"));
  assert_eq!(summary.sources(&ValuePath::root()), []);
  assert_eq!(summary.sources(&inner), [ShareSource::Param {
    index: 0,
    path: inner.clone(),
  }]);
  // Not listed, but known from the place above it.
  let list = inner.then(field("list"));
  assert_eq!(summary.sources(&list), [ShareSource::Param {
    index: 0,
    path: list.clone(),
  }]);
  assert_eq!(summary.sources(&ValuePath::root().then(field("items"))), []);
}

#[test]
fn the_conservative_summary_shares_everything() {
  let summary = RetentionSummary::conservative(2);
  assert!(summary.is_kept(0) && summary.is_kept(1));
  let deep = ValuePath::root().then(PathStep::Element);
  for place in [ValuePath::root(), deep] {
    assert_eq!(summary.sources(&place), [
      ShareSource::Param {
        index: 0,
        path: ValuePath::everything(),
      },
      ShareSource::Param {
        index: 1,
        path: ValuePath::everything(),
      },
      ShareSource::Outside,
    ]);
  }
}

fn attribute(source: &str) -> Option<String> {
  let db = Database::default();
  let (package, file) = module(&db, source);
  interface_attribute(&db, package, file, item(&db, file, "f"))
}

#[test]
fn the_tag_omits_a_summary_that_says_nothing() {
  assert_eq!(
    attribute(
      "fn f(g: fn(In) -> In, a: In) -> In {\n  cache = [g]\n  g(a)\n}\nlet mut cache: Array<fn(In) -> In> = []\n"
    ),
    None
  );
  assert_eq!(attribute("fn f(a: Int, b: String) -> Int = a\n"), None);
  assert_eq!(
    attribute("fn f(p: P) -> () with Js {\n  console.log(p)\n}\n"),
    None
  );
  assert_eq!(
    attribute("fn f(p: P) -> Int = p.n\n").as_deref(),
    Some("#[retention()]")
  );
}

#[test]
fn the_tag_round_trips() {
  for source in [
    "fn f(p: P) -> Int = p.n\n",
    "fn f(p: P, a: In) -> P = P { ...p, inner: a }\n",
    "fn f(r: Ref<In>, a: In) -> In {\n  r.set(a)\n  r.get()\n}\n",
  ] {
    round_trip(&summary(source));
  }
  // No field name can end the attribute, the comment or the line.
  let odd = |name: &str| ValuePath::root().then(PathStep::Field(name.to_owned()));
  let shares = Shares::param(0, odd(""))
    .stored_at(&odd("x]*/\n; é"))
    .union(&Shares::outside().stored_at(&odd("*")));
  round_trip(&RetentionSummary::new(vec![true], &shares));
}

fn round_trip(summary: &RetentionSummary) {
  let written = tag::write(summary);
  assert!(
    !written.contains("*/") && !written.contains('\n'),
    "{written}"
  );
  let signature = format!("#[other(1)] {written} fn f(p: P) -> P");
  assert_eq!(
    tag::read(&signature, summary.param_count()).as_ref(),
    Some(summary)
  );
  // A reader that does not know the attribute sees the signature.
  assert_eq!(
    togi_db::dts_surface::strip_attrs(&signature),
    "fn f(p: P) -> P"
  );
}

#[test]
fn an_unreadable_summary_is_none() {
  for text in [
    "fn f(p: P) -> P",
    "#[retention(kept: 7)] fn f(p: P) -> P",
    "#[retention(result: 3.x)] fn f(p: P) -> P",
    "#[retention(result.%ZZ: 0)] fn f(p: P) -> P",
    "#[retention(maybe: 0)] fn f(p: P) -> P",
    "#[retention(kept: 0",
  ] {
    assert_eq!(tag::read(text, 1), None, "{text}");
  }
}

/// A togi package on disk whose only export is `fn pick(a: In) -> In`.
fn imported(attribute: &str) -> String {
  let name = format!("togi-retention-{}-{}", std::process::id(), attribute.len());
  let root = std::env::temp_dir().join(name);
  let dep = root.join("node_modules/dep");
  std::fs::create_dir_all(&dep).expect("create the package");
  std::fs::write(
    dep.join("package.json"),
    r#"{"name":"dep","types":"./index.d.ts"}"#,
  )
  .expect("write the manifest");
  std::fs::write(
    dep.join("index.d.ts"),
    format!(
      "/** @togi-interface 1 */\n/** @togi {attribute}fn pick<T>(a: T, b: T) -> T */\n\
       export function pick<T>(a: T, b: T): T;\n"
    ),
  )
  .expect("write the declarations");
  let db = Database::default();
  let file = SourceFile::new(
    &db,
    "m.tg".to_owned(),
    format!("{TYPES}import {{ pick }} from 'dep'\nfn f(a: In, b: In) -> In = pick(a, b)\n"),
    FileKind::Tg,
  );
  let package = Package::new(&db, root.to_string_lossy().into_owned(), vec![file]);
  let written = tag::write(fn_retention(&db, package, file, item(&db, file, "f")));
  let _ = std::fs::remove_dir_all(&root);
  written
}

#[test]
fn an_imported_function_brings_its_summary() {
  assert_eq!(
    imported("#[retention(kept: 1; result: 0)] "),
    "#[retention(kept: 1; result: 0)]"
  );
  // Without one, everything is kept and shared.
  assert_eq!(imported(""), tag::write(&RetentionSummary::conservative(2)));
}

/// A consumer of the summary, to see whether it re-runs.
#[salsa::tracked(returns(clone))]
fn consumer(
  db: &dyn togi_db::Db,
  package: Package,
  file: SourceFile,
  item: togi_hir::ItemId,
) -> Vec<ResultShare> {
  fn_retention(db, package, file, item).shares().to_vec()
}

/// A database that records salsa events.
#[salsa::db]
#[derive(Clone)]
struct EventDatabase {
  storage: salsa::Storage<Self>,
  log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

#[salsa::db]
impl togi_db::Db for EventDatabase {}

#[salsa::db]
impl salsa::Database for EventDatabase {}

impl EventDatabase {
  fn new() -> Self {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let events = log.clone();
    Self {
      storage: salsa::Storage::new(Some(Box::new(move |event: salsa::Event| {
        events
          .lock()
          .expect("log lock")
          .push(format!("{:?}", event.kind));
      }))),
      log,
    }
  }

  /// How often each of the two queries ran since the last call.
  fn runs(&self) -> (usize, usize) {
    let log = std::mem::take(&mut *self.log.lock().expect("log lock"));
    let count = |query: &str| {
      log
        .iter()
        .filter(|entry| entry.contains("WillExecute") && entry.contains(query))
        .count()
    };
    (count("fn_retention"), count("consumer"))
  }
}

#[test]
fn an_edit_that_keeps_the_summary_reruns_no_dependant() {
  let source = |inner: &str| {
    format!("{TYPES}fn inner(p: P) -> In {{\n  {inner}\n}}\nfn outer(p: P) -> In = inner(p)\n")
  };
  let mut db = EventDatabase::new();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source("p.inner"), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let (inner, outer) = (item(&db, file, "inner"), item(&db, file, "outer"));
  let before = consumer(&db, package, file, outer);
  consumer(&db, package, file, inner);
  assert_eq!(db.runs(), (2, 2));

  file
    .set_text(&mut db)
    .to(source("let q = p\n  let _ = 1 + 1\n  q.inner"));
  assert_eq!(consumer(&db, package, file, outer), before);
  consumer(&db, package, file, inner);
  assert_eq!(db.runs(), (1, 0), "only `inner` is summarised again");

  file.set_text(&mut db).to(source("p.items[0]"));
  assert_ne!(consumer(&db, package, file, outer), before);
  assert_eq!(db.runs(), (2, 1), "a new summary reaches its dependants");
}

#[test]
fn nested_expressions_past_the_limit_give_the_conservative_summary() {
  let deep = format!(
    "fn f(p: P) -> P = {}p{}\n",
    "[".repeat(300),
    "][0]".repeat(300)
  );
  let db = Database::default();
  let (package, file) = module(&db, &deep);
  assert_eq!(
    *fn_retention(&db, package, file, item(&db, file, "f")),
    RetentionSummary::conservative(1)
  );
}
