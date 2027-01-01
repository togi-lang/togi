use biome_parser::{CompletedMarker, Parser};

use super::parse_expression;
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{TogiSyntaxKind::*, parser::TogiParser};

pub(in crate::grammar) fn parse_template(p: &mut TogiParser) -> CompletedMarker {
  parse_template_inner(p)
}

/// A backtick template directly after a tag: parses into the same template
/// node, wrapped by the caller in a tagged-template node.
pub(in crate::grammar) fn parse_tagged_template(p: &mut TogiParser) -> CompletedMarker {
  parse_template_inner(p)
}

fn parse_template_inner(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  p.bump_any();
  let elements = p.start();
  loop {
    let element = p.start();
    p.with_newlines(false, |p| {
      p.with_struct_literals_banned(false, |p| {
        parse_expression(p).ok();
      });
    });
    match p.cur() {
      TOGI_STRING_MIDDLE => {
        p.bump_any();
        element.complete(p, TOGI_TEMPLATE_ELEMENT);
      },
      TOGI_STRING_TAIL => {
        p.bump_any();
        element.complete(p, TOGI_TEMPLATE_ELEMENT);
        break;
      },
      _ => {
        if !p.has_preceding_line_break() && !p.at(EOF) {
          p.error(p.err_builder("expected `}` to close the interpolation", p.cur_range()));
        }
        element.complete(p, TOGI_TEMPLATE_ELEMENT);
        break;
      },
    }
  }
  elements.complete(p, TOGI_TEMPLATE_ELEMENT_LIST);
  m.complete(p, TOGI_TEMPLATE_EXPRESSION)
}
