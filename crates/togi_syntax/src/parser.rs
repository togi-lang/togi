//! The `biome_parser` parser for togi: parser state plus the token source.

use biome_parser::{
  ParserContext,
  diagnostic::ParseDiagnostic,
  event::Event,
  prelude::*,
  token_source::Trivia,
};
use biome_rowan::TextRange;

use crate::{
  FileKind,
  TogiSyntaxKind,
  diagnostics::Fix,
  lexer::LexContext,
  token_source::TogiTokenSource,
};

/// Maximum recursive-descent nesting the parser enters (expressions,
/// types, patterns) before bailing with a diagnostic. The tree sink's own
/// 3072-node cap runs only after recursive descent finishes, so without a
/// parser-side cap a deeply nested file overflows the stack first. 2048
/// keeps ordinary nesting (and 2000 nested parentheses) working while
/// bounding stack use well below the overflow point.
pub const MAX_NESTING_DEPTH: usize = 2048;

pub struct TogiParser<'source> {
  context: ParserContext<TogiSyntaxKind>,
  source: TogiTokenSource<'source>,
  file_kind: FileKind,
  /// Whether a line break ends the current statement (ADR-0008): yes in blocks
  /// and at the top level, no inside `()`, `[]` and record braces.
  newlines_significant: Vec<bool>,
  /// How many `<...>` type arguments enclose the current position, so an
  /// expression there (a refinement predicate) can tell a closing `>` from a
  /// `>` operator.
  type_argument_depth: usize,
  /// Stack of whether a type there is a pipe-closure parameter annotation
  /// (`|x: Int| …`): inside one, a `|` closes the parameter list rather than
  /// starting the next member of a union type.
  pipe_parameters: Vec<bool>,
  /// How many `unsafe { … }` blocks enclose the current position, so an
  /// `as` cast there parses instead of getting the habit diagnostic
  /// (ADR-0004).
  unsafe_depth: usize,
  /// How many call-argument lists enclose the current position, so an
  /// `as` cast there parses (as a cast expression) instead of getting
  /// the habit diagnostic: whether the callee is an extern (JS) call
  /// is only known at type inference, which gates the cast there
  /// (ADR-0004).
  call_argument_depth: usize,
  /// Stack of whether a bare struct literal is banned at the current
  /// position: header expressions of `if`/`while`/`for`/`match`/`handle`
  /// (ADR-0008), reset inside brackets where the `{` cannot clash with
  /// the body block that follows.
  struct_literals_banned: Vec<bool>,
  /// How many delimited-list elements enclose the current position, so
  /// an effect row there (`fn(T) -> U with e, value: T`) treats a
  /// following comma as the list separator, not the effect-comma
  /// habit (ADR-0007).
  delimited_depth: usize,
  /// Machine-applicable fixes for diagnostics, keyed by the diagnostic's span:
  /// `biome_parser` diagnostics carry hints but no edits, so fixes travel
  /// alongside and [`crate::SyntaxDiagnostic`] picks them up by span.
  fixes: Vec<(TextRange, Fix)>,
  /// Per statement-list stack: whether the previous statement in the
  /// innermost list was a pure expression statement (its value
  /// discarded, and nothing at its top level that may do something). A final
  /// statement starting with a unary operator after one is the
  /// leading-operator habit even at the end of the block (ADR-0008).
  statement_was_expression: Vec<bool>,
  /// Whether the expression statement most recently parsed was pure
  /// (set by `parse_expression_or_assignment_statement`, read by the
  /// statement-list elements when recording the previous statement).
  current_statement_pure_expression: bool,
  /// Current recursive-descent nesting depth (see [`MAX_NESTING_DEPTH`]):
  /// entered by `parse_binary`, the `parse_unary` self-recursion,
  /// `parse_type` and `parse_pattern`, the entries every other recursive
  /// descent (parentheses, arrays, records, calls, type arguments, tuple
  /// types, patterns) passes through.
  nesting_depth: usize,
  /// Whether the nesting-depth diagnostic has been reported already, so a
  /// long unwind reports it once.
  nesting_exceeded_reported: bool,
}

