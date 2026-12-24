use std::path::{Path, PathBuf};

use togi_db::{Db, Package};

/// The `compilerOptions.jsxImportSource` of the nearest
/// `tsconfig.json` walking up from the file, stopping at a
/// `node_modules` boundary (ADR-0018). Unlike `togi_codegen` this
/// returns `None` when no such config exists, so declaration
/// emission can fall back to a self-contained `unknown`.
/// `togi_dts` cannot depend on `togi_codegen`, so the walk and the
/// structural JSONC extraction are mirrored here.
pub(super) fn resolve_jsx_import_source(
  db: &dyn Db,
  package: Package,
  package_root: &str,
  file_path: &str,
) -> Option<String> {
  let path = Path::new(file_path);
  // A relative file path with no package root has no anchor to
  // walk up from; resolving it against the process cwd could pick
  // up an unrelated tsconfig.
  if !path.is_absolute() && package_root.is_empty() {
    return None;
  }
  let resolved = if path.is_absolute() {
    path.to_path_buf()
  } else {
    Path::new(package_root).join(path)
  };
  let start_dir = resolved
    .parent()
    .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
  for dir in start_dir.ancestors() {
    if dir.file_name().is_some_and(|name| name == "node_modules") {
      break;
    }
    let candidate = dir.join("tsconfig.json");
    if togi_db::external_is_file(db, package, togi_db::external::path_key(&candidate)) {
      let mut visited = std::collections::BTreeSet::new();
      return resolve_source_chain(db, package, &candidate, &mut visited, 0)
        .map(|source| source.trim_end_matches('/').to_owned())
        .filter(|source| !source.is_empty());
    }
  }
  None
}

fn resolve_extends_path(
  db: &dyn Db,
  package: Package,
  from_config: &Path,
  extends: &str,
) -> Option<PathBuf> {
  if !extends.starts_with('.') && !Path::new(extends).is_absolute() {
    return None;
  }
  let base_dir = from_config.parent()?;
  let raw = base_dir.join(extends);
  if togi_db::external_is_file(db, package, togi_db::external::path_key(&raw)) {
    return Some(raw);
  }
  let with_json = base_dir.join(format!("{extends}.json"));
  if togi_db::external_is_file(db, package, togi_db::external::path_key(&with_json)) {
    return Some(with_json);
  }
  let dir_tsconfig = raw.join("tsconfig.json");
  if togi_db::external_is_file(db, package, togi_db::external::path_key(&dir_tsconfig)) {
    return Some(dir_tsconfig);
  }
  None
}

fn resolve_source_chain(
  db: &dyn Db,
  package: Package,
  config_path: &Path,
  visited: &mut std::collections::BTreeSet<PathBuf>,
  depth: usize,
) -> Option<String> {
  if depth >= 16 {
    return None;
  }
  let key = std::fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_path_buf());
  if !visited.insert(key) {
    return None;
  }
  let text = togi_db::external_text(db, package, togi_db::external::path_key(config_path))?;
  let (source, extends) = extract_jsx_import_source_and_extends(&text);
  if source.is_some() {
    return source;
  }
  let parent = resolve_extends_path(db, package, config_path, extends.as_deref()?)?;
  resolve_source_chain(db, package, &parent, visited, depth + 1)
}

/// The module specifier `JSX` should be imported from for a raw
/// `jsxImportSource` value: `solid-js` exports `JSX` from its root,
/// other runtimes from their `<source>/jsx-runtime` entry.
pub(super) fn jsx_module_specifier(source: &str) -> String {
  let source = source.trim_end_matches('/');
  if source == "solid-js" {
    source.to_owned()
  } else {
    format!("{source}/jsx-runtime")
  }
}

/// Extracts `compilerOptions.jsxImportSource` and top-level `extends`
/// from `tsconfig.json` text by parsing its structure (JSONC:
/// comments and trailing commas tolerated), so a `"jsxImportSource"`
/// occurring inside a string value elsewhere is never mistaken for
/// the key.
fn extract_jsx_import_source_and_extends(text: &str) -> (Option<String>, Option<String>) {
  let Some(root) = parse_jsonc(text) else {
    return (None, None);
  };
  let extends = root
    .get("extends")
    .and_then(serde_json::Value::as_str)
    .filter(|value| !value.trim().is_empty())
    .map(ToOwned::to_owned);
  let source = root
    .get("compilerOptions")
    .and_then(|options| options.get("jsxImportSource"))
    .and_then(serde_json::Value::as_str)
    .filter(|value| !value.trim().is_empty())
    .map(ToOwned::to_owned);
  (source, extends)
}

/// Parses JSONC text (comments and trailing commas tolerated);
/// anything else malformed is `None`. Every other loose-JSON
/// extension stays off, so malformed input keeps yielding `None`
/// instead of being silently accepted.
const PARSE_OPTIONS: jsonc_parser::ParseOptions = jsonc_parser::ParseOptions {
  allow_comments: true,
  allow_loose_object_property_names: false,
  allow_trailing_commas: true,
  allow_missing_commas: false,
  allow_single_quoted_strings: false,
  allow_hexadecimal_numbers: false,
  allow_unary_plus_numbers: false,
  allow_bare_decimal_point_numbers: false,
  allow_non_finite_numbers: false,
  allow_extended_string_escapes: false,
};

fn parse_jsonc(text: &str) -> Option<serde_json::Value> {
  jsonc_parser::parse_to_serde_value(text, &PARSE_OPTIONS).ok()
}

#[cfg(test)]
mod tests {
  use togi_db::{Database, Package};

  use super::resolve_jsx_import_source;

  #[test]
  fn resolve_jsx_import_source_follows_extends() {
    let dir = std::env::temp_dir().join(format!("togi-dts-extends-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("app/src")).unwrap();
    std::fs::write(
      dir.join("tsconfig.base.json"),
      "{ \"compilerOptions\": { \"jsxImportSource\": \"hono/jsx\" } }\n",
    )
    .unwrap();
    std::fs::write(
      dir.join("app/tsconfig.json"),
      "{ \"extends\": \"../tsconfig.base\" }\n",
    )
    .unwrap();
    let app_root = dir.join("app").to_string_lossy().into_owned();
    let db = Database::default();
    let package = Package::new(&db, app_root.clone(), Vec::new());
    assert_eq!(
      resolve_jsx_import_source(&db, package, &app_root, "src/view.tgx").as_deref(),
      Some("hono/jsx")
    );
    let _ = std::fs::remove_dir_all(&dir);
  }
}
