//! Formatter tests: canonical style snapshots plus round-trip and
//! idempotency over every parse-ok and runnable compiler fixture.

use std::path::{Path, PathBuf};

use sumu_fmt::format_source;
use togi_syntax::{FileKind, parse};

fn fmt(source: &str) -> String {
  format_source(source, FileKind::Tg).expect("fixture should format")
}

fn fmt_tgx(source: &str) -> String {
  format_source(source, FileKind::Tgx).expect("fixture should format")
}

#[test]
fn fn_decl_no_space_before_paren_and_indent() {
  let source = "fn   double( x:Int )->Int=x*2\nfn label(x: Int) {\nlet doubled = double(x)\n`result ${doubled}`\n}\n";
  let expected = "fn double(x: Int) -> Int = x * 2\nfn label(x: Int) {\n  let doubled = double(x)\n  `result ${doubled}`\n}\n";
  assert_eq!(fmt(source), expected);
}

#[test]
fn effect_operation_rows_are_kept() {
  // ADR-0016: `with Async` / `with Js` on an operation survives
  // formatting, on `fn` and `ctl` operations alike.
  let source = "effect Http{fn get(url:String)->String with Async\nfn send(url:String)->()with Async+Js\nctl flush()->Never with Async}\n";
  let expected = "effect Http {\n  fn get(url: String) -> String with Async\n  fn send(url: String) -> () with Async + Js\n  ctl flush() -> Never with Async\n}\n";
  assert_eq!(fmt(source), expected);
  assert_eq!(fmt(&fmt(source)), expected, "formatting is idempotent");
}

#[test]
fn generic_parameter_bounds_are_spaced() {
  let source = "fn contains<T:Eq>(xs:Array<T>,x:T)->Bool=true\n\
                fn maxOf<T:Eq+Ord,U:Hash+Inspect>(xs:Array<T>)=xs[0]\n";
  let expected = "fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = true\n\
                  fn maxOf<T: Eq + Ord, U: Hash + Inspect>(xs: Array<T>) = xs[0]\n";
  assert_eq!(fmt(source), expected);
  assert_eq!(fmt(&fmt(source)), expected, "formatting is idempotent");
}

#[test]
fn method_receiver_bounds_are_spaced() {
  let source = "fn Bag<T:Eq+Ord>::describe(self)->String='x'\n\
                fn Pair<A:Eq+Ord,B:Hash>::check(self)->Bool=true\n";
  let expected = "fn Bag<T: Eq + Ord>::describe(self) -> String = 'x'\n\
                  fn Pair<A: Eq + Ord, B: Hash>::check(self) -> Bool = true\n";
  assert_eq!(fmt(source), expected);
  assert_eq!(fmt(&fmt(source)), expected, "formatting is idempotent");
}

#[test]
fn else_joins_closing_brace() {
  let source = "fn sign(x: Int) {\n  if x > 0 {\n    'p'\n  }\n  else if x == 0 {\n    'z'\n  }\n  else {\n    'n'\n  }\n}\n";
  let expected = "fn sign(x: Int) {\n  if x > 0 {\n    'p'\n  } else if x == 0 {\n    'z'\n  } else {\n    'n'\n  }\n}\n";
  assert_eq!(fmt(source), expected);
}

#[test]
fn multiline_list_gets_trailing_comma_single_line_does_not() {
  let multi = fmt("let xs = [\n1,\n2\n]\nlet ys = [1, 2,]\n");
  assert_eq!(multi, "let xs = [\n  1,\n  2,\n]\nlet ys = [1, 2]\n");
}

#[test]
fn struct_fields_multiline_trailing_comma() {
  let source = "struct Point {\n  x: Number,\n  y: Number\n}\n";
  let expected = "struct Point {\n  x: Number,\n  y: Number,\n}\n";
  assert_eq!(fmt(source), expected);
}

#[test]
fn match_arms_newline_separated_without_commas_when_multiline() {
  let source = "fn sign(x: Int) = match x {\n  0 => 'zero',\n  _ => 'other',\n}\n";
  let expected = "fn sign(x: Int) = match x {\n  0 => 'zero'\n  _ => 'other'\n}\n";
  assert_eq!(fmt(source), expected);
}