impl<'source> TogiParser<'source> {
  pub fn new(source: &'source str, file_kind: FileKind) -> Self {
    Self {
      context: ParserContext::default(),
      source: TogiTokenSource::new(source),
      file_kind,
      newlines_significant: vec![true],
      type_argument_depth: 0,
      pipe_parameters: vec![false],
      struct_literals_banned: vec![false],
      unsafe_depth: 0,
      call_argument_depth: 0,
      delimited_depth: 0,
      fixes: Vec::new(),
      statement_was_expression: vec![false],
      current_statement_pure_expression: false,
      nesting_depth: 0,
      nesting_exceeded_reported: false,
    }
  }

  /// Enters a statement list (a block or the module): the new list has
  /// no previous statement.
  pub fn enter_statement_list(&mut self) {
    self.statement_was_expression.push(false);
  }

  /// Leaves the innermost statement list.
  pub fn exit_statement_list(&mut self) {
    self.statement_was_expression.pop();
  }

  /// Whether the previous statement in the innermost statement list was
  /// a pure expression statement.
  pub fn follows_expression_statement(&self) -> bool {
    self
      .statement_was_expression
      .last()
      .copied()
      .unwrap_or(false)
  }

  /// Records whether the just-parsed element of the innermost statement
  /// list was a pure expression statement.
  pub fn note_statement_element(&mut self, was_pure_expression: bool) {
    if let Some(top) = self.statement_was_expression.last_mut() {
      *top = was_pure_expression;
    }
  }

  /// Records whether the expression statement just parsed is pure: a
  /// value such as `a * 2`, with nothing at its top level that may do
  /// something.
  pub const fn note_current_statement_pure(&mut self, pure: bool) {
    self.current_statement_pure_expression = pure;
  }

  /// Whether the expression statement most recently parsed was pure.
  pub const fn current_statement_pure(&self) -> bool {
    self.current_statement_pure_expression
  }

  /// Whether a line break currently ends a statement.
  pub fn newlines_significant(&self) -> bool {
    self.newlines_significant.last().copied().unwrap_or(true)
  }

  /// Runs `parse` with line breaks significant or not, restoring the previous
  /// setting afterwards.
  pub fn with_newlines<T>(&mut self, significant: bool, parse: impl FnOnce(&mut Self) -> T) -> T {
    self.newlines_significant.push(significant);
    let result = parse(self);
    self.newlines_significant.pop();
    result
  }

  /// Whether the current position is inside `<...>` type arguments.
  pub const fn in_type_arguments(&self) -> bool {
    self.type_argument_depth > 0
  }

  /// Whether a type here is a pipe-closure parameter annotation.
  pub fn in_pipe_parameters(&self) -> bool {
    self.pipe_parameters.last().copied().unwrap_or(false)
  }

  /// Runs `parse` with the pipe-parameter setting replaced, restoring the
  /// previous setting afterwards.
  pub fn with_pipe_parameters<T>(&mut self, value: bool, parse: impl FnOnce(&mut Self) -> T) -> T {
    self.pipe_parameters.push(value);
    let result = parse(self);
    self.pipe_parameters.pop();
    result
  }

  /// Runs `parse` with the type-argument depth raised by one.
  pub fn with_type_arguments<T>(&mut self, parse: impl FnOnce(&mut Self) -> T) -> T {
    self.type_argument_depth += 1;
    let result = parse(self);
    self.type_argument_depth -= 1;
    result
  }

  /// Whether the current position is inside an `unsafe { … }` block.
  pub const fn in_unsafe(&self) -> bool {
    self.unsafe_depth > 0
  }

  /// Runs `parse` with the unsafe depth raised by one.
  pub fn with_unsafe<T>(&mut self, parse: impl FnOnce(&mut Self) -> T) -> T {
    self.unsafe_depth += 1;
    let result = parse(self);
    self.unsafe_depth -= 1;
    result
  }

