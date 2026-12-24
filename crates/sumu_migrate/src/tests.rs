use super::{
  FileKind,
  MigrationOptions,
  apply_deprecated_replacements_package,
  apply_migration,
  apply_migration_with_options,
  available_migrations,
  name,
  syntax_regression,
};

fn opts(from: &str, to: &str) -> MigrationOptions {
  MigrationOptions {
    from: Some(from.to_owned()),
    to: Some(to.to_owned()),
  }
}

#[test]
fn name_is_stable() {
  assert_eq!(name(), "sumu_migrate");
}

#[test]
fn lists_built_in_migrations() {
  let names: Vec<&str> = available_migrations().iter().map(|m| m.name).collect();
  assert_eq!(names, [
    "double-quotes-to-single",
    "rename-ident",
    "remove-redundant-closure",
    "deprecated-replacements"
  ]);
}

#[test]
fn double_quotes_become_single_quotes() {
  let source = "fn f() -> String = \"hello\"\n";
  let result =
    apply_migration("double-quotes-to-single", source, FileKind::Tg).expect("known migration");
  assert!(result.changed);
  assert_eq!(result.edits, 1);
  assert_eq!(result.output, "fn f() -> String = 'hello'\n");

  let source = "fn f() -> String = \"it's \\\"x\\\" {y}\"\n";
  let result =
    apply_migration("double-quotes-to-single", source, FileKind::Tg).expect("known migration");
  assert_eq!(result.output, "fn f() -> String = 'it\\'s \"x\" \\{y}'\n");

  let result = apply_migration("double-quotes-to-single", "let s = 'x'\n", FileKind::Tg)
    .expect("known migration");
  assert!(!result.changed);
  assert_eq!(result.edits, 0);

  // A `\u{…}` escape survives conversion: escaping its `{` would
  // turn it into the invalid `\u\{…}`.
  let source = "fn f() -> String = \"u\\u{41}q\"\n";
  let result =
    apply_migration("double-quotes-to-single", source, FileKind::Tg).expect("known migration");
  assert_eq!(result.output, "fn f() -> String = 'u\\u{41}q'\n");
}

#[test]
fn rename_touches_identifiers_not_comments_or_strings() {
  let source = "// oldName in a comment\n\
                fn oldName() = 'oldName'\n\
                fn useIt() = oldName()\n";
  let result = apply_migration_with_options(
    "rename-ident",
    source,
    FileKind::Tg,
    &opts("oldName", "newName"),
  )
  .expect("known migration");
  assert!(result.changed);
  assert_eq!(result.edits, 2);
  assert_eq!(
    result.output,
    "// oldName in a comment\nfn newName() = 'oldName'\nfn useIt() = newName()\n"
  );

  let alias =
    apply_migration_with_options("rename", source, FileKind::Tg, &opts("oldName", "newName"))
      .expect("alias resolves");
  assert_eq!(alias.output, result.output);
  let noop = apply_migration("rename-ident", source, FileKind::Tg).expect("known migration");
  assert!(!noop.changed);
}

#[test]
fn redundant_closure_is_replaced_by_callee() {
  let source = "fn formatValue(x: Int) -> Int = x\nfn f() = items.map(item => formatValue(item))\n";
  let result =
    apply_migration("remove-redundant-closure", source, FileKind::Tg).expect("known migration");
  assert!(result.changed);
  assert_eq!(result.edits, 1);
  assert_eq!(
    result.output,
    "fn formatValue(x: Int) -> Int = x\nfn f() = items.map(formatValue)\n"
  );

  // A togi fn imported from a relative `.tg` module is a proven
  // one-value callee site too (its compiled form ignores the extra
  // callback arguments a host `map` passes).
  let imported = "import { formatValue } from './fmt.tg'\n\
                  fn f() = items.map(item => formatValue(item))\n";
  let result =
    apply_migration("remove-redundant-closure", imported, FileKind::Tg).expect("known migration");
  assert!(result.changed, "{}", result.output);
  assert!(
    result.output.contains("items.map(formatValue)"),
    "{}",
    result.output
  );

  for source in [
    "fn f() = items.map(item => formatValue(item.length))\n",
    "fn f() = xs.map(x => x.twice(x))\n",
    "fn f() = xs.map(x => x + 1)\n",
  ] {
    let result =
      apply_migration("remove-redundant-closure", source, FileKind::Tg).expect("known migration");
    assert!(!result.changed, "{source}");
  }
}

