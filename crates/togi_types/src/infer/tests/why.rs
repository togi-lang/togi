use std::fmt::Write as _;

use togi_db::{Database, Package, SourceFile};
use togi_hir::{Item, ItemId};
use togi_syntax::FileKind;

use super::super::{
  Checker,
  DEFAULT_MAX_CHAINS,
  EffectExplanation,
  EffectOriginKind,
  EffectStep,
  TextRange,
  explain_effect,
  infer_body,
};

struct Module {
  db: Database,
  file: SourceFile,
  package: Package,
  source: String,
  /// The other modules of the package, as `(path, source)`.
  others: Vec<(String, String)>,
}

impl Module {
  fn new(source: &str) -> Self {
    Self::with_kind("m.tg", FileKind::Tg, source)
  }

  /// `m.tg` with `source`, next to a module `lib.tg`.
  fn with_library(library: &str, source: &str) -> Self {
    Self::with_modules(&[("lib.tg", library)], source)
  }

  /// `m.tg` with `source`, next to the modules `others`.
  fn with_modules(others: &[(&str, &str)], source: &str) -> Self {
    let mut module = Self::new(source);
    let mut files = vec![module.file];
    for (path, text) in others {
      files.push(SourceFile::new(
        &module.db,
        (*path).to_owned(),
        (*text).to_owned(),
        FileKind::Tg,
      ));
      module.others.push(((*path).to_owned(), (*text).to_owned()));
    }
    module.package = Package::new(&module.db, String::new(), files);
    module
  }

  fn with_kind(path: &str, kind: FileKind, source: &str) -> Self {
    let db = Database::default();
    let file = SourceFile::new(&db, path.to_owned(), source.to_owned(), kind);
    let package = Package::new(&db, String::new(), vec![file]);
    Self {
      db,
      file,
      package,
      source: source.to_owned(),
      others: Vec::new(),
    }
  }

  /// The function named `symbol` (`name` or `Type::name`).
  fn item(&self, symbol: &str) -> ItemId {
    togi_hir::module_item_tree(&self.db, self.file)
      .items
      .iter()
      .find_map(|item| {
        let Item::Function(function) = item else {
          return None;
        };
        let name = function.receiver.as_ref().map_or_else(
          || function.name.clone(),
          |receiver| format!("{}::{}", receiver.base_name(), function.name),
        );
        (name == symbol).then_some(function.id)
      })
      .unwrap_or_else(|| panic!("no function {symbol}"))
  }

  fn explain_item(&self, item: ItemId, filter: Option<&str>, all: bool) -> Vec<EffectExplanation> {
    explain_effect(&self.db, self.package, self.file, item, filter, all)
  }

  fn explain(&self, symbol: &str, all: bool) -> Vec<EffectExplanation> {
    let item = self.item(symbol);
    let explanations = self.explain_item(item, None, all);
    // Every performed effect has an explanation with a non-empty chain.
    let row = infer_body(&self.db, self.package, self.file, item)
      .effect_row
      .clone()
      .unwrap_or_default();
    let mut performed: Vec<String> = row
      .sorted_effects()
      .iter()
      .map(|app| app.name.clone())
      .collect();
    let mut vars: Vec<String> = row
      .vars
      .iter()
      .filter_map(|var| var.param_name().map(str::to_owned))
      .collect();
    vars.sort();
    performed.extend(vars);
    let explained: Vec<String> = explanations
      .iter()
      .map(|explanation| explanation.effect.clone())
      .collect();
    assert_eq!(explained, performed, "{symbol}");
    for explanation in &explanations {
      assert_ne!(explanation.chains.len(), 0);
      assert!(explanation.chains.iter().all(|chain| !chain.is_empty()));
    }
    explanations
  }

  /// The source of the module at `path`.
  fn source_of(&self, path: &str) -> &str {
    if path == self.file.path(&self.db) {
      return &self.source;
    }
    let (_, source) = self
      .others
      .iter()
      .find(|(other, _)| other == path)
      .unwrap_or_else(|| panic!("no module {path}"));
    source
  }

  /// One line per chain: `effect: kind target `source` > …`. With more
  /// than one module, each step starts with its file. A step of a
  /// single module must name that module.
  fn render(&self, explanations: &[EffectExplanation]) -> Vec<String> {
    explanations
      .iter()
      .flat_map(|explanation| {
        explanation.chains.iter().map(|chain| {
          let steps: Vec<String> = chain
            .iter()
            .map(|step| {
              let start = u32::from(step.range.start()) as usize;
              let end = u32::from(step.range.end()) as usize;
              let file = if self.others.is_empty() {
                assert_eq!(step.file, self.file.path(&self.db));
                String::new()
              } else {
                format!("{}: ", step.file)
              };
              format!(
                "{file}{} {} `{}`",
                step.kind.as_str(),
                step.target,
                &self.source_of(&step.file)[start .. end]
              )
            })
            .collect();
          format!("{}: {}", explanation.effect, steps.join(" > "))
        })
      })
      .collect()
  }

  fn chains(&self, symbol: &str) -> Vec<String> {
    self.render(&self.explain(symbol, false))
  }

  fn all_chains(&self, symbol: &str) -> Vec<String> {
    self.render(&self.explain(symbol, true))
  }
}

fn chains(source: &str, symbol: &str) -> Vec<String> {
  Module::new(source).chains(symbol)
}

fn all_chains(source: &str, symbol: &str) -> Vec<String> {
  Module::new(source).all_chains(symbol)
}

#[test]
fn kind_names_are_stable() {
  let names: Vec<&str> = [
    EffectOriginKind::Call,
    EffectOriginKind::ExternCall,
    EffectOriginKind::ExternNew,
    EffectOriginKind::ExternWrite,
    EffectOriginKind::Operation,
    EffectOriginKind::Await,
    EffectOriginKind::Callback,
    EffectOriginKind::EffectVar,
    EffectOriginKind::DeclaredRow,
    EffectOriginKind::PackageCall,
  ]
  .into_iter()
  .map(EffectOriginKind::as_str)
  .collect();
  assert_eq!(names, [
    "call",
    "extern_call",
    "extern_new",
    "extern_write",
    "operation",
    "await",
    "callback",
    "effect_var",
    "declared_row",
    "package_call",
  ]);
}

#[test]
fn each_kind_is_described() {
  let described: Vec<String> = [
    EffectOriginKind::Call,
    EffectOriginKind::ExternCall,
    EffectOriginKind::ExternNew,
    EffectOriginKind::ExternWrite,
    EffectOriginKind::Operation,
    EffectOriginKind::Await,
    EffectOriginKind::Callback,
    EffectOriginKind::EffectVar,
    EffectOriginKind::DeclaredRow,
    EffectOriginKind::PackageCall,
  ]
  .into_iter()
  .map(|kind| {
    EffectStep {
      file: "m.tg".to_owned(),
      range: TextRange::default(),
      kind,
      target: "x".to_owned(),
    }
    .describe()
  })
  .collect();
  assert_eq!(described, [
    "calls `x`",
    "extern call `x`",
    "extern `new x`",
    "extern write to `x`",
    "performs operation `x`",
    "`.await` on `x`",
    "runs function value `x`",
    "effect parameter through `x`",
    "uses `x`, whose `with` row declares it",
    "uses `@togi` package function `x`",
  ]);
}

