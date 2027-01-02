use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::expected_node,
  parse_lists::ParseNodeList,
  parse_recovery::{ParseRecoveryTokenSet, RecoveryResult},
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
  token_set,
};
use biome_rowan::TextRange;

/// `match subject { pattern (if guard)? => body }`; like `if`, an
/// expression. The subject stops before the `{` that opens the arms,
/// because a block is not an infix or postfix continuation. Inside the
/// braces line breaks are significant again, whatever the context outside
/// is, so that arms stay separated by newlines (and a `-1` arm is not glued
/// to the body before it).
use super::parse_expression;
use super::{
  super::{
    eat_semicolons,
    expect_closing_brace,
    expect_line_break,
    parse_block,
    parse_name,
    parse_parameters,
    pattern::parse_pattern,
  },
  operators::parse_match_guard,
  record::parse_record,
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
pub(super) fn parse_match_expression(p: &mut TogiParser, subjectless_ok: bool) -> CompletedMarker {
  let m = p.start();
  let match_range = p.cur_range();
  p.bump(T![match]);
  if p.at(T!['{']) {
    // No subject: only the `expr |> match { … }` form (ADR-0008) allows
    // it, and the caller (`parse_binary`, at a `|>`) is the only place
    // that passes `subjectless_ok`. The arms still parse either way.
    if !subjectless_ok {
      p.error(
        p.err_builder("a `match` needs a subject", match_range)
          .with_hint(
            "write the subject first: `match value { … }`, or pipe into \
             the match: `value |> match { … }`",
          ),
      );
    }
  } else {
    // A bare struct literal subject would clash with the arms block.
    p.with_struct_literals_banned(true, |p| {
      parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    });
  }
  let mut open_range = None;
  if p.at(T!['{']) {
    open_range = Some(p.cur_range());
    p.bump(T!['{']);
    p.with_newlines(true, |p| MatchArmList.parse_list(p));
  } else {
    p.error(p.err_builder("expected `{` to start the match arms", p.cur_range()));
    // Still complete an (empty) arms list: the typed `arms()`
    // accessor reads the slot as a list node and panics when the
    // slot is empty, so a missing `{` must not leave it vacant.
    let arms = p.start();
    arms.complete(p, TOGI_MATCH_ARM_LIST);
  }
  match open_range {
    Some(open_range) => expect_closing_brace(p, open_range),
    None => {
      p.expect(T!['}']);
    },
  }
  m.complete(p, TOGI_MATCH_EXPRESSION)
}
pub(super) struct MatchArmList;
impl ParseNodeList for MatchArmList {
  type Kind = TogiSyntaxKind;
  type Parser<'source> = TogiParser<'source>;

  const LIST_KIND: Self::Kind = TOGI_MATCH_ARM_LIST;

  fn parse_element(&mut self, p: &mut Self::Parser<'_>) -> ParsedSyntax {
    parse_match_arm(p)
  }

  fn is_at_list_end(&self, p: &mut Self::Parser<'_>) -> bool {
    p.at(T!['}']) || p.at(EOF)
  }

  fn recover(&mut self, p: &mut Self::Parser<'_>, parsed: ParsedSyntax) -> RecoveryResult {
    // Recovery stops at the next line break, so a broken arm never swallows
    // the arms after it.
    parsed.or_recover_with_token_set(
      p,
      &ParseRecoveryTokenSet::new(TOGI_BOGUS_MATCH_ARM, token_set![T!['}']])
        .enable_recovery_on_line_break(),
      |p, range| expected_node("match arm", range, p),
    )
  }
}
/// `pattern (if guard)? => body`. The body is an expression, so one that
/// starts with `{` is a record literal, as everywhere in expression
/// position.
pub(super) fn parse_match_arm(p: &mut TogiParser) -> ParsedSyntax {
  if p.at(T!['}']) || p.at(EOF) {
    return Absent;
  }
  let m = p.start();
  if parse_pattern(p).is_absent() {
    p.error(expected_node("pattern", p.cur_range(), p));
    if !p.at(T![=>]) {
      // Let the list recover: skip the rest of this arm's line as bogus.
      m.abandon(p);
      return Absent;
    }
  }
  if p.at(T![if]) {
    let guard = p.start();
    p.bump(T![if]);
    // Not `parse_expression`: in a guard a bare identifier must not
    // swallow the arm's `=>` as an arrow closure (see
    // `parse_match_guard` in `operators.rs`).
    parse_match_guard(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    guard.complete(p, TOGI_MATCH_GUARD);
  }
  let arrow_range = p.cur_range();
  p.expect(T![=>]);
  parse_arm_body(p, arrow_range);
  // A comma after an arm (including a trailing one) separates arms on one
  // line; without one, the next arm must start on a new line. The comma
  // belongs to the arm node, so the arm list holds nothing but arms.
  if !p.eat(T![,]) && !eat_semicolons(p, T!['}']) {
    expect_line_break(p, "match arm", T!['}']);
  }
  Present(m.complete(p, TOGI_MATCH_ARM))
}
/// The body after `=>`: `{` starts a block, anything else is an expression,
/// so a record value is written `({ … })`. A line ending in `=>` continues
/// on the next line, like a line ending in `=` (ADR-0008): the body may
/// start there. The one exception is a missing body, where the next line
/// starts the next arm (`pattern => …`): that is reported at the `=>` and
/// nothing is consumed, so the next arm still parses as an arm.
pub(super) fn parse_arm_body(p: &mut TogiParser, arrow_range: TextRange) {
  if p.has_preceding_line_break() && next_line_starts_arm(p) {
    p.error(
      p.err_builder("expected an expression after `=>`", arrow_range)
        .with_hint("add the arm body after the `=>` (a record value is written `({ … })`)"),
    );
  } else if p.at(T!['{']) && at_record_start(p) {
    // `=> { value: v }`: a `{` after `=>` starts a block, so a body that
    // looks like record fields is the record habit — parse it as a record
    // under a diagnostic whose fix parenthesizes it.
    let record = parse_record(p);
    let range = record.range(p);
    p.error(
      p.err_builder("a `{` after `=>` starts a block, not a record", range)
        .with_hint("wrap the record in parentheses: `({ value: v })`"),
    );
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: "wrap the record in parentheses".to_owned(),
      edits: vec![
        TextEdit {
          range: TextRange::empty(range.start()),
          replacement: "(".to_owned(),
        },
        TextEdit {
          range: TextRange::empty(range.end()),
          replacement: ")".to_owned(),
        },
      ],
    });
  } else if p.at(T!['{']) {
    parse_block(p);
  } else {
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  }
}
/// Whether the line at the cursor (just after a `=>` at a line end) starts
/// another arm: a `=>` at bracket depth zero within the next few tokens,
/// before a comma or the closing `}`. A body expression on that line has no
/// top-level `=>`, so it is not mistaken for an arm.
pub(super) fn next_line_starts_arm(p: &mut TogiParser) -> bool {
  let mut depth = 0_i32;
  for index in 0 .. 32 {
    let (kind, line_break) = p.lookahead_with_line_break(index);
    // The scan stays on the line the body would start on: a token after a
    // further line break belongs to a later arm, not to this line's shape.
    if index > 0 && line_break && depth == 0 {
      return false;
    }
    match kind {
      T!['('] | T!['['] | T!['{'] => depth += 1,
      T![')'] | T![']'] => depth -= 1,
      T!['}'] => {
        if depth == 0 {
          return true;
        }
        depth -= 1;
      },
      T![=>] if depth == 0 => return true,
      T![,] if depth == 0 => return false,
      EOF => return true,
      _ => {},
    }
  }
  false
}
/// Whether the `{` at the cursor opens record fields (`name: value`)
/// rather than a block: an identifier, keyword or string key followed
/// by `:`.
pub(in crate::grammar) fn at_record_start(p: &mut TogiParser) -> bool {
  let first = p.lookahead(1);
  (first == IDENT || first.is_plain_string_literal() || first.is_keyword())
    && p.lookahead(2) == T![:]
}
/// `handle expr { clauses }` (ADR-0007): an expression that interprets the
/// effects performed by `expr`. The handled expression stops before the `{`
/// that opens the clauses, because a block is not an infix or postfix
/// continuation.
pub(super) fn parse_handle_expression(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![handle]);
  if p.at(T!['{']) {
    // A `{` directly after `handle` starts a statement block subject:
    // `handle { stmts } { clauses }`. A record literal subject is
    // written parenthesized, `handle ({ a: 1 }) { … }`, as with match.
    parse_block(p);
  } else {
    // A bare struct literal here would clash with the clauses block.
    p.with_struct_literals_banned(true, |p| {
      parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    });
  }
  if p.at(T!['{']) {
    let open_range = p.cur_range();
    p.bump(T!['{']);
    p.with_newlines(true, |p| HandlerClauseList.parse_list(p));
    expect_closing_brace(p, open_range);
  } else {
    p.error(p.err_builder("expected `{` to start the handler clauses", p.cur_range()));
  }
  m.complete(p, TOGI_HANDLE_EXPRESSION)
}
pub(super) struct HandlerClauseList;
impl ParseNodeList for HandlerClauseList {
  type Kind = TogiSyntaxKind;
  type Parser<'source> = TogiParser<'source>;