#[test]
fn match_arms_single_line_keep_commas() {
  let source = "console.log(match 2 { 1 => 'one', _ => 'many' })\n";
  assert_eq!(fmt(source), source);
}

#[test]
fn handle_arms_multiline_without_commas() {
  let source = "fn run() =\n  handle go() {\n    abort(reason) => Err(reason),\n    return(value) => Ok(value),\n  }\n";
  let out = fmt(source);
  assert!(out.contains("abort(reason) => Err(reason)\n"), "{out}");
  assert!(out.contains("return(value) => Ok(value)\n"), "{out}");
}

#[test]
fn comments_on_dropped_match_arm_commas_preserved() {
  // F-0 repro: leading comments of a dropped multiline-arm comma were
  // deleted silently. They are re-emitted at a valid position (block
  // comment trails the previous arm; a line comment keeps its own
  // arm-level line) and the result is idempotent.
  let source = "fn f(a: Int, b: Int) -> Int = match a {\n  1 => a\n  /* lead */ , 2 => b // t\n  // own line\n  , _ => 0\n}\n";
  let expected = "fn f(a: Int, b: Int) -> Int = match a {\n  1 => a /* lead */\n  2 => b // t\n  // own line\n  _ => 0\n}\n";
  let out = assert_idempotent(source, FileKind::Tg);
  assert_eq!(out, expected);
  for comment in ["/* lead */", "// t", "// own line"] {
    assert!(out.contains(comment), "{out}");
  }
}

#[test]
fn comments_around_dropped_commas_survive_variants() {
  // Trailing line/block comments of a dropped comma, a leading block
  // comment on its own line, and a leading line comment with no
  // preceding trailing comment.
  for (source, kept) in [
    (
      "fn f(a: Int) = match a {\n  1 => a, // after\n  _ => 0,\n}\n",
      "// after",
    ),
    (
      "fn f(a: Int) = match a {\n  1 => a, /* after */ 2 => a + 1\n  _ => 0,\n}\n",
      "/* after */",
    ),
    (
      "fn f(a: Int) = match a {\n  1 => a\n  /* own */\n  , _ => 0\n}\n",
      "/* own */",
    ),
    (
      "fn f(a: Int) = match a {\n  1 => a\n  // own line\n  , _ => 0\n}\n",
      "// own line",
    ),
  ] {
    let out = assert_idempotent(source, FileKind::Tg);
    assert!(out.contains(kept), "{source} -> {out}");
    assert!(!out.contains(",\n  _"), "{out}");
  }
}

#[test]
fn jsx_adjacent_expression_children_stay_glued() {
  // F-1: `{a}{b}` was refused because a space re-parsed as JSX text.
  let source = "fn view(a: String, b: String) = <p>{a}{b}</p>\n";
  let out = assert_idempotent(source, FileKind::Tgx);
  assert_eq!(out, source);
}

#[test]
fn jsx_line_comments_and_expr_after_text_keep_indent_stack() {
  // P0#8: the JSX-text branch returned without pushing the `{`
  // opener, so the matching `}` dedented to column 0. A `//`
  // comment trailing that `{` must also not swallow the tokens
  // after it.
  let source = "fn view(a) {\n  <div>hi {\n    a\n  }</div>\n}\n";
  assert_eq!(assert_idempotent(source, FileKind::Tgx), source);

  let source = "fn view(a) {\n  <div>hi { // c\n    a\n  }</div>\n}\n";
  let out = assert_idempotent(source, FileKind::Tgx);
  assert_eq!(out, source);

  // `//` before an `{expr}` child and before the closing tag: the
  // comment, the expression and the closing tag all survive.
  let source = "fn view(a) = <div>\n  // c\n  {a}\n</div>\n";
  let out = assert_idempotent(source, FileKind::Tgx);
  assert!(out.contains("// c\n  {a}\n"), "{out}");
  assert!(out.contains("</div>"), "{out}");

  let source = "fn view(a) = <div>{a}\n  // c\n</div>\n";
  let out = assert_idempotent(source, FileKind::Tgx);
  assert!(out.contains("// c\n</div>"), "{out}");
}

