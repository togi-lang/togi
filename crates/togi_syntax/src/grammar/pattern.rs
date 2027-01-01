//! Patterns: what `let`, `let … else`, `if let`, `for` and `match` arms
//! bind.
//!
//! A bare name with no arguments is an identifier pattern, also for a
//! nullary variant such as `None` or `Empty`: the parser cannot resolve
//! names, so name resolution later decides whether it binds or refers to a
//! variant. A name followed by `(` or `{` or `::` is a variant pattern.
//!
//! Named-field variant and record fields bind by name in braces
//! (ADR-0008): `Rect { width, height }` puns, `Rect { width: w }` renames
//! and `Rect { width, .. }` ignores the rest. A single unnamed field
//! binds positionally in parentheses (`Some(x)`, `Circle(r)`), as does a
//! type test (`String(text)`). Whether a plain identifier in parentheses
//! punns or binds positionally depends on the variant's declared fields,
//! which only resolution knows, so the parser keeps it as a plain pattern
//! (a parenthesized pattern with a named field, a rest, or more than one
//! element can only be a named-field pattern and gets the habit fix).

use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::expected_node,
  parse_lists::ParseSeparatedList,
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
  token_source::TokenSource,
};

use super::{
  expect_closing_brace,
  expression::{diagnose_foreign_string_literal, parse_path_segment_list},
  list::Delimited,
  parse_name,
  scan_delimited,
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

/// A pattern, with or-patterns (`p | q`) and literal range patterns
/// (`1..=5`) around the atomic forms. An or-pattern may not start on the
/// next line: the `|` must sit on the same line as the alternative before
/// it, so a following match arm is never swallowed.
pub fn parse_pattern(p: &mut TogiParser) -> ParsedSyntax {
  // Tuple, array, record and variant patterns recurse through here.
  if !p.enter_nesting() {
    return Present(p.bogus_to_eof(TOGI_BOGUS_PATTERN));
  }
  let parsed = parse_pattern_counted(p);
  p.exit_nesting();
  parsed
}

fn parse_pattern_counted(p: &mut TogiParser) -> ParsedSyntax {
  let Present(first) = parse_range_pattern(p) else {
    return Absent;
  };
  let mut left = first;
  while p.at(T![|]) && !p.has_preceding_line_break() {
    let m = left.precede(p);
    p.bump(T![|]);
    parse_range_pattern(p).or_add_diagnostic(p, |p, range| expected_node("pattern", range, p));
    left = m.complete(p, TOGI_OR_PATTERN);
  }
  Present(left)
}

/// One atomic pattern, plus a literal range (`..` / `..=`) after a literal.
fn parse_range_pattern(p: &mut TogiParser) -> ParsedSyntax {
  let Present(left) = parse_pattern_atom(p) else {
    return Absent;
  };
  if left.kind(p) != TOGI_LITERAL_PATTERN || !(p.at(T![..]) || p.at(T![..=])) {
    return Present(left);
  }
  let m = left.precede(p);
  p.bump_any();
  match parse_pattern_atom(p) {
    Present(end) =>
      if end.kind(p) != TOGI_LITERAL_PATTERN {
        let range = end.range(p);
        p.error(
          p.err_builder("range pattern endpoints must be literals", range)
            .with_hint("write a literal endpoint: `1..=5`"),
        );
      },
    Absent => {
      p.error(expected_node("pattern", p.cur_range(), p));
    },
  }
  Present(m.complete(p, TOGI_RANGE_PATTERN))
}

fn parse_pattern_atom(p: &mut TogiParser) -> ParsedSyntax {
  let marker = match p.cur() {
    IDENT if p.cur_text() == "_" => {
      let m = p.start();
      p.bump(IDENT);
      m.complete(p, TOGI_WILDCARD_PATTERN)
    },
    IDENT if p.lookahead(1) == T!['('] || p.lookahead(1) == T![::] => parse_variant_pattern(p),
    // `Loading { url }` is a named-field variant pattern (ADR-0008), like
    // the qualified `State::Loading { url }` in `parse_variant_pattern`.
    IDENT
      if p.lookahead(1) == T!['{']
        && (p.lookahead(2) == IDENT
          || p.lookahead(2).is_keyword()
          || p.lookahead(2) == T![..]
          || p.lookahead(2) == T!['}']) =>
      parse_variant_pattern(p),
    T![mut] | IDENT => parse_identifier_pattern(p),
    TOGI_NUMBER_LITERAL | TOGI_STRING_LITERAL | T![true] | T![false] => parse_literal_pattern(p),
    T![-] if p.lookahead(1) == TOGI_NUMBER_LITERAL => parse_literal_pattern(p),
    T!['('] => parse_tuple_pattern(p),
    T!['['] => parse_array_pattern(p),
    T!['{'] => parse_record_pattern(p),
    T![..] => parse_rest_pattern(p),
    _ => return Absent,
  };
  Present(marker)
}

/// `mut? name`
fn parse_identifier_pattern(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  if p.at(T![mut]) {
    p.bump(T![mut]);
  }
  parse_name(p).or_add_diagnostic(p, |p, range| expected_node("name", range, p));
  m.complete(p, TOGI_IDENTIFIER_PATTERN)
}

/// A number, string or boolean literal, with an optional `-` before a
/// number. The caller has checked the token (and, after `-`, that a number
/// follows).
fn parse_literal_pattern(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  if p.at(T![-]) {
    p.bump(T![-]);
  }
  if p.cur().is_plain_string_literal() {
    diagnose_foreign_string_literal(p);
  }
  p.bump_any();
  m.complete(p, TOGI_LITERAL_PATTERN)
}

/// `(a, b)`; a parenthesised single pattern is a one-element tuple pattern.
fn parse_tuple_pattern(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T!['(']);
  p.with_newlines(false, |p| {
    Delimited {
      list_kind: TOGI_PATTERN_LIST,
      close: T![')'],
      element_name: "pattern",
      bogus_kind: TOGI_BOGUS_PATTERN,
      parse_element: parse_pattern,
    }
    .parse_list(p);
  });
  p.expect(T![')']);
  m.complete(p, TOGI_TUPLE_PATTERN)
}

