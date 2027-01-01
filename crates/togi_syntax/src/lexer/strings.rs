//! String state across tokens: open interpolations and their diagnostics.

use biome_parser::diagnostic::ParseDiagnostic;

use super::{
  scan::{ChunkEnd, scan_backtick_chunk, scan_double_quoted_chunk, scan_string_chunk},
  tokens::text_range,
};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::TogiSyntaxKind::{self, *};
/// An interpolation that is open: the `{`s nested in it and where its string
/// starts.
#[derive(Debug, Clone)]
pub(super) struct Interpolation {
  pub(super) depth: u32,
  pub(super) string_start: usize,
  /// A backtick template string (`${…}` interpolations) rather than a togi
  /// single-quoted string (`{…}` interpolations).
  pub(super) backtick: bool,
}

pub(super) fn unterminated_string(start: usize) -> ParseDiagnostic {
  ParseDiagnostic::new("unterminated string", text_range(start, start + 1))
    .with_hint("strings end on the line they start; add the closing `'`")
}

pub(super) fn unterminated_backtick(start: usize) -> ParseDiagnostic {
  ParseDiagnostic::new("unterminated template string", text_range(start, start + 1))
    .with_hint("add the closing backtick")
}

pub(super) fn unterminated_double_quoted(start: usize) -> ParseDiagnostic {
  ParseDiagnostic::new("unterminated string", text_range(start, start + 1))
    .with_hint("strings end on the line they start; add the closing `\"`")
}

/// String state across tokens: the interpolations that are open.
#[derive(Default)]
pub(super) struct Strings {
  pub(super) open: Vec<Interpolation>,
}

impl Strings {
  /// After an opening `'` at `start`: the token kind and where it ends.
  pub(super) fn quote(
    &mut self,
    source: &str,
    start: usize,
    after: usize,
    diagnostics: &mut Vec<ParseDiagnostic>,
  ) -> (TogiSyntaxKind, usize) {
    let (end, how) = scan_string_chunk(source, after, diagnostics);
    let kind = match how {
      ChunkEnd::Quote => TOGI_STRING_LITERAL,
      ChunkEnd::Brace => {
        self.open.push(Interpolation {
          depth: 0,
          string_start: start,
          backtick: false,
        });
        TOGI_STRING_HEAD
      },
      ChunkEnd::Unterminated => {
        diagnostics.push(unterminated_string(start));
        TOGI_STRING_LITERAL
      },
    };
    (kind, end)
  }

  /// After an opening backtick at `start`: like [`Strings::quote`], but for a
  /// JavaScript template string, whose interpolations open with `${`.
  pub(super) fn backtick_quote(
    &mut self,
    source: &str,
    start: usize,
    after: usize,
    diagnostics: &mut Vec<ParseDiagnostic>,
  ) -> (TogiSyntaxKind, usize) {
    let (end, how) = scan_backtick_chunk(source, after);
    let kind = match how {
      ChunkEnd::Quote => TOGI_STRING_LITERAL,
      ChunkEnd::Brace => {
        self.open.push(Interpolation {
          depth: 0,
          string_start: start,
          backtick: true,
        });
        TOGI_STRING_HEAD
      },
      ChunkEnd::Unterminated => {
        diagnostics.push(unterminated_backtick(start));
        TOGI_STRING_LITERAL
      },
    };
    (kind, end)
  }

  /// Scans a whole double-quoted string (no interpolation, so no state).
  pub(super) fn double_quoted(
    source: &str,
    start: usize,
    after: usize,
    diagnostics: &mut Vec<ParseDiagnostic>,
  ) -> (TogiSyntaxKind, usize) {
    let (end, how) = scan_double_quoted_chunk(source, after);
    if how == ChunkEnd::Unterminated {
      diagnostics.push(unterminated_double_quoted(start));
    }
    (TOGI_STRING_LITERAL, end)
  }

  pub(super) fn open_brace(&mut self) {
    if let Some(open) = self.open.last_mut() {
      open.depth += 1;
    }
  }

  /// After a `}`: either it closes an interpolation, and the string text up to
  /// the next `{` or the closing quote belongs to the token, or it is a plain
  /// brace.
  pub(super) fn close_brace(
    &mut self,
    source: &str,
    after: usize,
    diagnostics: &mut Vec<ParseDiagnostic>,
  ) -> (TogiSyntaxKind, usize) {
    let Some(open) = self.open.last_mut() else {
      return (R_CURLY, after);
    };
    if open.depth > 0 {
      open.depth -= 1;
      return (R_CURLY, after);
    }
    let string_start = open.string_start;
    let backtick = open.backtick;
    let (end, how) = if backtick {
      scan_backtick_chunk(source, after)
    } else {
      scan_string_chunk(source, after, diagnostics)
    };
    if how == ChunkEnd::Brace {
      return (TOGI_STRING_MIDDLE, end);
    }
    self.open.pop();
    if how == ChunkEnd::Unterminated {
      diagnostics.push(if backtick {
        unterminated_backtick(string_start)
      } else {
        unterminated_string(string_start)
      });
    }
    (TOGI_STRING_TAIL, end)
  }

  /// A single-line string, interpolations included, ends on the line it
  /// starts; a multi-line string's interpolations survive line breaks (its
  /// chunks hold them), but not the end of the file.
  pub(super) fn line_break(&mut self, diagnostics: &mut Vec<ParseDiagnostic>, at_eof: bool) {
    let mut kept = Vec::new();
    for open in std::mem::take(&mut self.open) {
      if open.backtick && !at_eof {
        kept.push(open);
        continue;
      }
      diagnostics.push(if open.backtick {
        unterminated_backtick(open.string_start)
      } else {
        unterminated_string(open.string_start)
      });
    }
    self.open = kept;
  }
}
