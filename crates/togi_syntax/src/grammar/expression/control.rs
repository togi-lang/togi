use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::expected_node,
  parsed_syntax::ParsedSyntax::{Absent, Present},
  token_source::TokenSource,
};
use biome_rowan::TextRange;

/// `new THREE.Mesh(a, b)`: the callee is a path with member accesses but no
/// calls, so that the arguments belong to `new`.
use super::parse_expression;
use super::{
  super::{parse_block, pattern::parse_pattern},
  call::parse_call_arguments,
  operators::{parse_unary, turbofish_ahead_allowing_dotted},
  postfix::{diagnose_missing_turbofish, parse_member_name, parse_turbofish},
  primary::parse_path,
};
use crate::diagnostics::{Fix, FixSafety, TextEdit};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{
  TogiSyntaxKind::{self, *},
  parser::TogiParser,
};
pub(super) fn parse_new(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![new]);
  if p.at(IDENT) {
    // After `new` there is no comparison reading of a `<` after the
    // callee, so a missing-turbofish scan may cross the `.` of a dotted
    // type name (`new Promise<http.Server>(…)`) — see `parse_path`.
    let mut callee = parse_path(p, true);
    while p.at(T![.]) {
      let member = callee.precede(p);
      p.bump(T![.]);
      parse_member_name(p);
      if p.at(T![::]) && p.lookahead(1) == T![<] {
        parse_turbofish(p);
      } else if p.at(T![<]) && turbofish_ahead_allowing_dotted(p) {
        diagnose_missing_turbofish(p);
      }
      callee = member.complete(p, TOGI_MEMBER_EXPRESSION);
    }
  } else {
    p.error(expected_node("class name", p.cur_range(), p));
  }
  if p.at(T!['(']) {
    parse_call_arguments(p);
  } else {
    p.error(p.err_builder("expected `(` with the constructor arguments", p.cur_range()));
  }
  m.complete(p, TOGI_NEW_EXPRESSION)
}

/// `unsafe { ... }`: an expression wrapping a block (ADR-0024 uses it as a
/// value, `unsafe { Array::fromJsUnchecked(jsArray) }`), so it works anywhere
/// an expression does, including as a statement. The block's own statements
/// follow the usual newline rule.
pub(super) fn parse_unsafe_expression(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![unsafe]);
  if p.at(T!['{']) {
    p.with_unsafe(|p| {
      parse_block(p);
    });
  } else {
    p.error(p.err_builder("expected `{` after `unsafe`", p.cur_range()));
  }
  m.complete(p, TOGI_UNSAFE_EXPRESSION)
}

/// `...base` in a record, array or call arguments, as in JavaScript
/// (ADR-0008). The argument is a full expression, so it stops at the comma
/// that separates list elements.
pub(super) fn parse_spread_expression(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![...]);
  parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  m.complete(p, TOGI_SPREAD_EXPRESSION)
}

/// `if cond { ... }`, `if let pat = expr { ... }`, each with an optional
/// `else` branch (`else { ... }` or `else if ...`). An `else` on the line
/// after the closing `}` still binds to this `if`: it cannot start a
/// statement, so the newline rule does not end the expression before it.
pub(super) fn parse_if_expression(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![if]);
  parse_if_condition(p);
  if p.at(T!['{']) {
    parse_block(p);
  } else {
    p.error(p.err_builder("expected `{` to start the if body", p.cur_range()));
  }
  if p.at(T![else]) {
    let else_clause = p.start();
    p.bump(T![else]);
    if p.at(T![if]) {
      parse_if_expression(p);
    } else if p.at(T!['{']) {
      parse_block(p);
    } else {
      p.error(p.err_builder("expected `{` or `if` after `else`", p.cur_range()));
    }
    else_clause.complete(p, TOGI_ELSE_CLAUSE);
  }
  m.complete(p, TOGI_IF_EXPRESSION)
}

/// An `if` condition: a plain expression, or `let pat = expr`. The condition
/// expression stops before the `{` that opens the body, because a block is
/// not an infix or postfix continuation.
pub(in crate::grammar) fn parse_if_condition(p: &mut TogiParser) {
  // A bare struct literal here would clash with the body block (ADR-0008).
  p.with_struct_literals_banned(true, |p| parse_if_condition_inner(p));
}

pub(super) fn parse_if_condition_inner(p: &mut TogiParser) {
  let m = p.start();
  if p.at(T![let]) {
    p.bump(T![let]);
    parse_pattern(p).or_add_diagnostic(p, |p, range| expected_node("pattern", range, p));
    if p.at(T![=]) {
      super::super::parse_expression_after_eq(p).ok();
    } else {
      p.expect(T![=]);
      parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    }
    m.complete(p, TOGI_LET_CONDITION);
  } else {
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    m.complete(p, TOGI_EXPRESSION_CONDITION);
  }
}

/// `throw e`: there is no `throw` statement in togi (ADR-0013). Kept in a
/// bogus node (statement or expression, by `kind`) under a diagnostic whose
/// fix rewrites it to `panic(e)`.
pub(in crate::grammar) fn parse_throw_habit(
  p: &mut TogiParser,
  kind: TogiSyntaxKind,
) -> CompletedMarker {
  let m = p.start();
  let range = p.cur_range();
  p.bump(IDENT);
  let operand_end = match parse_expression(p) {
    Present(operand) => operand.range(p).end(),
    Absent => {
      p.error(expected_node("expression", p.cur_range(), p));
      range.end()
    },
  };
  let completed = m.complete(p, kind);
  p.error(
    p.err_builder("`throw` is not togi syntax", range)
      .with_hint("fail hard with the built-in `panic(message)`, or return an `Err(…)` (ADR-0013)"),
  );
  p.add_fix(range, Fix {
    safety: FixSafety::Exact,
    message: "rewrite `throw e` as `panic(e)`".to_owned(),
    edits: vec![
      TextEdit {
        range,
        replacement: "panic(".to_owned(),
      },
      TextEdit {
        range: TextRange::empty(operand_end),
        replacement: ")".to_owned(),
      },
    ],
  });
  completed
}

