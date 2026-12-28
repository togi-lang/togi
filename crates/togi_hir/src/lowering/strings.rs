use super::{
  AnyTogiRecordKey,
  BodyBuilder,
  Diagnostic,
  Expr,
  ExprId,
  MULTILINE_INDENT_CODE,
  TextRange,
  TextSize,
  dedent_quasis,
  name_text,
};

impl BodyBuilder {
  pub(super) fn lower_template(
    &mut self,
    template: &togi_syntax::TogiTemplateExpression,
    range: TextRange,
  ) -> ExprId {
    self.with_capture_boundary(|this| this.lower_template_inner(template, range))
  }

  pub(super) fn lower_template_inner(
    &mut self,
    template: &togi_syntax::TogiTemplateExpression,
    range: TextRange,
  ) -> ExprId {
    let head_token = template.head().ok();
    let head = head_token
      .as_ref()
      .map_or_else(String::new, |token| token.text_trimmed().to_owned());
    // A `'''…'''` template: its chunks use `'''` delimiters and the closing
    // line's indentation comes out of every line (ADR-0008).
    let multiline = head_token
      .as_ref()
      .is_some_and(|token| token.kind() == togi_syntax::TogiSyntaxKind::TOGI_MULTILINE_STRING_HEAD);
    // Multi-line quasis stay raw (escapes intact) until after dedent:
    // dedent works on source text, so an escaped `\n` is not a line
    // break for indentation purposes (ADR-0008).
    let mut quasis = vec![if multiline {
      strip_multiline_head(&head).to_owned()
    } else {
      decode_template_head(&head)
    }];
    let mut exprs = Vec::new();
    let mut chunk_ranges: Vec<(TextRange, usize)> =
      vec![head_token.as_ref().map_or((range, 0), |token| {
        (token.text_range(), if multiline { 3 } else { 1 })
      })];
    let list = template.elements();
    for element in &list {
      let expr = self.lower_required_expr(element.expression().ok(), range);
      exprs.push(expr);
      let chunk_token = element.chunk().ok();
      let chunk = chunk_token
        .as_ref()
        .map_or_else(String::new, |token| token.text_trimmed().to_owned());
      if let Some(token) = &chunk_token {
        chunk_ranges.push((token.text_range(), 1));
      }
      // The tail chunk ends at the closing quote; middles end at `{`.
      quasis.push(if multiline {
        if chunk.ends_with("'''") {
          strip_multiline_tail(&chunk).to_owned()
        } else {
          strip_template_middle(&chunk).to_owned()
        }
      } else if chunk.ends_with('\'') || chunk.ends_with('"') {
        decode_template_tail(&chunk)
      } else {
        decode_template_middle(&chunk)
      });
    }
    if multiline {
      let (dedented, errors) = dedent_quasis(&quasis);
      quasis = dedented
        .into_iter()
        .map(|quasi| decode_escapes(&quasi))
        .collect();
      for (quasi, position) in errors {
        let range = chunk_ranges
          .get(quasi)
          .map_or(range, |(chunk_range, content_start)| {
            approximate_range(*chunk_range, *content_start, position)
          });
        self.diagnostics.push(Diagnostic::new(
          MULTILINE_INDENT_CODE,
          "this line does not start with the indentation of the closing `'''`",
          range,
        ));
      }
    }
    self.push_expr(Expr::Template { quasis, exprs }, range)
  }
}

/// A record key: a name, or a string literal (decoded).
pub(super) fn record_key_text(key: &AnyTogiRecordKey) -> String {
  match key {
    AnyTogiRecordKey::TogiName(name) => name_text(name),
    AnyTogiRecordKey::TogiStringLiteralExpression(literal) =>
      literal.value().ok().map_or_else(String::new, |token| {
        decode_string_literal(token.text_trimmed())
      }),
  }
}

/// Decodes a template head token (`'text {`): drops the opening quote and
/// the interpolation brace, then resolves escapes.
pub(super) fn decode_template_head(raw: &str) -> String {
  let inner = raw
    .strip_prefix('\'')
    .or_else(|| raw.strip_prefix('"'))
    .unwrap_or(raw);
  let inner = inner.strip_suffix('{').unwrap_or(inner);
  decode_escapes(inner)
}

