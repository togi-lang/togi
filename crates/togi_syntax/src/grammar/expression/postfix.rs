use biome_parser::{CompletedMarker, Parser, diagnostic::expected_node, token_source::TokenSource};
use biome_rowan::{TextRange, TextSize};

/// `.member`, `.await`, `.try`, `?`, calls and indexing, in any order.
use super::parse_expression;
use super::{
  super::scan_delimited,
  at_expression_end,
  call::{
    at_brace_constructor,
    parse_brace_constructor,
    parse_call_arguments,
    path_last_segment_uppercase,
  },
  operators::{parse_question_habit, turbofish_ahead},
  template::parse_tagged_template,
};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{
  TogiSyntaxKind::{self, *},
  diagnostics::{Fix, FixSafety, TextEdit},
  grammar::types::{parse_type, parse_type_arguments},
  parser::TogiParser,
};
pub(super) fn parse_postfix(p: &mut TogiParser, mut left: CompletedMarker) -> CompletedMarker {
  loop {
    if at_expression_end(p) {
      return left;
    }
    let (new_left, consumed) = parse_question_habit(p, left);
    left = new_left;
    if consumed {
      continue;
    }
    // `Config { host, port }` is named-field construction (ADR-0008):
    // a path callee followed by a brace run of named/shorthand fields.
    if p.at(T!['{'])
      && matches!(left.kind(p), TOGI_PATH_EXPRESSION | TOGI_MEMBER_EXPRESSION)
      && at_brace_constructor(p, left.range(p))
    {
      left = parse_brace_constructor(p, left);
      continue;
    }
    // A tagged template (`sql\`…\``, `styled.div\`…\``, `getTag()\`…\``):
    // any postfix expression may be the tag.
    if at_backtick_template(p) {
      left = parse_tagged_template_expression(p, left);
      continue;
    }
    left = match p.cur() {
      T![.] => parse_dot(p, left),
      T![?] => {
        let m = left.precede(p);
        p.bump(T![?]);
        m.complete(p, TOGI_PROPAGATE_EXPRESSION)
      },
      T!['('] => {
        // `Point(x: 1, y: 2)`: a named argument on a constructor-shaped
        // callee (a path whose last segment is PascalCase) can only be
        // named-field construction, which uses braces (ADR-0008).
        let open_range = p.cur_range();
        let paren_named = matches!(left.kind(p), TOGI_PATH_EXPRESSION | TOGI_MEMBER_EXPRESSION)
          && path_last_segment_uppercase(p, left.range(p))
          && scan_delimited(p).has_named;
        let m = left.precede(p);
        parse_call_arguments(p);
        let completed = m.complete(p, TOGI_CALL_EXPRESSION);
        if paren_named {
          let range = completed.range(p);
          let close_range = TextRange::new(range.end() - TextSize::from(1_u32), range.end());
          let source = p.source().text();
          let callee = source
            .get(usize::from(range.start()) .. usize::from(open_range.start()))
            .unwrap_or_default()
            .trim()
            .to_owned();
          p.error(
            p.err_builder("fields use `{ … }`, not `( … )`", open_range)
              .with_hint(format!(
                "construct the fields in braces: `{callee} {{ … }}`"
              )),
          );
          p.add_fix(open_range, Fix {
            safety: FixSafety::Exact,
            message: "replace `( … )` with `{ … }`".to_owned(),
            edits: vec![
              TextEdit {
                range: open_range,
                replacement: "{".to_owned(),
              },
              TextEdit {
                range: close_range,
                replacement: "}".to_owned(),
              },
            ],
          });
        }
        completed
      },
      T!['['] => {
        let m = left.precede(p);
        p.bump(T!['[']);
        p.with_newlines(false, |p| {
          p.with_struct_literals_banned(false, |p| {
            parse_expression(p)
              .or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
          });
        });
        p.expect(T![']']);
        m.complete(p, TOGI_INDEX_EXPRESSION)
      },
      // `value as Type`: only inside `unsafe { }` or as a direct
      // argument of an extern (JS) call (ADR-0004); call arguments
      // parse too (the parser cannot tell callees apart) and
      // inference gates the cast. Elsewhere it is a habit (ADR-0008).
      T![as] => {
        let range = p.cur_range();
        let m = left.precede(p);
        p.bump(T![as]);
        if p.in_unsafe() || p.in_call_arguments() {
          parse_type(p).or_add_diagnostic(p, |p, range| expected_node("type", range, p));
          m.complete(p, TOGI_CAST_EXPRESSION)
        } else {
          habit_as_cast_error(p, range);
          parse_type(p).or_add_diagnostic(p, |p, range| expected_node("type", range, p));
          m.complete(p, TOGI_BOGUS_EXPRESSION)
        }
      },
      _ => return left,
    };
  }
}

