//! The origin chains that effect diagnostics carry as related locations.

use togi_db::{Database, Diagnostic, Package, SourceFile};
use togi_syntax::FileKind;

use super::module_diagnostics;

/// The diagnostics of `m.tg`, each as its code followed by one line per
/// related location: `file `source` message`.
fn origins(others: &[(&str, &str)], source: &str) -> Vec<Vec<String>> {
  origins_in("", "m.tg", others, source)
}

/// [`origins`] for the module at `path`, in the package at `root`.
fn origins_in(root: &str, path: &str, others: &[(&str, &str)], source: &str) -> Vec<Vec<String>> {
  let db = Database::default();
  let modules: Vec<(&str, &str)> = std::iter::once((path, source))
    .chain(others.iter().copied())
    .collect();
  let files: Vec<SourceFile> = modules
    .iter()
    .map(|(path, text)| {
      let kind = if std::path::Path::new(path)
        .extension()
        .is_some_and(|ext| ext == "tgx")
      {
        FileKind::Tgx
      } else {
        FileKind::Tg
      };
      SourceFile::new(&db, (*path).to_owned(), (*text).to_owned(), kind)
    })
    .collect();
  let package = Package::new(&db, root.to_owned(), files.clone());
  let render = |diagnostic: &Diagnostic| {
    let related = diagnostic.related().iter().map(|location| {
      let path = location.file().expect("a step names its file");
      let (_, text) = modules
        .iter()
        .find(|(module, _)| *module == path)
        .expect("a module of the package");
      let range = location.range();
      let snippet = &text[usize::from(range.start()) .. usize::from(range.end())];
      format!("{path} `{snippet}` {}", location.message())
    });
    std::iter::once(diagnostic.code().to_owned())
      .chain(related)
      .collect()
  };
  module_diagnostics(&db, package, files[0])
    .iter()
    .map(render)
    .collect()
}

const FORMAT: &str = "fn formatMoney(n: Int) -> Int {\n  console.log(n)\n  n\n}\n\
                      export { formatMoney }\n";

#[test]
fn missing_effects_carries_the_chain_in_order() {
  let source = "import { formatMoney } from './format.tg'\n\
                export fn price(n: Int) -> Int = formatMoney(n)\n";
  assert_eq!(origins(&[("format.tg", FORMAT)], source), [vec![
    "togi/missing-effects",
    "m.tg `formatMoney(n)` `Js` propagates here: calls `formatMoney`",
    "format.tg `console.log(n)` `Js` originates here: extern call `console.log`",
  ]]);
}

#[test]
fn unhandled_effect_carries_the_chain_of_its_own_effect() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                effect Save { fn save() -> () }\n\
                fn both() {\n  save()\n  log('a')\n  console.log(1)\n}\n\
                both()\n";
  assert_eq!(origins(&[], source), [
    vec![
      "togi/unhandled-effect",
      "m.tg `both()` `Log` propagates here: calls `both`",
      "m.tg `log('a')` `Log` originates here: performs operation `Log::log`",
    ],
    vec![
      "togi/unhandled-effect",
      "m.tg `both()` `Save` propagates here: calls `both`",
      "m.tg `save()` `Save` originates here: performs operation `Save::save`",
    ],
  ]);
}

#[test]
fn only_the_missing_effect_is_explained() {
  let source = "export fn f(p: Promise<Int>) -> () with Async {\n  \
                let _ = p.await\n  console.log(1)\n}\n";
  assert_eq!(origins(&[], source), [vec![
    "togi/missing-effects",
    "m.tg `console.log(1)` `Js` originates here: extern call `console.log`",
  ]]);
}