  /// Whether the current position is inside call arguments.
  pub const fn in_call_arguments(&self) -> bool {
    self.call_argument_depth > 0
  }

  /// Runs `parse` with the call-argument depth raised by one.
  pub fn with_call_arguments<T>(&mut self, parse: impl FnOnce(&mut Self) -> T) -> T {
    self.call_argument_depth += 1;
    let result = parse(self);
    self.call_argument_depth -= 1;
    result
  }

  /// Whether a bare struct literal is banned at the current position
  /// (an `if`/`while`/`for`/`match`/`handle` header expression).
  pub fn struct_literal_banned(&self) -> bool {
    self.struct_literals_banned.last().copied().unwrap_or(false)
  }

  /// Runs `parse` with bare struct literals banned or allowed,
  /// restoring the previous setting afterwards.
  pub fn with_struct_literals_banned<T>(
    &mut self,
    banned: bool,
    parse: impl FnOnce(&mut Self) -> T,
  ) -> T {
    self.struct_literals_banned.push(banned);
    let result = parse(self);
    self.struct_literals_banned.pop();
    result
  }

  /// Whether the current position is inside a delimited-list element.
  pub const fn in_delimited_list(&self) -> bool {
    self.delimited_depth > 0
  }

  /// Runs `parse` with the delimited-list depth raised by one.
  pub fn with_delimited_element<T>(&mut self, parse: impl FnOnce(&mut Self) -> T) -> T {
    self.delimited_depth += 1;
    let result = parse(self);
    self.delimited_depth -= 1;
    result
  }

  /// Enters one level of recursive descent. Returns `false` (reporting the
  /// nesting diagnostic once) when [`MAX_NESTING_DEPTH`] is already reached:
  /// the caller must bail instead of descending (see
  /// [`TogiParser::bogus_to_eof`]), and must not call
  /// [`TogiParser::exit_nesting`] for the failed entry.
  pub fn enter_nesting(&mut self) -> bool {
    if self.nesting_depth >= MAX_NESTING_DEPTH {
      if !self.nesting_exceeded_reported {
        self.nesting_exceeded_reported = true;
        self.error(self.err_builder(
          format!("Syntax nesting exceeds maximum depth of {MAX_NESTING_DEPTH}."),
          self.cur_range(),
        ));
      }
      return false;
    }
    self.nesting_depth += 1;
    true
  }

  /// Leaves one level entered by [`TogiParser::enter_nesting`].
  pub const fn exit_nesting(&mut self) {
    self.nesting_depth -= 1;
  }

  /// Bails out of excess nesting: swallows the rest of the input into one
  /// bogus node, so the callers unwinding above find EOF (their expected
  /// closers become diagnostics) instead of re-descending into the same
  /// nested run. The input was already rejected by the nesting diagnostic.
  pub fn bogus_to_eof(&mut self, kind: TogiSyntaxKind) -> CompletedMarker {
    let m = self.start();
    while !self.at(TogiSyntaxKind::EOF) {
      self.bump_any();
    }
    m.complete(self, kind)
  }

  /// Attaches a machine-applicable fix to the diagnostic at `diagnostic`.
  pub fn add_fix(&mut self, diagnostic: TextRange, fix: Fix) {
    self.fixes.push((diagnostic, fix));
  }

  /// How many parser diagnostics exist now, for rewinding to this point with
  /// [`TogiParser::truncate_diagnostics`] (a failed interpolation replaces
  /// the errors inside it with one diagnostic at its `{`).
  pub fn diagnostics_len(&self) -> usize {
    self.context.diagnostics().len()
  }

  /// Drops parser diagnostics and fixes added after the given lengths, both
  /// taken from [`TogiParser::diagnostics_len`] and [`TogiParser::fixes_len`].
  pub fn truncate_diagnostics(&mut self, diagnostics_len: usize, fixes_len: usize) {
    self.context_mut().truncate_diagnostics(diagnostics_len);
    self.fixes.truncate(fixes_len);
  }

  /// How many fixes exist now (see [`TogiParser::truncate_diagnostics`]).
  pub const fn fixes_len(&self) -> usize {
    self.fixes.len()
  }

