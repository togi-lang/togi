use super::{
  DEPRECATED_CODE,
  TSDOC_PARAM_CODE,
  TSDOC_THROWS_CODE,
  tests::{codes, lint},
};

#[test]
fn typed_param_tag_is_rejected() {
  let source = "/** @param {string} x */\nexport fn f(x: Int) -> Int = x\n";
  let diags = lint(source, "main.tg");
  assert_eq!(diags.len(), 1, "{diags:?}");
  assert_eq!(diags[0].code, TSDOC_PARAM_CODE, "{diags:?}");
  assert!(diags[0].message.contains("@param"), "{diags:?}");
  assert!(diags[0].message.contains("no types"), "{diags:?}");
}

#[test]
fn param_mismatch_missing_and_extra_each_diagnosed() {
  let source = "/** @param wrongName the x value */\nexport fn a(x: Int) -> Int = x\n\n\
                /** Documents b but no parameters. */\nexport fn b(y: Int) -> Int = y\n\n\
                /** @param z an extra parameter */\nexport fn c(x: Int) -> Int = x\n";
  let diags = lint(source, "main.tg");
  assert!(
    diags.iter().all(|diag| diag.code == TSDOC_PARAM_CODE),
    "{diags:?}"
  );
  assert!(diags.len() >= 3, "{diags:?}");
  assert!(
    diags.iter().any(|diag| diag.message.contains("wrongName")),
    "{diags:?}"
  );
  assert!(
    diags.iter().any(|diag| diag.message.contains("@param z`")),
    "{diags:?}"
  );
  assert!(
    diags.iter().any(|diag| diag.message.contains("`y`")),
    "{diags:?}"
  );
}

