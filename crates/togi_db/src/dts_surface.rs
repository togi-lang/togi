//! Shared `.d.ts` surface primitives and the `@togi` tag layer.
//!
//! Consumers: `togi_hir` (constructor tags), `togi_types` (package
//! interfaces), `togi_dts` (interface parsing) and `togi_verify`
//! (package-tag provenance). This module lives in `togi_db`
//! because every consumer already depends on it, while `togi_hir`
//! cannot depend on `togi_types` (which depends on `togi_hir`)
//! and `togi_dts` would cycle here.
//!
//! The sites that copied these helpers diverged in a few pinned
//! ways; each divergence is a parameter or a named variant here
//! rather than a behaviour change:
//!
//! - interface versions are *strict* (the integer is the whole
//!   token, package reading) or *lenient* (a digit prefix suffices,
//!   interface parsing);
//! - splitting/findings come in an arrow-aware form (the `>` of
//!   `->` does not close `<…>`), which every signature-text site
//!   used, and a plain form (the count-every-`>` split the `.d.ts`
//!   effect-row reader used);
//! - the package signature parser's trimmed split (trailing empty
//!   part dropped) is [`split_top_level_trimmed`], built on the
//!   slice-returning [`split_top_level`].
//!
//! Promise verdicts are deliberately not unified here yet: the
//! `.d.ts` lookup verdicts and the package verdicts diverge on
//! union semantics and the `Promise` name boundary.

/// The byte index of the bracket closing the one at `open`, if any.
/// The `>` of `->` does not close `<…>`. Not string/comment aware;
/// see [`matching_string_aware`].
#[must_use]
pub fn matching(text: &str, open: usize, open_ch: char, close_ch: char) -> Option<usize> {
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  for (index, ch) in text.char_indices().skip_while(|(i, _)| *i < open) {
    let is_arrow_gt = close_ch == '>' && ch == '>' && prev == Some('-');
    if ch == open_ch {
      depth += 1;
    } else if ch == close_ch && !is_arrow_gt {
      depth -= 1;
      if depth == 0 {
        return Some(index);
      }
    }
    prev = Some(ch);
  }
  None
}

/// Like [`matching`], but string literals (`'…'`, `"…"`, `` `…` ``
/// with `\` escapes) and `//`/`/* … */` comments are skipped, so a
/// bracket inside them does not count. This is the form the
/// plain-`.d.ts` lookup readers use.
#[must_use]
pub fn matching_string_aware(
  text: &str,
  open: usize,
  open_ch: char,
  close_ch: char,
) -> Option<usize> {
  let chars: Vec<(usize, char)> = text[open ..].char_indices().collect();
  let mut depth: i32 = 0;
  let mut in_str: Option<char> = None;
  let mut i = 0;
  while i < chars.len() {
    let (rel, ch) = chars[i];
    let index = open + rel;
    i += 1;
    if let Some(quote) = in_str {
      if ch == quote {
        in_str = None;
      } else if ch == '\\' {
        i += 1;
      }
      continue;
    }
    match ch {
      '"' | '\'' | '`' => in_str = Some(ch),
      '/' if chars.get(i).is_some_and(|(_, c)| *c == '/') => {
        while i < chars.len() && chars[i].1 != '\n' {
          i += 1;
        }
      },
      '/' if chars.get(i).is_some_and(|(_, c)| *c == '*') => {
        i += 1;
        while i < chars.len() {
          let c = chars[i].1;
          i += 1;
          if c == '*' && chars.get(i).is_some_and(|(_, next)| *next == '/') {
            i += 1;
            break;
          }
        }
      },
      c if c == open_ch => depth += 1,
      c if c == close_ch => {
        if close_ch == '>' && text[.. index].ends_with('-') {
          continue;
        }
        depth -= 1;
        if depth == 0 {
          return Some(index);
        }
      },
      _ => {},
    }
  }
  None
}

fn split_inner(text: &str, separator: char, arrow_aware: bool) -> Vec<&str> {
  let mut parts = Vec::new();
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  let mut start = 0_usize;
  for (index, ch) in text.char_indices() {
    let arrow_gt = arrow_aware && ch == '>' && prev == Some('-');
    match ch {
      '<' | '(' | '{' | '[' => depth += 1,
      '>' if arrow_gt => {},
      '>' | ')' | '}' | ']' => depth -= 1,
      _ if ch == separator && depth <= 0 => {
        parts.push(&text[start .. index]);
        start = index + ch.len_utf8();
      },
      _ => {},
    }
    prev = Some(ch);
  }
  parts.push(&text[start ..]);
  parts
}