/// Whether a `switch` head follows: a parenthesized or bare subject and a
/// `{` at bracket depth zero within the next few tokens. A variable named
/// `switch` with no block after it stays a path.
pub(in crate::grammar) fn switch_ahead(p: &mut TogiParser) -> bool {
  let mut depth = 0_i32;
  for index in 1 .. 64 {
    match p.lookahead(index) {
      T!['('] | T!['['] => depth += 1,
      T![')'] | T![']'] => depth -= 1,
      T!['{'] if depth == 0 => return true,
      EOF => return false,
      _ => {},
    }
  }
  false
}

/// `switch (x) { case 1: … }`: the JavaScript habit for `match` (ADR-0008).
/// The whole form stays in one bogus node (statement or expression, by
/// `kind`); there is no mechanical fix (`case` bodies and `break` do not
/// map onto arms one-to-one).
pub(in crate::grammar) fn parse_switch_habit(
  p: &mut TogiParser,
  kind: TogiSyntaxKind,
) -> CompletedMarker {
  let m = p.start();
  let range = p.cur_range();
  p.bump(IDENT);
  if p.at(T!['(']) {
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
  } else {
    parse_expression(p).ok();
  }
  if p.at(T!['{']) {
    let mut depth = 0_usize;
    loop {
      if p.at(EOF) {
        break;
      }
      if p.at(T!['{']) {
        depth += 1;
      } else if p.at(T!['}']) {
        depth -= 1;
      }
      p.bump_any();
      if depth == 0 {
        break;
      }
    }
  }
  let completed = m.complete(p, kind);
  p.error(
    p.err_builder("`switch` is not togi syntax", range)
      .with_hint("use `match`: `match x { 1 => 'one', _ => 'other' }`"),
  );
  completed
}

/// `typeof x`: the JavaScript habit for a type test (ADR-0008). The operand
/// parses normally inside a bogus expression, so `typeof x == 'string'`
/// keeps its binary shape under the one habit diagnostic.
pub(super) fn parse_typeof_habit(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let range = p.cur_range();
  p.bump(IDENT);
  match parse_unary(p, 0) {
    Present(_) => {},
    Absent => {
      p.error(expected_node("expression", p.cur_range(), p));
    },
  }
  let completed = m.complete(p, TOGI_BOGUS_EXPRESSION);
  p.error(
    p.err_builder("`typeof` is not togi syntax", range)
      .with_hint(
        "test a value's type with a type-test pattern: \
       `match x { String(s) => …, _ => … }`",
      ),
  );
  completed
}

/// `null` as a value: the JavaScript habit (ADR-0008). togi's absent
/// `Option` value is `None`; `undefined` stays the JS global it is.
pub(super) fn parse_null_habit(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let range = p.cur_range();
  p.bump(IDENT);
  let completed = m.complete(p, TOGI_BOGUS_EXPRESSION);
  p.error(
    p.err_builder("`null` is not a togi value", range)
      .with_hint(
        "write `None` for an absent `Option` value; `undefined` is accepted \
       as a JS global, but togi has no `null`",
      ),
  );
  p.add_fix(range, Fix {
    safety: FixSafety::Exact,
    message: "replace `null` with `None`".to_owned(),
    edits: vec![TextEdit {
      range,
      replacement: "None".to_owned(),
    }],
  });
  completed
}

/// `/…/flags` in operand position: the JavaScript regex-literal habit
/// (ADR-0008). The token source re-lexes the whole run as one token, so
/// its contents produce no lexer cascade; the fix rewrites it as
/// `new RegExp(r'…')` (a plain string with escapes when the pattern
/// contains a `'`, and the flags as the second argument).
pub(super) fn parse_regex_habit(p: &mut TogiParser) -> CompletedMarker {
  let Some(range) = p.re_lex_regex() else {
    // A lone `/` with no closing slash on the line: keep the generic
    // missing-expression diagnostic the caller would have produced.
    let m = p.start();
    let slash = p.cur_range();
    p.bump_any();
    let completed = m.complete(p, TOGI_BOGUS_EXPRESSION);
    p.error(expected_node("expression", slash, p));
    return completed;
  };
  let m = p.start();
  p.bump_any();
  let completed = m.complete(p, TOGI_BOGUS_EXPRESSION);
  let text = &p.source().text()[usize::from(range.start()) .. usize::from(range.end())];
  let (content, flags) = text.rfind('/').map_or(("", ""), |closing| {
    (&text[1 .. closing], &text[closing + 1 ..])
  });
  let pattern = if content.contains('`') || content.contains("${") {
    let escaped = content.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'{escaped}'")
  } else {
    format!("String.raw`{content}`")
  };
  let replacement = if flags.is_empty() {
    format!("new RegExp({pattern})")
  } else {
    format!("new RegExp({pattern}, '{flags}')")
  };
  p.error(
    p.err_builder("regular-expression literals are not togi syntax", range)
      .with_hint(
        "build the pattern with `new RegExp(String.raw`…`)`: `new RegExp(String.raw`\\s+`)`",
      ),
  );
  p.add_fix(range, Fix {
    safety: FixSafety::Exact,
    message: "rewrite the regex literal as `new RegExp(String.raw`…`)`".to_owned(),
    edits: vec![TextEdit { range, replacement }],
  });
  completed
}
