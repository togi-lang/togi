use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::expected_node,
  parse_lists::ParseSeparatedList,
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
  token_source::TokenSource,
};
use biome_rowan::TextRange;

use super::{
  super::{
    ASSIGNMENT_OPERATORS,
    jsx::{is_jsx_start, parse_jsx_tag},
    list::Delimited,
    parse_name,
  },
  call::parse_pipe_closure,
  closure::{
    arrow_parameters_ahead,
    async_arrow_ahead,
    parse_arrow_closure_ident,
    parse_arrow_closure_parameters,
    parse_async_arrow_closure,
    parse_fn_closure,
    parse_foreign_expression,
    parse_prefix_habit,
  },
  control::{
    parse_if_expression,
    parse_new,
    parse_null_habit,
    parse_regex_habit,
    parse_spread_expression,
    parse_switch_habit,
    parse_throw_habit,
    parse_typeof_habit,
    parse_unsafe_expression,
    switch_ahead,
  },
  diagnose_foreign_string_literal,
  match_expr::{parse_handle_expression, parse_match_expression},
  operators::{parse_binary, turbofish_ahead, turbofish_ahead_allowing_dotted},
  parse_expression,
  postfix::{diagnose_missing_turbofish, parse_member_name, parse_turbofish},
  record::parse_record,
  starts_operand,
  template::parse_template,
};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{
  TogiSyntaxKind::{self, *},
  parser::TogiParser,
};
pub(super) fn parse_primary(
  p: &mut TogiParser,
  min_power: u8,
  in_match_guard: bool,
) -> ParsedSyntax {
  let parsed = match p.cur() {
    TOGI_NUMBER_LITERAL => literal(p, TOGI_NUMBER_LITERAL_EXPRESSION),
    TOGI_STRING_LITERAL => literal(p, TOGI_STRING_LITERAL_EXPRESSION),
    T![true] | T![false] => literal(p, TOGI_BOOLEAN_LITERAL_EXPRESSION),
    TOGI_STRING_HEAD => parse_template(p),
    // `return`/`break`/`continue` are `Never` expressions (ADR-0008): as a
    // primary they are usable as a match-arm body or an `= expr` body.
    // In statement position the statement forms below (in `mod.rs`) win,
    // because statements are parsed before expression statements.
    T![return] => parse_return_expression(p, min_power),
    T![break] => literal(p, TOGI_BREAK_EXPRESSION),
    T![continue] => literal(p, TOGI_CONTINUE_EXPRESSION),
    IDENT if p.cur_text() == "throw" => parse_throw_habit(p, TOGI_BOGUS_EXPRESSION),
    IDENT if p.cur_text() == "switch" && switch_ahead(p) =>
      parse_switch_habit(p, TOGI_BOGUS_EXPRESSION),
    IDENT if p.cur_text() == "typeof" => parse_typeof_habit(p),
    IDENT if p.cur_text() == "null" => parse_null_habit(p),
    // `async () => …` / `async x => …`: the JavaScript async-arrow
    // habit, kept in a bogus expression under `togi/habit-async` (see
    // `parse_async_arrow_closure`). It precedes the bare-ident arrow
    // and the path reading below, both of which would cascade on the
    // `=>`; a match guard keeps its own `=>` (see the guard note on
    // the bare-ident arrow below).
    IDENT if !in_match_guard && p.cur_text() == "async" && async_arrow_ahead(p) =>
      parse_async_arrow_closure(p),
    T![/] => parse_regex_habit(p),
    // A bare-ident arrow (`x => …`) is a closure everywhere a primary
    // may start — a binary operand included (`1 |> a => …`, whose right
    // operand parses at the pipe's binding power) — except directly in
    // a match-arm guard (`v if v > limit => …`): there the `=>` after
    // the guard opens the arm body, and swallowing it here lost the
    // arrow. `in_match_guard` is set only by the guard's own operator
    // recursion (see `parse_match_guard` in `operators.rs`); bracketed
    // subexpressions inside a guard re-enter unsuppressed.
    IDENT if !in_match_guard && p.lookahead(1) == T![=>] => parse_arrow_closure_ident(p),
    T![mut] if !in_match_guard && p.lookahead(1) == IDENT && p.lookahead(2) == T![=>] =>
      parse_arrow_closure_ident(p),
    IDENT | T![self] => parse_path(p, false),
    T!['('] if arrow_parameters_ahead(p) => parse_arrow_closure_parameters(p),
    T!['('] => parse_parenthesized_or_tuple(p),
    T![await] => parse_prefix_habit(p, "await", ".await"),
    T![try] => parse_prefix_habit(p, "try", ".try"),
    T!['['] => parse_array(p),
    T!['{'] => parse_record(p),
    T![fn] if p.lookahead(1) == T!['('] => parse_fn_closure(p),
    T![|] | T![||] => parse_pipe_closure(p),
    T![class] | T![impl] => parse_foreign_expression(p),
    T![new] => parse_new(p),
    // `import.meta`: a primary (further `.url` etc. are postfix members).
    T![import] if p.lookahead(1) == T![.] => parse_import_meta(p),
    T![...] => parse_spread_expression(p),
    T![unsafe] => parse_unsafe_expression(p),
    T![<] if is_jsx_start(p) => parse_jsx_tag(p, true),
    T![if] => parse_if_expression(p),
    T![match] => parse_match_expression(p, false),
    T![handle] => parse_handle_expression(p),
    ERROR_TOKEN => {
      // `@` is silent in the lexer so the attribute habit is the only
      // diagnostic here (see `parse_at_attribute` in `mod.rs`); other
      // error tokens were already reported by the lexer.
      if p.cur_text() == "@" {
        let range = p.cur_range();
        p.error(
          p.err_builder("`@` is not togi syntax", range)
            .with_hint("attributes use `#[…]`: write `#[test]`"),
        );
      }
      literal(p, TOGI_BOGUS_EXPRESSION)
    },
    _ => return Absent,
  };
  Present(parsed)
}
/// `return expr` as an expression (ADR-0008). The value must start on the
/// same line, as for the statement form; it parses at the binding power the
/// caller is already inside.
pub(super) fn parse_return_expression(p: &mut TogiParser, min_power: u8) -> CompletedMarker {
  let m = p.start();
  p.bump(T![return]);
  if !p.has_preceding_line_break() {
    parse_binary(p, min_power).ok();
  } else if starts_operand(p, 0) {
    p.error(
      p.err_builder(
        "an expression on the line after `return` is a new statement",
        p.cur_range(),
      )
      .with_hint(
        "put the value on the same line as the `return`: `return value`; \
         a line break after `return` ends it",
      ),
    );
  }
  m.complete(p, TOGI_RETURN_EXPRESSION)
}
/// A node holding exactly the current token.
pub(in crate::grammar) fn literal(p: &mut TogiParser, kind: TogiSyntaxKind) -> CompletedMarker {
  // Double-quoted and backtick plain strings lex as string literals; flag
  // them here so every string-literal position (expressions, module sources,
  // record keys) gets the habit diagnostic (ADR-0008).
  if kind == TOGI_STRING_LITERAL_EXPRESSION {
    diagnose_foreign_string_literal(p);
  }
  let m = p.start();
  p.bump_any();
  m.complete(p, kind)
}
/// `import.meta`: only `meta` may follow `import.` (member accesses on
/// the result, like `.url`, parse as ordinary postfix members).
pub(super) fn parse_import_meta(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![import]);
  p.bump(T![.]);
  let name_range = p.cur_range();
  let is_meta = p.cur_text() == "meta";
  parse_member_name(p);
  if !is_meta {
    p.error(
      p.err_builder("expected `meta` after `import.`", name_range)
        .with_hint("write `import.meta` for the module metadata object"),
    );
  }
  m.complete(p, TOGI_IMPORT_META_EXPRESSION)
}
/// `name`, `Type::item`, `self`, with an optional turbofish. After
/// `new` (`allow_dotted_turbofish`) there is no comparison reading of
/// the `<`, so a dotted type name inside the type arguments
/// (`new Promise<http.Server>(…)`) still counts as a missing-turbofish
/// habit; everywhere else the comparison-safe scan applies.
pub(super) fn parse_path(p: &mut TogiParser, allow_dotted_turbofish: bool) -> CompletedMarker {
  let m = p.start();
  parse_path_segment_list(p);
  if p.at(T![::]) {
    parse_turbofish(p);
  } else if p.at(T![<])
    && if allow_dotted_turbofish {
      turbofish_ahead_allowing_dotted(p)
    } else {
      turbofish_ahead(p)
    }
  {
    diagnose_missing_turbofish(p);
  }
  m.complete(p, TOGI_PATH_EXPRESSION)
}
/// `name (:: segment)*`, stopping before a turbofish `::<`. Shared with
/// variant patterns (`Shape::Circle(radius)`).
pub(in crate::grammar) fn parse_path_segment_list(p: &mut TogiParser) -> CompletedMarker {
  let segments = p.start();
  parse_path_segment(p);
  while p.at(T![::]) && p.lookahead(1) != T![<] {
    p.bump(T![::]);
    // After `::`, any keyword is a name, as after `.` (`Map::new`, `Int::from`).
    if p.at(T![self]) {
      literal(p, TOGI_SELF);
    } else if p.at(IDENT) || TogiSyntaxKind::from_keyword(p.cur_text()).is_some() {
      parse_member_name(p);
    } else {
      p.error(expected_node("name", p.cur_range(), p));
      break;
    }
  }
  segments.complete(p, TOGI_PATH_SEGMENT_LIST)
}
pub(super) fn parse_path_segment(p: &mut TogiParser) {
  if p.at(T![self]) {
    literal(p, TOGI_SELF);
  } else {
    parse_name(p).ok();
  }
}
/// `(expr)`, `()`, `(a,)` or `(a, b)`. An assignment inside the
/// parentheses (`(x = 2)`) is the JavaScript habit: assignment is a
/// statement, not a value (ADR-0008), so the whole form stays bogus under
/// one diagnostic.
pub(super) fn parse_parenthesized_or_tuple(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T!['(']);
  // (left range, operator range) when the assignment habit fires.
  let mut assignment: Option<(TextRange, TextRange)> = None;
  let is_tuple = p.with_newlines(false, |p| {
    // Parenthesized, a struct literal is safe in a header (ADR-0008).
    p.with_struct_literals_banned(false, |p| parse_parenthesized_contents(p, &mut assignment))
  });
  p.expect(T![')']);
  if let Some((left_range, eq_range)) = assignment {
    let completed = m.complete(p, TOGI_BOGUS_EXPRESSION);
    let source = p.source().text();
    let left = source
      .get(usize::from(left_range.start()) .. usize::from(left_range.end()))
      .unwrap_or_default()
      .trim();
    p.error(
      p.err_builder("assignment is a statement, not a value", eq_range)
        .with_hint(format!(
          "write the assignment as its own statement: `{left} = …`"
        )),
    );
    return completed;
  }
  m.complete(
    p,
    if is_tuple {
      TOGI_TUPLE_EXPRESSION
    } else {
      TOGI_PARENTHESIZED_EXPRESSION
    },
  )
}
/// The contents of `( … )` after the opening paren: `()` / `(a,)` /
/// `(a, b)` tuples, one parenthesized expression, or the assignment
/// habit (recorded in `assignment`).
pub(super) fn parse_parenthesized_contents(
  p: &mut TogiParser,
  assignment: &mut Option<(TextRange, TextRange)>,
) -> bool {
  let list = p.start();
  if p.at(T![')']) {
    list.complete(p, TOGI_TUPLE_ELEMENT_LIST);
    return true;
  }
  let first = parse_expression(p);
  let first_range = match &first {
    Present(expression) => Some(expression.range(p)),
    Absent => None,
  };
  first.or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  if p.at_ts(ASSIGNMENT_OPERATORS) {
    *assignment = Some((first_range.unwrap_or_else(|| p.cur_range()), p.cur_range()));
    p.bump_any();
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    list.abandon(p);
    return false;
  }
  if !p.at(T![,]) {
    list.abandon(p);
    return false;
  }
  while p.eat(T![,]) && !p.at(T![')']) {
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  }
  list.complete(p, TOGI_TUPLE_ELEMENT_LIST);
  true
}
pub(super) fn parse_array(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T!['[']);
  p.with_newlines(false, |p| {
    p.with_struct_literals_banned(false, |p| {
      Delimited {
        list_kind: TOGI_ARRAY_ELEMENT_LIST,
        close: T![']'],
        element_name: "expression",
        bogus_kind: TOGI_BOGUS_EXPRESSION,
        parse_element: parse_expression,
      }
      .parse_list(p);
    });
  });
  p.expect(T![']']);
  m.complete(p, TOGI_ARRAY_EXPRESSION)
}
