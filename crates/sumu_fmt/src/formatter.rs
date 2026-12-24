//! The formatter's token-emission core.
//!
//! Emission builds dprint-core print items instead of writing text
//! directly: token texts and comments are string items, breaks are
//! newline signals at an absolute indent level (tracked here and
//! emitted as indent-signal deltas). Pairs whose width fit is not
//! forced by layout or comments come in two kinds: call arguments
//! are emitted as a dprint condition region (flat layout vs expanded
//! layout, decided by the printer when the flat layout exceeds the
//! width), while parameter lists, comma lists, tuples, blocks, arms,
//! and op lists are *measured* — a trial flat replay at emission
//! decides flat vs expanded by the actual column where the opener
//! lands, so following same-line content can never pull the pair
//! open through the printer's possible-newline save point (the
//! failure that rules the region out for those families). Break /
//! spacing decisions are the same ones the streaming emitter made;
//! only the sink and the width measurement changed.

use dprint_core::formatting::{
  Arena,
  Condition,
  ConditionProperties,
  LineNumber,
  PrintItems,
  PrintOptions,
  Signal,
  condition_resolvers,
  ir_helpers::InfoRegion,
  print,
};
use rustc_hash::FxHashMap;
use togi_syntax::{TogiSyntaxKind, TogiSyntaxNode};

use super::{
  INDENT,
  MAX_WIDTH,
  pairs::{finish_pairs, match_pairs},
  spacing::flat_len,
  tokens::{Comment, Pair, Tok, collect_tokens},
};

/// Scalar emitter state that can be snapshotted and restored when a
/// call-argument region's flat and expanded layouts are both built.
#[derive(Clone)]
#[expect(clippy::struct_excessive_bools)]
struct Snapshot {
  col: usize,
  line_pending_indent: Option<usize>,
  cur_line_level: usize,
  stmt_level: usize,
  at_line_start: bool,
  force_break: bool,
  indent_level: usize,
  any_output: bool,
  last_ends_space: bool,
  last_ends_newline: bool,
  stack: Vec<(usize, usize)>,
}

#[expect(clippy::struct_excessive_bools)]
pub struct Formatter<'a> {
  pub toks: Vec<Tok>,
  pub pairs: Vec<Pair>,
  /// Per-token count of pairs whose `drop_commas` contain it (the
  /// union `emit_range` consults, as counts so a runtime swap of
  /// one pair's drops is a delta insert/remove of just that pair's
  /// commas instead of an all-pairs rebuild). Zero counts are
  /// pruned, so presence means "some pair drops this token".
  pub drop_counts: FxHashMap<usize, usize>,
  pub open_to_pair: FxHashMap<usize, usize>,
  pub close_to_pair: FxHashMap<usize, usize>,
  pub eof_comments: Vec<Comment>,
  pub arena: &'a Arena,
  pub source_len: usize,
  pub items: PrintItems<'a>,
  pub col: usize,
  pub line_pending_indent: Option<usize>,
  pub cur_line_level: usize,
  pub stmt_level: usize,
  pub at_line_start: bool,
  pub force_break: bool,
  pub stack: Vec<(usize, usize)>, // (pair index, opener line level)
  pub indent_level: usize,
  pub any_output: bool,
  pub last_ends_space: bool,
  pub last_ends_newline: bool,
  /// Pair whose flat layout is being built (separators become
  /// `SpaceOrNewLine` so the printer can break the region).
  pub flat_pair: Option<usize>,
  /// Pair whose expanded layout is being built (separators break).
  pub expand_pair: Option<usize>,
  /// Hard newlines emitted while `counting_newlines` is set (a
  /// measured pair's trial replay watches this to detect a flat
  /// layout that needs a break inside).
  pub newline_count: usize,
  pub counting_newlines: bool,
}