/// Splits `text` on top-level `separator` occurrences.
///
/// Depth is counted over `<>`, `()`, `{}`, `[]`, and the `>` of
/// `->` does not close `<…>`. Parts are untrimmed slices; the
/// final part is always present, even when empty.
#[must_use]
pub fn split_top_level(text: &str, separator: char) -> Vec<&str> {
  split_inner(text, separator, true)
}

/// Like [`split_top_level`], but every `>` counts as a bracket
/// close, including the one in `->`. This is the split the
/// `.d.ts` interface effect-row reader has always used.
#[must_use]
pub fn split_top_level_plain(text: &str, separator: char) -> Vec<&str> {
  split_inner(text, separator, false)
}

/// [`split_top_level`] as owned, trimmed parts.
///
/// A trailing empty part is dropped unless it is the only part:
/// the shape the package signature parser has always consumed.
#[must_use]
pub fn split_top_level_trimmed(text: &str, separator: char) -> Vec<String> {
  let mut parts: Vec<String> = split_top_level(text, separator)
    .into_iter()
    .map(|part| part.trim().to_owned())
    .collect();
  if parts.len() > 1 && parts.last().is_some_and(String::is_empty) {
    parts.pop();
  }
  parts
}

/// The byte index of the first top-level `target` in `text`
/// (depth over `()`, `[]`, `{}`, `<>`, saturating at zero; not
/// arrow-aware), if any.
#[must_use]
pub fn find_top_level(text: &str, target: char) -> Option<usize> {
  let mut depth: i32 = 0;
  for (index, ch) in text.char_indices() {
    match ch {
      '(' | '[' | '{' | '<' => depth += 1,
      ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
      c if c == target && depth <= 0 => return Some(index),
      _ => {},
    }
  }
  None
}

/// [`find_top_level`], but the `>` of `->` does not close `<…>`
/// and depth may go negative on unbalanced closers: the colon
/// search the constructor-tag readers have always used.
#[must_use]
pub fn find_top_level_arrow_aware(text: &str, target: char) -> Option<usize> {
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  for (index, ch) in text.char_indices() {
    match ch {
      '<' | '(' | '{' | '[' => depth += 1,
      '>' if prev == Some('-') => {},
      '>' | ')' | '}' | ']' => depth -= 1,
      c if c == target && depth <= 0 => return Some(index),
      _ => {},
    }
    prev = Some(ch);
  }
  None
}

/// The byte index of the first top-level occurrence of `needle`
/// in `text` (arrow-aware, as in [`find_top_level_arrow_aware`]),
/// if any.
#[must_use]
pub fn find_top_level_str(text: &str, needle: &str) -> Option<usize> {
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  for (index, ch) in text.char_indices() {
    match ch {
      '<' | '(' | '{' | '[' => depth += 1,
      '>' if prev == Some('-') => {},
      '>' | ')' | '}' | ']' => depth -= 1,
      _ if depth <= 0 && text[index ..].starts_with(needle) => return Some(index),
      _ => {},
    }
    prev = Some(ch);
  }
  None
}

/// The byte index of the top-level `=>` in a function type.
#[must_use]
pub fn find_top_level_arrow(text: &str) -> Option<usize> {
  let mut depth: i32 = 0;
  let chars: Vec<(usize, char)> = text.char_indices().collect();
  for (position, (index, ch)) in chars.iter().enumerate() {
    match ch {
      '(' | '[' | '{' | '<' => depth += 1,
      ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
      '='
        if depth <= 0
          && chars
            .get(position + 1)
            .is_some_and(|(_, next)| *next == '>') =>
      {
        return Some(*index);
      },
      _ => {},
    }
  }
  None
}

/// Drops redundant outer parentheses wrapping the whole of `text`
/// (after trimming), repeatedly.
#[must_use]
pub fn strip_outer_parens(mut text: &str) -> &str {
  loop {
    let text_trimmed = text.trim();
    if text_trimmed.starts_with('(')
      && let Some(close) = matching(text_trimmed, 0, '(', ')')
      && text_trimmed[close + 1 ..].trim().is_empty()
    {
      text = &text_trimmed[1 .. close];
    } else {
      return text_trimmed;
    }
  }
}

/// Drops leading `#[…]` attribute groups from a signature.
#[must_use]
pub fn strip_attrs(signature: &str) -> &str {
  let mut body = signature.trim_start();
  while let Some(rest) = body.strip_prefix("#[")
    && let Some(end) = rest.find(']')
  {
    body = rest[end + 1 ..].trim_start();
  }
  body
}

/// Whether `text` begins with `keyword` followed by whitespace.
#[must_use]
pub fn starts_with_keyword(text: &str, keyword: &str) -> bool {
  text
    .strip_prefix(keyword)
    .is_some_and(|rest| rest.starts_with(char::is_whitespace))
}