#[test]
fn a_native_effect_gives_no_chain_to_an_unhandled_effect() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                fn say() {\n  log('a')\n}\n\
                let _ = {\n  a: console.log(1),\n  b: say(),\n}\n";
  assert_eq!(origins(&[], source), [vec![
    "togi/unhandled-effect",
    "m.tg `say()` `Log` propagates here: calls `say`",
    "m.tg `log('a')` `Log` originates here: performs operation `Log::log`",
  ]]);
  // The code frame already shows the operation, so there is no step.
  let direct = "effect Log { fn log(message: String) -> () }\n\
                let _ = {\n  a: console.log(1),\n  b: log('a'),\n}\n";
  assert_eq!(origins(&[], direct), [vec!["togi/unhandled-effect"]]);
}

#[test]
fn a_declared_effect_parameter_is_not_explained() {
  let source = "export fn f<e>(cb: fn() -> () with e) -> () with e {\n  \
                cb()\n  console.log(1)\n}\n";
  assert_eq!(origins(&[], source), [vec![
    "togi/missing-effects",
    "m.tg `console.log(1)` `Js` originates here: extern call `console.log`",
  ]]);
}

#[test]
fn a_long_chain_keeps_its_first_and_last_steps() {
  // `f` calls `s1`, and so on; the last function calls `console.log`.
  let chain = |steps: usize| {
    let helpers: Vec<String> = (1 .. steps)
      .map(|index| {
        let body = if index + 1 == steps {
          "console.log(1)".to_owned()
        } else {
          format!("s{}()", index + 1)
        };
        format!("fn s{index}() {{\n  {body}\n}}\n")
      })
      .collect();
    let source = format!("export fn f() -> () {{\n  s1()\n}}\n{}", helpers.concat());
    let mut found = origins(&[], &source);
    assert_eq!(found.len(), 1, "{found:#?}");
    found.remove(0)
  };
  let call = |index: usize, note: &str| {
    format!("m.tg `s{index}()` `Js` propagates here: calls `s{index}`{note}")
  };
  let origin = "m.tg `console.log(1)` `Js` originates here: extern call `console.log`".to_owned();

  let mut whole = vec!["togi/missing-effects".to_owned()];
  whole.extend((1 ..= 7).map(|index| call(index, "")));
  whole.push(origin.clone());
  assert_eq!(chain(8), whole);

  for (steps, note) in [
    (
      9,
      " (1 intermediate step omitted; run `sumu why` for the full chain)",
    ),
    (
      12,
      " (4 intermediate steps omitted; run `sumu why` for the full chain)",
    ),
  ] {
    let mut expected = vec!["togi/missing-effects".to_owned()];
    expected.extend((1 ..= 4).map(|index| call(index, "")));
    expected.push(call(steps - 3, note));
    expected.extend([steps - 2, steps - 1].map(|index| call(index, "")));
    expected.push(origin.clone());
    assert_eq!(chain(steps), expected);
  }
}

#[test]
fn several_missing_effects_give_one_chain_each_in_row_order() {
  let source = "effect Log { fn log(message: String) -> () }\n\
                export fn f(p: Promise<Int>) -> () {\n  \
                console.log(1)\n  console.log(2)\n  let _ = p.await\n  log('a')\n}\n";
  assert_eq!(origins(&[], source), [vec![
    "togi/missing-effects",
    "m.tg `log('a')` `Log` originates here: performs operation `Log::log`",
    "m.tg `p.await` `Async` originates here: `.await` on `p`",
    "m.tg `console.log(1)` `Js` originates here: extern call `console.log`",
  ]]);
}

const FIRST_LOG: &str = "export effect Log { fn first() -> () }\n\
                         export fn useFirst() -> () with Log {\n  first()\n}\n";
const SECOND_LOG: &str = "export effect Log { fn second() -> () }\n\
                          export fn useSecond() -> () with Log {\n  second()\n}\n";