#[test]
fn redundant_closure_refuses_callees_that_change_semantics() {
  // Each case rewrote to a callee whose meaning differs from the
  // closure: a JS builtin receiving the host callback's extra
  // arguments (`Number.parseInt` reads the index as its radix), a
  // callee expression re-evaluated per element (`mk()`),
  // a call callee carrying a string literal, a declared fn of the
  // wrong arity, an undeclared name (togi-ness unprovable), and a
  // qualified/member callee.
  for source in [
    "fn f() = strs.map(s => Number.parseInt(s))\n",
    "fn f() = xs.map(x => mk()(x))\n",
    "fn lookup(k: String) -> fn(Int) -> Int = x => x + k.length\n\
     fn f() = xs.map(x => lookup('a  b')(x))\n",
    "fn pair(s: Int, radix: Int) -> Int = s\nfn f() = xs.map(x => pair(x))\n",
    "fn f() = xs.map(x => mystery(x))\n",
    "fn f() = xs.map(x => ns.formatValue(x))\n",
    "fn formatValue(x: Int) -> Int = x\nfn f() = xs.map(x => other::formatValue(x))\n",
  ] {
    let result =
      apply_migration("remove-redundant-closure", source, FileKind::Tg).expect("known migration");
    assert!(!result.changed, "{source} -> {}", result.output);
    assert_eq!(result.output, source, "{source}");
  }
}

#[test]
fn deprecated_replacements_rewrite_calls_not_the_declaration() {
  let source = "/** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldFn(1) + oldFn(2)\n";
  let result =
    apply_migration("deprecated-replacements", source, FileKind::Tg).expect("known migration");
  assert!(result.changed);
  assert_eq!(result.edits, 2);
  assert_eq!(
    result.output,
    "/** @deprecated use newFn instead */\n\
     export fn oldFn(x: Int) -> Int = x\n\
     export fn newFn(x: Int) -> Int = x\n\
     export fn useIt() -> Int = newFn(1) + newFn(2)\n"
  );

  // The other trigger phrases, a multi-line tag, and an imported
  // replacement all rewrite the same way.
  for text in [
    "replaced by newFn",
    "replace with newFn",
    "in favor of newFn",
    "Do not use oldFn; use newFn instead",
    "Do not replace with oldFn; use newFn instead",
  ] {
    let source = format!(
      "/** @deprecated {text} */\n\
       export fn oldFn(x: Int) -> Int = x\n\
       export fn newFn(x: Int) -> Int = x\n\
       export fn useIt() -> Int = oldFn(1)\n"
    );
    let result =
      apply_migration("deprecated-replacements", &source, FileKind::Tg).expect("known migration");
    assert!(
      result.output.contains("= newFn(1)"),
      "{text}: {}",
      result.output
    );
    assert!(result.output.contains("fn oldFn(x: Int)"), "{text}");
  }

  let multiline = "/**\n * @deprecated use\n * newFn instead\n */\n\
                   export fn oldFn(x: Int) -> Int = x\n\
                   export fn newFn(x: Int) -> Int = x\n\
                   export fn useIt() -> Int = oldFn(1)\n";
  let result =
    apply_migration("deprecated-replacements", multiline, FileKind::Tg).expect("known migration");
  assert!(result.output.contains("= newFn(1)"), "{}", result.output);

  let imported = "import { newFn } from './new.tg'\n\
                  /** @deprecated use newFn instead */\n\
                  export fn oldFn(x: Int) -> Int = x\n\
                  export fn useIt() -> Int = oldFn(1)\n";
  let result =
    apply_migration("deprecated-replacements", imported, FileKind::Tg).expect("known migration");
  assert!(result.output.contains("= newFn(1)"), "{}", result.output);
}

#[test]
fn deprecated_replacements_leave_unresolvable_or_negated_tags_alone() {
  for text in [
    "use with care",
    "Do not use oldFn, ever",
    "Do not replace with oldFn",
    "use missingFn instead",
  ] {
    let source = format!(
      "/** @deprecated {text} */\n\
       export fn oldFn(x: Int) -> Int = x\n\
       export fn newFn(x: Int) -> Int = x\n\
       export fn useIt() -> Int = oldFn(1)\n"
    );
    let result =
      apply_migration("deprecated-replacements", &source, FileKind::Tg).expect("known migration");
    assert!(!result.changed, "{text}: {}", result.output);
  }

  // No `@deprecated` tag at all: nothing to discover.
  let source = "export fn oldFn(x: Int) -> Int = x\nexport fn useIt() -> Int = oldFn(1)\n";
  let result =
    apply_migration("deprecated-replacements", source, FileKind::Tg).expect("known migration");
  assert!(!result.changed);
}

