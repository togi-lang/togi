use biome_parser::{
  CompletedMarker,
  Marker,
  Parser,
  TokenSet,
  diagnostic::expected_node,
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
  token_set,
};
use biome_rowan::TextRange;

use super::{
  attributes::parse_attributes,
  declarations::parse_fn_declaration,
  expression::{
    literal,
    parse_expression,
    parse_if_condition,
    parse_switch_habit,
    parse_throw_habit,
    starts_operand,
    switch_ahead,
  },
  parse_type_annotation,
  pattern::parse_pattern,
  shared::{at_local_fn, parse_block, parse_expression_after_eq},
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
pub(super) fn parse_statement(p: &mut TogiParser) -> ParsedSyntax {
  // An attributed `while` (`#[invariant(…)]`, ADR-0029): the attributes
  // belong to the loop statement, so they are parsed inside its marker.
  // Any other attributed statement is a syntax error below.
  if p.at(T![#]) {
    let m = p.start();
    parse_attributes(p).ok();
    if p.at(T![while]) {
      return Present(parse_while_statement(p, m));
    }
    let completed = m.complete(p, TOGI_BOGUS_STATEMENT);
    p.error(
      p.err_builder(
        "expected a `while` loop after the attributes",
        completed.range(p),
      )
      .with_hint(
        "loop attributes annotate a `while` statement: `#[invariant(…)]` \
         on the line before `while … { … }`",
      ),
    );
    return Present(completed);
  }
  // `const`/`var` are the JS habit for `let`; `loop { … }` is Rust's for
  // `while true { … }` (ADR-0008). Both parse as their togi form under a
  // habit diagnostic.
  if p.at(IDENT) && matches!(p.cur_text(), "const" | "var") {
    return Present(parse_let_statement(p));
  }
  if p.at(IDENT) && p.cur_text() == "loop" {
    return Present(parse_loop_statement(p));
  }
  // `throw e` is the JavaScript habit: there is no `throw` statement
  // (ADR-0013); the habit diagnostic points to `panic(…)`.
  if p.at(IDENT) && p.cur_text() == "throw" {
    return Present(parse_throw_habit(p, TOGI_BOGUS_STATEMENT));
  }
  // `switch (x) { case … }` is the JavaScript habit for `match` (ADR-0008).
  if p.at(IDENT) && p.cur_text() == "switch" && switch_ahead(p) {
    return Present(parse_switch_habit(p, TOGI_BOGUS_STATEMENT));
  }
  // A local `fn` declaration (ticket 04): hoisted within the block. An
  // `export` before it is diagnosed and dropped by the fix — a local
  // `fn` is private to its block.
  if at_local_fn(p) {
    let m = p.start();
    return Present(parse_fn_declaration(p, m));
  }
  if p.at(T![export]) && p.lookahead(1) == T![fn] {
    let m = p.start();
    let range = p.cur_range();
    p.bump(T![export]);
    p.error(
      p.err_builder("a local `fn` cannot be exported", range)
        .with_hint("drop `export`: a `fn` declared inside a block is private to that block"),
    );
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: "remove `export`".to_owned(),
      edits: vec![TextEdit {
        range,
        replacement: String::new(),
      }],
    });
    return Present(parse_fn_declaration(p, m));
  }
  match p.cur() {
    T![let] => Present(parse_let_statement(p)),
    T![return] => Present(parse_return_statement(p)),
    T![for] => Present(parse_for_statement(p)),
    T![while] => {
      let m = p.start();
      Present(parse_while_statement(p, m))
    },
    T![break] => Present(literal(p, TOGI_BREAK_STATEMENT)),
    T![continue] => Present(literal(p, TOGI_CONTINUE_STATEMENT)),
    _ => parse_expression_or_assignment_statement(p),
  }
}
/// `let pat (: Type)? = expr (else { ... })?`
///
/// An `else` on the line after the initializer still binds to this `let`:
/// it cannot start a statement, so the newline rule does not end the
/// statement before it.
/// `loop { … }`: kept in a bogus statement; the fix rewrites the keyword
/// to `while true`, after which the block parses as a `while` body.
pub(super) fn parse_loop_statement(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let range = p.cur_range();
  p.bump(IDENT);
  if p.at(T!['{']) {
    parse_block(p);
  } else {
    p.error(p.err_builder("expected `{` after `loop`", p.cur_range()));
  }
  let completed = m.complete(p, TOGI_BOGUS_STATEMENT);
  p.error(
    p.err_builder("`loop` is not togi syntax", range)
      .with_hint("an endless loop is `while true { … }`"),
  );
  p.add_fix(range, Fix {
    safety: FixSafety::Exact,
    message: "replace `loop` with `while true`".to_owned(),
    edits: vec![TextEdit {
      range,
      replacement: "while true".to_owned(),
    }],
  });
  completed
}
pub(super) fn parse_let_statement(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  if p.at(T![let]) {
    p.bump(T![let]);
  } else {
    // `const x = …` / `var x = …`: remapped to `let` so the statement
    // parses normally under its habit diagnostic.
    let range = p.cur_range();
    let keyword = p.cur_text().to_owned();
    p.bump_remap(T![let]);
    p.error(
      p.err_builder(format!("`{keyword}` is not togi syntax"), range)
        .with_hint("declare with `let`: `let name = …` (`let mut name = …` when it changes)"),
    );
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: format!("replace `{keyword}` with `let`"),
      edits: vec![TextEdit {
        range,
        replacement: "let".to_owned(),
      }],
    });
  }
  parse_pattern(p).or_add_diagnostic(p, |p, range| expected_node("pattern", range, p));
  if p.at(T![:]) {
    parse_type_annotation(p);
  }
  if p.at(T![=]) {
    parse_expression_after_eq(p).ok();
  } else {
    p.error(p.err_builder("expected `=` after the pattern", p.cur_range()));
  }
  if p.at(T![else]) {
    let else_clause = p.start();
    p.bump(T![else]);
    if p.at(T!['{']) {
      parse_block(p);
    } else {
      p.error(p.err_builder("expected `{` in the let-else clause", p.cur_range()));
    }
    else_clause.complete(p, TOGI_LET_ELSE_CLAUSE);
  }
  m.complete(p, TOGI_LET_STATEMENT)
}
/// `return` or `return expr`. A value on the next line is a new statement,
/// not the returned value: the newline rule ends the `return`.
pub(super) fn parse_return_statement(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![return]);
  if !p.has_preceding_line_break() {
    parse_expression(p).ok();
  } else if starts_operand(p, 0) {
    // `return⏎value`: the value is a new (dead) statement, never the
    // returned one — say so instead of silently returning nothing.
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
  m.complete(p, TOGI_RETURN_STATEMENT)
}
/// `for pat in expr { ... }`
pub(super) fn parse_for_statement(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![for]);
  // `for (let k = 0; k < 3; k++) { … }` is the C-style habit: the whole
  // parenthesized head and the body stay in one bogus statement, so the
  // body produces no further diagnostics.
  if p.at(T!['(']) && p.lookahead(1) == T![let] {
    let mut depth = 0_usize;
    loop {
      if p.at(EOF) {
        break;
      }
      if p.at(T!['(']) {
        depth += 1;
      } else if p.at(T![')']) {
        depth -= 1;
      }
      p.bump_any();
      if depth == 0 {
        break;
      }
    }
    if p.at(T!['{']) {
      parse_block(p);
    }
    let completed = m.complete(p, TOGI_BOGUS_STATEMENT);
    p.error(
      p.err_builder(
        "C-style `for` loops are not togi syntax",
        completed.range(p),
      )
      .with_hint(
        "iterate over a range: `for k in 0..3 { … }`, or `0..=3` when the \
           end is included; there is no `++` step",
      ),
    );
    return completed;
  }
  parse_pattern(p).or_add_diagnostic(p, |p, range| expected_node("pattern", range, p));
  // `for x of xs` is the JS habit: `of` remaps to `in` under its diagnostic.
  if p.at(IDENT) && p.cur_text() == "of" {
    let range = p.cur_range();
    p.bump_remap(T![in]);
    p.error(
      p.err_builder("expected `in` in a `for` loop, not `of`", range)
        .with_hint("iterate with `in`: `for x in xs`"),
    );
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: "replace `of` with `in`".to_owned(),
      edits: vec![TextEdit {
        range,
        replacement: "in".to_owned(),
      }],
    });
  } else {
    p.expect(T![in]);
  }
  // A bare struct literal in the iterable would clash with the body
  // block's `{` (ADR-0008): banned until parenthesized.
  p.with_struct_literals_banned(true, |p| {
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  });
  if p.at(T!['{']) {
    parse_block(p);
  } else {
    p.error(p.err_builder("expected `{` to start the for body", p.cur_range()));
  }
  m.complete(p, TOGI_FOR_STATEMENT)
}
/// `(#[invariant(...)]*)? while cond { ... }` or `while let pat = expr
/// { ... }`; the condition is the same as an `if` condition. The caller
/// owns `m`: a plain `while` starts a fresh marker, an attributed one
/// (`#[invariant(...)]` before it, ADR-0029) has already parsed its
/// attributes into the marker.
pub(super) fn parse_while_statement(p: &mut TogiParser, m: Marker) -> CompletedMarker {
  p.bump(T![while]);
  parse_if_condition(p);
  if p.at(T!['{']) {
    parse_block(p);
  } else {
    p.error(p.err_builder("expected `{` to start the while body", p.cur_range()));
  }
  m.complete(p, TOGI_WHILE_STATEMENT)
}
/// An expression statement, or an assignment `target = value` (or a compound
/// `target += value`) when an assignment operator follows the expression. Only a path, member or index expression is an
/// assignment target; anything else is diagnosed at the `=`.
pub(super) fn parse_expression_or_assignment_statement(p: &mut TogiParser) -> ParsedSyntax {
  let m = p.start();
  if p.at_ts(INCREMENT) {
    return parse_prefix_increment(p, m);
  }
  let first_kind = p.cur();
  let first_range = p.cur_range();
  let first_text = p.cur_text().to_owned();
  let expression = parse_expression(p);
  if expression.is_absent() {
    m.abandon(p);
    return Absent;
  }
  if p.at_ts(INCREMENT) && !p.has_preceding_line_break() {
    return parse_postfix_increment(p, m, expression);
  }
  if p.at_ts(ASSIGNMENT_OPERATORS) {
    if !matches!(
      expression.kind(p),
      Some(TOGI_PATH_EXPRESSION | TOGI_MEMBER_EXPRESSION | TOGI_INDEX_EXPRESSION)
    ) {
      p.error(p.err_builder(
        "expected a name, member or index to assign to",
        p.cur_range(),
      ));
    }
    parse_expression_after_eq(p).ok();
    return Present(m.complete(p, TOGI_ASSIGNMENT_STATEMENT));
  }
  // A statement starting with unary `+`/`-`/`!` and followed by more
  // statements computes a value nobody uses: the usual cause is a leading
  // operator meant to continue the line above (ADR-0008). The same holds
  // at the end of a block when the previous statement was a pure
  // expression statement (its value discarded): the habit is not exempt
  // just because this line became the block's value instead of
  // continuing the line above. A lone final `-1`, and one after a
  // statement that may do something (a call, `if`, `match`, `f()?`),
  // stay the block's value.
  let pure = matches!(
    expression.kind(p),
    Some(
      TOGI_PATH_EXPRESSION
        | TOGI_MEMBER_EXPRESSION
        | TOGI_INDEX_EXPRESSION
        | TOGI_BINARY_EXPRESSION
        | TOGI_UNARY_EXPRESSION
        | TOGI_CAST_EXPRESSION
        | TOGI_PARENTHESIZED_EXPRESSION
        | TOGI_NUMBER_LITERAL_EXPRESSION
        | TOGI_STRING_LITERAL_EXPRESSION
        | TOGI_TEMPLATE_EXPRESSION
    )
  );
  p.note_current_statement_pure(pure);
  let at_list_end = p.at(T!['}']) || p.at(EOF);
  if matches!(first_kind, T![+] | T![-] | T![!])
    && (!at_list_end || p.follows_expression_statement())
  {
    p.error(
      p.err_builder(
        "a line starting with a unary operator is a new statement",
        first_range,
      )
      .with_hint(format!(
        "this line does not continue the line above; to continue it, \
         end the previous line with `{first_text}` instead"
      )),
    );
  }
  Present(m.complete(p, TOGI_EXPRESSION_STATEMENT))
}
pub(super) const ASSIGNMENT_OPERATORS: TokenSet<TogiSyntaxKind> =
  token_set![T![=], T![+=], T![-=], T![*=], T![/=], T![%=]];
