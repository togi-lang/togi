//! Lexer, parser, and lossless CST for `.tg` / `.tgx` sources.
//!
//! [`parse`] never fails and never panics: broken input produces bogus nodes and
//! diagnostics, and the tree always holds every byte of the input.
//!
//! The tree types live on `biome_rowan` and the parser on `biome_parser`
//! (ADR-0026). Syntax kinds, typed AST nodes and node factories are generated from
//! `togi.ungram`; see `togi_syntax_codegen`.

#[macro_use]
mod generated;
mod diagnostics;
mod doc_comments;
mod grammar;
mod language;
mod lexer;
mod parser;
mod token_source;

use biome_parser::{event::process, tree_sink::LosslessTreeSink};
pub use biome_rowan::{AstNode, SyntaxResult, TextRange, TextSize, TriviaPieceKind};

pub use crate::{
  diagnostics::{
    BRACE_INTERPOLATION_CODE,
    BRACE_INTERPOLATION_MESSAGE,
    EscapedSource,
    Fix,
    FixSafety,
    SyntaxDiagnostic,
    TextEdit,
    WindowedSource,
    error_code_url,
    escape_terminal_controls,
    help_text,
    install_terminal_hook,
    render_report,
    render_terminal_report,
    source_span,
  },
  generated::{node_factory as make, *},
  language::*,
};

/// Which dialect a source file is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
  /// `.tg`: `<` is always an operator or a generic bracket.
  Tg,
  /// `.tgx`: also accepts JSX.
  Tgx,
}

impl FileKind {
  /// The file kind for a path's extension, if it is a togi source.
  #[must_use]
  pub fn from_extension(extension: &str) -> Option<Self> {
    match extension {
      "tg" => Some(Self::Tg),
      "tgx" => Some(Self::Tgx),
      _ => None,
    }
  }
}

/// The result of parsing: a lossless tree and the problems found.
#[derive(Debug, Clone)]
pub struct Parse {
  root: TogiSyntaxNode,
  diagnostics: Vec<SyntaxDiagnostic>,
}

impl Parse {
  /// The root node of the lossless tree.
  #[must_use]
  pub fn syntax(&self) -> TogiSyntaxNode {
    self.root.clone()
  }

  /// The typed root of the tree.
  ///
  /// # Panics
  ///
  /// Never: the parser always produces a module root.
  #[must_use]
  pub fn tree(&self) -> TogiModule {
    TogiModule::unwrap_cast(self.root.clone())
  }

  /// Problems found while parsing, in source order.
  #[must_use]
  pub fn diagnostics(&self) -> &[SyntaxDiagnostic] {
    &self.diagnostics
  }

  /// Whether any problem was found.
  #[must_use]
  pub const fn has_errors(&self) -> bool {
    !self.diagnostics.is_empty()
  }
}

/// Parses `source` as the given kind of file.
#[must_use]
pub fn parse(source: &str, file_kind: FileKind) -> Parse {
  let mut parser = parser::TogiParser::new(source, file_kind);
  grammar::parse_module(&mut parser);
  let parser::Finished {
    events,
    diagnostics,
    trivia,
    fixes,
  } = parser.finish();
  let mut sink = LosslessTreeSink::<TogiLanguage, TogiSyntaxFactory>::new(source, &trivia);
  process(&mut sink, events, diagnostics);
  let (root, diagnostics) = sink.finish();
  let diagnostics = suppress_cascades(source, &root, diagnostics);
  // Fixes keyed by span (in parser order): a per-diagnostic linear scan
  // over every fix is quadratic on error-heavy files.
  let mut fixes_by_span: std::collections::BTreeMap<(u32, u32), std::collections::VecDeque<Fix>> =
    std::collections::BTreeMap::new();
  for (range, fix) in fixes {
    fixes_by_span
      .entry((u32::from(range.start()), u32::from(range.end())))
      .or_default()
      .push_back(fix);
  }
  let diagnostics = diagnostics
    .into_iter()
    .map(|diagnostic| {
      let diagnostic_fixes: Vec<Fix> = diagnostic
        .span()
        .and_then(|span| fixes_by_span.get_mut(&(u32::from(span.start()), u32::from(span.end()))))
        .and_then(std::collections::VecDeque::pop_front)
        .into_iter()
        .collect();
      SyntaxDiagnostic::new(diagnostic, diagnostic_fixes)
    })
    .collect();
  Parse { root, diagnostics }
}