#[test]
fn extern_origins() {
  assert_eq!(chains("fn f() {\n  console.log('a')\n}\n", "f"), [
    "Js: extern_call console.log `console.log('a')`"
  ]);
  assert_eq!(chains("fn f() {\n  let _ = new Date()\n}\n", "f"), [
    "Js: extern_new Date `new Date()`"
  ]);
  assert_eq!(chains("fn f() {\n  window.title = 'a'\n}\n", "f"), [
    "Js: extern_write window.title `window.title`"
  ]);
  assert_eq!(chains("fn f() {\n  window['title'] = 'a'\n}\n", "f"), [
    "Js: extern_write window[] `window['title']`"
  ]);
  assert_eq!(
    chains("fn f(xs: JsArray<Int>) {\n  let _ = xs.push(1)\n}\n", "f"),
    ["Js: extern_call xs.push `xs.push(1)`"]
  );
}

#[test]
fn await_origin() {
  assert_eq!(chains("fn f(p: Promise<Int>) -> Int = p.await\n", "f"), [
    "Async: await p `p.await`"
  ]);
}

#[test]
fn operation_origin() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                fn f() {\n  log('a')\n}\n\
                fn g() {\n  Log::log('b')\n}\n";
  assert_eq!(chains(source, "f"), ["Log: operation Log::log `log('a')`"]);
  assert_eq!(chains(source, "g"), [
    "Log: operation Log::log `Log::log('b')`"
  ]);
}

#[test]
fn jsx_component_origin() {
  let module = Module::with_kind(
    "m.tgx",
    FileKind::Tgx,
    "fn Badge() -> Jsx {\n  console.log('a')\n  <span />\n}\n\
     fn App() -> Jsx = <Badge />\n",
  );
  assert_eq!(module.chains("App"), [
    "Js: call Badge `<Badge />` > extern_call console.log `console.log('a')`"
  ]);
}

#[test]
fn three_hop_chain() {
  let source = "fn price(n: Int) -> Int = format(n)\n\
                fn format(n: Int) -> Int {\n  debug(n)\n  n\n}\n\
                fn debug(n: Int) {\n  console.log(n)\n}\n";
  assert_eq!(chains(source, "price"), [
    "Js: call format `format(n)` > call debug `debug(n)` > extern_call console.log \
     `console.log(n)`"
  ]);
}

#[test]
fn handle_stops_the_handled_effect_but_not_clause_effects() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                fn noisy() {\n  log('a')\n}\n\
                fn f() {\n  handle noisy() {\n    log(message) => console.log(message),\n  }\n}\n";
  let module = Module::new(source);
  assert_eq!(module.chains("f"), [
    "Js: extern_call console.log `console.log(message)`"
  ]);
  assert_eq!(module.explain_item(module.item("f"), Some("Log"), true), []);
}

#[test]
fn declared_row_ends_the_chain() {
  let source = "export fn wide() -> Int with Js = 1\n\
                fn f() -> Int = wide()\n";
  assert_eq!(chains(source, "f"), ["Js: declared_row wide `wide()`"]);
  let module = Module::new(source);
  assert_eq!(module.explain("wide", true), []);
}

#[test]
fn self_recursion_terminates() {
  let source = "fn f(n: Int) -> () {\n  f(n - 1)\n  console.log(n)\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Js: extern_call console.log `console.log(n)`"
  ]);
}

#[test]
fn declared_self_recursion_prefers_the_real_origin() {
  let source = "fn f(n: Int) -> () with Js {\n  f(n - 1)\n  console.log(n)\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Js: extern_call console.log `console.log(n)`"
  ]);
}

#[test]
fn a_cycle_is_reported_when_it_is_the_only_source() {
  let source = "export fn a(n: Int) -> () with Js {\n  b(n)\n}\n\
                fn b(n: Int) -> () {\n  a(n)\n}\n";
  assert_eq!(chains(source, "a"), [
    "Js: call b `b(n)` > declared_row a `a(n)`"
  ]);
}

#[test]
fn mutual_recursion_terminates() {
  let source = "fn even(n: Int) -> () {\n  odd(n - 1)\n}\n\
                fn odd(n: Int) -> () {\n  even(n - 1)\n  console.log(n)\n}\n";
  assert_eq!(all_chains(source, "even"), [
    "Js: call odd `odd(n - 1)` > extern_call console.log `console.log(n)`"
  ]);
}

#[test]
fn diamond_is_not_multiplied() {
  let source = "fn top() {\n  left()\n  right()\n}\n\
                fn left() {\n  bottom()\n}\n\
                fn right() {\n  bottom()\n}\n\
                fn bottom() {\n  console.log(1)\n}\n";
  let expected = "Js: call left `left()` > call bottom `bottom()` > extern_call console.log \
                  `console.log(1)`";
  assert_eq!(chains(source, "top"), [expected]);
  assert_eq!(all_chains(source, "top"), [expected]);
  let module = Module::new(source);
  assert!(module.explain("top", false).iter().all(|e| !e.truncated));
  assert!(module.explain("top", true).iter().all(|e| !e.truncated));
}

#[test]
fn all_returns_one_chain_per_origin_shortest_first() {
  let source = "fn top() {\n  helper()\n  console.warn(1)\n}\n\
                fn helper() {\n  console.log(2)\n}\n";
  assert_eq!(chains(source, "top"), [
    "Js: extern_call console.warn `console.warn(1)`"
  ]);
  assert_eq!(all_chains(source, "top"), [
    "Js: extern_call console.warn `console.warn(1)`",
    "Js: call helper `helper()` > extern_call console.log `console.log(2)`",
  ]);
}

#[test]
fn all_is_capped() {
  let body = |count: usize| {
    let calls: String = (0 .. count).fold(String::new(), |mut calls, index| {
      let _ = writeln!(calls, "  console.log({index})");
      calls
    });
    format!("fn f() {{\n{calls}}}\n")
  };
  for (count, expected, truncated) in [
    (DEFAULT_MAX_CHAINS, DEFAULT_MAX_CHAINS, false),
    (DEFAULT_MAX_CHAINS + 1, DEFAULT_MAX_CHAINS, true),
    (DEFAULT_MAX_CHAINS + 5, DEFAULT_MAX_CHAINS, true),
  ] {
    let module = Module::new(&body(count));
    let explanations = module.explain("f", true);
    assert_eq!(explanations[0].chains.len(), expected, "{count}");
    assert_eq!(explanations[0].truncated, truncated, "{count}");
    let first = module.explain("f", false);
    assert_eq!(first[0].chains.len(), 1);
    assert!(!first[0].truncated);
  }
}

#[test]
fn callback_parameter_and_local_values() {
  assert_eq!(
    chains("fn f(cb: fn() -> () with Js) {\n  cb()\n}\n", "f"),
    ["Js: callback cb `cb()`"]
  );
  assert_eq!(
    chains("fn f() {\n  let k = () => console.log(1)\n  k()\n}\n", "f"),
    ["Js: call k `k()` > extern_call console.log `console.log(1)`"]
  );
  assert_eq!(chains("fn f() {\n  (x => console.log(x))(1)\n}\n", "f"), [
    "Js: call <closure> `(x => console.log(x))(1)` > extern_call console.log `console.log(x)`"
  ]);
}

#[test]
fn rigid_effect_variable() {
  let source = "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn outer<e>(cb: fn() -> () with e) -> () with e {\n  apply(cb)\n}\n";
  assert_eq!(chains(source, "apply"), ["e: effect_var cb `cb()`"]);
  assert_eq!(chains(source, "outer"), ["e: effect_var cb `apply(cb)`"]);
}

