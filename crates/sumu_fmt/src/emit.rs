//! Token emission for the formatter.

use togi_syntax::TogiSyntaxKind;

use super::{formatter::Formatter, pairs::Break, spacing::needs_space};

impl Formatter<'_> {
  /// Inline-mode spacing before a token. A width-decided pair's
  /// closer gets no space here: the space before it (record style
  /// `{ .. }`) is part of the flat layout inside the region, and in
  /// the expanded layout the closer follows a newline instead.
  /// Inside a width-decided pair's flat layout, the separator after a
  /// top-level comma is a possible newline so the printer can break
  /// (and thus expand) the region on overflow.
  pub fn emit_inline_space(&mut self, index: usize, tok: &super::tokens::Tok) {
    let width_closer = self.close_to_pair.get(&index).is_some_and(|&pair_index| {
      self.pairs[pair_index].width_decided || self.pairs[pair_index].measured
    });
    if index == 0 || self.at_line_start || width_closer || !needs_space(&self.toks[index - 1], tok)
    {
      return;
    }
    let flat_separator = self
      .flat_pair
      .is_some_and(|pair_index| self.pairs[pair_index].top_commas.contains(&(index - 1)));
    if flat_separator {
      self
        .items
        .push_signal(dprint_core::formatting::Signal::SpaceOrNewLine);
      self.any_output = true;
      self.last_ends_space = true;
      self.last_ends_newline = false;
      self.col += 1;
    } else {
      self.write_space();
    }
  }

  /// Level a token after a leading line comment breaks to: a closer's
  /// opener level (like a multiline closer), else a continuation level.
  /// A comment-only empty pair (`[\n  // c\n]`) carries the comment as
  /// the closer's leading trivia on pass 1 but as the opener's
  /// trailing trivia on pass 2, where `decide_break` already breaks to
  /// the opener level — matching it here keeps formatting idempotent.
  fn closer_level(&self, index: usize) -> usize {
    self
      .close_to_pair
      .get(&index)
      .and_then(|&pair_index| {
        self
          .stack
          .iter()
          .find(|&&(stack_pair, _)| stack_pair == pair_index)
          .map(|&(_, level)| level)
      })
      .unwrap_or_else(|| self.continuation_level())
  }

  /// Emits a JSX text token, or the token right after one, verbatim:
  /// no break or spacing decision may glue or split JSX children.
  fn emit_jsx_token(&mut self, index: usize, tok: &super::tokens::Tok, is_jsx_text: bool) {
    self.line_pending_indent = None;
    for comment in &tok.leading_comments {
      self.write_space_if_needed();
      self.write_text(&comment.text);
      if comment.line {
        // A line comment owns the rest of its line: without a
        // break, the token text below would be swallowed by it.
        let level = self.cur_line_level;
        self.newline(level, false);
      }
    }
    self.write_text(&tok.effective_text);
    // Keep the indent stack in sync (as the non-JSX path in
    // `emit_token` does): `{` after JSX text opens a pair and its
    // `}`-side neighbours look the opener's level up on this stack.
    if let Some(&pair_index) = self.open_to_pair.get(&index) {
      self.stack.push((pair_index, self.cur_line_level));
    }
    if self.close_to_pair.contains_key(&index) {
      self
        .stack
        .retain(|&(pair_index, _)| self.pairs[pair_index].close != index);
    }
    self.emit_trailing_comments(index);
    // A following JSX token is emitted here without a break
    // decision, so a trailing line comment would swallow it;
    // break at this line's level and consume the forced break.
    let next_is_jsx_branch = index + 1 < self.toks.len()
      && (is_jsx_text || self.toks[index + 1].kind == TogiSyntaxKind::JSX_TEXT_LITERAL);
    if next_is_jsx_branch && tok.trailing_comments.iter().any(|comment| comment.line) {
      let level = self.cur_line_level;
      self.newline(level, false);
      self.force_break = false;
    }
  }

  pub fn emit_token(&mut self, index: usize) {
    let tok = self.toks[index].clone();
    let prev_is_jsx_text =
      index > 0 && self.toks[index - 1].kind == TogiSyntaxKind::JSX_TEXT_LITERAL;
    let is_jsx_text = tok.kind == TogiSyntaxKind::JSX_TEXT_LITERAL;

    if is_jsx_text || prev_is_jsx_text {
      self.emit_jsx_token(index, &tok, is_jsx_text);
      return;
    }

    let brk = if index == 0 && !tok.leading_comments.is_empty() {
      Break::Structural(0)
    } else {
      self.decide_break(index)
    };
    let after_opener = index > 0 && self.open_to_pair.contains_key(&(index - 1));
    let blank_before = tok.leading_newlines >= 2 && index > 0 && !after_opener;

    let cont_level = self.closer_level(index);
    if let Some(&pair_index) = self.close_to_pair.get(&index)
      && self.pairs[pair_index].insert_trailing_comma
      && !self.force_break
    {
      self.write_text(",");
    }

    let mut mode = brk;
    let mut first_comment = true;
    for comment in &tok.leading_comments.clone() {
      match mode {
        Break::Inline => {
          self.write_space_if_needed();
          self.write_text(&comment.text);
          if comment.line {
            mode = Break::Continuation(cont_level);
          }
        },
        Break::Structural(level) | Break::Continuation(level) => {
          if !(first_comment && index == 0) {
            let blank = comment.newlines_before >= 2;
            self.newline(level, blank && self.any_output);
            self.write_indent_if_pending();
          }
          self.write_text(&comment.text);
          if comment.line {}
        },
      }
      first_comment = false;
    }

    match mode {
      Break::Inline => {
        self.emit_inline_space(index, &tok);
        self.write_indent_if_pending();
      },
      Break::Structural(level) => {
        self.stmt_level = level;
        let at_start_with_comments = index == 0 && !tok.leading_comments.is_empty();
        if self.line_pending_indent.is_none() && !at_start_with_comments {
          let blank = if tok.leading_comments.is_empty() {
            blank_before
          } else {
            tok.leading_tail_newlines >= 2
          };
          self.newline(level, blank);
        } else if !tok.leading_comments.is_empty() {
          self.newline(level, tok.leading_tail_newlines >= 2);
        }
        self.write_indent_if_pending();
      },
      Break::Continuation(level) => {
        if self.line_pending_indent.is_none() {
          let blank = !tok.leading_comments.is_empty() && tok.leading_tail_newlines >= 2;
          self.newline(level, blank);
        }
        self.write_indent_if_pending();
      },
    }
    if matches!(mode, Break::Structural(_)) {
      self.stmt_level = self.cur_line_level;
    }

    self.write_text(&tok.effective_text);
    self.force_break = false;

    if let Some(&pair_index) = self.open_to_pair.get(&index) {
      self.stack.push((pair_index, self.cur_line_level));
    }
    if self.close_to_pair.contains_key(&index) {
      self
        .stack
        .retain(|&(pair_index, _)| self.pairs[pair_index].close != index);
    }
    self.emit_trailing_comments(index);
  }

  pub fn emit_trailing_comments(&mut self, index: usize) {
    let comments = self.toks[index].trailing_comments.clone();
    for comment in &comments {
      self.write_space_if_needed();
      self.write_text(&comment.text);
      if comment.line {
        self.force_break = true;
      }
    }
  }
}
