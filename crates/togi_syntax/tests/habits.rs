//! Habit diagnostics (ADR-0008): applying every fix attached to a habit
//! fixture's diagnostics must yield a file that parses with no diagnostics.
//! Habits with no mechanical fix (`impl` blocks, `class`, `as` casts) are
//! covered by their err-fixture snapshots instead, and asserted fix-free here.

use std::{fs, path::PathBuf};

use togi_syntax::{AstNode, FileKind, SyntaxDiagnostic, TextRange, TogiSyntaxKind, parse};

/// Fixtures whose diagnostics carry machine-applicable fixes.
const FIXABLE: &[&str] = &[
  "habit_export_local_fn.tg",
  "habit_fn_closure.tg",
  "habit_pipe_closure.tg",
  "habit_arrow_record_body.tg",
  "habit_backtick_template.tg",
  "habit_double_quoted.tg",
  "habit_pub.tg",
  "habit_import_type.tg",
  "habit_export_type_star.tg",
  "habit_semicolons.tg",
  "effect_row_comma.tg",
  "habit_record_dotdot_spread.tg",
  "habit_brace_dotdot_spread.tg",
  "habit_struct_literal_header.tg",
  "habit_attribute_equals.tg",
  "habit_async_fn.tg",
  "habit_async_arrow.tg",
  "habit_new_dotted_turbofish.tg",
  "habit_await_prefix.tg",
  "habit_try_prefix.tg",
  "habit_return_type_colon.tg",
  "habit_const_var.tg",
  "habit_loop.tg",
  "habit_for_of.tg",
  "habit_ternary.tg",
  "habit_turbofish.tg",
  "habit_paren_fields.tg",
  "habit_arm_record.tg",
  "habit_types.tg",
  "habit_at_test.tg",
  "habit_effect_comma_alias.tg",
  "habit_template_dollar.tg",
  "habit_unary_power.tg",
  "habit_strict_equality.tg",
  "habit_throw.tg",
  "habit_null_value.tg",
  "habit_none_compare.tg",
  "habit_fn_record_body.tg",
  "habit_method_shorthand.tg",
  "habit_paren_pattern_fields.tg",
  "habit_paren_construction.tg",
  "habit_regex_literal.tg",
  "habit_type_semicolon_fields.tg",
  "habit_record_newline_fields.tg",
  "brace_in_string_json.tg",
  "brace_in_string_empty.tg",
  "brace_in_string_css.tg",
  "brace_in_string_second.tg",
  "brace_in_string_escaped.tg",
];

/// Fixtures diagnosed without a fix: the diagnostic says what to write
/// instead, but no single textual edit is always right.
const UNFIXABLE: &[&str] = &[
  "habit_impl_block.tg",
  "habit_class.tg",
  "habit_as_cast.tg",
  "habit_interface.tg",
  "habit_for_c_style.tg",
  "habit_optional_chain.tg",
  "habit_template_brace.tg",
  "habit_leading_operator.tg",
  "habit_leading_operator_last.tg",
  "habit_return_newline.tg",
  "habit_nullish.tg",
  "habit_switch.tg",
  "habit_typeof.tg",
  "habit_default_optional_parameters.tg",
  "habit_assignment_expression.tg",
  "habit_record_statements.tg",
];

fn fixture(name: &str) -> (PathBuf, String, FileKind) {
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    .join("tests/fixtures/err")
    .join(name);
  let source = fs::read_to_string(&path).unwrap();
  let kind = path
    .extension()
    .and_then(|it| it.to_str())
    .and_then(FileKind::from_extension)
    .unwrap();
  (path, source, kind)
}

/// Applies every fix edit in `source`, checking the edits are in-bounds and
/// do not overlap.
fn apply_all_fixes(source: &str, ranges: &[(TextRange, String)]) -> String {
  let mut edits: Vec<(usize, usize, &str)> = ranges
    .iter()
    .map(|(range, replacement)| {
      (
        usize::from(range.start()),
        usize::from(range.end()),
        replacement.as_str(),
      )
    })
    .collect();
  edits.sort_unstable();
  for window in edits.windows(2) {
    assert!(window[0].1 <= window[1].0, "fix edits overlap: {edits:?}");
  }
  let mut fixed = source.to_owned();
  for (start, end, replacement) in edits.into_iter().rev() {
    fixed.replace_range(start .. end, replacement);
  }
  fixed
}

