use std::path::PathBuf;

use togi_syntax::FileKind;

use super::{
  ARCHITECTURE_CODE,
  ArchitectureRule,
  INVALID_ALLOW_CODE,
  LintConfig,
  NAMING_CODE,
  PEDANTIC_COPY_CODE,
  PLACEHOLDER_REASON_CODE,
  Severity,
  UNNECESSARY_MUT_CODE,
  UNUSED_BINDING_CODE,
  UNUSED_IMPORT_CODE,
  architecture_rules_from_package_json,
  decode_string_token,
  lint_file,
  name,
};

pub fn lint(source: &str, path: &str) -> Vec<super::LintDiagnostic> {
  lint_with(source, path, LintConfig::default())
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "test helper; call sites pass owned configs"
)]
pub fn lint_with(source: &str, path: &str, config: LintConfig) -> Vec<super::LintDiagnostic> {
  let db = togi_db::Database::default();
  let is_tgx = std::path::Path::new(path)
    .extension()
    .is_some_and(|ext| ext.eq_ignore_ascii_case("tgx"));
  let kind = if is_tgx { FileKind::Tgx } else { FileKind::Tg };
  let file = togi_db::SourceFile::new(&db, path.to_owned(), source.to_owned(), kind);
  let package = togi_db::Package::new(&db, String::new(), vec![file]);
  lint_file(&db, package, file, &config)
}

pub fn codes(diagnostics: &[super::LintDiagnostic]) -> Vec<&str> {
  diagnostics.iter().map(|d| d.code.as_str()).collect()
}

fn domain_rule() -> ArchitectureRule {
  ArchitectureRule::new(
    "src/domain/**",
    vec!["react".to_owned(), "src/ui/**".to_owned()],
    vec!["Js".to_owned(), "Async".to_owned()],
  )
}

#[test]
fn name_is_stable() {
  assert_eq!(name(), "sumu_lint");
}

#[test]
fn clean_code_has_no_diagnostics() {
  let source = "fn doubleValue(x: Int) -> Int = x * 2\n\
                fn useIt() {\n  let total = doubleValue(2)\n  total\n}\n";
  assert!(
    lint(source, "main.tg").is_empty(),
    "{:?}",
    lint(source, "main.tg")
  );
}

#[test]
fn naming_flags_snake_case_function_and_pascal_local() {
  let source = "fn bad_name(Bad_Param, okParam) {\n  let MyValue = okParam\n  MyValue\n}\n";
  let diags = lint(source, "main.tg");
  assert!(
    codes(&diags).iter().all(|code| *code == NAMING_CODE),
    "{diags:?}"
  );
  assert_eq!(diags.len(), 3, "{diags:?}");
  assert!(diags[0].message.contains("`bad_name`"), "{diags:?}");
  assert!(
    diags[0]
      .hint
      .as_deref()
      .is_some_and(|h| h.contains("badName")),
    "{diags:?}"
  );
}

#[test]
fn naming_flags_camel_types_and_variants() {
  let source = "struct user_profile { name: String }\n\
                enum shape { circle, Empty }\n\
                type user_id = Int\n\
                effect logger { fn log(message: String) }\n";
  let diags = lint(source, "main.tg");
  assert_eq!(diags.len(), 5, "{diags:?}");
  assert!(diags.iter().all(|d| d.code == NAMING_CODE), "{diags:?}");
}

#[test]
fn naming_ignores_underscore_prefixed_and_self() {
  let source =
    "fn _helper(_unused_param) {\n  let _discarded = 1\n  let _ = 2\n  _unused_param\n}\n";
  let diags = lint(source, "main.tg");
  assert!(diags.iter().all(|d| d.code != NAMING_CODE), "{diags:?}");
}

#[test]
fn naming_accepts_pascal_component_and_rejects_snake_tag() {
  let good = "fn Card() = <div />\nfn page() = <Card />\n";
  assert!(
    lint(good, "page.tgx").is_empty(),
    "{:?}",
    lint(good, "page.tgx")
  );
  let bad = "fn page() = <my_card />\nfn other() = <My_card />\n";
  let diags = lint(bad, "page.tgx");
  assert_eq!(
    diags
      .iter()
      .filter(|d| d.message.contains("My_card"))
      .count(),
    1,
    "{diags:?}"
  );
}

#[test]
fn unused_binding_warns_and_underscore_is_silent() {
  let source =
    "fn f() {\n  let unusedValue = 1\n  let _alsoUnused = 2\n  let usedValue = 3\n  usedValue\n}\n";
  let diags = lint(source, "main.tg");
  assert_eq!(codes(&diags), vec![UNUSED_BINDING_CODE], "{diags:?}");
  assert!(diags[0].message.contains("unusedValue"), "{diags:?}");
  assert_eq!(diags[0].severity, Severity::Warning);
}

#[test]
fn unused_import_warns_for_value_type_and_namespace() {
  let source = "import { clamp, usedHelper } from './math.tg'\n\
                import DefaultThing from './thing.tg'\n\
                import * as NS from './ns.tg'\n\
                import { MyType } from './types.tg'\n\
                fn f(x: MyType) = usedHelper(x)\n";
  let diags = lint(source, "main.tg");
  let names: Vec<String> = diags
    .iter()
    .filter(|d| d.code == UNUSED_IMPORT_CODE)
    .map(|d| d.message.clone())
    .collect();
  assert_eq!(names.len(), 3, "{diags:?}");
  assert!(names.iter().any(|m| m.contains("clamp")), "{names:?}");
  assert!(
    names.iter().any(|m| m.contains("DefaultThing")),
    "{names:?}"
  );
  assert!(names.iter().any(|m| m.contains("NS")), "{names:?}");
  assert!(!names.iter().any(|m| m.contains("MyType")), "{names:?}");
  assert!(!names.iter().any(|m| m.contains("usedHelper")), "{names:?}");
}

#[test]
fn unused_import_not_flagged_for_enum_used_only_in_variant_pattern() {
  let source = "import { Entry, StoreError, unusedHelper } from './store.tg'\n\
                fn route(result) {\n  match result {\n    Ok(entry) => entry,\n    Err(StoreError::InvalidInput(msg)) => msg,\n    Err(StoreError::NotFound(msg)) => msg,\n    StoreError::InvalidInput(msg) | StoreError::NotFound(msg) => msg,\n    _ => 'other',\n  }\n}\n";
  let diags = lint(source, "main.tg");
  let names: Vec<String> = diags
    .iter()
    .filter(|d| d.code == UNUSED_IMPORT_CODE)
    .map(|d| d.message.clone())
    .collect();
  assert!(
    !names.iter().any(|m| m.contains("StoreError")),
    "{names:?} {diags:?}"
  );
  assert!(names.iter().any(|m| m.contains("Entry")), "{names:?}");
  assert!(
    names.iter().any(|m| m.contains("unusedHelper")),
    "{names:?}"
  );
}

#[test]
fn unused_import_shadowed_by_parameter_is_still_unused() {
  // The `helper` references read the parameter, not the import.
  let source = "import { helper } from './helper.tg'\n\
                fn f(helper: Int) -> Int = helper + 1\n";
  let diags = lint(source, "main.tg");
  assert_eq!(
    diags
      .iter()
      .filter(|d| d.code == UNUSED_IMPORT_CODE && d.message.contains("helper"))
      .count(),
    1,
    "{diags:?}"
  );
}

#[test]
fn unused_binding_shadowed_by_later_let_is_flagged() {
  // `let value = 1` is never read: the only later reference reads
  // the shadowing `let value = 2`.
  let source = "fn f() -> Int {\n  let value = 1\n  let value = 2\n  value\n}\n";
  let diags = lint(source, "main.tg");
  let unused: Vec<_> = diags
    .iter()
    .filter(|d| d.code == UNUSED_BINDING_CODE)
    .collect();
  assert_eq!(unused.len(), 1, "{diags:?}");
  assert!(unused[0].message.contains("value"), "{diags:?}");

  // Read before the shadow, the first binding does count as used.
  let source =
    "fn f() -> Int {\n  let value = 1\n  let total = value\n  let value = 2\n  value + total\n}\n";
  let diags = lint(source, "main.tg");
  assert!(
    !diags.iter().any(|d| d.code == UNUSED_BINDING_CODE),
    "{diags:?}"
  );
}