impl<'a> Formatter<'a> {
  pub fn new(root: &TogiSyntaxNode, source_len: usize, arena: &'a Arena) -> Self {
    let (mut toks, eof_comments, block_counts) = collect_tokens(root);
    let (mut pairs, open_to_pair, close_to_pair) = match_pairs(&mut toks);
    finish_pairs(&toks, &mut pairs, &block_counts);
    let mut drop_counts: FxHashMap<usize, usize> = FxHashMap::default();
    for pair in &pairs {
      for &comma in &pair.drop_commas {
        *drop_counts.entry(comma).or_insert(0) += 1;
      }
    }
    Self {
      toks,
      pairs,
      drop_counts,
      open_to_pair,
      close_to_pair,
      eof_comments,
      arena,
      source_len,
      items: PrintItems::new(arena),
      col: 0,
      line_pending_indent: None,
      cur_line_level: 0,
      stmt_level: 0,
      at_line_start: true,
      force_break: false,
      stack: Vec::new(),
      indent_level: 0,
      any_output: false,
      last_ends_space: false,
      last_ends_newline: false,
      flat_pair: None,
      expand_pair: None,
      newline_count: 0,
      counting_newlines: false,
    }
  }

  fn snapshot(&self) -> Snapshot {
    Snapshot {
      col: self.col,
      line_pending_indent: self.line_pending_indent,
      cur_line_level: self.cur_line_level,
      stmt_level: self.stmt_level,
      at_line_start: self.at_line_start,
      force_break: self.force_break,
      indent_level: self.indent_level,
      any_output: self.any_output,
      last_ends_space: self.last_ends_space,
      last_ends_newline: self.last_ends_newline,
      stack: self.stack.clone(),
    }
  }

  fn restore(&mut self, snapshot: Snapshot) {
    self.col = snapshot.col;
    self.line_pending_indent = snapshot.line_pending_indent;
    self.cur_line_level = snapshot.cur_line_level;
    self.stmt_level = snapshot.stmt_level;
    self.at_line_start = snapshot.at_line_start;
    self.force_break = snapshot.force_break;
    self.indent_level = snapshot.indent_level;
    self.any_output = snapshot.any_output;
    self.last_ends_space = snapshot.last_ends_space;
    self.last_ends_newline = snapshot.last_ends_newline;
    self.stack = snapshot.stack;
  }

  /// Emits indent signals moving the printer's indent level to the
  /// absolute `level`.
  pub fn adjust_indent(&mut self, level: usize) {
    while self.indent_level < level {
      self.items.push_signal(Signal::StartIndent);
      self.indent_level += 1;
    }
    while self.indent_level > level {
      self.items.push_signal(Signal::FinishIndent);
      self.indent_level -= 1;
    }
  }

  /// Records a pending indent level (already applied to the IR indent
  /// at the preceding newline or by the caller adjusting now).
  pub fn set_pending_indent(&mut self, level: usize) {
    self.adjust_indent(level);
    self.line_pending_indent = Some(level);
    self.cur_line_level = level;
  }

  pub fn run(&mut self) -> String {
    let count = self.toks.len();
    self.emit_range(0, count);
    for comment in self.eof_comments.clone() {
      if self.any_output {
        self.newline(0, comment.newlines_before >= 2 && !self.at_line_start);
        self.write_indent_if_pending();
      }
      self.write_text(&comment.text);
      if comment.line {
        self.at_line_start = false;
      }
    }
    self.adjust_indent(0);
    let main_items = std::mem::replace(&mut self.items, PrintItems::new(self.arena));
    let mut formatted = print(main_items, PrintOptions {
      max_width: u32::try_from(MAX_WIDTH).unwrap_or(u32::MAX),
      indent_width: u8::try_from(INDENT).unwrap_or(0),
      use_tabs: false,
      new_line_text: "\n",
      output_capacity: self.source_len + 64,
    });
    while formatted.ends_with('\n') {
      formatted.pop();
    }
    if !formatted.is_empty() {
      formatted.push('\n');
    }
    formatted
  }