#[test]
fn effect_variable_instantiated_by_the_caller() {
  let source = "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn logging() {\n  console.log(1)\n}\n\
                fn quiet() {}\n\
                fn f() {\n  apply(logging)\n}\n\
                fn g() {\n  apply(logging)\n  apply(quiet)\n}\n\
                fn h() {\n  apply(() => console.log(2))\n}\n";
  let expected = "Js: callback logging `apply(logging)` > extern_call console.log \
                  `console.log(1)`";
  assert_eq!(chains(source, "f"), [expected]);
  assert_eq!(all_chains(source, "g"), [expected]);
  assert_eq!(chains(source, "h"), [
    "Js: callback <closure> `apply(() => console.log(2))` > extern_call console.log \
     `console.log(2)`"
  ]);
}

#[test]
fn named_and_variable_effects_of_one_callee_both_appear() {
  let source = "fn both<e>(cb: fn() -> () with e) -> () with Js + e {\n  console.log(0)\n  cb()\n}\n\
                fn logging() {\n  console.log(1)\n}\n\
                fn f() {\n  both(logging)\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Js: declared_row both `both(logging)`",
    "Js: callback logging `both(logging)` > extern_call console.log `console.log(1)`",
  ]);
}

#[test]
fn builtin_callbacks() {
  let source = "fn double(n: Int) -> Int {\n  console.log(n)\n  n * 2\n}\n\
                fn f(xs: Array<Int>) -> Array<Int> = xs.map(double)\n\
                fn g(r: Ref<Int>) {\n  r.update(double)\n}\n\
                fn h(o: Option<Int>) -> Option<Int> = o.map(double)\n";
  assert_eq!(chains(source, "f"), [
    "Js: callback double `xs.map(double)` > extern_call console.log `console.log(n)`"
  ]);
  assert_eq!(chains(source, "g"), [
    "Js: callback double `r.update(double)` > extern_call console.log `console.log(n)`"
  ]);
  assert_eq!(chains(source, "h"), [
    "Js: callback double `o.map(double)` > extern_call console.log `console.log(n)`"
  ]);
}

#[test]
fn late_bound_effect_variable_has_an_edge() {
  // `helper` is hoisted as an unknown type, so the variable of
  // `apply`'s row is bound only when the definition is checked.
  let source = "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn f() {\n  apply(helper)\n  fn helper() {\n    console.log(1)\n  }\n}\n";
  assert_eq!(chains(source, "f"), [
    "Js: callback helper `apply(helper)` > extern_call console.log `console.log(1)`"
  ]);
}

#[test]
fn contract_predicates_contribute_no_edge() {
  let source = "fn check() -> Bool {\n  console.log(0)\n  true\n}\n\
                #[requires(check())]\n\
                fn f() {\n  console.warn(1)\n}\n\
                fn g() {\n  let mut i = 0\n  #[invariant(check())]\n  while i < 1 {\n    i += 1\n  }\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Js: extern_call console.warn `console.warn(1)`"
  ]);
  assert_eq!(all_chains(source, "g").len(), 0);
}

#[test]
fn methods_are_followed() {
  let source = "struct Counter { n: Int }\n\
                fn Counter::inc(self) -> Int {\n  console.log(self.n)\n  self.n + 1\n}\n\
                fn dot(c: Counter) -> Int = c.inc()\n\
                fn qualified(c: Counter) -> Int = Counter::inc(c)\n";
  assert_eq!(chains(source, "dot"), [
    "Js: call Counter::inc `c.inc()` > extern_call console.log `console.log(self.n)`"
  ]);
  assert_eq!(chains(source, "qualified"), [
    "Js: call Counter::inc `Counter::inc(c)` > extern_call console.log `console.log(self.n)`"
  ]);
}

#[test]
fn pipes_and_turbofish_are_calls() {
  let source = "fn say(n: Int) -> Int {\n  console.log(n)\n  n\n}\n\
                fn add(a: Int, b: Int) -> Int {\n  console.log(a)\n  a + b\n}\n\
                fn id<T>(x: T) -> T {\n  console.log(1)\n  x\n}\n\
                fn name() -> Int = 1 |> say\n\
                fn partial() -> Int = 1 |> add(2)\n\
                fn turbo() -> Int = id::<Int>(1)\n";
  assert_eq!(chains(source, "name"), [
    "Js: call say `say` > extern_call console.log `console.log(n)`"
  ]);
  assert_eq!(chains(source, "partial"), [
    "Js: call add `add(2)` > extern_call console.log `console.log(a)`"
  ]);
  assert_eq!(chains(source, "turbo"), [
    "Js: call id `id::<Int>(1)` > extern_call console.log `console.log(1)`"
  ]);
}

#[test]
fn a_local_shadows_a_module_function() {
  let source = "fn helper() {\n  console.log(1)\n}\n\
                fn f(helper: fn() -> () with Js) {\n  helper()\n}\n";
  assert_eq!(chains(source, "f"), ["Js: callback helper `helper()`"]);
}

#[test]
fn ties_break_by_position_and_results_repeat() {
  let source = "fn f() {\n  b()\n  a()\n}\n\
                fn a() {\n  console.log(1)\n}\n\
                fn b() {\n  console.log(2)\n}\n";
  let module = Module::new(source);
  let first = module.explain("f", true);
  assert_eq!(module.render(&first), [
    "Js: call b `b()` > extern_call console.log `console.log(2)`",
    "Js: call a `a()` > extern_call console.log `console.log(1)`",
  ]);
  assert_eq!(module.explain("f", true), first);
  assert_eq!(Module::new(source).explain("f", true), first);
}

#[test]
fn pure_functions_have_no_explanation() {
  assert_eq!(all_chains("fn f() -> Int = 1\n", "f").len(), 0);
}

#[test]
fn effects_are_ordered_and_filtered() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                fn f(p: Promise<Int>) {\n  console.log(1)\n  let _ = p.await\n  log('a')\n}\n";
  let module = Module::new(source);
  let effects: Vec<String> = module
    .explain("f", false)
    .into_iter()
    .map(|explanation| explanation.effect)
    .collect();
  assert_eq!(effects, ["Log", "Async", "Js"]);
  let item = module.item("f");
  let hit = module.explain_item(item, Some("Async"), false);
  assert_eq!(module.render(&hit), ["Async: await p `p.await`"]);
  assert_eq!(module.explain_item(item, Some("State"), false).len(), 0);
  assert_eq!(module.explain_item(item, Some("js"), false).len(), 0);
}

#[test]
fn explain_mode_does_not_change_inference() {
  let source = "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn logging() {\n  console.log(1)\n}\n\
                fn f(p: Promise<Int>) {\n  apply(logging)\n  apply(helper)\n  let _ = p.await\n  fn helper() {\n    console.log(2)\n  }\n}\n";
  let module = Module::new(source);
  let item = module.item("f");
  let before = infer_body(&module.db, module.package, module.file, item);
  let body = togi_hir::function_body(&module.db, module.file, item);
  let mut checker = Checker::new(&module.db, module.package, module.file, item, body);
  checker.explain = true;
  assert_eq!(&checker.run(), before);
  assert!(!checker.edges.is_empty());
  let mut plain = Checker::new(&module.db, module.package, module.file, item, body);
  let _ = plain.run();
  assert!(plain.edges.is_empty());
  let _ = module.explain("f", true);
  assert_eq!(
    infer_body(&module.db, module.package, module.file, item),
    before
  );
}

