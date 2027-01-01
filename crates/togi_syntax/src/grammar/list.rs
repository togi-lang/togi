//! Comma-separated lists inside brackets, where a trailing comma is allowed.

use biome_parser::{
  CompletedMarker,
  Marker,
  Parser,
  TokenSet,
  diagnostic::expected_node,
  parse_lists::ParseSeparatedList,
  parse_recovery::{ParseRecoveryTokenSet, RecoveryError, RecoveryResult},
  parsed_syntax::ParsedSyntax::{self, Absent},
  token_set,
};

#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{
  TogiSyntaxKind::{self, *},
  parser::TogiParser,
};

/// Keywords that start an item at the top level. Inside a delimited list
/// (newlines ignored), a line starting with one of these ends the list by
/// recovery instead of being swallowed as a bogus element: in
/// `f(x,\nfn b() = 1` the `fn` line starts the next item, it is not an
/// argument of `f`.
const ITEM_KEYWORD_LINE_START: TokenSet<TogiSyntaxKind> = token_set![
  T![fn],
  T![struct],
  T![enum],
  T![type],
  T![effect],
  T![import],
  T![export],
  T![#],
];

pub struct Delimited<F> {
  pub list_kind: TogiSyntaxKind,
  /// The closing bracket.
  pub close: TogiSyntaxKind,
  /// What an element is called in diagnostics.
  pub element_name: &'static str,
  /// The bogus node that wraps tokens skipped while recovering.
  pub bogus_kind: TogiSyntaxKind,
  pub parse_element: F,
}

impl<F> ParseSeparatedList for Delimited<F>
where
  F: FnMut(&mut TogiParser) -> ParsedSyntax,
{
  type Kind = TogiSyntaxKind;
  type Parser<'source> = TogiParser<'source>;

  // Overridden by `finish_list`.
  const LIST_KIND: Self::Kind = TOGI_BOGUS;

  fn parse_element(&mut self, p: &mut Self::Parser<'_>) -> ParsedSyntax {
    // Inside a delimited element a comma separates elements, so an
    // effect row's trailing comma is the separator, not the habit.
    p.with_delimited_element(|p| (self.parse_element)(p))
  }

  fn finish_list(&mut self, p: &mut Self::Parser<'_>, m: Marker) -> CompletedMarker {
    m.complete(p, self.list_kind)
  }

  fn is_at_list_end(&self, p: &mut Self::Parser<'_>) -> bool {
    p.at(self.close)
  }

  fn recover(&mut self, p: &mut Self::Parser<'_>, parsed: ParsedSyntax) -> RecoveryResult {
    let element_name = self.element_name;
    match parsed {
      ParsedSyntax::Present(item) => Ok(item),
      Absent => {
        if p.at(EOF) {
          p.error(expected_node(element_name, p.cur_range(), p));
          return Err(RecoveryError::Eof);
        }
        if p.at(self.close)
          || p.at(T![,])
          || (p.has_preceding_line_break()
            && p.at_ts(ITEM_KEYWORD_LINE_START)
            // `import.meta…` is an expression, not an import declaration,
            // so a line starting with it does not start the next item.
            && !(p.at(T![import]) && p.lookahead(1) == T![.]))
        {
          // Already at a point where the caller can proceed (the close
          // bracket, a separator, or the next item): report the missing
          // element here and let the list end, consuming nothing.
          p.error(expected_node(element_name, p.cur_range(), p));
          return Err(RecoveryError::AlreadyRecovered);
        }
        Absent.or_recover_with_token_set(
          p,
          &ParseRecoveryTokenSet::new(self.bogus_kind, token_set![T![,], T!['}'], T![')'], T![
            ']'
          ]]),
          |p, range| expected_node(element_name, range, p),
        )
      },
    }
  }

  fn separating_element_kind(&mut self) -> Self::Kind {
    T![,]
  }

  fn allow_trailing_separating_element(&self) -> bool {
    true
  }
}
