//! Grammar rules. Each rule emits `biome_parser` events; the tree shape they
//! produce must match `togi.ungram`.
mod attributes;
mod declarations;
mod expression;
mod imports;
mod items;
mod jsx;
mod list;
mod pattern;
mod shared;
mod statements;
mod types;
use biome_parser::{
  Parser,
  TokenSet,
  diagnostic::expected_node,
  parse_lists::ParseNodeList,
  parse_recovery::{RecoveryError, RecoveryResult},
  parsed_syntax::ParsedSyntax::{self, Present},
  token_set,
};
use biome_rowan::TextRange;

pub use self::expression::parse_expression;
use self::{
  declarations::scan_delimited,
  items::parse_item,
  shared::{
    parse_block,
    parse_expression_after_eq,
    parse_name,
    parse_name_or_keyword,
    parse_parameter,
    parse_parameters,
    parse_type_annotation,
  },
  statements::ASSIGNMENT_OPERATORS,
};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{
  TogiSyntaxKind::{self, *},
  diagnostics::{Fix, FixSafety, TextEdit},
  parser::TogiParser,
};
/// Tokens that can start an item at the top level: a declaration, an import
/// or export, a doc comment or attribute, a top-level `let`, or the start of
/// an expression or assignment statement. Item recovery stops at the next
/// line that starts with one of these, so a junk line between items stays one
/// bogus item without swallowing the statement after it.
const ITEM_START: TokenSet<TogiSyntaxKind> = token_set![
  T![effect],
  T![fn],
  T![struct],
  T![enum],
  T![type],
  T![import],
  T![export],
  T![let],
  T![for],
  T![while],
  T![return],
  T![break],
  T![continue],
  T![if],
  T![new],
  T![unsafe],
  T![self],
  T![true],
  T![false],
  T![#],
  T!['('],
  T!['['],
  T!['{'],
  T![-],
  T![+],
  T![!],
  IDENT,
  TOGI_NUMBER_LITERAL,
  TOGI_STRING_LITERAL,
  TOGI_RAW_STRING_LITERAL,
  TOGI_MULTILINE_STRING_LITERAL,
  TOGI_RAW_MULTILINE_STRING_LITERAL,
  TOGI_STRING_HEAD,
  TOGI_MULTILINE_STRING_HEAD,
  ERROR_TOKEN
];
pub fn parse_module(p: &mut TogiParser) {
  let m = p.start();
  p.eat(UNICODE_BOM);
  p.enter_statement_list();
  ItemList.parse_list(p);
  p.exit_statement_list();
  m.complete(p, TOGI_MODULE);
}
/// Reports a second statement or item on the same line (ADR-0008).
pub fn expect_line_break(p: &mut TogiParser, what: &str, end: TogiSyntaxKind) {
  if !p.at(EOF) && !p.at(end) && !p.has_preceding_line_break() {
    p.error(p.err_builder(
      format!("expected a line break after the {what}"),
      p.cur_range(),
    ));
  }
}
/// Expects the `}` closing a block opened at `open_range`. An unclosed
/// block is reported at its opening brace, not at whatever follows it
/// (ADR-0008): the token found there usually starts the next item, which
/// still parses as an item.
pub fn expect_closing_brace(p: &mut TogiParser, open_range: TextRange) {
  if p.at(T!['}']) {
    p.bump(T!['}']);
  } else {
    p.error(p.err_builder("expected `}` to close the block opened here", open_range));
  }
}
/// Eats any `;` terminators after an item, statement or clause (ADR-0008):
/// togi ends those with a line break, not a semicolon. A `;` with more code
/// after it on the same line is replaced by a line break; a `;` at the end of
/// the line (or before the enclosing `}`/EOF) is simply removed. Returns
/// whether a replacement already separates the next element from this one,
/// so the caller can skip its line-break check.
fn eat_semicolons(p: &mut TogiParser, end: TogiSyntaxKind) -> bool {
  let mut separated = false;
  while p.at(T![;]) {
    let range = p.cur_range();
    // The `;` becomes skipped trivia on the next token: no list node has a
    // slot for it, and a stray token there would bogus-convert its parent.
    p.parse_as_skipped_trivia_tokens(|p| p.bump(T![;]));
    let at_end = p.at(end) || p.at(EOF);
    let replace = !at_end && !p.has_preceding_line_break();
    separated = separated || replace;
    let (hint, fix_message, replacement) = if replace {
      (
        "replace the `;` with a line break",
        "replace `;` with a line break",
        "\n",
      )
    } else {
      ("remove the `;`", "remove `;`", "")
    };
    p.error(
      p.err_builder(
        "unexpected `;`: togi ends statements with a line break",
        range,
      )
      .with_hint(hint),
    );
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: fix_message.to_owned(),
      edits: vec![TextEdit {
        range,
        replacement: replacement.to_owned(),
      }],
    });
  }
  separated
}
struct ItemList;
impl ParseNodeList for ItemList {
  type Kind = TogiSyntaxKind;
  type Parser<'source> = TogiParser<'source>;

  const LIST_KIND: Self::Kind = TOGI_ITEM_LIST;

  fn parse_element(&mut self, p: &mut Self::Parser<'_>) -> ParsedSyntax {
    let item = parse_item(p);
    p.note_statement_element(
      item.kind(p) == Some(TOGI_EXPRESSION_STATEMENT) && p.current_statement_pure(),
    );
    if item.is_present() && !eat_semicolons(p, EOF) {
      expect_line_break(p, "item", EOF);
    }
    item
  }

  fn is_at_list_end(&self, p: &mut Self::Parser<'_>) -> bool {
    p.at(EOF)
  }

  fn recover(&mut self, p: &mut Self::Parser<'_>, parsed: ParsedSyntax) -> RecoveryResult {
    if let Present(item) = parsed {
      return Ok(item);
    }
    if p.at(EOF) {
      return Err(RecoveryError::Eof);
    }
    p.error(expected_node("item", p.cur_range(), p));
    // Skip to the next line that starts with an item, keeping the skipped tokens
    // in a bogus item so that nothing is lost.
    let m = p.start();
    p.bump_any();
    while !(p.at(EOF) || p.has_preceding_line_break() && p.at_ts(ITEM_START)) {
      p.bump_any();
    }
    Ok(m.complete(p, TOGI_BOGUS_ITEM))
  }
}