#[test]
fn deprecated_replacements_skip_member_qualified_and_shadowed_calls() {
  let source = "/** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt(s: Int) -> Int = s.oldFn(1) + other::oldFn(2)\n\
                export fn useParam(oldFn: Int) -> Int = oldFn(1)\n\
                export fn useLet() -> Int {\n  let oldFn = 1\n  oldFn(2)\n}\n\
                export fn plain() -> Int = oldFn(3)\n";
  let result =
    apply_migration("deprecated-replacements", source, FileKind::Tg).expect("known migration");
  assert_eq!(result.edits, 1, "{}", result.output);
  assert!(result.output.contains("s.oldFn(1)"), "{}", result.output);
  assert!(
    result.output.contains("other::oldFn(2)"),
    "{}",
    result.output
  );
  assert!(result.output.contains("= newFn(3)"), "{}", result.output);

  // A deprecated method's tag must not rewrite a same-named free call.
  let method = "/** @deprecated use newFn instead */\n\
                fn S::oldMeth(self, x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldMeth(1)\n";
  let result =
    apply_migration("deprecated-replacements", method, FileKind::Tg).expect("known migration");
  assert!(!result.changed, "{}", result.output);
}

#[test]
fn deprecated_replacements_skip_sites_where_the_replacement_is_shadowed() {
  // A parameter/local named like the replacement would capture the
  // rewritten call, so those sites stay; only the plain site rewrites.
  let source = "/** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x * 10\n\
                export fn useParam(newFn: (Int) -> Int) -> Int = oldFn(1)\n\
                export fn useLet() -> Int {\n  let newFn = 1\n  oldFn(2)\n}\n\
                export fn plain() -> Int = oldFn(3)\n";
  let result =
    apply_migration("deprecated-replacements", source, FileKind::Tg).expect("known migration");
  assert_eq!(result.edits, 1, "{}", result.output);
  assert!(result.output.contains("= oldFn(1)"), "{}", result.output);
  assert!(result.output.contains("oldFn(2)"), "{}", result.output);
  assert!(result.output.contains("= newFn(3)"), "{}", result.output);

  // The head of a qualified replacement is shadow-checked the same way.
  let qualified = "import * as ns from './ns.tg'\n\
                   /** @deprecated use ns.newFn instead */\n\
                   export fn oldFn(x: Int) -> Int = x\n\
                   export fn newFn(x: Int) -> Int = x\n\
                   export fn useIt(ns: Int) -> Int = oldFn(1)\n";
  let result =
    apply_migration("deprecated-replacements", qualified, FileKind::Tg).expect("known migration");
  assert!(!result.changed, "{}", result.output);
}

#[test]
fn deprecated_replacements_ignore_variant_ref_shadowing_of_replacement() {
  // ADR-0008: a bare PascalCase name in a match-arm or
  // `if let` pattern is a variant/constant reference, not a
  // binding, so it does not shadow the replacement name and the
  // rewrite proceeds (aligned with the lint warning). Before
  // alignment these sites were skipped as shadowed.
  let match_arm = "/** @deprecated use NewThing instead */\n\
                   export fn oldFn(x: Int) -> Int = x\n\
                   export fn NewThing(x: Int) -> Int = x * 10\n\
                   export fn useIt(v: Int) -> Int {\n  \
                   match v {\n    NewThing => oldFn(1),\n    _ => 0,\n  }\n}\n";
  let result =
    apply_migration("deprecated-replacements", match_arm, FileKind::Tg).expect("known migration");
  assert_eq!(result.edits, 1, "{}", result.output);
  assert!(
    result.output.contains("NewThing => NewThing(1)"),
    "{}",
    result.output
  );

  let if_let = "/** @deprecated use NewThing instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                export fn NewThing(x: Int) -> Int = x * 10\n\
                export fn useIt(maybe: Int) -> Int {\n  \
                if let NewThing = maybe { oldFn(1) } else { 0 }\n}\n";
  let result =
    apply_migration("deprecated-replacements", if_let, FileKind::Tg).expect("known migration");
  assert_eq!(result.edits, 1, "{}", result.output);
  assert!(
    result.output.contains("{ NewThing(1) }"),
    "{}",
    result.output
  );

  // A PascalCase `let` name still binds (as in the lint rule and
  // the unused-binding rule), so the rewrite stays suppressed.
  let let_bound = "/** @deprecated use NewThing instead */\n\
                   export fn oldFn(x: Int) -> Int = x\n\
                   export fn NewThing(x: Int) -> Int = x * 10\n\
                   export fn useIt() -> Int {\n  let NewThing = 1\n  oldFn(2)\n}\n";
  let result =
    apply_migration("deprecated-replacements", let_bound, FileKind::Tg).expect("known migration");
  assert!(!result.changed, "{}", result.output);
}