/// Whether the cursor starts a backtick string or template (a plain
/// backtick literal, or a backtick template head).
fn at_backtick_template(p: &mut TogiParser) -> bool {
  matches!(p.cur(), TOGI_STRING_LITERAL | TOGI_STRING_HEAD) && p.cur_text().starts_with('`')
}

/// A tag followed by a backtick template: the tag and its template under
/// one tagged-template node. A tag whose template has no interpolations
/// lexes as one plain backtick literal token instead of a head chunk; it
/// becomes a template node with no elements around that token.
fn parse_tagged_template_expression(p: &mut TogiParser, left: CompletedMarker) -> CompletedMarker {
  let m = left.precede(p);
  if p.at(TOGI_STRING_HEAD) {
    parse_tagged_template(p);
  } else {
    let tm = p.start();
    p.bump_any();
    let elements = p.start();
    elements.complete(p, TOGI_TEMPLATE_ELEMENT_LIST);
    tm.complete(p, TOGI_TEMPLATE_EXPRESSION);
  }
  m.complete(p, TOGI_TAGGED_TEMPLATE_EXPRESSION)
}

/// The `togi/habit-as-cast` diagnostic for an `as` cast outside
/// `unsafe { … }` and outside call arguments (ADR-0004).
fn habit_as_cast_error(p: &mut TogiParser, range: TextRange) {
  p.error(
    p.err_builder(
      "`as` casts are only allowed inside `unsafe { … }` or as an argument to an extern (JS) call",
      range,
    )
    .with_hint(
      "convert the value explicitly: write a conversion function \
       (`fn toInt(value) -> Int = …`) or `Type::from(value)`, and call that; \
       `as` is only allowed inside `unsafe { … }` or as an argument to an extern (JS) call (ADR-0004)",
    ),
  );
}

/// `.await`, `.try` or `.member`. `.try(` is a member call (`Promise.try(fn)`),
/// since calling a `Result` would be meaningless.
pub(super) fn parse_dot(p: &mut TogiParser, left: CompletedMarker) -> CompletedMarker {
  let m = left.precede(p);
  p.bump(T![.]);
  match p.cur() {
    T![await] => {
      p.bump(T![await]);
      m.complete(p, TOGI_AWAIT_EXPRESSION)
    },
    T![try] if p.lookahead(1) != T!['('] => {
      p.bump(T![try]);
      m.complete(p, TOGI_TRY_EXPRESSION)
    },
    _ => {
      parse_member_name(p);
      if p.at(T![::]) && p.lookahead(1) == T![<] {
        parse_turbofish(p);
      } else if p.at(T![<]) && turbofish_ahead(p) {
        diagnose_missing_turbofish(p);
      }
      m.complete(p, TOGI_MEMBER_EXPRESSION)
    },
  }
}

/// A member name after `.`: any identifier or keyword, as in JavaScript,
/// or a decimal integer tuple index (`pair.0`, `nested.0.1`).
pub(in crate::grammar) fn parse_member_name(p: &mut TogiParser) {
  if p.at(TOGI_NUMBER_LITERAL) {
    // `nested.0.1` lexes `0.1` as one float; split it so the `.1` parses
    // as the next member access.
    p.split_number_for_member();
    let text = p.cur_text();
    let integer = !text.is_empty()
      && text
        .chars()
        .all(|character| character.is_ascii_digit() || character == '_');
    if integer {
      let m = p.start();
      p.bump_remap(IDENT);
      m.complete(p, TOGI_NAME);
      return;
    }
  }
  if p.at(IDENT) || TogiSyntaxKind::from_keyword(p.cur_text()).is_some() {
    let m = p.start();
    p.bump_remap(IDENT);
    m.complete(p, TOGI_NAME);
  } else {
    p.error(expected_node("member name", p.cur_range(), p));
  }
}

/// `id<Int>(3)`: the type arguments without the turbofish `::`. Parsed as
/// plain type arguments under a diagnostic whose fix inserts the `::`.
pub(super) fn diagnose_missing_turbofish(p: &mut TogiParser) {
  let lt_range = p.cur_range();
  parse_type_arguments(p);
  p.error(
    p.err_builder("expected `::` before the type arguments", lt_range)
      .with_hint("explicit type arguments use turbofish syntax: `id::<Int>(3)`"),
  );
  p.add_fix(lt_range, Fix {
    safety: FixSafety::Exact,
    message: "insert `::` for turbofish syntax".to_owned(),
    edits: vec![TextEdit {
      range: TextRange::empty(lt_range.start()),
      replacement: "::".to_owned(),
    }],
  });
}

/// `::<T>`
pub(super) fn parse_turbofish(p: &mut TogiParser) {
  let m = p.start();
  p.bump(T![::]);
  parse_type_arguments(p);
  m.complete(p, TOGI_TURBOFISH);
}
