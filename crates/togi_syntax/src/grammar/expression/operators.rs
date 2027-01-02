use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::expected_node,
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
  token_set,
  token_source::TokenSource,
};
use biome_rowan::TextRange;

/// Binding power and node kind of an infix operator, lowest first.
use super::parse_expression;
use super::{
  at_expression_end,
  at_type_argument_close,
  match_expr::parse_match_expression,
  postfix::parse_postfix,
  primary::parse_primary,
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
pub(super) const fn infix(kind: TogiSyntaxKind) -> Option<(u8, TogiSyntaxKind)> {
  let found = match kind {
    T![|>] => (1, TOGI_PIPE_EXPRESSION),
    T![..] | T![..=] => (3, TOGI_RANGE_EXPRESSION),
    T![||] => (4, TOGI_BINARY_EXPRESSION),
    T![&&] => (5, TOGI_BINARY_EXPRESSION),
    T![==] | T![!=] => (6, TOGI_BINARY_EXPRESSION),
    T![<] | T![>] | T![<=] | T![>=] => (7, TOGI_BINARY_EXPRESSION),
    T![+] | T![-] => (8, TOGI_BINARY_EXPRESSION),
    T![*] | T![/] | T![%] => (9, TOGI_BINARY_EXPRESSION),
    T![**] => (10, TOGI_BINARY_EXPRESSION),
    _ => return None,
  };
  Some(found)
}

/// Parses operands joined by operators that bind at least as tightly as
/// `min_power`. Every binary operator is left-associative except `**`,
/// which is right-associative and binds tighter than `*` (ADR-0008).
/// `===`/`!==` are the JavaScript strict-equality habits: diagnosed with a
/// fix to `==`/`!=`, and remapped so the expression parses as that operator.
pub(super) fn parse_binary(p: &mut TogiParser, min_power: u8) -> ParsedSyntax {
  parse_binary_inner(p, min_power, false)
}

/// A match-arm guard (`pattern if guard => …`): the guard's own operators
/// parse as in [`parse_binary`], but a bare identifier there never opens
/// an arrow closure — the `=>` after it is the arm's. The suppression
/// travels only through this expression's own operator recursion
/// ([`parse_binary_inner`]/[`parse_unary_inner`]): bracketed
/// subexpressions inside the guard (call arguments, parentheses, …)
/// re-enter through `parse_expression` unsuppressed, so
/// `xs.any(x => …)` as a guard still parses its closure.
pub(super) fn parse_match_guard(p: &mut TogiParser) -> ParsedSyntax {
  parse_binary_inner(p, 0, true)
}

fn parse_binary_inner(p: &mut TogiParser, min_power: u8, in_match_guard: bool) -> ParsedSyntax {
  // Every nested expression (parentheses, arrays, records, call and index
  // arguments, closure bodies, blocks) re-enters here, as does each operand
  // of a right-associative operator chain: counting here bounds them all.
  if !p.enter_nesting() {
    return Present(p.bogus_to_eof(TOGI_BOGUS_EXPRESSION));
  }
  let Present(mut left) = parse_unary_inner(p, min_power, in_match_guard) else {
    p.exit_nesting();
    return Absent;
  };
  while !at_expression_end(p) && !at_type_argument_close(p) {
    if matches!(p.cur(), T![===] | T![!==]) {
      if min_power > 6 {
        break;
      }
      left = parse_strict_equality_habit(p, left, in_match_guard);
      continue;
    }
    // `expr |> match { … }` (ADR-0008): the subjectless match parses only
    // here, on the right of a pipe (a newline before `|>` or between
    // `|>` and `match` is already past: continuation put us here).
    if p.at(T![|>]) && p.lookahead(1) == T![match] && p.lookahead(2) == T!['{'] {
      if 1 < min_power {
        break;
      }
      let m = left.precede(p);
      p.bump(T![|>]);
      parse_match_expression(p, true);
      left = m.complete(p, TOGI_PIPE_EXPRESSION);
      continue;
    }
    let Some((power, node)) = infix(p.cur()) else {
      break;
    };
    if power < min_power {
      break;
    }
    // JavaScript rejects a unary expression as the left operand of `**`
    // (`-2 ** 2` is a SyntaxError there): diagnose it here, with a fix
    // that parenthesizes the unary operand.
    if p.at(T![**]) && left.kind(p) == TOGI_UNARY_EXPRESSION {
      let left_range = left.range(p);
      let star_range = p.cur_range();
      p.error(
        p.err_builder(
          "a unary expression cannot be the left operand of `**`",
          star_range,
        )
        .with_hint("parenthesize it: `(-2) ** 2`, or negate the power: `-(2 ** 2)`"),
      );
      p.add_fix(star_range, Fix {
        safety: FixSafety::Exact,
        message: "parenthesize the unary operand: `(-2) ** 2`".to_owned(),
        edits: vec![
          TextEdit {
            range: TextRange::empty(left_range.start()),
            replacement: "(".to_owned(),
          },
          TextEdit {
            range: TextRange::empty(left_range.end()),
            replacement: ")".to_owned(),
          },
        ],
      });
    }
    let right_associative = p.at(T![**]);
    // G3d: a bare `None` as an `==`/`!=` operand is a habit (below).
    let equality_op = (p.at(T![==]) || p.at(T![!=])).then(|| p.cur_text().to_owned());
    let left_range = left.range(p);
    let left_kind = left.kind(p);
    let m = left.precede(p);
    p.bump_any();
    let right = parse_binary_inner(
      p,
      if right_associative { power } else { power + 1 },
      in_match_guard,
    );
    let right_info = match &right {
      Present(marker) => Some((marker.kind(p), marker.range(p))),
      Absent => None,
    };
    right.or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    left = m.complete(p, node);
    if let Some(op) = equality_op {
      diagnose_none_compare(p, &op, (left_kind, left_range), right_info);
    }
  }
  p.exit_nesting();
  Present(left)
}

/// One `===`/`!==` step of [`parse_binary`]: remap to `==`/`!=` and
/// diagnose the JavaScript strict-equality habit with a fix.
fn parse_strict_equality_habit(
  p: &mut TogiParser,
  left: CompletedMarker,
  in_match_guard: bool,
) -> CompletedMarker {
  let strict_range = p.cur_range();
  let (remap, replacement, spelling) = if p.at(T![===]) {
    (T![==], "==", "===")
  } else {
    (T![!=], "!=", "!==")
  };
  let m = left.precede(p);
  p.bump_remap(remap);
  parse_binary_inner(p, 7, in_match_guard)
    .or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  let completed = m.complete(p, TOGI_BINARY_EXPRESSION);
  p.error(
    p.err_builder(format!("`{spelling}` is not togi syntax"), strict_range)
      .with_hint(format!(
        "togi equality is `{replacement}` (SameValueZero, ADR-0025: `NaN == NaN` is true)"
      )),
  );
  p.add_fix(strict_range, Fix {
    safety: FixSafety::Exact,
    message: format!("replace `{spelling}` with `{replacement}`"),
    edits: vec![TextEdit {
      range: strict_range,
      replacement: replacement.to_owned(),
    }],
  });
  completed
}

pub(super) fn parse_unary(p: &mut TogiParser, min_power: u8) -> ParsedSyntax {
  parse_unary_inner(p, min_power, false)
}

fn parse_unary_inner(p: &mut TogiParser, min_power: u8, in_match_guard: bool) -> ParsedSyntax {
  if p.at_ts(token_set![T![-], T![+], T![!]]) {
    let m = p.start();
    p.bump_any();
    // A unary chain (`- - - …`) recurses here without re-entering
    // `parse_binary`, so it counts its own levels.
    if !p.enter_nesting() {
      p.bogus_to_eof(TOGI_BOGUS_EXPRESSION);
      return Present(m.complete(p, TOGI_UNARY_EXPRESSION));
    }
    parse_unary_inner(p, min_power, in_match_guard)
      .or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    p.exit_nesting();
    return Present(m.complete(p, TOGI_UNARY_EXPRESSION));
  }
  let Present(primary) = parse_primary(p, min_power, in_match_guard) else {
    return Absent;
  };
  Present(parse_postfix(p, primary))
}

/// The range of an operand when it is the bare `None` constructor
/// (`None` or a qualified `…::None` path), else `None`.
fn bare_none_range(p: &TogiParser, kind: TogiSyntaxKind, range: TextRange) -> Option<TextRange> {
  if kind != TOGI_PATH_EXPRESSION {
    return None;
  }
  let text = p
    .source()
    .text()
    .get(usize::from(range.start()) .. usize::from(range.end()))?
    .trim();
  (text == "None" || text.ends_with("::None")).then_some(range)
}

/// G3d habit: `x == None`, `None != x` and kin are not togi syntax —
/// presence is tested with the `isSome()`/`isNone()` predicate
/// guards (G3c). Like `habit-null-value` this is a context-free
/// syntax-layer ban: a user enum with a `None` variant compared for
/// equality hits it too. Match-arm `None` patterns never reach this
/// site (patterns are not binary expressions).
fn diagnose_none_compare(
  p: &mut TogiParser,
  op: &str,
  left: (TogiSyntaxKind, TextRange),
  right: Option<(TogiSyntaxKind, TextRange)>,
) {
  let left_none = bare_none_range(p, left.0, left.1);
  let right_none = right.and_then(|(kind, range)| bare_none_range(p, kind, range));
  let Some(none_range) = left_none.or(right_none) else {
    return;
  };
  let predicate = if op == "==" { "isNone" } else { "isSome" };
  let (other, other_is_none) = if left_none.is_some() {
    (right, right_none.is_some())
  } else {
    (Some(left), false)
  };
  let other_text = other
    .and_then(|(_, range)| {
      p.source()
        .text()
        .get(usize::from(range.start()) .. usize::from(range.end()))
    })
    .map(|text| text.trim().to_owned())
    .filter(|text| !text.contains('\n'));
  let hint = other_text.as_ref().map_or_else(
    || "test an `Option` with `x.isSome()` / `x.isNone()`, or `match` first".to_owned(),
    |text| format!("test presence with `{text}.{predicate}()` instead"),
  );
  p.error(
    p.err_builder(
      "`None` equality comparisons are not togi syntax",
      none_range,
    )
    .with_hint(hint),
  );
  // A mechanical fix only when appending `.is…()` to the other
  // operand keeps its meaning (postfix-shaped operands) and the
  // whole comparison rewrites to that one call.
  if other_is_none {
    return;
  }
  let Some((other_kind, _)) = other else {
    return;
  };
  let Some((_, right_range)) = right else {
    return;
  };
  if !matches!(
    other_kind,
    TOGI_PATH_EXPRESSION
      | TOGI_MEMBER_EXPRESSION
      | TOGI_CALL_EXPRESSION
      | TOGI_INDEX_EXPRESSION
      | TOGI_PARENTHESIZED_EXPRESSION
  ) {
    return;
  }
  let Some(other_text) = other_text else {
    return;
  };
  let whole = TextRange::new(left.1.start(), right_range.end());
  let replacement = format!("{other_text}.{predicate}()");
  p.add_fix(none_range, Fix {
    safety: FixSafety::Exact,
    message: format!("replace with `{replacement}`"),
    edits: vec![TextEdit {
      range: whole,
      replacement,
    }],
  });
}

/// Whether the byte right after `range` in the source is `byte` (adjacent
/// tokens, as in `?.`).
pub(super) fn adjacent_byte(p: &TogiParser, range: TextRange, byte: u8) -> bool {
  p.source()
    .text()
    .as_bytes()
    .get(usize::from(range.end()))
    .is_some_and(|it| *it == byte)
}

/// Whether a `:` at bracket depth zero follows within the next few tokens —
/// the shape of a ternary `cond ? a : b`, as opposed to a propagate `?`
/// whose statement simply ends or continues with an operator. The scan
/// stops at tokens that end an expression statement or arm.
pub(super) fn ternary_ahead(p: &mut TogiParser) -> bool {
  let mut depth = 0_i32;
  for index in 1 .. 64 {
    match p.lookahead(index) {
      T!['('] | T!['['] | T!['{'] => depth += 1,
      T![')'] | T![']'] | T!['}'] => {
        if depth == 0 {
          return false;
        }
        depth -= 1;
      },
      T![:] if depth == 0 => return true,
      T![,] | T![=>] | T![;] | T![let] | T![return] | T![for] | T![while] | EOF if depth == 0 => {
        return false;
      },
      _ => {},
    }
  }
  false
}

/// Whether a `<…>` type-argument run ahead is closed by a `>` that a call
/// follows (`id<Int>(3)`), as opposed to comparisons. The scan must stay
/// inside one would-be type-argument list: at the top level of the run
/// (outside any `()`, `[]` or `{}` in it) an expression operator or a
/// statement keyword ends the run, so `a < b && c > (d)` and a scan that
/// reaches the next statement's `>` are comparisons, not a turbofish
/// missing its `::`. (A refinement predicate or effect row written
/// without the `::` at that level is then read as comparisons too —
/// a missed habit hint, never a rejected valid program.)
pub(super) fn turbofish_ahead(p: &mut TogiParser) -> bool {
  turbofish_ahead_inner(p, false)
}

/// [`turbofish_ahead`] for a context with no comparison reading — after
/// `new`, where the callee path is followed by the constructor
/// arguments: a `.` at bracket depth zero (`Promise<http.Server>(…)`)
/// belongs to a dotted type name inside the type arguments, so it does
/// not end the run. Every other expression operator still does.
pub(super) fn turbofish_ahead_allowing_dotted(p: &mut TogiParser) -> bool {
  turbofish_ahead_inner(p, true)
}
fn turbofish_ahead_inner(p: &mut TogiParser, allow_dotted: bool) -> bool {
  let mut depth = 0_i32;
  let mut bracket = 0_i32;
  for index in 0 .. 64 {
    match p.lookahead(index) {
      T![<] => depth += 1,
      T![>] => {
        depth -= 1;
        if depth == 0 {
          return p.lookahead(index + 1) == T!['('];
        }
      },
      T!['('] | T!['['] | T!['{'] => bracket += 1,
      T![')'] | T![']'] | T!['}'] => {
        if bracket == 0 {
          return false;
        }
        bracket -= 1;
      },
      T![.] if bracket == 0 && !allow_dotted => return false,
      EOF => return false,
      T![&&]
      | T![||]
      | T![==]
      | T![!=]
      | T![===]
      | T![!==]
      | T![>=]
      | T![<=]
      | T![+]
      | T![-]
      | T![*]
      | T![/]
      | T![%]
      | T![**]
      | T![=]
      | T![=>]
      | T![|>]
      | T![..]
      | T![..=]
      | T![?]
      | T![;]
      | T![let]
      | T![return]
      | T![for]
      | T![while]
      | T![if]
      | T![else]
      | T![match]
      | T![handle]
        if bracket == 0 =>
      {
        return false;
      },
      _ => {},
    }
  }
  false
}

/// TS habits around `?` (ADR-0008): `?.` is propagate-then-access, not
/// optional chaining; `??` and `c ? a : b` are diagnosed and kept in
/// bogus nodes so nothing else cascades. The bool is `true` when the
/// habit consumed the `?`(s) and the caller should continue its loop.
pub(super) fn parse_question_habit(
  p: &mut TogiParser,
  left: CompletedMarker,
) -> (CompletedMarker, bool) {
  if !p.at(T![?]) {
    return (left, false);
  }
  let question_range = p.cur_range();
  // `?.await` / `?.try` chain postfix operators (ADR-0013) and have no
  // optional-chaining reading, so only `?.name` is the habit.
  if adjacent_byte(p, question_range, b'.') && !matches!(p.lookahead(2), T![await] | T![try]) {
    p.error(
      p.err_builder("`?.` is not optional chaining in togi", question_range)
        .with_hint(
          "written without a space, `?.` is `?` (return from the function) \
             followed by a member access; for optional access use a method \
             such as `.map(u => u.city)`, or `match` first: \
             `match user { Some(u) => u.city, None => … }`",
        ),
    );
  } else if p.lookahead(1) == T![?] {
    let m = left.precede(p);
    p.bump(T![?]);
    let second_end = p.cur_range().end();
    p.bump(T![?]);
    match parse_expression(p) {
      Present(_) => {},
      Absent => {
        p.error(expected_node("expression", p.cur_range(), p));
      },
    }
    let completed = m.complete(p, TOGI_BOGUS_EXPRESSION);
    let range = TextRange::new(question_range.start(), second_end);
    // No machine fix: which rewrite is right depends on the operand
    // (an `Option` default, a `Result` default, or a `match`).
    p.error(p.err_builder("`??` is not togi syntax", range).with_hint(
      "for an `Option` use `.unwrapOr(default)`; otherwise use `match` \
             first: `match value { Some(v) => v, None => default }`",
    ));
    return (completed, true);
  } else if ternary_ahead(p) {
    let left_start = left.range(p).start();
    let m = left.precede(p);
    p.bump(T![?]);
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    let colon_range = p.cur_range();
    if p.at(T![:]) {
      p.bump(T![:]);
    }
    let else_end = match parse_expression(p) {
      Present(branch) => branch.range(p).end(),
      Absent => colon_range.end(),
    };
    let completed = m.complete(p, TOGI_BOGUS_EXPRESSION);
    p.error(
      p.err_builder("`? :` is not togi syntax", question_range)
        .with_hint("write an `if` expression: `if cond { x } else { y }`"),
    );
    p.add_fix(question_range, Fix {
      safety: FixSafety::Exact,
      message: "rewrite the ternary as an `if` expression".to_owned(),
      edits: vec![
        TextEdit {
          range: TextRange::empty(left_start),
          replacement: "if ".to_owned(),
        },
        TextEdit {
          range: question_range,
          replacement: "{".to_owned(),
        },
        TextEdit {
          range: colon_range,
          replacement: "} else {".to_owned(),
        },
        TextEdit {
          range: TextRange::empty(else_end),
          replacement: "}".to_owned(),
        },
      ],
    });
    return (completed, true);
  }
  (left, false)
}