#[test]
fn line_comment_before_closer_or_else_breaks_instead_of_refusing() {
  // F-2: a closer/`else` glued onto a line comment was swallowed.
  let out = assert_idempotent(
    "fn f(t: Bool) {\n  let c = if t { 1 } // lc\n  else { 2 }\n  c\n}\n",
    FileKind::Tg,
  );
  assert!(out.contains("// lc\n"), "{out}");
  assert!(out.contains("else { 2 }"), "{out}");

  let out = assert_idempotent("fn f() {\n  let c = [ // lc\n  ]\n  c\n}\n", FileKind::Tg);
  assert!(out.contains("[ // lc\n"), "{out}");
  assert!(out.contains("\n  ]\n"), "{out}");
}

#[test]
fn trailing_line_comment_after_call_does_not_explode_it() {
  // F-3: the closer's trailing comment forced the call multiline.
  let source = "fn f(x: Int) -> Int {\n  let y = g(x) // c\n  (x)\n  y\n}\n";
  let out = assert_idempotent(source, FileKind::Tg);
  assert!(out.contains("let y = g(x) // c\n"), "{out}");
}

#[test]
fn chains_and_pipes_continuation_indent() {
  let source = "fn f(users) {\n  users\n.filter(u => u.active)\n.map(u => u.name)\n}\n";
  let out = fmt(source);
  assert!(out.contains("\n    .filter(u => u.active)\n"), "{out}");
  assert!(out.contains("\n    .map(u => u.name)\n"), "{out}");
  let piped = fmt("fn g(xs) {\n  xs\n|> map(f)\n|> fold(0, add)\n}\n");
  assert!(piped.contains("\n    |> map(f)\n"), "{piped}");
  assert!(piped.contains("\n    |> fold(0, add)\n"), "{piped}");
}

#[test]
fn comments_and_blank_lines_preserved_collapsed() {
  let source = "// head\n\n\n\nfn f() = 1 // tail\n\n\nlet x = 2\n";
  let out = fmt(source);
  assert!(out.starts_with("// head\n\nfn f() = 1 // tail\n"), "{out}");
  assert!(out.contains("\n\nlet x = 2\n"), "{out}");
  assert!(!out.contains("\n\n\n"), "{out}");
}

#[test]
fn tsdoc_preserved() {
  let source = "/** Says hello.\n *\n * @example\n * ```\n * greet('Ada')\n * ```\n */\nfn greet(name: String) = `hi ${name}`\n";
  assert_eq!(fmt(source), source);
}

#[test]
fn strings_verbatim() {
  let source = "let a = `it's ${fine}`\nlet b = `raw ${x} \\\\n`\nlet c = \"not togi\"\n";
  // double-quoted is not togi syntax; only the togi lines are checked here
  let _ = source;
  let src = "let a = 'it\\'s'\nlet b = `raw ${x}`\nlet c = `\nmulti`\n";
  let out = fmt(src);
  assert!(out.contains("let a = 'it\\'s'\n"), "{out}");
  assert!(out.contains("let b = `raw ${x}`\n"), "{out}");
  assert!(out.contains("`\nmulti`"), "{out}");
}

#[test]
fn long_call_arguments_break_with_trailing_comma() {
  let source = "fn f() = someFunction(argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFourX)\n";
  let out = fmt(source);
  assert!(out.contains("someFunction(\n"), "{out}");
  assert!(out.contains("argumentNumberFourX,\n)"), "{out}");
}

