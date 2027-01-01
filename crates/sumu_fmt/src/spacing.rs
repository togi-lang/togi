//! Inter-token spacing decisions.

use togi_syntax::TogiSyntaxKind;

use super::{
  kinds::{ASSIGN_OP_KINDS, is_literal, is_value_end, is_wordlike},
  tokens::{PairCategory, Tok},
};

fn is_jsx_brace(tok: &Tok) -> bool {
  tok.parent.is_some_and(|kind| {
    matches!(
      kind,
      TogiSyntaxKind::TOGI_JSX_EXPRESSION_CHILD
        | TogiSyntaxKind::TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE
        | TogiSyntaxKind::TOGI_JSX_SPREAD_ATTRIBUTE
    )
  })
}

pub fn space_early(prev: &Tok, cur: &Tok) -> Option<bool> {
  use TogiSyntaxKind as K;
  if prev.kind == K::UNICODE_BOM {
    return Some(false);
  }
  if cur.kind == K::JSX_TEXT_LITERAL || prev.kind == K::JSX_TEXT_LITERAL {
    return Some(false);
  }
  if matches!(
    prev.kind,
    K::TOGI_STRING_HEAD
      | K::TOGI_MULTILINE_STRING_HEAD
      | K::TOGI_STRING_MIDDLE
      | K::TOGI_MULTILINE_STRING_MIDDLE
  ) {
    return Some(false);
  }
  if matches!(
    cur.kind,
    K::TOGI_STRING_MIDDLE
      | K::TOGI_STRING_TAIL
      | K::TOGI_MULTILINE_STRING_MIDDLE
      | K::TOGI_MULTILINE_STRING_TAIL
  ) {
    return Some(false);
  }
  if matches!(cur.kind, K::COMMA | K::SEMICOLON) {
    return Some(false);
  }
  if matches!(cur.kind, K::R_PAREN | K::R_BRACK) {
    return Some(false);
  }
  if cur.kind == K::R_CURLY {
    let jsx_brace = cur.parent.is_some_and(|kind| {
      matches!(
        kind,
        K::TOGI_JSX_EXPRESSION_CHILD
          | K::TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE
          | K::TOGI_JSX_SPREAD_ATTRIBUTE
      )
    });
    return Some(!jsx_brace && prev.kind != K::L_CURLY);
  }
  if matches!(prev.kind, K::L_PAREN | K::L_BRACK) {
    return Some(false);
  }
  if prev.kind == K::L_CURLY {
    let jsx_brace = prev.parent.is_some_and(|kind| {
      matches!(
        kind,
        K::TOGI_JSX_EXPRESSION_CHILD
          | K::TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE
          | K::TOGI_JSX_SPREAD_ATTRIBUTE
      )
    });
    return Some(!jsx_brace);
  }
  if matches!(cur.kind, K::DOT | K::COLON2) {
    return Some(false);
  }
  if matches!(prev.kind, K::COLON2 | K::DOT) {
    return Some(false);
  }
  if matches!(cur.kind, K::DOT2 | K::DOT2EQ) {
    return Some(false);
  }
  if matches!(prev.kind, K::DOT2 | K::DOT2EQ | K::DOT3) {
    return Some(false);
  }
  if cur.kind == K::QUESTION {
    return Some(false);
  }
  if prev.kind == K::HASH {
    return Some(false);
  }
  if prev.kind == K::L_ANGLE && (prev.in_type || prev.in_jsx) {
    return Some(false);
  }
  if cur.kind == K::EQ && cur.in_jsx_attr_init {
    return Some(false);
  }
  if prev.kind == K::EQ && prev.in_jsx_attr_init {
    return Some(false);
  }
  if cur.kind == K::L_CURLY && cur.in_jsx && prev.kind == K::R_ANGLE {
    return Some(false);
  }
  // Adjacent JSX expression children (`{a}{b}`): a space here would
  // re-parse as JSX text, so the braces hug.
  if cur.kind == K::L_CURLY && prev.kind == K::R_CURLY && is_jsx_brace(cur) && is_jsx_brace(prev) {
    return Some(false);
  }
  if cur.in_jsx_attr_init
    && (cur.kind == K::L_CURLY || cur.kind == K::L_ANGLE)
    && prev.kind == K::EQ
  {
    return Some(false);
  }
  None
}

