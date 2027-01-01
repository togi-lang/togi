use biome_parser::{
  CompletedMarker,
  Parser,
  diagnostic::expected_node,
  parse_lists::ParseSeparatedList,
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
};

use super::{
  super::{expression::diagnose_foreign_string_literal, list::Delimited, parse_name},
  function::parse_function_type,
  parse_type,
  record::parse_record_type,
};
use crate::diagnostics::{Fix, FixSafety, TextEdit};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{TogiSyntaxKind::*, parser::TogiParser};
pub(super) fn parse_primary_type(p: &mut TogiParser) -> ParsedSyntax {
  // `boolean` / `void` / `null` are the TS spellings: diagnosed at the name
  // with a fix to the togi type (the reference type still parses).
  let habit_name = (p.at(IDENT)
    && matches!(p.cur_text(), "boolean" | "void" | "null")
    && p.lookahead(1) != T![.]
    && p.lookahead(1) != T![<])
  .then(|| (p.cur_range(), p.cur_text().to_owned()));
  let parsed = match p.cur() {
    IDENT => parse_reference_type(p),
    T!['{'] => parse_record_type(p),
    T!['('] => parse_tuple_or_parenthesized_type(p),
    T![fn] => parse_function_type(p),
    TOGI_STRING_LITERAL | TOGI_NUMBER_LITERAL | T![true] | T![false] => {
      if p.cur().is_plain_string_literal() {
        diagnose_foreign_string_literal(p);
      }
      let m = p.start();
      p.bump_any();
      m.complete(p, TOGI_LITERAL_TYPE)
    },
    _ => return Absent,
  };
  if let Some((range, name)) = habit_name {
    let (replacement, hint) = match name.as_str() {
      "boolean" => ("Bool", "write `Bool`"),
      "void" => ("()", "write `()` when there is no return value"),
      _ => ("None", "write `None` for an absent `Option` value"),
    };
    p.error(
      p.err_builder(format!("`{name}` is not a togi type"), range)
        .with_hint(hint),
    );
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: format!("replace `{name}` with `{replacement}`"),
      edits: vec![TextEdit {
        range,
        replacement: replacement.to_owned(),
      }],
    });
  }
  // `T[]` and `T?` are the TS spellings of `Array<T>` and `Option<T>`: the
  // brackets stay flat under the enclosing node, with a fix that wraps the
  // type it follows.
  loop {
    let type_start = parsed.range(p).start();
    if p.at(T!['[']) && p.lookahead(1) == T![']'] {
      let open = p.cur_range();
      p.bump(T!['[']);
      let close = p.cur_range();
      p.bump(T![']']);
      let range = biome_rowan::TextRange::new(open.start(), close.end());
      p.error(
        p.err_builder("`[]` after a type is not togi syntax", range)
          .with_hint("write `Array<T>`: `Array<Int>`"),
      );
      p.add_fix(range, Fix {
        safety: FixSafety::Exact,
        message: "rewrite `T[]` as `Array<T>`".to_owned(),
        edits: vec![
          TextEdit {
            range: biome_rowan::TextRange::empty(type_start),
            replacement: "Array<".to_owned(),
          },
          TextEdit {
            range,
            replacement: ">".to_owned(),
          },
        ],
      });
    } else if p.at(T![?]) {
      let range = p.cur_range();
      p.bump(T![?]);
      p.error(
        p.err_builder("`?` after a type is not togi syntax", range)
          .with_hint("write `Option<T>`: `Option<String>`"),
      );
      p.add_fix(range, Fix {
        safety: FixSafety::Exact,
        message: "rewrite `T?` as `Option<T>`".to_owned(),
        edits: vec![
          TextEdit {
            range: biome_rowan::TextRange::empty(type_start),
            replacement: "Option<".to_owned(),
          },
          TextEdit {
            range,
            replacement: ">".to_owned(),
          },
        ],
      });
    } else {
      break;
    }
  }
  Present(parsed)
}

/// `Int`, `THREE.Mesh`, with optional `<...>` arguments: `Array<Array<Int>>`.
pub fn parse_reference_type(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let names = p.start();
  parse_name(p).ok();
  while p.at(T![.]) {
    p.bump(T![.]);
    parse_name(p).or_add_diagnostic(p, |p, range| expected_node("type name", range, p));
  }
  names.complete(p, TOGI_TYPE_NAME_LIST);
  if p.at(T![<]) {
    parse_type_arguments(p);
  }
  m.complete(p, TOGI_REFERENCE_TYPE)
}

/// `<T, U>`
pub fn parse_type_arguments(p: &mut TogiParser) {
  // Callers do not all check the `<` (a turbofish after `::` at EOF, as in
  // `s::::`, reaches here with none left): `bump` would panic there, so a
  // missing `<` is a diagnostic and no node, not an assertion.
  if !p.at(T![<]) {
    p.error(expected_node("type arguments", p.cur_range(), p));
    return;
  }
  let m = p.start();
  p.bump(T![<]);
  p.with_type_arguments(|p| {
    p.with_newlines(false, |p| {
      // Inside `<…>` a `|` is a union separator again, even within a
      // pipe-closure parameter annotation.
      p.with_pipe_parameters(false, |p| {
        Delimited {
          list_kind: TOGI_TYPE_ARGUMENT_LIST,
          close: T![>],
          element_name: "type",
          bogus_kind: TOGI_BOGUS_TYPE,
          parse_element: parse_type,
        }
        .parse_list(p);
      });
    });
  });
  p.expect(T![>]);
  m.complete(p, TOGI_TYPE_ARGUMENTS);
}