#[test]
fn measured_params_not_pulled_open_by_following_body() {
  // F2: a long following body/return type on the same line must not
  // expand a parameter list that itself fits (the printer-region
  // pull-back this replaces), and the result is idempotent.
  let tgx = "fn view(a) = <div title=`${aaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`>x</div>\n";
  assert_eq!(assert_idempotent(tgx, FileKind::Tgx), tgx);

  let source = "fn f(idx, total, joined, hasNeg, allPos, first, last, trimmed, replaced, repeated, sub) = `${idx} ${total} ${joined} ${hasNeg} ${allPos} ${first} ${last} ${trimmed} ${replaced} ${repeated} ${sub}`\n";
  let out = assert_idempotent(source, FileKind::Tg);
  assert!(out.starts_with("fn f(idx, total,"), "{out}");
  assert!(out.contains("sub) = `"), "{out}");

  // Parameters that genuinely overflow still expand with a trailing
  // comma, exactly once (idempotent).
  let long = "fn f(argumentNumberOne: Int, argumentNumberTwo: Int, argumentNumberThree: Int, argumentNumberFour: Int) -> Int = argumentNumberOne\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(out.contains("argumentNumberOne: Int,\n"), "{out}");
  assert!(out.contains("argumentNumberFour: Int,\n) -> Int"), "{out}");
}

#[test]
fn measured_arrays_expand_only_when_they_overflow() {
  // The array fits on its line even though following text overflows:
  // only the following text breaks (at its own points), the array
  // stays flat.
  let source = "let xs = [1, 2, 3] |> map(x => x + argumentNumberOne + argumentNumberTwo + argumentNumberThree)\n";
  let out = assert_idempotent(source, FileKind::Tg);
  assert!(out.contains("[1, 2, 3]"), "{out}");

  // An array that itself crosses the width expands with a trailing
  // comma, idempotently; a fitting nested array inside an expanding
  // call stays flat where it fits.
  let long = "let xs = [argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFour, argumentNumberFive]\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(out.contains("[\n  argumentNumberOne,\n"), "{out}");
  assert!(out.contains("argumentNumberFive,\n]\n"), "{out}");

  let nested = "fn f() = wrap([argumentNumberOne, argumentNumberTwo], argumentNumberThree, argumentNumberFour, argumentNumberFive)\n";
  let out = assert_idempotent(nested, FileKind::Tg);
  assert!(
    out.contains("[argumentNumberOne, argumentNumberTwo]"),
    "{out}"
  );
}

#[test]
fn measured_records_expand_only_when_they_overflow() {
  // A short record stays flat before a long following expression.
  let source = "let p = { x: 1, y: 2 } |> moveBy(argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFour)\n";
  let out = assert_idempotent(source, FileKind::Tg);
  assert!(out.contains("{ x: 1, y: 2 }"), "{out}");

  let long = "let p = { argumentNumberOne: valueNumberOne, argumentNumberTwo: valueNumberTwo, argumentNumberThree: valueThree }\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(
    out.contains("{\n  argumentNumberOne: valueNumberOne,\n"),
    "{out}"
  );
  assert!(
    out.contains("argumentNumberThree: valueThree,\n}\n"),
    "{out}"
  );
}

