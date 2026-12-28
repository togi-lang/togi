use super::tokenize;
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::TogiSyntaxKind::{self, *};

fn kinds(source: &str) -> Vec<TogiSyntaxKind> {
  tokenize(source)
    .0
    .into_iter()
    .map(|token| token.kind)
    .collect()
}

#[test]
fn keywords_are_recognised() {
  assert_eq!(kinds("fn where pub fnx"), [
    FN_KW, WHITESPACE, WHERE_KW, WHITESPACE, PUB_KW, WHITESPACE, IDENT, EOF
  ]);
}

#[test]
fn numbers_take_javascript_forms() {
  for number in [
    "0", "1_000", "3.25", "1e-9", "0xFF_FF", "0o17", "0b1010", "10n", "0xFFn",
  ] {
    assert_eq!(kinds(number), [TOGI_NUMBER_LITERAL, EOF], "{number}");
  }
  assert_eq!(kinds("1..10"), [
    TOGI_NUMBER_LITERAL,
    DOT2,
    TOGI_NUMBER_LITERAL,
    EOF
  ]);
}

#[test]
fn longest_punctuation_wins() {
  assert_eq!(kinds("|>::=>"), [PIPE_GT, COLON2, FAT_ARROW, EOF]);
  assert_eq!(kinds("...."), [DOT3, DOT, EOF]);
}

#[test]
fn unicode_identifiers_and_dollar_follow_javascript() {
  assert_eq!(kinds("$el café_1"), [IDENT, WHITESPACE, IDENT, EOF]);
}

#[test]
fn unknown_characters_become_error_tokens() {
  let (tokens, diagnostics) = tokenize("a ~ b");
  assert_eq!(tokens[2].kind, ERROR_TOKEN);
  assert_eq!(diagnostics.len(), 1);
  // `@` is an error token too, but silent here: the parser reports it as
  // the `#[…]` attribute habit, its single intended diagnostic.
  let (tokens, diagnostics) = tokenize("a @ b");
  assert_eq!(tokens[2].kind, ERROR_TOKEN);
  assert!(diagnostics.is_empty());
}

#[test]
fn plain_strings_are_one_token() {
  assert_eq!(kinds(r"'it\'s {not} ok'"), [
    TOGI_STRING_HEAD,
    IDENT,
    TOGI_STRING_TAIL,
    EOF
  ]);
  assert_eq!(kinds(r"'a \{b} c'"), [TOGI_STRING_LITERAL, EOF]);
}

#[test]
fn unicode_escapes_are_not_interpolations() {
  // `\u{41}` is one string literal, never a `\u` plus an interpolation.
  assert_eq!(kinds(r"'\u{41}'"), [TOGI_STRING_LITERAL, EOF]);
  assert_eq!(kinds(r"'a\u{1F600}b{x}c'"), [
    TOGI_STRING_HEAD,
    IDENT,
    TOGI_STRING_TAIL,
    EOF
  ]);
}

