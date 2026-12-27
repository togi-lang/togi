//! The summary in an interface tag (ADR-0028).
//!
//! It is an attribute before the signature, so a reader that does not
//! know it skips it like any other attribute:
//!
//! ```text
//! @togi #[retention(kept: 0; result.inner: 0.inner; result.*..: outside)] fn wrap(…) -> …
//! ```
//!
//! Parameters are written by index. In a path, `.name` is a field, `.*`
//! any element, and a final `..` everything below. Bytes of a field name
//! that are not alphanumeric, `_` or `$` are written as `%` and two
//! hexadecimal digits, so no name can end the attribute, the comment or
//! the line.

use std::fmt::Write as _;

use super::{
  ResultShare,
  RetentionSummary,
  path::{PathStep, ShareSource, Shares, ValuePath},
};

const OPEN: &str = "#[retention(";
const CLOSE: &str = ")]";
const OUTSIDE: &str = "outside";
const RESULT: &str = "result";

/// The attribute that spells `summary`.
pub(super) fn write(summary: &RetentionSummary) -> String {
  let mut parts = Vec::new();
  let kept: Vec<String> = (0 .. summary.param_count())
    .filter(|index| summary.is_kept(*index))
    .map(|index| index.to_string())
    .collect();
  if !kept.is_empty() {
    parts.push(format!("kept: {}", kept.join(", ")));
  }
  for ResultShare { result, source } in summary.shares() {
    let source = match source {
      ShareSource::Param { index, path } => write_path(&index.to_string(), path),
      ShareSource::Outside => OUTSIDE.to_owned(),
    };
    parts.push(format!("{}: {source}", write_path(RESULT, result)));
  }
  format!("{OPEN}{}{CLOSE}", parts.join("; "))
}

fn write_path(root: &str, path: &ValuePath) -> String {
  let mut out = root.to_owned();
  for step in &path.steps {
    out.push('.');
    match step {
      PathStep::Element => out.push('*'),
      PathStep::Field(name) if name.is_empty() => out.push('%'),
      PathStep::Field(name) =>
        for byte in name.bytes() {
          if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') {
            out.push(char::from(byte));
          } else {
            let _ = write!(out, "%{byte:02X}");
          }
        },
    }
  }
  if path.below {
    out.push_str("..");
  }
  out
}

/// The summary written before the signature of a function with `params`
/// parameters; `None` when there is none or it cannot be read.
pub(super) fn read(signature: &str, params: usize) -> Option<RetentionSummary> {
  // Like every reader of these tags, skip whole attributes up to `fn`.
  let mut rest = signature.trim_start();
  let text = loop {
    let end = rest.strip_prefix("#[").and_then(|_| rest.find(']'))?;
    let (attribute, after) = rest.split_at(end + 1);
    if let Some(text) = attribute.strip_prefix(OPEN) {
      break text.strip_suffix(CLOSE)?;
    }
    rest = after.trim_start();
  };
  let mut kept = vec![false; params];
  let mut shares = Shares::default();
  for part in text
    .split(';')
    .map(str::trim)
    .filter(|part| !part.is_empty())
  {
    let (name, value) = part.split_once(':')?;
    let value = value.trim();
    if name == "kept" {
      for index in value.split(',') {
        *kept.get_mut(index.trim().parse::<usize>().ok()?)? = true;
      }
      continue;
    }
    let at = read_path(name.strip_prefix(RESULT)?)?;
    let source = if value == OUTSIDE {
      Shares::outside()
    } else {
      let split = value.find('.').unwrap_or(value.len());
      let index = value[.. split].parse::<usize>().ok()?;
      if index >= params {
        return None;
      }
      Shares::param(index, read_path(&value[split ..])?)
    };
    shares.extend(&source.stored_at(&at));
  }
  Some(RetentionSummary::new(kept, &shares))
}

fn read_path(text: &str) -> Option<ValuePath> {
  let (steps, below) = text
    .strip_suffix("..")
    .map_or((text, false), |steps| (steps, true));
  let mut path = ValuePath::root();
  if !steps.is_empty() {
    for step in steps.strip_prefix('.')?.split('.') {
      path = path.then(if step == "*" {
        PathStep::Element
      } else {
        PathStep::Field(read_name(step)?)
      });
    }
  }
  path.below |= below;
  Some(path)
}

fn read_name(text: &str) -> Option<String> {
  if text == "%" {
    return Some(String::new());
  }
  let mut bytes = Vec::new();
  let mut rest = text.as_bytes();
  while let [first, after @ ..] = rest {
    if *first == b'%' {
      let digits = std::str::from_utf8(after.get(.. 2)?).ok()?;
      bytes.push(u8::from_str_radix(digits, 16).ok()?);
      rest = &after[2 ..];
    } else {
      bytes.push(*first);
      rest = after;
    }
  }
  (!bytes.is_empty()).then(|| String::from_utf8(bytes).ok())?
}
