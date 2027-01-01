//! JSX elements, fragments, attributes and children (ticket 09).
//!
//! `<` starts JSX only in expression primary position and only in `.tgx`
//! files: after an operand it stays the less-than operator (the binary loop
//! in `expression.rs` never calls this module). Inside `{…}` children and
//! attribute values, ordinary togi expression lexing resumes, so JSX nests.
//!
//! Lexing switches are explicit (Biome-style lexer contexts): the `>` ending
//! an opening tag — and the `>` ending a tag that is itself a child — makes
//! the next token JSX child text; `=` makes the next token a JSX attribute
//! string candidate. Everywhere else tokens lex regularly.
//!
//! A `<` line never continues the previous statement (ADR-0008), so JSX as
//! the last line of a block is simply the next statement.

use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::{expected_node, expected_token},
  parse_lists::ParseNodeList,
  parse_recovery::{RecoveryError, RecoveryResult},
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
};
use biome_rowan::TextRange;

use super::{expression::literal, parse_expression};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{
  FileKind,
  TogiSyntaxKind::{self, *},
  lexer::LexContext,
  parser::TogiParser,
};

/// Whether the parser sits at a JSX start: `<` in a `.tgx` file, followed by
/// `>` (a fragment) or a name. Anything else after `<` is not JSX.
pub(super) fn is_jsx_start(p: &mut TogiParser) -> bool {
  p.file_kind() == FileKind::Tgx
    && p.at(T![<])
    && (p.lookahead(1) == T![>] || is_name_start(p.lookahead(1)))
}

/// A tag or attribute name can start here: an identifier or any keyword
/// (`<for>`, `type="x"`), as with member names after `.`.
fn is_name_start(kind: TogiSyntaxKind) -> bool {
  kind == IDENT || kind.is_keyword()
}

/// `<div …>`, `<div … />`, `<>…</>`: one tag. `in_expression` says whether
/// this tag sits in expression position (top level, attribute value, `{…}`
/// child) as opposed to directly inside an element's children; it decides
/// whether the token after the tag’s `>` is JSX child text or regular code.
pub(super) fn parse_jsx_tag(p: &mut TogiParser, in_expression: bool) -> CompletedMarker {
  let opening = p.start();
  p.bump(T![<]);

  if p.at(T![>]) {
    // <>…</>
    p.bump_with_context(T![>], LexContext::JsxChild);
    let opening = opening.complete(p, TOGI_JSX_OPENING_FRAGMENT);
    let opening_range = opening.range(p);
    let fragment = opening.precede(p);
    JsxChildList.parse_list(p);
    expect_closing_fragment(p, in_expression, opening_range);
    return fragment.complete(p, TOGI_JSX_FRAGMENT_EXPRESSION);
  }

  let name = parse_jsx_tag_name(p)
    .or_add_diagnostic(p, |p, range| expected_node("JSX element name", range, p));

  JsxAttributeList.parse_list(p);

  if p.eat(T![/]) {
    expect_jsx_token(p, T![>], !in_expression);
    return opening.complete(p, TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION);
  }

  expect_jsx_token(p, T![>], true);
  let opening = opening.complete(p, TOGI_JSX_OPENING_ELEMENT);
  let opening_range = opening.range(p);
  let element = opening.precede(p);
  JsxChildList.parse_list(p);
  expect_closing_element(p, in_expression, name.as_ref(), opening_range);
  element.complete(p, TOGI_JSX_ELEMENT_EXPRESSION)
}

/// Expects a token after which JSX child content may follow. With
/// `before_child_content` the token is bumped so the next token lexes as JSX
/// child text; on a mismatch the current token is re-lexed as child content,
/// so `<div some text</div>` recovers inside the element.
fn expect_jsx_token(p: &mut TogiParser, kind: TogiSyntaxKind, before_child_content: bool) {
  if !before_child_content {
    p.expect(kind);
  } else if p.at(kind) {
    p.bump_with_context(kind, LexContext::JsxChild);
  } else {
    p.error(expected_token(kind));
    p.re_lex_in_context(LexContext::JsxChild);
  }
}