#[test]
fn unused_pascal_case_let_binding_warns_like_lowercase() {
  let unused = "fn f() -> Int {\n  let Value = 1\n  2\n}\n";
  let diags = lint(unused, "main.tg");
  assert_eq!(
    diags
      .iter()
      .filter(|d| d.code == UNUSED_BINDING_CODE && d.message.contains("Value"))
      .count(),
    1,
    "{diags:?}"
  );

  let used = "fn f() -> Int {\n  let Value = 1\n  Value\n}\n";
  let diags = lint(used, "main.tg");
  assert!(
    !diags.iter().any(|d| d.code == UNUSED_BINDING_CODE),
    "{diags:?}"
  );
}

#[test]
fn used_import_via_jsx_component_is_not_flagged() {
  let source = "import { Card } from './card.tgx'\nfn page() = <Card />\n";
  assert!(
    lint(source, "page.tgx").is_empty(),
    "{:?}",
    lint(source, "page.tgx")
  );
}

#[test]
fn unnecessary_mut_warns_only_when_never_reassigned() {
  let source =
    "fn f() {\n  let mut total = 0\n  let mut count = 1\n  count = count + total\n  count\n}\n";
  let diags = lint(source, "main.tg");
  assert_eq!(codes(&diags), vec![UNNECESSARY_MUT_CODE], "{diags:?}");
  assert!(diags[0].message.contains("`total`"), "{diags:?}");
  assert!(
    diags[0]
      .hint
      .as_deref()
      .is_some_and(|h| h.contains("remove `mut`")),
    "{diags:?}"
  );
}

#[test]
fn unnecessary_mut_not_warned_for_mutating_method_calls() {
  // ADR-0006/0024 requires `let mut` for `arr.push(...)`, so a mutating
  // method call is a legitimate mutation and must not warn.
  let source = "fn f() -> Int {\n  let mut arr = []\n  arr.push(1)\n  arr.length\n}\n";
  let diags = lint(source, "main.tg");
  assert!(
    !diags.iter().any(|d| d.code == UNNECESSARY_MUT_CODE),
    "{diags:?}"
  );
}

#[test]
fn unnecessary_mut_not_warned_for_writes_along_a_path() {
  // ADR-0006: a field write, an index write and a mutating call on a
  // path all need `mut` at the root.
  for write in ["c.n = 1", "c.n += 1", "c[0] = 1", "c.items[0].push(1)"] {
    let source = format!("fn f(d: D) -> D {{\n  let mut c = d\n  {write}\n  c\n}}\n");
    let diags = lint(&source, "main.tg");
    assert!(
      !diags.iter().any(|d| d.code == UNNECESSARY_MUT_CODE),
      "{write}: {diags:?}"
    );
  }
  // A path ends at a call, so this writes nothing of `c`.
  let source = "fn f(d: D) -> D {\n  let mut c = d\n  c.get().push(1)\n  c\n}\n";
  let diags = lint(source, "main.tg");
  assert_eq!(codes(&diags), vec![UNNECESSARY_MUT_CODE], "{diags:?}");
}

#[test]
fn unnecessary_mut_warns_when_binding_neither_reassigned_nor_mutated() {
  let source = "fn f() -> Int {\n  let mut x = 1\n  x + 2\n}\n";
  let diags = lint(source, "main.tg");
  assert_eq!(codes(&diags), vec![UNNECESSARY_MUT_CODE], "{diags:?}");
}

#[test]
fn allow_with_reason_suppresses_warning_rule() {
  let source = "#[allow(sumu/naming, reason: 'legacy JS API')]\n\
                fn bad_name() = 1\n";
  assert!(
    lint(source, "main.tg").is_empty(),
    "{:?}",
    lint(source, "main.tg")
  );
}

#[test]
fn allow_without_reason_does_not_suppress_and_says_so() {
  let source = "#[allow(sumu/naming)]\nfn bad_name() = 1\n";
  let diags = lint(source, "main.tg");
  assert_eq!(codes(&diags), vec![NAMING_CODE], "{diags:?}");
  assert!(
    diags[0]
      .hint
      .as_deref()
      .is_some_and(|h| h.contains("reason:")),
    "{diags:?}"
  );
}

#[test]
fn allow_with_empty_reason_does_not_suppress() {
  let source = "#[allow(naming, reason: '')]\nfn bad_name() = 1\n";
  assert_eq!(codes(&lint(source, "main.tg")), vec![NAMING_CODE]);
}

#[test]
fn bare_allow_names_no_code_and_suppresses_nothing() {
  for source in [
    "#[allow(reason: 'because')]\nfn bad_name() = 1\n",
    "#[allow()]\nfn bad_name() = 1\n",
  ] {
    let diags = lint(source, "main.tg");
    assert_eq!(
      diags
        .iter()
        .filter(|d| d.code == INVALID_ALLOW_CODE)
        .count(),
      1,
      "{source:?}: {diags:?}"
    );
    assert_eq!(
      diags.iter().filter(|d| d.code == NAMING_CODE).count(),
      1,
      "{source:?}: {diags:?}"
    );
  }
  // Explicit `all` is the way to suppress everything.
  let explicit_all = "#[allow(all, reason: 'because')]\nfn bad_name() = 1\n";
  assert!(lint(explicit_all, "main.tg").is_empty(), "{explicit_all:?}");
}

#[test]
fn placeholder_reason_reported_once_for_multi_code_allow() {
  let source = "#[allow(sumu/naming, sumu/unused-binding, reason: 'TODO')]\n\
                fn bad_name() {\n  let unusedValue = 1\n  2\n}\n";
  let diags = lint(source, "main.tg");
  assert_eq!(
    diags
      .iter()
      .filter(|d| d.code == PLACEHOLDER_REASON_CODE)
      .count(),
    1,
    "{diags:?}"
  );
  // The placeholder still does not suppress the named rules.
  assert_eq!(
    diags.iter().filter(|d| d.code == NAMING_CODE).count(),
    1,
    "{diags:?}"
  );
  assert_eq!(
    diags
      .iter()
      .filter(|d| d.code == UNUSED_BINDING_CODE)
      .count(),
    1,
    "{diags:?}"
  );
}

#[test]
fn architecture_denies_imports_and_effects_as_errors() {
  let source = "import React from 'react'\n\
                import { Panel } from '../ui/panel.tg'\n\
                fn fetchData() -> String with Async + Js = [React, Panel]\n";
  let config = LintConfig {
    architecture_rules: vec![domain_rule()],
    ast_grep_rules: Vec::new(),
  };
  let diags = lint_with(source, "src/domain/main.tg", config);
  assert_eq!(diags.len(), 4, "{diags:?}");
  assert!(
    diags.iter().all(|d| d.code == ARCHITECTURE_CODE),
    "{diags:?}"
  );
  assert!(
    diags.iter().all(|d| d.severity == Severity::Error),
    "{diags:?}"
  );
}

#[test]
fn architecture_ignores_files_outside_the_glob() {
  let source = "import React from 'react'\nfn fetchData() = React\n";
  let config = LintConfig {
    architecture_rules: vec![domain_rule()],
    ast_grep_rules: Vec::new(),
  };
  assert_eq!(lint_with(source, "src/ui/main.tg", config), Vec::new());
}

