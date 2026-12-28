//! Expressions: a precedence loop over binary operators, prefix operators, and a
//! postfix chain (`.member`, `.await`, `.try`, `?`, calls, indexing) on top of
//! primary expressions.
//!
//! Line breaks follow ADR-0008: where they are significant, a line break ends the
//! expression unless the next line starts with a token that cannot start an
//! expression (a binary-only operator, `.` or `?`).
mod call;
mod closure;
mod control;
mod match_expr;
mod operators;
mod postfix;
mod primary;
mod record;
mod template;
use biome_parser::{
  Parser,
  TokenSet,
  parsed_syntax::ParsedSyntax::{self},
  token_set,
};
use biome_rowan::{TextRange, TextSize};

use self::operators::parse_binary;
pub(super) use self::{
  control::{parse_if_condition, parse_switch_habit, parse_throw_habit, switch_ahead},
  match_expr::at_record_start,
  postfix::parse_member_name,
  primary::{literal, parse_path_segment_list},
  template::parse_template,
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
/// Tokens that continue the expression on the previous line (ADR-0008). `<`,
/// `-`, `+` and `!` are left out on purpose: a line starting with them always
/// starts a new statement. `>>` composition needs no entry of its own: a line
/// starting with `>>` starts with `>`, which is already here.
const CONTINUATION: TokenSet<TogiSyntaxKind> = token_set![
  T![*],
  T![**],
  T![/],
  T![%],
  T![==],
  T![===],
  T![!=],
  T![!==],
  T![>],
  T![<=],
  T![>=],
  T![&&],
  T![||],
  T![|>],
  T![..],
  T![..=],
  T![.],
  T![?],
  T![::],
];
/// The sub-range of `range` at byte offsets `start .. end` (offsets are token
/// relative and small, so they always fit).
pub(super) fn sub_range(range: TextRange, start: usize, end: usize) -> TextRange {
  TextRange::new(
    range.start() + TextSize::try_from(start).expect("token offsets fit in TextSize"),
    range.start() + TextSize::try_from(end).expect("token offsets fit in TextSize"),
  )
}
/// Edits escaping every unescaped `'` and `{` in `text`, whose source
/// range is `base`: a foreign string converted to a togi `'…'` string
/// must not gain a bare quote from its own contents (`"it's"` would
/// otherwise end early), nor an interpolation (`"literal {name}"`
/// converted by swapping only the quotes would interpolate `name`).
pub(super) fn escape_single_quotes(text: &str, base: TextRange) -> Vec<TextEdit> {
  let mut edits = Vec::new();
  let mut escaped = false;
  for (index, character) in text.char_indices() {
    if escaped {
      escaped = false;
    } else if character == '\\' {
      escaped = true;
    } else if character == '\'' || character == '{' {
      let at = sub_range(base, index, index + 1);
      edits.push(TextEdit {
        range: at,
        replacement: format!("\\{character}"),
      });
    }
  }
  edits
}
/// Diagnoses a double-quoted or backtick plain string token at the cursor
/// (ADR-0008): togi strings use single quotes. The token keeps the
/// `TOGI_STRING_LITERAL` kind and parses as a string literal; the fix swaps
/// the delimiters and escapes any bare `'` inside.
pub(super) fn diagnose_foreign_string_literal(p: &mut TogiParser) {
  let text = p.cur_text().to_owned();
  let Some(delimiter) = text.chars().next().filter(|it| *it == '"' || *it == '`') else {
    return;
  };
  let range = p.cur_range();
  let terminated = text.len() >= 2 && text.ends_with(delimiter);
  let inner_end = if terminated {
    text.len() - 1
  } else {
    text.len()
  };
  let mut edits = vec![TextEdit {
    range: sub_range(range, 0, 1),
    replacement: "'".to_owned(),
  }];
  edits.extend(escape_single_quotes(
    &text[1 .. inner_end],
    sub_range(range, 1, inner_end),
  ));
  if terminated {
    edits.push(TextEdit {
      range: sub_range(range, inner_end, text.len()),
      replacement: "'".to_owned(),
    });
  }
  let (message, hint) = if delimiter == '"' {
    (
      "double-quoted strings are not togi syntax",
      "togi strings use single quotes: '…'",
    )
  } else {
    (
      "backtick template strings are not togi syntax",
      "togi strings use single quotes: '…{expr}…'",
    )
  };
  p.error(p.err_builder(message, range).with_hint(hint));
  p.add_fix(range, Fix {
    safety: FixSafety::Exact,
    message: "rewrite the string with single quotes".to_owned(),
    edits,
  });
}
/// Whether the current token is a keyword usable as a name, as after `.`.
fn at_keyword_name(p: &mut TogiParser) -> bool {
  TogiSyntaxKind::from_keyword(p.cur_text()).is_some()
}
/// Whether a line break before the current token ends the expression.
fn at_expression_end(p: &mut TogiParser) -> bool {
  p.newlines_significant() && p.has_preceding_line_break() && !p.at_ts(CONTINUATION)
}
/// Whether the current token starts an operand (a primary, or a prefix
/// operator applied to one).
pub(super) fn starts_operand(p: &mut TogiParser, lookahead: usize) -> bool {
  match p.lookahead(lookahead) {
    IDENT
    | TOGI_NUMBER_LITERAL
    | TOGI_STRING_LITERAL
    | TOGI_RAW_STRING_LITERAL
    | TOGI_MULTILINE_STRING_LITERAL
    | TOGI_RAW_MULTILINE_STRING_LITERAL
    | TOGI_STRING_HEAD
    | TOGI_MULTILINE_STRING_HEAD
    | ERROR_TOKEN
    | T![true]
    | T![false]
    | T![self]
    | T!['(']
    | T!['[']
    | T!['{']
    | T![-]
    | T![+]
    | T![!]
    | T![new]
    | T![unsafe]
    | T![...]
    | T![handle] => true,
    T![fn] => p.lookahead(lookahead + 1) == T!['('],
    _ => false,
  }
}
/// Inside `<...>` type arguments a `>` closes the brackets unless an operand
/// follows it, in which case it is a `>` operator in a refinement predicate
/// such as `Int where self > 0` (ADR-0029).
fn at_type_argument_close(p: &mut TogiParser) -> bool {
  p.at(T![>]) && p.in_type_arguments() && !starts_operand(p, 1)
}
pub fn parse_expression(p: &mut TogiParser) -> ParsedSyntax {
  parse_binary(p, 0)
}