/// Keywords that introduce an expression: an array literal after one
/// takes a space, unlike indexing after a value-end.
const fn takes_expr_keyword(kind: TogiSyntaxKind) -> bool {
  use TogiSyntaxKind as K;
  matches!(
    kind,
    K::RETURN_KW | K::IF_KW | K::WHILE_KW | K::MATCH_KW | K::IN_KW
  )
}

fn paren_or_bracket_space(prev: &Tok, cur: &Tok) -> bool {
  use TogiSyntaxKind as K;
  if prev.is_unary_op {
    return false;
  }
  if cur.kind == K::L_PAREN {
    if prev.kind == K::RETURN_KW && prev.parent == Some(K::TOGI_RETURN_CLAUSE) {
      return false;
    }
    return !(is_value_end(prev.kind) && !is_wordlike(prev.kind)
      || prev.kind == K::IDENT
      || prev.kind == K::FN_KW);
  }
  if takes_expr_keyword(prev.kind) {
    return true;
  }
  !is_value_end(prev.kind)
}

pub fn needs_space(prev: &Tok, cur: &Tok) -> bool {
  use TogiSyntaxKind as K;
  if let Some(space) = space_early(prev, cur) {
    return space;
  }
  if cur.kind == K::L_PAREN || cur.kind == K::L_BRACK {
    return paren_or_bracket_space(prev, cur);
  }
  if cur.kind == K::L_ANGLE {
    if prev.is_binary_op
      || ASSIGN_OP_KINDS.contains(&prev.kind)
      || prev.kind == K::COMMA
      || takes_expr_keyword(prev.kind)
    {
      return true;
    }
    if cur.in_type || cur.in_jsx || prev.kind == K::COLON2 {
      return false;
    }
    return true;
  }
  if cur.kind == K::R_ANGLE {
    if prev.kind == K::L_ANGLE || cur.in_type || cur.in_jsx {
      return false;
    }
    return true;
  }
  if cur.kind == K::RANGLE2 || prev.kind == K::RANGLE2 {
    return true;
  }
  if cur.kind == K::SLASH && cur.in_jsx {
    return false;
  }
  if prev.kind == K::SLASH && prev.in_jsx {
    return false;
  }
  if cur.kind == K::COLON {
    return false;
  }
  if prev.kind == K::COLON {
    return !prev.in_jsx_namespace;
  }
  if prev.is_unary_op {
    // `- -1` / `+ +1` must keep their space: gluing them would re-lex as
    // the decrement/increment tokens `--` / `++`.
    return prev.kind == cur.kind && matches!(prev.kind, K::MINUS | K::PLUS);
  }
  if cur.in_pipe_closure && cur.is_pipe_closer {
    return false;
  }
  if prev.in_pipe_closure && prev.kind == K::PIPE && !prev.is_pipe_closer {
    return false;
  }
  if prev.is_pipe_closer {
    return true;
  }
  if prev.kind == K::COMMA {
    return true;
  }
  if prev.is_binary_op || cur.is_binary_op {
    return true;
  }
  if (prev.kind == K::PLUS
    && matches!(
      prev.parent,
      Some(K::TOGI_EFFECT_SUM | K::TOGI_TYPE_BOUND_LIST)
    ))
    || (cur.kind == K::PLUS
      && matches!(
        cur.parent,
        Some(K::TOGI_EFFECT_SUM | K::TOGI_TYPE_BOUND_LIST)
      ))
  {
    return true;
  }
  if ASSIGN_OP_KINDS.contains(&prev.kind) || ASSIGN_OP_KINDS.contains(&cur.kind) {
    return true;
  }
  if matches!(prev.kind, K::FAT_ARROW | K::THIN_ARROW | K::PIPE_GT)
    || matches!(cur.kind, K::FAT_ARROW | K::THIN_ARROW | K::PIPE_GT)
  {
    return true;
  }
  if prev.kind == K::PIPE || cur.kind == K::PIPE {
    return true;
  }
  if cur.kind == K::L_CURLY {
    return true;
  }
  if cur.kind == K::HASH {
    return true;
  }
  if cur.kind == K::STAR && matches!(prev.kind, K::IMPORT_KW | K::EXPORT_KW) {
    return true;
  }
  if cur.is_unary_op {
    // A unary operand follows a wordlike keyword (`return -1`, `if !b`)
    // with a space; after operators and openers the checks above have
    // already decided, and after a value a unary operator would have
    // been marked binary instead.
    return is_wordlike(prev.kind);
  }
  if is_value_end(prev.kind) {
    return is_wordlike(cur.kind) || is_literal(cur.kind);
  }
  is_wordlike(cur.kind) || is_literal(cur.kind)
}
pub const fn pair_category(parent: Option<TogiSyntaxKind>) -> PairCategory {
  use TogiSyntaxKind as K;
  match parent {
    Some(K::TOGI_BLOCK_EXPRESSION) => PairCategory::Block,
    Some(K::TOGI_EFFECT_DECLARATION) => PairCategory::OpList,
    Some(K::TOGI_MATCH_EXPRESSION | K::TOGI_HANDLE_EXPRESSION) => PairCategory::Arms,
    Some(K::TOGI_TUPLE_EXPRESSION | K::TOGI_TUPLE_PATTERN | K::TOGI_TUPLE_TYPE) =>
      PairCategory::TupleList,
    Some(
      K::TOGI_RECORD_EXPRESSION
      | K::TOGI_RECORD_PATTERN
      | K::TOGI_ARRAY_EXPRESSION
      | K::TOGI_ARRAY_PATTERN
      | K::TOGI_PARAMETERS
      | K::TOGI_CALL_ARGUMENTS
      | K::TOGI_NAMED_IMPORTS
      | K::TOGI_EXPORT_NAMED_DECLARATION
      | K::TOGI_STRUCT_FIELDS
      | K::TOGI_VARIANT_FIELDS
      | K::TOGI_VARIANT_PATTERN_ARGUMENTS
      | K::TOGI_RECORD_TYPE
      | K::TOGI_FUNCTION_TYPE_PARAMETERS
      | K::TOGI_ATTRIBUTE_ARGUMENTS
      | K::TOGI_ENUM_DECLARATION,
    ) => PairCategory::CommaList,
    _ => PairCategory::Single,
  }
}

