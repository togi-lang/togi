//! Formatter for `.tg` / `.tgx` sources (sumu).
//!
//! The formatter works on the lossless CST from `togi_syntax`: every
//! significant token of the source is re-emitted verbatim (including string
//! contents, escapes and comments) while inter-token whitespace is
//! regenerated in the canonical style of ADR-0037 — 2-space indentation,
//! no semicolons, uniform trailing commas on multiline lists, `} else {`
//! on one line, newline-separated `match`/`handle` arms when multiline,
//! and operator-led continuation lines for chains and pipelines. The
//! target line width is [`MAX_WIDTH`] columns. Input with parse errors
//! is refused rather than formatted.

use std::fmt;

/// Which dialect a source file is written in (re-exported from
/// `togi_syntax` for formatter callers).
pub use togi_syntax::FileKind;

/// The maximum line width (in columns) the formatter aims for (ADR-0037).
pub const MAX_WIDTH: usize = 100;

/// The indentation unit, in spaces.
pub const INDENT: usize = 2;

/// A formatting failure: the input did not parse, or the formatted output
/// would not round-trip to the same tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatError {
  /// Human-readable error messages (parser diagnostics or an internal
  /// round-trip failure note).
  pub messages: Vec<String>,
}

impl FormatError {
  const fn new(messages: Vec<String>) -> Self {
    Self { messages }
  }
}

impl fmt::Display for FormatError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if self.messages.len() == 1 {
      write!(f, "{}", self.messages[0])
    } else {
      write!(f, "{} formatting errors", self.messages.len())
    }
  }
}

impl std::error::Error for FormatError {}

/// Formats `source` (a `.tg` or `.tgx` file) in the canonical style.
///
/// String literals, escapes and comments are preserved verbatim. An
/// intentional blank line is preserved (runs of blank lines collapse to
/// one). The output always parses to the same token sequence as the input
/// (modulo commas in `match`/`handle` arm lists and trailing commas) and
/// the same comment texts in the same order — comments attached to a
/// dropped comma are re-emitted at the nearest valid position.
///
/// # Errors
///
/// Returns [`FormatError`] when `source` has parse errors, or when the
/// formatted output would not round-trip (never silently corrupt).
pub fn format_source(source: &str, kind: FileKind) -> Result<String, FormatError> {
  let parsed = togi_syntax::parse(source, kind);
  if parsed.has_errors() {
    return Err(FormatError::new(
      parsed
        .diagnostics()
        .iter()
        // Prefix the 1-indexed `<line>:<col>` of the span start so
        // callers printing bare messages (`sumu fmt --stdin`, file
        // mode) still locate the error.
        .map(|diagnostic| {
          diagnostic.range().map_or_else(
            || diagnostic.message().to_owned(),
            |range| {
              let offset = usize::from(range.start()).min(source.len());
              let (line, col) = line_col(source, offset);
              format!("{line}:{col}: {}", diagnostic.message())
            },
          )
        })
        .collect(),
    ));
  }
  let arena = dprint_core::formatting::Arena::new();
  let formatted = Formatter::new(&parsed.syntax(), source.len(), &arena).run();
  // Round-trip guard: the output must re-parse cleanly to the same
  // tokens. Commas may legitimately be added/removed (trailing-comma and
  // arm-comma rules), so `significant_texts` ignores them — but comment
  // texts may not differ at all: a lost comment is refused, never
  // silently dropped.
  let reparsed = togi_syntax::parse(&formatted, kind);
  if reparsed.has_errors()
    || significant_texts(&reparsed.syntax()) != significant_texts(&parsed.syntax())
    || comment_texts(&reparsed.syntax()) != comment_texts(&parsed.syntax())
  {
    return Err(FormatError::new(vec![
      "internal error: formatted output does not round-trip".to_owned(),
    ]));
  }
  Ok(formatted)
}

/// The 1-indexed `(line, column)` of `offset` in `source`; the
/// column counts characters since the last `\n`.
fn line_col(source: &str, offset: usize) -> (usize, usize) {
  let clamped = source.floor_char_boundary(offset.min(source.len()));
  let before = &source[.. clamped];
  let line = before.matches('\n').count() + 1;
  let col = before
    .rsplit('\n')
    .next()
    .map_or(1, |tail| tail.chars().count() + 1);
  (line, col)
}

/// Crate name.
pub const NAME: &str = "sumu_fmt";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}

/// Returns the name of the `togi_syntax` dependency.
#[must_use]
pub const fn togi_syntax_name() -> &'static str {
  togi_syntax::name()
}

/// Returns the name of the `togi_db` dependency.
#[must_use]
pub const fn togi_db_name() -> &'static str {
  togi_db::name()
}

mod break_;
mod emit;
mod formatter;
mod kinds;
mod pairs;
mod spacing;
mod tokens;

use formatter::Formatter;
use tokens::{comment_texts, significant_texts};

#[cfg(test)]
mod tests;