/// A method receiver type: `Bag`, `Bag<T: Eq>`, `Pair<Int, String>`.
/// Unlike a reference type, a receiver argument may be a bounded generic
/// parameter (`T: Eq + Ord`); `Bag::<T>::empty()` (the Rust habit) is
/// diagnosed here and recovered by dropping the stray `::` before `<`.
pub fn parse_method_receiver_type(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let names = p.start();
  parse_name(p).ok();
  while p.at(T![.]) {
    p.bump(T![.]);
    parse_name(p).or_add_diagnostic(p, |p, range| expected_node("type name", range, p));
  }
  names.complete(p, TOGI_TYPE_NAME_LIST);
  if p.at(T![::]) && p.lookahead(1) == T![<] {
    let habit_range = p.cur_range();
    p.error(
      p.err_builder("`::` before `<` is not togi syntax", habit_range)
        .with_hint(
          "write the receiver arguments directly: `fn Bag<T>::empty()` has no `::` before `<`",
        ),
    );
    p.add_fix(habit_range, Fix {
      safety: FixSafety::Exact,
      message: "remove the `::` before `<`".to_owned(),
      edits: vec![TextEdit {
        range: habit_range,
        replacement: String::new(),
      }],
    });
    p.bump(T![::]);
  }
  if p.at(T![<]) {
    parse_method_receiver_type_arguments(p);
  }
  m.complete(p, TOGI_METHOD_RECEIVER_TYPE)
}

/// `<T: Eq, Int>`: receiver type arguments, bounded generic parameters
/// alongside plain types.
pub fn parse_method_receiver_type_arguments(p: &mut TogiParser) {
  if !p.at(T![<]) {
    p.error(expected_node("type arguments", p.cur_range(), p));
    return;
  }
  let m = p.start();
  p.bump(T![<]);
  p.with_type_arguments(|p| {
    p.with_newlines(false, |p| {
      p.with_pipe_parameters(false, |p| {
        Delimited {
          list_kind: TOGI_METHOD_RECEIVER_TYPE_ARGUMENT_LIST,
          close: T![>],
          element_name: "type",
          bogus_kind: TOGI_BOGUS_TYPE,
          parse_element: parse_method_receiver_type_argument,
        }
        .parse_list(p);
      });
    });
  });
  p.expect(T![>]);
  m.complete(p, TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS);
}

fn parse_method_receiver_type_argument(p: &mut TogiParser) -> ParsedSyntax {
  // A bare name followed by a single `:` carries bounds (`T: Eq`); any
  // other argument (a concrete type, a nested reference, a plain `T`)
  // is an ordinary type.
  if p.at(IDENT) && p.lookahead(1) == T![:] {
    return parse_generic_parameter(p);
  }
  parse_type(p)
}

/// `(A, B)`, `(A,)` and `()` are tuples; `(A)` groups.
pub(super) fn parse_tuple_or_parenthesized_type(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump(T!['(']);
  let is_tuple = p.with_newlines(false, |p| {
    p.with_pipe_parameters(false, |p| {
      let list = p.start();
      if p.at(T![')']) {
        list.complete(p, TOGI_TUPLE_TYPE_ELEMENT_LIST);
        return true;
      }
      parse_type(p).or_add_diagnostic(p, |p, range| expected_node("type", range, p));
      if !p.at(T![,]) {
        list.abandon(p);
        return false;
      }
      while p.eat(T![,]) && !p.at(T![')']) {
        parse_type(p).or_add_diagnostic(p, |p, range| expected_node("type", range, p));
      }
      list.complete(p, TOGI_TUPLE_TYPE_ELEMENT_LIST);
      true
    })
  });
  p.expect(T![')']);
  m.complete(
    p,
    if is_tuple {
      TOGI_TUPLE_TYPE
    } else {
      TOGI_PARENTHESIZED_TYPE
    },
  )
}

/// `<T, e>`
pub fn parse_type_parameters(p: &mut TogiParser) -> ParsedSyntax {
  if !p.at(T![<]) {
    return Absent;
  }
  let m = p.start();
  p.bump(T![<]);
  p.with_newlines(false, |p| {
    Delimited {
      list_kind: TOGI_GENERIC_PARAMETER_LIST,
      close: T![>],
      element_name: "type parameter",
      bogus_kind: TOGI_BOGUS_TYPE,
      parse_element: parse_generic_parameter,
    }
    .parse_list(p);
  });
  p.expect(T![>]);
  Present(m.complete(p, TOGI_TYPE_PARAMETERS))
}

pub(super) fn parse_generic_parameter(p: &mut TogiParser) -> ParsedSyntax {
  if !p.at(IDENT) {
    return Absent;
  }
  let m = p.start();
  parse_name(p).ok();
  if p.at(T![:]) {
    // `: Eq + Ord`: built-in bounds (validated in HIR lowering). A bound
    // missing after `:` or `+` is a diagnostic, and the (possibly empty)
    // list still completes so the enclosing `<…>` recovers at `>`/`,`.
    let bounds = p.start();
    p.bump(T![:]);
    let list = p.start();
    parse_name(p).or_add_diagnostic(p, |p, range| expected_node("type bound", range, p));
    while p.at(T![+]) {
      p.bump(T![+]);
      parse_name(p).or_add_diagnostic(p, |p, range| expected_node("type bound", range, p));
    }
    list.complete(p, TOGI_TYPE_BOUND_LIST);
    bounds.complete(p, TOGI_TYPE_BOUNDS);
  }
  Present(m.complete(p, TOGI_GENERIC_PARAMETER))
}
