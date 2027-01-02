//! Conversions between byte offsets and LSP UTF-16 positions.

use line_index::{LineIndex, TextSize, WideEncoding, WideLineCol};
use togi_syntax::TextRange;

/// The LSP position (`line`, `character` in UTF-16 code units) of the
/// byte `offset` in `text`. Offsets past the text, or inside a multi-byte
/// character, clamp to the nearest preceding character boundary.
#[must_use]
pub fn offset_to_position(text: &str, offset: u32) -> (u32, u32) {
  let index = LineIndex::new(text);
  let clamped = floor_char_boundary(text, (offset as usize).min(text.len()));
  let clamped = u32::try_from(clamped).unwrap_or(u32::MAX);
  let wide = index
    .try_line_col(TextSize::from(clamped))
    .and_then(|line_col| index.to_wide(WideEncoding::Utf16, line_col))
    .expect("offset clamped to a char boundary inside the text");
  (wide.line, wide.col)
}

/// The byte offset of the LSP position (`line`, `character` in UTF-16
/// code units) in `text`, clamped to the text.
#[must_use]
pub fn position_to_offset(text: &str, line: u32, character: u32) -> usize {
  let index = LineIndex::new(text);
  let Some(line_range) = index.line(line) else {
    return text.len();
  };
  let line_start = u32::from(line_range.start());
  let mut line_end = u32::from(line_range.end());
  // `LineIndex::line` includes the trailing '\n' in the range; positions
  // past the line content clamp to just before it.
  if line_end > line_start && text.as_bytes().get((line_end - 1) as usize) == Some(&b'\n') {
    line_end -= 1;
  }
  // UTF-16 code units never exceed the line's UTF-8 byte length, so
  // clamping first keeps the conversions below in range; anything still
  // past the line content clamps to `line_end` afterwards.
  let character = character.min(line_end - line_start);
  let wide = WideLineCol {
    line,
    col: character,
  };
  let offset = index
    .to_utf8(WideEncoding::Utf16, wide)
    .and_then(|line_col| index.offset(line_col))
    .map_or(u32::MAX, u32::from)
    .min(line_end);
  // A column inside a surrogate pair converts to a byte inside the
  // character; floor it to the preceding boundary.
  floor_char_boundary(text, offset as usize)
}

/// The LSP range of a byte range in `text`.
#[must_use]
pub fn range_positions(text: &str, range: TextRange) -> ((u32, u32), (u32, u32)) {
  (
    offset_to_position(text, u32::from(range.start())),
    offset_to_position(text, u32::from(range.end())),
  )
}

/// The word (identifier) at or just before `offset`: its text and byte
/// range. `None` when neither neighbouring character is a word character.
#[must_use]
pub fn identifier_at(text: &str, offset: usize) -> Option<(String, usize, usize)> {
  let offset = offset.min(text.len());
  let start_at = if text[offset ..].chars().next().is_some_and(is_word_char) {
    offset
  } else if offset > 0 {
    let before = floor_char_boundary(text, offset - 1);
    if text[before ..].chars().next().is_some_and(is_word_char) {
      before
    } else {
      return None;
    }
  } else {
    return None;
  };
  let mut start = start_at;
  while start > 0 {
    let before = floor_char_boundary(text, start - 1);
    if text[before ..].chars().next().is_some_and(is_word_char) {
      start = before;
    } else {
      break;
    }
  }
  let mut end = start_at;
  while end < text.len() {
    let ch = text[end ..].chars().next()?;
    if is_word_char(ch) {
      end += ch.len_utf8();
    } else {
      break;
    }
  }
  // The cursor may sit just past the end of the word (the common case
  // when hovering the last character): extend to the word end.
  if end < offset {
    end = offset;
  }
  Some((text[start .. end].to_owned(), start, end))
}

fn is_word_char(ch: char) -> bool {
  ch.is_alphanumeric() || ch == '_'
}

pub fn floor_char_boundary(text: &str, offset: usize) -> usize {
  let mut offset = offset.min(text.len());
  while offset > 0 && !text.is_char_boundary(offset) {
    offset -= 1;
  }
  offset
}

#[cfg(test)]
mod tests {
  use super::{identifier_at, offset_to_position, position_to_offset};

  #[test]
  fn utf16_columns_count_surrogate_pairs_as_two() {
    // U+1F600 is one char but two UTF-16 code units.
    let text = "a \u{1f600} b\ncd";
    assert_eq!(offset_to_position(text, 6), (0, 4));
    assert_eq!(position_to_offset(text, 0, 4), 6);
    assert_eq!(offset_to_position(text, 7), (0, 5));
    assert_eq!(position_to_offset(text, 1, 1), 10);
    assert_eq!(position_to_offset(text, 9, 9), text.len());
  }

  #[test]
  fn identifier_at_word_middle_end_and_outside() {
    let text = "let total = 1\n";
    assert_eq!(
      identifier_at(text, 5).map(|(word, _, _)| word),
      Some("total".to_owned())
    );
    assert_eq!(
      identifier_at(text, 9).map(|(word, _, _)| word),
      Some("total".to_owned())
    );
    assert_eq!(identifier_at(text, 10), None);
  }
}