#[test]
fn same_named_effects_are_told_apart_in_a_missing_row() {
  let source = "import * as a from './a.tg'\n\
                import * as b from './b.tg'\n\
                import { Log } from './a.tg'\n\
                export fn f() -> () with Log {\n  a.useFirst()\n  b.useSecond()\n}\n";
  let found = origins(&[("a.tg", FIRST_LOG), ("b.tg", SECOND_LOG)], source);
  let missing = found
    .iter()
    .find(|diagnostic| diagnostic[0] == "togi/missing-effects")
    .expect("missing effects");
  assert_eq!(missing[1 ..], [
    "m.tg `b.useSecond()` `Log` originates here: uses `b.useSecond`, whose `with` row declares it"
  ]);
}

#[test]
fn same_named_effects_have_their_own_unhandled_chains() {
  let source = "import * as a from './a.tg'\n\
                import * as b from './b.tg'\n\
                b.useSecond()\n";
  let second = "m.tg `b.useSecond()` `Log` originates here: uses `b.useSecond`, whose `with` row \
                declares it";
  let first = "m.tg `a.useFirst()` `Log` originates here: uses `a.useFirst`, whose `with` row \
               declares it";
  let modules = [("a.tg", FIRST_LOG), ("b.tg", SECOND_LOG)];
  assert_eq!(origins(&modules, source), [vec![
    "togi/unhandled-effect",
    second
  ]]);
  // Both effects in one top-level item.
  let both = "import * as a from './a.tg'\n\
              import * as b from './b.tg'\n\
              let _ = {\n  a: a.useFirst(),\n  b: b.useSecond(),\n}\n";
  let found: Vec<Vec<String>> = origins(&modules, both)
    .into_iter()
    .filter(|diagnostic| diagnostic[0] == "togi/unhandled-effect")
    .collect();
  assert_eq!(found.len(), 2, "{found:#?}");
  let mut steps: Vec<&str> = found
    .iter()
    .map(|diagnostic| {
      assert_eq!(diagnostic.len(), 2, "{diagnostic:?}");
      diagnostic[1].as_str()
    })
    .collect();
  steps.sort_unstable();
  assert_eq!(steps, [first, second]);
}

#[test]
fn a_missing_effect_parameter_is_explained() {
  let source = "export fn run<e>(cb: fn() -> () with e) -> () with Js {\n  \
                console.log(1)\n  cb()\n}\n";
  assert_eq!(origins(&[], source), [vec![
    "togi/missing-effects",
    "m.tg `cb()` `e` originates here: effect parameter through `cb`",
  ]]);
}

#[test]
fn a_test_function_is_explained() {
  let source = "#[test]\nfn logs() {\n  console.log(1)\n}\n";
  assert_eq!(origins(&[], source), [vec![
    "togi/missing-effects",
    "m.tg `console.log(1)` `Js` originates here: extern call `console.log`",
  ]]);
}

#[test]
fn a_one_step_chain_on_the_primary_span_is_left_out_only_for_an_operation() {
  let operation = "effect Log { fn log(message: String) -> () }\nlog('a')\n";
  assert_eq!(origins(&[], operation), [vec!["togi/unhandled-effect"]]);
  let declared = "effect Log { fn log(message: String) -> () }\n\
                  fn noisy() -> () with Log {\n  log('a')\n}\n\
                  noisy()\n";
  assert_eq!(origins(&[], declared), [vec![
    "togi/unhandled-effect",
    "m.tg `noisy()` `Log` originates here: uses `noisy`, whose `with` row declares it",
  ]]);
  // A missing row is reported at the name of the function.
  let elsewhere = "effect Log { fn log(message: String) -> () }\n\
                   export fn f() -> () {\n  log('a')\n}\n";
  assert_eq!(origins(&[], elsewhere), [vec![
    "togi/missing-effects",
    "m.tg `log('a')` `Log` originates here: performs operation `Log::log`",
  ]]);
}

#[test]
fn other_diagnostics_get_no_related_locations() {
  let source = "fn f() -> Int {\n  console.log(1)\n  'a'\n}\n";
  assert_eq!(origins(&[], source), [vec!["togi/type-mismatch"]]);
}