pub(super) const INCREMENT: TokenSet<TogiSyntaxKind> = token_set![T![++], T![--]];
/// `x++` / `x--` (a JavaScript habit, ADR-0008): diagnosed with a fix to
/// `x += 1` / `x -= 1`, kept in a bogus statement.
pub(super) fn parse_postfix_increment(
  p: &mut TogiParser,
  m: Marker,
  expression: ParsedSyntax,
) -> ParsedSyntax {
  let range = p.cur_range();
  let (operator, compound) = increment_spelling(p.cur());
  let target_end = match expression {
    Present(target) => target.range(p).end(),
    Absent => range.start(),
  };
  p.error(
    p.err_builder(format!("togi has no `{operator}`"), range)
      .with_hint(format!("write `{compound} 1`")),
  );
  p.add_fix(range, Fix {
    safety: FixSafety::Exact,
    message: format!("replace `{operator}` with `{compound} 1`"),
    edits: vec![TextEdit {
      range: TextRange::new(target_end, range.end()),
      replacement: format!(" {compound} 1"),
    }],
  });
  p.bump_any();
  Present(m.complete(p, TOGI_BOGUS_STATEMENT))
}
/// `++x` / `--x` at the start of a statement: like `x++`, with a fix that
/// moves the operator after the target as `x += 1`.
pub(super) fn parse_prefix_increment(p: &mut TogiParser, m: Marker) -> ParsedSyntax {
  let range = p.cur_range();
  let (operator, compound) = increment_spelling(p.cur());
  p.bump_any();
  let expression = parse_expression(p);
  p.error(
    p.err_builder(format!("togi has no `{operator}`"), range)
      .with_hint(format!("write `{compound} 1` after the target")),
  );
  if let Present(target) = expression {
    let target = target.range(p);
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: format!("replace `{operator}` with `{compound} 1`"),
      edits: vec![
        TextEdit {
          range: TextRange::new(range.start(), target.start()),
          replacement: String::new(),
        },
        TextEdit {
          range: TextRange::empty(target.end()),
          replacement: format!(" {compound} 1"),
        },
      ],
    });
  }
  Present(m.complete(p, TOGI_BOGUS_STATEMENT))
}
pub(super) const fn increment_spelling(kind: TogiSyntaxKind) -> (&'static str, &'static str) {
  if matches!(kind, T![--]) {
    ("--", "-=")
  } else {
    ("++", "+=")
  }
}
