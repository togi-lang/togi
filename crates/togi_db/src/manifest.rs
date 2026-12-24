//! The single `package.json` manifest loader shared by the CLI, the
//! `.d.ts` extern check, and `sumu` lint.
//!
//! A leading byte-order mark is stripped before parsing: editors that
//! write one produce a readable `package.json`, so its settings are
//! honoured rather than silently dropped. The parsed document stays a
//! [`serde_json::Value`] because manifest fields are heterogeneous
//! (`exports` may be a string or a nested object, and so on); the
//! accessors below read the frozen `togi.*` keys verbatim.

use std::{
  fs,
  path::{Path, PathBuf},
};

/// Strips a leading byte-order mark, if present.
#[must_use]
pub fn strip_bom(text: &str) -> &str {
  text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Parses JSON text; `None` when invalid (or trailing content follows).
#[must_use]
pub fn parse_json(text: &str) -> Option<serde_json::Value> {
  parse_json_strict(text).ok()
}

/// Parses JSON text, reporting the parse error on failure.
///
/// # Errors
///
/// Returns the `serde_json` error rendered as a string on invalid JSON.
pub fn parse_json_strict(text: &str) -> Result<serde_json::Value, String> {
  serde_json::from_str(strip_bom(text)).map_err(|error| error.to_string())
}

/// A parsed `package.json`, or an unparsable one (first-readable-decides
/// still applies: such a manifest yields every default, never a search
/// further upward).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageManifest {
  value: Option<serde_json::Value>,
}

impl PackageManifest {
  /// Parses `package.json` text; unparsable text yields a manifest for
  /// which every accessor returns its default.
  #[must_use]
  pub fn from_text(text: &str) -> Self {
    Self {
      value: parse_json(text),
    }
  }

  /// Wraps an already-parsed JSON value.
  #[must_use]
  pub const fn from_value(value: serde_json::Value) -> Self {
    Self { value: Some(value) }
  }

  /// The parsed document, when the text was valid JSON.
  #[must_use]
  pub const fn value(&self) -> Option<&serde_json::Value> {
    self.value.as_ref()
  }

  /// Whether `"togi": { "strictContracts": true }` (ADR-0029); only the
  /// exact frozen key with the boolean value `true` counts.
  #[must_use]
  pub fn strict_contracts(&self) -> bool {
    self
      .value
      .as_ref()
      .and_then(|parsed| parsed.get("togi"))
      .and_then(|togi| togi.get("strictContracts"))
      .is_some_and(|value| value.as_bool() == Some(true))
  }

  /// The effective `noStd` mode (ADR-0014): an explicit boolean
  /// `togi.noStd` wins both ways; without one, a package is a library
  /// — and defaults to `no_std` — exactly when the document has an
  /// `exports` key and no `bin` key; every other shape (including
  /// unparsable text) is an application and defaults to `std`. A
  /// non-boolean `togi.noStd` reads as absent.
  #[must_use]
  pub fn no_std(&self) -> bool {
    let Some(parsed) = self.value.as_ref() else {
      return false;
    };
    if let Some(explicit) = parsed
      .get("togi")
      .and_then(|togi| togi.get("noStd"))
      .and_then(serde_json::Value::as_bool)
    {
      return explicit;
    }
    parsed.get("exports").is_some() && parsed.get("bin").is_none()
  }

  /// The `togi.pureFunctions` list (ADR-0016): only an array of strings
  /// counts, every other shape reads as no list.
  #[must_use]
  pub fn pure_functions(&self) -> Vec<String> {
    match self
      .value
      .as_ref()
      .and_then(|parsed| parsed.get("togi"))
      .and_then(|togi| togi.get("pureFunctions"))
    {
      Some(serde_json::Value::Array(items)) => items
        .iter()
        .filter_map(|item| item.as_str().map(ToOwned::to_owned))
        .collect(),
      _ => Vec::new(),
    }
  }

  /// The declared `"type"`, when it is a string.
  #[must_use]
  pub fn package_type(&self) -> Option<String> {
    self
      .value
      .as_ref()?
      .get("type")?
      .as_str()
      .map(ToOwned::to_owned)
  }

