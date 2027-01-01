//! Types: named types with arguments, record types, literal types and unions,
//! tuple and parenthesized types, function types with effect rows, and
//! refinement types `T where expr` (ADR-0029).
//!
//! A `<` in type position is always a generic bracket and a `|` separates union
//! members; expressions never reach this module except as refinement
//! predicates, where the closing `>` of an enclosing type argument list is
//! told apart from a `>` operator by what follows it (see `expression.rs`).

mod function;
mod primary;
mod record;

use biome_parser::{
  Parser,
  diagnostic::expected_node,
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
};

use self::primary::parse_primary_type;
pub use self::{
  function::{parse_effect_row, parse_effect_sum, parse_return_type},
  primary::{parse_method_receiver_type, parse_type_arguments, parse_type_parameters},
  record::{parse_field, parse_field_name},
};
use super::parse_expression;
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{TogiSyntaxKind::*, parser::TogiParser};
/// A type, with unions and refinements around the primary forms:
/// `'a' | Int where 0 <= self | 'b'`.
pub fn parse_type(p: &mut TogiParser) -> ParsedSyntax {
  // Type arguments (`Array<Array<…>>`), tuple types, record and function
  // types all recurse through here; counting here bounds them all.
  if !p.enter_nesting() {
    return Present(p.bogus_to_eof(TOGI_BOGUS_TYPE));
  }
  let parsed = parse_type_counted(p);
  p.exit_nesting();
  parsed
}

fn parse_type_counted(p: &mut TogiParser) -> ParsedSyntax {
  let Present(first) = parse_refinement_type(p) else {
    return Absent;
  };
  if !p.at(T![|]) {
    return Present(first);
  }
  let list = first.precede(p);
  // Inside a pipe-closure parameter annotation (`|x: Int| …`) a `|` closes
  // the parameters instead of opening the next union member.
  while !p.in_pipe_parameters() && p.eat(T![|]) {
    parse_refinement_type(p).or_add_diagnostic(p, |p, range| expected_node("type", range, p));
  }
  let list = list.complete(p, TOGI_UNION_TYPE_LIST);
  Present(list.precede(p).complete(p, TOGI_UNION_TYPE))
}

/// A primary type with an optional `where` refinement.
pub(super) fn parse_refinement_type(p: &mut TogiParser) -> ParsedSyntax {
  let Present(primary) = parse_primary_type(p) else {
    return Absent;
  };
  if !p.at(T![where]) {
    return Present(primary);
  }
  let m = primary.precede(p);
  p.bump(T![where]);
  parse_expression(p).or_add_diagnostic(p, |p, range| expected_node("expression", range, p));
  Present(m.complete(p, TOGI_REFINEMENT_TYPE))
}