#[test]
fn measured_tuples_expand_only_when_they_overflow() {
  // A one-element tuple keeps its comma when flat.
  assert_eq!(fmt("let t = (x,)\n"), "let t = (x,)\n");
  let long = "let t = (argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFour, argumentNumberFive)\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(out.contains("(\n  argumentNumberOne,\n"), "{out}");
  assert!(out.contains("argumentNumberFive,\n)\n"), "{out}");
}

#[test]
fn measured_imports_expand_only_when_they_overflow() {
  assert_eq!(
    fmt("import { alpha, beta } from './mod.tg'\n"),
    "import { alpha, beta } from './mod.tg'\n"
  );
  let long = "import { argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFour, argumentNumberFive } from './mod.tg'\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(out.contains("{\n  argumentNumberOne,\n"), "{out}");
  assert!(out.contains("argumentNumberFive,\n}"), "{out}");
}

#[test]
fn measured_fn_type_params_expand_only_on_overflow() {
  assert_eq!(
    fmt("type F = fn(Int, String) -> Bool\n"),
    "type F = fn(Int, String) -> Bool\n"
  );
  let long = "type F = fn(argumentNumberOneType, argumentNumberTwoType, argumentNumberThreeType, argumentNumberFour) -> Bool\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(out.contains("argumentNumberOneType,\n"), "{out}");
  assert!(out.contains("argumentNumberFour,\n)"), "{out}");
}

#[test]
fn measured_blocks_expand_only_when_they_overflow() {
  // Single-statement block that fits stays on one line.
  let source = "fn f() { compute(x) }\n";
  assert_eq!(assert_idempotent(source, FileKind::Tg), source);

  // A single statement that crosses the width expands the block.
  let long = "fn f() { argumentNumberOne + argumentNumberTwo + argumentNumberThree + argumentNumberFour + argumentX }\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(out.contains("{\n"), "{out}");
  assert!(out.contains("argumentNumberOne +"), "{out}");
}

#[test]
fn measured_arms_expand_only_when_they_overflow() {
  // Arms that fit stay on one line with their commas, even inside a
  // longer following expression.
  let fits = "fn f(part) = wrap(part => match part { Summary { text } => text, Text(_) => '' })\n";
  let out = assert_idempotent(fits, FileKind::Tg);
  assert!(
    out.contains("match part { Summary { text } => text, Text(_) => '' }"),
    "{out}"
  );

  // Arms that overflow expand newline-separated, commas dropped.
  let long = "fn f(v) = match v { ArgumentNumberOne => someLongResultValueOne, ArgumentNumberTwo => someLongResultValueTwo, _ => fallbackValue }\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(
    out.contains("ArgumentNumberOne => someLongResultValueOne\n"),
    "{out}"
  );
  assert!(out.contains("_ => fallbackValue\n"), "{out}");
  assert!(!out.contains("someLongResultValueOne,"), "{out}");
}

#[test]
fn measured_op_lists_expand_only_when_they_overflow() {
  let fits = "effect Abort { ctl abort(reason: String) -> Never }\n";
  assert_eq!(assert_idempotent(fits, FileKind::Tg), fits);

  let long = "effect Store { fn put(argumentNumberOne: String, argumentNumberTwo: String) -> Result<String, String> }\n";
  let out = assert_idempotent(long, FileKind::Tg);
  assert!(out.contains("{\n"), "{out}");
  assert!(out.contains("fn put("), "{out}");
}

#[test]
fn parse_errors_refused() {
  let err = format_source("fn broken( {\n", FileKind::Tg);
  assert!(err.is_err());
  let messages = err.unwrap_err().messages;
  assert!(
    messages
      .iter()
      .any(|message| message.chars().next().is_some_and(|c| c.is_ascii_digit())),
    "parse error messages should carry a <line>:<col> prefix: {messages:?}"
  );
  let err = format_source("let x = 'unterminated\n", FileKind::Tg);
  assert!(err.is_err());
}

#[test]
fn empty_and_comment_only() {
  assert_eq!(fmt(""), "");
  assert_eq!(fmt("// just a comment\n"), "// just a comment\n");
}

#[test]
fn jsx_basics() {
  let source = "fn view(name) = <div>Hello, {name}!</div>\n";
  let out = fmt_tgx(source);
  assert_eq!(out, source);
  let source2 = "fn page() {\n  <section>\n    <h1>Title</h1>\n  </section>\n}\n";
  let out2 = fmt_tgx(source2);
  assert_eq!(format_tgx_twice(&out2), out2);
}

fn format_tgx_twice(source: &str) -> String {
  fmt_tgx(source)
}

fn fixture_files(dir: &Path) -> Vec<PathBuf> {
  let mut files = Vec::new();
  let mut stack = vec![dir.to_path_buf()];
  while let Some(current) = stack.pop() {
    let Ok(entries) = std::fs::read_dir(&current) else {
      continue;
    };
    for entry in entries.flatten() {
      let path = entry.path();
      if path.is_dir() {
        stack.push(path);
      } else if matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("tg" | "tgx")
      ) {
        files.push(path);
      }
    }
  }
  files.sort();
  files
}

fn check_fixture(path: &Path) {
  let source = std::fs::read_to_string(path).expect("read fixture");
  let kind = if path.extension().is_some_and(|ext| ext == "tgx") {
    FileKind::Tgx
  } else {
    FileKind::Tg
  };
  let original = parse(&source, kind);
  assert!(
    !original.has_errors(),
    "{} does not parse cleanly (test precondition): {:?}",
    path.display(),
    original
      .diagnostics()
      .iter()
      .map(togi_syntax::SyntaxDiagnostic::message)
      .collect::<Vec<_>>()
  );
  let once = format_source(&source, kind)
    .unwrap_or_else(|err| panic!("{} failed to format: {err}", path.display()));
  let reparsed = parse(&once, kind);
  assert!(
    !reparsed.has_errors(),
    "{} formatted output has parse errors: {:?}\n--- formatted ---\n{once}",
    path.display(),
    reparsed
      .diagnostics()
      .iter()
      .map(togi_syntax::SyntaxDiagnostic::message)
      .collect::<Vec<_>>()
  );
  let twice = format_source(&once, kind)
    .unwrap_or_else(|err| panic!("{} failed to reformat: {err}", path.display()));
  assert_eq!(
    once,
    twice,
    "{} is not idempotent\n--- once ---\n{once}\n--- twice ---\n{twice}",
    path.display()
  );
}

#[test]
fn syntax_ok_fixtures_round_trip_and_idempotent() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../togi_syntax/tests/fixtures/ok");
  let files = fixture_files(&root);
  assert_ne!(files.len(), 0);
  for file in &files {
    check_fixture(file);
  }
}