/// The `<n>` of the first `@togi-interface <n>` header, if any.
///
/// With `strict`, the integer must be the whole token (`1.5` /
/// `1x` are not `1`) — package reading; without it, a digit
/// prefix suffices — interface parsing.
#[must_use]
pub fn interface_version(dts: &str, strict: bool) -> Option<u32> {
  let after = dts.split("@togi-interface").nth(1)?;
  let rest = after.trim_start();
  let digits_len = rest.chars().take_while(char::is_ascii_digit).count();
  if digits_len == 0 {
    return None;
  }
  if strict
    && rest
      .chars()
      .nth(digits_len)
      .is_some_and(|c| !(c.is_whitespace() || c == '*'))
  {
    return None;
  }
  rest[.. digits_len].parse().ok()
}

/// Every `@togi …` tag body in `dts`, in source order.
///
/// A body is the text after `@togi` up to the end of the line or
/// the closing `*/`, trimmed with any leading `*` continuation
/// marker removed. The `@togi-interface` header and longer
/// `@togi…` identifiers are not tag bodies.
#[must_use]
pub fn togi_tag_bodies(dts: &str) -> Vec<&str> {
  let mut bodies = Vec::new();
  let mut rest = dts;
  while let Some(index) = rest.find("@togi") {
    let after = &rest[index + "@togi".len() ..];
    if after.starts_with('-')
      || after
        .chars()
        .next()
        .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
    {
      rest = after;
      continue;
    }
    let line_end = after.find('\n').unwrap_or(after.len());
    let comment_end = after.find("*/").unwrap_or(after.len());
    let end = line_end.min(comment_end);
    bodies.push(after[.. end].trim().trim_start_matches('*').trim());
    rest = &after[end ..];
  }
  bodies
}

/// Every `@togi <keyword> …` tag body, in source order (any
/// leading `#[…]` attributes are skipped over when matching the
/// keyword, but kept in the returned body).
#[must_use]
pub fn tag_signatures(dts: &str, keyword: &str) -> Vec<String> {
  togi_tag_bodies(dts)
    .into_iter()
    .filter(|body| starts_with_keyword(strip_attrs(body), keyword))
    .map(ToOwned::to_owned)
    .collect()
}

/// Every `@togi fn …` tag body, in source order.
#[must_use]
pub fn fn_tag_signatures(dts: &str) -> Vec<String> {
  tag_signatures(dts, "fn")
}

/// Whether `text` carries any `@togi` tag.
///
/// The `@togi-interface` header itself does not count: a
/// dependency whose tags survive while its version header was
/// stripped still reads as a togi package that lost its precise
/// interface.
///
/// Only tag-shaped occurrences count, as actually emitted: an
/// `@togi` anchored at the start of a `/** … */` block (`/**
/// @togi … */`, or a ` * @togi …` continuation line of a multiline
/// block) and followed by a declaration signature (`fn`/`struct`/
/// `enum`/`effect`/`type`, after any `#[…]` attributes). A bare
/// `@togi` in prose (`Compiled with @togi.`) is not a tag.
#[must_use]
pub fn has_togi_tags(text: &str) -> bool {
  let mut rest = text;
  while let Some(relative) = rest.find("@togi") {
    let index = text.len() - rest.len() + relative;
    let after = &text[index + "@togi".len() ..];
    if is_comment_anchored(text, index) && tag_body_is_signature(after) {
      return true;
    }
    rest = after;
  }
  false
}

fn is_comment_anchored(text: &str, index: usize) -> bool {
  let prefix = &text[.. index];
  if !prefix.ends_with(|ch: char| ch.is_whitespace()) {
    return false;
  }
  if prefix.trim_end().ends_with("/**") {
    return true;
  }
  let line_start = prefix.rfind('\n').map_or(0, |at| at + 1);
  prefix[line_start ..].trim() == "*"
}

fn tag_body_is_signature(after: &str) -> bool {
  if !after.starts_with(|ch: char| ch.is_whitespace()) {
    return false;
  }
  let body = strip_attrs(after.trim_start());
  ["fn", "struct", "enum", "effect", "type"]
    .iter()
    .any(|keyword| starts_with_keyword(body, keyword))
}

/// The declaration name of a tag signature and the text after it:
/// the identifier after the leading keyword (skipping any leading
/// `#[…]` attributes), if parseable.
#[must_use]
pub fn decl_name_and_rest(signature: &str) -> Option<(&str, &str)> {
  let body = strip_attrs(signature);
  let after_keyword = body
    .split_whitespace()
    .next()
    .and_then(|keyword| body.get(keyword.len() ..))?;
  let after_keyword = after_keyword.trim_start();
  let end = after_keyword
    .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
    .unwrap_or(after_keyword.len());
  let name = &after_keyword[.. end];
  if name.is_empty() {
    None
  } else {
    Some((name, &after_keyword[end ..]))
  }
}