#[test]
fn other_modules_are_followed() {
  let module = Module::with_library(
    "export fn declared() -> () with Js {\n  console.log(1)\n}\n\
     fn inferred() {\n  console.log(2)\n}\n\
     export { inferred }\n",
    "import { declared, inferred } from './lib.tg'\n\
     fn f() {\n  declared()\n  inferred()\n}\n\
     fn twice() {\n  declared()\n  inferred()\n  declared()\n  inferred()\n}\n",
  );
  let expected = [
    "Js: m.tg: declared_row declared `declared()`",
    "Js: m.tg: call inferred `inferred()` > lib.tg: extern_call console.log `console.log(2)`",
  ];
  assert_eq!(module.all_chains("f"), expected);
  assert_eq!(module.all_chains("twice"), expected);
}

#[test]
fn task_operations_and_their_callbacks() {
  let source = "fn logging() {\n  console.log(1)\n}\n\
                fn f() {\n  Task::spawn(logging)\n}\n\
                fn g() {\n  let _ = Task::all([logging]).await\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Task: operation Task::spawn `Task::spawn(logging)`",
    "Js: callback logging `Task::spawn(logging)` > extern_call console.log `console.log(1)`",
  ]);
  let _ = all_chains(source, "g");
}

#[test]
fn a_handled_effect_of_a_callback_has_no_chain() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn logger() {\n  log('a')\n  console.log(1)\n}\n\
                fn f() {\n  handle apply(logger) {\n    log(message) => (),\n  }\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Js: callback logger `apply(logger)` > extern_call console.log `console.log(1)`"
  ]);
}

#[test]
fn an_awaited_async_call_is_followed_into_the_callee() {
  let source = "fn load(p: Promise<Int>) -> Int = p.await\n\
                fn f(p: Promise<Int>) -> Int = load(p).await\n";
  assert_eq!(all_chains(source, "f"), [
    "Async: call load `load(p)` > await p `p.await`"
  ]);
}

#[test]
fn an_awaited_declared_async_call_is_one_step() {
  let source = "fn load(p: Promise<Int>) -> Int with Async = p.await\n\
                fn f(p: Promise<Int>) -> Int = load(p).await\n";
  assert_eq!(all_chains(source, "f"), [
    "Async: declared_row load `load(p)`"
  ]);
}

#[test]
fn an_awaited_extern_value_is_an_await_origin() {
  assert_eq!(all_chains("fn f() {\n  window.ready.await\n}\n", "f"), [
    "Async: await window.ready `window.ready.await`"
  ]);
}

#[test]
fn every_awaited_async_call_records_its_own_edge() {
  let source = "struct Loader { n: Int }\n\
                fn Loader::get(self, p: Promise<Int>) -> Int = p.await\n\
                fn load(p: Promise<Int>) -> Int = p.await\n\
                fn piped(p: Promise<Int>) -> Int = (p |> load).await\n\
                fn method(l: Loader, p: Promise<Int>) -> Int = l.get(p).await\n\
                fn local(k: fn() -> Int with Async) -> Int = k().await\n\
                fn closure(p: Promise<Int>) -> Int = (x => load(x))(p).await\n\
                fn apply<e>(cb: fn() -> Int with e) -> Int with e = cb()\n\
                fn passed(k: fn() -> Int with Async) -> Int = apply(k).await\n\
                fn again(n: Int) -> () with Async {\n  again(n - 1).await\n}\n";
  let module = Module::new(source);
  assert_eq!(module.all_chains("piped"), [
    "Async: call load `load` > await p `p.await`"
  ]);
  assert_eq!(module.all_chains("method"), [
    "Async: call Loader::get `l.get(p)` > await p `p.await`"
  ]);
  assert_eq!(module.all_chains("local"), ["Async: callback k `k()`"]);
  assert_eq!(module.all_chains("closure"), [
    "Async: call <closure> `(x => load(x))(p)` > call load `load(x)` > await p `p.await`"
  ]);
  assert_eq!(module.all_chains("passed"), [
    "Async: callback k `apply(k)`"
  ]);
  assert_eq!(module.all_chains("again"), [
    "Async: declared_row again `again(n - 1)`"
  ]);
}

#[test]
fn a_late_bound_async_call_has_an_edge() {
  let source = "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn f(p: Promise<Int>) {\n  apply(helper).await\n  fn helper() {\n    let _ = p.await\n  }\n}\n";
  let chains = all_chains(source, "f");
  assert!(
    chains.contains(&"Async: callback helper `apply(helper)` > await p `p.await`".to_owned()),
    "{chains:?}"
  );
}

#[test]
fn a_repeated_component_is_not_a_second_origin_kind() {
  let module = Module::with_kind(
    "m.tgx",
    FileKind::Tgx,
    "fn Run<e>(props: { action: fn() -> () with e }) -> Jsx with e {\n  props.action()\n  <span />\n}\n\
     fn logging() {\n  console.log(1)\n}\n\
     fn quiet() {}\n\
     fn App() -> Jsx {\n  let _ = <Run action={logging} />\n  <Run action={quiet} />\n}\n",
  );
  assert_eq!(module.all_chains("App"), [
    "Js: callback logging `<Run action={logging} />` > extern_call console.log `console.log(1)`"
  ]);
}

#[test]
fn interleaved_effects_do_not_repeat_chains() {
  // Two variables of one call supply the same two effects, one bound at
  // the call and one bound later.
  let source = "fn both<a, b>(x: fn() -> () with a, y: fn() -> () with b) -> () with a + b {\n  x()\n  y()\n}\n\
                fn noisy() {\n  console.log(1)\n  Task::sleep(1)\n}\n\
                fn f() {\n  both(noisy, helper)\n  fn helper() {\n    console.log(2)\n    Task::sleep(2)\n  }\n}\n";
  let chains = all_chains(source, "f");
  let mut unique = chains.clone();
  unique.sort();
  unique.dedup();
  assert_eq!(unique.len(), chains.len(), "{chains:#?}");
}

#[test]
fn two_calls_of_one_declared_callee_are_one_origin() {
  let source = "export fn wide() -> Int with Js = 1\n\
                fn helper() {\n  let _ = wide()\n}\n\
                fn f() {\n  let _ = wide()\n  let _ = wide()\n  helper()\n  console.log(1)\n  console.log(2)\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Js: declared_row wide `wide()`",
    "Js: extern_call console.log `console.log(1)`",
    "Js: extern_call console.log `console.log(2)`",
  ]);
}

#[test]
fn top_level_items_are_explained() {
  let module = Module::new("let x = console.log(1)\n");
  let item = togi_hir::module_item_tree(&module.db, module.file).items[0].id();
  assert_eq!(module.render(&module.explain_item(item, None, true)), [
    "Js: extern_call console.log `console.log(1)`"
  ]);
  let module = Module::new("let run: fn() -> () with Js = console.beep\n");
  let item = togi_hir::module_item_tree(&module.db, module.file).items[0].id();
  assert_eq!(module.render(&module.explain_item(item, None, true)), [
    "Js: extern_call console.beep `console.beep`"
  ]);
}

#[test]
fn ctl_operations_and_handler_clauses() {
  let source = "effect Raise { ctl raise(message: String) -> Never }\n\
                fn boom() {\n  raise('a')\n}\n\
                fn caught() {\n  handle boom() {\n    raise(message) => console.log(message),\n  }\n}\n";
  assert_eq!(all_chains(source, "boom"), [
    "Raise: operation Raise::raise `raise('a')`"
  ]);
  assert_eq!(all_chains(source, "caught"), [
    "Js: extern_call console.log `console.log(message)`"
  ]);
}

#[test]
fn namespace_import_calls() {
  let module = Module::with_library(
    "export fn declared() -> () with Js {\n  console.log(1)\n}\n\
     export fn pure() -> Int = 1\n",
    "import * as a from './lib.tg'\n\
     fn f() {\n  let _ = a.pure()\n  a.declared()\n}\n",
  );
  assert_eq!(module.all_chains("f"), [
    "Js: m.tg: declared_row a.declared `a.declared()`"
  ]);
}