#[test]
fn a_coerced_javascript_value_ends_the_chain() {
  let source = "fn run(cb: fn(String) -> ()) {\n  cb('a')\n}\n\
                export fn direct() -> () {\n  run(console.log)\n}\n\
                fn helper() {\n  run(console.warn)\n}\n\
                export fn through() -> () {\n  helper()\n}\n";
  assert_eq!(origins(&[], source), [
    vec![
      "togi/missing-effects",
      "m.tg `console.log` `Js` originates here: extern call `console.log`",
    ],
    vec![
      "togi/missing-effects",
      "m.tg `helper()` `Js` propagates here: calls `helper`",
      "m.tg `console.warn` `Js` originates here: extern call `console.warn`",
    ],
  ]);
}

#[test]
fn a_coerced_package_function_ends_the_chain() {
  let root = std::env::temp_dir().join(format!("togi-origins-{}", std::process::id()));
  let package = root.join("node_modules/dep-togi");
  std::fs::create_dir_all(package.join("dist")).expect("package directory");
  std::fs::write(
    package.join("package.json"),
    r#"{"name": "dep-togi", "exports": {".": {"types": "./dist/index.d.ts"}}}"#,
  )
  .expect("package.json");
  std::fs::write(
    package.join("dist/index.d.ts"),
    "/** @togi-interface 1 */\n\
     /** @togi fn shout(message: String) -> () with Js */\n\
     export declare function shout(message: string): void;\n",
  )
  .expect("index.d.ts");
  let source = "import * as pkg from 'dep-togi'\n\
                fn run(cb: fn(String) -> ()) {\n  cb('a')\n}\n\
                export fn f() -> () {\n  run(pkg.shout)\n}\n";
  let found = origins_in(&root.to_string_lossy(), "m.tg", &[], source);
  let _ = std::fs::remove_dir_all(&root);
  assert_eq!(found, [vec![
    "togi/missing-effects",
    "m.tg `pkg.shout` `Js` originates here: uses `@togi` package function `pkg.shout`",
  ]]);
}

#[test]
fn a_component_chain_follows_only_the_attribute_that_is_invoked() {
  let source = "fn Run<e>(props: { action: fn() -> () with e, other: fn() -> () with Js }) -> Jsx with e {\n  props.action()\n  <span />\n}\n\
                fn noisy() {\n  console.log(1)\n}\n\
                fn logger() {\n  console.log(2)\n}\n\
                export fn App() -> Jsx = <Run action={noisy} other={logger} />\n";
  assert_eq!(origins_in("", "m.tgx", &[], source), [vec![
    "togi/missing-effects",
    "m.tgx `<Run action={noisy} other={logger} />` `Js` propagates here: runs function value `noisy`",
    "m.tgx `console.log(1)` `Js` originates here: extern call `console.log`",
  ]]);
}

#[test]
fn two_missing_effects_of_one_name_each_have_a_chain() {
  let source = "import * as a from './a.tg'\n\
                import * as b from './b.tg'\n\
                export fn f() -> () {\n  b.useSecond()\n  a.useFirst()\n}\n";
  // No row can name both effects, which is its own diagnostic.
  assert_eq!(
    origins(&[("a.tg", FIRST_LOG), ("b.tg", SECOND_LOG)], source),
    [
      vec![
        "togi/missing-effects",
        "m.tg `a.useFirst()` `Log` originates here: uses `a.useFirst`, whose `with` row declares \
         it",
        "m.tg `b.useSecond()` `Log` originates here: uses `b.useSecond`, whose `with` row declares \
         it",
      ],
      vec!["togi/effect-name-clash"],
    ]
  );
}

