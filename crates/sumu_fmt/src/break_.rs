//! Multiline-break decisions for the formatter.

use togi_syntax::TogiSyntaxKind;

use super::{MAX_WIDTH, formatter::Formatter, pairs::Break, tokens::Tok};

const fn is_template_chunk(tok: &Tok) -> bool {
  matches!(
    tok.kind,
    TogiSyntaxKind::TOGI_STRING_MIDDLE | TogiSyntaxKind::TOGI_STRING_TAIL
  )
}

impl Formatter<'_> {
  /// Break decision inside template interpolations. A chunk token
  /// (`}…` middle/tail) must hug the expression before it, and no break
  /// may be generated inside a single-line interpolation at all — a
  /// newline there terminates the string and the output would not
  /// re-parse. Inside a multi-line template's interpolation only breaks
  /// present in the source (and breaks forced by a line comment) are
  /// preserved; width-driven and pair-driven breaks are suppressed
  /// because their column/width accounting counts string text as code.
  pub const fn template_break(&self, tok: &Tok) -> Option<Break> {
    let is_template_chunk = is_template_chunk(tok);
    if tok.in_single_line_template {
      return Some(Break::Inline);
    }
    if is_template_chunk {
      return Some(if self.force_break {
        Break::Continuation(self.continuation_level())
      } else {
        Break::Inline
      });
    }
    if tok.in_template_element {
      return Some(if self.force_break || tok.leading_newlines > 0 {
        Break::Continuation(self.continuation_level())
      } else {
        Break::Inline
      });
    }
    None
  }

  /// Building a width-decided pair's expanded layout: breaks after
  /// its opener and top-level commas are structural. Template chunks
  /// and single-line interpolations still hug (a newline would
  /// terminate the string).
  pub fn expand_break(&self, index: usize, tok: &Tok) -> Option<Break> {
    let pair_index = self.expand_pair?;
    let after_separator = index - 1 == self.pairs[pair_index].open
      || self.pairs[pair_index].top_commas.contains(&(index - 1));
    if !after_separator || tok.in_single_line_template || is_template_chunk(tok) {
      return None;
    }
    let level = self
      .stack
      .iter()
      .find(|&&(stack_pair, _)| stack_pair == pair_index)
      .map_or(self.cur_line_level, |&(_, level)| level);
    Some(Break::Structural(level + 1))
  }

  pub fn decide_break(&self, index: usize) -> Break {
    if index == 0 {
      return Break::Inline;
    }
    let tok = &self.toks[index];
    let prev = &self.toks[index - 1];
    if tok.kind == TogiSyntaxKind::ELSE_KW {
      // A preceding line comment owns the rest of its line: joining
      // `else` onto it would swallow the keyword, so break instead.
      return if self.force_break {
        Break::Structural(self.stmt_level)
      } else {
        Break::Inline
      };
    }
    if let Some(brk) = self.expand_break(index, tok) {
      return brk;
    }
    if let Some(brk) = self.template_break(tok) {
      return brk;
    }
    if let Some(&pair_index) = self.close_to_pair.get(&index) {
      let pair = &self.pairs[pair_index];
      if pair.multiline && !pair.empty {
        let level = self
          .stack
          .iter()
          .find(|&&(stack_pair, _)| stack_pair == pair_index)
          .map_or(0, |&(_, level)| level);
        return Break::Structural(level);
      }
      // An empty/non-breaking pair after a line comment (e.g.
      // `[ // lc\n ]`) must still break, or the closer is swallowed.
      if self.force_break {
        let level = self
          .stack
          .iter()
          .find(|&&(stack_pair, _)| stack_pair == pair_index)
          .map_or(self.stmt_level, |&(_, level)| level);
        return Break::Structural(level);
      }
      return Break::Inline;
    }
    if let Some(&pair_index) = self.open_to_pair.get(&(index - 1)) {
      let pair = &self.pairs[pair_index];
      if pair.multiline && !pair.empty {
        return Break::Structural(self.cur_line_level + 1);
      }
      return Break::Inline;
    }
    if prev.kind == TogiSyntaxKind::COMMA
      && self
        .stack
        .last()
        .is_some_and(|&(pair_index, _)| self.pairs[pair_index].multiline)
      && tok.element_list.is_some()
    {
      let level = self.stack.last().map_or(0, |&(_, level)| level + 1);
      return Break::Structural(level);
    }
    if tok.element_list.is_some() || tok.structural {
      if let Some(&(pair_index, level)) = self.stack.last() {
        let pair = &self.pairs[pair_index];
        if pair.multiline {
          return Break::Structural(level + 1);
        }
        // for a block-relative statement; blocks are multiline when they
        if tok.element_list.is_some() {
          return Break::Inline;
        }
      } else {
        return Break::Structural(0);
      }
    }
    if self.force_break {
      return Break::Continuation(self.continuation_level());
    }
    if let Some(&(pair_index, _)) = self.stack.last()
      && !self.pairs[pair_index].multiline
    {
      return Break::Inline;
    }
    if tok.leading_newlines > 0
      && prev.kind == TogiSyntaxKind::R_BRACK
      && prev.parent == Some(TogiSyntaxKind::TOGI_ATTRIBUTE)
    {
      return Break::Structural(self.stmt_level);
    }
    let orig_newline = tok.leading_newlines > 0;
    if orig_newline {
      if tok.in_template {
        let inner_pair_in_template = tok.enclosing_pair.is_some_and(|pair_index| {
          let opener = self.pairs[pair_index].open;
          self.toks[opener].in_template
        });
        if !inner_pair_in_template {
          return Break::Inline;
        }
      }
      return Break::Continuation(self.continuation_level());
    }
    if let Some(brk) = self.width_break(index, tok) {
      return brk;
    }
    Break::Inline
  }

  /// Chain/binary breaks stay build-time measurements (actual
  /// column plus one segment), deliberately not printer
  /// possible-newlines: a printer save point at a chain operator
  /// would be rolled back to by same-line text beyond the segment
  /// (the parameter-list pull-back), while this measurement never
  /// looks past the segment end.
  pub fn width_break(&self, index: usize, tok: &Tok) -> Option<Break> {
    let is_chain_op = matches!(
      tok.kind,
      TogiSyntaxKind::DOT | TogiSyntaxKind::PIPE_GT | TogiSyntaxKind::RANGLE2
    ) && !tok.in_type
      && !matches!(
        tok.parent,
        Some(
          TogiSyntaxKind::TOGI_AWAIT_EXPRESSION
            | TogiSyntaxKind::TOGI_TRY_EXPRESSION
            | TogiSyntaxKind::TOGI_JSX_MEMBER_NAME
        )
      );
    let is_binary_only = tok.is_binary_op
      && matches!(
        tok.kind,
        TogiSyntaxKind::STAR
          | TogiSyntaxKind::STAR2
          | TogiSyntaxKind::SLASH
          | TogiSyntaxKind::PERCENT
          | TogiSyntaxKind::EQ2
          | TogiSyntaxKind::NEQ
          | TogiSyntaxKind::AMP2
          | TogiSyntaxKind::PIPE2
          | TogiSyntaxKind::LTEQ
          | TogiSyntaxKind::GTEQ
          | TogiSyntaxKind::R_ANGLE
      );
    if (is_chain_op || is_binary_only) && self.col + self.segment_len(index) > MAX_WIDTH {
      return Some(Break::Continuation(self.continuation_level()));
    }
    None
  }
}