#[test]
fn architecture_suppression_needs_a_reason() {
  let with_reason = "#[allow(sumu/architecture, reason: 'brief exception')]\n\
                     fn fetchData() -> String with Js = 'x'\n";
  let config = LintConfig {
    architecture_rules: vec![domain_rule()],
    ast_grep_rules: Vec::new(),
  };
  assert!(
    lint_with(with_reason, "src/domain/main.tg", config).is_empty(),
    "{:?}",
    lint_with(with_reason, "src/domain/main.tg", LintConfig {
      architecture_rules: vec![domain_rule()],
      ast_grep_rules: Vec::new(),
    })
  );

  let without = "#[allow(sumu/architecture)]\nfn fetchData() -> String with Js = 'x'\n";
  let config = LintConfig {
    architecture_rules: vec![domain_rule()],
    ast_grep_rules: Vec::new(),
  };
  let diags = lint_with(without, "src/domain/main.tg", config);
  assert_eq!(codes(&diags), vec![ARCHITECTURE_CODE], "{diags:?}");
}

fn fixture_rule() -> ArchitectureRule {
  ArchitectureRule::new("src/domain/**", vec!["../ui/**".to_owned()], vec![
    "Js".to_owned(),
    "Async".to_owned(),
  ])
}

fn arch_diags(source: &str, path: &str) -> Vec<super::LintDiagnostic> {
  lint_with(source, path, LintConfig {
    architecture_rules: vec![fixture_rule()],
    ast_grep_rules: Vec::new(),
  })
  .into_iter()
  .filter(|d| d.code == ARCHITECTURE_CODE)
  .collect()
}

#[test]
fn architecture_flags_reexport_and_inferred_js_in_clean_shape() {
  // #77 clean.tg: a re-export edge plus a Js call with no written row.
  let source = "export { widget } from '../ui/x.tg'\n\
                fn log(x: Int) {\n  console.log(x)\n}\nlog(1)\n";
  let diags = arch_diags(source, "src/domain/clean.tg");
  assert!(
    diags.iter().any(|d| d.message.contains("../ui/x.tg")),
    "re-export of denied module must be named: {diags:?}"
  );
  assert!(
    diags
      .iter()
      .any(|d| d.message.contains("Js") && d.message.contains("log")),
    "inferred Js in `log` must be named: {diags:?}"
  );
}

#[test]
fn architecture_flags_every_price_edge_and_alias_use() {
  // #77 price.tg shapes: export-from, export *, namespace import,
  // `./` inside the specifier, a `../../src/…` detour, and a local
  // effect alias used in a written row.
  let source = "effect App = Js\n\
                fn viaAlias(x: Int) -> Int with App {\n  console.log(x)\n  x\n}\n\
                export { widget } from '../ui/x.tg'\n\
                export * from '../ui/x.tg'\n\
                import * as ui from '../ui/x.tg'\n\
                import { widget as w2 } from '../ui/./x.tg'\n\
                import { widget as w3 } from '../../src/ui/x.tg'\n\
                export fn total(x: Int) -> Int {\n  x + ui.widget() + w2() + w3()\n}\n";
  let diags = arch_diags(source, "src/domain/price.tg");
  for specifier in ["../ui/x.tg", "../ui/./x.tg", "../../src/ui/x.tg"] {
    assert!(
      diags.iter().any(|d| d.message.contains(specifier)),
      "denied specifier {specifier} must be named: {diags:?}"
    );
  }
  let specifier_diags = diags
    .iter()
    .filter(|d| d.message.contains("x.tg") && d.message.contains("denyImports"))
    .count();
  assert!(
    specifier_diags >= 5,
    "all five module edges must be named, got {specifier_diags}: {diags:?}"
  );
  assert!(
    diags
      .iter()
      .any(|d| d.message.contains("via") || d.message.contains("`Js`")),
    "alias-expanded Js must be named: {diags:?}"
  );
  assert!(
    diags.len() >= 7,
    "expected specifier plus effect findings, got: {diags:?}"
  );
}

#[test]
fn architecture_flags_deep_import_and_imported_effect_alias() {
  // #77 deep.tg: `../../` specifiers and an imported effect alias
  // whose row expands to denied natives.
  let db = togi_db::Database::default();
  let effects = togi_db::SourceFile::new(
    &db,
    "src/shared/effects.tg".to_owned(),
    "export effect App = Js + Async\n".to_owned(),
    FileKind::Tg,
  );
  let widget = togi_db::SourceFile::new(
    &db,
    "src/ui/x.tg".to_owned(),
    "export fn widget() -> Int = 1\n".to_owned(),
    FileKind::Tg,
  );
  let deep_source = "import { widget } from '../../ui/x.tg'\n\
                     import { App } from '../../shared/effects.tg'\n\
                     export fn total(x: Int) -> Int with App {\n  console.log(x)\n  x + widget()\n}\n";
  let deep = togi_db::SourceFile::new(
    &db,
    "src/domain/sub/deep.tg".to_owned(),
    deep_source.to_owned(),
    FileKind::Tg,
  );
  let package = togi_db::Package::new(&db, String::new(), vec![effects, widget, deep]);
  let diags: Vec<_> = lint_file(&db, package, deep, &LintConfig {
    architecture_rules: vec![fixture_rule()],
    ast_grep_rules: Vec::new(),
  })
  .into_iter()
  .filter(|d| d.code == ARCHITECTURE_CODE)
  .collect();
  assert!(
    diags.iter().any(|d| d.message.contains("../../ui/x.tg")),
    "deep denied import must be named: {diags:?}"
  );
  assert!(
    diags.iter().any(|d| d.message.contains("Js")),
    "imported alias must expand to Js: {diags:?}"
  );
  assert!(
    diags.iter().any(|d| d.message.contains("Async")),
    "imported alias must expand to Async: {diags:?}"
  );
}

#[test]
fn architecture_legit_config_stays_green() {
  let pure = "fn doubleValue(x: Int) -> Int = x * 2\n\
              export fn useIt() -> Int {\n  let n = doubleValue(2)\n  n\n}\n";
  assert!(
    arch_diags(pure, "src/domain/pure.tg").is_empty(),
    "pure file under a legit rule must stay clean"
  );
  // A resolved import outside the deny pattern, called from a pure
  // function, stays clean (multi-file: the callee resolves).
  let db = togi_db::Database::default();
  let helper = togi_db::SourceFile::new(
    &db,
    "src/shared/helper.tg".to_owned(),
    "export fn helper(x: Int) -> Int = x + 1\n".to_owned(),
    FileKind::Tg,
  );
  let shared = togi_db::SourceFile::new(
    &db,
    "src/domain/main.tg".to_owned(),
    "import { helper } from '../shared/helper.tg'\n\
     export fn main(x: Int) -> Int = helper(x)\n"
      .to_owned(),
    FileKind::Tg,
  );
  let package = togi_db::Package::new(&db, String::new(), vec![helper, shared]);
  let shared_diags: Vec<_> = lint_file(&db, package, shared, &LintConfig {
    architecture_rules: vec![fixture_rule()],
    ast_grep_rules: Vec::new(),
  })
  .into_iter()
  .filter(|d| d.code == ARCHITECTURE_CODE)
  .collect();
  assert!(
    shared_diags.is_empty(),
    "import outside the deny pattern must stay clean: {shared_diags:?}"
  );
}