#[test]
fn unknown_escapes_are_errors() {
  for source in [r"'\d'", r"'\q'", r"'a{x}\d'"] {
    let (_, diagnostics) = tokenize(source);
    assert_eq!(diagnostics.len(), 1, "{source}");
    assert!(
      format!("{:?}", diagnostics[0].message).contains("unknown escape"),
      "{source}: {}",
      diagnostics[0].message
    );
  }
  for source in [r"'\n\t\'\\\{A'", r"'\x41'", r"'A'", r#"'\r\0\"\}\b\f\v'"#] {
    let (_, diagnostics) = tokenize(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
  let (_, diagnostics) = tokenize(r"'\u{110000}'");
  assert_eq!(
    diagnostics.len(),
    1,
    "an out-of-range code point is an error"
  );
}

#[test]
fn surrogate_escapes_pair_or_error() {
  // A high+low surrogate pair is one astral character (as in
  // JavaScript) and is clean; any lone surrogate is an error.
  let (_, diagnostics) = tokenize(r"'\uD83D\uDE00'");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  for source in [
    r"'\uD83D'",
    r"'\uDE00'",
    r"'\uD83Dx'",
    r"'\uD83D\u0041'",
    r"'\uD83D\n'",
  ] {
    let (_, diagnostics) = tokenize(source);
    assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    assert!(
      format!("{:?}", diagnostics[0].message).contains("invalid unicode escape"),
      "{source}: {}",
      diagnostics[0].message
    );
  }
}

#[test]
fn interpolations_nest() {
  assert_eq!(kinds("'a{ f({ x: 'b{c}d' }) }e'"), [
    TOGI_STRING_HEAD,
    WHITESPACE,
    IDENT,
    L_PAREN,
    L_CURLY,
    WHITESPACE,
    IDENT,
    COLON,
    WHITESPACE,
    TOGI_STRING_HEAD,
    IDENT,
    TOGI_STRING_TAIL,
    WHITESPACE,
    R_CURLY,
    R_PAREN,
    WHITESPACE,
    TOGI_STRING_TAIL,
    EOF
  ]);
}

#[test]
fn unterminated_strings_end_at_the_line_break() {
  let (tokens, diagnostics) = tokenize("'open\nfn");
  assert_eq!(tokens[0].kind, TOGI_STRING_LITERAL);
  assert_eq!(tokens[2].kind, FN_KW);
  assert_eq!(diagnostics.len(), 1);
  let (_, diagnostics) = tokenize("'a{b\nfn");
  assert_eq!(diagnostics.len(), 1);
}

#[test]
fn foreign_strings_scan_like_togi_strings() {
  // A double-quoted string is one token, braces and quotes inside included
  // only as escapes dictate; a backtick template splits at `${…}` exactly
  // like a togi string splits at `{…}`, and a plain backtick string is one
  // token. The parser tells them apart by their opening character.
  assert_eq!(kinds(r#""a {not} \"b\"""#), [TOGI_STRING_LITERAL, EOF]);
  assert_eq!(kinds("`a${x}b`"), [
    TOGI_STRING_HEAD,
    IDENT,
    TOGI_STRING_TAIL,
    EOF
  ]);
  assert_eq!(kinds("`plain`"), [TOGI_STRING_LITERAL, EOF]);
  assert_eq!(kinds(r"`a\${x}b`"), [TOGI_STRING_LITERAL, EOF]);
  let (_, diagnostics) = tokenize("`open\nfn");
  assert_eq!(diagnostics.len(), 1);
  let (_, diagnostics) = tokenize("\"open\nfn");
  assert_eq!(diagnostics.len(), 1);
}

#[test]
fn raw_strings_are_one_token_without_interpolation() {
  assert_eq!(kinds(r"r'\d{2,3} \n {x}'"), [TOGI_RAW_STRING_LITERAL, EOF]);
  assert_eq!(kinds(r"r#'it's'#"), [TOGI_RAW_STRING_LITERAL, EOF]);
  assert_eq!(kinds(r"r##'a '# b'##"), [TOGI_RAW_STRING_LITERAL, EOF]);
  assert_eq!(kinds("r''"), [TOGI_RAW_STRING_LITERAL, EOF]);
  let (_, diagnostics) = tokenize("r'open\nfn");
  assert_eq!(diagnostics.len(), 1);
  // Only exactly `r` starts a raw string: a longer identifier followed by
  // a quote keeps lexing as the identifier and the string it always was.
  assert_eq!(kinds("bar'x'"), [IDENT, TOGI_STRING_LITERAL, EOF]);
  assert_eq!(kinds("r 'x'"), [
    IDENT,
    WHITESPACE,
    TOGI_STRING_LITERAL,
    EOF
  ]);
}

#[test]
fn multiline_strings_span_lines() {
  assert_eq!(kinds("'''\n  a {x} b\n  '''"), [
    TOGI_MULTILINE_STRING_HEAD,
    IDENT,
    TOGI_MULTILINE_STRING_TAIL,
    EOF
  ]);
  assert_eq!(kinds("'''\n  plain\n  '''"), [
    TOGI_MULTILINE_STRING_LITERAL,
    EOF
  ]);
  assert_eq!(kinds("r'''\n  {raw}\n  '''"), [
    TOGI_RAW_MULTILINE_STRING_LITERAL,
    EOF
  ]);
  assert_eq!(kinds("''''''"), [TOGI_MULTILINE_STRING_LITERAL, EOF]);
  // An interpolation expression may itself span lines in a multi-line
  // string (its line breaks are inside the interpolation, not the text).
  let (_, diagnostics) = tokenize("'''\n  {f(\n    1)}\n  '''");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let (_, diagnostics) = tokenize("'''\n  open\nfn");
  assert_eq!(diagnostics.len(), 1);
}

#[test]
fn doc_comments_are_their_own_token() {
  assert_eq!(kinds("/** documented */ fn"), [
    DOC_COMMENT,
    WHITESPACE,
    FN_KW,
    EOF
  ]);
  assert_eq!(kinds("/**/"), [DOC_COMMENT, EOF]);
  assert_eq!(kinds("/* plain */"), [MULTILINE_COMMENT, EOF]);
}

#[test]
fn unterminated_block_comment_runs_to_the_end() {
  let (tokens, diagnostics) = tokenize("/* open\nfn");
  assert_eq!(tokens[0].kind, MULTILINE_COMMENT);
  assert_eq!(tokens[1].kind, EOF);
  assert_eq!(diagnostics.len(), 1);
}

#[test]
fn jsx_contexts_shape_tokens() {
  use super::{LexContext, Lexer};

  let mut lexer = Lexer::new("<div>hi {x}</div>");
  let mut kinds = Vec::new();
  // `<div>` in regular mode, then children until the closing tag's `>`.
  for context in [
    LexContext::Regular,
    LexContext::Regular,
    LexContext::Regular,
    LexContext::JsxChild,
    LexContext::JsxChild,
    LexContext::Regular,
    LexContext::Regular,
    LexContext::JsxChild,
    LexContext::Regular,
  ] {
    kinds.push(lexer.next_token(context).kind);
  }
  assert_eq!(kinds, [
    L_ANGLE,
    IDENT,
    R_ANGLE,
    JSX_TEXT_LITERAL,
    L_CURLY,
    IDENT,
    R_CURLY,
    L_ANGLE,
    SLASH
  ]);

  let mut lexer = Lexer::new("\"a\nb\" 'c{d}e'");
  assert_eq!(
    lexer.next_token(LexContext::JsxAttributeValue).kind,
    JSX_STRING_LITERAL
  );
  assert_eq!(
    lexer.next_token(LexContext::JsxAttributeValue).kind,
    WHITESPACE
  );
  assert_eq!(
    lexer.next_token(LexContext::JsxAttributeValue).kind,
    TOGI_STRING_HEAD
  );
}

#[test]
fn dashed_names_extend_over_segments() {
  use super::dashed_name_end;

  assert_eq!(dashed_name_end("data-id-x", 4), 9);
  assert_eq!(dashed_name_end("my-", 2), 2);
  assert_eq!(dashed_name_end("my-x:y", 2), 4);
  assert_eq!(dashed_name_end("plain", 5), 5);
}
