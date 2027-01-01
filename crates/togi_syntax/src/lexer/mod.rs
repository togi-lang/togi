//! Turns source text into tokens, trivia included, with `logos` (ADR-0026).
//!
//! Every byte of the input ends up in exactly one token, so the parser can build
//! a lossless tree. Bytes that start no token become `ERROR_TOKEN`s with a
//! diagnostic; the lexer never fails.
//!
//! The token source drives this lexer one token at a time (not the whole file
//! up front), because JSX needs different token shapes than regular code:
//! text runs in element children and `"…"` attribute strings. The parser says
//! which shape the next token should have with a [`LexContext`], in the style
//! of Biome's lexer contexts. Regular code always uses [`LexContext::Regular`],
//! so `.tg` lexing is exactly what it was before JSX existed; the old
//! whole-file tokenize is kept as a wrapper over the step-by-step lexer.

mod jsx;
mod scan;
mod strings;
mod tokens;

use biome_parser::diagnostic::ParseDiagnostic;
use biome_rowan::TextRange;
use logos::Logos;

use self::{
  strings::{Interpolation, Strings},
  tokens::{RawToken, kind_of, text_range},
};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::TogiSyntaxKind::{self, *};

/// A token: its kind and where it is in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
  /// The kind of the token.
  pub kind: TogiSyntaxKind,
  /// The byte range of the token in the source.
  pub range: TextRange,
}

/// How the next token should be scanned. The parser picks the context when it
/// bumps a token that is followed by specially-shaped content (`>` of an
/// opening tag, `=` before an attribute value, `}` closing a `{expr}` child).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LexContext {
  /// Ordinary togi code.
  #[default]
  Regular,
  /// JSX element children: a text run up to `<` or `{`, or those single
  /// characters themselves.
  JsxChild,
  /// Right after an attribute `=`: a `"…"` JSX string, or ordinary lexing for
  /// `'…'` strings, `{expr}` values and nested elements.
  JsxAttributeValue,
}

#[derive(Default)]
struct Extras {
  /// Byte offset of the lexed slice in the whole source.
  offset: usize,
  diagnostics: Vec<ParseDiagnostic>,
}

/// Where the lexer would resume from: the next token's start, the open
/// interpolations, and how many diagnostics existed. Lookahead and re-lexing
/// rewind to a checkpoint and scan again; diagnostics from the abandoned scan
/// are dropped.
#[derive(Debug, Clone)]
pub struct LexerCheckpoint {
  position: usize,
  bom_pending: bool,
  open: Vec<Interpolation>,
  diagnostics_len: usize,
}

/// Scans one token at a time from the source, in whichever context the token
/// source asks for.
pub struct Lexer<'source> {
  source: &'source str,
  strings: Strings,
  /// Byte offset where the next token starts.
  position: usize,
  bom_pending: bool,
  diagnostics: Vec<ParseDiagnostic>,
}

impl<'source> Lexer<'source> {
  pub fn new(source: &'source str) -> Self {
    Self {
      source,
      strings: Strings::default(),
      position: 0,
      bom_pending: source.starts_with('\u{FEFF}'),
      diagnostics: Vec::new(),
    }
  }

  /// Moves the next token's start (used after re-lexing a name wider).
  pub const fn set_position(&mut self, position: usize) {
    self.position = position;
  }

  pub fn checkpoint(&self) -> LexerCheckpoint {
    LexerCheckpoint {
      position: self.position,
      bom_pending: self.bom_pending,
      open: self.strings.open.clone(),
      diagnostics_len: self.diagnostics.len(),
    }
  }

  pub fn rewind(&mut self, checkpoint: LexerCheckpoint) {
    self.position = checkpoint.position;
    self.bom_pending = checkpoint.bom_pending;
    self.strings.open = checkpoint.open;
    self.diagnostics.truncate(checkpoint.diagnostics_len);
  }

  pub fn finish(self) -> Vec<ParseDiagnostic> {
    self.diagnostics
  }

  /// Scans the next token (trivia included) in `context`.
  pub fn next_token(&mut self, context: LexContext) -> Token {
    if self.bom_pending {
      self.bom_pending = false;
      self.position = 3;
      return Token {
        kind: UNICODE_BOM,
        range: text_range(0, 3),
      };
    }
    if self.position >= self.source.len() {
      self.strings.line_break(&mut self.diagnostics, true);
      return Token {
        kind: EOF,
        range: text_range(self.source.len(), self.source.len()),
      };
    }
    match context {
      LexContext::JsxChild => {
        let first = self.source[self.position ..]
          .chars()
          .next()
          .unwrap_or_default();
        if first != '<' && first != '{' {
          return self.jsx_text();
        }
      },
      LexContext::JsxAttributeValue =>
        if self.source[self.position ..].starts_with('"') {
          return self.jsx_string();
        },
      LexContext::Regular => {},
    }
    self.regular_token()
  }

