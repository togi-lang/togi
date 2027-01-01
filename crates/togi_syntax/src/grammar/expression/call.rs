use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::expected_node,
  parse_lists::ParseSeparatedList,
  parsed_syntax::ParsedSyntax::{self, Present},
  token_source::TokenSource,
};
use biome_rowan::TextRange;

/// `(a, name: b)`
use super::parse_expression;
use super::{
  super::{list::Delimited, parse_block, parse_name, parse_type_annotation},
  at_keyword_name,
};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{
  TogiSyntaxKind::*,
  diagnostics::{Fix, FixSafety, TextEdit},
  grammar::types::parse_field_name,
  parser::TogiParser,
};
pub(super) fn parse_call_arguments(p: &mut TogiParser) {
  let m = p.start();
  p.bump(T!['(']);
  p.with_newlines(false, |p| {
    // Inside `(…)` a struct literal's `{` cannot clash with a body block.
    p.with_struct_literals_banned(false, |p| {
      // An `as` cast in an argument parses here; inference gates it to
      // direct arguments of extern (JS) calls (ADR-0004).
      p.with_call_arguments(|p| {
        Delimited {
          list_kind: TOGI_ARGUMENT_LIST,
          close: T![')'],
          element_name: "argument",
          bogus_kind: TOGI_BOGUS_EXPRESSION,
          parse_element: parse_argument,
        }
        .parse_list(p);
      });
    });
  });
  p.expect(T![')']);
  m.complete(p, TOGI_CALL_ARGUMENTS);
}
/// Whether the path in `range` ends in a `PascalCase` segment (a
/// constructor name, qualified or not), ignoring any turbofish.
pub(super) fn path_last_segment_uppercase(p: &TogiParser, range: TextRange) -> bool {
  let source = p.source().text();
  let callee = source
    .get(usize::from(range.start()) .. usize::from(range.end()))
    .unwrap_or_default()
    .trim();
  let callee = callee.split("::<").next().unwrap_or(callee);
  callee
    .rsplit("::")
    .next()
    .unwrap_or(callee)
    .rsplit('.')
    .next()
    .unwrap_or(callee)
    .trim()
    .chars()
    .next()
    .is_some_and(char::is_uppercase)
}
/// Whether the `{` at the cursor opens brace-field construction arguments
/// rather than a block: the callee path ends in a `PascalCase` segment (a
/// constructor, not a condition variable) and the first thing inside is
/// a named or shorthand field, a spread, or nothing. A block after
/// `if`/`while`/`match` fails one of the two halves.
///
/// In a header (struct literals banned, where a `{` would clash with the
/// body block) the bar is higher: only a named field (`ident :`), a
/// multi-field shorthand run (`ident ,`), a spread, or nothing counts.
/// A single shorthand word (`{ Paused }` after `if mode == Spinning`) or
/// a lone literal (`{ 1 }`) is the body block there, not a literal —
/// outside a header the weaker test still reads `Point { x }` as
/// construction, where no block could follow.
pub(super) fn at_brace_constructor(p: &mut TogiParser, callee_range: TextRange) -> bool {
  if !path_last_segment_uppercase(p, callee_range) {
    return false;
  }
  let banned = p.struct_literal_banned();
  match p.lookahead(1) {
    T!['}'] | T![...] | T![..] => true,
    first if first == IDENT || first.is_plain_string_literal() || first.is_keyword() =>
      matches!(p.lookahead(2), T![:] | T![,]) || (!banned && p.lookahead(2) == T!['}']),
    // A positional literal (`P { 1, 2 }`) is construction too, so the
    // unnamed-construction diagnostic can name its fields.
    TOGI_NUMBER_LITERAL | T![true] | T![false] =>
      p.lookahead(2) == T![,] || (!banned && p.lookahead(2) == T!['}']),
    _ => false,
  }
}
/// `Config { host, port }`: named-field construction (ADR-0008). The
/// brace contents parse as ordinary call arguments under a call node;
/// resolution checks the callee really is a named-field constructor.
/// In a header expression (`if`/`while`/`for`/`match`/`handle`) a bare
/// struct literal would clash with the body block's `{`, so it is
/// diagnosed there with a fix that parenthesizes the whole literal.
pub(super) fn parse_brace_constructor(
  p: &mut TogiParser,
  left: CompletedMarker,
) -> CompletedMarker {
  let open_range = p.cur_range();
  let banned = p.struct_literal_banned();
  let m = left.precede(p);
  let arguments = p.start();
  p.bump(T!['{']);
  p.with_newlines(false, |p| {
    Delimited {
      list_kind: TOGI_ARGUMENT_LIST,
      close: T!['}'],
      element_name: "argument",
      bogus_kind: TOGI_BOGUS_EXPRESSION,
      parse_element: parse_brace_argument,
    }
    .parse_list(p);
  });
  p.expect(T!['}']);
  arguments.complete(p, TOGI_CALL_ARGUMENTS);
  let completed = m.complete(p, TOGI_CALL_EXPRESSION);
  if banned {
    let range = completed.range(p);
    let callee_range = TextRange::new(range.start(), open_range.start());
    let source = p.source().text();
    let callee = source
      .get(usize::from(callee_range.start()) .. usize::from(callee_range.end()))
      .unwrap_or_default()
      .trim()
      .to_owned();
    p.error(
      p.err_builder(
        "a struct literal here would clash with the body block",
        open_range,
      )
      .with_hint(format!(
        "parenthesize the struct literal: `({callee} {{ … }})`"
      )),
    );
    p.add_fix(open_range, Fix {
      safety: FixSafety::Exact,
      message: "parenthesize the struct literal".to_owned(),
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
  }
  completed
}
/// One brace-construction argument: an ordinary argument, except that
/// Rust's `..base` spread gets the habit diagnostic whose fix is `...`
/// (the token is remapped so the argument parses as a plain spread).
pub(super) fn parse_brace_argument(p: &mut TogiParser) -> ParsedSyntax {
  if p.at(T![..]) {
    let range = p.cur_range();
    let m = p.start();
    p.bump_remap(T![...]);
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    let completed = m.complete(p, TOGI_SPREAD_EXPRESSION);
    p.error(
      p.err_builder("`..` is not spread syntax", range)
        .with_hint("spread uses `...`, as in JavaScript: `Point { ...p, x: 5 }`"),
    );
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: "replace `..` with `...`".to_owned(),
      edits: vec![TextEdit {
        range,
        replacement: "...".to_owned(),
      }],
    });
    return Present(completed);
  }
  parse_argument(p)
}
pub(super) fn parse_argument(p: &mut TogiParser) -> ParsedSyntax {
  // A named argument's name may be any keyword, like a record key below
  // (`send(type: 'chat')`).
  if (p.at(IDENT) || at_keyword_name(p)) && p.lookahead(1) == T![:] {
    let m = p.start();
    parse_field_name(p);
    p.bump(T![:]);
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
    return Present(m.complete(p, TOGI_NAMED_ARGUMENT));
  }
  parse_expression(p)
}
/// `|x| x * 2`, `|x: Int| { … }` or `|| 1`: the Rust closure habit (ADR-0008).
/// The fix rewrites the pipes to an arrow: one plain parameter loses both
/// pipes (`x => …`), any other parameter list keeps parentheses
/// (`(x, y) => …`, `(x: Int) => …`), and `||` becomes `() =>`. A `mut`
/// parameter drops its `mut`, which arrows do not have. After `|…|` a
/// `{` starts a block, as after `=>`.
pub(super) fn parse_pipe_closure(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let mut edits: Vec<TextEdit> = Vec::new();
  let empty = p.at(T![||]);
  let mut closing: Option<TextRange> = None;
  // Whether a single parameter is written bare in the fix (`x => …`):
  // exactly one parameter with neither `mut` nor a type annotation.
  let mut bare_single = false;
  if empty {
    closing = Some(p.cur_range());
    p.bump(T![||]);
    let list = p.start();
    list.complete(p, TOGI_PIPE_PARAMETER_LIST);
  } else {
    let opening = p.cur_range();
    p.bump(T![|]);
    let list = p.start();
    let mut mut_ranges = Vec::new();
    let mut parameters = 0_usize;
    let mut annotated = false;
    if !p.at(T![|]) && !p.at(EOF) {
      (parameters, mut_ranges, annotated) = parse_pipe_parameters(p);
    }
    list.complete(p, TOGI_PIPE_PARAMETER_LIST);
    bare_single = parameters == 1 && mut_ranges.is_empty() && !annotated;
    edits.push(TextEdit {
      range: opening,
      replacement: if bare_single {
        String::new()
      } else {
        "(".to_owned()
      },
    });
    edits.extend(mut_ranges.into_iter().map(|range| TextEdit {
      range,
      replacement: String::new(),
    }));
    if p.at(T![|]) {
      closing = Some(p.cur_range());
      p.bump(T![|]);
    } else {
      p.error(p.err_builder(
        "expected `|` to close the closure parameters",
        p.cur_range(),
      ));
    }
  }
  if p.at(T!['{']) {
    parse_block(p);
  } else {
    parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  }
  if let Some(closing_range) = closing {
    let replacement = if empty {
      "() =>"
    } else if bare_single {
      " =>"
    } else {
      ") =>"
    };
    edits.push(TextEdit {
      range: closing_range,
      replacement: replacement.to_owned(),
    });
  }
  let completed = m.complete(p, TOGI_PIPE_CLOSURE_EXPRESSION);
  let range = completed.range(p);
  p.error(
    p.err_builder("`|x|` closures are not togi syntax", range)
      .with_hint("write closures as arrows: `x => …`, `(x, y) => …` or `() => …`"),
  );
  p.add_fix(range, Fix {
    safety: FixSafety::Exact,
    message: "rewrite the closure as an arrow closure".to_owned(),
    edits,
  });
  completed
}
/// The parameters between the pipes of a pipe closure, comma-separated
/// like a `fn` parameter list. Returns the parameter count, the ranges
/// of any `mut` keywords, and whether any parameter carries a type
/// annotation — everything the arrow fix needs to choose between the
/// bare (`x => …`) and parenthesized (`(x) => …`) spellings.
pub(super) fn parse_pipe_parameters(p: &mut TogiParser) -> (usize, Vec<TextRange>, bool) {
  let mut count = 0_usize;
  let mut mut_ranges = Vec::new();
  let mut annotated = false;
  loop {
    if p.at(EOF) || p.at(T![|]) {
      break;
    }
    let parameter = p.start();
    if p.at(T![mut]) {
      mut_ranges.push(p.cur_range());
      p.bump(T![mut]);
    }
    if parse_name(p).is_absent() {
      p.error(expected_node("parameter name", p.cur_range(), p));
      parameter.abandon(p);
      break;
    }
    count += 1;
    if p.at(T![:]) {
      annotated = true;
      p.with_pipe_parameters(true, |p| {
        parse_type_annotation(p);
      });
    }
    parameter.complete(p, TOGI_PIPE_PARAMETER);
    if !p.eat(T![,]) || p.at(T![|]) {
      break;
    }
  }
  (count, mut_ranges, annotated)
}