#[test]
fn imported_operations_and_methods() {
  let module = Module::with_library(
    "export effect Log { fn log(message: String) -> () }\n\
     export struct Counter { n: Int }\n\
     export fn Counter::inc(self) -> () with Js {\n  console.log(self.n)\n}\n\
     export fn Counter::get(self) {\n  console.log(self.n)\n}\n",
    "import { Log, Counter } from './lib.tg'\n\
     fn f(c: Counter) {\n  Log::log('a')\n  c.inc()\n  Counter::get(c)\n}\n",
  );
  assert_eq!(module.all_chains("f"), [
    "Log: m.tg: operation Log::log `Log::log('a')`",
    "Js: m.tg: declared_row Counter::inc `c.inc()`",
    "Js: m.tg: call Counter::get `Counter::get(c)` > lib.tg: extern_call console.log \
     `console.log(self.n)`",
  ]);
}

/// `m.tg` with `source`, in a package that depends on the `@togi`
/// package `dep-togi` and on the JavaScript package `dep-js`.
fn with_packages(name: &str, source: &str, check: impl FnOnce(&Module)) {
  let root = std::env::temp_dir().join(format!("togi-why-{name}-{}", std::process::id()));
  for (dependency, declarations) in [
    (
      "dep-togi",
      "/** @togi-interface 1 */\n\
       /** @togi fn shout(message: String) -> () with Js */\n\
       export declare function shout(message: string): void;\n",
    ),
    (
      "dep-js",
      "export declare function shout(message: string): void;\n",
    ),
  ] {
    let directory = root.join("node_modules").join(dependency);
    std::fs::create_dir_all(directory.join("dist")).expect("package directory");
    std::fs::write(
      directory.join("package.json"),
      format!(
        r#"{{"name": "{dependency}", "exports": {{".": {{"types": "./dist/index.d.ts"}}}}}}"#
      ),
    )
    .expect("package.json");
    std::fs::write(directory.join("dist/index.d.ts"), declarations).expect("index.d.ts");
  }
  let mut module = Module::new(source);
  module.package = Package::new(&module.db, root.to_string_lossy().into_owned(), vec![
    module.file,
  ]);
  check(&module);
  let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn package_function_calls() {
  let source = "import { shout } from 'dep-togi'\n\
                import { shout as yell } from 'dep-togi'\n\
                import * as pkg from 'dep-togi'\n\
                fn named() {\n  shout('a')\n}\n\
                fn aliased() {\n  yell('a')\n}\n\
                fn namespace() {\n  pkg.shout('a')\n}\n\
                fn piped() {\n  'a' |> shout\n}\n\
                fn piped_member() {\n  'a' |> pkg.shout\n}\n\
                fn passed(xs: Array<String>) {\n  let _ = xs.map(shout)\n}\n\
                fn shadowed(pkg: { shout: fn(String) -> () with Js }) {\n  pkg.shout('a')\n}\n";
  with_packages("togi", source, |module| {
    assert_eq!(module.all_chains("named"), [
      "Js: package_call shout `shout('a')`"
    ]);
    assert_eq!(module.all_chains("aliased"), [
      "Js: package_call yell `yell('a')`"
    ]);
    assert_eq!(module.all_chains("namespace"), [
      "Js: package_call pkg.shout `pkg.shout('a')`"
    ]);
    assert_eq!(module.all_chains("piped"), [
      "Js: package_call shout `shout`"
    ]);
    assert_eq!(module.all_chains("piped_member"), [
      "Js: package_call pkg.shout `pkg.shout`"
    ]);
    assert_eq!(module.all_chains("passed"), [
      "Js: package_call shout `xs.map(shout)`"
    ]);
    assert_eq!(module.all_chains("shadowed"), [
      "Js: callback pkg.shout `pkg.shout('a')`"
    ]);
  });
}

#[test]
fn javascript_package_calls_stay_extern() {
  let source = "import * as pkg from 'dep-js'\n\
                fn f() {\n  pkg.shout('a')\n}\n";
  with_packages("js", source, |module| {
    assert_eq!(module.all_chains("f"), [
      "Js: extern_call pkg.shout `pkg.shout('a')`"
    ]);
  });
}

#[test]
fn chains_cross_modules() {
  let module = Module::with_modules(
    &[(
      "format.tg",
      "fn debugLog(n: Int) {\n  console.log(n)\n}\n\
       fn formatMoney(n: Int) -> Int {\n  debugLog(n)\n  n\n}\n\
       export { formatMoney }\n\
       export fn noisy() {\n  console.warn(1)\n}\n\
       export fn pure() -> Int = 1\n\
       export fn wide() -> Int with Js = 1\n\
       export struct Counter { n: Int }\n\
       export fn Counter::inc(self) {\n  console.log(self.n)\n}\n",
    )],
    "import { formatMoney, wide, Counter } from './format.tg'\n\
     import * as a from './format.tg'\n\
     fn pricing(n: Int) -> Int = formatMoney(n)\n\
     fn space() {\n  let _ = a.pure()\n  a.noisy()\n}\n\
     fn counted(counter: Counter) {\n  counter.inc()\n}\n\
     fn declared() {\n  let _ = wide()\n}\n\
     fn mapped(xs: Array<Int>) {\n  let _ = xs.map(formatMoney)\n}\n",
  );
  assert_eq!(module.all_chains("pricing"), [
    "Js: m.tg: call formatMoney `formatMoney(n)` > format.tg: call debugLog `debugLog(n)` > \
     format.tg: extern_call console.log `console.log(n)`"
  ]);
  assert_eq!(module.all_chains("space"), [
    "Js: m.tg: call a.noisy `a.noisy()` > format.tg: extern_call console.warn `console.warn(1)`"
  ]);
  assert_eq!(module.all_chains("counted"), [
    "Js: m.tg: call Counter::inc `counter.inc()` > format.tg: extern_call console.log \
     `console.log(self.n)`"
  ]);
  assert_eq!(module.all_chains("declared"), [
    "Js: m.tg: declared_row wide `wide()`"
  ]);
  assert_eq!(module.all_chains("mapped"), [
    "Js: m.tg: callback formatMoney `xs.map(formatMoney)` > format.tg: call debugLog \
     `debugLog(n)` > format.tg: extern_call console.log `console.log(n)`"
  ]);
}

#[test]
fn cross_module_recursion_terminates() {
  let module = Module::with_library(
    "import { even } from './m.tg'\n\
     export fn odd(n: Int) -> () {\n  even(n - 1)\n  console.log(n)\n}\n",
    "import { odd } from './lib.tg'\n\
     export fn even(n: Int) -> () {\n  odd(n - 1)\n}\n",
  );
  assert_eq!(module.all_chains("even"), [
    "Js: m.tg: call odd `odd(n - 1)` > lib.tg: extern_call console.log `console.log(n)`"
  ]);
}

#[test]
fn equal_length_chains_are_ordered_by_position() {
  let others = [
    ("z.tg", "export fn zed() {\n  console.log(1)\n}\n"),
    ("a.tg", "export fn ay() {\n  console.log(2)\n}\n"),
  ];
  let source = "import { zed } from './z.tg'\n\
                import { ay } from './a.tg'\n\
                fn f() {\n  zed()\n  ay()\n}\n";
  let module = Module::with_modules(&others, source);
  let first = module.explain("f", true);
  assert_eq!(module.render(&first), [
    "Js: m.tg: call zed `zed()` > z.tg: extern_call console.log `console.log(1)`",
    "Js: m.tg: call ay `ay()` > a.tg: extern_call console.log `console.log(2)`",
  ]);
  assert_eq!(module.explain("f", true), first);
  assert_eq!(
    Module::with_modules(&others, source).explain("f", true),
    first
  );
}

#[test]
fn closure_arguments_are_followed() {
  let source = "fn helper(n: Int) {\n  console.log(n)\n}\n\
                fn direct(xs: Array<Int>) {\n  let _ = xs.map(x => console.log(x))\n}\n\
                fn helped(xs: Array<Int>) {\n  let _ = xs.map(x => helper(x))\n}\n\
                fn nested(xs: Array<Array<Int>>) {\n  let _ = xs.map(ys => ys.map(y => helper(y)))\n}\n\
                fn updated(r: Ref<Int>) {\n  r.update(x => {\n    console.log(x)\n    x\n  })\n}\n\
                fn option(o: Option<Int>) {\n  let _ = o.map(x => helper(x))\n}\n";
  let module = Module::new(source);
  assert_eq!(module.all_chains("direct"), [
    "Js: callback <closure> `xs.map(x => console.log(x))` > extern_call console.log \
     `console.log(x)`"
  ]);
  assert_eq!(module.all_chains("helped"), [
    "Js: callback <closure> `xs.map(x => helper(x))` > call helper `helper(x)` > extern_call \
     console.log `console.log(n)`"
  ]);
  assert_eq!(module.all_chains("nested"), [
    "Js: callback <closure> `xs.map(ys => ys.map(y => helper(y)))` > callback <closure> \
     `ys.map(y => helper(y))` > call helper `helper(y)` > extern_call console.log \
     `console.log(n)`"
  ]);
  assert_eq!(module.all_chains("updated"), [
    "Js: callback <closure> `r.update(x => {\n    console.log(x)\n    x\n  })` > extern_call \
     console.log `console.log(x)`"
  ]);
  assert_eq!(module.all_chains("option"), [
    "Js: callback <closure> `o.map(x => helper(x))` > call helper `helper(x)` > extern_call \
     console.log `console.log(n)`"
  ]);
}

#[test]
fn applied_closures_are_followed() {
  let source = "fn direct() {\n  (x => console.log(x))(1)\n}\n\
                fn piped() {\n  1 |> x => console.log(x)\n}\n\
                fn add(a: Int, b: Int) -> Int {\n  console.log(a)\n  a + b\n}\n\
                fn capture() -> Int = 1 |> add(_, 2)\n\
                fn first(n: Int) -> Int {\n  console.log(n)\n  n\n}\n\
                fn second(n: Int) -> Int = n\n\
                fn composed() -> Int {\n  let both = first >> second\n  both(1)\n}\n\
                fn local() {\n  fn say() {\n    console.log(1)\n  }\n  say()\n}\n\
                fn bound() {\n  let say = () => console.log(2)\n  say()\n}\n\
                fn passed(xs: Array<Int>) {\n  let say = (n: Int) => console.log(n)\n  let _ = xs.map(say)\n}\n\
                fn returns() {\n  let make = () => () => console.log(3)\n  make()()\n}\n";
  let module = Module::new(source);
  let expected = [
    (
      "direct",
      "call <closure> `(x => console.log(x))(1)` > extern_call console.log `console.log(x)`",
    ),
    (
      "piped",
      "call <closure> `x => console.log(x)` > extern_call console.log `console.log(x)`",
    ),
    (
      "capture",
      "call add `1 |> add(_, 2)` > extern_call console.log `console.log(a)`",
    ),
    (
      "composed",
      "call both `both(1)` > call first `first >> second` > extern_call console.log \
       `console.log(n)`",
    ),
    (
      "local",
      "call say `say()` > extern_call console.log `console.log(1)`",
    ),
    (
      "bound",
      "call say `say()` > extern_call console.log `console.log(2)`",
    ),
    (
      "passed",
      "callback say `xs.map(say)` > extern_call console.log `console.log(n)`",
    ),
    // The called value is what another call returned.
    ("returns", "callback make `make()()`"),
  ];
  for (symbol, chain) in expected {
    assert_eq!(
      module.all_chains(symbol),
      [format!("Js: {chain}")],
      "{symbol}"
    );
  }
}

#[test]
fn a_closure_without_an_edge_ends_the_chain_at_the_call() {
  // The effect of `apply` comes from a callback parameter of the closure.
  let source = "fn run(cb: fn() -> () with Js) {\n  let k = () => cb\n  k()()\n}\n";
  assert_eq!(all_chains(source, "run"), ["Js: callback k `k()()`"]);
}

#[test]
fn mutable_and_reassigned_bindings_stay_opaque() {
  let source = "fn f() {\n  let mut k = () => console.log(1)\n  k = () => console.log(2)\n  k()\n}\n\
                fn g(pair: (fn() -> () with Js, Int)) {\n  let (k, _) = pair\n  k()\n}\n";
  assert_eq!(chains(source, "f"), ["Js: callback k `k()`"]);
  assert_eq!(chains(source, "g"), ["Js: callback k `k()`"]);
}

#[test]
fn closure_names_follow_the_checker_scopes() {
  let source = "fn siblings(flag: Bool) {\n  if flag {\n    let k = () => console.log(1)\n    k()\n  } else {\n    let k = () => console.log(2)\n    k()\n  }\n}\n\
                fn shadowed(flag: Bool) {\n  let k = () => console.log(1)\n  if flag {\n    let k = () => console.log(2)\n    k()\n  }\n  k()\n}\n\
                fn parameter() {\n  let k = () => console.log(1)\n  let run = (k: fn() -> () with Js) => k()\n  run(k)\n}\n\
                fn rebound(other: fn() -> () with Js) {\n  let k = () => console.log(1)\n  let k = other\n  k()\n}\n";
  let module = Module::new(source);
  assert_eq!(module.all_chains("siblings"), [
    "Js: call k `k()` > extern_call console.log `console.log(1)`",
    "Js: call k `k()` > extern_call console.log `console.log(2)`",
  ]);
  assert_eq!(module.all_chains("shadowed"), [
    "Js: call k `k()` > extern_call console.log `console.log(2)`",
    "Js: call k `k()` > extern_call console.log `console.log(1)`",
  ]);
  assert_eq!(module.all_chains("parameter"), [
    "Js: call run `run(k)` > callback k `k()`"
  ]);
  assert_eq!(module.all_chains("rebound"), ["Js: callback k `k()`"]);
}

#[test]
fn handle_and_closures() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                fn inside() {\n  let k = () => handle log('a') {\n    log(message) => (),\n  }\n  k()\n}\n\
                fn around() {\n  let k = () => {\n    log('a')\n    console.log(1)\n  }\n  handle k() {\n    log(message) => (),\n  }\n}\n\
                fn clause() {\n  let k = () => handle log('a') {\n    log(message) => console.log(message),\n  }\n  k()\n}\n";
  let module = Module::new(source);
  assert_eq!(module.all_chains("inside").len(), 0);
  assert_eq!(module.all_chains("around"), [
    "Js: call k `k()` > extern_call console.log `console.log(1)`"
  ]);
  assert_eq!(module.all_chains("clause"), [
    "Js: call k `k()` > extern_call console.log `console.log(message)`"
  ]);
}

