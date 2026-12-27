//! Which files in an output directory togi wrote.
//!
//! A build replaces and removes files by name, and in place those names
//! sit among the user's own files. So an existing file is only touched
//! when its contents show that togi wrote it. The evidence is what every
//! build has always emitted, so output of an older togi is recognized
//! and the emitted bytes do not change (ADR-0033):
//!
//! - `<stem>.js.map` / `<stem>.jsx.map`: a source map whose only source
//!   is `<stem>.tg` or `<stem>.tgx`.
//! - `<stem>.d.ts`: starts with the `@togi-interface` header (ADR-0028).
//! - `<stem>.js` / `<stem>.jsx`: ends with the `sourceMappingURL` comment
//!   naming its own map, and that map is togi's. Other compilers write
//!   the same comment, so the comment alone proves nothing. When the map
//!   is gone, togi's `<stem>.d.ts` stands in for it.
//! - `package.json`: exactly the text [`manifest_text`] renders.

use std::{fs, path::Path};

/// The emitted `package.json` text.
pub fn manifest_text(module_type: bool, side_effects: &serde_json::Value) -> String {
  let type_field = if module_type {
    "\"type\":\"module\","
  } else {
    ""
  };
  format!("{{{type_field}\"sideEffects\":{side_effects}}}\n")
}

/// Whether the file at `path` is a regular file togi wrote.
///
/// Anything that cannot be read as text is not togi's, and neither is a
/// symbolic link: a build never creates one.
pub fn is_togi_output(path: &Path) -> bool {
  let Some(text) = read_regular(path) else {
    return false;
  };
  let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
    return false;
  };
  if name == "package.json" {
    return is_manifest(&text);
  }
  if let Some(stem) = name.strip_suffix(".d.ts") {
    return !stem.is_empty() && is_declaration(&text);
  }
  for ext in ["js", "jsx"] {
    if let Some(stem) = name.strip_suffix(&format!(".{ext}.map")) {
      return is_source_map(&text, stem);
    }
    if let Some(stem) = name.strip_suffix(&format!(".{ext}")) {
      let map_name = format!("{name}.map");
      if text.trim_end().lines().next_back() != Some(&format!("//# sourceMappingURL={map_name}")) {
        return false;
      }
      let map_path = path.with_file_name(map_name);
      return if fs::symlink_metadata(&map_path).is_ok() {
        read_regular(&map_path).is_some_and(|map| is_source_map(&map, stem))
      } else {
        read_regular(&path.with_file_name(format!("{stem}.d.ts")))
          .is_some_and(|text| is_declaration(&text))
      };
    }
  }
  false
}

fn read_regular(path: &Path) -> Option<String> {
  let metadata = fs::symlink_metadata(path).ok()?;
  if !metadata.is_file() {
    return None;
  }
  fs::read_to_string(path).ok()
}

fn is_declaration(text: &str) -> bool {
  text.starts_with("/** @togi-interface ")
}

fn is_source_map(text: &str, stem: &str) -> bool {
  let Ok(map) = serde_json::from_str::<serde_json::Value>(text) else {
    return false;
  };
  let Some([source]) = map
    .get("sources")
    .and_then(serde_json::Value::as_array)
    .map(Vec::as_slice)
  else {
    return false;
  };
  let base = source
    .as_str()
    .and_then(|source| source.rsplit(['/', '\\']).next());
  base.is_some_and(|base| base == format!("{stem}.tg") || base == format!("{stem}.tgx"))
}

fn is_manifest(text: &str) -> bool {
  let Ok(manifest) = serde_json::from_str::<serde_json::Value>(text) else {
    return false;
  };
  manifest.get("sideEffects").is_some_and(|side_effects| {
    [false, true]
      .into_iter()
      .any(|module_type| text == manifest_text(module_type, side_effects))
  })
}