/// Decodes a template middle chunk (`} text {`).
pub(super) fn decode_template_middle(raw: &str) -> String {
  let inner = raw.strip_prefix('}').unwrap_or(raw);
  let inner = inner.strip_suffix('{').unwrap_or(inner);
  decode_escapes(inner)
}

/// Decodes a template tail chunk (`} text'`).
pub(super) fn decode_template_tail(raw: &str) -> String {
  let inner = raw.strip_prefix('}').unwrap_or(raw);
  let inner = inner
    .strip_suffix('\'')
    .or_else(|| inner.strip_suffix('"'))
    .unwrap_or(inner);
  decode_escapes(inner)
}

/// The raw body of a `'''…{` multi-line template head (delimiters off,
/// escapes intact; decoding happens after dedent).
pub(super) fn strip_multiline_head(raw: &str) -> &str {
  let inner = raw.strip_prefix("'''").unwrap_or(raw);
  inner.strip_suffix('{').unwrap_or(inner)
}

/// The raw body of a `}…'''` multi-line template tail.
pub(super) fn strip_multiline_tail(raw: &str) -> &str {
  let inner = raw.strip_prefix('}').unwrap_or(raw);
  inner.strip_suffix("'''").unwrap_or(inner)
}

/// The raw body of a `}…{` template middle chunk (delimiters off).
pub(super) fn strip_template_middle(raw: &str) -> &str {
  let inner = raw.strip_prefix('}').unwrap_or(raw);
  inner.strip_suffix('{').unwrap_or(inner)
}

/// Decodes a plain (interpolation-free) string literal token in any form:
/// `'…'` (escapes resolved), raw `r'…'` / `r#'…'#` (text as-is),
/// `'''…'''` (escapes resolved, common indentation removed) and
/// `r'''…'''` (text as-is, common indentation removed). An unknown escape
/// keeps the escaped character.
pub(super) fn decode_string_literal(raw: &str) -> String {
  decode_string_literal_inner(raw, TextRange::empty(TextSize::from(0))).0
}

/// [`decode_string_literal`] plus the ranges of any multi-line lines that
/// are indented less than the closing `'''`, mapped into the token at
/// `range` (approximate past an escape sequence, where decoded and source
/// offsets drift).
pub(super) fn decode_string_literal_inner(raw: &str, range: TextRange) -> (String, Vec<TextRange>) {
  if let Some(inner) = raw.strip_prefix("r'''") {
    let body = inner.strip_suffix("'''").unwrap_or(inner);
    let (quasis, errors) = dedent_quasis(&[body.to_owned()]);
    return (
      quasis.into_iter().next().unwrap_or_default(),
      indent_error_ranges(range, 4, errors),
    );
  }
  if let Some(inner) = raw.strip_prefix("'''") {
    let body = inner.strip_suffix("'''").unwrap_or(inner);
    // Dedent on the source text first, then decode escapes: an escaped
    // `\n` must not be treated as a line break by the dedent.
    let (quasis, errors) = dedent_quasis(&[body.to_owned()]);
    let decoded = quasis
      .into_iter()
      .next()
      .map_or_else(String::new, |quasi| decode_escapes(&quasi));
    return (decoded, indent_error_ranges(range, 3, errors));
  }
  if let Some(rest) = raw.strip_prefix('r') {
    let hashes = rest
      .chars()
      .take_while(|character| *character == '#')
      .count();
    if rest[hashes ..].starts_with('\'') {
      let prefix_len = 1 + hashes + 1;
      let suffix_len = 1 + hashes;
      let body = if raw.len() >= prefix_len + suffix_len
        && raw.ends_with(&format!("'{}", "#".repeat(hashes)))
      {
        &raw[prefix_len .. raw.len() - suffix_len]
      } else if raw.len() >= prefix_len {
        &raw[prefix_len ..]
      } else {
        raw
      };
      return (body.to_owned(), Vec::new());
    }
  }
  let inner = if raw.len() >= 2
    && ((raw.starts_with('\'') && raw.ends_with('\''))
      || (raw.starts_with('"') && raw.ends_with('"')))
  {
    &raw[1 .. raw.len() - 1]
  } else {
    raw
  };
  (decode_escapes(inner), Vec::new())
}

