//! ADR-0006's rule for writes, one accepting and one rejecting test per
//! line of its first list. The aliasing side of the accepted writes is in
//! `fixtures/run/nested_writes_*.tg`, which run on Node.

use togi_db::{
  ASSIGN_TO_IMMUTABLE_CODE,
  Database,
  Diagnostic,
  MUTABLE_CAPTURE_CODE,
  Package,
  SourceFile,
};
use togi_syntax::{FileKind, FixSafety};

const TYPES: &str =
  "struct Row { n: Int }\nstruct Cart { items: Array<Int>, rows: Array<Row>, n: Int }\n";

fn diagnostics(source: &str) -> Vec<Diagnostic> {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  togi_types::module_diagnostics(&db, package, file)
}

#[track_caller]
fn accepts(source: &str) {
  let source = format!("{TYPES}{source}");
  let found = diagnostics(&source);
  assert!(found.is_empty(), "{source}\n{found:?}");
}

/// The one diagnostic of `source`, which must have `code`.
#[track_caller]
fn rejects(source: &str, code: &str) -> Diagnostic {
  let source = format!("{TYPES}{source}");
  let found = diagnostics(&source);
  assert_eq!(found.len(), 1, "{source}\n{found:?}");
  assert_eq!(found[0].code(), code, "{source}\n{found:?}");
  found[0].clone()
}

const WRITES: [&str; 7] = [
  "c.n = 1",
  "c.n += 1",
  "c.items[0] = 7",
  "c.rows[0].n = 2",
  "c.items.push(1)",
  "c.rows.push(Row { n: 1 })",
  "(c).items.sort()",
];

#[test]
fn a_let_mut_root_allows_every_write_on_its_path() {
  for write in WRITES {
    accepts(&format!(
      "fn f(d: Cart) {{\n  let mut c = d\n  {write}\n}}\n"
    ));
  }
  accepts("fn f() {\n  let mut ys = [[1]]\n  ys[0].push(9)\n  ys[0][0] = 2\n  ys = []\n}\n");
}

#[test]
fn a_plain_let_is_immutable_all_the_way_down() {
  for write in WRITES {
    let diagnostic = rejects(
      &format!("fn f(d: Cart) {{\n  let c = d\n  {write}\n}}\n"),
      ASSIGN_TO_IMMUTABLE_CODE,
    );
    let fix = diagnostic.fixes().first().expect("a plain `let` has a fix");
    assert_eq!(fix.safety, FixSafety::Exact);
    assert_eq!(fix.edits.len(), 1);
    // The fix makes the program legal.
    let source = format!("{TYPES}fn f(d: Cart) {{\n  let c = d\n  {write}\n}}\n");
    let at = usize::from(fix.edits[0].range.start());
    let fixed = format!(
      "{}{}{}",
      &source[.. at],
      fix.edits[0].replacement,
      &source[at ..]
    );
    assert!(fixed.contains("let mut c = d"), "{fixed}");
    assert!(diagnostics(&fixed).is_empty(), "{fixed}");
  }
  rejects("let xs = [1]\nxs[0] = 7\n", ASSIGN_TO_IMMUTABLE_CODE);
  // A name in a destructuring `let` takes the fix at the name.
  let source = "fn f(d: Cart) {\n  let { items, n } = d\n  items.push(n)\n}\n";
  let fix = rejects(source, ASSIGN_TO_IMMUTABLE_CODE);
  assert_ne!(fix.fixes(), []);
  accepts(&source.replace("{ items", "{ mut items"));
}

#[test]
fn a_parameter_is_written_only_when_it_is_mut() {
  for write in WRITES {
    let source = format!("fn f(c: Cart) {{\n  {write}\n}}\n");
    let diagnostic = rejects(&source, ASSIGN_TO_IMMUTABLE_CODE);
    assert!(
      diagnostic.message().contains("write `mut c`"),
      "{diagnostic:?}"
    );
    assert!(diagnostic.fixes().is_empty(), "{diagnostic:?}");
    accepts(&source.replace("(c: Cart)", "(mut c: Cart)"));
    let closure = format!("let f = (c: Cart) => {{\n  {write}\n}}\n");
    rejects(&closure, ASSIGN_TO_IMMUTABLE_CODE);
    accepts(&closure.replace("(c: Cart)", "(mut c: Cart)"));
  }
  let pattern = "fn f({ items }: Cart) {\n  items.push(1)\n}\n";
  let diagnostic = rejects(pattern, ASSIGN_TO_IMMUTABLE_CODE);
  assert!(diagnostic.fixes().is_empty(), "{diagnostic:?}");
  accepts(&pattern.replace("{ items }", "{ mut items }"));
}