  /// Whether `togi.returnArrays` is the exact string `"JsArray"`; every
  /// other shape keeps the ADR-0024 default. The value governs array
  /// and map returns alike.
  #[must_use]
  pub fn return_arrays_live(&self) -> bool {
    self
      .value
      .as_ref()
      .and_then(|parsed| parsed.get("togi"))
      .and_then(|togi| togi.get("returnArrays"))
      .and_then(serde_json::Value::as_str)
      == Some("JsArray")
  }
}

/// The nearest readable `package.json` at or above `path` (a file path,
/// or a package directory).
///
/// The first readable file decides: unparsable text yields a manifest
/// whose accessors all return their defaults, and the search never
/// continues upward. `None` when no readable manifest exists at or
/// above `path`.
#[must_use]
pub fn nearest_package_json(path: &Path) -> Option<PackageManifest> {
  let start: PathBuf = if path.is_dir() {
    path.to_path_buf()
  } else {
    path
      .parent()
      .map_or_else(|| Path::new(".").to_path_buf(), Path::to_path_buf)
  };
  for dir in start.ancestors() {
    if let Ok(text) = fs::read_to_string(dir.join("package.json")) {
      return Some(PackageManifest::from_text(&text));
    }
  }
  None
}

#[cfg(test)]
mod tests {
  use super::{PackageManifest, nearest_package_json, parse_json_strict, strip_bom};

  #[test]
  fn strict_parse_strips_bom_and_reports_errors() {
    assert_eq!(strip_bom("\u{feff}{}"), "{}");
    assert_eq!(strip_bom("{}"), "{}");
    assert!(parse_json_strict("\u{feff}{\"a\":1}").is_ok());
    assert!(parse_json_strict("not json").is_err());
    assert!(parse_json_strict("{\"a\":1} trailing").is_err());
  }

  #[test]
  fn bom_manifests_are_honoured_by_every_accessor() {
    let bom = "\u{feff}";
    assert!(
      PackageManifest::from_text(&format!("{bom}{{\"togi\":{{\"strictContracts\":true}}}}"))
        .strict_contracts()
    );
    assert!(PackageManifest::from_text(&format!("{bom}{{\"togi\":{{\"noStd\":true}}}}")).no_std());
    assert!(
      PackageManifest::from_text(&format!("{bom}{{\"name\":\"lib\",\"exports\":{{}}}}")).no_std()
    );
    assert_eq!(
      PackageManifest::from_text(&format!("{bom}{{\"togi\":{{\"pureFunctions\":[\"f\"]}}}}"))
        .pure_functions(),
      ["f"]
    );
    assert_eq!(
      PackageManifest::from_text(&format!("{bom}{{\"type\":\"module\"}}")).package_type(),
      Some("module".to_owned())
    );
    assert!(
      PackageManifest::from_text(&format!(
        "{bom}{{\"togi\":{{\"returnArrays\":\"JsArray\"}}}}"
      ))
      .return_arrays_live()
    );
  }

  #[test]
  fn unparsable_manifest_yields_every_default() {
    let manifest = PackageManifest::from_text("not json");
    assert!(!manifest.strict_contracts());
    assert!(!manifest.no_std());
    assert_eq!(manifest.pure_functions(), Vec::<String>::new());
    assert_eq!(manifest.package_type(), None);
    assert!(!manifest.return_arrays_live());
  }

  #[test]
  fn nearest_first_readable_decides_even_when_unparsable() {
    let root = std::env::temp_dir().join(format!("togi-db-manifest-{}", std::process::id()));
    let inner = root.join("inner");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&inner).expect("create temp manifest dirs");
    std::fs::write(
      root.join("package.json"),
      "{\"togi\":{\"strictContracts\":true}}",
    )
    .expect("write outer package.json");
    std::fs::write(inner.join("package.json"), "not json").expect("write inner package.json");
    let manifest =
      nearest_package_json(&inner.join("main.tg")).expect("the inner readable manifest decides");
    assert!(!manifest.strict_contracts());
    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn nearest_walks_up_until_a_readable_manifest() {
    let root = std::env::temp_dir().join(format!("togi-db-manifest-up-{}", std::process::id()));
    let inner = root.join("a").join("b");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&inner).expect("create temp manifest dirs");
    std::fs::write(
      root.join("package.json"),
      "{\"togi\":{\"strictContracts\":true}}",
    )
    .expect("write outer package.json");
    let manifest =
      nearest_package_json(&inner).expect("the outer manifest decides for a directory path");
    assert!(manifest.strict_contracts());
    let _ = std::fs::remove_dir_all(&root);
  }
}