/// Maps dedent error positions in the single decoded quasi of a plain
/// multi-line token back to source ranges inside that token.
pub(super) fn indent_error_ranges(
  range: TextRange,
  content_start: usize,
  errors: Vec<(usize, usize)>,
) -> Vec<TextRange> {
  errors
    .into_iter()
    .map(|(_, position)| approximate_range(range, content_start, position))
    .collect()
}

/// The one-byte source range at `content_start + position` inside `chunk`,
/// clamped to the chunk.
pub(super) fn approximate_range(
  chunk: TextRange,
  content_start: usize,
  position: usize,
) -> TextRange {
  let start = usize::from(chunk.start());
  let end = usize::from(chunk.end());
  let mut at = start + content_start + position;
  if at >= end {
    at = end.saturating_sub(1);
  }
  if at < start {
    at = start;
  }
  let size = |offset: usize| TextSize::try_from(offset).expect("sources are smaller than 4 GiB");
  TextRange::new(size(at), size((at + 1).min(end).max(at)))
}

pub(super) fn decode_escapes(inner: &str) -> String {
  let chars: Vec<char> = inner.chars().collect();
  let mut decoded = String::with_capacity(inner.len());
  let mut at = 0_usize;
  while at < chars.len() {
    let character = chars[at];
    at += 1;
    if character != '\\' {
      decoded.push(character);
      continue;
    }
    if at >= chars.len() {
      decoded.push('\\');
      break;
    }
    let escaped = chars[at];
    at += 1;
    decoded.push(decode_escape(escaped, &chars, &mut at));
  }
  decoded
}

fn decode_escape(escaped: char, chars: &[char], at: &mut usize) -> char {
  match escaped {
    'n' => '\n',
    'r' => '\r',
    't' => '\t',
    '0' => '\0',
    'b' => '\u{8}',
    'f' => '\u{c}',
    'v' => '\u{b}',
    'u' => decode_unicode_escape(chars, at),
    'x' => decode_hex_escape(chars, at, 2),
    other => other,
  }
}

/// The value of the `digits` hex digits at `at`, advancing past them;
/// `None` (without advancing) when fewer than `digits` hex digits follow.
fn hex_value(chars: &[char], at: &mut usize, digits: usize) -> Option<u32> {
  let mut value = 0_u32;
  let mut read = 0_usize;
  while read < digits {
    let digit = chars.get(*at + read).and_then(|c| c.to_digit(16))?;
    value = value * 16 + digit;
    read += 1;
  }
  *at += digits;
  Some(value)
}

fn decode_unicode_escape(chars: &[char], at: &mut usize) -> char {
  if chars.get(*at) == Some(&'{') {
    *at += 1;
    let mut hex = String::new();
    while let Some(&character) = chars.get(*at) {
      *at += 1;
      if character == '}' {
        break;
      }
      hex.push(character);
    }
    u32::from_str_radix(&hex, 16)
      .ok()
      .and_then(char::from_u32)
      .unwrap_or('\u{fffd}')
  } else if let Some(value) = hex_value(chars, at, 4) {
    // A `\uNNNN` high surrogate pairs with an immediately following
    // `\uNNNN` low surrogate, as in JavaScript: the two escapes are the
    // one astral character. A lone surrogate is a lexer error already;
    // it decodes to the replacement character here.
    if (0xd800 .. 0xdc00).contains(&value) {
      let mut probe = *at;
      let paired = (chars.get(probe) == Some(&'\\') && chars.get(probe + 1) == Some(&'u'))
        .then(|| {
          probe += 2;
          hex_value(chars, &mut probe, 4)
        })
        .flatten()
        .filter(|low| (0xdc00 .. 0xe000).contains(low))
        .map(|low| 0x1_0000 + ((value - 0xd800) << 10) + (low - 0xdc00));
      if let Some(code) = paired {
        *at = probe;
        return char::from_u32(code).unwrap_or('\u{fffd}');
      }
      return '\u{fffd}';
    }
    char::from_u32(value).unwrap_or('\u{fffd}')
  } else {
    '\u{fffd}'
  }
}

fn decode_hex_escape(chars: &[char], at: &mut usize, digits: usize) -> char {
  hex_value(chars, at, digits)
    .and_then(char::from_u32)
    .unwrap_or('\u{fffd}')
}