#[test]
fn deprecated_replacements_ignore_nested_fn_tags() {
  // A block-local `@deprecated fn` must not rewrite sibling calls to
  // a same-named import (nor the nested call itself, file-globally).
  let source = "import { oldFn } from './elsewhere.tg'\n\
                export fn newFn(x: Int) -> Int = x * 10\n\
                export fn a() -> Int {\n\
                \u{20}\u{20}/** @deprecated use newFn instead */\n\
                \u{20}\u{20}fn oldFn(x: Int) -> Int = x\n\
                \u{20}\u{20}oldFn(1)\n\
                }\n\
                export fn b() -> Int = oldFn(2)\n";
  let result =
    apply_migration("deprecated-replacements", source, FileKind::Tg).expect("known migration");
  assert!(!result.changed, "{}", result.output);
}

#[test]
fn deprecated_replacements_require_a_resolving_qualified_head() {
  // `missingNs.newFn` names nothing: the local `newFn` declaration
  // does not make the qualified head resolve.
  let missing = "/** @deprecated use missingNs.newFn instead */\n\
                 export fn oldFn(x: Int) -> Int = x\n\
                 export fn newFn(x: Int) -> Int = x\n\
                 export fn useIt() -> Int = oldFn(1)\n";
  let result =
    apply_migration("deprecated-replacements", missing, FileKind::Tg).expect("known migration");
  assert!(!result.changed, "{}", result.output);

  // An imported namespace head does resolve.
  let imported = "import * as ns from './ns.tg'\n\
                  /** @deprecated use ns.newFn instead */\n\
                  export fn oldFn(x: Int) -> Int = x\n\
                  export fn newFn(x: Int) -> Int = x\n\
                  export fn useIt() -> Int = oldFn(1)\n";
  let result =
    apply_migration("deprecated-replacements", imported, FileKind::Tg).expect("known migration");
  assert!(result.output.contains("= ns.newFn(1)"), "{}", result.output);
}

#[test]
fn deprecated_replacements_resolve_chains_in_one_run() {
  let source = "/** @deprecated use midFn instead */\n\
                export fn oldFn(x: Int) -> Int = x\n\
                /** @deprecated use newFn instead */\n\
                export fn midFn(x: Int) -> Int = x\n\
                export fn newFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = oldFn(1) + midFn(2)\n";
  let result =
    apply_migration("deprecated-replacements", source, FileKind::Tg).expect("known migration");
  assert!(
    result.output.contains("= newFn(1) + newFn(2)"),
    "{}",
    result.output
  );
  // Fixed point: a second run changes nothing further.
  let rerun = apply_migration("deprecated-replacements", &result.output, FileKind::Tg)
    .expect("known migration");
  assert!(!rerun.changed, "{}", rerun.output);
}

#[test]
fn deprecated_replacements_leave_cycles_alone() {
  let source = "/** @deprecated use bFn instead */\n\
                export fn aFn(x: Int) -> Int = x\n\
                /** @deprecated use aFn instead */\n\
                export fn bFn(x: Int) -> Int = x\n\
                export fn useIt() -> Int = aFn(1) + bFn(2)\n";
  let result =
    apply_migration("deprecated-replacements", source, FileKind::Tg).expect("known migration");
  assert!(!result.changed, "{}", result.output);
}