  /// Emits tokens `from .. to_exclusive`, handling dropped commas and
  /// width-decided call-argument pairs.
  pub fn emit_range(&mut self, from: usize, to_exclusive: usize) {
    let mut index = from;
    while index < to_exclusive {
      if self.drop_counts.contains_key(&index) {
        // A dropped comma's comments must survive: emit its leading
        // comments (in source order, before the trailing ones) at the
        // nearest valid position — inline after the previous token for
        // block comments, on a fresh arm-level line for line comments
        // or after a preceding line comment (where inline text would be
        // swallowed by that comment).
        let mut comments: Vec<Comment> = self.toks[index].leading_comments.clone();
        comments.extend(self.toks[index].trailing_comments.clone());
        for comment in &comments {
          self.emit_dropped_comma_comment(comment);
        }
        index += 1;
        continue;
      }
      if let Some(&pair_index) = self.open_to_pair.get(&index)
        && self.pairs[pair_index].width_decided
      {
        index = self.emit_width_pair(pair_index);
        continue;
      }
      if let Some(&pair_index) = self.open_to_pair.get(&index)
        && self.pairs[pair_index].measured
      {
        index = self.emit_measured_pair(pair_index);
        continue;
      }
      self.emit_token(index);
      index += 1;
    }
  }

  /// Emits a width-decided call-argument pair as a dprint condition
  /// region: the flat layout (with possible-newline marks at the
  /// separators) is printed first; if it broke anywhere (overflow or
  /// a forced break inside), the reevaluation after the region
  /// reprints the expanded layout with hardline separators, indent,
  /// and a trailing comma. Returns the index after the closer.
  pub fn emit_width_pair(&mut self, pair_index: usize) -> usize {
    let (open, close) = {
      let pair = &self.pairs[pair_index];
      (pair.open, pair.close)
    };
    self.emit_token(open);
    let opener_level = self
      .stack
      .iter()
      .find(|&&(stack_pair, _)| stack_pair == pair_index)
      .map_or(self.cur_line_level, |&(_, level)| level);
    let after_opener = self.snapshot();
    let saved_flat = self.flat_pair;
    let saved_expand = self.expand_pair;
    // This pair's layouts are conditional items, not text inserted
    // into an enclosing measured trial: their internal hardlines
    // must not count as breaks of an enclosing flat layout.
    let saved_counting = self.counting_newlines;
    self.counting_newlines = false;
    let top_commas = self.pairs[pair_index].top_commas.clone();
    let ends_with_comma = top_commas.last().is_some_and(|&comma| comma == close - 1);
    let element_count = if ends_with_comma {
      top_commas.len()
    } else {
      top_commas.len() + 1
    };
    let flat_drop_trailing = ends_with_comma
      && !(self.pairs[pair_index].category == super::tokens::PairCategory::TupleList
        && element_count == 1)
      && top_commas
        .iter()
        .all(|&comma| !self.toks[comma].has_comment());

    // Flat layout.
    let main_items = std::mem::replace(&mut self.items, PrintItems::new(self.arena));
    self.flat_pair = Some(pair_index);
    self.expand_pair = None;
    self.items.push_signal(Signal::PossibleNewLine);
    let flat_end = if flat_drop_trailing { close - 1 } else { close };
    self.emit_range(open + 1, flat_end);
    // The closer's inline space (record style) belongs to the flat
    // layout; the expanded layout breaks before the closer instead.
    if super::spacing::needs_space(&self.toks[close - 1], &self.toks[close]) {
      self.write_space();
    }
    self.items.push_signal(Signal::PossibleNewLine);
    // Both layouts end at the opener's indent level so the item
    // stream after the region is the same either way.
    self.adjust_indent(opener_level);
    let flat_items = std::mem::replace(&mut self.items, PrintItems::new(self.arena));
    let after_flat = self.snapshot();

    // Expanded layout.
    self.restore(after_opener);
    self.flat_pair = None;
    self.expand_pair = Some(pair_index);
    self.emit_range(open + 1, close);
    let insert_comma = !ends_with_comma && !self.toks[close - 1].trailing_line_comment;
    if insert_comma {
      self.write_text(",");
    }
    self.newline(opener_level, false);
    let expanded_items = std::mem::replace(&mut self.items, main_items);

    // Continue building after the region with the flat layout's state.
    self.restore(after_flat);
    self.flat_pair = saved_flat;
    self.expand_pair = saved_expand;
    self.counting_newlines = saved_counting;

    let region = InfoRegion::new(self.arena);
    let start_ln = LineNumber::new("sumuCallStart");
    let end_ln = LineNumber::new("sumuCallEnd");
    region.add(end_ln);
    let mut condition = Condition::new("sumuCallArgs", ConditionProperties {
      condition: condition_resolvers::is_multiple_lines(start_ln, end_ln),
      true_path: Some(expanded_items),
      false_path: Some(flat_items),
    });
    let reevaluation = condition.create_reevaluation();
    condition.set_unknown_same_as_false();
    self.items.push_info(start_ln);
    self.items.extend(region.gen_start(self.arena));
    self.items.push_condition(condition);
    self.items.push_info(end_ln);
    self.items.extend(region.gen_end(self.arena));
    self.items.push_reevaluation(reevaluation);

    self.emit_token(close);
    close + 1
  }