#[test]
fn applying_every_fix_yields_a_clean_parse() {
  for name in FIXABLE {
    let (path, source, kind) = fixture(name);
    let parsed = parse(&source, kind);
    assert!(
      parsed.has_errors(),
      "{} should not parse cleanly",
      path.display()
    );
    let edits: Vec<(TextRange, String)> = parsed
      .diagnostics()
      .iter()
      .flat_map(|diagnostic| diagnostic.fixes().iter())
      .flat_map(|fix| fix.edits.iter())
      .map(|edit| (edit.range, edit.replacement.clone()))
      .collect();
    assert!(!edits.is_empty(), "{} carries no fixes", path.display());
    let fixed = apply_all_fixes(&source, &edits);
    let reparsed = parse(&fixed, kind);
    assert!(
      !reparsed.has_errors(),
      "{} after applying fixes:\n{fixed}\n{}",
      path.display(),
      reparsed
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.render("fixed", &fixed))
        .collect::<String>()
    );
  }
}

/// Q-2: the double-quote fix must escape literal braces, or the
/// converted single-quoted string would interpolate `{name}`.
#[test]
fn double_quote_fix_escapes_braces() {
  let source = "let a = \"literal {name} here\"\n";
  let parsed = parse(source, FileKind::Tg);
  let edits: Vec<(TextRange, String)> = parsed
    .diagnostics()
    .iter()
    .flat_map(|diagnostic| diagnostic.fixes().iter())
    .flat_map(|fix| fix.edits.iter())
    .map(|edit| (edit.range, edit.replacement.clone()))
    .collect();
  let fixed = apply_all_fixes(source, &edits);
  assert_eq!(fixed, "let a = 'literal \\{name} here'\n");
  let reparsed = parse(&fixed, FileKind::Tg);
  assert!(
    !reparsed.has_errors(),
    "fixed text must parse cleanly: {fixed}"
  );
}

/// A missing `}` in the first function must not cascade: the items after it
/// still parse as items (the err-fixture snapshot shows the same tree).
#[test]
fn missing_close_brace_still_parses_later_items() {
  let (_, source, kind) = fixture("missing_close_brace.tg");
  let parsed = parse(&source, kind);
  assert!(parsed.has_errors());
  let items = parsed.tree().items();
  let mut kinds = Vec::new();
  for item in &items {
    kinds.push(item.syntax().kind());
  }
  assert_eq!(kinds, vec![TogiSyntaxKind::TOGI_FN_DECLARATION; 3]);
}

/// G3d: equality against a bare `None` (either side, either
/// operator) is `togi/habit-none-compare` suggesting the predicate
/// guards; a match-arm `None` pattern is unaffected.
#[test]
fn none_equality_is_a_habit_but_match_patterns_are_not() {
  for (source, suggestion) in [
    ("let a = x != None\n", "x.isSome()"),
    ("let a = None == x\n", "x.isNone()"),
    ("let a = x == None\n", "x.isNone()"),
  ] {
    let parsed = parse(source, FileKind::Tg);
    let rendered: String = parsed
      .diagnostics()
      .iter()
      .map(|diagnostic| diagnostic.render("t", source))
      .collect();
    assert!(
      parsed
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code() == "togi/habit-none-compare")
        && rendered.contains(suggestion),
      "{source}: {rendered}"
    );
  }
  let parsed = parse(
    "fn f(x: Option<Int>) = match x { Some(v) => v, None => 0 }\n",
    FileKind::Tg,
  );
  assert!(
    !parsed.has_errors(),
    "match-arm `None` pattern must stay clean: {:?}",
    parsed.diagnostics()
  );
}

/// S20 `sh_b1`: a match-arm guard ending in a bare identifier
/// (`v if v > limit => …`) must not swallow the arm's `=>` as an
/// arrow-closure parameter.
#[test]
fn match_arm_guard_ending_in_bare_ident_parses_clean() {
  let source = "fn size(n: Int, limit: Int) -> String = match n {\n  v if v > limit => 'big',\n  _ => 'small',\n}\n";
  let parsed = parse(source, FileKind::Tg);
  assert!(
    !parsed.has_errors(),
    "guard shape must parse clean: {:?}",
    parsed
      .diagnostics()
      .iter()
      .map(|d| d.message().to_owned())
      .collect::<Vec<_>>()
  );
}