pub fn flat_len(toks: &[Tok], from: usize, to_exclusive: usize) -> usize {
  // Length decisions must be stable across formats: the formatter itself
  // adds trailing commas and removes `match`/`handle` arm commas, so
  // those commas are not counted (element separator commas are present
  // in both runs and are counted).
  let mut len = 0usize;
  let mut last: Option<usize> = None;
  let mut index = from;
  while index < to_exclusive {
    let tok = &toks[index];
    if tok.kind == TogiSyntaxKind::COMMA {
      let arm_separator = matches!(
        tok.parent,
        Some(
          TogiSyntaxKind::TOGI_MATCH_ARM
            | TogiSyntaxKind::TOGI_OPERATION_CLAUSE
            | TogiSyntaxKind::TOGI_RETURN_CLAUSE,
        )
      );
      let next_is_closer = toks.get(index + 1).is_some_and(|next| {
        matches!(
          next.kind,
          TogiSyntaxKind::R_PAREN | TogiSyntaxKind::R_BRACK | TogiSyntaxKind::R_CURLY
        )
      });
      if !arm_separator && !next_is_closer {
        len += 1;
      }
      index += 1;
      continue;
    }
    if let Some(prev) = last
      && needs_space(&toks[prev], tok)
    {
      len += 1;
    }
    len += tok.effective_text.chars().count();
    last = Some(index);
    index += 1;
  }
  len
}