#[test]
fn codegen_run_fixtures_round_trip_and_idempotent() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../togi_codegen/tests/fixtures/run");
  let files = fixture_files(&root);
  assert_ne!(files.len(), 0);
  for file in &files {
    check_fixture(file);
  }
}

#[test]
fn attributes_stay_at_item_level() {
  let source =
    "#[derive(Eq, Inspect)]\nexport enum Shape {\n  Circle { radius: Number },\n  Empty,\n}\n";
  assert_eq!(fmt(source), source);
}

#[test]
fn namespace_import_spacing() {
  let source = "import * as THREE from 'three'\nexport * as shapes from './shapes.tg'\n";
  assert_eq!(fmt(source), source);
}

fn assert_idempotent(source: &str, kind: FileKind) -> String {
  let once = format_source(source, kind).expect("fixture should format");
  let twice = format_source(&once, kind).expect("formatted output should re-format");
  assert_eq!(
    once, twice,
    "formatting is not idempotent\n--- once ---\n{once}\n--- twice ---\n{twice}"
  );
  once
}

#[test]
fn long_multi_hole_interpolated_string_never_breaks() {
  // Regression: a >100-column multi-hole string must stay on one line;
  // breaking inside a single-line interpolation terminates the string.
  let holes = "'{idx} {total} {joined} {hasNeg} {allPos} {first} {last} {trimmed} {replaced} {repeated} {sub}'";
  let source = format!(
    "fn f(idx, total, joined, hasNeg, allPos, first, last, trimmed, replaced, repeated, sub) = {holes}\n"
  );
  assert_eq!(fmt(&source), source);
  let source = format!("let s = {holes}\n");
  assert_eq!(fmt(&source), source);
  let source = format!("fn f() {{\n  let s = {holes}\n  s\n}}\n");
  assert_eq!(fmt(&source), source);
  // As a call argument the call may break around the string, never inside it.
  let out = assert_idempotent(&format!("console.log({holes})\n"), FileKind::Tg);
  assert!(out.contains(&format!("  {holes},\n")), "{out}");
}

#[test]
fn nested_expressions_inside_long_interpolations_do_not_break() {
  // Regression: width/pair decisions counted preceding string text and
  // inserted breaks inside single-line interpolations (round-trip error).
  for source in [
    "let s = `${aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`\n",
    "let s = `${aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${someObject.methodOne().methodTwo().methodThree()}`\n",
    "let s = `${aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${argumentNumberOne + argumentNumberTwo * argumentThree}`\n",
    "let s = `${aaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${items.map(item => item.longPropertyNameHere + otherLongProperty)}`\n",
    "let s = `${aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${value |> format(argumentNumberOne, argumentNumberTwo)}`\n",
    "let s = `${up('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa')}`\n",
    "let s = `${match value { 1 => 'aaaaaaaaaaaaaaaaaaaaaaaa', 2 => 'bbbbbbbbbbbbbbbbbbbbbbbb', _ => 'ccccccccccccccc' }}`\n",
    "let s = `a ${f({ x: `b${g(argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFour)}c` })} d`\n",
  ] {
    assert_eq!(fmt(source), source);
  }
}

