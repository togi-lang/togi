/// Removes the common indentation of a `'''…'''` string (ADR-0008): the
/// indentation of the closing `'''` line, which is itself dropped along
/// with the line break before it, and one leading line break after the
/// opening `'''`. Lines are logical, across interpolation boundaries: an
/// interpolation in the middle of a line does not restart it, and a line
/// starting with an interpolation has no indentation of its own. Blank
/// lines are emptied without complaint. Returns the rewritten quasis and
/// the (quasi, byte position) of every non-blank line that does not start
/// with the closing indentation, for the caller to map to a range. The
/// first line is exempt when the opening `'''` is not followed by a line
/// break (there its text starts on the opening line itself).
pub(super) fn dedent_quasis(quasis: &[String]) -> (Vec<String>, Vec<(usize, usize)>) {
  // Line breaks are `\n` in the value: a source CRLF (or lone CR) becomes
  // one `\n` item. Positions stay those of the source text, so errors
  // point at the right line.
  let mut items: Vec<DedentItem> = Vec::new();
  for (index, quasi) in quasis.iter().enumerate() {
    if index > 0 {
      items.push(DedentItem::Expr(index));
    }
    for (position, character) in quasi.char_indices() {
      match character {
        '\r' if quasi[position + 1 ..].starts_with('\n') => {},
        '\r' => items.push(DedentItem::Ch(index, position, '\n')),
        _ => items.push(DedentItem::Ch(index, position, character)),
      }
    }
  }
  let mut removed = vec![false; items.len()];
  let stripped_opening = matches!(items.first(), Some(DedentItem::Ch(0, _, '\n')));
  if stripped_opening {
    removed[0] = true;
  }
  let indent = closing_indentation(&items, &mut removed);
  let errors = dedent_lines(&items, &mut removed, &indent, stripped_opening);
  let mut rewritten: Vec<String> = quasis.iter().map(|_| String::new()).collect();
  for (index, item) in items.iter().enumerate() {
    if removed[index] {
      continue;
    }
    if let DedentItem::Ch(quasi, _, character) = item {
      rewritten[*quasi].push(*character);
    }
  }
  (rewritten, errors)
}

/// One logical unit of a multi-line string while dedenting: a decoded
/// character (its quasi index and byte position in it) or an interpolation
/// boundary (the quasi index that follows it).
#[derive(Clone, Copy)]
pub(super) enum DedentItem {
  Ch(usize, usize, char),
  Expr(usize),
}

/// The indentation of the closing `'''` line: the whitespace after the last
/// line break when nothing but whitespace follows it. Those items and the
/// line break before them are marked removed (the closing line is not
/// content); when other content shares the closing line there is no
/// indentation to remove.
pub(super) fn closing_indentation(items: &[DedentItem], removed: &mut [bool]) -> Vec<char> {
  let Some(separator) = items
    .iter()
    .rposition(|item| matches!(item, DedentItem::Ch(_, _, '\n')))
  else {
    return Vec::new();
  };
  let suffix = &items[separator + 1 ..];
  if !suffix
    .iter()
    .all(|item| matches!(item, DedentItem::Ch(_, _, ' ' | '\t')))
  {
    return Vec::new();
  }
  let indent = suffix
    .iter()
    .filter_map(|item| match item {
      DedentItem::Ch(_, _, character) => Some(*character),
      DedentItem::Expr(_) => None,
    })
    .collect();
  removed[separator] = true;
  for slot in removed.iter_mut().skip(separator + 1) {
    *slot = true;
  }
  indent
}

/// Removes `indent` from the start of every non-blank line of `items`
/// (logical lines, across interpolation boundaries), emptying blank lines,
/// and returns the (quasi, byte position) of lines that do not start with
/// it. The first line is exempt when the opening `'''` was not followed by
/// a line break.
pub(super) fn dedent_lines(
  items: &[DedentItem],
  removed: &mut [bool],
  indent: &[char],
  stripped_opening: bool,
) -> Vec<(usize, usize)> {
  let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
  for (index, item) in items.iter().enumerate() {
    if removed[index] {
      continue;
    }
    match item {
      DedentItem::Ch(_, _, '\n') => lines.push(Vec::new()),
      _ => lines
        .last_mut()
        .expect("the first line always exists")
        .push(index),
    }
  }
  let mut errors = Vec::new();
  for (line_number, line) in lines.iter().enumerate() {
    if line_number == 0 && !stripped_opening {
      continue;
    }
    let content: &[usize] = line;
    if content.is_empty() {
      continue;
    }
    let has_expr = content
      .iter()
      .any(|&at| matches!(items[at], DedentItem::Expr(_)));
    let blank = !has_expr
      && content
        .iter()
        .all(|&at| matches!(items[at], DedentItem::Ch(_, _, ' ' | '\t')));
    if blank {
      for &at in content {
        removed[at] = true;
      }
      continue;
    }
    if indent.is_empty() {
      continue;
    }
    let mut prefix_end = 0_usize;
    for &at in content {
      match items[at] {
        DedentItem::Ch(_, _, ' ' | '\t') => prefix_end += 1,
        _ => break,
      }
    }
    let matches_indent = prefix_end >= indent.len()
      && content[.. indent.len()].iter().enumerate().all(|(offset, &at)| {
        matches!(items[at], DedentItem::Ch(_, _, character) if character == indent[offset])
      });
    if matches_indent {
      for &at in &content[.. indent.len()] {
        removed[at] = true;
      }
    } else {
      let position = match items[content[0]] {
        DedentItem::Ch(quasi, position, _) => (quasi, position),
        DedentItem::Expr(next) => (next, 0),
      };
      errors.push(position);
    }
  }
  errors
}

#[cfg(test)]
mod tests {
  use super::dedent_quasis;

  #[test]
  fn errors_point_into_the_source_text_under_crlf() {
    for source in ["\n  a\nbad\n  ", "\r\n  a\r\nbad\r\n  ", "\r  a\rbad\r  "] {
      let (values, errors) = dedent_quasis(&[source.to_owned()]);
      assert_eq!(values, ["a\nbad"]);
      assert_eq!(
        errors,
        [(0, source.find("bad").expect("bad"))],
        "{source:?}"
      );
    }
  }
}