#[test]
fn closures_in_contract_predicates_contribute_nothing() {
  let source = "#[requires([1].map(x => console.log(x)).len() == 1)]\n\
                fn f() {\n  console.warn(1)\n}\n";
  let module = Module::new(source);
  assert_eq!(module.all_chains("f"), [
    "Js: extern_call console.warn `console.warn(1)`"
  ]);
  let item = module.item("f");
  let body = togi_hir::function_body(&module.db, module.file, item);
  let mut checker = Checker::new(&module.db, module.package, module.file, item, body);
  checker.explain = true;
  let _ = checker.run();
  assert_eq!(checker.edges.keys().collect::<Vec<_>>(), [&None]);
}

#[test]
fn closure_rows_and_effect_variables() {
  let source = "fn declared(xs: Array<Int>) {\n  let _ = xs.map(say)\n  fn say(n: Int) -> () with Js {\n    console.log(n)\n  }\n}\n\
                fn performs<e>(xs: Array<Int>, cb: fn(Int) -> Int with e) -> Array<Int> with e = xs.map(x => cb(x))\n\
                fn awaited(p: Promise<Int>) -> Int {\n  let k = () => p.await\n  k().await\n}\n";
  let module = Module::new(source);
  assert_eq!(module.all_chains("declared"), [
    "Js: declared_row say `xs.map(say)`"
  ]);
  assert_eq!(module.all_chains("performs"), [
    "e: callback <closure> `xs.map(x => cb(x))` > effect_var cb `cb(x)`"
  ]);
  assert_eq!(module.all_chains("awaited"), [
    "Async: call k `k()` > await p `p.await`"
  ]);
}