/// The declaration name of a tag signature, if parseable; see
/// [`decl_name_and_rest`].
#[must_use]
pub fn decl_name(signature: &str) -> Option<&str> {
  decl_name_and_rest(signature).map(|(name, _)| name)
}

#[cfg(test)]
mod tests {
  use super::{
    decl_name_and_rest,
    find_top_level,
    fn_tag_signatures,
    has_togi_tags,
    interface_version,
    matching,
    matching_string_aware,
    split_top_level,
    split_top_level_plain,
    split_top_level_trimmed,
    strip_attrs,
    strip_outer_parens,
    tag_signatures,
    togi_tag_bodies,
  };

  #[test]
  fn matching_arrow_gt_does_not_close_angle() {
    let text = "Array<fn() -> Int>";
    assert_eq!(matching(text, 5, '<', '>'), Some(text.len() - 1));
    assert_eq!(matching("(a)", 0, '(', ')'), Some(2));
    assert_eq!(matching("(a", 0, '(', ')'), None);
  }

  #[test]
  fn matching_string_aware_skips_literals_and_comments() {
    let text = "(')', /* ) */ Int)";
    assert_eq!(
      matching_string_aware(text, 0, '(', ')'),
      Some(text.len() - 1)
    );
    // The plain matching stops at the bracket inside the literal.
    assert_eq!(matching(text, 0, '(', ')'), Some(2));
  }

  #[test]
  fn split_variants_keep_their_pinned_shapes() {
    assert_eq!(split_top_level("A<B, C>, D", ','), vec!["A<B, C>", " D"]);
    assert_eq!(split_top_level_plain("F<fn(Int) -> Int> + G", '+'), vec![
      "F<fn(Int) -> Int> ",
      " G"
    ]);
    assert_eq!(split_top_level_trimmed("a, b,", ','), vec!["a", "b"]);
    assert_eq!(split_top_level_trimmed("", ','), vec![""]);
    assert_eq!(split_top_level_trimmed("a,,b", ','), vec!["a", "", "b"]);
  }

  #[test]
  fn find_and_strip_primitives() {
    assert_eq!(find_top_level("f(a:b): c", ':'), Some(6));
    assert_eq!(strip_outer_parens("((Int))"), "Int");
    assert_eq!(strip_outer_parens("(Int) | Bool"), "(Int) | Bool");
    assert_eq!(
      strip_attrs("#[derive(Eq)] #[tag('k')] struct S"),
      "struct S"
    );
  }

  #[test]
  fn interface_version_strictness_is_parameterized() {
    let dts = "/** @togi-interface 1 */";
    assert_eq!(interface_version(dts, true), Some(1));
    assert_eq!(interface_version(dts, false), Some(1));
    assert_eq!(interface_version("/** @togi-interface 1x */", true), None);
    assert_eq!(
      interface_version("/** @togi-interface 1x */", false),
      Some(1)
    );
    assert_eq!(interface_version("/** @togi-interface 1.5 */", true), None);
    assert_eq!(
      interface_version("export declare function f(): void;", true),
      None
    );
    assert_eq!(
      interface_version("export declare function f(): void;", false),
      None
    );
  }

  #[test]
  fn tag_bodies_skip_the_header_and_longer_identifiers() {
    let dts = "/** @togi-interface 1 */\n\
      /** @togi fn f(x: Int) -> Int */\nexport function f(x: number): number;\n\
      /** @togiverse */\n\
      /**\n * @togi #[derive(Eq)] struct S { x: Int }\n */\n";
    assert_eq!(togi_tag_bodies(dts), vec![
      "fn f(x: Int) -> Int",
      "#[derive(Eq)] struct S { x: Int }",
    ]);
    assert_eq!(fn_tag_signatures(dts), vec!["fn f(x: Int) -> Int"]);
    assert_eq!(tag_signatures(dts, "struct"), vec![
      "#[derive(Eq)] struct S { x: Int }"
    ]);
  }

  #[test]
  fn has_togi_tags_only_comment_anchored_signatures() {
    assert!(has_togi_tags("/** @togi fn f() -> Int */"));
    assert!(!has_togi_tags("Compiled with @togi.\n"));
    assert!(!has_togi_tags("/** @togi is great */"));
    assert!(!has_togi_tags("/** @togi-interface 1 */"));
    assert!(has_togi_tags(
      "/**\n * @togi #[derive(Eq)] struct S { x: Int }\n */"
    ));
  }

  #[test]
  fn decl_name_skips_attributes_and_reports_the_rest() {
    assert_eq!(
      decl_name_and_rest("#[derive(Eq)] struct Point<T> { x: T }"),
      Some(("Point", "<T> { x: T }"))
    );
    assert_eq!(decl_name_and_rest("fn "), None);
  }
}