#[test]
fn nested_interpolations_quotes_calls_and_records() {
  for source in [
    "fn f(up) = `hi ${up('ada')}`\n",
    "fn f(user) = `name: ${user.profile.displayName.toUpperCase()} (${user.address.city})`\n",
    "let s = `it's ${name} 'fine'`\n",
    "let s = `a ${({ x: 1, y: 2 })} b`\n",
    "let s = `${f(x => { x + 1 })}`\n",
    "let s = `${if x { 'a' } else { 'b' }}`\n",
  ] {
    assert_eq!(fmt(source), source);
  }
  // A record field / array element / match arm holding a long template:
  // the container may break, the interpolation may not.
  let out = assert_idempotent(
    "let r = { label: `${aaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`, count: 1 }\n",
    FileKind::Tg,
  );
  assert!(
    out.contains(
      "`${aaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`"
    ),
    "{out}"
  );
  let out = assert_idempotent(
    "fn f(x) = match x {\n  1 => `${aaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`,\n  _ => 'other',\n}\n",
    FileKind::Tg,
  );
  assert!(
    out.contains(
      "1 => `${aaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`"
    ),
    "{out}"
  );
}

#[test]
fn raw_and_multiline_string_forms_verbatim() {
  let source = "let a = String.raw`\\d{2,3} ${x}`\nlet b = `it's ${x}`\nlet c = 'plain {x}'\nlet d = String.raw`\nraw {x}`\n";
  assert_eq!(fmt(source), source);
  let source = "let s = `\nfirst ${x}\nsecond ${y}`\n";
  assert_eq!(fmt(source), source);
  // A long call inside a multi-line string's interpolation is string
  // content territory: it is not broken by width.
  let source = "let s = `\n${aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`\n";
  assert_eq!(fmt(source), source);
  // ...but an originally multi-line call keeps its breaks (idempotently).
  let out = assert_idempotent(
    "let s = `\n${format(\n  argumentNumberOne,\n  argumentNumberTwo\n)}`\n",
    FileKind::Tg,
  );
  assert!(out.contains("argumentNumberOne,\n"), "{out}");
  assert!(out.contains("argumentNumberTwo\n"), "{out}");
}

#[test]
fn comments_inside_interpolations() {
  let source = "let s = `a ${x /* keep */ + y} b`\n";
  assert_eq!(fmt(source), source);
  let out = assert_idempotent("let s = `\n${a + // comment\n b}`\n", FileKind::Tg);
  assert!(out.contains("// comment\n"), "{out}");
  assert!(out.contains("b}"), "{out}");
}

#[test]
fn jsx_templates_and_long_names_do_not_break_inside() {
  // Long template in an attribute string / expression container / child:
  // unchanged, one line.
  for source in [
    "fn view(a) = <div title=`${aaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`>x</div>\n",
    "fn view(a) = <div title={`${aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`}>x</div>\n",
    "fn view(a) = <div>{`${aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa} ${format(argumentNumberOne, argumentNumberTwo)}`}</div>\n",
    // A JSX member tag name is one name, never split at the dot.
    "fn view(a) = <SomeNamespaceComponentLongNameHere.InnerComponentLongNameHere prop={a}>x</SomeNamespaceComponentLongNameHere.InnerComponentLongNameHere>\n",
    "fn view(props) = <div {...props} className=`x ${y}`>hi</div>\n",
    "fn view(a, b) = <>{`${aaaaaaaaaaaaaaaaaaaaaaaa} ${bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb}`}</>\n",
  ] {
    assert_eq!(fmt_tgx(source), source);
  }
  // Spread, fragment, text and expression children round-trip idempotently.
  let out = assert_idempotent(
    "fn view(props, a) = <><span {...props}>{a}</span> text</>\n",
    FileKind::Tgx,
  );
  assert_eq!(
    out,
    "fn view(props, a) = <><span {...props}>{a}</span> text</>\n"
  );
  let out = assert_idempotent(
    "fn view(a, b) = <input value={someLongVariableNameHere} placeholder=`a very long placeholder text ${a} more text here` />\n",
    FileKind::Tgx,
  );
  assert!(
    out.contains("placeholder=`a very long placeholder text ${a} more text here`"),
    "{out}"
  );
}