  /// One ordinary togi token, as before JSX existed.
  fn regular_token(&mut self) -> Token {
    let position = self.position;
    let mut lex = RawToken::lexer_with_extras(&self.source[position ..], Extras {
      offset: position,
      diagnostics: Vec::new(),
    });
    let Some(raw) = lex.next() else {
      // `logos` yields nothing only on an empty slice; stay total and move on.
      let character = self.source[position ..].chars().next().unwrap_or_default();
      let end = position + character.len_utf8().max(1);
      // `@` gets no lexer diagnostic: the parser reports it as the
      // attribute habit (`#[test]`), which is the single intended message.
      if character != '@' {
        self.diagnostics.push(ParseDiagnostic::new(
          format!("unexpected character `{character}`"),
          text_range(position, end),
        ));
      }
      self.position = end;
      return Token {
        kind: ERROR_TOKEN,
        range: text_range(position, end),
      };
    };
    let start = position + lex.span().start;
    let after = position + lex.span().end;
    let (kind, end) = match raw {
      Ok(RawToken::Ident) => (
        TogiSyntaxKind::from_keyword(lex.slice()).unwrap_or(IDENT),
        after,
      ),
      Ok(RawToken::Quote) => self
        .strings
        .quote(self.source, start, after, &mut self.diagnostics),
      Ok(RawToken::Backtick) =>
        self
          .strings
          .backtick_quote(self.source, start, after, &mut self.diagnostics),
      Ok(RawToken::DoubleQuote) =>
        Strings::double_quoted(self.source, start, after, &mut self.diagnostics),
      Ok(RawToken::LCurly) => {
        self.strings.open_brace();
        (L_CURLY, after)
      },
      Ok(RawToken::RCurly) => self
        .strings
        .close_brace(self.source, after, &mut self.diagnostics),
      Ok(RawToken::Newline) => {
        self.strings.line_break(&mut self.diagnostics, false);
        (NEWLINE, after)
      },
      Ok(raw) => (kind_of(raw), after),
      Err(()) => {
        let character = lex.slice().chars().next().unwrap_or_default();
        if character != '@' {
          self.diagnostics.push(ParseDiagnostic::new(
            format!("unexpected character `{character}`"),
            text_range(start, after),
          ));
        }
        (ERROR_TOKEN, after)
      },
    };
    self.diagnostics.append(&mut lex.extras.diagnostics);
    // A zero-width token would stall every caller; widen it to one character.
    let end = if end > start {
      end
    } else {
      let character = self.source[start ..].chars().next().unwrap_or_default();
      start + character.len_utf8().max(1)
    };
    self.position = end;
    Token {
      kind,
      range: text_range(start, end),
    }
  }
}

/// Extends a JSX name end over dashed segments: from `end` (just past an
/// identifier or keyword), while `-` is directly followed by an identifier
/// segment, consume both. `data-id` is one name; a trailing `-` is not
/// consumed, so `<my->` still reports the stray `-`. Segments use the same
/// identifier rule as every other token.
pub fn dashed_name_end(source: &str, mut end: usize) -> usize {
  while let Some(rest) = source[end ..].strip_prefix('-') {
    let mut lex = RawToken::lexer(rest);
    match lex.next() {
      Some(Ok(RawToken::Ident)) if lex.span().end > lex.span().start => {
        end += 1 + lex.span().end;
      },
      _ => break,
    }
  }
  end
}

/// Lexes the whole source in regular mode. The last token is always an empty
/// `EOF`. The token source uses the step-by-step [`Lexer`] instead; this
/// wrapper remains for tests.
#[cfg(test)]
pub fn tokenize(source: &str) -> (Vec<Token>, Vec<ParseDiagnostic>) {
  let mut lexer = Lexer::new(source);
  let mut tokens = Vec::new();
  loop {
    let token = lexer.next_token(LexContext::Regular);
    let is_eof = token.kind == EOF;
    tokens.push(token);
    if is_eof {
      break;
    }
  }
  let mut diagnostics = lexer.finish();
  diagnostics.sort_by_key(|diagnostic| diagnostic.span().map(TextRange::start));
  (tokens, diagnostics)
}

#[cfg(test)]
mod tests;