#[test]
fn deprecated_replacements_skip_calls_inside_the_replacement_chain() {
  // The replacement fn's own body must not be rewritten to call
  // itself (`newFn = newFn(x)` is silent infinite recursion): a call
  // lexically inside any fn on the callee's replacement chain
  // (deprecated name through its fixed point) stays, while plain
  // sites outside the chain still rewrite.
  let source = "/** @deprecated use newFn instead */\n\
                export fn oldFn(x: Int) -> Int = x + 1\n\
                /** New. */\n\
                export fn newFn(x: Int) -> Int = oldFn(x)\n\
                export fn useIt() -> Int = oldFn(1)\n";
  let result =
    apply_migration("deprecated-replacements", source, FileKind::Tg).expect("known migration");
  assert_eq!(result.edits, 1, "{}", result.output);
  assert!(
    result.output.contains("fn newFn(x: Int) -> Int = oldFn(x)"),
    "{}",
    result.output
  );
  assert!(result.output.contains("= newFn(1)"), "{}", result.output);

  // Chain `aFn -> bFn -> cFn`: a call to `aFn` inside `bFn` (a chain
  // member) stays; sites outside the chain jump straight to `cFn`.
  let chained = "/** @deprecated use bFn instead */\n\
                 export fn aFn(x: Int) -> Int = x\n\
                 /** @deprecated use cFn instead */\n\
                 export fn bFn(x: Int) -> Int = aFn(x)\n\
                 export fn cFn(x: Int) -> Int = x\n\
                 export fn useIt() -> Int = aFn(1) + bFn(2)\n";
  let result =
    apply_migration("deprecated-replacements", chained, FileKind::Tg).expect("known migration");
  assert!(
    result.output.contains("fn bFn(x: Int) -> Int = aFn(x)"),
    "{}",
    result.output
  );
  assert!(
    result.output.contains("= cFn(1) + cFn(2)"),
    "{}",
    result.output
  );
}

fn package_pair(declaring: &str, caller: &str) -> (String, String) {
  let sources = [
    (
      "portfolio.tg".to_owned(),
      declaring.to_owned(),
      FileKind::Tg,
    ),
    ("caller.tg".to_owned(), caller.to_owned(), FileKind::Tg),
  ];
  let results = apply_deprecated_replacements_package(&sources);
  (results[0].output.clone(), results[1].output.clone())
}

const DECLARING: &str = "/** @deprecated use computeFee instead */\n\
                         export fn legacyFee() -> Int = 1\n\
                         export fn computeFee() -> Int = 2\n";

#[test]
fn deprecated_cross_file_rewrites_import_and_calls() {
  let caller = "import { legacyFee } from './portfolio.tg'\n\
                export fn total() -> Int = legacyFee() + legacyFee()\n";
  let (declaring_out, caller_out) = package_pair(DECLARING, caller);
  assert_eq!(declaring_out, DECLARING, "declaring module untouched");
  assert_eq!(
    caller_out,
    "import { computeFee } from './portfolio.tg'\n\
     export fn total() -> Int = computeFee() + computeFee()\n"
  );

  // A same-file rewrite in the declaring module still applies in
  // package mode, and the importer's own same-file tags rewrite too.
  let declaring = format!("{DECLARING}export fn local() -> Int = legacyFee()\n");
  let caller_same = "export fn total() -> Int = computeFee()\n";
  let (declaring_out, caller_out) = package_pair(&declaring, caller_same);
  assert!(
    declaring_out.contains("export fn local() -> Int = computeFee()"),
    "{declaring_out}"
  );
  assert_eq!(caller_out, caller_same);
}

#[test]
fn deprecated_cross_file_shadow_and_reference_safety() {
  // A parameter-shadowed site keeps referring to the parameter; the
  // plain site and the import still rewrite.
  let caller = "import { legacyFee } from './portfolio.tg'\n\
                export fn byParam(legacyFee: Int) -> Int = legacyFee()\n\
                export fn plain() -> Int = legacyFee()\n";
  let (_, caller_out) = package_pair(DECLARING, caller);
  assert!(caller_out.contains("import { computeFee }"), "{caller_out}");
  assert!(
    caller_out.contains("byParam(legacyFee: Int) -> Int = legacyFee()"),
    "{caller_out}"
  );
  assert!(caller_out.contains("= computeFee()"), "{caller_out}");

  // Only shadowed sites: no call through the binding, no rewrite.
  let only_shadow = "import { legacyFee } from './portfolio.tg'\n\
                     export fn byParam(legacyFee: Int) -> Int = legacyFee()\n";
  let (_, out) = package_pair(DECLARING, only_shadow);
  assert_eq!(out, only_shadow, "{out}");

  // A non-call reference to the imported name strands if the import
  // is renamed, so the whole binding stays.
  let value_ref = "import { legacyFee } from './portfolio.tg'\n\
                   export fn getIt() -> Int = legacyFee\n\
                   export fn total() -> Int = legacyFee()\n";
  let (_, out) = package_pair(DECLARING, value_ref);
  assert_eq!(out, value_ref, "{out}");

  // An aliased import is never rewritten (the alias would keep
  // naming the old import if only the specifier changed).
  let aliased = "import { legacyFee as oldFee } from './portfolio.tg'\n\
                 export fn total() -> Int = oldFee()\n";
  let (_, out) = package_pair(DECLARING, aliased);
  assert_eq!(out, aliased, "{out}");
}