  /// Emits a measured pair (parameter lists and the other comma-list
  /// families migrated one by one): the interior is replayed flat
  /// into scratch items, and the flat layout is kept only when the
  /// replay inserted no hard newline and its actual end column
  /// (including the closer) fits the width. The decision never looks
  /// past the closer, so a long following body cannot pull the pair
  /// open — the failure that rules out the printer region here.
  /// Exactly as for width-decided pairs, the flat layout drops a
  /// comment-free trailing comma and the expanded layout inserts one.
  /// Returns the index after the closer.
  pub fn emit_measured_pair(&mut self, pair_index: usize) -> usize {
    let (open, close) = {
      let pair = &self.pairs[pair_index];
      (pair.open, pair.close)
    };
    self.emit_token(open);
    let opener_level = self
      .stack
      .iter()
      .find(|&&(stack_pair, _)| stack_pair == pair_index)
      .map_or(self.cur_line_level, |&(_, level)| level);
    let after_opener = self.snapshot();
    let saved_flat = self.flat_pair;
    let saved_expand = self.expand_pair;
    let saved_counting = self.counting_newlines;
    let top_commas = self.pairs[pair_index].top_commas.clone();
    let ends_with_comma = top_commas.last().is_some_and(|&comma| comma == close - 1);
    let element_count = if ends_with_comma {
      top_commas.len()
    } else {
      top_commas.len() + 1
    };
    let flat_drop_trailing = matches!(
      self.pairs[pair_index].category,
      super::tokens::PairCategory::CommaList | super::tokens::PairCategory::TupleList
    ) && ends_with_comma
      && !(self.pairs[pair_index].category == super::tokens::PairCategory::TupleList
        && element_count == 1)
      && top_commas
        .iter()
        .all(|&comma| !self.toks[comma].has_comment());

    // Trial flat replay (plain spaces, no possible-newline marks).
    let main_items = std::mem::replace(&mut self.items, PrintItems::new(self.arena));
    self.flat_pair = None;
    self.expand_pair = None;
    self.counting_newlines = true;
    let newlines_before = self.newline_count;
    let flat_end = if flat_drop_trailing { close - 1 } else { close };
    self.emit_range(open + 1, flat_end);
    if super::spacing::needs_space(&self.toks[close - 1], &self.toks[close]) {
      self.write_space();
    }
    self.adjust_indent(opener_level);
    // `col` counts emitted chars; the closer itself takes one more.
    let fits = self.newline_count == newlines_before && self.col < MAX_WIDTH;
    let trial_items = std::mem::replace(&mut self.items, main_items);

    // Expanded layout. Block/arms/op-list pairs expand through the
    // explicit layout:
    // the pair is briefly marked multiline (and, for arms, its
    // commas dropped) so the ordinary break decisions produce the
    // expanded form, then restored after the closer. Comma lists
    // expand through `expand_pair` as width-decided pairs do.
    let mut restore_multiline: Option<(bool, Vec<usize>)> = None;
    if fits {
      self.items.extend(trial_items);
    } else {
      self.restore(after_opener);
      self.flat_pair = None;
      self.expand_pair = None;
      // Newlines here still count for an enclosing measured trial.
      self.counting_newlines = true;
      match self.pairs[pair_index].category {
        super::tokens::PairCategory::CommaList | super::tokens::PairCategory::TupleList => {
          self.expand_pair = Some(pair_index);
          self.emit_range(open + 1, close);
          let insert_comma = !ends_with_comma && !self.toks[close - 1].trailing_line_comment;
          if insert_comma {
            self.write_text(",");
          }
          self.newline(opener_level, false);
        },
        super::tokens::PairCategory::Block
        | super::tokens::PairCategory::Arms
        | super::tokens::PairCategory::OpList => {
          let saved_drops = std::mem::take(&mut self.pairs[pair_index].drop_commas);
          let saved_multiline = self.pairs[pair_index].multiline;
          self.pairs[pair_index].multiline = true;
          if self.pairs[pair_index].category == super::tokens::PairCategory::Arms {
            // Delta-update the cached union: uncount the pair's
            // saved drops, count its expansion drops (restored
            // symmetrically after the closer).
            for &comma in &saved_drops {
              self.remove_drop(comma);
            }
            self.pairs[pair_index].drop_commas.clone_from(&top_commas);
            for &comma in &top_commas {
              self.add_drop(comma);
            }
          }
          restore_multiline = Some((saved_multiline, saved_drops));
          self.emit_range(open + 1, close);
        },
        super::tokens::PairCategory::Single => {},
      }
    }
    self.flat_pair = saved_flat;
    self.expand_pair = saved_expand;
    self.counting_newlines = saved_counting;

    self.emit_token(close);
    if let Some((saved_multiline, saved_drops)) = restore_multiline {
      self.pairs[pair_index].multiline = saved_multiline;
      // Undo the expansion delta above, count for count.
      if self.pairs[pair_index].category == super::tokens::PairCategory::Arms {
        let expanded_drops = std::mem::take(&mut self.pairs[pair_index].drop_commas);
        for &comma in &expanded_drops {
          self.remove_drop(comma);
        }
        for &comma in &saved_drops {
          self.add_drop(comma);
        }
      }
      self.pairs[pair_index].drop_commas = saved_drops;
    }
    close + 1
  }