/// The guard suppression is scoped to the guard's own operators: a
/// bare guard identifier (alone, negated, or piped into) still leaves
/// the arm's `=>` in place, while a closure inside the guard's call
/// arguments parses normally.
#[test]
fn match_arm_guard_bare_ident_shapes_parse_clean() {
  for source in [
    "fn f(n: Int, ready: Bool) -> String = match n {\n  v if ready => 'on',\n  _ => 'off',\n}\n",
    "fn f(n: Int, ready: Bool) -> String = match n {\n  v if !ready => 'off',\n  _ => 'on',\n}\n",
    "fn f(n: Int) -> String = match n {\n  v if v |> is_big => 'big',\n  _ => 'small',\n}\n",
    "fn f(ns) -> String = match ns {\n  v if v.any(x => x > 0) => 'some',\n  _ => 'none',\n}\n",
  ] {
    let parsed = parse(source, FileKind::Tg);
    assert!(
      !parsed.has_errors(),
      "{source}: {:?}",
      parsed
        .diagnostics()
        .iter()
        .map(|d| d.message().to_owned())
        .collect::<Vec<_>>()
    );
  }
}

/// A bare-ident arrow as a pipe's right operand (`1 |> a => …`) is a
/// closure: the operand parses above the pipe's binding power, so a
/// power-based gate (the first S20 attempt) rejected it.
#[test]
fn pipe_into_bare_ident_arrow_parses_clean() {
  for source in [
    "fn f() -> Int = 1 |> a => a + 1\n",
    "fn f() -> Int {\n  console.log(1 |> a => a + 1 |> b => b * 10)\n  0\n}\n",
    "let nested = x => y => x + y\n",
    "fn g() = [1, 2, 3].map(x => x * 2)\n",
  ] {
    let parsed = parse(source, FileKind::Tg);
    assert!(
      !parsed.has_errors(),
      "{source}: {:?}",
      parsed
        .diagnostics()
        .iter()
        .map(|d| d.message().to_owned())
        .collect::<Vec<_>>()
    );
  }
}

/// S20 `sh_b3`/`sh_b4`: comparisons whose later `>` is followed by `(`
/// are not a missing turbofish — the scan must not cross `&&` (or a
/// following statement) looking for the closing `>`.
#[test]
fn comparisons_before_parenthesized_operand_are_not_turbofish() {
  for source in [
    "fn inRange(a: Int, b: Int, c: Int, d: Int) -> Bool = a < b && c > (d)\n",
    "fn g(a: Int, b: Int, c: Int, d: Int) -> Bool {\n  let ok = a < b\n  let t = c > (d)\n  ok && t\n}\n",
  ] {
    let parsed = parse(source, FileKind::Tg);
    assert!(
      !parsed.has_errors(),
      "{source}: {:?}",
      parsed
        .diagnostics()
        .iter()
        .map(|d| d.message().to_owned())
        .collect::<Vec<_>>()
    );
  }
  // The true positive still fires: `id<Int>(3)` without `::`.
  let parsed = parse("let a = id<Int>(3)\n", FileKind::Tg);
  assert!(
    parsed
      .diagnostics()
      .iter()
      .any(|d| d.code() == "togi/habit-turbofish"),
    "missing-turbofish habit must still fire: {:?}",
    parsed.diagnostics()
  );
}