/// Boundary node kinds for cascade suppression (ADR-0008, B8): a statement,
/// item, arm or clause. A generic parse error after an earlier diagnostic
/// in the same boundary on the same line is a cascade of recovery, not a
/// second mistake, and is dropped; the same error on the next line (or in
/// the next statement) is reported. Habit diagnostics always stand.
const CASCADE_BOUNDARIES: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::TOGI_LET_STATEMENT,
  TogiSyntaxKind::TOGI_RETURN_STATEMENT,
  TogiSyntaxKind::TOGI_FOR_STATEMENT,
  TogiSyntaxKind::TOGI_WHILE_STATEMENT,
  TogiSyntaxKind::TOGI_ASSIGNMENT_STATEMENT,
  TogiSyntaxKind::TOGI_EXPRESSION_STATEMENT,
  TogiSyntaxKind::TOGI_BREAK_STATEMENT,
  TogiSyntaxKind::TOGI_CONTINUE_STATEMENT,
  TogiSyntaxKind::TOGI_BOGUS_STATEMENT,
  TogiSyntaxKind::TOGI_FN_DECLARATION,
  TogiSyntaxKind::TOGI_STRUCT_DECLARATION,
  TogiSyntaxKind::TOGI_ENUM_DECLARATION,
  TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION,
  TogiSyntaxKind::TOGI_EFFECT_DECLARATION,
  TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION,
  TogiSyntaxKind::TOGI_IMPORT_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION,
  TogiSyntaxKind::TOGI_BOGUS_ITEM,
  TogiSyntaxKind::TOGI_MATCH_ARM,
  TogiSyntaxKind::TOGI_BOGUS_MATCH_ARM,
  TogiSyntaxKind::TOGI_OPERATION_CLAUSE,
  TogiSyntaxKind::TOGI_RETURN_CLAUSE,
  TogiSyntaxKind::TOGI_ENUM_VARIANT,
];

/// Drops generic cascade diagnostics (see [`CASCADE_BOUNDARIES`]). Habit
/// diagnostics (a message in `diagnostics::HABIT_CODES`) and the first
/// diagnostic of each (boundary, line) pair stand.
fn suppress_cascades(
  source: &str,
  root: &TogiSyntaxNode,
  diagnostics: Vec<biome_parser::diagnostic::ParseDiagnostic>,
) -> Vec<biome_parser::diagnostic::ParseDiagnostic> {
  use std::collections::BTreeSet;

  let boundaries: Vec<TextRange> = root
    .descendants()
    .filter(|node| CASCADE_BOUNDARIES.contains(&node.kind()))
    .map(|node| node.text_range_with_trivia())
    .collect();
  // Line starts for O(log n) line lookups (a rescan from offset 0 per
  // diagnostic is quadratic on error-heavy files).
  let mut line_starts: Vec<u32> = vec![0];
  for (index, byte) in source.bytes().enumerate() {
    if byte == b'\n' {
      line_starts.push(u32::try_from(index + 1).unwrap_or(u32::MAX));
    }
  }
  let line_of = |offset: u32| -> u32 {
    u32::try_from(
      line_starts
        .partition_point(|start| *start <= offset)
        .saturating_sub(1),
    )
    .unwrap_or(u32::MAX)
  };
  // The smallest boundary containing each diagnostic, by a stack sweep
  // in start order over the preorder boundary list (a linear scan over
  // every boundary per diagnostic is likewise quadratic): boundaries
  // are tree ranges, so the stack top at a diagnostic is its deepest
  // containing boundary.
  let mut groups: Vec<(u32, u32)> = vec![(u32::MAX, 0); diagnostics.len()];
  {
    let mut order: Vec<(TextSize, usize)> = diagnostics
      .iter()
      .enumerate()
      .filter_map(|(index, diagnostic)| diagnostic.span().map(|span| (span.start(), index)))
      .collect();
    order.sort_unstable();
    let mut stack: Vec<TextRange> = Vec::new();
    let mut next_boundary = 0_usize;
    for (start, index) in order {
      while next_boundary < boundaries.len() && boundaries[next_boundary].start() <= start {
        stack.push(boundaries[next_boundary]);
        next_boundary += 1;
      }
      while stack
        .last()
        .is_some_and(|boundary| boundary.end() < diagnostics[index].span().expect("spanned").end())
      {
        stack.pop();
      }
      if let Some(boundary) = stack.last() {
        let span = diagnostics[index].span().expect("spanned");
        if span.start() >= boundary.start() && span.end() <= boundary.end() {
          groups[index] = (u32::from(boundary.start()), u32::from(boundary.end()));
        }
      }
    }
  }
  let mut seen: BTreeSet<(u32, u32, u32)> = BTreeSet::new();
  let mut kept = Vec::new();
  for (index, diagnostic) in diagnostics.into_iter().enumerate() {
    let Some(range) = diagnostic.span() else {
      kept.push(diagnostic);
      continue;
    };
    let message = diagnostic.message.to_string();
    let is_habit = diagnostics::HABIT_CODES
      .iter()
      .any(|(prefix, _)| message.starts_with(prefix));
    let group = groups[index];
    let line = line_of(u32::from(range.start()));
    let key = (group.0, group.1, line);
    if !is_habit && seen.contains(&key) {
      continue;
    }
    seen.insert(key);
    kept.push(diagnostic);
  }
  kept
}

/// Crate name.
pub const NAME: &str = "togi_syntax";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}
