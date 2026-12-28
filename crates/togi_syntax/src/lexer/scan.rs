//! Scanning string and template chunks inside a token.

use biome_parser::diagnostic::ParseDiagnostic;

use super::tokens::text_range;

/// How a chunk of string text ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChunkEnd {
  /// At the closing `'`.
  Quote,
  /// At a `{` that opens an interpolation.
  Brace,
  /// At a line break or the end of the file: the string is unterminated.
  Unterminated,
}

/// Scans backtick-string text from `from` (just after a backtick or after the
/// `}` closing an interpolation) and returns where the chunk ends, including
/// its terminator. A template interpolation opens with `${`, not a bare `{`.
pub(super) fn scan_backtick_chunk(source: &str, from: usize) -> (usize, ChunkEnd) {
  let mut chars = source[from ..].char_indices().peekable();
  while let Some((index, character)) = chars.next() {
    match character {
      '\\' => match chars.peek() {
        Some((_, '\r' | '\n' | '\u{2028}' | '\u{2029}')) | None =>
          return (from + index + 1, ChunkEnd::Unterminated),
        Some((_, '$')) => {
          // `\${` is escaped text, not an interpolation opener.
          chars.next();
          if chars.peek().is_some_and(|(_, next)| *next == '{') {
            chars.next();
          }
        },
        Some(_) => {
          chars.next();
        },
      },
      '`' => return (from + index + 1, ChunkEnd::Quote),
      '$' if chars.peek().is_some_and(|(_, next)| *next == '{') => {
        chars.next();
        return (from + index + 2, ChunkEnd::Brace);
      },
      '\r' | '\n' | '\u{2028}' | '\u{2029}' => return (from + index, ChunkEnd::Unterminated),
      _ => {},
    }
  }
  (source.len(), ChunkEnd::Unterminated)
}

/// Scans a double-quoted string from `from` (just after the opening `"`):
/// raw text with backslash escapes, no interpolation, ending on its line.
pub(super) fn scan_double_quoted_chunk(source: &str, from: usize) -> (usize, ChunkEnd) {
  let mut chars = source[from ..].char_indices();
  while let Some((index, character)) = chars.next() {
    match character {
      '\\' => match chars.next() {
        Some((_, '\r' | '\n' | '\u{2028}' | '\u{2029}')) | None =>
          return (from + index + 1, ChunkEnd::Unterminated),
        Some(_) => {},
      },
      '"' => return (from + index + 1, ChunkEnd::Quote),
      '\r' | '\n' | '\u{2028}' | '\u{2029}' => return (from + index, ChunkEnd::Unterminated),
      _ => {},
    }
  }
  (source.len(), ChunkEnd::Unterminated)
}

/// Scans string text from `from` (just after `'` or after the `}` closing an
/// interpolation) and returns where the chunk ends, including its terminator.
/// Escapes follow ADR-0008: `\u{…}` is a unicode escape (never an
/// interpolation opener), an unknown alphanumeric escape is an error, and
/// `\{` stays a literal brace.
pub(super) fn scan_string_chunk(
  source: &str,
  from: usize,
  diagnostics: &mut Vec<ParseDiagnostic>,
) -> (usize, ChunkEnd) {
  let mut chars = source[from ..].char_indices().peekable();
  while let Some((index, character)) = chars.next() {
    match character {
      '\\' => match chars.next() {
        Some((_, '\r' | '\n' | '\u{2028}' | '\u{2029}')) | None =>
          return (from + index + 1, ChunkEnd::Unterminated),
        Some((escaped_at, escaped)) => {
          if scan_escape(
            source,
            from,
            index,
            escaped_at,
            escaped,
            &mut chars,
            diagnostics,
          ) {
            return (from + index + 1, ChunkEnd::Unterminated);
          }
        },
      },
      '\'' => return (from + index + 1, ChunkEnd::Quote),
      '{' => return (from + index + 1, ChunkEnd::Brace),
      '\r' | '\n' | '\u{2028}' | '\u{2029}' => return (from + index, ChunkEnd::Unterminated),
      _ => {},
    }
  }
  (source.len(), ChunkEnd::Unterminated)
}