/// `</name>` or `</>`, diagnosing a name mismatch with both tags spelled out,
/// and an unterminated element at its opening tag.
fn expect_closing_element(
  p: &mut TogiParser,
  in_expression: bool,
  opening_name: Option<&CompletedMarker>,
  opening_range: TextRange,
) {
  let m = p.start();
  if p.at(EOF) {
    let opening_text = opening_name.map(|name| name.text(p).to_owned());
    unterminated(p, opening_range, opening_text.as_deref());
    m.complete(p, TOGI_JSX_CLOSING_ELEMENT);
    return;
  }
  p.expect(T![<]);
  p.expect(T![/]);
  let name = parse_jsx_tag_name(p);

  if let Some(opening_name) = opening_name {
    let opening_text = opening_name.text(p);
    match &name {
      Present(closing_name) if closing_name.text(p) != opening_text => {
        let closing_end = if p.at(T![>]) {
          p.cur_range().end()
        } else {
          closing_name.range(p).end()
        };
        let closing_range = TextRange::new(m.start(), closing_end);
        p.error(
          p.err_builder(
            format!(
              "expected closing tag `</{opening_text}>` but found `</{}>`",
              closing_name.text(p)
            ),
            closing_range,
          )
          .with_detail(opening_range, "opening tag")
          .with_detail(closing_range, "closing tag"),
        );
      },
      Present(_) => {},
      Absent if p.at(T![>]) => {
        let closing_range = TextRange::new(m.start(), p.cur_range().end());
        p.error(
          p.err_builder(
            format!("expected closing tag `</{opening_text}>`"),
            closing_range,
          )
          .with_detail(opening_range, "opening tag")
          .with_detail(closing_range, "closing tag"),
        );
      },
      Absent => {
        p.error(expected_node("closing tag name", p.cur_range(), p));
      },
    }
  }

  expect_jsx_token(p, T![>], !in_expression);
  m.complete(p, TOGI_JSX_CLOSING_ELEMENT);
}

/// `</>`; a closing name belongs to an element, not a fragment.
fn expect_closing_fragment(p: &mut TogiParser, in_expression: bool, opening_range: TextRange) {
  let m = p.start();
  if p.at(EOF) {
    unterminated_fragment(p, opening_range);
    m.complete(p, TOGI_JSX_CLOSING_FRAGMENT);
    return;
  }
  p.expect(T![<]);
  p.expect(T![/]);
  if let Present(name) = parse_jsx_tag_name(p) {
    let closing_range = name.range(p);
    p.error(
      p.err_builder("JSX fragment has no named closing tag", closing_range)
        .with_detail(opening_range, "opening fragment")
        .with_detail(closing_range, "closing tag"),
    );
  }
  expect_jsx_token(p, T![>], !in_expression);
  m.complete(p, TOGI_JSX_CLOSING_FRAGMENT);
}

fn unterminated(p: &mut TogiParser, opening_range: TextRange, name: Option<&str>) {
  let mut diagnostic = p.err_builder("unterminated JSX element", opening_range);
  if let Some(name) = name {
    diagnostic = diagnostic.with_hint(format!("add `</{name}>` to close it"));
  }
  p.error(diagnostic);
}

fn unterminated_fragment(p: &mut TogiParser, opening_range: TextRange) {
  p.error(
    p.err_builder("unterminated JSX fragment", opening_range)
      .with_hint("add `</>` to close it"),
  );
}

/// `div`, `THREE.Mesh`, `svg:path`: a name, then an optional `:name`, then
/// any number of `.name` member segments.
fn parse_jsx_tag_name(p: &mut TogiParser) -> ParsedSyntax {
  let Present(mut name) = parse_jsx_name(p) else {
    return Absent;
  };
  if p.at(T![:]) {
    let m = name.precede(p);
    p.bump(T![:]);
    parse_jsx_name(p).or_add_diagnostic(p, |p, range| expected_node("JSX name", range, p));
    name = m.complete(p, TOGI_JSX_NAMESPACE_NAME);
  }
  while p.at(T![.]) {
    let m = name.precede(p);
    p.bump(T![.]);
    parse_jsx_name(p).or_add_diagnostic(p, |p, range| expected_node("JSX name", range, p));
    name = m.complete(p, TOGI_JSX_MEMBER_NAME);
  }
  Present(name)
}

/// One dashed name segment sequence (`my-element`); the lexer produced an
/// identifier (or keyword), and re-lexing widens it over `-segment`s.
fn parse_jsx_name(p: &mut TogiParser) -> ParsedSyntax {
  if !is_name_start(p.cur()) && p.cur() != JSX_IDENT {
    return Absent;
  }
  p.re_lex_jsx_ident();
  if !p.at(JSX_IDENT) {
    return Absent;
  }
  let m = p.start();
  p.bump(JSX_IDENT);
  Present(m.complete(p, TOGI_JSX_NAME))
}

struct JsxChildList;

impl ParseNodeList for JsxChildList {
  type Kind = TogiSyntaxKind;
  type Parser<'source> = TogiParser<'source>;

  const LIST_KIND: Self::Kind = TOGI_JSX_CHILD_LIST;

  fn parse_element(&mut self, p: &mut Self::Parser<'_>) -> ParsedSyntax {
    match p.cur() {
      JSX_TEXT_LITERAL => {
        let m = p.start();
        p.bump(JSX_TEXT_LITERAL);
        Present(m.complete(p, TOGI_JSX_TEXT))
      },
      T!['{'] => parse_jsx_expression_child(p),
      T![<] => Present(parse_jsx_tag(p, false)),
      _ => Absent,
    }
  }

  fn is_at_list_end(&self, p: &mut Self::Parser<'_>) -> bool {
    p.at(T![<]) && p.lookahead(1) == T![/]
  }

