use std::path::{Component, Path, PathBuf};

/// The nearest ancestor of `start` (inclusive) containing a
/// `node_modules` directory, or `start` itself.
pub(super) fn nearest_node_modules_root(start: &Path) -> PathBuf {
  let mut current: Option<&Path> = Some(start);
  while let Some(dir) = current {
    if dir.join("node_modules").is_dir() {
      return dir.to_path_buf();
    }
    current = dir.parent();
  }
  start.to_path_buf()
}

pub(super) fn absolutize(path: &Path) -> PathBuf {
  if path.is_absolute() {
    normalize_path(path)
  } else {
    normalize_path(
      &std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(path),
    )
  }
}

/// Folds `.`/`..` components lexically (no filesystem access).
pub(super) fn normalize_path(path: &Path) -> PathBuf {
  let mut absolute = false;
  let mut parts: Vec<std::ffi::OsString> = Vec::new();
  for component in path.components() {
    match component {
      Component::RootDir | Component::Prefix(_) => {
        absolute = true;
      },
      Component::ParentDir =>
        if matches!(parts.last(), Some(last) if last != "..") {
          parts.pop();
        } else if !absolute {
          parts.push(std::ffi::OsString::from(".."));
        },
      Component::CurDir => {},
      Component::Normal(part) => parts.push(part.to_owned()),
    }
  }
  let mut out = if absolute {
    PathBuf::from("/")
  } else {
    PathBuf::new()
  };
  out.extend(parts);
  if out.as_os_str().is_empty() {
    out.push(".");
  }
  out
}

pub(super) fn is_ident(name: &str) -> bool {
  let mut chars = name.chars();
  chars.next().is_some_and(|first| {
    (first.is_alphabetic() || first == '_' || first == '$')
      && chars.all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
  })
}

pub(super) fn key_text(name: &str) -> String {
  // The shared record-key spelling (`crate::ts_render`); kept as
  // this module's entry point for its existing callers.
  crate::ts_render::ts_record_key(name)
}

/// A double-quoted, escaped string literal.
pub(super) fn quote_string(text: &str) -> String {
  let mut out = String::from("\"");
  for ch in text.chars() {
    match ch {
      '"' => out.push_str("\\\""),
      '\\' => out.push_str("\\\\"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      ch if ch.is_control() => {
        use std::fmt::Write as _;
        let _ = write!(out, "\\u{:04x}", u32::from(ch));
      },
      ch => out.push(ch),
    }
  }
  out.push('"');
  out
}

pub(super) fn escape_template(text: &str) -> String {
  let mut out = String::new();
  let mut chars = text.chars().peekable();
  while let Some(ch) = chars.next() {
    match ch {
      '\\' => out.push_str("\\\\"),
      '`' => out.push_str("\\`"),
      '$' if chars.peek() == Some(&'{') => out.push_str("\\$"),
      ch => out.push(ch),
    }
  }
  out
}

pub(super) fn generics_decl(names: &[String]) -> String {
  if names.is_empty() {
    String::new()
  } else {
    format!("<{}>", names.join(", "))
  }
}

/// The quoted name in a `Cannot find name 'x'` style message.
pub(super) fn quoted_name(message: &str) -> Option<&str> {
  let start = message.find('\'')? + 1;
  let rest = &message[start ..];
  let end = rest.find('\'')?;
  Some(&rest[.. end])
}