/// `[a, b]`, `[first, ..rest]`
fn parse_array_pattern(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T!['[']);
  p.with_newlines(false, |p| {
    Delimited {
      list_kind: TOGI_ARRAY_PATTERN_ELEMENT_LIST,
      close: T![']'],
      element_name: "pattern",
      bogus_kind: TOGI_BOGUS_PATTERN,
      parse_element: parse_array_pattern_element,
    }
    .parse_list(p);
  });
  p.expect(T![']']);
  m.complete(p, TOGI_ARRAY_PATTERN)
}

/// One array-pattern element: a plain pattern, or a rest `..rest` / `..`.
fn parse_array_pattern_element(p: &mut TogiParser) -> ParsedSyntax {
  if p.at(T![..]) {
    let m = p.start();
    p.bump(T![..]);
    // The rest target is a pattern (`..rest`); a `,` or `]` right after the
    // `..` means the rest binds nothing.
    if !p.at(T![,]) && !p.at(T![']']) && !p.at(EOF) {
      parse_pattern(p).or_add_diagnostic(p, |p, range| expected_node("pattern", range, p));
    }
    return Present(m.complete(p, TOGI_ARRAY_REST_PATTERN));
  }
  parse_pattern(p)
}

/// `..`
fn parse_rest_pattern(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T![..]);
  m.complete(p, TOGI_REST_PATTERN)
}