/// Scans multi-line string text from `from` (just after `'''` or after the
/// `}` closing an interpolation) and returns where the chunk ends, including
/// its terminator: the closing `'''` or an interpolation `{`. Line breaks are
/// ordinary content, and escapes follow the same rules as single-line strings.
pub(super) fn scan_multiline_chunk(
  source: &str,
  from: usize,
  diagnostics: &mut Vec<ParseDiagnostic>,
) -> (usize, ChunkEnd) {
  let mut chars = source[from ..].char_indices().peekable();
  while let Some((index, character)) = chars.next() {
    match character {
      '\\' => match chars.next() {
        None => return (source.len(), ChunkEnd::Unterminated),
        Some((escaped_at, escaped)) => {
          // A backslash before a line break is an escaped line break here,
          // not the end of the string (the single-line scan ends there).
          if !matches!(escaped, '\r' | '\n' | '\u{2028}' | '\u{2029}')
            && scan_escape(
              source,
              from,
              index,
              escaped_at,
              escaped,
              &mut chars,
              diagnostics,
            )
          {
            return (from + index + 1, ChunkEnd::Unterminated);
          }
        },
      },
      '\'' if source[from + index ..].starts_with("'''") =>
        return (from + index + 3, ChunkEnd::Quote),
      '{' => return (from + index + 1, ChunkEnd::Brace),
      _ => {},
    }
  }
  (source.len(), ChunkEnd::Unterminated)
}

/// Scans a raw single-line string body from `from` (just after the opening
/// `'`): no escapes and no interpolation, closed by `'` followed by `hashes`
/// `#` characters. Returns where it ends, including the closing delimiter,
/// and whether the closing delimiter was found.
pub(super) fn scan_raw_chunk(source: &str, from: usize, hashes: usize) -> (usize, bool) {
  for (index, character) in source[from ..].char_indices() {
    match character {
      '\r' | '\n' | '\u{2028}' | '\u{2029}' => return (from + index, false),
      '\'' => {
        let after_quote = from + index + 1;
        let following = source[after_quote ..]
          .chars()
          .take_while(|next| *next == '#')
          .count();
        if following >= hashes {
          return (after_quote + hashes, true);
        }
      },
      _ => {},
    }
  }
  (source.len(), false)
}

/// Scans a raw multi-line string body from `from` (just after `r'''`): no
/// escapes and no interpolation, closed by `'''`. Returns where it ends,
/// including the closing delimiter, and whether it was found.
pub(super) fn scan_raw_multiline_chunk(source: &str, from: usize) -> (usize, bool) {
  source[from ..]
    .find("'''")
    .map_or((source.len(), false), |index| (from + index + 3, true))
}