#[test]
fn self_is_changed_through_a_copy() {
  let diagnostic = rejects(
    "fn Cart::bump(self) {\n  self.n += 1\n}\n",
    ASSIGN_TO_IMMUTABLE_CODE,
  );
  assert!(
    diagnostic.message().contains("let mut copy = self"),
    "{diagnostic:?}"
  );
  accepts("fn Cart::bump(self) -> Cart {\n  let mut copy = self\n  copy.n += 1\n  copy\n}\n");
}

#[test]
fn a_for_variable_is_not_a_way_into_the_array() {
  let source = "fn f(mut xs: Array<Row>) {\n  for x in xs {\n    x.n += 1\n  }\n}\n";
  let diagnostic = rejects(source, ASSIGN_TO_IMMUTABLE_CODE);
  assert!(
    diagnostic.message().contains("for i in 0..xs.length"),
    "{diagnostic:?}"
  );
  accepts(&source.replace("for x", "for mut x"));
  accepts("fn f(mut xs: Array<Row>) {\n  for i in 0..xs.length {\n    xs[i].n += 1\n  }\n}\n");
}

#[test]
fn a_pattern_name_is_written_only_when_it_is_mut() {
  for source in [
    "fn f(o: Option<Cart>) {\n  if let Some(c) = o {\n    c.items.push(1)\n  }\n  ()\n}\n",
    "fn f(o: Option<Cart>) {\n  match o {\n    Some(c) => {\n      c.n = 1\n    }\n    None => ()\n  }\n}\n",
  ] {
    let diagnostic = rejects(source, ASSIGN_TO_IMMUTABLE_CODE);
    assert!(
      diagnostic.message().contains("write `mut c`"),
      "{diagnostic:?}"
    );
    accepts(&source.replace("Some(c)", "Some(mut c)"));
  }
}

#[test]
fn a_path_ends_at_a_call() {
  for source in [
    "fn f(mut m: Map<String, Array<Int>>) {\n  m.get('k').unwrapOr([]).push(1)\n}\n",
    "fn f(mut xs: Array<Int>) {\n  xs.slice().sort()\n}\n",
    "fn g(c: Cart) -> Cart = c\nfn f(mut c: Cart) {\n  g(c).n = 1\n}\n",
  ] {
    let diagnostic = rejects(source, ASSIGN_TO_IMMUTABLE_CODE);
    assert!(
      diagnostic.message().contains("`get`, change, then `set`"),
      "{diagnostic:?}"
    );
  }
  accepts(
    "fn f(mut m: Map<String, Array<Int>>) {\n  if let Some(mut v) = m.get('k') {\n    v.push(1)\n    m.set('k', v)\n  }\n  ()\n}\n",
  );
}

#[test]
fn a_closure_reads_but_does_not_write_an_outer_mut() {
  for write in WRITES {
    let source =
      format!("fn f(mut c: Cart) {{\n  let g = () => {{\n    {write}\n  }}\n  g()\n}}\n");
    let diagnostic = rejects(&source, MUTABLE_CAPTURE_CODE);
    assert!(diagnostic.message().contains("Ref::new"), "{diagnostic:?}");
    // A plain outer `let` gets no `mut` fix: it would not help.
    let plain = source
      .replace("(mut c: Cart)", "(d: Cart)")
      .replace("  let g", "  let c = d\n  let g");
    assert_eq!(rejects(&plain, ASSIGN_TO_IMMUTABLE_CODE).fixes(), []);
  }
  // A `fn` and a top-level `let mut` are different bodies too.
  rejects(
    "let mut xs = [1]\nfn f() {\n  xs.push(1)\n}\n",
    MUTABLE_CAPTURE_CODE,
  );
  // Reading is fine, and so is a write to the closure's own binding of
  // the same name.
  accepts(
    "fn f(mut c: Cart) -> Int {\n  let g = () => c.items.length\n  let h = () => {\n    let mut c = [1]\n    c.push(2)\n  }\n  c.items.push(1)\n  g()\n}\n",
  );
  accepts("let mut xs = [1]\nxs.push(2)\nxs[0] = 3\n");
}