#[test]
fn deprecated_cross_file_needs_exported_unbound_replacement() {
  let caller = "import { legacyFee } from './portfolio.tg'\n\
                export fn total() -> Int = legacyFee()\n";

  // The replacement is not exported from the declaring module, so
  // the caller cannot import it.
  let unexported = "/** @deprecated use computeFee instead */\n\
                    export fn legacyFee() -> Int = 1\n\
                    fn computeFee() -> Int = 2\n";
  let (_, out) = package_pair(unexported, caller);
  assert_eq!(out, caller, "{out}");

  // The replacement name is already bound in the caller.
  let colliding = "import { legacyFee } from './portfolio.tg'\n\
                   export fn computeFee() -> Int = 3\n\
                   export fn total() -> Int = legacyFee()\n";
  let (_, out) = package_pair(DECLARING, colliding);
  assert_eq!(out, colliding, "{out}");

  // A chain through another deprecated name in the declaring module
  // resolves to the final replacement in one run.
  let chained = "/** @deprecated use midFee instead */\n\
                 export fn legacyFee() -> Int = 1\n\
                 /** @deprecated use computeFee instead */\n\
                 export fn midFee() -> Int = 2\n\
                 export fn computeFee() -> Int = 3\n";
  let (_, out) = package_pair(chained, caller);
  assert_eq!(
    out,
    "import { computeFee } from './portfolio.tg'\n\
     export fn total() -> Int = computeFee()\n",
    "{out}"
  );
}

#[test]
fn unknown_migration_is_none() {
  assert!(apply_migration("nope", "let x = 1\n", FileKind::Tg).is_none());
}

#[test]
fn syntax_regression_flags_output_that_no_longer_parses() {
  let source = "fn f(foo: Option<Int>) -> Int {\n  let v = foo.unwrap()\n  v\n}\n";
  let broken = "fn f(foo: Option<Int>) -> Int {\n  unwrap(let v = foo)\n  v\n}\n";
  let rendered = syntax_regression("a.tg", source, broken, FileKind::Tg).expect("a regression");
  assert!(rendered.contains("a.tg:2:"), "{rendered}");

  let renamed = "fn f(bar: Option<Int>) -> Int {\n  let v = bar.unwrap()\n  v\n}\n";
  assert_eq!(
    syntax_regression("a.tg", source, renamed, FileKind::Tg),
    None
  );
}

#[test]
fn syntax_regression_allows_a_migration_that_removes_diagnostics() {
  // A double-quoted string is a syntax diagnostic; the quote migration
  // removes it, and must not be refused for the input's own errors.
  let source = "fn f() -> String = \"hi\"\n";
  let output = apply_migration("double-quotes-to-single", source, FileKind::Tg)
    .expect("known migration")
    .output;
  assert_eq!(
    syntax_regression("a.tg", source, &output, FileKind::Tg),
    None
  );
  assert_eq!(
    syntax_regression("a.tg", source, source, FileKind::Tg),
    None
  );
}

#[test]
fn syntax_regression_flags_a_new_diagnostic_even_when_the_count_drops() {
  // `#76` repro shape: two double-quote diagnostics in, one
  // *different* diagnostic out (`\u\{41}` is an invalid unicode
  // escape). Comparing counts passes this; comparing the diagnostic
  // multiset (code + message) must not.
  let source = "fn f() -> String = \"hi\"\nfn g() -> String = \"u\\u{41}\"\n";
  let broken = "fn f() -> String = 'hi'\nfn g() -> String = 'u\\u\\{41}'\n";
  let rendered =
    syntax_regression("a.tg", source, broken, FileKind::Tg).expect("a new diagnostic regresses");
  assert!(rendered.contains("unicode"), "{rendered}");
}