#[test]
fn a_recursive_local_function_terminates() {
  let source =
    "fn f() {\n  fn say(n: Int) -> () {\n    say(n - 1)\n    console.log(n)\n  }\n  say(1)\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Js: call say `say(1)` > extern_call console.log `console.log(n)`"
  ]);
}

#[test]
fn component_attribute_closures_are_followed() {
  let module = Module::with_kind(
    "m.tgx",
    FileKind::Tgx,
    "fn Run<e>(props: { action: fn() -> () with e }) -> Jsx with e {\n  props.action()\n  <span />\n}\n\
     fn App() -> Jsx = <Run action={() => console.log(1)} />\n",
  );
  assert_eq!(module.all_chains("App"), [
    "Js: callback <closure> `<Run action={() => console.log(1)} />` > extern_call console.log \
     `console.log(1)`"
  ]);
}

#[test]
fn methods_passed_as_values_are_followed() {
  let source = "struct Counter { n: Int }\n\
                fn Counter::inc(self) -> Int {\n  console.log(self.n)\n  self.n\n}\n\
                fn mapped(xs: Array<Counter>) {\n  let _ = xs.map(Counter::inc)\n}\n";
  assert_eq!(all_chains(source, "mapped"), [
    "Js: callback Counter::inc `xs.map(Counter::inc)` > extern_call console.log \
     `console.log(self.n)`"
  ]);
}

#[test]
fn effect_variables_of_different_functions_are_not_confused() {
  // `same` and `other` differ only in the name of their own variable, so
  // both give the same chain for the variable of the caller.
  let source = "fn same<e>(cb: fn() -> () with e) {\n  cb()\n}\n\
                fn other<f>(cb: fn() -> () with f) {\n  cb()\n}\n\
                fn higher<e>(run: fn(fn() -> () with e) -> () with e, cb: fn() -> () with e) -> () with e {\n  run(cb)\n}\n\
                fn f<e>(cb: fn() -> () with e) -> () with e {\n  higher(same, cb)\n}\n\
                fn g<e>(cb: fn() -> () with e) -> () with e {\n  higher(other, cb)\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "e: callback same `higher(same, cb)`",
    "e: effect_var cb `higher(same, cb)`",
  ]);
  assert_eq!(all_chains(source, "g"), [
    "e: callback other `higher(other, cb)`",
    "e: effect_var cb `higher(other, cb)`",
  ]);
}

#[test]
fn a_javascript_value_used_as_a_function_is_an_origin() {
  let source = "struct Runner { run: fn() -> () with Js }\n\
                fn run(cb: fn(String) -> ()) {\n  cb('a')\n}\n\
                fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn pure_callback() {\n  run(console.log)\n}\n\
                fn generic() {\n  apply(console.beep)\n}\n\
                fn bound() {\n  let beep: fn() -> () with Js = console.beep\n}\n\
                fn returned() -> fn() -> () with Js {\n  console.beep\n}\n\
                fn field() {\n  let _ = Runner { run: console.beep }\n}\n\
                fn caller() {\n  pure_callback()\n}\n\
                fn beside() {\n  apply(console.beep)\n  console.log(9)\n}\n";
  let module = Module::new(source);
  assert_eq!(module.all_chains("pure_callback"), [
    "Js: extern_call console.log `console.log`"
  ]);
  for symbol in ["generic", "bound", "returned", "field"] {
    assert_eq!(
      module.all_chains(symbol),
      ["Js: extern_call console.beep `console.beep`"],
      "{symbol}"
    );
  }
  assert_eq!(module.all_chains("caller"), [
    "Js: call pure_callback `pure_callback()` > extern_call console.log `console.log`"
  ]);
  assert_eq!(module.all_chains("beside"), [
    "Js: extern_call console.beep `console.beep`",
    "Js: extern_call console.log `console.log(9)`",
  ]);
}

#[test]
fn coerced_values_are_named_inside_composite_expressions() {
  let source = "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn take(all: Array<fn(String) -> ()>) {}\n\
                type Beep = fn() -> () with Js\n\
                fn branch(flag: Bool) {\n  apply(if flag { console.beep } else { console.clear })\n}\n\
                fn matched(flag: Bool) {\n  apply(match flag {\n    true => console.beep,\n    false => console.clear,\n  })\n}\n\
                fn tuple() {\n  let pair: (Beep, Beep) = (console.beep, console.clear)\n}\n\
                fn option() {\n  let beep: Option<fn() -> () with Js> = Some(console.beep)\n}\n\
                fn variable() {\n  let all = [console.log]\n  take(all)\n}\n";
  let module = Module::new(source);
  for symbol in ["branch", "matched", "tuple"] {
    assert_eq!(
      module.all_chains(symbol),
      [
        "Js: extern_call console.beep `console.beep`",
        "Js: extern_call console.clear `console.clear`",
      ],
      "{symbol}"
    );
  }
  assert_eq!(module.all_chains("option"), [
    "Js: extern_call console.beep `console.beep`"
  ]);
  assert_eq!(module.all_chains("variable"), ["Js: extern_call all `all`"]);
}

#[test]
fn a_coerced_package_function_is_a_package_call() {
  let source = "import * as pkg from 'dep-togi'\n\
                fn run(cb: fn(String) -> ()) {\n  cb('a')\n}\n\
                fn f() {\n  run(pkg.shout)\n}\n";
  with_packages("coerced", source, |module| {
    assert_eq!(module.all_chains("f"), [
      "Js: package_call pkg.shout `pkg.shout`"
    ]);
  });
}

#[test]
fn a_module_binding_shadows_a_package_namespace() {
  let source = "import * as pkg from 'dep-togi'\n\
                let pkg = window\n\
                fn f() {\n  pkg.shout('a')\n}\n";
  with_packages("shadowing", source, |module| {
    assert_eq!(module.all_chains("f"), [
      "Js: extern_call pkg.shout `pkg.shout('a')`"
    ]);
  });
}

#[test]
fn a_handled_operation_is_not_listed_beside_an_unhandled_one() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                fn f() {\n  handle log('handled') {\n    log(message) => (),\n  }\n  log('unhandled')\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Log: operation Log::log `log('unhandled')`"
  ]);
}