#[test]
fn a_fn_method_local_fn_closure_or_handler_cannot_write_a_module_mut() {
  // Rebinding and writes through the binding, from every other body.
  for source in [
    "let mut n = 0\nfn f() {\n  n = 1\n}\n",
    "let mut n = 0\nfn f() {\n  n += 1\n}\n",
    "let mut xs = [1]\nfn f() {\n  xs.push(1)\n}\n",
    "let mut xs = [1]\nfn f() {\n  xs[0] = 2\n}\n",
    "let mut c = Cart { items: [], rows: [], n: 0 }\nfn f() {\n  c.n = 1\n}\n",
    "let mut n = 0\nfn Cart::bump(self) {\n  n = 1\n}\n",
    "let mut xs = [1]\nfn Cart::bump(self) {\n  xs.push(1)\n}\n",
    "let mut n = 0\nfn outer() -> Int {\n  fn bump() -> Int {\n    n = 1\n    n\n  }\n  bump()\n}\n",
    "let mut n = 0\nfn outer() -> Int {\n  fn bump() -> Int {\n    n\n  }\n  let mut xs = [1]\n  fn pushIt() {\n    xs.push(2)\n  }\n  pushIt()\n  bump()\n}\n",
  ] {
    let diagnostic = rejects(source, MUTABLE_CAPTURE_CODE);
    assert!(diagnostic.message().contains("Ref::new"), "{diagnostic:?}");
  }
  // A closure's rebinding help is its own (keep the state outside).
  let diagnostic = rejects(
    "let mut n = 0\nlet inc = () => {\n  n = 1\n}\n",
    MUTABLE_CAPTURE_CODE,
  );
  assert!(
    diagnostic.message().contains("inside a closure"),
    "{diagnostic:?}"
  );
  // Handler clauses are their own body too, in a `fn` and at top level.
  for source in [
    "effect Log { fn log(message: String) -> String }\n\
     fn work() -> String with Log = log('x')\n\
     fn f() -> String {\n  let mut n = 0\n  handle work() {\n    log(m) => {\n      n = 1\n      m\n    }\n  }\n}\n",
    "let mut n = 0\n\
     effect Log { fn log(message: String) -> String }\n\
     fn work() -> String with Log = log('x')\n\
     fn f() -> String = handle work() {\n  log(m) => {\n    n = 1\n    m\n  }\n}\n",
    "effect Log { fn log(message: String) -> String }\n\
     fn work() -> String with Log = log('x')\n\
     let mut xs = [1]\n\
     console.log(handle work() {\n  log(m) => {\n    xs.push(2)\n    m\n  }\n})\n",
    "effect Log { fn log(message: String) -> String }\n\
     fn work() -> String with Log = log('x')\n\
     let mut c = Cart { items: [], rows: [], n: 0 }\n\
     console.log(handle work() {\n  log(m) => {\n    c.n = 1\n    m\n  }\n})\n",
  ] {
    let diagnostic = rejects(source, MUTABLE_CAPTURE_CODE);
    assert!(
      diagnostic.message().contains("handler clause") && diagnostic.message().contains("Ref::new"),
      "{diagnostic:?}"
    );
  }
  // Reading a module `let mut` anywhere, and writing shared state
  // through a `Ref`, stay legal.
  accepts("let mut n = 0\nfn f() -> Int = n\n");
  accepts("let count = Ref::new(0)\nfn inc() {\n  count.set(1)\n}\n");
  accepts(
    "effect Log { fn log(message: String) -> String }\n\
     fn work() -> String with Log = log('x')\n\
     fn f() -> String = handle work() {\n  log(m) => {\n    let mut local = [1]\n    local.push(2)\n    m\n  }\n}\n",
  );
}

#[test]
fn top_level_statements_may_write_a_module_mut() {
  accepts("let mut n = 0\nn = 1\nn += 1\n");
  accepts("let mut xs = [1]\nxs.push(2)\nxs[0] = 3\n");
  accepts("let mut n = 0\nif n == 0 {\n  n = 1\n}\n");
  accepts("let mut xs = [1]\nif xs.length == 1 {\n  xs.push(2)\n}\n");
  accepts("let mut n = 0\nfor i in 0..3 {\n  n += i\n}\n");
  accepts("let mut xs = [1]\nfor i in 0..3 {\n  xs.push(i)\n}\n");
  accepts("let mut n = 0\nwhile n < 3 {\n  n += 1\n}\n");
  accepts("let mut n = 0\nmatch n {\n  _ => {\n    n = 1\n  }\n}\n");
  accepts("let mut xs = [1]\nmatch xs.length {\n  _ => {\n    xs.push(2)\n  }\n}\n");
}

#[test]
fn reference_types_need_no_mut() {
  accepts(
    "fn f() -> Int {\n  let r = Ref::new(1)\n  let g = () => r.set(2)\n  g()\n  r.get()\n}\n",
  );
  accepts(
    "export fn f() -> () with Js {\n  let o = JSON.parse('[1]')\n  o.a.b = 1\n  o[0] = 2\n}\n",
  );
  accepts(
    "export fn f(xs: JsArray<Cart>) -> () with Js {\n  xs[0].n = 1\n  xs[0].rows[0] = Row { n: 1 }\n  let _ = xs[0].items.push(1)\n}\n",
  );
  // Writing below a live array reaches JavaScript, so it performs `Js`.
  rejects(
    "export fn f(xs: JsArray<Cart>) -> () {\n  let _ = xs[0].items.push(1)\n}\n",
    "togi/missing-effects",
  );
  // What a `Ref` holds is a value again: `get` returns a copy.
  rejects(
    "fn f() {\n  let r = Ref::new([1])\n  r.get().push(2)\n}\n",
    ASSIGN_TO_IMMUTABLE_CODE,
  );
}