  /// Indent level for a comment salvaged from a dropped comma: one
  /// below the enclosing multiline pair's opener (the arm/element
  /// level), else a continuation level.
  pub fn dropped_comment_level(&self) -> usize {
    if let Some(&(pair_index, level)) = self.stack.last()
      && self.pairs[pair_index].multiline
    {
      level + 1
    } else {
      self.continuation_level()
    }
  }

  pub fn emit_dropped_comma_comment(&mut self, comment: &Comment) {
    if comment.line || self.force_break {
      if self.line_pending_indent.is_none() && self.any_output && !self.at_line_start {
        let level = self.dropped_comment_level();
        self.newline(level, comment.newlines_before >= 2);
      } else if self.line_pending_indent.is_none() && self.any_output && self.at_line_start {
        let level = self.dropped_comment_level();
        self.set_pending_indent(level);
      }
    } else {
      self.write_space_if_needed();
    }
    self.write_text(&comment.text);
    if comment.line {
      self.force_break = true;
    }
  }

  /// Counts one more pair dropping `comma` (expansion delta).
  pub fn add_drop(&mut self, comma: usize) {
    *self.drop_counts.entry(comma).or_insert(0) += 1;
  }

  /// Counts one fewer pair dropping `comma`, pruning the entry at
  /// zero so presence in `drop_counts` stays the union test.
  pub fn remove_drop(&mut self, comma: usize) {
    if let Some(count) = self.drop_counts.get_mut(&comma) {
      *count -= 1;
      if *count == 0 {
        self.drop_counts.remove(&comma);
      }
    }
  }