  /// Whether JSX is allowed (`.tgx` only).
  pub const fn file_kind(&self) -> FileKind {
    self.file_kind
  }

  /// The kind of the `n`th non-trivia token from the current one.
  pub fn lookahead(&mut self, n: usize) -> TogiSyntaxKind {
    self.source.nth(n)
  }

  /// The kind of the `n`th non-trivia token from the current one, with
  /// whether a line break precedes it (see
  /// [`crate::token_source::TogiTokenSource::nth_with_line_break`]).
  pub fn lookahead_with_line_break(&mut self, n: usize) -> (TogiSyntaxKind, bool) {
    self.source.nth_with_line_break(n)
  }

  /// Re-lexes the current token as a dashed JSX name (`data-id`).
  pub fn re_lex_jsx_ident(&mut self) -> TogiSyntaxKind {
    self.source.re_lex_jsx_ident()
  }

  /// Splits a float current token at `.` for a chained tuple index
  /// (`nested.0.1` is `(nested.0).1`, not the literal `0.1`).
  pub fn split_number_for_member(&mut self) -> bool {
    self.source.split_number_for_member()
  }

  /// Re-lexes the current token in a new lexing context (JSX child text over
  /// a regularly-lexed word, during opening-tag recovery).
  pub fn re_lex_in_context(&mut self, context: LexContext) -> TogiSyntaxKind {
    self.source.re_lex_in_context(context)
  }

  /// Re-lexes the current `/` token as one regular-expression token (the
  /// operand-position habit in `grammar::expression`), returning its range.
  /// `None` when no closing `/` ends the token on the same line.
  pub fn re_lex_regex(&mut self) -> Option<TextRange> {
    self.source.re_lex_regex()
  }

  // (Cascade suppression happens after the tree is built, in
  // `crate::parse`.)
  pub fn finish(self) -> Finished {
    let (trivia, lexer_diagnostics) = self.source.finish();
    let (events, parse_diagnostics) = self.context.finish();
    Finished {
      events,
      diagnostics: merge_diagnostics(lexer_diagnostics, parse_diagnostics),
      trivia,
      fixes: self.fixes,
    }
  }
}

/// Merges lexer and parser diagnostics in source order. At the same start
/// the parser diagnostic wins (it is the more specific habit message; the
/// lexer one is the raw unexpected-character report it replaces), keeping
/// one diagnostic per mistake.
fn merge_diagnostics(
  lexer: Vec<ParseDiagnostic>,
  parse: Vec<ParseDiagnostic>,
) -> Vec<ParseDiagnostic> {
  let parse_starts: std::collections::BTreeSet<u32> = parse
    .iter()
    .filter_map(ParseDiagnostic::span)
    .map(|span| u32::from(span.start()))
    .collect();
  let mut merged: Vec<ParseDiagnostic> = lexer
    .into_iter()
    .filter(|d| {
      d.span()
        .is_none_or(|span| !parse_starts.contains(&u32::from(span.start())))
    })
    .collect();
  merged.extend(parse);
  merged.sort_by_key(|d| d.span().map_or(u32::MAX, |s| u32::from(s.start())));
  merged
}

/// What a finished parse hands to the tree sink.
pub struct Finished {
  pub events: Vec<Event<TogiSyntaxKind>>,
  pub diagnostics: Vec<ParseDiagnostic>,
  pub trivia: Vec<Trivia>,
  pub fixes: Vec<(TextRange, Fix)>,
}

impl<'source> Parser for TogiParser<'source> {
  type Kind = TogiSyntaxKind;
  type Source = TogiTokenSource<'source>;

  fn context(&self) -> &ParserContext<Self::Kind> {
    &self.context
  }

  fn context_mut(&mut self) -> &mut ParserContext<Self::Kind> {
    &mut self.context
  }

  fn source(&self) -> &Self::Source {
    &self.source
  }

  fn source_mut(&mut self) -> &mut Self::Source {
    &mut self.source
  }
}