/// `Some(x)`, `Rect { width, height }`, `Shape::Rect { width, height }`,
/// `Shape::Empty`. Named fields use braces (ADR-0008); a parenthesized
/// pattern with a named field, a `..` rest, or more than one element can
/// only be a named-field pattern, so it gets the habit diagnostic whose
/// fix swaps the parentheses for braces. A single parenthesized element
/// stays ambiguous until resolution knows the variant's fields.
fn parse_variant_pattern(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let path_start = p.cur_range().start();
  parse_path_segment_list(p);
  let path_end = p.cur_range().start();
  if p.at(T!['{']) || p.at(T!['(']) {
    let brace = p.at(T!['{']);
    let open_range = p.cur_range();
    let scan = if brace { None } else { Some(scan_delimited(p)) };
    let close = if brace { T!['}'] } else { T![')'] };
    let arguments = p.start();
    p.bump_any();
    p.with_newlines(false, |p| {
      Delimited {
        list_kind: TOGI_VARIANT_PATTERN_FIELD_LIST,
        close,
        element_name: "pattern",
        bogus_kind: TOGI_BOGUS_PATTERN,
        parse_element: parse_variant_pattern_field,
      }
      .parse_list(p);
    });
    let close_range = p.cur_range();
    if brace {
      expect_closing_brace(p, open_range);
    } else {
      p.expect(T![')']);
    }
    arguments.complete(p, TOGI_VARIANT_PATTERN_ARGUMENTS);
    let completed = m.complete(p, TOGI_VARIANT_PATTERN);
    if let Some(scan) = scan
      && (scan.has_named || scan.has_rest || scan.elements > 1)
    {
      let source = p.source().text();
      let path = source
        .get(usize::from(path_start) .. usize::from(path_end))
        .unwrap_or_default()
        .trim();
      p.error(
        p.err_builder("fields use `{ … }`, not `( … )`", open_range)
          .with_hint(format!(
            "write the pattern fields in braces: `{path} {{ … }}`"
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
    return completed;
  }
  m.complete(p, TOGI_VARIANT_PATTERN)
}

/// Whether the current token can be a field name in `name: pattern`: an
/// identifier other than `_`, or a keyword used as a name, such as the
/// `type` field of a tagged variant (`{ type: 'chat', .. }`). `mut` is
/// excluded: it starts an identifier pattern instead.
fn at_named_field(p: &mut TogiParser) -> bool {
  ((p.at(IDENT) && p.cur_text() != "_")
    || (TogiSyntaxKind::from_keyword(p.cur_text()).is_some() && p.cur_text() != "mut"))
    && p.lookahead(1) == T![:]
}

/// A field name: an identifier, or a keyword remapped as one, as with
/// member names after `.`.
fn parse_field_name(p: &mut TogiParser) {
  if p.at(IDENT) {
    parse_name(p).ok();
  } else {
    let m = p.start();
    p.bump_remap(IDENT);
    m.complete(p, TOGI_NAME);
  }
}

/// One variant argument: a named field `width: w`, or any plain pattern.
fn parse_variant_pattern_field(p: &mut TogiParser) -> ParsedSyntax {
  if at_named_field(p) {
    let m = p.start();
    parse_field_name(p);
    p.bump(T![:]);
    parse_pattern(p).or_add_diagnostic(p, |p, range| expected_node("pattern", range, p));
    return Present(m.complete(p, TOGI_VARIANT_PATTERN_FIELD));
  }
  parse_pattern(p)
}

/// `{ name, name: renamed, .. }`
fn parse_record_pattern(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let open_range = p.cur_range();
  p.bump(T!['{']);
  p.with_newlines(false, |p| {
    Delimited {
      list_kind: TOGI_RECORD_PATTERN_FIELD_LIST,
      close: T!['}'],
      element_name: "record pattern field",
      bogus_kind: TOGI_BOGUS_PATTERN,
      parse_element: parse_record_pattern_field,
    }
    .parse_list(p);
  });
  expect_closing_brace(p, open_range);
  m.complete(p, TOGI_RECORD_PATTERN)
}

/// One record field: `key: pattern`, or a shorthand (`name`, `mut name`,
/// `_`) or `..`. A shorthand binds the field of the same name.
fn parse_record_pattern_field(p: &mut TogiParser) -> ParsedSyntax {
  let named = at_named_field(p) || (p.cur().is_plain_string_literal() && p.lookahead(1) == T![:]);
  if named {
    let m = p.start();
    if p.cur().is_plain_string_literal() {
      diagnose_foreign_string_literal(p);
      let key = p.start();
      p.bump_any();
      key.complete(p, TOGI_STRING_LITERAL_EXPRESSION);
    } else {
      parse_field_name(p);
    }
    p.bump(T![:]);
    parse_pattern(p).or_add_diagnostic(p, |p, range| expected_node("pattern", range, p));
    return Present(m.complete(p, TOGI_RECORD_PATTERN_FIELD));
  }
  match p.cur() {
    IDENT | T![mut] | T![..] => parse_pattern(p),
    _ => Absent,
  }
}