#[test]
fn two_type_arguments_of_one_effect_each_carry_a_chain() {
  let source = "effect State<S> { fn set(s: S) -> () }\n\
                fn ints() -> () with State<Int> {\n  set(1)\n}\n\
                fn strings() -> () with State<String> {\n  set('a')\n}\n\
                let _ = {\n  a: ints(),\n  b: strings(),\n}\n";
  let found = origins(&[], source);
  assert_eq!(found.len(), 2, "{found:#?}");
  for diagnostic in &found {
    assert_eq!(diagnostic.len(), 2, "{found:#?}");
    assert_eq!(diagnostic[0], "togi/unhandled-effect");
    assert!(
      diagnostic[1].contains("`State` originates here"),
      "{found:#?}"
    );
  }
}

#[test]
fn an_unhandled_effect_is_followed_through_another_file() {
  let library = "export effect Log { fn log(message: String) -> () }\n\
                 fn deep() {\n  log('a')\n}\n\
                 fn mid() {\n  deep()\n}\n\
                 export { mid }\n";
  for statement in ["mid()", "export default mid()"] {
    let source = format!("import {{ mid }} from './lib.tg'\n{statement}\n");
    assert_eq!(
      origins(&[("lib.tg", library)], &source),
      [vec![
        "togi/unhandled-effect",
        "m.tg `mid()` `Log` propagates here: calls `mid`",
        "lib.tg `deep()` `Log` propagates here: calls `deep`",
        "lib.tg `log('a')` `Log` originates here: performs operation `Log::log`",
      ]],
      "{statement}"
    );
  }
}

#[test]
fn a_chain_does_not_go_through_the_handle_that_catches_it() {
  let effects = "effect Log { fn log(message: String) -> () }\n\
                 fn a() {\n  log('a')\n}\n\
                 fn b() {\n  log('b')\n}\n";
  let chain = [
    "m.tg `b()` `Log` propagates here: calls `b`",
    "m.tg `log('b')` `Log` originates here: performs operation `Log::log`",
  ];
  for (code, rest) in [
    (
      "togi/missing-effects",
      "export fn f() -> () {\n  handle a() {\n    log(message) => (),\n  }\n  b()\n}\n",
    ),
    (
      "togi/unhandled-effect",
      "let _ = {\n  x: handle a() {\n    log(message) => (),\n  },\n  y: b(),\n}\n",
    ),
  ] {
    assert_eq!(origins(&[], &format!("{effects}{rest}")), [vec![
      code, chain[0], chain[1]
    ]]);
  }
}

#[test]
fn a_recursive_function_has_no_repeated_step() {
  let own = "export fn f(n: Int) -> () {\n  f(n - 1)\n  console.log(n)\n}\n";
  assert_eq!(origins(&[], own), [vec![
    "togi/missing-effects",
    "m.tg `console.log(n)` `Js` originates here: extern call `console.log`",
  ]]);
  let mutual = "export fn even(n: Int) -> () {\n  odd(n - 1)\n}\n\
                export fn odd(n: Int) -> () {\n  even(n - 1)\n  console.log(n)\n}\n";
  assert_eq!(origins(&[], mutual), [
    vec![
      "togi/missing-effects",
      "m.tg `odd(n - 1)` `Js` propagates here: calls `odd`",
      "m.tg `console.log(n)` `Js` originates here: extern call `console.log`",
    ],
    vec![
      "togi/missing-effects",
      "m.tg `console.log(n)` `Js` originates here: extern call `console.log`",
    ],
  ]);
}

#[test]
fn a_body_with_other_errors_still_has_its_chain() {
  let source =
    "export fn f() -> Int {\n  let x: Int = 'a'\n  nothing()\n  console.log(1)\n  1\n}\n";
  assert_eq!(origins(&[], source), [
    vec![
      "togi/missing-effects",
      "m.tg `console.log(1)` `Js` originates here: extern call `console.log`",
    ],
    vec!["togi/type-mismatch"],
    vec!["togi/unresolved-name"],
  ]);
}