  fn recover(&mut self, p: &mut Self::Parser<'_>, parsed: ParsedSyntax) -> RecoveryResult {
    if let Present(child) = parsed {
      return Ok(child);
    }
    if p.at(EOF) {
      return Err(RecoveryError::Eof);
    }
    p.error(expected_node("JSX child", p.cur_range(), p));
    let m = p.start();
    p.bump_any();
    while !p.at(EOF) && !self.is_at_list_end(p) && !p.at(T!['{']) && !p.at(T![<]) {
      p.bump_any();
    }
    Ok(m.complete(p, TOGI_BOGUS))
  }
}

/// `{expr}` inside an element; empty braces (a comment container) are allowed.
fn parse_jsx_expression_child(p: &mut TogiParser) -> ParsedSyntax {
  if !p.at(T!['{']) {
    return Absent;
  }
  let m = p.start();
  p.bump(T!['{']);
  if !p.at(T!['}']) {
    p.with_newlines(false, |p| {
      parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    });
  }
  expect_jsx_token(p, T!['}'], true);
  Present(m.complete(p, TOGI_JSX_EXPRESSION_CHILD))
}

struct JsxAttributeList;

impl ParseNodeList for JsxAttributeList {
  type Kind = TogiSyntaxKind;
  type Parser<'source> = TogiParser<'source>;

  const LIST_KIND: Self::Kind = TOGI_JSX_ATTRIBUTE_LIST;

  fn parse_element(&mut self, p: &mut Self::Parser<'_>) -> ParsedSyntax {
    if p.at(T!['{']) {
      return parse_jsx_spread_attribute(p);
    }
    parse_jsx_attribute(p)
  }

  fn is_at_list_end(&self, p: &mut Self::Parser<'_>) -> bool {
    matches!(p.cur(), T![>] | T![/] | T![<] | EOF)
  }

  fn recover(&mut self, p: &mut Self::Parser<'_>, parsed: ParsedSyntax) -> RecoveryResult {
    if let Present(attribute) = parsed {
      return Ok(attribute);
    }
    if p.at(EOF) || self.is_at_list_end(p) {
      return Err(RecoveryError::Eof);
    }
    p.error(expected_node("JSX attribute", p.cur_range(), p));
    let m = p.start();
    p.bump_any();
    while !self.is_at_list_end(p) && !p.at(T!['{']) && !is_name_start(p.cur()) {
      p.bump_any();
    }
    Ok(m.complete(p, TOGI_BOGUS))
  }
}

/// `{...props}`: the one spread form. Togi has no other `...` (ranges and
/// pattern rest are `..`), so the JSX spelling grows its own token.
fn parse_jsx_spread_attribute(p: &mut TogiParser) -> ParsedSyntax {
  let m = p.start();
  p.expect(T!['{']);
  p.expect(T![...]);
  p.with_newlines(false, |p| {
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  });
  p.expect(T!['}']);
  Present(m.complete(p, TOGI_JSX_SPREAD_ATTRIBUTE))
}

/// `name`, `name="…"`, `name='…'`, `name={expr}`, `name=<element/>`.
fn parse_jsx_attribute(p: &mut TogiParser) -> ParsedSyntax {
  if !is_name_start(p.cur()) {
    return Absent;
  }
  let m = p.start();
  parse_jsx_tag_name(p)
    .or_add_diagnostic(p, |p, range| expected_node("JSX attribute name", range, p));
  if p.at(T![=]) {
    let initializer = p.start();
    p.bump_with_context(T![=], LexContext::JsxAttributeValue);
    parse_jsx_attribute_value(p)
      .or_add_diagnostic(p, |p, range| expected_node("JSX attribute value", range, p));
    initializer.complete(p, TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE);
  }
  Present(m.complete(p, TOGI_JSX_ATTRIBUTE))
}

fn parse_jsx_attribute_value(p: &mut TogiParser) -> ParsedSyntax {
  match p.cur() {
    JSX_STRING_LITERAL => {
      let m = p.start();
      p.bump(JSX_STRING_LITERAL);
      Present(m.complete(p, TOGI_JSX_STRING))
    },
    TOGI_STRING_LITERAL => Present(literal(p, TOGI_STRING_LITERAL_EXPRESSION)),
    TOGI_STRING_HEAD => Present(super::expression::parse_template(p)),
    T!['{'] => parse_jsx_expression_attribute_value(p),
    T![<] if is_jsx_start(p) => Present(parse_jsx_tag(p, true)),
    _ => Absent,
  }
}

/// `{expr}` as an attribute value; regular lexing resumes after the `}`.
fn parse_jsx_expression_attribute_value(p: &mut TogiParser) -> ParsedSyntax {
  let m = p.start();
  p.bump(T!['{']);
  p.with_newlines(false, |p| {
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  });
  p.expect(T!['}']);
  Present(m.complete(p, TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE))
}
