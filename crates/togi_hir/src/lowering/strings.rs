use super::{AnyTogiRecordKey, BodyBuilder, Expr, ExprId, TextRange, name_text};

impl BodyBuilder {
  pub(super) fn lower_template(
    &mut self,
    template: &togi_syntax::TogiTemplateExpression,
    range: TextRange,
  ) -> ExprId {
    self.with_capture_boundary(|this| this.lower_template_inner(template, range, None))
  }

  pub(super) fn lower_tagged_template(
    &mut self,
    tagged: &togi_syntax::TogiTaggedTemplateExpression,
    range: TextRange,
  ) -> ExprId {
    self.with_capture_boundary(|this| {
      let tag = this.lower_required_expr(tagged.tag().ok(), range);
      match tagged.template().ok() {
        Some(template) => this.lower_template_inner(&template, range, Some(tag)),
        None => this.push_expr(
          Expr::Template {
            quasis: vec![String::new()],
            raw_quasis: vec![String::new()],
            exprs: Vec::new(),
            tag: Some(tag),
          },
          range,
        ),
      }
    })
  }

  fn lower_template_inner(
    &mut self,
    template: &togi_syntax::TogiTemplateExpression,
    range: TextRange,
    tag: Option<ExprId>,
  ) -> ExprId {
    let head = template
      .head()
      .map_or_else(|_| String::new(), |token| token.text_trimmed().to_owned());
    // The head chunk: `` `text ${`` for an interpolated template, or the
    // whole plain literal for a tagged template without interpolations.
    let head_inner = strip_template_head(&head);
    let mut quasis = vec![decode_escapes(&normalize_template_newlines(head_inner))];
    let mut raw_quasis = vec![head_inner.to_owned()];
    let mut exprs = Vec::new();
    for element in &template.elements() {
      let expr = self.lower_required_expr(element.expression().ok(), range);
      exprs.push(expr);
      let chunk = element
        .chunk()
        .ok()
        .map_or_else(String::new, |token| token.text_trimmed().to_owned());
      let raw = strip_template_chunk(&chunk);
      raw_quasis.push(raw.to_owned());
      quasis.push(decode_escapes(&normalize_template_newlines(raw)));
    }
    self.push_expr(
      Expr::Template {
        quasis,
        raw_quasis,
        exprs,
        tag,
      },
      range,
    )
  }
}

/// A record key: a name, or a string literal (decoded).
pub(super) fn record_key_text(key: &AnyTogiRecordKey) -> String {
  match key {
    AnyTogiRecordKey::TogiName(name) => name_text(name),
    AnyTogiRecordKey::TogiStringLiteralExpression(literal) => literal
      .value_token()
      .ok()
      .map_or_else(String::new, |token| {
        decode_string_literal(token.text_trimmed())
      }),
  }
}

/// JavaScript template line-terminator normalization for raw quasi
/// source (applied before escape decoding, so escaped `\r` sequences
/// keep their CR): CRLF, CR and the Unicode line/paragraph separators
/// in the source become LF.
fn normalize_template_newlines(text: &str) -> String {
  text
    .replace("\r\n", "\n")
    .replace(['\r', '\u{2028}', '\u{2029}'], "\n")
}

/// Strips the delimiters of a plain literal token (`'…'`, `"…"`, or a
/// backtick literal) keeping the body.
fn strip_delimiters(raw: &str, open: char, close: char) -> &str {
  let inner = raw.strip_prefix(open).unwrap_or(raw);
  inner.strip_suffix(close).unwrap_or(inner)
}

/// The raw first quasi of a backtick template head (`` `text ${``): drops the
/// opening backtick and the `${` opener, escapes intact.
fn strip_template_head(raw: &str) -> &str {
  let inner = raw.strip_prefix('`').unwrap_or(raw);
  if let Some(stripped) = inner.strip_suffix("${") {
    return stripped;
  }
  // A plain backtick literal used as a tagged template's template: its
  // single token is the head, closing backtick included.
  inner.strip_suffix('`').unwrap_or(inner)
}

/// The raw body of a template chunk after an interpolation: a middle chunk
/// (`}text${`) or the tail (`` }text` ``), delimiters off, escapes intact.
fn strip_template_chunk(raw: &str) -> &str {
  let inner = raw.strip_prefix('}').unwrap_or(raw);
  if let Some(stripped) = inner.strip_suffix("${") {
    return stripped;
  }
  inner.strip_suffix('`').unwrap_or(inner)
}

/// Decodes a plain (interpolation-free) string literal token: `'…'`,
/// `"…"` (habit, still parsed) or a backtick literal without
/// interpolations. Escapes are resolved; an unknown escape keeps the
/// escaped character.
pub(super) fn decode_string_literal(raw: &str) -> String {
  let delimiter = raw.chars().next().unwrap_or('\'');
  let inner = if matches!(delimiter, '\'' | '"' | '`') {
    strip_delimiters(raw, delimiter, delimiter)
  } else {
    raw
  };
  // A backtick literal is a JS template: raw line terminators in its
  // source normalize to LF before escapes decode (plain single-quoted
  // strings keep theirs; escaped `\r` sequences are unaffected either way).
  let inner_owned;
  let inner = if delimiter == '`' {
    inner_owned = normalize_template_newlines(inner);
    &inner_owned
  } else {
    inner
  };
  decode_escapes(inner)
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