  pub fn write_text(&mut self, text: &str) {
    self.write_indent_if_pending();
    if text.contains('\n') || text.contains('\t') {
      // Raw multi-line text (string contents, block comments): the
      // first line keeps the current indentation; continuation lines
      // are emitted verbatim with indent ignored, tabs as signals.
      let mut ignoring = false;
      for (line_index, line) in text.split('\n').enumerate() {
        if line_index > 0 {
          if !ignoring {
            self.items.push_signal(Signal::StartIgnoringIndent);
            ignoring = true;
          }
          self.items.push_signal(Signal::NewLine);
        }
        for (part_index, part) in line.split('\t').enumerate() {
          if part_index > 0 {
            self.items.push_signal(Signal::Tab);
          }
          if !part.is_empty() {
            self.items.push_str(part);
          }
        }
      }
      if ignoring {
        self.items.push_signal(Signal::FinishIgnoringIndent);
      }
    } else if !text.is_empty() {
      self.items.push_str(text);
    }
    self.any_output = true;
    self.last_ends_space = text.ends_with(' ');
    self.last_ends_newline = text.ends_with('\n');
    self.col += text.chars().count();
    if text.contains('\n') {
      self.col = text
        .rsplit('\n')
        .next()
        .map_or(0, |last| last.chars().count());
    }
    self.at_line_start = false;
  }

  pub fn write_space(&mut self) {
    self.items.push_space();
    self.any_output = true;
    self.last_ends_space = true;
    self.last_ends_newline = false;
    self.col += 1;
  }

  pub const fn write_indent_if_pending(&mut self) {
    // Indent is applied when the newline is emitted; pending is only
    // a logical marker for the break decisions that follow.
    self.line_pending_indent = None;
  }

  pub fn write_space_if_needed(&mut self) {
    if !self.at_line_start && self.any_output && !self.last_ends_space && !self.last_ends_newline {
      self.write_space();
    }
  }

  pub fn newline(&mut self, level: usize, blank: bool) {
    if self.counting_newlines {
      self.newline_count += 1;
    }
    self.adjust_indent(level);
    self.items.push_signal(Signal::NewLine);
    if blank {
      self.items.push_signal(Signal::NewLine);
    }
    self.col = 0;
    self.line_pending_indent = Some(level);
    self.cur_line_level = level;
    self.at_line_start = true;
    self.last_ends_newline = true;
    self.last_ends_space = false;
    self.any_output = true;
  }

  pub const fn continuation_level(&self) -> usize {
    self.stmt_level + 1
  }

  pub fn segment_len(&self, from: usize) -> usize {
    // operator/comma/closer at the same bracket depth.
    let depth = self.toks[from].depth_before;
    let mut end = from + 1;
    while end < self.toks.len() {
      let tok = &self.toks[end];
      if tok.depth_before < depth {
        break;
      }
      if tok.depth_before == depth
        && (matches!(
          tok.kind,
          TogiSyntaxKind::DOT
            | TogiSyntaxKind::PIPE_GT
            | TogiSyntaxKind::RANGLE2
            | TogiSyntaxKind::R_PAREN
            | TogiSyntaxKind::R_BRACK
            | TogiSyntaxKind::R_CURLY
        ) || tok.is_binary_op
          || tok.structural)
      {
        break;
      }
      end += 1;
    }
    flat_len(&self.toks, from, end)
  }
}