  const LIST_KIND: Self::Kind = TOGI_HANDLER_CLAUSE_LIST;

  fn parse_element(&mut self, p: &mut Self::Parser<'_>) -> ParsedSyntax {
    parse_handler_clause(p)
  }

  fn is_at_list_end(&self, p: &mut Self::Parser<'_>) -> bool {
    p.at(T!['}'])
  }

  fn recover(&mut self, p: &mut Self::Parser<'_>, parsed: ParsedSyntax) -> RecoveryResult {
    parsed.or_recover_with_token_set(
      p,
      &ParseRecoveryTokenSet::new(TOGI_BOGUS, token_set![T!['}']]).enable_recovery_on_line_break(),
      |p, range| expected_node("handler clause", range, p),
    )
  }
}
/// `abort(reason) => Err(reason)` or the result-transforming
/// `return(order) => Ok(order)` (ADR-0007). The parameters are the operation's
/// argument binders, spelled like a parameter list; what a `ctl` clause binds
/// as `resume` is a semantic question the parser does not settle (ADR-0016
/// names it, but gives it no binder syntax).
///
/// Clauses are separated by line breaks, like statements: neither a trailing
/// comma nor the `;` of ADR-0007's one-line spelling is accepted here.
pub(super) fn parse_handler_clause(p: &mut TogiParser) -> ParsedSyntax {
  let m = p.start();
  let kind = match p.cur() {
    T![return] => {
      p.bump(T![return]);
      TOGI_RETURN_CLAUSE
    },
    IDENT => {
      parse_name(p).ok();
      TOGI_OPERATION_CLAUSE
    },
    _ => {
      m.abandon(p);
      return Absent;
    },
  };
  parse_parameters(p);
  let arrow_range = p.cur_range();
  p.expect(T![=>]);
  parse_arm_body(p, arrow_range);
  // As with match arms, a comma (trailing included) separates clauses on one
  // line; without one, the next clause must start on a new line.
  if !p.eat(T![,]) && !eat_semicolons(p, T!['}']) {
    expect_line_break(p, "handler clause", T!['}']);
  }
  Present(m.complete(p, kind))
}
