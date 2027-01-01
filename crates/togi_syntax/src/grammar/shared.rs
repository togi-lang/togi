use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::expected_node,
  parse_lists::{ParseNodeList, ParseSeparatedList},
  parse_recovery::{ParseRecoveryTokenSet, RecoveryResult},
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
  token_set,
  token_source::TokenSource,
};
use biome_rowan::TextRange;

use super::{
  eat_semicolons,
  expect_closing_brace,
  expect_line_break,
  expression,
  expression::parse_expression,
  list::Delimited,
  pattern::parse_pattern,
  statements::parse_statement,
  types::parse_type,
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
pub fn parse_name(p: &mut TogiParser) -> ParsedSyntax {
  if !p.at(IDENT) {
    return Absent;
  }
  let m = p.start();
  p.bump(IDENT);
  Present(m.complete(p, TOGI_NAME))
}

/// A name that may be a keyword, remapped to an identifier token so that it
/// fits a `TogiName` slot: an imported or exported name such as `default`.
/// The text keeps the keyword spelling; recording that it was a keyword is
/// the caller's job, before this remaps it.
pub(super) fn parse_name_or_keyword(p: &mut TogiParser) -> ParsedSyntax {
  if p.at(IDENT) {
    return parse_name(p);
  }
  if !p.cur().is_keyword() {
    return Absent;
  }
  let m = p.start();
  p.bump_remap(IDENT);
  Present(m.complete(p, TOGI_NAME))
}

/// `(a, b: T)`. A method's first parameter may be `self`.
pub(super) fn parse_parameters(p: &mut TogiParser) {
  // Without `(` there is no parameters node at all (the slot stays
  // empty, as for struct fields): completing an empty node would
  // leave its list slot missing, and the typed `items()` accessor
  // panics on that shape instead of reading as no parameters.
  if !p.at(T!['(']) {
    p.expect(T!['(']);
    return;
  }
  let m = p.start();
  p.bump(T!['(']);
  p.with_newlines(false, |p| {
    Delimited {
      list_kind: TOGI_PARAMETER_LIST,
      close: T![')'],
      element_name: "parameter",
      bogus_kind: TOGI_BOGUS,
      parse_element: parse_parameter,
    }
    .parse_list(p);
  });
  p.expect(T![')']);
  m.complete(p, TOGI_PARAMETERS);
}

pub(super) fn parse_parameter(p: &mut TogiParser) -> ParsedSyntax {
  let m = p.start();
  if p.at(T![self]) || p.at(T![mut]) {
    // `self` stays a name (a method's receiver is never a pattern): it is
    // an identifier pattern whose name token is the remapped `self`
    // keyword, as member names after `.` already are. `mut self` (S3)
    // is the same pattern with its `mut` token, a mutable receiver
    // copy like any `mut x` parameter.
    let pattern = p.start();
    if p.at(T![mut]) {
      p.bump(T![mut]);
    }
    if p.at(T![self]) {
      let name = p.start();
      p.bump_remap(IDENT);
      name.complete(p, TOGI_NAME);
    } else {
      parse_name(p).or_add_diagnostic(p, |p, range| expected_node("name", range, p));
    }
    pattern.complete(p, TOGI_IDENTIFIER_PATTERN);
  } else if parse_pattern(p).is_absent() {
    m.abandon(p);
    return Absent;
  }
  // `a?: Int` is the TypeScript optional-parameter habit (ADR-0008): the
  // `?` is skipped as trivia and the annotation still parses.
  if p.at(T![?]) {
    let range = p.cur_range();
    p.parse_as_skipped_trivia_tokens(|p| p.bump(T![?]));
    p.error(
      p.err_builder("togi has no optional parameters", range)
        .with_hint(
          "togi has no optional parameters; take an `Option`: `a: Option<Int>`, \
         and pass `None` where the argument is absent",
        ),
    );
  }
  if p.at(T![:]) {
    parse_type_annotation(p);
  }
  // `b = 2` is the JavaScript/TypeScript default-parameter habit
  // (ADR-0008): diagnosed at the `=`, and the default value is skipped as
  // trivia so the parameter list still parses.
  if p.at(T![=]) {
    let range = p.cur_range();
    p.parse_as_skipped_trivia_tokens(|p| {
      let mut depth = 0_i32;
      loop {
        if p.at(EOF) || (depth == 0 && (p.at(T![,]) || p.at(T![')']))) {
          break;
        }
        if matches!(p.cur(), T!['('] | T!['['] | T!['{']) {
          depth += 1;
        } else if matches!(p.cur(), T![')'] | T![']'] | T!['}']) {
          depth -= 1;
          if depth < 0 {
            break;
          }
        }
        p.bump_any();
      }
    });
    p.error(
      p.err_builder("togi has no default parameters", range)
        .with_hint(
          "togi has no default parameters; take an `Option` and unwrap it in \
         the body, or pass the value explicitly",
        ),
    );
  }
  Present(m.complete(p, TOGI_PARAMETER))
}

/// `: Type`; the caller has checked the `:` is next.
pub(super) fn parse_type_annotation(p: &mut TogiParser) {
  let m = p.start();
  p.bump(T![:]);
  parse_type(p).or_add_diagnostic(p, |p, range| expected_node("type", range, p));
  m.complete(p, TOGI_TYPE_ANNOTATION);
}

/// The expression after an `=` the caller is sitting on. A missing
/// expression is reported at the `=` itself, not at the first token of the
/// next line, which already starts something else.
pub(super) fn parse_expression_after_eq(p: &mut TogiParser) -> ParsedSyntax {
  let eq_range = p.cur_range();
  let operator = p.cur().to_string().unwrap_or("=");
  p.bump_any();
  match parse_expression(p) {
    Present(expression) => Present(expression),
    Absent => {
      p.error(
        p.err_builder(
          format!("expected an expression after `{operator}`"),
          eq_range,
        )
        .with_hint(format!(
          "add the expression on the same line as the `{operator}`"
        )),
      );
      Absent
    },
  }
}

/// `= expr` or a block. A block whose contents look like record fields
/// (`fn f() { x: 1 }`) is the record-body habit (ADR-0008): the `{` starts
/// a block, and a record body is written `= { x: 1 }`.
pub(super) fn parse_function_body(p: &mut TogiParser) {
  match p.cur() {
    T![=] => {
      let m = p.start();
      parse_expression_after_eq(p).ok();
      m.complete(p, TOGI_EXPRESSION_BODY);
    },
    T!['{'] if expression::at_record_start(p) => {
      let open_range = p.cur_range();
      let diagnostics_before = p.diagnostics_len();
      let fixes_before = p.fixes_len();
      parse_block(p);
      // The block's own errors (the `:` after the field name) are the
      // habit's cascade: one diagnostic at the `{` stands instead.
      p.truncate_diagnostics(diagnostics_before, fixes_before);
      p.error(
        p.err_builder("this `{` is a block, not a record body", open_range)
          .with_hint("a record body is `= { x: 1 }`: write the body after `=`"),
      );
      p.add_fix(open_range, Fix {
        safety: FixSafety::Exact,
        message: "make the body a record body: `= { … }`".to_owned(),
        edits: vec![TextEdit {
          range: TextRange::empty(open_range.start()),
          replacement: "= ".to_owned(),
        }],
      });
    },
    T!['{'] => {
      parse_block(p);
    },
    _ => p.error(p.err_builder(
      "expected `=` or `{` to start the function body",
      p.cur_range(),
    )),
  }
}

/// `{ statements }`, where line breaks separate statements.
pub fn parse_block(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let open_range = p.cur_range();
  p.bump(T!['{']);
  p.enter_statement_list();
  p.with_newlines(true, |p| StatementList.parse_list(p));
  p.exit_statement_list();
  expect_closing_brace(p, open_range);
  m.complete(p, TOGI_BLOCK_EXPRESSION)
}

/// Whether the current token starts a top-level item on a fresh line: the
/// signature of a missing `}` above a block, where the block's statement
/// list ends so the following items still parse as items. A local `fn`
/// (`fn name(…)`, ticket 04) is a statement inside the block, so a `fn`
/// ends the list only at column zero — the flush-left shape of the
/// items after a missing `}` — never when indented as block content.
pub(super) fn at_item_line_start(p: &mut TogiParser) -> bool {
  if !p.has_preceding_line_break() {
    return false;
  }
  match p.cur() {
    T![fn] => p.lookahead(1) == IDENT && at_column_zero(p),
    // `export fn` does not end the block: inside a block it is the
    // local-`fn` diagnostic (ticket 04), handled as a statement.
    T![export] => p.lookahead(1) != T![fn],
    T![struct] | T![enum] | T![type] | T![effect] => true,
    // `import.meta…` at statement position is an expression statement,
    // not an import declaration, so it does not end the block.
    T![import] => p.lookahead(1) != T![.],
    // An attribute at column zero starts the next item after a missing
    // `}`; an indented one annotates a statement in this block
    // (`#[invariant(…)]` on a `while`, ADR-0029).
    T![#] => at_column_zero(p),
    _ => false,
  }
}

/// Whether the current token is the first thing on its line (no
/// indentation): how top-level items after a missing `}` present.
pub(super) fn at_column_zero(p: &TogiParser) -> bool {
  let offset = usize::from(p.cur_range().start());
  let before = &p.source().text()[.. offset.min(p.source().text().len())];
  before.rsplit('\n').next().is_none_or(str::is_empty)
}

/// Whether the cursor starts a local `fn` declaration: `fn` plus a plain
/// name (no method receiver) opening a parameter list or generics. A
/// `fn (` closure head is an expression, not a declaration.
pub(super) fn at_local_fn(p: &mut TogiParser) -> bool {
  p.at(T![fn]) && p.lookahead(1) == IDENT && (p.lookahead(2) == T!['('] || p.lookahead(2) == T![<])
}

pub(super) struct StatementList;

impl ParseNodeList for StatementList {
  type Kind = TogiSyntaxKind;
  type Parser<'source> = TogiParser<'source>;

  const LIST_KIND: Self::Kind = TOGI_STATEMENT_LIST;

  fn parse_element(&mut self, p: &mut Self::Parser<'_>) -> ParsedSyntax {
    let statement = parse_statement(p);
    p.note_statement_element(
      statement.kind(p) == Some(TOGI_EXPRESSION_STATEMENT) && p.current_statement_pure(),
    );
    if statement.is_present() && !eat_semicolons(p, T!['}']) {
      expect_line_break(p, "statement", T!['}']);
    }
    statement
  }

  fn is_at_list_end(&self, p: &mut Self::Parser<'_>) -> bool {
    p.at(T!['}']) || at_item_line_start(p)
  }

  fn recover(&mut self, p: &mut Self::Parser<'_>, parsed: ParsedSyntax) -> RecoveryResult {
    parsed.or_recover_with_token_set(
      p,
      &ParseRecoveryTokenSet::new(TOGI_BOGUS_STATEMENT, token_set![T!['}']])
        .enable_recovery_on_line_break(),
      |p, range| expected_node("statement", range, p),
    )
  }
}