/// Validates one escape in a single-quoted string chunk (the backslash at
/// `index` and the escaped character at `escaped_at` are already consumed):
/// `\u{…}` / `\uNNNN` and `\xNN` must be well-formed, an unknown
/// alphanumeric escape is an error, and punctuation escapes (`\'`, `\\`,
/// `\{`, …) pass through. Returns whether the chunk ended unterminated
/// (a line break inside a `\u{…}` escape).
pub(super) fn scan_escape(
  source: &str,
  from: usize,
  index: usize,
  escaped_at: usize,
  escaped: char,
  chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
  diagnostics: &mut Vec<ParseDiagnostic>,
) -> bool {
  let invalid_unicode = |diagnostics: &mut Vec<ParseDiagnostic>, end: usize| {
    diagnostics.push(
      ParseDiagnostic::new(
        "invalid unicode escape in a string",
        text_range(from + index, end),
      )
      .with_hint("write `\\u{41}` with hexadecimal digits for a unicode code point"),
    );
  };
  match escaped {
    'u' if chars.peek().is_some_and(|(_, next)| *next == '{') => {
      chars.next();
      let mut hex = String::new();
      let mut closed = false;
      let mut end = from + escaped_at + 1;
      for (at, digit) in chars.by_ref() {
        end = from + at + digit.len_utf8();
        if digit == '}' {
          closed = true;
          break;
        }
        if digit == '\r' || digit == '\n' || digit == '\u{2028}' || digit == '\u{2029}' {
          return true;
        }
        hex.push(digit);
      }
      let valid = closed
        && !hex.is_empty()
        && u32::from_str_radix(&hex, 16).is_ok_and(|value| char::from_u32(value).is_some());
      if !valid {
        invalid_unicode(diagnostics, end);
      }
      false
    },
    'u' => {
      let mut digits = 0_usize;
      let mut value = 0_u32;
      let mut end = from + escaped_at + 1;
      while digits < 4
        && chars
          .peek()
          .is_some_and(|(_, next)| next.is_ascii_hexdigit())
      {
        let (at, digit) = chars.next().expect("peeked a hex digit");
        end = from + at + digit.len_utf8();
        value = value * 16 + digit.to_digit(16).expect("peeked a hex digit");
        digits += 1;
      }
      if digits != 4 {
        let end = chars.peek().map_or(source.len(), |(at, _)| from + at);
        invalid_unicode(diagnostics, end);
        return false;
      }
      if is_lone_surrogate(source, end, value, chars) {
        invalid_unicode(diagnostics, end);
      }
      false
    },
    'x' => {
      let mut digits = 0_usize;
      while digits < 2
        && chars
          .peek()
          .is_some_and(|(_, next)| next.is_ascii_hexdigit())
      {
        chars.next();
        digits += 1;
      }
      if digits != 2 {
        let end = chars.peek().map_or(source.len(), |(at, _)| from + at);
        diagnostics.push(
          ParseDiagnostic::new(
            "invalid hex escape in a string",
            text_range(from + index, end),
          )
          .with_hint("write `\\x41` with two hexadecimal digits"),
        );
      }
      false
    },
    escaped
      if escaped.is_ascii_alphanumeric()
        && !matches!(escaped, 'n' | 'r' | 't' | '0' | 'b' | 'f' | 'v') =>
    {
      diagnostics.push(
        ParseDiagnostic::new(
          format!("unknown escape `\\{escaped}` in a string"),
          text_range(from + index, from + escaped_at + escaped.len_utf8()),
        )
        .with_hint(
          "write `\\\\` for a literal backslash, then the character; known escapes are \
           `\\n`, `\\r`, `\\t`, `\\0`, `\\b`, `\\f`, `\\v`, `\\'`, `\\\"`, `\\\\`, `\\xNN`, \
           `\\u{…}`, `\\{` and `\\}`",
        ),
      );
      false
    },
    _ => false,
  }
}

/// Whether a `\uNNNN` escape with this value is a lone surrogate: a
/// low surrogate alone, or a high surrogate without an immediately
/// following `\uNNNN` low surrogate (the pair is one astral character,
/// as in JavaScript), is an error.
fn is_lone_surrogate(
  source: &str,
  end: usize,
  value: u32,
  chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
) -> bool {
  (0xdc00 .. 0xe000).contains(&value)
    || ((0xd800 .. 0xdc00).contains(&value) && !consume_low_surrogate(source, end, chars))
}

/// Whether the source at `end` (just past a high-surrogate `\uNNNN`)
/// continues with a low-surrogate `\uNNNN` escape; when it does, the
/// six escape characters are consumed from `chars` so the low
/// surrogate is not validated (or read as lone) on its own.
fn consume_low_surrogate(
  source: &str,
  end: usize,
  chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
) -> bool {
  let paired = source[end ..]
    .strip_prefix("\\u")
    .and_then(|rest| rest.get(.. 4))
    .filter(|hex| hex.chars().all(|c| c.is_ascii_hexdigit()))
    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
    .is_some_and(|low| (0xdc00 .. 0xe000).contains(&low));
  if paired {
    for _ in 0 .. 6 {
      chars.next();
    }
  }
  paired
}