#[test]
fn equal_chains_are_listed_once() {
  // Both arguments are `f`, and its declared row ends both chains.
  let source = "fn both<a, b>(x: fn() -> () with a, y: fn() -> () with b) -> () with a + b {\n  x()\n  y()\n}\n\
                fn f() -> () with Js {\n  both(f, f)\n}\n";
  assert_eq!(all_chains(source, "f"), ["Js: declared_row f `both(f, f)`"]);
  // Two methods of the same name on types of the same name.
  let library = "export struct C { n: Int }\n\
                 export fn C::inc(self) -> () with Js {\n  console.log(self.n)\n}\n";
  let module = Module::with_modules(
    &[("a.tg", library), ("b.tg", library)],
    "import { C } from './a.tg'\n\
     import { C as D } from './b.tg'\n\
     fn both<a, b>(x: fn() -> () with a, y: fn() -> () with b) -> () with a + b {\n  x()\n  y()\n}\n\
     fn f(c: C, d: D) {\n  both(c.inc, d.inc)\n}\n",
  );
  assert_eq!(module.all_chains("f"), [
    "Js: m.tg: declared_row C::inc `both(c.inc, d.inc)`"
  ]);
}

#[test]
fn nested_calls_are_ordered_by_position() {
  // The inner call is checked first.
  let source = "fn inner() -> Int {\n  console.log(1)\n  1\n}\n\
                fn outer(n: Int) {\n  console.log(n)\n}\n\
                fn f() {\n  outer(inner())\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "Js: call outer `outer(inner())` > extern_call console.log `console.log(n)`",
    "Js: call inner `inner()` > extern_call console.log `console.log(1)`",
  ]);
}

#[test]
fn a_method_value_is_followed_and_a_field_is_not() {
  let source = "struct Counter { n: Int }\n\
                fn Counter::inc(self) {\n  console.log(self.n)\n}\n\
                struct Hook { inc: fn() -> () with Js }\n\
                fn Hook::inc(self) {\n  console.log(1)\n}\n\
                fn run<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn method(c: Counter) {\n  run(c.inc)\n}\n\
                fn field(h: Hook) {\n  run(h.inc)\n}\n";
  let module = Module::new(source);
  assert_eq!(module.all_chains("method"), [
    "Js: callback Counter::inc `run(c.inc)` > extern_call console.log `console.log(self.n)`"
  ]);
  assert_eq!(module.all_chains("field"), [
    "Js: callback h.inc `run(h.inc)`"
  ]);
}

#[test]
fn a_closure_that_receives_the_callback_is_followed() {
  let source = "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn logger() {\n  console.log(1)\n}\n\
                fn pure() {}\n\
                fn once() {\n  let k = (g) => apply(g)\n  k(logger)\n}\n\
                fn twice() {\n  let k = (g) => apply(g)\n  k(logger)\n  k(pure)\n}\n";
  let module = Module::new(source);
  let expected = "Js: call k `k(logger)` > callback g `apply(g)`";
  assert_eq!(module.all_chains("once"), [expected]);
  assert_eq!(module.all_chains("twice"), [expected]);
}

#[test]
fn an_alias_attributes_the_effect_to_its_argument() {
  let source = "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
                fn logger() {\n  console.log(1)\n}\n\
                fn logger2() {\n  console.log(2)\n}\n\
                fn pure() {}\n\
                fn two() {\n  let a = apply\n  a(logger)\n  a(logger2)\n}\n\
                fn mixed() {\n  let a = apply\n  a(logger)\n  a(pure)\n}\n";
  let module = Module::new(source);
  let first = "Js: callback logger `a(logger)` > extern_call console.log `console.log(1)`";
  assert_eq!(module.all_chains("two"), [
    first,
    "Js: callback logger2 `a(logger2)` > extern_call console.log `console.log(2)`",
  ]);
  assert_eq!(module.all_chains("mixed"), [first]);
}

#[test]
fn a_rigid_variable_of_a_function_value_stays_with_the_value() {
  let source = "fn f<e>(cb: fn(fn() -> () with e) -> () with e, x: fn() -> () with e) -> () with e {\n  cb(x)\n}\n";
  assert_eq!(all_chains(source, "f"), ["e: effect_var cb `cb(x)`"]);
}

#[test]
fn a_component_attribute_supplies_only_the_effect_of_its_prop() {
  // `C` never reads its props. The variable of its row is bound by
  // `helper`, after `C` is checked.
  let unread = Module::with_kind(
    "m.tgx",
    FileKind::Tgx,
    "fn apply<e>(cb: fn() -> () with e) -> () with e {\n  cb()\n}\n\
     fn logger() {\n  console.log(1)\n}\n\
     fn App() -> Jsx {\n  let C = (p) => {\n    apply(helper)\n    <span />\n  }\n  fn helper() {\n    console.log(2)\n  }\n  <C on={logger} />\n}\n",
  );
  assert_eq!(unread.all_chains("App"), [
    "Js: call C `<C on={logger} />` > callback helper `apply(helper)` > extern_call console.log \
     `console.log(2)`"
  ]);
  // The type of `other` has no effect variable.
  let fixed = Module::with_kind(
    "m.tgx",
    FileKind::Tgx,
    "fn Run<e>(props: { action: fn() -> () with e, other: fn() -> () with Js }) -> Jsx with e {\n  props.action()\n  <span />\n}\n\
     fn noisy() {\n  console.log(1)\n}\n\
     fn logger() {\n  console.log(2)\n}\n\
     fn App() -> Jsx = <Run action={noisy} other={logger} />\n",
  );
  assert_eq!(fixed.all_chains("App"), [
    "Js: callback noisy `<Run action={noisy} other={logger} />` > extern_call console.log \
     `console.log(1)`"
  ]);
  // The same props as a struct.
  let nominal = Module::with_kind(
    "m.tgx",
    FileKind::Tgx,
    "struct P<T> { action: T, other: fn() -> () with Js }\n\
     fn Run<e>(props: P<fn() -> () with e>) -> Jsx with e {\n  props.action()\n  <span />\n}\n\
     fn noisy() {\n  console.log(1)\n}\n\
     fn logger() {\n  console.log(2)\n}\n\
     fn App() -> Jsx = <Run action={noisy} other={logger} />\n",
  );
  assert_eq!(nominal.all_chains("App"), [
    "Js: callback noisy `<Run action={noisy} other={logger} />` > extern_call console.log \
     `console.log(1)`"
  ]);
}

#[test]
fn each_element_of_a_component_alias_has_its_own_argument() {
  let module = Module::with_kind(
    "m.tgx",
    FileKind::Tgx,
    "fn Run<e>(props: { action: fn() -> () with e }) -> Jsx with e {\n  props.action()\n  <span />\n}\n\
     fn logger() {\n  console.log(1)\n}\n\
     fn noisy() {\n  console.log(2)\n}\n\
     fn App() -> Jsx {\n  let C = Run\n  let _ = <C action={logger} />\n  <C action={noisy} />\n}\n",
  );
  assert_eq!(module.all_chains("App"), [
    "Js: callback logger `<C action={logger} />` > extern_call console.log `console.log(1)`",
    "Js: callback noisy `<C action={noisy} />` > extern_call console.log `console.log(2)`",
  ]);
}

#[test]
fn an_argument_that_a_closure_called_in_place_ignores_is_not_listed() {
  let source = "fn f<e>(cb: fn() -> () with e, other: fn() -> () with e) -> () with e {\n  ((p) => cb())(other)\n}\n";
  assert_eq!(all_chains(source, "f"), [
    "e: call <closure> `((p) => cb())(other)` > effect_var cb `cb()`"
  ]);
}