fn lint_on_disk_package_json(
  package_json: &str,
  source: &str,
  tag: &str,
) -> Vec<super::LintDiagnostic> {
  let dir: PathBuf =
    std::env::temp_dir().join(format!("sumu-lint-archcfg-{tag}-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(dir.join("src/domain")).expect("create domain dir");
  std::fs::write(dir.join("package.json"), package_json).expect("write package.json");
  let db = togi_db::Database::default();
  let file = togi_db::SourceFile::new(
    &db,
    "src/domain/main.tg".to_owned(),
    source.to_owned(),
    FileKind::Tg,
  );
  let package = togi_db::Package::new(&db, dir.to_string_lossy().into_owned(), vec![file]);
  let diags = lint_file(&db, package, file, &LintConfig::default());
  let _ = std::fs::remove_dir_all(&dir);
  diags
}

#[test]
fn architecture_invalid_package_json_is_diagnosed_not_silent() {
  let source = "import React from 'react'\nfn f() = React\n";
  for (tag, text) in [
    ("badjson", "{ not json"),
    (
      "badglob",
      r#"{"togi":{"rules":[{"files":"[unclosed","denyImports":["react"],"denyEffects":["Js"]}]}}"#,
    ),
    (
      "badglobdeny",
      r#"{"togi":{"rules":[{"files":"src/domain/**","denyImports":["[unclosed"],"denyEffects":[]}]}}"#,
    ),
    (
      "nofiles",
      r#"{"togi":{"rules":[{"denyImports":["react"]}]}}"#,
    ),
    (
      "badtype",
      r#"{"togi":{"rules":[{"files":"src/domain/**","denyImports":7}]}}"#,
    ),
  ] {
    let diags = lint_on_disk_package_json(text, source, tag);
    assert!(
      diags.iter().any(|d| {
        d.code == ARCHITECTURE_CODE
          && d.severity == Severity::Error
          && d.message.contains("package.json")
      }),
      "config case {tag} must produce a named architecture error: {diags:?}"
    );
  }
}

#[test]
fn architecture_package_json_without_rules_is_clean() {
  // A package.json with no architecture rules section (an ordinary
  // npm manifest, other `togi` config, an npm `files` list) must not
  // be read as a rule missing its `files` glob.
  let source = "fn f(x: Int) -> Int = x + 1\n";
  for (tag, text) in [
    (
      "minimal",
      r#"{"name":"eval-lab-2","version":"0.1.0","type":"module"}"#,
    ),
    ("togi-other", r#"{"name":"x","togi":{"lint":{"rules":[]}}}"#),
    ("npm-files", r#"{"name":"x","files":["dist"]}"#),
  ] {
    let diags = lint_on_disk_package_json(text, source, tag);
    assert!(
      diags.iter().all(|d| d.code != ARCHITECTURE_CODE),
      "config case {tag} has no rules section and must stay clean: {diags:?}"
    );
  }
}

#[test]
fn architecture_bom_package_json_rules_are_honoured() {
  // A BOM-prefixed package.json is read (its rules enforced), not
  // silently dropped.
  let text = "\u{feff}{\"togi\":{\"rules\":[{\"files\":\"src/domain/**\",\
              \"denyImports\":[\"react\"],\"denyEffects\":[\"Js\"]}]}}";
  let source = "import React from 'react'\nfn f() -> Int with Js = React\n";
  let diags = lint_on_disk_package_json(text, source, "bom");
  assert!(
    diags
      .iter()
      .any(|d| d.code == ARCHITECTURE_CODE && d.message.contains("react")),
    "BOM config rules must be enforced: {diags:?}"
  );
}

#[test]
fn architecture_valid_package_json_without_violations_stays_green() {
  let text = r#"{"togi":{"rules":[{"files":"src/domain/**","denyImports":["react"],"denyEffects":["Js"]}]}}"#;
  let source = "fn f(x: Int) -> Int = x + 1\n";
  let diags = lint_on_disk_package_json(text, source, "green");
  assert!(
    diags.iter().all(|d| d.code != ARCHITECTURE_CODE),
    "valid config with no violations must stay clean: {diags:?}"
  );
}

#[test]
fn package_json_rules_parse_list_and_object_forms() {
  let list = r#"{"name":"x","togi":{"rules":[{"files":"src/domain/**","denyImports":["react","src/ui/**"],"denyEffects":["Js","Async"]}]}}"#;
  let rules = architecture_rules_from_package_json(list);
  assert_eq!(rules, vec![domain_rule()]);

  let object =
    r#"{"togi":{"rules":{"files":"src/domain/**","denyImports":["react"],"denyEffects":["Js"]}}}"#;
  let rules = architecture_rules_from_package_json(object);
  assert_eq!(rules.len(), 1, "{rules:?}");
  assert_eq!(rules[0].files, "src/domain/**");
  assert_eq!(rules[0].deny_imports, vec!["react".to_owned()]);

  assert_eq!(
    architecture_rules_from_package_json(r#"{"name":"x"}"#),
    Vec::new()
  );
  assert_eq!(architecture_rules_from_package_json("not json"), Vec::new());
}

#[test]
fn architecture_rules_are_found_from_nearest_package_json_on_disk() {
  let dir: PathBuf = std::env::temp_dir().join(format!("sumu-lint-pkgjson-{}", std::process::id()));
  let domain = dir.join("src/domain");
  std::fs::create_dir_all(&domain).expect("create domain dir");
  std::fs::write(
    dir.join("package.json"),
    r#"{"togi":{"rules":[{"files":"src/domain/**","denyImports":["react"],"denyEffects":[]}]}}"#,
  )
  .expect("write package.json");
  let root_arg = dir.to_string_lossy().into_owned();
  let db = togi_db::Database::default();
  let source = "import React from 'react'\nfn f() = React\n";
  let file = togi_db::SourceFile::new(
    &db,
    "src/domain/main.tg".to_owned(),
    source.to_owned(),
    FileKind::Tg,
  );
  let package = togi_db::Package::new(&db, root_arg, vec![file]);
  let diags = lint_file(&db, package, file, &LintConfig::default());
  let _ = std::fs::remove_dir_all(&dir);
  assert_eq!(codes(&diags), vec![ARCHITECTURE_CODE], "{diags:?}");
}

#[test]
fn decode_string_token_raw_string_keeps_backslashes() {
  assert_eq!(decode_string_token(r"r#'foo\nbar'#"), r"foo\nbar");
  assert_eq!(decode_string_token(r"r'foo\nbar'"), r"foo\nbar");
  assert_eq!(decode_string_token(r"r##'a '# b'##"), "a '# b");
}

#[test]
fn decode_string_token_escaped_backslash_before_n_is_not_a_newline() {
  assert_eq!(decode_string_token(r"'a\\nb'"), r"a\nb");
  assert_eq!(decode_string_token(r"'a\nb'"), "a\nb");
  assert_eq!(decode_string_token(r#""a\\tb""#), r"a\tb");
}

pub fn count_code(diagnostics: &[super::LintDiagnostic], code: &str) -> usize {
  diagnostics.iter().filter(|d| d.code == code).count()
}

#[test]
fn lint_diagnostic_converts_to_the_shared_diagnostic() {
  let range = togi_syntax::TextRange::new(
    togi_syntax::TextSize::from(3),
    togi_syntax::TextSize::from(10),
  );
  let warning = super::LintDiagnostic::new(NAMING_CODE, Severity::Warning, "bad name", range)
    .with_hint("use `badName`");
  let converted = warning.into_diagnostic();
  assert_eq!(converted.code(), NAMING_CODE);
  assert_eq!(converted.message(), "bad name");
  assert_eq!(converted.range(), Some(range));
  assert!(converted.is_warning());
  assert_eq!(converted.hint(), Some("use `badName`"));

  let error = super::LintDiagnostic::new(ARCHITECTURE_CODE, Severity::Error, "denied", range);
  let converted = error.into_diagnostic();
  assert!(!converted.is_warning());
  assert_eq!(converted.hint(), None);
}

fn ast_grep_config(
  code: &str,
  severity: Severity,
  pattern: &str,
  message: &str,
) -> super::AstGrepRuleConfig {
  super::AstGrepRuleConfig {
    code: code.to_owned(),
    severity,
    rule: sumu_migrate::parse_astgrep_rule(&format!(
      "id: test-rule\nmessage: \"{message}\"\nrule:\n  pattern: {pattern}\n"
    ))
    .expect("ast-grep rule parses"),
  }
}

#[test]
fn ast_grep_rule_reports_registered_diagnostics() {
  let config = LintConfig {
    architecture_rules: Vec::new(),
    ast_grep_rules: vec![ast_grep_config(
      "custom/no-panic",
      Severity::Error,
      "panic($MSG)",
      "no panic: $MSG",
    )],
  };
  let diags = lint_with("fn f() {\n  panic('boom')\n}\n", "src/main.tg", config);
  let found: Vec<_> = diags
    .iter()
    .filter(|d| d.code == "custom/no-panic")
    .collect();
  assert_eq!(found.len(), 1, "{diags:?}");
  assert_eq!(found[0].message, "no panic: 'boom'");
  assert_eq!(found[0].severity, Severity::Error);
  assert_eq!(
    &"fn f() {\n  panic('boom')\n}\n"
      [usize::from(found[0].range.start()) .. usize::from(found[0].range.end())],
    "panic('boom')"
  );
}

#[test]
fn ast_grep_rule_suppression_needs_a_reason() {
  let config = || LintConfig {
    architecture_rules: Vec::new(),
    ast_grep_rules: vec![ast_grep_config(
      "custom/no-panic",
      Severity::Warning,
      "panic($MSG)",
      "no panic",
    )],
  };
  let with_reason = "#[allow(custom/no-panic, reason: 'test panic')]\n\
                     fn f() {\n  panic('boom')\n}\n";
  assert!(
    lint_with(with_reason, "src/main.tg", config())
      .iter()
      .all(|d| d.code != "custom/no-panic")
  );
  let without = "#[allow(custom/no-panic)]\nfn f() {\n  panic('boom')\n}\n";
  let diags = lint_with(without, "src/main.tg", config());
  let custom: Vec<_> = diags
    .iter()
    .filter(|d| d.code == "custom/no-panic")
    .collect();
  assert_eq!(custom.len(), 1, "{diags:?}");
  assert_eq!(custom[0].severity, Severity::Warning);
  assert!(custom[0].hint.is_some(), "{diags:?}");
}

#[test]
fn ast_grep_rules_load_from_package_json() {
  let dir = std::env::temp_dir().join(format!("sumu-lint-astgrep-test-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(dir.join("rules")).expect("create rules dir");
  std::fs::write(
    dir.join("rules/no-panic.yaml"),
    "id: no-panic\nmessage: \"no panic\"\nrule:\n  pattern: panic($M)\n",
  )
  .expect("write rule");
  std::fs::write(
    dir.join("rules/old-api.yml"),
    "id: old-api\nmessage: \"old api\"\nrule:\n  pattern: oldApi()\n",
  )
  .expect("write rule");
  let text = "{\"togi\":{\"lint\":{\"rules\":[\
    \"./rules/no-panic.yaml\",\
    {\"file\":\"./rules/old-api.yml\",\"code\":\"custom/deprecated-old\",\"severity\":\"warning\"},\
    \"./rules/missing.yaml\"]}}}";
  let rules = super::ast_grep_rules_from_package_json(text, &dir);
  assert_eq!(rules.len(), 2, "{rules:?}");
  assert_eq!(rules[0].code, "custom/no-panic");
  assert_eq!(rules[0].severity, Severity::Error);
  assert_eq!(rules[1].code, "custom/deprecated-old");
  assert_eq!(rules[1].severity, Severity::Warning);
  let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ast_grep_rule_set_reports_unparseable_rule_file() {
  let dir = std::env::temp_dir().join(format!("sumu-lint-astgrep-bad-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(dir.join("rules")).expect("create rules dir");
  std::fs::write(
    dir.join("rules/bad.yaml"),
    "id: bad\nmessage: \"bad\"\nrule:\n  pattern: \"if (((\"\n",
  )
  .expect("write rule");
  let text = "{\"togi\":{\"lint\":{\"rules\":[\"./rules/bad.yaml\"]}}}";
  let set = super::ast_grep_rule_set_from_package_json(text, &dir);
  assert!(set.rules.is_empty(), "{set:?}");
  assert_eq!(set.errors.len(), 1, "{set:?}");
  assert!(set.errors[0].contains("rules/bad.yaml"), "{set:?}");
  assert!(set.errors[0].contains("does not parse"), "{set:?}");
  let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ast_grep_rule_set_reports_malformed_package_json() {
  let dir = std::env::temp_dir().join(format!(
    "sumu-lint-astgrep-malformed-{}",
    std::process::id()
  ));
  let set = super::ast_grep_rule_set_from_package_json("{not json", &dir);
  assert!(set.rules.is_empty(), "{set:?}");
  assert_eq!(set.errors.len(), 1, "{set:?}");
  assert!(set.errors[0].contains("invalid ast-grep config"), "{set:?}");
}

#[test]
fn ast_grep_rule_set_rejects_unknown_severity() {
  let dir = std::env::temp_dir().join(format!("sumu-lint-astgrep-severity-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(dir.join("rules")).expect("create rules dir");
  std::fs::write(
    dir.join("rules/no-panic.yaml"),
    "id: no-panic\nmessage: \"no panic\"\nrule:\n  pattern: panic($M)\n",
  )
  .expect("write rule");
  for severity in ["\"warn\"", "\"off\"", "42"] {
    let text = format!(
      "{{\"togi\":{{\"lint\":{{\"rules\":[{{\"file\":\"./rules/no-panic.yaml\",\"severity\":{severity}}}]}}}}}}"
    );
    let set = super::ast_grep_rule_set_from_package_json(&text, &dir);
    assert!(set.rules.is_empty(), "severity {severity}: {set:?}");
    assert_eq!(set.errors.len(), 1, "severity {severity}: {set:?}");
    assert!(
      set.errors[0].contains("unknown severity"),
      "severity {severity}: {set:?}"
    );
  }
  // `"error"` spells the default explicitly.
  let text = "{\"togi\":{\"lint\":{\"rules\":[\
    {\"file\":\"./rules/no-panic.yaml\",\"severity\":\"error\"}]}}}";
  let set = super::ast_grep_rule_set_from_package_json(text, &dir);
  assert!(set.errors.is_empty(), "{set:?}");
  assert_eq!(set.rules.len(), 1, "{set:?}");
  assert_eq!(set.rules[0].severity, Severity::Error);
  let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ast_grep_rule_invalid_for_file_kind_is_an_error_not_silence() {
  // A JSX pattern compiles for `.tgx` only: linting a `.tg` file
  // must surface the compile error, not pretend "no matches".
  let config = LintConfig {
    architecture_rules: Vec::new(),
    ast_grep_rules: vec![ast_grep_config(
      "custom/no-old-box",
      Severity::Warning,
      "<OldBox>$X</OldBox>",
      "old box",
    )],
  };
  let diags = lint_with("fn f() = 1\n", "src/main.tg", config);
  let found: Vec<_> = diags
    .iter()
    .filter(|d| d.code == "custom/no-old-box")
    .collect();
  assert_eq!(found.len(), 1, "{diags:?}");
  assert_eq!(found[0].severity, Severity::Error);
  assert!(found[0].message.contains("does not compile"), "{diags:?}");
}

#[test]
fn ast_grep_jsx_rule_diagnoses_tgx_file() {
  let config = LintConfig {
    architecture_rules: Vec::new(),
    ast_grep_rules: vec![ast_grep_config(
      "custom/no-old-box",
      Severity::Error,
      "<OldBox>$X</OldBox>",
      "old box",
    )],
  };
  let source = "let el = <OldBox>hi</OldBox>\n";
  let diags = lint_with(source, "src/main.tgx", config);
  let found: Vec<_> = diags
    .iter()
    .filter(|d| d.code == "custom/no-old-box")
    .collect();
  assert_eq!(found.len(), 1, "{diags:?}");
  assert_eq!(found[0].message, "old box");
}

#[test]
fn unproven_contract_warns_on_false_ensures() {
  // `n - 1` violates `ensures(result >= 0)` at n = 0: proven-false
  // with a solver, runtime-guarded without one — either way the
  // receipt does not report the obligation proven.
  let source = "#[requires(n >= 0)]\n\
                #[ensures(result >= 0)]\n\
                export fn f(n: Int) -> Int = n - 1\n";
  let diags = lint(source, "m.tg");
  let found: Vec<_> = diags
    .iter()
    .filter(|d| d.code == super::UNPROVEN_CONTRACT_CODE)
    .collect();
  assert!(!found.is_empty(), "{diags:?}");
  assert!(
    found.iter().all(|d| d.severity == Severity::Warning),
    "{diags:?}"
  );
  assert!(
    found.iter().any(|d| d.message.contains("ensures")),
    "{diags:?}"
  );
}

#[test]
fn unproven_loop_invariant_warns() {
  // Regression: `#[invariant]` on a `while` loop was never collected,
  // so an unproven (here: false at initiation, `s` starts at 0, so
  // refuted with a solver and runtime-guarded without one — either
  // way not proven) loop invariant drew no warning.
  let source = "export fn f(n: Int) -> Int {\n  let mut i = 0\n  let mut s = 0\n  #[invariant(s < 0)]\n  while i < n {\n    i = i + 1\n    s = s + i\n  }\n  s\n}\n";
  let diags = lint(source, "m.tg");
  let found: Vec<_> = diags
    .iter()
    .filter(|d| d.code == super::UNPROVEN_CONTRACT_CODE)
    .collect();
  assert_eq!(found.len(), 1, "{diags:?}");
  assert!(
    found[0].message.contains("invariant"),
    "warning must name the loop invariant: {diags:?}"
  );
  let text = &source[usize::try_from(u32::from(found[0].range.start())).unwrap_or(0)
    .. usize::try_from(u32::from(found[0].range.end())).unwrap_or(0)];
  assert!(
    text.contains("invariant"),
    "range must point at the clause: {text:?}"
  );
}

#[test]
fn lint_files_batch_flags_contracts_in_every_file() {
  // The batch entry shares one receipt across files; each file's
  // contract verdicts must still be reported per file.
  let db = togi_db::Database::default();
  let source_a = "#[ensures(result >= 0)]\nexport fn f(n: Int) -> Int = n - 1\n";
  let source_b = "export fn g(n: Int) -> Int {\n  let mut i = 0\n  #[invariant(i < 0)]\n  while i < n {\n    i = i + 1\n  }\n  i\n}\n";
  let file_a = togi_db::SourceFile::new(&db, "a.tg".to_owned(), source_a.to_owned(), FileKind::Tg);
  let file_b = togi_db::SourceFile::new(&db, "b.tg".to_owned(), source_b.to_owned(), FileKind::Tg);
  let package = togi_db::Package::new(&db, String::new(), vec![file_a, file_b]);
  let results = super::lint_files(&db, package, &[file_a, file_b], &LintConfig::default());
  assert_eq!(results.len(), 2, "{results:?}");
  for (file, diags) in &results {
    assert!(
      diags
        .iter()
        .any(|d| d.code == super::UNPROVEN_CONTRACT_CODE),
      "file {path:?} must flag its unproven contract: {diags:?}",
      path = file.path(&db),
    );
  }
}

#[test]
fn no_contract_clause_no_unproven_warning() {
  let diags = lint("export fn f(n: Int) -> Int = n + 1\n", "m.tg");
  assert!(
    diags
      .iter()
      .all(|d| d.code != super::UNPROVEN_CONTRACT_CODE),
    "{diags:?}"
  );
}

fn pedantic_copy_diags(source: &str) -> Vec<super::LintDiagnostic> {
  lint(source, "m.tg")
    .into_iter()
    .filter(|d| d.code == PEDANTIC_COPY_CODE)
    .collect()
}

#[test]
fn pedantic_copy_warns_at_copy_site_when_source_stays_used() {
  let source = "export fn alive() -> Int {\n\
                \x20 let mut xs = [1, 2]\n\
                \x20 let mut ys = xs\n\
                \x20 ys.push(3)\n\
                \x20 xs.length + ys.length\n\
                }\n";
  let diags = pedantic_copy_diags(source);
  assert_eq!(diags.len(), 1, "{diags:?}");
  assert_eq!(diags[0].severity, Severity::Warning);
  let text = &source[usize::from(diags[0].range.start()) .. usize::from(diags[0].range.end())];
  assert_eq!(
    text, "xs",
    "range must point at the copied source: {text:?}"
  );
}

#[test]
fn pedantic_copy_silent_when_source_dead_after_copy() {
  let source = "export fn dead() -> Array<Int> {\n\
                \x20 let mut xs = [1, 2]\n\
                \x20 xs.push(3)\n\
                \x20 let ys = xs\n\
                \x20 ys\n\
                }\n";
  let diags = lint(source, "m.tg");
  assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn pedantic_copy_warns_for_annotated_map_param_and_record_literal() {
  // An immutable parameter copied into an immutable binding needs
  // no copy (ADR-0006: never for `let` to `let` or immutable
  // parameters), so it must not warn; entering a `mut` binding
  // that is written through, and leaving a `mut` source written
  // through afterwards, do.
  let from_param =
    "fn f(counts: Map<String, Int>) -> Int {\n  let copy = counts\n  copy.size + counts.size\n}\n";
  assert!(
    pedantic_copy_diags(from_param).is_empty(),
    "immutable param to let copies nothing: {from_param}"
  );
  let from_record = "fn f() -> Int {\n  let mut r = { x: 1 }\n  let s = r\n  r.x = 2\n  s.x\n}\n";
  assert_eq!(pedantic_copy_diags(from_record).len(), 1, "{from_record}");
  let from_struct = "struct Point { x: Int }\n\
                     fn f(p: Point) -> Int {\n  let q = p\n  p.x + q.x\n}\n";
  assert!(
    pedantic_copy_diags(from_struct).is_empty(),
    "immutable struct param to let copies nothing: {from_struct}"
  );
  let into_mut =
    "fn f(p: Array<Int>) -> Int {\n  let mut q = p\n  q.push(1)\n  p.length + q.length\n}\n";
  assert_eq!(pedantic_copy_diags(into_mut).len(), 1, "{into_mut}");
}

#[test]
fn pedantic_copy_ignores_primitives_and_reference_types() {
  let from_int = "fn f(n: Int) -> Int {\n  let m = n\n  n + m\n}\n";
  assert!(pedantic_copy_diags(from_int).is_empty(), "{from_int}");
  let from_js_array =
    "fn f(xs: JsArray<Int>) -> Int {\n  let ys = xs\n  xs.length + ys.length\n}\n";
  assert!(
    pedantic_copy_diags(from_js_array).is_empty(),
    "{from_js_array}"
  );
}

#[test]
fn pedantic_copy_ignores_one_field_newtypes() {
  // Codegen emits no copy for a one-field newtype (its value is
  // its payload), so copying one while still using the source is
  // not a pedantic copy — directly annotated or through an alias.
  let direct = "#[derive(Eq)]\n\
                struct UserId(Int)\n\
                fn f(id: UserId) -> Array<UserId> {\n  let copy = id\n  [copy, id]\n}\n";
  assert!(
    pedantic_copy_diags(direct).is_empty(),
    "newtype copy must not warn: {direct}"
  );
  let via_alias = "struct UserId(Int)\n\
                   type Id = UserId\n\
                   fn f(id: Id) -> Array<Id> {\n  let copy = id\n  [copy, id]\n}\n";
  assert!(
    pedantic_copy_diags(via_alias).is_empty(),
    "alias to a newtype must not warn: {via_alias}"
  );
  // A single *named* field is a plain-object record: entering a
  // `mut` binding written through afterwards still warns.
  let named = "struct Point { x: Int }\n\
               fn f(p: Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n";
  assert_eq!(pedantic_copy_diags(named).len(), 1, "{named}");
}

#[test]
fn pedantic_copy_ignores_later_use_of_a_pattern_shadow() {
  // `let [xs] = ys` rebinds `xs`, so the later `xs` is `ys[0]`,
  // not the copied source; the original is dead after the copy.
  let shadowed = "fn f() -> Int {\n\
                  \x20 let xs = [1, 2]\n\
                  \x20 let ys = xs\n\
                  \x20 let [xs] = ys\n\
                  \x20 xs + ys.length\n\
                  }\n";
  assert!(
    pedantic_copy_diags(shadowed).is_empty(),
    "pattern shadowed use must not warn: {shadowed}"
  );
  // A use of the original before the pattern shadow still warns.
  let alive = "fn f() -> Int {\n\
               \x20 let mut xs = [1, 2]\n\
               \x20 let ys = xs\n\
               \x20 xs.push(3)\n\
               \x20 let [xs] = ys\n\
               \x20 xs + ys.length\n\
               }\n";
  assert_eq!(pedantic_copy_diags(alive).len(), 1, "{alive}");
}

#[test]
fn pedantic_copy_warns_when_source_used_earlier_in_loop_body() {
  // `xs` is read before the copy in each iteration, so it is
  // live again when the copy re-executes next iteration.
  let for_loop = "fn f(xs: Array<Int>, n: Int) -> Int {\n\
                  \x20 let mut total = 0\n\
                  \x20 for _ in 0..n {\n\
                  \x20   total += xs.length\n\
                  \x20   let mut ys = xs\n\
                  \x20   ys.push(total)\n\
                  \x20   total += ys.length\n\
                  \x20 }\n\
                  \x20 total\n\
                  }\n";
  assert_eq!(pedantic_copy_diags(for_loop).len(), 1, "{for_loop}");
  let while_loop = "fn f(xs: Array<Int>, n: Int) -> Int {\n\
                    \x20 let mut total = 0\n\
                    \x20 while total < n {\n\
                    \x20   total += xs.length\n\
                    \x20   let mut ys = xs\n\
                    \x20   ys.push(total)\n\
                    \x20   total += ys.length\n\
                    \x20 }\n\
                    \x20 total\n\
                    }\n";
  assert_eq!(pedantic_copy_diags(while_loop).len(), 1, "{while_loop}");
  // The copy's own read is not a later use: a source read only by
  // the copy inside the loop stays silent.
  let dead = "fn f(xs: Array<Int>, n: Int) -> Int {\n\
              \x20 let mut total = 0\n\
              \x20 for _ in 0..n {\n\
              \x20   let ys = xs\n\
              \x20   total += ys.length\n\
              \x20 }\n\
              \x20 total\n\
              }\n";
  assert!(
    pedantic_copy_diags(dead).is_empty(),
    "source read only by the copy must not warn: {dead}"
  );
}

#[test]
fn pedantic_copy_ignores_later_use_of_a_shadow() {
  let source = "fn f() -> Int {\n\
                \x20 let xs = [1, 2]\n\
                \x20 let ys = xs\n\
                \x20 let xs = 7\n\
                \x20 xs + ys.length\n\
                }\n";
  assert!(pedantic_copy_diags(source).is_empty(), "{source}");
}

#[test]
fn pedantic_copy_ignores_later_use_of_match_and_let_pattern_bindings() {
  // `Some(xs) => xs` reads the arm's binding, not the copied
  // source, so the source is dead after the copy.
  let match_arm = "fn f(xs: Array<Int>, opt: Option<Array<Int>>) -> Int {\n\
                   \x20 let ys = xs\n\
                   \x20 match opt {\n\
                   \x20   Some(xs) => xs.length + ys.length,\n\
                   \x20   None => 0,\n\
                   \x20 }\n\
                   }\n";
  assert!(
    pedantic_copy_diags(match_arm).is_empty(),
    "match-arm shadow must not warn: {match_arm}"
  );
  let if_let = "fn f(xs: Array<Int>, opt: Option<Array<Int>>) -> Int {\n\
                \x20 let ys = xs\n\
                \x20 if let Some(xs) = opt {\n\
                \x20   xs.length + ys.length\n\
                \x20 } else {\n\
                \x20   0\n\
                \x20 }\n\
                }\n";
  assert!(
    pedantic_copy_diags(if_let).is_empty(),
    "if-let shadow must not warn: {if_let}"
  );
  let while_let = "fn f(xs: Array<Int>, opt: Option<Array<Int>>) -> Int {\n\
                   \x20 let ys = xs\n\
                   \x20 let mut total = 0\n\
                   \x20 while let Some(xs) = opt {\n\
                   \x20   total += xs.length + ys.length\n\
                   \x20 }\n\
                   \x20 total\n\
                   }\n";
  assert!(
    pedantic_copy_diags(while_let).is_empty(),
    "while-let shadow must not warn: {while_let}"
  );
  // A use of the original before the pattern shadow still warns.
  let alive = "fn f(mut xs: Array<Int>, opt: Option<Array<Int>>) -> Int {\n\
               \x20 let ys = xs\n\
               \x20 let n = xs.length\n\
               \x20 xs.push(3)\n\
               \x20 match opt {\n\
               \x20   Some(xs) => n + xs.length + ys.length,\n\
               \x20   None => n,\n\
               \x20 }\n\
               }\n";
  assert_eq!(pedantic_copy_diags(alive).len(), 1, "{alive}");
}

#[test]
fn pedantic_copy_warns_when_source_used_in_loop_condition_or_iterable() {
  // `xs` is read by the `while` condition, so it is live again
  // when the copy re-executes on the next iteration.
  let while_condition = "fn f(xs: Array<Int>) -> Int {\n\
                         \x20 let mut total = 0\n\
                         \x20 while total < xs.length {\n\
                         \x20   total += 1\n\
                         \x20   let mut ys = xs\n\
                         \x20   ys.push(total)\n\
                         \x20   total += ys.length\n\
                         \x20 }\n\
                         \x20 total\n\
                         }\n";
  assert_eq!(
    pedantic_copy_diags(while_condition).len(),
    1,
    "{while_condition}"
  );
  let for_iterable = "fn f(xs: Array<Int>) -> Int {\n\
                      \x20 let mut total = 0\n\
                      \x20 for _ in xs {\n\
                      \x20   let mut ys = xs\n\
                      \x20   ys.push(total)\n\
                      \x20   total += ys.length\n\
                      \x20 }\n\
                      \x20 total\n\
                      }\n";
  assert_eq!(pedantic_copy_diags(for_iterable).len(), 1, "{for_iterable}");
}

#[test]
fn pedantic_copy_warns_for_imported_plain_struct_across_package_files() {
  let diags = |types_source: &str, main_source: &str| {
    let db = togi_db::Database::default();
    let types = togi_db::SourceFile::new(
      &db,
      "types.tg".to_owned(),
      types_source.to_owned(),
      FileKind::Tg,
    );
    let main = togi_db::SourceFile::new(
      &db,
      "main.tg".to_owned(),
      main_source.to_owned(),
      FileKind::Tg,
    );
    let package = togi_db::Package::new(&db, String::new(), vec![types, main]);
    lint_file(&db, package, main, &LintConfig::default())
      .into_iter()
      .filter(|d| d.code == PEDANTIC_COPY_CODE)
      .collect::<Vec<_>>()
  };
  // A plain struct declared in another package file is a record
  // codegen clones on binding, imported or not.
  let imported = diags(
    "export struct Point { x: Int }\n",
    "import { Point } from './types.tg'\n\
     fn f(p: Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
  );
  assert_eq!(imported.len(), 1, "{imported:?}");
  // A one-field newtype in another file stays excluded, matching
  // codegen's plain-object predicate.
  let newtype = diags(
    "export struct UserId(Int)\n",
    "import { UserId } from './types.tg'\n\
     fn f(id: UserId) -> Array<UserId> {\n  let copy = id\n  [copy, id]\n}\n",
  );
  assert!(
    newtype.is_empty(),
    "imported newtype must not warn: {newtype:?}"
  );
}

#[test]
fn pedantic_copy_struct_knowledge_is_scoped_per_file() {
  let lint_target = |files: &[(&str, &str)], target: &str| {
    let db = togi_db::Database::default();
    let source_files: Vec<_> = files
      .iter()
      .map(|(path, source)| {
        togi_db::SourceFile::new(&db, (*path).to_owned(), (*source).to_owned(), FileKind::Tg)
      })
      .collect();
    let target_file = source_files
      .iter()
      .copied()
      .find(|file| file.path(&db) == target)
      .expect("target file in package");
    let package = togi_db::Package::new(&db, String::new(), source_files);
    lint_file(&db, package, target_file, &LintConfig::default())
      .into_iter()
      .filter(|d| d.code == PEDANTIC_COPY_CODE)
      .collect::<Vec<_>>()
  };
  // A same-name plain struct in another package file must not leak
  // into this file: the local one-field newtype `Point` is not a
  // copyable record shape, so copying it stays silent.
  let same_name_newtype = lint_target(
    &[
      ("a.tg", "export struct Point { x: Int }\n"),
      (
        "b.tg",
        "struct Point(Int)\n\
         fn f(p: Point) -> Array<Point> {\n  let q = p\n  [q, p]\n}\n",
      ),
    ],
    "b.tg",
  );
  assert!(
    same_name_newtype.is_empty(),
    "cross-file same-name newtype must not warn: {same_name_newtype:?}"
  );
  // With no local declaration and no import, a same-name plain
  // struct in another file proves nothing either.
  let not_imported = lint_target(
    &[
      ("a.tg", "export struct Point { x: Int }\n"),
      (
        "b.tg",
        "fn f(p: Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "b.tg",
  );
  assert!(
    not_imported.is_empty(),
    "plain struct that is not imported must not warn: {not_imported:?}"
  );
  // Importing that exact plain declaration into this file still
  // warns, including under a local alias and across directories.
  let imported = lint_target(
    &[
      ("src/types.tg", "export struct Point { x: Int }\n"),
      (
        "src/main.tg",
        "import { Point as Pt } from './types.tg'\n\
         fn f(p: Pt) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "src/main.tg",
  );
  assert_eq!(imported.len(), 1, "{imported:?}");
  let imported_up = lint_target(
    &[
      ("types.tg", "export struct Point { x: Int }\n"),
      (
        "src/main.tg",
        "import { Point } from '../types.tg'\n\
         fn f(p: Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "src/main.tg",
  );
  assert_eq!(imported_up.len(), 1, "{imported_up:?}");
}

#[test]
fn pedantic_copy_resolves_namespace_qualified_types() {
  let lint_target = |files: &[(&str, &str)], target: &str| {
    let db = togi_db::Database::default();
    let source_files: Vec<_> = files
      .iter()
      .map(|(path, source)| {
        togi_db::SourceFile::new(&db, (*path).to_owned(), (*source).to_owned(), FileKind::Tg)
      })
      .collect();
    let target_file = source_files
      .iter()
      .copied()
      .find(|file| file.path(&db) == target)
      .expect("target file in package");
    let package = togi_db::Package::new(&db, String::new(), source_files);
    lint_file(&db, package, target_file, &LintConfig::default())
      .into_iter()
      .filter(|d| d.code == PEDANTIC_COPY_CODE)
      .collect::<Vec<_>>()
  };
  // A namespace-qualified plain struct warns even though this file
  // declares no `Point` at all.
  let namespace_plain = lint_target(
    &[
      ("vals.tg", "export struct Point { x: Int }\n"),
      (
        "main.tg",
        "import * as vals from './vals.tg'\n\
         fn f(p: vals.Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(namespace_plain.len(), 1, "{namespace_plain:?}");
  // A namespace-qualified newtype stays silent even though this
  // file declares a plain `Point`: the qualified name never falls
  // back to the local declaration.
  let namespace_newtype = lint_target(
    &[
      ("vals.tg", "export struct Point(Int)\n"),
      (
        "main.tg",
        "import * as vals from './vals.tg'\n\
         struct Point { x: Int }\n\
         fn f(p: vals.Point) -> Array<vals.Point> {\n  let q = p\n  [q, p]\n}\n",
      ),
    ],
    "main.tg",
  );
  assert!(
    namespace_newtype.is_empty(),
    "namespace newtype must not warn: {namespace_newtype:?}"
  );
  // The reverse shapes: a local newtype does not suppress a
  // namespace-qualified plain struct of the same name.
  let namespace_plain_local_newtype = lint_target(
    &[
      ("vals.tg", "export struct Point { x: Int }\n"),
      (
        "main.tg",
        "import * as vals from './vals.tg'\n\
         struct Point(Int)\n\
         fn f(p: vals.Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(
    namespace_plain_local_newtype.len(),
    1,
    "{namespace_plain_local_newtype:?}"
  );
  // A qualified name whose head is not a namespace import of this
  // file proves nothing, local plain `Point` notwithstanding.
  let unknown_namespace = lint_target(
    &[(
      "main.tg",
      "struct Point { x: Int }\n\
       fn f(p: other.Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
    )],
    "main.tg",
  );
  assert!(
    unknown_namespace.is_empty(),
    "unimported qualified name must not warn: {unknown_namespace:?}"
  );
}

#[test]
fn pedantic_copy_resolves_aliased_namespace_forms() {
  let lint_target = |files: &[(&str, &str)], target: &str| {
    let db = togi_db::Database::default();
    let source_files: Vec<_> = files
      .iter()
      .map(|(path, source)| {
        togi_db::SourceFile::new(&db, (*path).to_owned(), (*source).to_owned(), FileKind::Tg)
      })
      .collect();
    let target_file = source_files
      .iter()
      .copied()
      .find(|file| file.path(&db) == target)
      .expect("target file in package");
    let package = togi_db::Package::new(&db, String::new(), source_files);
    lint_file(&db, package, target_file, &LintConfig::default())
      .into_iter()
      .filter(|d| d.code == PEDANTIC_COPY_CODE)
      .collect::<Vec<_>>()
  };
  // The namespace alias need not match the file stem, including in
  // the combined default-plus-namespace import form.
  let aliased = lint_target(
    &[
      ("vals.tg", "export struct Point { x: Int }\n"),
      (
        "main.tg",
        "import fallback, * as v from './vals.tg'\n\
         fn f(p: v.Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(aliased.len(), 1, "{aliased:?}");
  // A namespace re-exported by a barrel and imported by name
  // (here renamed) resolves the same way.
  let barrel_newtype = lint_target(
    &[
      ("vals.tg", "export struct Point(Int)\n"),
      ("barrel.tg", "export * as vals from './vals.tg'\n"),
      (
        "main.tg",
        "import { vals as v } from './barrel.tg'\n\
         struct Point { x: Int }\n\
         fn f(p: v.Point) -> Array<v.Point> {\n  let q = p\n  [q, p]\n}\n",
      ),
    ],
    "main.tg",
  );
  assert!(
    barrel_newtype.is_empty(),
    "renamed barrel namespace newtype must not warn: {barrel_newtype:?}"
  );
  let barrel_plain = lint_target(
    &[
      ("vals.tg", "export struct Point { x: Int }\n"),
      ("barrel.tg", "export * as vals from './vals.tg'\n"),
      (
        "main.tg",
        "import { vals } from './barrel.tg'\n\
         fn f(p: vals.Point) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(barrel_plain.len(), 1, "{barrel_plain:?}");
  // A local alias of the qualified type, and an alias declared in
  // the namespace target file, follow the qualified resolution.
  let via_local_alias = lint_target(
    &[
      ("vals.tg", "export struct Point { x: Int }\n"),
      (
        "main.tg",
        "import * as vals from './vals.tg'\n\
         type P = vals.Point\n\
         fn f(p: P) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(via_local_alias.len(), 1, "{via_local_alias:?}");
  let via_target_alias = lint_target(
    &[
      (
        "vals.tg",
        "export struct Point { x: Int }\nexport type P = Point\n",
      ),
      (
        "main.tg",
        "import * as vals from './vals.tg'\n\
         fn f(p: vals.P) -> Int {\n  let mut q = p\n  q.x = 2\n  p.x + q.x\n}\n",
      ),
    ],
    "main.tg",
  );
  assert_eq!(via_target_alias.len(), 1, "{via_target_alias:?}");
}