#[test]
fn return_keeps_space_before_unary_operands() {
  for source in [
    "fn f() {\n  return -1\n}\n",
    "fn f() {\n  return +1\n}\n",
    "fn f(b) {\n  return !b\n}\n",
    "fn f(b) {\n  return !!b\n}\n",
    "fn f(x) {\n  return -x\n}\n",
    "fn f(x) {\n  return -x.y\n}\n",
    "fn f(a, b) {\n  return -(a + b)\n}\n",
    "fn f() {\n  return - -1\n}\n",
    "fn f(b) {\n  return -!b\n}\n",
    "fn f() {\n  return [1, 2]\n}\n",
  ] {
    assert_eq!(fmt(source), source);
    assert_eq!(fmt(&fmt(source)), source);
  }
}

#[test]
fn keyword_expression_keywords_keep_space_before_unary_operands() {
  // Sibling contexts for the same spacing rule: `if`/`while`/`match`
  // conditions and the `for ... in` iterable. (`throw`/`yield` are not
  // togi keywords; `await`/`try` are postfix `.await`/`.try` only.)
  for source in [
    "fn f(b) {\n  if !b {\n    1\n  }\n}\n",
    "fn f() {\n  if -1 {\n    1\n  }\n}\n",
    "fn f(b) {\n  while !b {\n    1\n  }\n}\n",
    "fn f() = match -1 {\n  _ => 1\n}\n",
    "fn f() {\n  for x in [-1, !true] {\n    x\n  }\n}\n",
    "fn f() {\n  if [true][0] {\n    1\n  }\n}\n",
  ] {
    assert_eq!(fmt(source), source);
    assert_eq!(fmt(&fmt(source)), source);
  }
}

#[test]
fn return_keeps_space_before_jsx() {
  // #12a: `return <div>` was glued to `return<div>`.
  for source in [
    "fn view() {\n  return <div>x</div>\n}\n",
    "fn view() = <div>x</div>\n",
    "fn view() {\n  let el = <span>y</span>\n  return el\n}\n",
  ] {
    assert_eq!(fmt_tgx(source), source);
    assert_eq!(fmt_tgx(&fmt_tgx(source)), source);
  }
}

#[test]
fn comment_only_empty_array_is_idempotent() {
  // #12b: pass 1 indented `]` one level too deep; pass 2 moved it back.
  let out = assert_idempotent("let xs = [\n  // keep\n]\n", FileKind::Tg);
  assert_eq!(out, "let xs = [ // keep\n]\n");
  let out = assert_idempotent(
    "fn f() {\n  let xs = [\n    // keep\n  ]\n  xs\n}\n",
    FileKind::Tg,
  );
  assert_eq!(out, "fn f() {\n  let xs = [ // keep\n  ]\n  xs\n}\n");
}

#[test]
fn unary_and_binary_spacing_unaffected_elsewhere() {
  for source in [
    "let x = -1\n",
    "let y = !b\n",
    "let x = -(1 + 2)\n",
    "let y = !(a && b)\n",
    "fn g() = -1\n",
    "fn h(a) {\n  return a - 1\n}\n",
    "fn i(xs) {\n  return xs[0]\n}\n",
    "fn j() {\n  return self[0]\n}\n",
    "fn chain(x) = x.await.try?\n",
  ] {
    assert_eq!(fmt(source), source);
    assert_eq!(fmt(&fmt(source)), source);
  }
}