/// #14: a tagged template (a tag followed by a backtick string) gets
/// the dedicated habit
/// diagnostic, not the generic line-break error; plain togi strings and
/// plain backtick strings keep their existing behavior.
#[test]
fn tagged_template_is_a_habit_not_a_line_break_error() {
  for source in [
    "let s = css`color:red;`\n",
    "let s = css`color:${c};`\n",
    "let s = ns.css`color:red;`\n",
    "fn f() = css`color:red;`\n",
  ] {
    let parsed = parse(source, FileKind::Tg);
    let rendered: String = parsed
      .diagnostics()
      .iter()
      .map(|diagnostic| diagnostic.render("t", source))
      .collect();
    assert!(
      parsed
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code() == "togi/habit-tagged-template"),
      "{source}: {rendered}"
    );
    assert!(
      !rendered.contains("expected a line break after the statement"),
      "{source}: {rendered}"
    );
    assert!(
      rendered.contains("css({") || rendered.contains("ns.css({"),
      "{source}: {rendered}"
    );
  }
  // Plain togi templates still parse clean, and a plain backtick string
  // still gets the string-quote habit.
  let parsed = parse("let s = 'color: {c}'\n", FileKind::Tg);
  assert!(
    !parsed.has_errors(),
    "plain togi template must stay clean: {:?}",
    parsed
      .diagnostics()
      .iter()
      .map(|d| d.message().to_owned())
      .collect::<Vec<_>>()
  );
  let parsed = parse("let s = `color:red;`\n", FileKind::Tg);
  assert!(
    parsed
      .diagnostics()
      .iter()
      .any(|d| d.code() == "togi/habit-string-quote"),
    "plain backtick string keeps habit-string-quote: {:?}",
    parsed.diagnostics()
  );
}

/// An async arrow (`async () => …`, bare or IIFE-shaped) is the one
/// `togi/habit-async` diagnostic, with no syntax cascade from the `=>`;
/// a call to (or a closure parameter named) `async` stays clean.
#[test]
fn async_arrow_is_a_habit_not_a_cascade() {
  for source in [
    "export fn f() -> Int {\n  (async () => {\n    1\n  })()\n}\n",
    "let f = async () => 1\n",
    "let f = async (x) => x + 1\n",
    "let f = async x => x + 1\n",
  ] {
    let parsed = parse(source, FileKind::Tg);
    let codes: Vec<&str> = parsed
      .diagnostics()
      .iter()
      .map(SyntaxDiagnostic::code)
      .collect();
    assert_eq!(
      codes,
      vec!["togi/habit-async"],
      "{source}: {:?}",
      parsed.diagnostics()
    );
    let rendered: String = parsed
      .diagnostics()
      .iter()
      .map(|diagnostic| diagnostic.render("t", source))
      .collect();
    assert!(
      rendered.contains("with Async") && rendered.contains(".await"),
      "{source}: {rendered}"
    );
  }
  for source in ["let g = async()\n", "let h = async => 1\n"] {
    let parsed = parse(source, FileKind::Tg);
    assert!(
      !parsed.has_errors(),
      "{source}: {:?}",
      parsed
        .diagnostics()
        .iter()
        .map(|d| d.message().to_owned())
        .collect::<Vec<_>>()
    );
  }
}

/// After `new` there is no comparison reading, so a dotted type name
/// in the type arguments of a constructor callee is a missing
/// turbofish; the same shape in a plain comparison stays a comparison.
#[test]
fn new_with_dotted_type_arguments_is_a_turbofish_habit() {
  for source in [
    "export fn f() -> String with Async + Js {\n  return new Promise<http.Server>((resolve) => {\n    resolve('x')\n  }).await\n}\n",
    "let p = new Promise<String>((resolve) => resolve('x'))\n",
    "let m = new THREE.Mesh<String>()\n",
  ] {
    let parsed = parse(source, FileKind::Tg);
    let codes: Vec<&str> = parsed
      .diagnostics()
      .iter()
      .map(SyntaxDiagnostic::code)
      .collect();
    assert_eq!(
      codes,
      vec!["togi/habit-turbofish"],
      "{source}: {:?}",
      parsed.diagnostics()
    );
  }
  let parsed = parse(
    "fn g(a: Int, b: Int, c: Int, d: Int) -> Bool = a < b.c > (d)\n",
    FileKind::Tg,
  );
  assert!(
    !parsed.has_errors(),
    "comparison shape must stay clean: {:?}",
    parsed
      .diagnostics()
      .iter()
      .map(|d| d.message().to_owned())
      .collect::<Vec<_>>()
  );
}

#[test]
fn unfixable_habits_carry_no_fix() {
  for name in UNFIXABLE {
    let (path, source, kind) = fixture(name);
    let parsed = parse(&source, kind);
    assert!(
      parsed.has_errors(),
      "{} should be diagnosed",
      path.display()
    );
    for diagnostic in parsed.diagnostics() {
      assert!(
        diagnostic.fixes().is_empty(),
        "{}: {:?}",
        path.display(),
        diagnostic.message()
      );
    }
  }
}