#[test]
fn matching_param_tags_are_clean() {
  let source = "/**\n * Adds.\n * @param a first\n * @param b second\n */\n\
                export fn add(a: Int, b: Int) -> Int = a + b\n";
  let diags = lint(source, "main.tg");
  assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn undocumented_fn_params_are_not_required() {
  let source = "export fn f(x: Int) -> Int = x\n";
  let diags = lint(source, "main.tg");
  assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn duplicate_param_tag_is_diagnosed() {
  let source = "/** @param x one\n * @param x again */\nexport fn f(x: Int) -> Int = x\n";
  let diags = lint(source, "main.tg");
  assert_eq!(diags.len(), 1, "{diags:?}");
  assert!(diags[0].message.contains("duplicate"), "{diags:?}");
}

#[test]
fn deprecated_call_warns_naming_replacement() {
  let source = "/** @deprecated use newFn instead */\nexport fn oldFn(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldFn(1)\n";
  let diags = lint(source, "main.tg");
  let deprecated: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .collect();
  assert_eq!(deprecated.len(), 1, "{diags:?}");
  assert!(deprecated[0].message.contains("newFn"), "{diags:?}");
  assert!(deprecated[0].message.contains("oldFn"), "{diags:?}");
}

#[test]
fn throws_bare_call_warns_and_try_is_clean() {
  let bare = "/** @throws when the argument is negative */\nexport fn mayFail(x: Int) -> Int = x\n\
              export fn useIt() -> Int = mayFail(-1)\n";
  let diags = lint(bare, "main.tg");
  let thrown: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == TSDOC_THROWS_CODE)
    .collect();
  assert_eq!(thrown.len(), 1, "{diags:?}");
  assert!(thrown[0].message.contains("mayFail"), "{diags:?}");

  let tried = "/** @throws when the argument is negative */\nexport fn mayFail(x: Int) -> Int = x\n\
               export fn useIt() -> Unknown = mayFail(-1).try\n";
  let diags = lint(tried, "main.tg");
  assert!(
    diags.iter().all(|diag| diag.code != TSDOC_THROWS_CODE),
    "{diags:?}"
  );
  assert!(
    codes(&diags).iter().all(|code| *code != TSDOC_THROWS_CODE),
    "{diags:?}"
  );
}

#[test]
fn member_calls_on_unrelated_receivers_are_clean() {
  let source = "/** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                /** @throws boom */\nexport fn mayFail(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt(s: Int) -> Int = s.oldFn(1) + s.mayFail(2)\n";
  let diags = lint(source, "main.tg");
  assert!(
    diags
      .iter()
      .all(|diag| diag.code != DEPRECATED_CODE && diag.code != TSDOC_THROWS_CODE),
    "{diags:?}"
  );
}

#[test]
fn qualified_calls_are_clean() {
  let source = "/** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                /** @throws boom */\nexport fn mayFail(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = other::oldFn(1) + other::mayFail(2)\n";
  let diags = lint(source, "main.tg");
  assert!(
    diags
      .iter()
      .all(|diag| diag.code != DEPRECATED_CODE && diag.code != TSDOC_THROWS_CODE),
    "{diags:?}"
  );
}

#[test]
fn param_shadowed_calls_are_clean() {
  let source = "/** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                /** @throws boom */\nexport fn mayFail(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useParam(oldFn: Int, mayFail: Int) -> Int = oldFn(1) + mayFail(2)\n\
                export fn useClosure() -> Int = (oldFn: Int) => oldFn(1)\n";
  let diags = lint(source, "main.tg");
  assert!(
    diags
      .iter()
      .all(|diag| diag.code != DEPRECATED_CODE && diag.code != TSDOC_THROWS_CODE),
    "{diags:?}"
  );
}

#[test]
fn let_shadowed_calls_are_clean_but_earlier_calls_warn() {
  let shadowed = "/** @deprecated use newFn instead */\n\
                  export fn oldFn(x: Int) -> Int = x\n\
                  export fn newFn(x: Int) -> Int = x\n\
                  export fn useLet() -> Int {\n  let oldFn = 1\n  oldFn(2)\n}\n";
  let diags = lint(shadowed, "main.tg");
  assert!(
    diags.iter().all(|diag| diag.code != DEPRECATED_CODE),
    "{diags:?}"
  );

  let earlier = "/** @deprecated use newFn instead */\n\
                 export fn oldFn(x: Int) -> Int = x\n\
                 export fn newFn(x: Int) -> Int = x\n\
                 export fn useLet() -> Int {\n  let before = oldFn(1)\n  let oldFn = 1\n  before\n}\n";
  let diags = lint(earlier, "main.tg");
  assert!(
    diags.iter().any(|diag| diag.code == DEPRECATED_CODE),
    "{diags:?}"
  );
}

#[test]
fn deprecated_method_name_does_not_fire_on_free_calls() {
  let source = "/** @deprecated use newFn instead */\n\
                fn S::oldMeth(self, x: Int) -> Int = x\n\
                /** @throws boom */\nfn S::mayThrow(self, x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldMeth(1) + mayThrow(2)\n";
  let diags = lint(source, "main.tg");
  assert!(
    diags
      .iter()
      .all(|diag| diag.code != DEPRECATED_CODE && diag.code != TSDOC_THROWS_CODE),
    "{diags:?}"
  );
}

#[test]
fn deprecated_prose_use_with_care_names_no_replacement() {
  let source = "/** @deprecated use with care */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldFn(1)\n";
  let diags = lint(source, "main.tg");
  let deprecated: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .collect();
  assert_eq!(deprecated.len(), 1, "{diags:?}");
  assert!(deprecated[0].message.contains("use with care"), "{diags:?}");
  assert!(!deprecated[0].message.contains("`with`"), "{diags:?}");
}

#[test]
fn deprecated_replacement_may_be_an_imported_name() {
  let source = "import { newFn } from './new.tg'\n\
                /** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldFn(1)\n";
  let diags = lint(source, "main.tg");
  let deprecated: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .collect();
  assert_eq!(deprecated.len(), 1, "{diags:?}");
  assert!(
    deprecated[0].message.contains("use `newFn` instead"),
    "{diags:?}"
  );
}

#[test]
fn if_let_shadowed_calls_are_clean_but_else_calls_warn() {
  let shadowed = "/** @deprecated use newFn instead */\n\
                  export fn oldFn(x: Int) -> Int = x\n\
                  export fn newFn(x: Int) -> Int = x\n\
                  /** @throws boom */\nexport fn mayFail(x: Int) -> Int = x\n\
                  export fn useIt(maybeFn: Int, maybe2: Int) -> Int {\n  \
                  if let oldFn = maybeFn { oldFn(1) } else { 0 }\n}\n\
                  export fn useWhile(maybeFn: Int) -> Int {\n  \
                  while let mayFail = maybeFn { mayFail(1) }\n  0\n}\n";
  let diags = lint(shadowed, "main.tg");
  assert!(
    diags
      .iter()
      .all(|diag| diag.code != DEPRECATED_CODE && diag.code != TSDOC_THROWS_CODE),
    "{diags:?}"
  );

  let in_else = "/** @deprecated use newFn instead */\n\
                 export fn oldFn(x: Int) -> Int = x\n\
                 export fn newFn(x: Int) -> Int = x\n\
                 export fn useIt(maybeFn: Int) -> Int {\n  \
                 if let oldFn = maybeFn { 0 } else { oldFn(1) }\n}\n";
  let diags = lint(in_else, "main.tg");
  assert!(
    diags.iter().any(|diag| diag.code == DEPRECATED_CODE),
    "{diags:?}"
  );
}

#[test]
fn variant_ref_patterns_do_not_shadow_deprecated_calls() {
  // ADR-0008: a bare PascalCase name in a match-arm or
  // `if let` pattern is a variant/constant reference, not a
  // binding, so it does not shadow the deprecated callee there.
  // (Alignment with `sumu/unused-binding`; before alignment these
  // collected the name as a binding and over-suppressed.)
  let match_arm = "/** @deprecated use newFn instead */\n\
                   export fn OldFn(x: Int) -> Int = x\n\
                   export fn newFn(x: Int) -> Int = x\n\
                   export fn useIt(v: Int) -> Int {\n  \
                   match v {\n    OldFn => OldFn(1),\n    _ => 0,\n  }\n}\n";
  let diags = lint(match_arm, "main.tg");
  assert!(
    diags.iter().any(|diag| diag.code == DEPRECATED_CODE),
    "{diags:?}"
  );

  let if_let = "/** @deprecated use newFn instead */\n\
                export fn OldFn(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt(maybe: Int) -> Int {\n  \
                if let OldFn = maybe { OldFn(1) } else { 0 }\n}\n";
  let diags = lint(if_let, "main.tg");
  assert!(
    diags.iter().any(|diag| diag.code == DEPRECATED_CODE),
    "{diags:?}"
  );

  // A lowercase match-arm binding still shadows the callee.
  let lower = "/** @deprecated use newFn instead */\n\
               export fn oldFn(x: Int) -> Int = x\n\
               export fn newFn(x: Int) -> Int = x\n\
               export fn useIt(v: Int) -> Int {\n  \
               match v {\n    oldFn => oldFn(1),\n    _ => 0,\n  }\n}\n";
  let diags = lint(lower, "main.tg");
  assert!(
    diags.iter().all(|diag| diag.code != DEPRECATED_CODE),
    "{diags:?}"
  );

  // A PascalCase `let` name is a local binding like any other
  // (matching the unused-binding rule), so it still shadows.
  let let_bound = "/** @deprecated use newFn instead */\n\
                   export fn OldFn(x: Int) -> Int = x\n\
                   export fn newFn(x: Int) -> Int = x\n\
                   export fn useIt() -> Int {\n  let OldFn = 1\n  OldFn(2)\n}\n";
  let diags = lint(let_bound, "main.tg");
  assert!(
    diags.iter().all(|diag| diag.code != DEPRECATED_CODE),
    "{diags:?}"
  );
}

#[test]
fn nested_fn_shadowed_calls_are_clean_but_outside_scope_warns() {
  let source = "/** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                /** @throws boom */\nexport fn mayFail(x: Int) -> Int = x\n\
                export fn useIt() -> Int {\n  \
                let before = oldFn(1) + mayFail(2)\n  \
                fn oldFn(x: Int) -> Int = x + before\n  \
                fn mayFail(x: Int) -> Int = x + before\n  \
                oldFn(1) + mayFail(2)\n}\n\
                export fn after() -> Int = oldFn(3)\n";
  let diags = lint(source, "main.tg");
  let deprecated = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .count();
  // The hoisted block-local `oldFn` shadows the deprecated one inside
  // `useIt` (including the earlier call); only `after` warns.
  assert_eq!(deprecated, 1, "{diags:?}");
  assert!(
    diags.iter().all(|diag| diag.code != TSDOC_THROWS_CODE),
    "{diags:?}"
  );
}

#[test]
fn negated_use_names_the_surviving_replacement() {
  for text in [
    "Do not use oldFn; use newFn instead",
    "don't use oldFn; use newFn instead",
    "never use oldFn; use newFn instead",
  ] {
    let source = format!(
      "/** @deprecated {text} */\n\
       export fn oldFn(x: Int) -> Int = x\n\
       export fn newFn(x: Int) -> Int = x\n\
       export fn useIt() -> Int = oldFn(1)\n"
    );
    let diags = lint(&source, "main.tg");
    let deprecated: Vec<_> = diags
      .iter()
      .filter(|diag| diag.code == DEPRECATED_CODE)
      .collect();
    assert_eq!(deprecated.len(), 1, "{diags:?}");
    assert!(
      deprecated[0].message.contains("use `newFn` instead"),
      "{diags:?}"
    );
    assert!(
      !deprecated[0].message.contains("use `oldFn` instead"),
      "{diags:?}"
    );
  }
}

#[test]
fn negated_no_longer_and_replace_phrases_name_surviving_replacement() {
  for text in [
    "No longer use oldFn; use newFn instead",
    "Do not replace with oldFn; use newFn instead",
    "Do not use oldFn; replace with newFn instead",
    "Do not use oldFn. Use newFn instead",
  ] {
    let source = format!(
      "/** @deprecated {text} */\n\
       export fn oldFn(x: Int) -> Int = x\n\
       export fn newFn(x: Int) -> Int = x\n\
       export fn useIt() -> Int = oldFn(1)\n"
    );
    let diags = lint(&source, "main.tg");
    let deprecated: Vec<_> = diags
      .iter()
      .filter(|diag| diag.code == DEPRECATED_CODE)
      .collect();
    assert_eq!(deprecated.len(), 1, "{diags:?}");
    assert!(
      deprecated[0].message.contains("use `newFn` instead"),
      "{text}: {diags:?}"
    );
    assert!(
      !deprecated[0].message.contains("use `oldFn` instead"),
      "{text}: {diags:?}"
    );
  }
}

#[test]
fn comma_before_positive_trigger_stops_negation_leaking_across_it() {
  // Regression: `No longer supported, use newFn instead` treated
  // the `use` as negated by the opening `No longer` in the same
  // (comma-free) clause and fell back to quoting the tag instead
  // of naming newFn. A negation governs only up to a comma when
  // the post-comma segment begins with a positive trigger; a
  // negated trigger before the comma is still skipped.
  for text in [
    "No longer supported, use newFn instead",
    "No longer supported, replaced by newFn",
    "No longer supported, in favor of newFn",
    "No longer use oldFn, use newFn instead",
  ] {
    let source = format!(
      "/** @deprecated {text} */\n\
       export fn oldFn(x: Int) -> Int = x\n\
       export fn newFn(x: Int) -> Int = x\n\
       export fn useIt() -> Int = oldFn(1)\n"
    );
    let diags = lint(&source, "main.tg");
    let deprecated: Vec<_> = diags
      .iter()
      .filter(|diag| diag.code == DEPRECATED_CODE)
      .collect();
    assert_eq!(deprecated.len(), 1, "{text}: {diags:?}");
    assert!(
      deprecated[0].message.contains("use `newFn` instead"),
      "{text}: {diags:?}"
    );
    assert!(
      !deprecated[0].message.contains("use `oldFn` instead"),
      "{text}: {diags:?}"
    );
  }
}

#[test]
fn negated_trigger_before_a_comma_still_falls_back_to_the_tag_text() {
  // The comma reset applies only to a following trigger clause:
  // with no positive trigger after the comma, the negated `use`
  // still names no replacement and the tag text is quoted.
  let source = "/** @deprecated Do not use oldFn, ever */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldFn(1)\n";
  let diags = lint(source, "main.tg");
  let deprecated: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .collect();
  assert_eq!(deprecated.len(), 1, "{diags:?}");
  assert!(
    deprecated[0].message.contains("Do not use oldFn, ever"),
    "{diags:?}"
  );
  assert!(
    !deprecated[0].message.contains("use `oldFn` instead"),
    "{diags:?}"
  );
}

#[test]
fn only_negated_replace_falls_back_to_the_tag_text() {
  let source = "/** @deprecated Do not replace with oldFn */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldFn(1)\n";
  let diags = lint(source, "main.tg");
  let deprecated: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .collect();
  assert_eq!(deprecated.len(), 1, "{diags:?}");
  assert!(
    deprecated[0].message.contains("Do not replace with oldFn"),
    "{diags:?}"
  );
  assert!(
    !deprecated[0].message.contains("use `oldFn` instead"),
    "{diags:?}"
  );
}

#[test]
fn only_negated_use_falls_back_to_the_tag_text() {
  let source = "/** @deprecated Do not use oldFn */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldFn(1)\n";
  let diags = lint(source, "main.tg");
  let deprecated: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .collect();
  assert_eq!(deprecated.len(), 1, "{diags:?}");
  assert!(
    deprecated[0].message.contains("Do not use oldFn"),
    "{diags:?}"
  );
  assert!(
    !deprecated[0].message.contains("use `oldFn` instead"),
    "{diags:?}"
  );
}

/// Lints `caller` in a two-file package whose other member is
/// `declaring` at `declaring_path`, returning caller diagnostics.
fn lint_package_pair(
  declaring_path: &str,
  declaring: &str,
  caller_path: &str,
  caller: &str,
) -> Vec<super::LintDiagnostic> {
  let db = togi_db::Database::default();
  let declaring_file = togi_db::SourceFile::new(
    &db,
    declaring_path.to_owned(),
    declaring.to_owned(),
    togi_syntax::FileKind::Tg,
  );
  let caller_file = togi_db::SourceFile::new(
    &db,
    caller_path.to_owned(),
    caller.to_owned(),
    togi_syntax::FileKind::Tg,
  );
  let package = togi_db::Package::new(&db, String::new(), vec![declaring_file, caller_file]);
  super::lint_file(&db, package, caller_file, &super::LintConfig::default())
}

const PORTFOLIO: &str = "/** @deprecated use computeFee instead */\n\
                         export fn legacyFee() -> Int = 1\n\
                         export fn computeFee() -> Int = 2\n";

#[test]
fn deprecated_imported_call_warns_naming_replacement() {
  let caller = "import { legacyFee } from './portfolio.tg'\n\
                export fn total() -> Int = legacyFee()\n";
  let diags = lint_package_pair("portfolio.tg", PORTFOLIO, "caller.tg", caller);
  let deprecated: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .collect();
  assert_eq!(deprecated.len(), 1, "{diags:?}");
  assert!(deprecated[0].message.contains("legacyFee"), "{diags:?}");
  assert!(deprecated[0].message.contains("computeFee"), "{diags:?}");
  assert_eq!(
    &caller[usize::from(deprecated[0].range.start()) .. usize::from(deprecated[0].range.end())],
    "legacyFee",
    "{diags:?}"
  );

  // Through an alias, and across directories with `../` and an
  // extensionless specifier.
  let aliased = "import { legacyFee as oldFee } from '../portfolio'\n\
                 export fn total() -> Int = oldFee()\n";
  let diags = lint_package_pair("portfolio.tg", PORTFOLIO, "src/caller.tg", aliased);
  let deprecated: Vec<_> = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .collect();
  assert_eq!(deprecated.len(), 1, "{diags:?}");
  assert!(deprecated[0].message.contains("computeFee"), "{diags:?}");

  // Without the import binding, a same-named call proves nothing.
  let unimported = "export fn total() -> Int = legacyFee()\n";
  let diags = lint_package_pair("portfolio.tg", PORTFOLIO, "caller.tg", unimported);
  assert!(
    diags.iter().all(|diag| diag.code != DEPRECATED_CODE),
    "{diags:?}"
  );
}

#[test]
fn deprecated_imported_shadowed_calls_stay_clean() {
  // A parameter or local named like the import shadows it at those
  // sites, exactly as for a same-file declaration.
  let caller = "import { legacyFee } from './portfolio.tg'\n\
                export fn byParam(legacyFee: Int) -> Int = legacyFee()\n\
                export fn byLet() -> Int {\n  let legacyFee = 1\n  legacyFee()\n}\n\
                export fn plain() -> Int = legacyFee()\n";
  let diags = lint_package_pair("portfolio.tg", PORTFOLIO, "caller.tg", caller);
  let deprecated = diags
    .iter()
    .filter(|diag| diag.code == DEPRECATED_CODE)
    .count();
  assert_eq!(deprecated, 1, "{diags:?}");

  // A same-file top-level `fn` of the same name rebinds the name
  // file-wide: the import never resolves, so nothing warns.
  let local = "import { legacyFee } from './portfolio.tg'\n\
               export fn legacyFee() -> Int = 3\n\
               export fn total() -> Int = legacyFee()\n";
  let diags = lint_package_pair("portfolio.tg", PORTFOLIO, "caller.tg", local);
  assert!(
    diags.iter().all(|diag| diag.code != DEPRECATED_CODE),
    "{diags:?}"
  );
}

#[test]
fn throws_inside_enclosing_try_argument_still_warns() {
  let source = "/** @throws boom */\nexport fn mayFail(x: Int) -> Int = x\n\
                export fn wrap(y: Int) -> Int = y\n\
                export fn useIt() -> Unknown = wrap(mayFail(-1)).try\n";
  let diags = lint(source, "main.tg");
  assert!(
    diags.iter().any(|diag| diag.code == TSDOC_THROWS_CODE),
    "{diags:?}"
  );
}
