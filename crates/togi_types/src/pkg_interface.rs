//! Bare npm package `@togi` interface loading (ADR-0028).
//!
//! Resolves a bare specifier against `node_modules` walking up from
//! the package root, reads the resolved `.d.ts`, and when it carries
//! a supported `/** @togi-interface N */` header (the current version
//! and the one before, ADR-0028), turns its `@togi fn …` tags into
//! real function types (parameters, return, effect row) instead of
//! the interim `Extern` hole. A `.d.ts` whose `@togi` tags survive
//! but whose header is gone (stripped by a tool) or unreadably new
//! falls back to plain `.d.ts` projection with a one-time upgrade
//! warning naming the restore. Self-contained (no `togi_dts`
//! dependency, which would cycle) reading `package.json` as a
//! [`serde_json::Value`].

use std::{
  collections::{BTreeMap, BTreeSet},
  path::{Path, PathBuf},
};

use serde_json::Value as Json;
use togi_db::{Db, Package, external_is_file, external_text};

use crate::ty::{DeclKey, EffectApp, EffectRow, Type};

/// The interface-format version this crate understands: the current
/// version and the one before it (ADR-0028 reads "the current one
/// and the one before", the same pairing ADR-0027 uses for emit).
pub const SUPPORTED_INTERFACE_VERSION: u32 = 1;

/// The previous interface-format version, still read precisely.
pub const PREVIOUS_INTERFACE_VERSION: u32 = 0;

/// The tracked-external context for filesystem reads: `Some` routes
/// through the `togi_db` extern queries (cached per `Package` epoch);
/// `None` is the path-only form ([`resolved_dts_in`]) with no
/// `Db`/`Package`, which reads directly.
type ExtCtx<'a> = Option<(&'a dyn Db, Package)>;

fn ext_text(ctx: ExtCtx<'_>, path: &Path) -> Option<String> {
  match ctx {
    Some((db, package)) => external_text(db, package, togi_db::external::path_key(path)),
    None => std::fs::read_to_string(path).ok(),
  }
}

fn ext_is_file(ctx: ExtCtx<'_>, path: &Path) -> bool {
  match ctx {
    Some((db, package)) => external_is_file(db, package, togi_db::external::path_key(path)),
    None => path.is_file(),
  }
}

// ---------- package.json value ----------

/// Parses `package.json` text. Malformed (including >128-deep or
/// trailing-comma) manifests yield `None`, which callers treat as
/// "no manifest" (direct-path/`index.d.ts` fallback), exactly as an
/// unreadable file does. Duplicate keys keep the last value, as
/// `serde_json` (and Node) parse them.
fn parse_json(text: &str) -> Option<Json> {
  serde_json::from_str(text).ok()
}

// ---------- package resolution ----------
/// Splits a bare specifier into (package, subpath): `pkg` →
/// (`pkg`, ""), `pkg/a/b` → (`pkg`, "a/b"), `@s/pkg/x` →
/// (`@s/pkg`, "x"). `None` for relative/absolute specifiers.
#[must_use]
pub fn split_bare(specifier: &str) -> Option<(String, String)> {
  if specifier.is_empty()
    || specifier.starts_with("./")
    || specifier.starts_with("../")
    || specifier.starts_with('/')
    || specifier == "."
    || specifier == ".."
  {
    return None;
  }
  let segs: Vec<&str> = specifier.split('/').collect();
  if segs.first().is_some_and(|f| f.starts_with('@')) {
    if segs.len() < 2 || segs[1].is_empty() || segs[0].len() < 2 {
      return None;
    }
    Some((format!("{}/{}", segs[0], segs[1]), segs[2 ..].join("/")))
  } else {
    if segs.first().is_none_or(|f| f.is_empty()) {
      return None;
    }
    Some((segs[0].to_owned(), segs[1 ..].join("/")))
  }
}

fn find_pkg_dir(root: &str, pkg: &str, ctx: ExtCtx<'_>) -> Option<PathBuf> {
  if root.is_empty() {
    return None;
  }
  let base = Path::new(root);
  for anc in base.ancestors() {
    let cand = anc.join("node_modules").join(pkg);
    if ext_is_file(ctx, &cand.join("package.json")) || cand.is_dir() {
      return Some(cand);
    }
  }
  None
}

/// Whether `key` (an `exports` key like `./dist/*`) matches `sub`
/// (`./dist/secret.js`), returning the `*` capture if a pattern.
enum ExportMatch {
  Exact,
  Star(String),
}

fn match_export_key(key: &str, sub: &str) -> Option<ExportMatch> {
  if let Some(star) = key.find('*') {
    let (pre, suf) = (&key[.. star], &key[star + 1 ..]);
    if sub.len() >= pre.len() + suf.len() && sub.starts_with(pre) && sub.ends_with(suf) {
      return Some(ExportMatch::Star(
        sub[pre.len() .. sub.len() - suf.len()].to_owned(),
      ));
    }
    None
  } else if key == sub {
    Some(ExportMatch::Exact)
  } else {
    None
  }
}

fn cond_strings(value: &Json, out: &mut Vec<String>) {
  cond_strings_with(
    value,
    &["types", "typings", "import", "default", "require"],
    out,
  );
}

fn cond_strings_with(value: &Json, preferred: &[&str], out: &mut Vec<String>) {
  match value {
    Json::String(s) => out.push(s.clone()),
    Json::Array(items) =>
      for item in items {
        cond_strings_with(item, preferred, out);
      },
    Json::Object(entries) => {
      for key in preferred {
        if let Some(v) = entries.get(*key) {
          let before = out.len();
          cond_strings_with(v, preferred, out);
          if out.len() > before {
            return;
          }
        }
      }
      for (_, v) in entries {
        cond_strings_with(v, preferred, out);
      }
    },
    _ => {},
  }
}

fn is_dts_path(path: &Path) -> bool {
  let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
    return false;
  };
  name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts")
}

fn add_candidate(cands: &mut Vec<PathBuf>, pkg_dir: &Path, rel: &str) {
  let rel = rel.strip_prefix("./").unwrap_or(rel);
  if rel.is_empty() {
    return;
  }
  let path = pkg_dir.join(rel);
  if is_dts_path(&path) {
    cands.push(path);
    return;
  }
  let name = path
    .file_name()
    .and_then(|n| n.to_str())
    .unwrap_or_default();
  match path.extension().and_then(|e| e.to_str()) {
    Some("js") => {
      cands.push(path.with_extension("d.ts"));
    },
    Some("mjs") => {
      cands.push(path.with_extension("d.mts"));
      cands.push(path.with_extension("d.ts"));
    },
    Some("cjs") => {
      cands.push(path.with_extension("d.cts"));
      cands.push(path.with_extension("d.ts"));
    },
    _ if !name.contains('.') => {
      cands.push(path.with_extension("d.ts"));
      cands.push(path.with_extension("d.mts"));
      cands.push(path.with_extension("d.cts"));
      cands.push(path.join("index.d.ts"));
      cands.push(path.join("index.d.mts"));
      cands.push(path.join("index.d.cts"));
    },
    _ => {},
  }
}

/// Resolves the `.d.ts` for `sub` under `pkg_dir` per `package.json`
/// `exports` (`.`/`./sub`, string or condition object, `*` patterns),
/// falling back to `types`/`typings`. First existing declaration file
/// wins. When `exports` is present and does not match `sub`, there is
/// no fallback to direct-path / `index.d.ts` resolution (the exports
/// boundary).
fn resolve_dts(
  pkg_dir: &Path,
  pkg_json: Option<&Json>,
  sub: &str,
  ctx: ExtCtx<'_>,
) -> Option<PathBuf> {
  dts_candidates(pkg_dir, pkg_json, sub)
    .into_iter()
    .find(|p| ext_is_file(ctx, p) && is_dts_path(p))
}

/// The `.d.ts` path for `sub` under `pkg_dir`.
///
/// This is the first existing declaration candidate in the order
/// this crate resolves bare packages (see [`resolve_dts`]), or
/// `None` when no candidate exists. It is the path-based form for
/// callers holding only a package directory and its parsed
/// `package.json` (for example the lockfile, which hashes exactly
/// the file returned here) rather than a `Db`/`Package`.
/// `pkg_json` is `None` for a missing or unreadable manifest, which
/// falls back to the conventional direct-path/`index.d.ts`
/// candidates.
#[must_use]
pub fn resolved_dts_in(
  pkg_dir: &Path,
  pkg_json: Option<&serde_json::Value>,
  sub: &str,
) -> Option<PathBuf> {
  resolve_dts(pkg_dir, pkg_json, sub, None)
}

/// The ordered `.d.ts` candidates for `sub` (see [`resolve_dts`]);
/// empty when `exports` is present and does not match `sub`.
fn dts_candidates(pkg_dir: &Path, pkg_json: Option<&Json>, sub: &str) -> Vec<PathBuf> {
  let mut cands: Vec<PathBuf> = Vec::new();
  let key = if sub.is_empty() {
    ".".to_owned()
  } else {
    format!("./{sub}")
  };
  if let Some(json) = pkg_json {
    let mut has_exports = false;
    let mut exports_matched = false;
    match json.get("exports") {
      Some(Json::String(s)) => {
        has_exports = true;
        if sub.is_empty() {
          exports_matched = true;
          add_candidate(&mut cands, pkg_dir, s);
        }
      },
      Some(Json::Object(entries)) => {
        has_exports = true;
        // Conditional-exports shorthand (Node): keys not starting with
        // `.` are conditions for the package root `"."` only.
        if !entries.is_empty() && entries.iter().all(|(k, _)| !k.starts_with('.')) {
          if sub.is_empty() {
            exports_matched = true;
            let whole = Json::Object(entries.clone());
            let mut strings = Vec::new();
            cond_strings(&whole, &mut strings);
            for s in strings {
              add_candidate(&mut cands, pkg_dir, &s);
            }
          }
        } else {
          // Exact key first, then patterns in written order
          // (longest prefix wins, as in Node).
          let mut scored: Vec<(usize, &String, &Json, ExportMatch)> = Vec::new();
          for (k, v) in entries {
            if let Some(cap) = match_export_key(k, &key) {
              let score = k.find('*').unwrap_or(k.len());
              scored.push((score, k, v, cap));
            }
          }
          exports_matched = !scored.is_empty();
          scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.len().cmp(&a.1.len())));
          for (_, _, v, cap) in scored {
            let mut strings = Vec::new();
            cond_strings(v, &mut strings);
            for s in strings {
              let s = match &cap {
                ExportMatch::Star(c) if s.contains('*') => s.replace('*', c),
                _ => s,
              };
              add_candidate(&mut cands, pkg_dir, &s);
            }
          }
        }
      },
      Some(Json::Array(items)) => {
        has_exports = true;
        if sub.is_empty() {
          exports_matched = true;
          for item in items {
            let mut strings = Vec::new();
            cond_strings(item, &mut strings);
            for s in strings {
              add_candidate(&mut cands, pkg_dir, &s);
            }
          }
        }
      },
      Some(_) => {
        has_exports = true;
      },
      None => {},
    }
    if has_exports && !exports_matched {
      return Vec::new();
    }
    if sub.is_empty() {
      for field in ["types", "typings"] {
        if let Some(s) = json.get(field).and_then(Json::as_str) {
          add_candidate(&mut cands, pkg_dir, s);
        }
      }
    }
    if has_exports {
      return cands;
    }
  }
  if sub.is_empty() {
    add_candidate(&mut cands, pkg_dir, "index.d.ts");
    add_candidate(&mut cands, pkg_dir, "dist/index.d.ts");
  } else {
    add_candidate(&mut cands, pkg_dir, &format!("./{sub}"));
  }
  cands
}

/// The function type of `imported` from bare package `specifier`,
/// when its `.d.ts` carries a supported `@togi` interface.
///
/// `None` (the interim `Extern` fallback) for uninstalled packages,
/// non-togi `.d.ts` files, and non-function exports. A `.d.ts` that
/// still carries `@togi` tags but no readable version — the header
/// stripped by a tool, or a newer format than this build reads —
/// also falls back, after a one-time warning that an upgrade
/// restores the precise togi types (ADR-0028).
#[must_use]
pub fn bare_pkg_fn_type(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  imported: &str,
) -> Option<Type> {
  bare_pkg_fn_type_with_origin(db, package, specifier, imported).map(|(ty, _dts)| ty)
}

/// The `.d.ts` file `specifier` resolves to for `package`, if any.
///
/// Uses the same `exports`/`types`/direct-path resolution
/// [`bare_pkg_fn_type`] uses, so callers can attribute a tag to the
/// file this specifier (including its subpath) actually resolved to
/// instead of scanning the whole package.
#[must_use]
pub fn bare_pkg_resolved_dts(db: &dyn Db, package: Package, specifier: &str) -> Option<PathBuf> {
  let ctx = Some((db, package));
  let (pkg, sub) = split_bare(specifier)?;
  let pkg_dir = find_pkg_dir(package.root(db), &pkg, ctx)?;
  let pkg_json = fs_read_json(ctx, &pkg_dir.join("package.json"));
  resolve_dts(&pkg_dir, pkg_json.as_ref(), &sub, ctx)
}

/// Like [`bare_pkg_fn_type`], but also returns its `.d.ts` path.
///
/// Callers can name that file (not merely the package) as the tag's
/// provenance. For a specifier with a subpath this is the subpath
/// entry's `.d.ts`, even when another entrypoint of the same package
/// tags a fn of the same name.
#[must_use]
pub fn bare_pkg_fn_type_with_origin(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  imported: &str,
) -> Option<(Type, PathBuf)> {
  let (pkg, dts, text) = bare_pkg_interface_text(db, package, specifier)?;
  let module_key = format!("node_modules/{pkg}");
  for sig in fn_tag_signatures(&text) {
    if let Some(ty) = parse_fn_signature(&sig, &module_key) {
      // parse_fn_signature extracts the name; compare via helper
      if fn_signature_name(&sig).as_deref() == Some(imported) {
        return Some((ty, dts));
      }
    }
  }
  None
}

/// The module key a bare package's declarations are nominal under
/// (`node_modules/<pkg>`, the same key [`parse_type`] uses for names
/// inside the package's own `@togi` signatures).
#[must_use]
pub fn bare_pkg_module_key(specifier: &str) -> Option<String> {
  let (pkg, _sub) = split_bare(specifier)?;
  Some(format!("node_modules/{pkg}"))
}

/// The fields of a bare-package struct/variant declaration:
/// `(name, type)` in declaration order; `None` name for a bare
/// field type.
pub type BarePkgFields = Vec<(Option<String>, Type)>;

/// A struct or enum declaration recovered from a bare package's
/// `@togi struct` / `@togi enum` tags, with typed fields.
#[derive(Clone, Debug)]
pub enum BarePkgTypeDecl {
  /// `struct Name<…> { … }` (or a newtype `(T)` / unit).
  Struct {
    /// Generic parameter names, in order.
    generics: Vec<String>,
    /// Fields in declaration order.
    fields: BarePkgFields,
  },
  /// `enum Name<…> { … }`.
  Enum {
    /// The discriminant key (`#[tag('…')]`, else `type`).
    tag: String,
    /// Generic parameter names, in order.
    generics: Vec<String>,
    /// Variants in declaration order: `(name, fields)`.
    variants: Vec<(String, BarePkgFields)>,
  },
}

/// The struct/enum declaration `specifier` exports as `imported`
/// from its `@togi` interface tags, if any.
///
/// `None` for uninstalled packages, non-togi `.d.ts` files,
/// unreadable interface versions (with the one-time upgrade
/// warning, as for functions), and non-struct/enum exports.
#[must_use]
pub fn bare_pkg_type_decl(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  imported: &str,
) -> Option<BarePkgTypeDecl> {
  let (pkg, _dts, text) = bare_pkg_interface_text(db, package, specifier)?;
  let module_key = format!("node_modules/{pkg}");
  for sig in tag_signatures(&text, "struct") {
    if let Some((name, decl)) = parse_struct_tag(&sig, &module_key)
      && name == imported
    {
      return Some(decl);
    }
  }
  for sig in tag_signatures(&text, "enum") {
    if let Some((name, decl)) = parse_enum_tag(&sig, &module_key)
      && name == imported
    {
      return Some(decl);
    }
  }
  None
}

/// The resolved `@togi` interface text of `specifier`: `(package,
/// .d.ts path, text)`. `None` when no readable supported interface
/// resolves (uninstalled, non-togi, or an unreadable version, which
/// warns once as in [`bare_pkg_fn_type_with_origin`]).
fn bare_pkg_interface_text(
  db: &dyn Db,
  package: Package,
  specifier: &str,
) -> Option<(String, PathBuf, String)> {
  let ctx = Some((db, package));
  let (pkg, sub) = split_bare(specifier)?;
  let root = package.root(db);
  let pkg_dir = find_pkg_dir(root, &pkg, ctx)?;
  let pkg_json = fs_read_json(ctx, &pkg_dir.join("package.json"));
  let dts = resolve_dts(&pkg_dir, pkg_json.as_ref(), &sub, ctx)?;
  let text = external_text(db, package, togi_db::external::path_key(&dts))?;
  let readable =
    |version: u32| (PREVIOUS_INTERFACE_VERSION ..= SUPPORTED_INTERFACE_VERSION).contains(&version);
  match interface_version(&text) {
    Some(version) if readable(version) => Some((pkg, dts, text)),
    // A newer format than this build reads: plain-`.d.ts` fallback.
    Some(_) => {
      warn_unreadable_interface(&pkg, &dts);
      None
    },
    // Tags survived but the header is gone: a stripped togi package.
    None if has_togi_tags(&text) => {
      warn_unreadable_interface(&pkg, &dts);
      None
    },
    None => None,
  }
}

// ---------- same-package entry-module boundary (ADR-0031) ----------

/// The directory of the package at or above `root` whose
/// `package.json` `name` is `pkg` (Node self-referencing), if any:
/// the nearest such `package.json` decides, as for the other
/// per-package readers in this crate.
fn self_pkg_dir(root: &str, pkg: &str, ctx: ExtCtx<'_>) -> Option<PathBuf> {
  if root.is_empty() {
    return None;
  }
  for anc in Path::new(root).ancestors() {
    let Some(json) = fs_read_json(ctx, &anc.join("package.json")) else {
      continue;
    };
    if json.get("name").and_then(Json::as_str) == Some(pkg) {
      return Some(anc.to_path_buf());
    }
  }
  None
}

/// Every string leaf of a `package.json` value, in written order
/// (exports conditions, fallback arrays).
fn all_strings(value: &Json, out: &mut Vec<String>) {
  match value {
    Json::String(s) => out.push(s.clone()),
    Json::Array(items) =>
      for item in items {
        all_strings(item, out);
      },
    Json::Object(entries) =>
      for (_, item) in entries {
        all_strings(item, out);
      },
    _ => {},
  }
}

/// The existing `.tg`/`.tgx` files the `exports` entry for `sub`
/// (`""` for the root) resolves to under `pkg_dir`: every string
/// leaf of every matching condition (unioned, so a condition this
/// build does not prefer cannot hide a source entry), with `*`
/// captures substituted and the extension/index candidates tried
/// in the same order the dead-code roots use. Empty when `exports`
/// is absent, does not match `sub`, or names no togi source file.
fn exports_source_targets(
  pkg_dir: &Path,
  pkg_json: &Json,
  sub: &str,
  ctx: ExtCtx<'_>,
) -> Vec<PathBuf> {
  let key = if sub.is_empty() {
    ".".to_owned()
  } else {
    format!("./{sub}")
  };
  let mut strings: Vec<String> = Vec::new();
  match pkg_json.get("exports") {
    Some(Json::String(s)) =>
      if sub.is_empty() {
        strings.push(s.clone());
      },
    Some(Json::Array(items)) =>
      if sub.is_empty() {
        for item in items {
          all_strings(item, &mut strings);
        }
      },
    Some(Json::Object(entries)) => {
      // Conditional-exports shorthand (Node): keys not starting
      // with `.` are conditions for the package root `"."` only.
      if !entries.is_empty() && entries.iter().all(|(k, _)| !k.starts_with('.')) {
        if sub.is_empty() {
          for (_, value) in entries {
            all_strings(value, &mut strings);
          }
        }
      } else {
        let mut scored: Vec<(usize, &String, &Json, ExportMatch)> = Vec::new();
        for (k, v) in entries {
          if let Some(cap) = match_export_key(k, &key) {
            let score = k.find('*').unwrap_or(k.len());
            scored.push((score, k, v, cap));
          }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.len().cmp(&a.1.len())));
        for (_, _, value, cap) in scored {
          let mut raw = Vec::new();
          all_strings(value, &mut raw);
          for text in raw {
            strings.push(match &cap {
              ExportMatch::Star(captured) if text.contains('*') =>
                text.replace('*', captured.as_str()),
              _ => text,
            });
          }
        }
      }
    },
    _ => {},
  }
  let mut targets: Vec<PathBuf> = Vec::new();
  for text in strings {
    let rel = text.strip_prefix("./").unwrap_or(&text);
    let base = pkg_dir.join(rel);
    let mut candidates = vec![base.clone()];
    if base.extension().is_none() {
      candidates.push(base.with_extension("tg"));
      candidates.push(base.with_extension("tgx"));
      candidates.push(base.join("index.tg"));
      candidates.push(base.join("index.tgx"));
    }
    for candidate in candidates {
      let is_togi_source = candidate
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext, "tg" | "tgx"));
      if is_togi_source && ext_is_file(ctx, &candidate) && !targets.contains(&candidate) {
        targets.push(candidate);
        break;
      }
    }
  }
  targets
}

/// Decodes a module-specifier string token to its contents (enough
/// for the relative `.tg` specifiers `export *` recursion follows).
fn decode_specifier(token: &str) -> String {
  fn strip<'a>(rest: &'a str, suffix: &str) -> &'a str {
    rest.strip_suffix(suffix).unwrap_or(rest)
  }
  let token = token.trim().trim_start_matches('r');
  let inner = token.strip_prefix("'''").map_or_else(
    || {
      token.strip_prefix('\'').map_or_else(
        || {
          token
            .strip_prefix('"')
            .map_or(token, |rest| strip(rest, "\""))
        },
        |rest| strip(rest, "'"),
      )
    },
    |rest| strip(rest, "'''"),
  );
  let mut out = String::with_capacity(inner.len());
  let mut chars = inner.chars();
  while let Some(c) = chars.next() {
    if c == '\\' {
      match chars.next() {
        Some(escaped @ ('\'' | '"' | '\\')) => out.push(escaped),
        Some(other) => {
          out.push('\\');
          out.push(other);
        },
        None => out.push('\\'),
      }
    } else {
      out.push(c);
    }
  }
  out
}

/// The specifier of a `from '…'` clause, decoded, if any.
fn clause_specifier(clause: Option<togi_syntax::TogiModuleSourceClause>) -> Option<String> {
  let token = clause?.source().ok()?.value().ok()?;
  Some(decode_specifier(token.text_trimmed()))
}

/// The trimmed text of a name node.
fn cst_name(name: &togi_syntax::TogiName) -> String {
  use togi_syntax::AstNode as _;
  name.syntax().to_string().trim().to_owned()
}

/// The `.tg`/`.tgx` file a relative specifier written in `from_file`
/// names, trying the exact path, then the togi extensions and index
/// forms. `None` for bare specifiers and misses alike.
fn resolve_relative_source(from_file: &Path, specifier: &str, ctx: ExtCtx<'_>) -> Option<PathBuf> {
  if !specifier.starts_with("./") && !specifier.starts_with("../") {
    return None;
  }
  let dir = from_file.parent()?;
  let base = dir.join(specifier);
  let mut candidates = vec![base.clone()];
  for ext in ["tg", "tgx"] {
    candidates.push(dir.join(format!("{specifier}.{ext}")));
  }
  candidates.push(base.join("index.tg"));
  candidates.push(base.join("index.tgx"));
  candidates.into_iter().find(|candidate| {
    ext_is_file(ctx, candidate)
      && candidate
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext, "tg" | "tgx"))
  })
}

/// The expanded exports of the togi source file at `path` (ADR-0018):
/// its own exported declarations and `export { … }` names, plus the
/// names plain `export * from '…'` re-exports bring in (transitively,
/// `default` excluded from stars, as in `togi_hir`). `visited`
/// bounds re-export cycles; `depth` bounds the recursion.
#[allow(clippy::too_many_lines, reason = "one branch per declaration kind")]
fn source_file_exports(
  db: &dyn Db,
  package: Package,
  path: &Path,
  visited: &mut BTreeSet<PathBuf>,
  depth: usize,
) -> BTreeSet<String> {
  use togi_syntax::{
    AstNode as _,
    TogiEffectAliasDeclaration,
    TogiEffectDeclaration,
    TogiEnumDeclaration,
    TogiExportAllDeclaration,
    TogiExportDefaultDeclaration,
    TogiExportNamedDeclaration,
    TogiFnDeclaration,
    TogiStructDeclaration,
    TogiSyntaxKind,
    TogiTypeAliasDeclaration,
  };
  let mut out = BTreeSet::new();
  if depth > 32 {
    return out;
  }
  let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
  if !visited.insert(key) {
    return out;
  }
  let Some(kind) = path
    .extension()
    .and_then(|ext| ext.to_str())
    .and_then(togi_syntax::FileKind::from_extension)
  else {
    return out;
  };
  let Some(text) = external_text(db, package, togi_db::external::path_key(path)) else {
    return out;
  };
  let root = togi_syntax::parse(&text, kind).syntax();
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_FN_DECLARATION => {
        if let Some(decl) = TogiFnDeclaration::cast(node)
          && decl.export_token().is_some()
          && decl.receiver().is_none()
          && let Ok(name) = decl.name()
        {
          out.insert(cst_name(&name));
        }
      },
      TogiSyntaxKind::TOGI_STRUCT_DECLARATION => {
        if let Some(decl) = TogiStructDeclaration::cast(node)
          && decl.export_token().is_some()
          && let Ok(name) = decl.name()
        {
          out.insert(cst_name(&name));
        }
      },
      TogiSyntaxKind::TOGI_ENUM_DECLARATION => {
        if let Some(decl) = TogiEnumDeclaration::cast(node)
          && decl.export_token().is_some()
          && let Ok(name) = decl.name()
        {
          out.insert(cst_name(&name));
        }
      },
      TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION => {
        if let Some(decl) = TogiTypeAliasDeclaration::cast(node)
          && decl.export_token().is_some()
          && let Ok(name) = decl.name()
        {
          out.insert(cst_name(&name));
        }
      },
      TogiSyntaxKind::TOGI_EFFECT_DECLARATION => {
        if let Some(decl) = TogiEffectDeclaration::cast(node)
          && decl.export_token().is_some()
          && let Ok(name) = decl.name()
        {
          out.insert(cst_name(&name));
          for operation in decl.operations() {
            let op_name = match operation {
              togi_syntax::AnyTogiEffectOperation::TogiEffectCtlOperation(operation) =>
                operation.name().ok(),
              togi_syntax::AnyTogiEffectOperation::TogiEffectFnOperation(operation) =>
                operation.name().ok(),
            };
            if let Some(op_name) = op_name {
              out.insert(cst_name(&op_name));
            }
          }
        }
      },
      TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION => {
        if let Some(decl) = TogiEffectAliasDeclaration::cast(node)
          && decl.export_token().is_some()
          && let Ok(name) = decl.name()
        {
          out.insert(cst_name(&name));
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION => {
        if let Some(decl) = TogiExportNamedDeclaration::cast(node) {
          for specifier in &decl.specifiers() {
            let Ok(specifier) = specifier else { continue };
            let exported = specifier.alias().map_or_else(
              || specifier.name().ok().map(|name| cst_name(&name)),
              |alias| Some(cst_name(&alias)),
            );
            if let Some(exported) = exported {
              out.insert(exported);
            }
          }
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION => {
        if let Some(decl) = TogiExportAllDeclaration::cast(node) {
          if let Some(name) = decl.name() {
            out.insert(cst_name(&name));
          } else if let Some(specifier) = clause_specifier(decl.source_clause())
            && let Some(target) = resolve_relative_source(path, &specifier, Some((db, package)))
          {
            for name in source_file_exports(db, package, &target, visited, depth + 1) {
              if name != "default" {
                out.insert(name);
              }
            }
          }
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION => {
        if TogiExportDefaultDeclaration::cast(node).is_some() {
          out.insert("default".to_owned());
        }
      },
      _ => {},
    }
  }
  out
}

/// The entry exports of the package a *relative* specifier reaches into.
///
/// Audit #57/B-1: resolves the specifier to a togi source file on
/// disk, finds the nearest ancestor `package.json`, and expands
/// its `"."` entry exports, when that owning package is not the
/// importing package itself. `None` for same-package targets,
/// non-source targets, and packages with no source entry.
pub fn relative_source_entry_exports(
  db: &dyn Db,
  package: Package,
  file: togi_db::SourceFile,
  specifier: &str,
) -> Option<BTreeSet<String>> {
  let ctx = Some((db, package));
  let from_file = Path::new(package.root(db)).join(file.path(db));
  let target = resolve_relative_source(&from_file, specifier, ctx)?;
  let mut pkg_dir: Option<PathBuf> = None;
  for ancestor in target.ancestors() {
    if ext_is_file(ctx, &ancestor.join("package.json")) {
      pkg_dir = Some(ancestor.to_path_buf());
      break;
    }
  }
  let pkg_dir = pkg_dir?;
  let norm = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
  // Same package when the owning package directory is the
  // importing package's root or an ancestor of it (the CLI's
  // package root may be a subdirectory such as `src/`); a
  // directory *below* the root (e.g. under `node_modules/`) is a
  // different package.
  let root_norm = norm(Path::new(package.root(db)));
  if root_norm.starts_with(norm(&pkg_dir)) {
    return None;
  }
  let pkg_json = fs_read_json(ctx, &pkg_dir.join("package.json"))?;
  let targets = exports_source_targets(&pkg_dir, &pkg_json, "", ctx);
  if targets.is_empty() {
    return None;
  }
  let mut visited = BTreeSet::new();
  let mut out = BTreeSet::new();
  for target in &targets {
    out.extend(source_file_exports(db, package, target, &mut visited, 0));
  }
  Some(out)
}

/// The exports of the entry module(s) a bare specifier resolves to,
/// when the resolution lands on togi source (ADR-0031: "only the
/// exports of the entry modules it names are public").
///
/// `Some` only when `specifier` names a package — installed under
/// `node_modules` walking up from the importing package root, or
/// the importing package itself by name (self-referencing) — whose
/// `package.json` `exports` matches the subpath and resolves to an
/// existing `.tg`/`.tgx` file; the set is that entry file's expanded
/// exports (its own exports plus everything its re-exports bring
/// in). Every other shape is `None` (lenient, as bare imports have
/// always been): no such package, no `exports` field, an unmatched
/// subpath (the `exports` boundary diagnostic in `togi_hir` already
/// covers it), or a built `.js`/`.d.ts` entry (name checking there
/// is the shadow type checker's job).
///
/// This is the checker-side entry computation, deliberately minimal
/// next to `sumu_lint`'s dead-code roots (`exports`/`bin`/`main`
/// plus conventional stand-ins for built output): `togi_types`
/// cannot depend on `sumu_lint` or `togi_cli` without inverting the
/// compiler/tooling layering, and the built-entry stand-ins are
/// meaningless here because only source entries are read. The two
/// computations agree on source-resolved `exports` entries; parity
/// is pinned by the `cross_pkg` integration tests (bare source
/// entry) beside `sumu_lint`'s workspace tests (dead-code roots).
#[must_use]
pub fn bare_source_entry_exports(
  db: &dyn Db,
  package: Package,
  specifier: &str,
) -> Option<BTreeSet<String>> {
  let ctx = Some((db, package));
  let (pkg, sub) = split_bare(specifier)?;
  let root = package.root(db);
  let pkg_dir = self_pkg_dir(root, &pkg, ctx).or_else(|| find_pkg_dir(root, &pkg, ctx))?;
  let pkg_json = fs_read_json(ctx, &pkg_dir.join("package.json"))?;
  let targets = exports_source_targets(&pkg_dir, &pkg_json, &sub, ctx);
  if targets.is_empty() {
    return None;
  }
  let mut visited = BTreeSet::new();
  let mut out = BTreeSet::new();
  for target in &targets {
    out.extend(source_file_exports(db, package, target, &mut visited, 0));
  }
  Some(out)
}

fn fs_read_json(ctx: ExtCtx<'_>, path: &Path) -> Option<Json> {
  ext_text(ctx, path).and_then(|text| parse_json(&text))
}

fn interface_version(dts: &str) -> Option<u32> {
  let after = dts.split("@togi-interface").nth(1)?;
  let rest = after.trim_start();
  let digits_len = rest.chars().take_while(char::is_ascii_digit).count();
  if digits_len == 0 {
    return None;
  }
  // Strict: the integer must be the whole token (`1.5` / `1x` are not `1`).
  let next = rest.chars().nth(digits_len);
  if next.is_some_and(|c| !(c.is_whitespace() || c == '*')) {
    return None;
  }
  rest[.. digits_len].parse().ok()
}

/// Whether `text` carries any `@togi` tag (the `@togi-interface`
/// header itself does not count): a dependency whose tags survive
/// while its version header was stripped still reads as a togi
/// package that lost its precise interface.
///
/// Only tag-shaped occurrences count, as actually emitted: an
/// `@togi` anchored at the start of a `/** … */` block (`/**
/// @togi … */`, or a ` * @togi …` continuation line of a multiline
/// block) and followed by a declaration signature (`fn`/`struct`/
/// `enum`/`effect`/`type`, after any `#[…]` attributes). A bare
/// `@togi` in prose (`Compiled with @togi.`) is not a tag and
/// never triggers the upgrade warning on a plain dependency.
fn has_togi_tags(text: &str) -> bool {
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

/// Whether the `@togi` at `index` is anchored to the start of a
/// `/** … */` comment: right after the opening `/**` (with
/// whitespace between), or after the `*` continuation marker of a
/// multiline block's line.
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

/// Whether `after` (the text following `@togi`) carries a
/// declaration signature as emitted: whitespace, any `#[…]`
/// attributes, then one of the declaration keywords followed by
/// whitespace.
fn tag_body_is_signature(after: &str) -> bool {
  if !after.starts_with(|ch: char| ch.is_whitespace()) {
    return false;
  }
  let body = strip_attrs(after.trim_start());
  ["fn", "struct", "enum", "effect", "type"]
    .iter()
    .any(|keyword| {
      body
        .strip_prefix(keyword)
        .is_some_and(|rest| rest.starts_with(|ch: char| ch.is_whitespace()))
    })
}

/// The one-time (per process, per `.d.ts`) upgrade warning for a
/// dependency whose `@togi` interface this build cannot read
/// precisely (ADR-0028): it stays usable through plain `.d.ts`
/// projection, and upgrading restores its togi types. Printed to
/// stderr here because this lookup has no diagnostic channel of its
/// own; the dedupe set keeps a package with many imports to a
/// single line. A poisoned lock only loses the warning, never the
/// fallback.
fn warn_unreadable_interface(pkg: &str, dts: &Path) {
  static WARNED: std::sync::OnceLock<std::sync::Mutex<BTreeSet<PathBuf>>> =
    std::sync::OnceLock::new();
  let warned = WARNED.get_or_init(|| std::sync::Mutex::new(BTreeSet::new()));
  let fresh = warned
    .lock()
    .is_ok_and(|mut set| set.insert(dts.to_path_buf()));
  if fresh {
    eprintln!(
      "warning: `{pkg}` ({}) carries @togi tags without a readable \
       @togi-interface version; falling back to its plain .d.ts \
       types — upgrading the dependency (rebuilding it with a \
       current togi, or upgrading togi for a newer interface \
       version) restores its precise togi types",
      dts.display()
    );
  }
}

/// Every `@togi fn …` tag body, in source order.
fn fn_tag_signatures(dts: &str) -> Vec<String> {
  tag_signatures(dts, "fn")
}

/// Every `@togi <keyword> …` tag body, in source order.
fn tag_signatures(dts: &str, keyword: &str) -> Vec<String> {
  let mut out = Vec::new();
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
    let text = after[.. end].trim().trim_start_matches('*').trim();
    let body = strip_attrs(text);
    if body.starts_with(keyword) && body[keyword.len() ..].starts_with(char::is_whitespace) {
      out.push(text.to_owned());
    }
    rest = &after[end ..];
  }
  out
}

fn strip_attrs(signature: &str) -> &str {
  let mut body = signature.trim_start();
  while let Some(rest) = body.strip_prefix("#[")
    && let Some(end) = rest.find(']')
  {
    body = rest[end + 1 ..].trim_start();
  }
  body
}

fn fn_signature_name(signature: &str) -> Option<String> {
  let body = strip_attrs(signature);
  let after = body.strip_prefix("fn")?.trim_start();
  // Method `fn Type::name(…)` is not a plain exported function.
  let end = after
    .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
    .unwrap_or(after.len());
  if after[end ..].starts_with("::") {
    return None;
  }
  let name = &after[.. end];
  if name.is_empty() {
    None
  } else {
    Some(name.to_owned())
  }
}

// ---------- togi signature text -> Type ----------
fn split_top_level(text: &str, sep: char) -> Vec<String> {
  let mut parts = Vec::new();
  let mut depth: i32 = 0;
  let mut cur = String::new();
  let mut prev: Option<char> = None;
  for ch in text.chars() {
    match ch {
      '<' | '(' | '{' | '[' => {
        depth += 1;
        cur.push(ch);
      },
      '>' if prev == Some('-') => cur.push(ch),
      '>' | ')' | '}' | ']' => {
        depth -= 1;
        cur.push(ch);
      },
      _ if ch == sep && depth <= 0 => {
        parts.push(cur.trim().to_owned());
        cur.clear();
      },
      _ => cur.push(ch),
    }
    prev = Some(ch);
  }
  if !cur.trim().is_empty() || parts.is_empty() {
    parts.push(cur.trim().to_owned());
  }
  parts
}

/// The text after the top-level ` with ` in `text`, if any.
fn split_with(text: &str) -> (&str, Option<&str>) {
  let mut depth: i32 = 0;
  let bytes = text.as_bytes();
  let mut i = 0;
  while i < text.len() {
    match bytes[i] {
      b'<' | b'(' | b'{' | b'[' => depth += 1,
      b'>' if i > 0 && bytes[i - 1] == b'-' => {},
      b'>' | b')' | b'}' | b']' => depth -= 1,
      _ if depth <= 0 && text[i ..].starts_with(" with ") => {
        return (&text[.. i], Some(text[i + 6 ..].trim()));
      },
      _ => {},
    }
    i += text[i ..].chars().next().map_or(1, char::len_utf8);
  }
  (text, None)
}

struct TypeCtx {
  generics: Vec<String>,
  owner: String,
  module: String,
}

#[allow(clippy::too_many_lines, reason = "one branch per type shape")]
fn parse_type(text: &str, ctx: &TypeCtx) -> Type {
  let text = text.trim();
  if text.is_empty() {
    return Type::unknown();
  }
  // Function type `fn(A, B) -> R with Row`.
  if let Some(rest) = text.strip_prefix("fn") {
    let rest = rest.trim_start();
    if let Some(open) = rest.find('(')
      && let Some(close) = matching(rest, open, '(', ')')
    {
      let params_text = &rest[open + 1 .. close];
      let tail = &rest[close + 1 ..];
      if let Some(arrow) = tail.find("->") {
        let (ret_text, row_text) = split_with(tail[arrow + 2 ..].trim());
        let params: Vec<Type> = if params_text.trim().is_empty() {
          Vec::new()
        } else {
          split_top_level(params_text, ',')
            .iter()
            .map(|p| parse_type(param_ty_text(p), ctx))
            .collect()
        };
        let row = row_text.map_or_else(EffectRow::empty, |r| parse_row(r, ctx));
        return Type::function_with_effects(params, parse_type(ret_text, ctx), row);
      }
    }
  }
  // Union `A | B` (split before `<…>`-application parsing below
  // would misread `|` inside brackets only at depth 0 — safe here).
  let union_parts = split_top_level(text, '|');
  if union_parts.len() > 1 {
    return Type::new(crate::ty::TypeData::Union(
      union_parts.iter().map(|p| parse_type(p, ctx)).collect(),
    ));
  }
  // Tuple `(A, B)` / unit `()`.
  if text.starts_with('(')
    && let Some(close) = matching(text, 0, '(', ')')
    && close == text.len() - 1
  {
    let inner = &text[1 .. close];
    if inner.trim().is_empty() {
      return Type::unit();
    }
    let elems: Vec<Type> = split_top_level(inner, ',')
      .iter()
      .map(|p| parse_type(p, ctx))
      .collect();
    return if elems.len() == 1 {
      elems.into_iter().next().unwrap_or_else(Type::unit)
    } else {
      Type::tuple(elems)
    };
  }
  // Record `{ a: T, b: U }`.
  if text.starts_with('{')
    && let Some(close) = matching(text, 0, '{', '}')
    && close == text.len() - 1
  {
    let inner = &text[1 .. close];
    let mut fields = Vec::new();
    if !inner.trim().is_empty() {
      for part in split_top_level(inner, ',') {
        if let Some(colon) = top_level_colon(&part) {
          fields.push((
            part[.. colon].trim().to_owned(),
            parse_type(&part[colon + 1 ..], ctx),
          ));
        }
      }
    }
    return Type::new(crate::ty::TypeData::Record {
      fields,
      tail: crate::ty::RowTail::Open,
    });
  }
  // Application / plain name.
  let (name, args_text) = match text.find('<') {
    Some(lt) if matching(text, lt, '<', '>').is_some_and(|c| c == text.len() - 1) =>
      (&text[.. lt], Some(&text[lt + 1 .. text.len() - 1])),
    _ => (text, None),
  };
  let name = name.trim();
  let args: Vec<Type> = args_text.map_or_else(Vec::new, |a| {
    if a.trim().is_empty() {
      Vec::new()
    } else {
      split_top_level(a, ',')
        .iter()
        .map(|p| parse_type(p, ctx))
        .collect()
    }
  });
  match name {
    "Int" => Type::int(),
    "Number" | "Float" | "Float64" => Type::number(),
    "String" | "Str" => Type::string(),
    "Bool" | "Boolean" => Type::bool_(),
    "BigInt" => Type::big_int(),
    "Unit" | "()" => Type::unit(),
    "Never" => Type::never(),
    "Unknown" | "Dynamic" => Type::unknown(),
    "Extern" => Type::extern_(),
    "Array" | "List" if args.len() == 1 => Type::array(args.into_iter().next().unwrap()),
    "Map" if args.len() == 2 => {
      let mut it = args.into_iter();
      Type::map(it.next().unwrap(), it.next().unwrap())
    },
    "Set" if args.len() == 1 => Type::set(args.into_iter().next().unwrap()),
    "Promise" if args.len() == 1 => Type::promise(args.into_iter().next().unwrap()),
    "Option" if args.len() == 1 => Type::option(args.into_iter().next().unwrap()),
    "Result" if args.len() == 2 => {
      let mut it = args.into_iter();
      Type::result(it.next().unwrap(), it.next().unwrap())
    },
    _ => {
      if let Some(idx) = ctx.generics.iter().position(|g| g == name) {
        return Type::param(
          ctx.owner.clone(),
          u32::try_from(idx).unwrap_or(u32::MAX),
          name.to_owned(),
        );
      }
      // A dotted name (`mod.Type`): the last segment is the name.
      let bare = name.rsplit("::").next().unwrap_or(name);
      let bare = bare.rsplit('.').next().unwrap_or(bare);
      if ["Option", "Result"].contains(&bare) && !args.is_empty() {
        let key = DeclKey::core(bare);
        return Type::nominal(key, args);
      }
      Type::nominal(DeclKey::new(ctx.module.clone(), bare.to_owned()), args)
    },
  }
}

fn matching(text: &str, open: usize, open_ch: char, close_ch: char) -> Option<usize> {
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  for (i, ch) in text.char_indices().skip_while(|(i, _)| *i < open) {
    // The `>` of `->` (e.g. inside `Array<fn() -> Int>`) does not close `<…>`.
    let is_arrow_gt = close_ch == '>' && ch == '>' && prev == Some('-');
    if ch == open_ch {
      depth += 1;
    } else if ch == close_ch && !is_arrow_gt {
      depth -= 1;
      if depth == 0 {
        return Some(i);
      }
    }
    prev = Some(ch);
  }
  None
}

fn top_level_colon(text: &str) -> Option<usize> {
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  for (i, ch) in text.char_indices() {
    match ch {
      '<' | '(' | '{' | '[' => depth += 1,
      '>' if prev == Some('-') => {},
      '>' | ')' | '}' | ']' => depth -= 1,
      ':' if depth <= 0 => return Some(i),
      _ => {},
    }
    prev = Some(ch);
  }
  None
}

/// The type text of one parameter (`name: T`, `mut name: T`, or a
/// bare `T`).
fn param_ty_text(param: &str) -> &str {
  top_level_colon(param).map_or_else(
    || param.trim(),
    |colon| {
      let head = param[.. colon].trim();
      let head = head.strip_prefix("mut ").unwrap_or(head).trim();
      if !head.contains("::")
        && head
          .chars()
          .next()
          .is_some_and(|c| c.is_alphabetic() || c == '_')
        && head
          .chars()
          .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
      {
        param[colon + 1 ..].trim()
      } else {
        param.trim()
      }
    },
  )
}

fn parse_row(row: &str, ctx: &TypeCtx) -> EffectRow {
  let mut out = EffectRow::empty();
  for part in split_top_level(row, '+') {
    let part = part.trim();
    if part.is_empty() {
      continue;
    }
    let (name, args_text) = match part.find('<') {
      Some(lt) if matching(part, lt, '<', '>').is_some_and(|c| c == part.len() - 1) =>
        (part[.. lt].trim(), Some(&part[lt + 1 .. part.len() - 1])),
      _ => (part, None),
    };
    let bare = name.rsplit("::").next().unwrap_or(name);
    let bare = bare.rsplit('.').next().unwrap_or(bare);
    let args: Vec<Type> = args_text.map_or_else(Vec::new, |a| {
      if a.trim().is_empty() {
        Vec::new()
      } else {
        split_top_level(a, ',')
          .iter()
          .map(|p| parse_type(p, ctx))
          .collect()
      }
    });
    let decl = if bare == "Async" || bare == "Js" {
      DeclKey::core(bare)
    } else {
      DeclKey::new(ctx.module.clone(), bare.to_owned())
    };
    out.effects.push(EffectApp {
      decl,
      name: bare.to_owned(),
      args,
    });
  }
  out
}

/// Parses `fn name<…>(params) -> Ret with Row` into a function type;
/// `None` when the shape is not a plain function or has no
/// parameters/return (an unannotated parameter degrades to
/// `Unknown`, matching the interim discipline).
fn parse_fn_signature(signature: &str, module: &str) -> Option<Type> {
  let name = fn_signature_name(signature)?;
  let body = strip_attrs(signature);
  let after_name = body.strip_prefix("fn")?.trim_start();
  let rest = &after_name[name.len() ..];
  // Optional generics `<T, E>` between name and `(`.
  let (generics, rest) = if let Some(stripped) = rest.strip_prefix('<') {
    // find matching '>' — reuse matching on a reconstructed view
    let full = format!("<{stripped}");
    let close = matching(&full, 0, '<', '>')?;
    let inner = &full[1 .. close];
    let gens = split_top_level(inner, ',')
      .iter()
      .map(|g| {
        g.trim()
          .trim_start_matches("type ")
          .split_whitespace()
          .next()
          .unwrap_or_default()
          .trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '_'))
          .to_owned()
      })
      .filter(|g| !g.is_empty())
      .collect();
    (gens, &rest[close + 1 ..])
  } else {
    (Vec::new(), rest)
  };
  let open = rest.find('(')?;
  let close = matching(rest, open, '(', ')')?;
  let params_text = &rest[open + 1 .. close];
  let tail = &rest[close + 1 ..];
  let arrow = tail.find("->")?;
  let (ret_text, row_text) = split_with(tail[arrow + 2 ..].trim());
  let owner = format!("{module}#{name}");
  let ctx = TypeCtx {
    generics,
    owner,
    module: module.to_owned(),
  };
  let params: Vec<Type> = if params_text.trim().is_empty() {
    Vec::new()
  } else {
    split_top_level(params_text, ',')
      .iter()
      .map(|p| {
        let ty_text = param_ty_text(p);
        if ty_text.is_empty() || ty_text == p.trim() && !p.contains(':') {
          // Unannotated parameter: keep `Unknown` (lenient hole).
          if p.contains(':') {
            parse_type(ty_text, &ctx)
          } else {
            Type::unknown()
          }
        } else {
          parse_type(ty_text, &ctx)
        }
      })
      .collect()
  };
  let row = row_text.map_or_else(EffectRow::empty, |r| parse_row(r, &ctx));
  Some(Type::function_with_effects(
    params,
    parse_type(ret_text, &ctx),
    row,
  ))
}

/// The `(name, generics, rest)` of a `struct`/`enum` tag signature:
/// the identifier after the keyword, any `<…>` generics, and the text
/// after them.
fn tag_decl_head<'a>(signature: &'a str, keyword: &str) -> Option<(String, Vec<String>, &'a str)> {
  let body = strip_attrs(signature);
  let after = body.strip_prefix(keyword)?.trim_start();
  let end = after
    .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
    .unwrap_or(after.len());
  if end == 0 {
    return None;
  }
  let name = after[.. end].to_owned();
  let rest = after[end ..].trim_start();
  if let Some(stripped) = rest.strip_prefix('<') {
    let full = format!("<{stripped}");
    let close = matching(&full, 0, '<', '>')?;
    let inner = &full[1 .. close];
    let generics = split_top_level(inner, ',')
      .iter()
      .map(|g| {
        g.trim()
          .trim_start_matches("type ")
          .split_whitespace()
          .next()
          .unwrap_or_default()
          .trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '_'))
          .to_owned()
      })
      .filter(|g| !g.is_empty())
      .collect();
    return Some((name, generics, rest[close + 1 ..].trim_start()));
  }
  Some((name, Vec::new(), rest))
}

/// The fields of a `{ … }` tag body: `name: Type` parts (a part
/// without a top-level colon is a bare field type).
fn parse_tag_named_fields(inner: &str, ctx: &TypeCtx) -> Vec<(Option<String>, Type)> {
  if inner.trim().is_empty() {
    return Vec::new();
  }
  split_top_level(inner, ',')
    .iter()
    .filter(|part| !part.trim().is_empty())
    .map(|part| {
      top_level_colon(part).map_or_else(
        || (None, parse_type(part, ctx)),
        |colon| {
          (
            Some(part[.. colon].trim().to_owned()),
            parse_type(&part[colon + 1 ..], ctx),
          )
        },
      )
    })
    .collect()
}

/// The fields of a `(…)` tag body: bare field types, unnamed.
fn parse_tag_tuple_fields(inner: &str, ctx: &TypeCtx) -> Vec<(Option<String>, Type)> {
  if inner.trim().is_empty() {
    return Vec::new();
  }
  split_top_level(inner, ',')
    .iter()
    .filter(|part| !part.trim().is_empty())
    .map(|part| (None, parse_type(part, ctx)))
    .collect()
}

/// Parses an `@togi struct …` tag into `(name, declaration)`.
fn parse_struct_tag(signature: &str, module: &str) -> Option<(String, BarePkgTypeDecl)> {
  let (name, generics, rest) = tag_decl_head(signature, "struct")?;
  let ctx = TypeCtx {
    generics: generics.clone(),
    owner: format!("{module}#{name}"),
    module: module.to_owned(),
  };
  let fields = if rest.starts_with('(') {
    let close = matching(rest, 0, '(', ')')?;
    parse_tag_tuple_fields(&rest[1 .. close], &ctx)
  } else if rest.starts_with('{') {
    let close = matching(rest, 0, '{', '}')?;
    parse_tag_named_fields(&rest[1 .. close], &ctx)
  } else {
    Vec::new()
  };
  Some((name, BarePkgTypeDecl::Struct { generics, fields }))
}

/// The `#[tag('…')]` discriminant of an enum tag signature, if
/// written among its leading attributes; `type` otherwise.
fn tag_attr_value(signature: &str) -> String {
  let mut body = signature.trim_start();
  while let Some(rest) = body.strip_prefix("#[")
    && let Some(end) = rest.find(']')
  {
    let attr = rest[.. end].trim();
    if let Some(value) = attr.strip_prefix("tag(").and_then(|v| v.strip_suffix(')')) {
      let value = value.trim();
      let inner = value
        .strip_prefix('\'')
        .and_then(|v| v.strip_suffix('\''))
        .unwrap_or(value);
      let mut out = String::with_capacity(inner.len());
      let mut chars = inner.chars();
      while let Some(ch) = chars.next() {
        if ch == '\\' {
          if let Some(escaped) = chars.next() {
            out.push(escaped);
          }
        } else {
          out.push(ch);
        }
      }
      return out;
    }
    body = rest[end + 1 ..].trim_start();
  }
  "type".to_owned()
}

/// Parses an `@togi enum …` tag into `(name, declaration)`.
fn parse_enum_tag(signature: &str, module: &str) -> Option<(String, BarePkgTypeDecl)> {
  let (name, generics, rest) = tag_decl_head(signature, "enum")?;
  let ctx = TypeCtx {
    generics: generics.clone(),
    owner: format!("{module}#{name}"),
    module: module.to_owned(),
  };
  let mut variants = Vec::new();
  if rest.starts_with('{') {
    let close = matching(rest, 0, '{', '}')?;
    let inner = &rest[1 .. close];
    if !inner.trim().is_empty() {
      for part in split_top_level(inner, ',') {
        let part = part.trim();
        if part.is_empty() {
          continue;
        }
        let vend = part
          .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
          .unwrap_or(part.len());
        if vend == 0 {
          continue;
        }
        let vname = part[.. vend].to_owned();
        let frest = part[vend ..].trim_start();
        let fields = if frest.starts_with('(') {
          let fclose = matching(frest, 0, '(', ')')?;
          parse_tag_tuple_fields(&frest[1 .. fclose], &ctx)
        } else if frest.starts_with('{') {
          let fclosed_at = matching(frest, 0, '{', '}')?;
          parse_tag_named_fields(&frest[1 .. fclosed_at], &ctx)
        } else {
          Vec::new()
        };
        variants.push((vname, fields));
      }
    }
  }
  let tag = tag_attr_value(signature);
  Some((name, BarePkgTypeDecl::Enum {
    tag,
    generics,
    variants,
  }))
}

// ---------- pure extern annotations and lists (ADR-0016, sources 2+3) ----------

/// The `togi.pureFunctions` entries of a parsed `package.json`: the
/// frozen config key (ADR-0016's project-config purity source). Only
/// an array of strings counts; every other shape reads as no list.
fn pure_function_entries(json: &Json) -> Vec<String> {
  match json.get("togi").and_then(|togi| togi.get("pureFunctions")) {
    Some(Json::Array(items)) => items
      .iter()
      .filter_map(|item| match item {
        Json::String(entry) => Some(entry.clone()),
        _ => None,
      })
      .collect(),
    _ => Vec::new(),
  }
}

/// The `togi.pureFunctions` list of the nearest `package.json` at or
/// above `root` (the importing package's own config, mirroring the
/// `strictContracts` reader in `togi_cli`): the first readable
/// `package.json` decides, even when it carries no list.
fn app_pure_functions(root: &str, ctx: ExtCtx<'_>) -> Vec<String> {
  if root.is_empty() {
    return Vec::new();
  }
  for dir in Path::new(root).ancestors() {
    if let Some(json) = fs_read_json(ctx, &dir.join("package.json")) {
      return pure_function_entries(&json);
    }
  }
  Vec::new()
}

/// Whether a `togi.pureFunctions` entry names `imported` in qualified
/// `specifier/imported` or `specifier.imported` form. Bare entries do
/// not count here: they only match inside the `package.json` that
/// declares them (a dependency's own list), never from an importing
/// app's list, where they would otherwise name every dependency's
/// like-named export.
fn pure_entry_names(entry: &str, specifier: &str, imported: &str) -> bool {
  entry == format!("{specifier}/{imported}") || entry == format!("{specifier}.{imported}")
}

fn is_js_rel(rel: &str) -> bool {
  ["js", "mjs", "cjs"]
    .iter()
    .any(|ext| rel.ends_with(&format!(".{ext}")))
}

/// JavaScript entry strings selected for `sub` from `exports`, in JS
/// condition-preference order (`import` before `default`/`require`,
/// then the remaining conditions in written order). An annotation in
/// an unselected condition file (e.g. `browser`) never counts.
fn export_js_strings(pkg_json: &Json, sub: &str) -> Vec<String> {
  let Some(exports) = pkg_json.get("exports") else {
    return Vec::new();
  };
  let key = if sub.is_empty() {
    ".".to_owned()
  } else {
    format!("./{sub}")
  };
  let mut strings: Vec<String> = Vec::new();
  let mut collect = |value: &Json, cap: &ExportMatch| {
    let mut raw = Vec::new();
    cond_strings_with(value, &["import", "default", "require"], &mut raw);
    for text in raw {
      let text = match cap {
        ExportMatch::Star(captured) if text.contains('*') => text.replace('*', captured),
        _ => text,
      };
      if is_js_rel(&text) && !text.ends_with(".d.ts") {
        strings.push(text);
      }
    }
  };
  match exports {
    Json::String(_) | Json::Array(_) =>
      if sub.is_empty() {
        collect(exports, &ExportMatch::Exact);
      },
    Json::Object(entries)
      if !entries.is_empty() && entries.iter().all(|(k, _)| !k.starts_with('.')) =>
    {
      if sub.is_empty() {
        collect(exports, &ExportMatch::Exact);
      }
    },
    Json::Object(entries) => {
      let mut scored: Vec<(usize, &String, &Json, ExportMatch)> = Vec::new();
      for (k, v) in entries {
        if let Some(cap) = match_export_key(k, &key) {
          let score = k.find('*').unwrap_or(k.len());
          scored.push((score, k, v, cap));
        }
      }
      scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.len().cmp(&a.1.len())));
      for (_, _, value, cap) in &scored {
        collect(value, cap);
      }
    },
    _ => {},
  }
  strings
}

/// The `.js`/`.mjs`/`.cjs` counterparts of one resolved candidate:
/// itself for a JS file, the same-stem siblings for a `.d.ts`, and the
/// extension/index forms for an extensionless path.
fn js_siblings(path: &Path) -> Vec<PathBuf> {
  let mut out = Vec::new();
  let name = path
    .file_name()
    .and_then(|n| n.to_str())
    .unwrap_or_default();
  let parent = path.parent().unwrap_or_else(|| Path::new(""));
  if let Some(stem) = [".d.ts", ".d.mts", ".d.cts"]
    .iter()
    .find_map(|suffix| name.strip_suffix(suffix))
  {
    for ext in ["js", "mjs", "cjs"] {
      out.push(parent.join(format!("{stem}.{ext}")));
    }
  } else if ["js", "mjs", "cjs"].contains(
    &path
      .extension()
      .and_then(|e| e.to_str())
      .unwrap_or_default(),
  ) {
    out.push(path.to_path_buf());
  } else if !name.contains('.') {
    for ext in ["js", "mjs", "cjs"] {
      out.push(path.with_extension(ext));
    }
    for ext in ["js", "mjs", "cjs"] {
      out.push(path.join(format!("index.{ext}")));
    }
  }
  out
}

/// The single file whose annotation may grant purity for `sub`: the
/// JS entry resolution selected (exports JS conditions in preference
/// order, then the sibling JS of the selected `.d.ts`, then — only
/// without `exports` — the conventional fallbacks), or, when no JS
/// file exists, the selected `.d.ts` itself. Files resolution did not
/// select (other conditions, stale `index.js` fallbacks, `.ts`
/// shadows) never count.
fn selected_annotation_file(
  pkg_dir: &Path,
  pkg_json: Option<&Json>,
  sub: &str,
  ctx: ExtCtx<'_>,
) -> Option<PathBuf> {
  let selected_dts = resolve_dts(pkg_dir, pkg_json, sub, ctx);
  let mut candidates: Vec<PathBuf> = Vec::new();
  let mut push = |path: PathBuf| {
    if !candidates.contains(&path) {
      candidates.push(path);
    }
  };
  let has_exports = pkg_json.is_some_and(|json| json.get("exports").is_some());
  if let Some(json) = pkg_json {
    for text in export_js_strings(json, sub) {
      let rel = text.strip_prefix("./").unwrap_or(&text);
      push(pkg_dir.join(rel));
    }
  }
  if let Some(dts) = &selected_dts {
    for sibling in js_siblings(dts) {
      push(sibling);
    }
  }
  if !has_exports {
    if sub.is_empty() {
      push(pkg_dir.join("index.js"));
      push(pkg_dir.join("dist/index.js"));
    } else {
      let direct = pkg_dir.join(sub);
      push(direct.clone());
      for ext in ["js", "mjs", "cjs"] {
        push(direct.with_extension(ext));
      }
    }
  }
  if let Some(hit) = candidates.into_iter().find(|p| ext_is_file(ctx, p)) {
    return Some(hit);
  }
  selected_dts
}

// ---------- lexical scanner for pure annotations ----------

/// One lexical token of JavaScript/TypeScript source. String and
/// template literals are opaque (`Literal`): their contents can never
/// form an annotation or a declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ScanToken {
  Word(String),
  BlockComment(String),
  Literal,
  Punct(char),
}

type CharIt<'a> = std::iter::Peekable<std::str::Chars<'a>>;

fn skip_line_comment(it: &mut CharIt<'_>) {
  for c in it.by_ref() {
    if c == '\n' {
      break;
    }
  }
}

fn read_block_comment(it: &mut CharIt<'_>) -> String {
  let mut content = String::new();
  while let Some(c) = it.next() {
    if c == '*' && it.peek() == Some(&'/') {
      it.next();
      break;
    }
    content.push(c);
  }
  content
}

fn skip_string(it: &mut CharIt<'_>, quote: char) {
  while let Some(c) = it.next() {
    match c {
      '\\' => {
        it.next();
      },
      _ if c == quote => break,
      '\n' if quote != '`' => break,
      _ => {},
    }
  }
}

fn skip_template(it: &mut CharIt<'_>) {
  while let Some(c) = it.next() {
    match c {
      '\\' => {
        it.next();
      },
      '`' => break,
      '$' if it.peek() == Some(&'{') => {
        it.next();
        skip_interpolation(it);
      },
      _ => {},
    }
  }
}

fn skip_interpolation(it: &mut CharIt<'_>) {
  let mut depth: i32 = 1;
  while let Some(c) = it.next() {
    match c {
      '{' => depth += 1,
      '}' => {
        depth -= 1;
        if depth == 0 {
          break;
        }
      },
      '\'' | '"' => skip_string(it, c),
      '`' => skip_template(it),
      '/' if it.peek() == Some(&'/') => {
        it.next();
        skip_line_comment(it);
      },
      '/' if it.peek() == Some(&'*') => {
        it.next();
        let _ = read_block_comment(it);
      },
      _ => {},
    }
  }
}

/// Tokenizes `text`, skipping line comments and string/template
/// literal contents entirely; block comments surface as tokens so a
/// `/* @__NO_SIDE_EFFECTS__ */` marker counts only as a real block
/// comment, never from a line comment or a literal.
fn scan_tokens(text: &str) -> Vec<ScanToken> {
  let mut tokens = Vec::new();
  let mut it = text.chars().peekable();
  while let Some(c) = it.next() {
    match c {
      c if c.is_whitespace() => {},
      '/' if it.peek() == Some(&'/') => {
        it.next();
        skip_line_comment(&mut it);
      },
      '/' if it.peek() == Some(&'*') => {
        it.next();
        tokens.push(ScanToken::BlockComment(read_block_comment(&mut it)));
      },
      '\'' | '"' => {
        skip_string(&mut it, c);
        tokens.push(ScanToken::Literal);
      },
      '`' => {
        skip_template(&mut it);
        tokens.push(ScanToken::Literal);
      },
      c if c == '_' || c == '$' || c.is_alphabetic() => {
        let mut word = String::from(c);
        while let Some(&next) = it.peek() {
          if next == '_' || next == '$' || next.is_alphanumeric() {
            word.push(it.next().unwrap_or_default());
          } else {
            break;
          }
        }
        tokens.push(ScanToken::Word(word));
      },
      c if c.is_ascii_digit() => {
        while let Some(&next) = it.peek() {
          if next.is_alphanumeric() || next == '_' || next == '.' {
            it.next();
          } else {
            break;
          }
        }
        tokens.push(ScanToken::Literal);
      },
      c => tokens.push(ScanToken::Punct(c)),
    }
  }
  tokens
}

fn skip_comments(tokens: &[ScanToken], mut i: usize) -> usize {
  while matches!(tokens.get(i), Some(ScanToken::BlockComment(_))) {
    i += 1;
  }
  i
}

fn word_at(tokens: &[ScanToken], i: usize) -> Option<&str> {
  match tokens.get(i) {
    Some(ScanToken::Word(word)) => Some(word),
    _ => None,
  }
}

fn is_punct(tokens: &[ScanToken], i: usize, c: char) -> bool {
  matches!(tokens.get(i), Some(ScanToken::Punct(p)) if *p == c)
}

/// Index just past the balanced `{/[/(` group starting at `i`.
fn skip_balanced(tokens: &[ScanToken], mut i: usize) -> usize {
  let (open, close) = match tokens.get(i) {
    Some(ScanToken::Punct('{')) => ('{', '}'),
    Some(ScanToken::Punct('[')) => ('[', ']'),
    Some(ScanToken::Punct('(')) => ('(', ')'),
    _ => return i,
  };
  let mut depth: i32 = 0;
  while i < tokens.len() {
    if is_punct(tokens, i, open) {
      depth += 1;
    } else if is_punct(tokens, i, close) {
      depth -= 1;
      i += 1;
      if depth == 0 {
        break;
      }
      continue;
    }
    i += 1;
  }
  i
}

/// Declarator names of a `const`/`let`/`var` list starting just after
/// the keyword (destructuring patterns contribute none), plus the
/// index of the terminator (`;`, the enclosing `}`, `export`, or EOF).
fn var_decl_names(tokens: &[ScanToken], mut i: usize) -> (Vec<String>, usize) {
  let mut names = Vec::new();
  'decl: loop {
    i = skip_comments(tokens, i);
    match tokens.get(i) {
      Some(ScanToken::Word(word)) => {
        names.push(word.clone());
        i += 1;
      },
      Some(ScanToken::Punct('{' | '[')) => {
        i = skip_balanced(tokens, i);
      },
      _ => break 'decl,
    }
    let mut nest: i32 = 0;
    // Whether the previous significant token ended a complete
    // initializer expression; a following identifier then starts a
    // new (semicolon-less) statement, never a continuation.
    let mut prev_value_end = true;
    loop {
      if i >= tokens.len() {
        break 'decl;
      }
      if nest == 0 {
        if is_punct(tokens, i, ',') {
          i += 1;
          continue 'decl;
        }
        if is_punct(tokens, i, ';')
          || is_punct(tokens, i, '}')
          || word_at(tokens, i) == Some("export")
        {
          break 'decl;
        }
        if prev_value_end
          && matches!(tokens.get(i), Some(ScanToken::Word(w)) if !matches!(w.as_str(), "as" | "in" | "instanceof" | "typeof" | "void" | "delete" | "new" | "await" | "yield" | "of" | "satisfies" | "is"))
        {
          break 'decl;
        }
      }
      match tokens.get(i) {
        Some(ScanToken::Punct('(' | '[' | '{')) => {
          nest += 1;
          prev_value_end = false;
        },
        Some(ScanToken::Punct(')' | ']' | '}')) => {
          nest = nest.saturating_sub(1);
          prev_value_end = true;
        },
        Some(ScanToken::Punct(_)) => prev_value_end = false,
        Some(ScanToken::Word(w)) => {
          prev_value_end = !matches!(
            w.as_str(),
            "as"
              | "in"
              | "instanceof"
              | "typeof"
              | "void"
              | "delete"
              | "new"
              | "await"
              | "yield"
              | "of"
              | "satisfies"
              | "is"
          );
        },
        Some(ScanToken::Literal) => prev_value_end = true,
        _ => {},
      }
      i += 1;
    }
  }
  (names, i)
}

/// The name of a `function [*] NAME` declaration whose `function`
/// keyword precedes `i`, plus the index just past the name.
fn function_name(tokens: &[ScanToken], mut i: usize) -> (Option<String>, usize) {
  i = skip_comments(tokens, i);
  if is_punct(tokens, i, '*') {
    i = skip_comments(tokens, i + 1);
  }
  word_at(tokens, i).map_or((None, i), |word| (Some(word.to_owned()), i + 1))
}

/// Parses an `export { … }` list whose `{` is at `i`, recording
/// `exported -> local` bindings (a `from` re-export records none,
/// names there are not declared in this file). Returns the index
/// just past the list (or past `from`).
fn parse_export_list(
  tokens: &[ScanToken],
  i: usize,
  bindings: &mut BTreeMap<String, String>,
) -> usize {
  let mut entries: Vec<Vec<String>> = vec![Vec::new()];
  let mut j = i + 1;
  while j < tokens.len() && !is_punct(tokens, j, '}') {
    match &tokens[j] {
      ScanToken::Word(text) =>
        if let Some(current) = entries.last_mut() {
          current.push(text.clone());
        },
      ScanToken::Punct(',') => entries.push(Vec::new()),
      _ => {},
    }
    j += 1;
  }
  let after = skip_comments(tokens, j + 1);
  if word_at(tokens, after) == Some("from") {
    // A re-export: the local name is not declared in this file.
    return after + 1;
  }
  for words in entries {
    let words: Vec<&str> = words
      .iter()
      .map(String::as_str)
      .filter(|text| *text != "type" || words.len() == 1)
      .collect();
    let pair = match words.iter().position(|text| *text == "as") {
      Some(at) if at + 1 < words.len() && at > 0 =>
        Some((words[at + 1].to_owned(), words[0].to_owned())),
      _ => words
        .first()
        .map(|text| ((*text).to_owned(), (*text).to_owned())),
    };
    let Some((exported, local)) = pair else {
      continue;
    };
    bindings.insert(exported, local);
  }
  j + 1
}

/// Parses one `export …` form starting at the `export` token `start`.
/// Records directly annotated exported names in `direct` and every
/// export binding (`exported -> local`) in `bindings`; returns the
/// next token index for the main scan.
///
/// Decision (default exports): `export default function [NAME] …`
/// (anonymous included) counts for `default`, since the annotation
/// directly precedes the function declaration itself. Any other
/// `export default <expression>` does not count — notably a call
/// `export default make()` — because the annotation covers only the
/// initializer, not the value it produces. A bare
/// `export default IDENT` is a binding instead: it counts only when
/// `IDENT`'s own declaration was annotated.
fn parse_export(
  tokens: &[ScanToken],
  start: usize,
  annotated: bool,
  direct: &mut BTreeSet<String>,
  bindings: &mut BTreeMap<String, String>,
) -> usize {
  let mut i = skip_comments(tokens, start + 1);
  let mut is_default = false;
  if word_at(tokens, i) == Some("default") {
    is_default = true;
    i = skip_comments(tokens, i + 1);
  }
  if word_at(tokens, i) == Some("declare") {
    i = skip_comments(tokens, i + 1);
  }
  let word = word_at(tokens, i).unwrap_or_default().to_owned();
  if word == "async" && word_at(tokens, skip_comments(tokens, i + 1)) == Some("function") {
    i = skip_comments(tokens, i + 1);
  }
  let word = word_at(tokens, i).unwrap_or_default().to_owned();
  let kind = if is_punct(tokens, i, '{') {
    "{"
  } else {
    word_at(tokens, i).unwrap_or_default()
  };
  match kind {
    "{" => {
      if is_default {
        // `export default { … }` is an object expression, not a list.
        return i;
      }
      parse_export_list(tokens, i, bindings)
    },
    "function" => {
      let (name, next) = function_name(tokens, i + 1);
      if let Some(name) = name {
        if is_default {
          bindings.insert("default".to_owned(), name);
          if annotated {
            // Only `default` is exported; the local name must never
            // enter the pure set under its own spelling.
            direct.insert("default".to_owned());
          }
        } else {
          bindings.insert(name.clone(), name.clone());
          if annotated {
            direct.insert(name);
          }
        }
      } else if is_default && annotated {
        direct.insert("default".to_owned());
      }
      next
    },
    "const" | "let" | "var" => {
      let (names, next) = var_decl_names(tokens, i + 1);
      for name in names {
        bindings.insert(name.clone(), name.clone());
        if annotated {
          direct.insert(name);
        }
      }
      next
    },
    _ => {
      if is_default && !word.is_empty() {
        let after = skip_comments(tokens, i + 1);
        if after >= tokens.len()
          || is_punct(tokens, after, ';')
          || word_at(tokens, after) == Some("export")
        {
          bindings.insert("default".to_owned(), word);
          return after;
        }
      }
      i
    },
  }
}

/// Parses one top-level local declaration starting at `i`; when
/// `annotated`, records its names in `locals`. `None` when the tokens
/// start no declaration.
fn parse_local_decl(
  tokens: &[ScanToken],
  i: usize,
  annotated: bool,
  locals: &mut BTreeSet<String>,
) -> Option<usize> {
  let mut j = skip_comments(tokens, i);
  if word_at(tokens, j) == Some("declare") {
    j = skip_comments(tokens, j + 1);
  }
  if word_at(tokens, j) == Some("async")
    && word_at(tokens, skip_comments(tokens, j + 1)) == Some("function")
  {
    j = skip_comments(tokens, j + 1);
  }
  match word_at(tokens, j).unwrap_or_default() {
    "function" => {
      let (name, next) = function_name(tokens, j + 1);
      if annotated && let Some(name) = name {
        locals.insert(name);
      }
      Some(next)
    },
    "const" | "let" | "var" => {
      let (names, next) = var_decl_names(tokens, j + 1);
      if annotated {
        locals.extend(names);
      }
      Some(next)
    },
    _ => None,
  }
}

/// The export names carrying a `/* @__NO_SIDE_EFFECTS__ */`
/// annotation in `text` (ADR-0016 source 2): the marker as a real
/// block comment (never inside a line comment or a string/template
/// literal) immediately preceding a top-level exported declaration,
/// or preceding a top-level local declaration that an
/// `export { local as name }` (or bare `export default local`) binds.
/// Inner-scope and unexported-private annotations never count.
fn annotated_pure_names(text: &str) -> BTreeSet<String> {
  let tokens = scan_tokens(text);
  let mut annotated_locals: BTreeSet<String> = BTreeSet::new();
  let mut direct: BTreeSet<String> = BTreeSet::new();
  let mut bindings: BTreeMap<String, String> = BTreeMap::new();
  let mut pending = false;
  let mut depth: i32 = 0;
  let mut i = 0;
  while i < tokens.len() {
    if let ScanToken::BlockComment(content) = &tokens[i] {
      if depth == 0 && content.contains("@__NO_SIDE_EFFECTS__") {
        pending = true;
      }
      i += 1;
      continue;
    }
    if is_punct(&tokens, i, '{') {
      depth += 1;
      pending = false;
      i += 1;
      continue;
    }
    if is_punct(&tokens, i, '}') {
      depth = depth.saturating_sub(1);
      pending = false;
      i += 1;
      continue;
    }
    if depth == 0 {
      if word_at(&tokens, i) == Some("export") {
        i = parse_export(&tokens, i, pending, &mut direct, &mut bindings);
        pending = false;
        continue;
      }
      if matches!(
        word_at(&tokens, i),
        Some("function" | "const" | "let" | "var" | "declare" | "async")
      ) {
        let was_pending = pending;
        pending = false;
        i = parse_local_decl(&tokens, i, was_pending, &mut annotated_locals).unwrap_or(i + 1);
        continue;
      }
    }
    pending = false;
    i += 1;
  }
  for (exported, local) in &bindings {
    if annotated_locals.contains(local) {
      direct.insert(exported.clone());
    }
  }
  direct
}

fn file_annotates_pure(ctx: ExtCtx<'_>, path: &Path, imported: &str) -> bool {
  ext_text(ctx, path).is_some_and(|text| annotated_pure_names(&text).contains(imported))
}

/// Whether the bare package's `imported` export is known pure.
///
/// ADR-0016 sources 2+3: annotated `/* @__NO_SIDE_EFFECTS__ */` in
/// the one file resolution selected for this import, listed in the
/// dependency's own `togi.pureFunctions` (bare or qualified entries),
/// or listed in qualified form in the importing package's
/// `togi.pureFunctions`. The annotation is read from the resolved
/// file by this crate's own scan: the `togi_dts` `JSDoc` seam reads
/// `/** */` comments off `.d.ts` declarations through tsrs, whose
/// program never loads the `.js` the annotation lives in, and a plain
/// `/* */` marker is not a `JSDoc` node there.
#[must_use]
pub fn bare_pkg_fn_is_pure(db: &dyn Db, package: Package, specifier: &str, imported: &str) -> bool {
  let ctx = Some((db, package));
  let Some((pkg, sub)) = split_bare(specifier) else {
    return false;
  };
  let root = package.root(db);
  if app_pure_functions(root, ctx)
    .iter()
    .any(|entry| pure_entry_names(entry, specifier, imported))
  {
    return true;
  }
  let Some(pkg_dir) = find_pkg_dir(root, &pkg, ctx) else {
    return false;
  };
  let pkg_json = fs_read_json(ctx, &pkg_dir.join("package.json"));
  if let Some(json) = &pkg_json
    && pure_function_entries(json).iter().any(|entry| {
      entry == imported
        || pure_entry_names(entry, specifier, imported)
        || pure_entry_names(entry, &pkg, imported)
    })
  {
    return true;
  }
  let Some(selected) = selected_annotation_file(&pkg_dir, pkg_json.as_ref(), &sub, ctx) else {
    return false;
  };
  file_annotates_pure(ctx, &selected, imported)
}

/// Whether the relative specifier's `imported` export is annotated
/// pure in the one file it resolves to (from `from_dir`).
///
/// That file is the first existing candidate, never any candidate.
/// Relative targets carry no package config of their own, so only
/// the annotation counts.
#[must_use]
pub fn relative_fn_is_pure(
  db: &dyn Db,
  package: Package,
  from_dir: &Path,
  specifier: &str,
  imported: &str,
) -> bool {
  if !specifier.starts_with("./") && !specifier.starts_with("../") {
    return false;
  }
  let ctx = Some((db, package));
  let base = from_dir.join(specifier);
  let mut candidates = vec![base.clone()];
  for ext in ["js", "mjs", "cjs", "ts", "d.ts"] {
    candidates.push(base.with_extension(ext));
  }
  for file in ["index.js", "index.mjs", "index.d.ts"] {
    candidates.push(base.join(file));
  }
  let Some(selected) = candidates.iter().find(|p| ext_is_file(ctx, p)) else {
    return false;
  };
  file_annotates_pure(ctx, selected, imported)
}

/// The `.d.ts` text `specifier` resolves to.
///
/// Bare specifiers go through the shadow-resolution order
/// (`exports` with the `types` condition first, then top-level
/// `types`/`typings`, then the conventional fallbacks — see
/// [`dts_candidates`]), walking up from the package root; relative
/// specifiers prefer the written `.d.ts`.
#[must_use]
pub fn dts_text_for_specifier(
  db: &dyn Db,
  package: Package,
  file_path: &str,
  specifier: &str,
) -> Option<String> {
  let ctx = Some((db, package));
  if let Some((pkg, sub)) = split_bare(specifier) {
    let pkg_dir = find_pkg_dir(package.root(db), &pkg, ctx)?;
    let pkg_json = fs_read_json(ctx, &pkg_dir.join("package.json"));
    let dts = resolve_dts(&pkg_dir, pkg_json.as_ref(), &sub, ctx)?;
    ext_text(ctx, &dts)
  } else {
    let file_abs = Path::new(package.root(db)).join(file_path);
    let from_dir = file_abs
      .parent()
      .map_or_else(|| Path::new(".").to_path_buf(), Path::to_path_buf);
    let mut cands = Vec::new();
    if matches!(specifier, "." | "..") {
      let base = from_dir.join(specifier);
      cands.push(base.join("index.d.ts"));
      cands.push(base.join("index.d.mts"));
      cands.push(base.join("index.d.cts"));
    } else {
      add_candidate(&mut cands, &from_dir, specifier);
    }
    let selected = cands
      .into_iter()
      .find(|p| ext_is_file(ctx, p) && is_dts_path(p))?;
    ext_text(ctx, &selected)
  }
}

/// Whether an imported function's parameter accepts a `Promise`.
///
/// The `arg_index` parameter (or the parameter named `arg_name`) of
/// `imported` in the `.d.ts` `specifier` (a bare package specifier
/// resolved from the package root, or a relative specifier resolved
/// from `file_path`'s directory, preferring a sibling `.d.ts`
/// declaration file) is a function type whose declared return
/// accepts a `Promise`
/// (ADR-0016: `Async` may cross to JavaScript only where the
/// callback's declared return type accepts one).
/// `Some(true)`/`Some(false)` only on positive evidence from the
/// declaration text (return `Promise<…>`/`PromiseLike<…>`, versus a
/// concrete `void`-family return); named/aliased, generic, or
/// unresolvable shapes stay `None` (unknown — the shadow check
/// decides those, as before).
#[must_use]
pub fn dts_param_accepts_promise(
  db: &dyn Db,
  package: Package,
  file_path: &str,
  specifier: &str,
  imported: &str,
  arg_name: Option<&str>,
  arg_index: usize,
) -> Option<bool> {
  let text = dts_text_for_specifier(db, package, file_path, specifier)?;
  param_accepts_promise_in_text(&text, imported, arg_name, arg_index)
}

/// `dts_param_accepts_promise` over already-read declaration text:
/// every `function`/`const` declaration of `imported` votes; one
/// `Promise`-returning overload allows, any undecidable overload
/// keeps the answer undecided, and `Some(false)` needs every found
/// declaration to concretely return a non-Promise type.
fn param_accepts_promise_in_text(
  text: &str,
  imported: &str,
  arg_name: Option<&str>,
  arg_index: usize,
) -> Option<bool> {
  let mut saw_declaration = false;
  let mut saw_undecided = false;
  for params_text in declaration_param_texts(text, imported) {
    saw_declaration = true;
    match param_return_accepts_promise(&params_text, arg_name, arg_index) {
      Some(true) => return Some(true),
      Some(false) => {},
      None => saw_undecided = true,
    }
  }
  if saw_declaration && !saw_undecided {
    Some(false)
  } else {
    None
  }
}

/// The parameter-list texts of every top-level-shaped declaration
/// of `imported` in `text`: `function name<…>(params)` forms and
/// `const name: (params) => …` / `const name = (params) => …` forms.
fn declaration_param_texts(text: &str, imported: &str) -> Vec<String> {
  let mut out = Vec::new();
  for (start, _) in text.match_indices("function") {
    if !word_before_ok(text, start) {
      continue;
    }
    let after = text[start + "function".len() ..].trim_start();
    let after = after.strip_prefix('*').unwrap_or(after).trim_start();
    let Some((name, rest)) = take_identifier(after) else {
      continue;
    };
    if name != imported {
      continue;
    }
    let rest = rest.trim_start();
    let rest = if let Some(stripped) = rest.strip_prefix('<') {
      let full = format!("<{stripped}");
      match matching(&full, 0, '<', '>') {
        Some(close) => &rest[close + 1 ..],
        None => continue,
      }
    } else {
      rest
    };
    let rest = rest.trim_start();
    if let Some(params) = take_parens(rest) {
      out.push(params.to_owned());
    }
  }
  for (start, _) in text.match_indices("const") {
    if !word_before_ok(text, start) {
      continue;
    }
    let after = text[start + "const".len() ..].trim_start();
    let Some((name, rest)) = take_identifier(after) else {
      continue;
    };
    if name != imported {
      continue;
    }
    let rest = rest.trim_start();
    // `<name>: (params) => …` or `<name> = (params) => …`: the first
    // parenthesised group is the parameter list only when a `=>`
    // follows it.
    let ty_start = if let Some(stripped) = rest.strip_prefix(':') {
      stripped.trim_start()
    } else if let Some(stripped) = rest.strip_prefix('=') {
      stripped.trim_start()
    } else {
      continue;
    };
    if let Some(close) = matching(ty_start, 0, '(', ')')
      && ty_start[close + 1 ..].trim_start().starts_with("=>")
    {
      out.push(ty_start[1 .. close].to_owned());
    }
  }
  out
}

fn word_before_ok(text: &str, start: usize) -> bool {
  text[.. start]
    .chars()
    .next_back()
    .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'))
}

fn take_identifier(text: &str) -> Option<(String, &str)> {
  let end = text
    .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
    .unwrap_or(text.len());
  if end == 0 {
    return None;
  }
  Some((text[.. end].to_owned(), &text[end ..]))
}

fn take_parens(text: &str) -> Option<&str> {
  if !text.starts_with('(') {
    return None;
  }
  let close = matching(text, 0, '(', ')')?;
  Some(&text[1 .. close])
}

/// The verdict for one declaration's parameter list: the selected
/// parameter's type must be a function type; its return verdict is
/// the answer.
fn param_return_accepts_promise(
  params_text: &str,
  arg_name: Option<&str>,
  arg_index: usize,
) -> Option<bool> {
  let params = split_top_level(params_text, ',');
  let param = match arg_name {
    Some(want) => params.iter().find(|p| param_name(p) == Some(want))?,
    None => params.get(arg_index)?,
  };
  let ty = param_type_of(param)?;
  fn_type_return_accepts_promise(ty)
}

fn param_name(param: &str) -> Option<&str> {
  let colon = find_top_level(param, ':')?;
  let name = param[.. colon]
    .trim()
    .trim_start_matches("...")
    .trim_end_matches('?')
    .trim();
  if name.is_empty() || name.contains(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')) {
    None
  } else {
    Some(name)
  }
}

fn param_type_of(param: &str) -> Option<&str> {
  let colon = find_top_level(param, ':')?;
  let ty = param[colon + 1 ..].trim().trim_start_matches("...");
  Some(ty.trim())
}

/// The byte index of the first top-level `target` in `text`
/// (depth over `()`, `[]`, `{}`, `<>`).
fn find_top_level(text: &str, target: char) -> Option<usize> {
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

/// The byte index of the top-level `=>` in a function type.
fn find_top_level_arrow(text: &str) -> Option<usize> {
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

fn strip_outer_parens(mut text: &str) -> &str {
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

/// Whether a function-type text's declared return accepts a
/// `Promise`: `Some(true)` for a `Promise<…>`/`PromiseLike<…>`
/// return (including inside a top-level union), `Some(false)` for
/// the concrete `void` family, `None` for anything else (aliases,
/// generics, `any`/`unknown`, non-function shapes).
fn fn_type_return_accepts_promise(ty: &str) -> Option<bool> {
  let ty = strip_outer_parens(ty.trim().trim_end_matches(';'));
  let arrow = find_top_level_arrow(ty)?;
  let ret = ty[arrow + 2 ..].trim();
  for part in split_top_level(ret, '|') {
    let part = strip_outer_parens(part.trim().trim_end_matches(';'));
    if is_promise_name_start(part) {
      return Some(true);
    }
  }
  let ret_parts = split_top_level(ret, '|');
  let single = ret_parts.first().map_or(ret, |part| part.trim());
  let single = strip_outer_parens(single.trim_end_matches(';'));
  match single {
    "void" | "undefined" | "null" | "never" | "number" | "string" | "boolean" | "bigint"
    | "symbol" | "object" => Some(false),
    _ => None,
  }
}

fn is_promise_name_start(text: &str) -> bool {
  for name in ["PromiseLike", "Promise"] {
    if let Some(rest) = text.strip_prefix(name)
      && rest
        .chars()
        .next()
        .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'))
    {
      return true;
    }
  }
  false
}

#[cfg(test)]
mod pure_tests {
  use std::path::PathBuf;

  use super::{
    Json,
    annotated_pure_names,
    file_annotates_pure,
    parse_json,
    pure_entry_names,
    pure_function_entries,
    selected_annotation_file,
  };

  fn names(text: &str) -> Vec<String> {
    annotated_pure_names(text).into_iter().collect()
  }

  #[test]
  fn annotation_precedes_export_function() {
    let text = "/* @__NO_SIDE_EFFECTS__ */\nexport function pureAdd(a, b) { return a + b }\n";
    assert_eq!(names(text), ["pureAdd"]);
  }

  #[test]
  fn annotation_forms_and_non_declarations() {
    let text = "export function raw(a) { return a }\n\
      /* @__NO_SIDE_EFFECTS__ */ export const inc = (a) => a + 1\n\
      /* @__NO_SIDE_EFFECTS__ */\nconst tally = (a) => a\n\
      foo(/* @__NO_SIDE_EFFECTS__ */ bar())\n\
      /** doc @__NO_SIDE_EFFECTS__ */ export async function load() {}\n";
    let names = annotated_pure_names(text);
    assert!(names.contains("inc"), "{names:?}");
    assert!(names.contains("load"), "{names:?}");
    assert!(!names.contains("raw"), "{names:?}");
    assert!(
      !names.contains("tally"),
      "unexported locals never count: {names:?}"
    );
    assert!(!names.contains("bar"), "{names:?}");
  }

  #[test]
  fn marker_in_line_comment_or_literal_does_not_count() {
    let text = "// see @__NO_SIDE_EFFECTS__ for details\n\
      /*h*/ export function impureA() { track() }\n\
      const s = \"/* @__NO_SIDE_EFFECTS__ */ export function impureB() {}\";\n\
      const t = `/* @__NO_SIDE_EFFECTS__ */ export function impureC() {}`;\n\
      const u = `x ${\"/* @__NO_SIDE_EFFECTS__ */\"} y`;\n\
      /* @__NO_SIDE_EFFECTS__ */ export function pureD() {}\n";
    assert_eq!(names(text), ["pureD"]);
  }

  #[test]
  fn inner_scope_and_private_annotations_do_not_grant_other_exports() {
    let text = "export function wrap() { /* @__NO_SIDE_EFFECTS__ */ const f = (a) => a; return f }\n\
      /* @__NO_SIDE_EFFECTS__ */ const g = (a) => { track(); return a }\n\
      export function f(a) { track(); return a }\n\
      export { g as gAlias }\n";
    assert_eq!(names(text), ["gAlias"]);
  }

  #[test]
  fn annotated_local_counts_only_under_its_exported_name() {
    let text =
      "/* @__NO_SIDE_EFFECTS__ */ function tally(a) { return a }\nexport { tally as inc }\n";
    assert_eq!(names(text), ["inc"]);
  }

  #[test]
  fn export_default_call_does_not_count() {
    assert_eq!(
      names("/* @__NO_SIDE_EFFECTS__ */ export default makeImpure()\n"),
      Vec::<String>::new()
    );
    assert_eq!(
      names("/* @__NO_SIDE_EFFECTS__ */ export default function main() {}\n"),
      ["default"]
    );
    // The local name of a default-exported function is not itself
    // exported: an impure `export { impure as main }` must not
    // inherit the default export's annotation.
    assert_eq!(
      names(
        "/* @__NO_SIDE_EFFECTS__ */ export default function main(a) { return a }\n\
         function impure(a) { track(); return a }\n\
         export { impure as main }\n"
      ),
      ["default"]
    );
    // Decision: an annotated anonymous default function declaration
    // counts for `default` (the annotation precedes the declaration).
    assert_eq!(
      names("/* @__NO_SIDE_EFFECTS__ */ export default function () {}\n"),
      ["default"]
    );
    assert_eq!(
      names("/* @__NO_SIDE_EFFECTS__ */ function helper() {}\nexport default helper;\n"),
      ["default"]
    );
  }

  #[test]
  fn bare_pure_entry_matches_no_foreign_export() {
    assert!(!pure_entry_names("f", "dep", "f"));
    assert!(pure_entry_names("dep/f", "dep", "f"));
    assert!(pure_entry_names("dep.f", "dep", "f"));
    assert!(!pure_entry_names("dep/f", "other", "f"));
  }

  #[test]
  fn selected_annotation_file_is_the_resolved_entry() {
    let dir = std::env::temp_dir().join(format!("togi-pure-selected-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |rel: &str, text: &str| {
      let path: PathBuf = dir.join(rel);
      std::fs::create_dir_all(path.parent().unwrap()).unwrap();
      std::fs::write(&path, text).unwrap();
    };
    write(
      "browser.js",
      "/* @__NO_SIDE_EFFECTS__ */ export function sel(a) { return a }\n",
    );
    write("node.js", "export function sel(a) { track(); return a }\n");
    write(
      "index.js",
      "/* @__NO_SIDE_EFFECTS__ */ export function sel(a) { return a }\n",
    );
    write(
      "index.d.ts",
      "export declare function sel(a: number): number\n",
    );
    let json = parse_json(
      "{\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"browser\":\"./browser.js\",\
       \"import\":\"./node.js\",\"default\":\"./node.js\"}}}",
    )
    .unwrap();
    let selected = selected_annotation_file(&dir, Some(&json), "", None).unwrap();
    assert_eq!(selected, dir.join("node.js"));
    assert!(!file_annotates_pure(None, &selected, "sel"));

    write(
      "node.js",
      "/* @__NO_SIDE_EFFECTS__ */ export function sel(a) { return a }\n",
    );
    let selected = selected_annotation_file(&dir, Some(&json), "", None).unwrap();
    assert!(file_annotates_pure(None, &selected, "sel"));

    std::fs::create_dir_all(dir.join("dist")).unwrap();
    std::fs::write(
      dir.join("dist/index.js"),
      "export function sel(a) { track(); return a }\n",
    )
    .unwrap();
    let dist_json = parse_json(
      "{\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./dist/index.js\"}}}",
    )
    .unwrap();
    let selected = selected_annotation_file(&dir, Some(&dist_json), "", None).unwrap();
    assert_eq!(selected, dir.join("dist/index.js"));
    assert!(!file_annotates_pure(None, &selected, "sel"));
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn deeply_nested_json_is_rejected_instead_of_overflowing() {
    let text = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    // serde_json fails the whole parse past its recursion limit,
    // promptly and without a stack overflow; callers see `None`
    // (the fallback path), never a partially-read manifest.
    // Behaviour change from the hand parser, which capped descent
    // at 128 and returned a partial value.
    assert!(parse_json(&text).is_none());
    let object = format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000));
    assert!(parse_json(&object).is_none());
  }

  #[test]
  fn manifest_duplicate_keys_last_wins() {
    // Behaviour change: the hand parser kept the first value
    // (`entries.iter().find(...)` in `Json::get`); serde_json (and
    // Node/`JSON.parse`, and the lockfile parser) keep the last.
    let json = parse_json("{\"types\":\"./a.d.ts\",\"types\":\"./b.d.ts\"}").unwrap();
    assert_eq!(json.get("types").and_then(Json::as_str), Some("./b.d.ts"));
  }

  #[test]
  fn manifest_trailing_comma_is_rejected() {
    // Behaviour change: the hand parser tolerated trailing commas;
    // serde_json rejects the manifest, so callers fall back as for
    // any malformed `package.json`. No in-repo fixture relied on
    // the leniency (checked 2026-12-22: every `package.json` parses
    // strictly except an unrelated BOM lint fixture).
    assert!(parse_json("{\"name\":\"x\",}").is_none());
    assert!(parse_json("{\"name\":[\"x\",]}").is_none());
  }

  #[test]
  fn manifest_unicode_escapes_decode() {
    // Behaviour change (fix): the hand parser turned `\uXXXX` into
    // the literal `u` plus digits, corrupting escaped paths/keys;
    // serde_json decodes `\uXXXX` (including surrogate pairs).
    let json = parse_json(r#"{"types":"./caf\u00e9.d.ts"}"#).unwrap();
    assert_eq!(
      json.get("types").and_then(Json::as_str),
      Some("./café.d.ts")
    );
  }

  #[test]
  fn pure_functions_entries_read_the_frozen_key() {
    let json = parse_json("{\"togi\":{\"pureFunctions\":[\"a\", 1, \"b/c\"]}}").unwrap();
    assert_eq!(pure_function_entries(&json), ["a", "b/c"]);
    let other = parse_json("{\"togi\":{\"strictContracts\":true}}").unwrap();
    assert_eq!(pure_function_entries(&other), Vec::<String>::new());
  }
}

#[cfg(test)]
mod interface_tests {
  use super::{
    BarePkgTypeDecl,
    has_togi_tags,
    interface_version,
    parse_enum_tag,
    parse_struct_tag,
  };
  use crate::Type;

  #[test]
  fn struct_and_enum_tags_parse_typed_fields() {
    let (name, decl) = parse_struct_tag(
      "struct User { name: String, age: Int }",
      "node_modules/dep-types",
    )
    .unwrap();
    assert_eq!(name, "User");
    assert!(matches!(
      decl,
      BarePkgTypeDecl::Struct { fields, .. }
        if fields == [
          (Some("name".to_owned()), Type::string()),
          (Some("age".to_owned()), Type::int()),
        ]
    ));
    let (name, decl) = parse_enum_tag(
      "enum Role { Member(String), Guest }",
      "node_modules/dep-types",
    )
    .unwrap();
    assert_eq!(name, "Role");
    assert!(matches!(
      decl,
      BarePkgTypeDecl::Enum { tag, variants, .. }
        if tag == "type"
          && variants == [
            ("Member".to_owned(), vec![(None, Type::string())]),
            ("Guest".to_owned(), Vec::new()),
          ]
    ));
    // A newtype struct and a custom discriminant.
    let (_name, decl) =
      parse_struct_tag("#[derive(Eq)] struct UserId(String)", "node_modules/x").unwrap();
    assert!(matches!(
      decl,
      BarePkgTypeDecl::Struct { fields, .. }
        if fields == [(None, Type::string())]
    ));
    let (_name, decl) =
      parse_enum_tag("#[tag('kind')] enum E { A { x: Int } }", "node_modules/x").unwrap();
    assert!(matches!(
      decl,
      BarePkgTypeDecl::Enum { tag, variants, .. }
        if tag == "kind"
          && variants == [("A".to_owned(), vec![(Some("x".to_owned()), Type::int())])]
    ));
  }

  #[test]
  fn interface_versions_read_current_previous_and_future() {
    assert_eq!(interface_version("/** @togi-interface 1 */"), Some(1));
    assert_eq!(interface_version("/** @togi-interface 0 */"), Some(0));
    assert_eq!(interface_version("/** @togi-interface 2 */"), Some(2));
    assert_eq!(interface_version("export function f(): void;\n"), None);
    // A non-integer version token is not a version at all.
    assert_eq!(interface_version("/** @togi-interface 1x */"), None);
  }

  #[test]
  fn stripped_header_still_carries_togi_tags() {
    // The emitted shape with its header line removed: the per-decl
    // `@togi fn` tag survives, which is the stripped-package signal.
    let stripped = "/** @togi fn double(x: Int) -> Int */\n\
                    export function double(x: number): number;\n";
    assert!(has_togi_tags(stripped));
    // The header alone is not a tag, and a plain `.d.ts` has neither.
    assert!(!has_togi_tags("/** @togi-interface 1 */"));
    assert!(!has_togi_tags("export function f(): void;\n"));
    assert!(!has_togi_tags(
      "/** @togiverse */\nexport function f(): void;\n"
    ));
  }

  #[test]
  fn only_comment_anchored_signature_tags_count() {
    // Prose mentioning `@togi` in a plain dependency is not a
    // tag: no upgrade warning for a non-togi package.
    assert!(!has_togi_tags(
      "/** Compiled with @togi. */\nexport function f(): void;\n"
    ));
    assert!(!has_togi_tags(
      "// Compiled with @togi.\nexport function f(): void;\n"
    ));
    assert!(!has_togi_tags("Compiled with @togi.\n"));
    assert!(!has_togi_tags(
      "/** @togi is great */\nexport function f(): void;\n"
    ));
    // The multiline emitted form (doc text plus a ` * @togi …`
    // continuation line) is a tag, as are non-`fn` declaration
    // tags and attribute-prefixed signatures.
    assert!(has_togi_tags(
      "/**\n * Does things.\n * @togi fn double(x: Int) -> Int\n */\n\
       export function double(x: number): number;\n"
    ));
    assert!(has_togi_tags(
      "/** @togi struct Point { x: Int } */\nexport interface Point { x: number }\n"
    ));
    assert!(has_togi_tags(
      "/** @togi #[derive(Eq)] struct Point { x: Int } */\n\
       export interface Point { x: number }\n"
    ));
  }
}

#[cfg(test)]
mod entry_tests {
  use std::collections::BTreeSet;

  use togi_db::{Database, Package};

  use super::{exports_source_targets, parse_json, source_file_exports};

  fn write(dir: &std::path::Path, rel: &str, text: &str) -> std::path::PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
  }

  fn names(set: &BTreeSet<String>) -> Vec<&str> {
    set.iter().map(String::as_str).collect()
  }

  #[test]
  fn source_entry_exports_expand_reexports() {
    let dir = std::env::temp_dir().join(format!("togi-types-entry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let db = Database::default();
    let package = Package::new(&db, String::new(), Vec::new());
    write(
      &dir,
      "internal.tg",
      "export fn secret() -> Int = 2\nexport default 3\n",
    );
    let entry = write(
      &dir,
      "index.tg",
      "export fn pubFn() -> Int = 1\n\
       export { secret as renamed } from './internal.tg'\n\
       export struct Point { x: Int }\n",
    );
    let exports = source_file_exports(&db, package, &entry, &mut BTreeSet::new(), 0);
    // The entry's own exports plus its named re-export; the
    // sibling's `default` does not leak through a named re-export.
    assert_eq!(names(&exports), ["Point", "pubFn", "renamed"]);

    let entry = write(
      &dir,
      "index.tg",
      "export * from './internal.tg'\nexport default 4\n",
    );
    // A rewritten file needs a new Package epoch (see `togi_db::external`).
    let package = Package::new(&db, String::new(), Vec::new());
    let exports = source_file_exports(&db, package, &entry, &mut BTreeSet::new(), 0);
    // Star brings `secret` but never `default`; the entry's own
    // default export counts.
    assert_eq!(names(&exports), ["default", "secret"]);

    // `exports` resolution picks only existing togi sources.
    write(&dir, "dist/index.js", "export const x = 1;\n");
    let json =
      parse_json("{\"exports\":{\".\":\"./index.tg\",\"./built\":\"./dist/index.js\"}}").unwrap();
    let targets = exports_source_targets(&dir, &json, "", None);
    assert_eq!(targets, [dir.join("index.tg")]);
    assert_eq!(exports_source_targets(&dir, &json, "built", None), []
      as [std::path::PathBuf; 0]);
    assert_eq!(exports_source_targets(&dir, &json, "missing", None), []
      as [std::path::PathBuf; 0]);
    let _ = std::fs::remove_dir_all(&dir);
  }
}
#[cfg(test)]
mod promise_param_tests {
  use super::param_accepts_promise_in_text;

  #[test]
  fn void_returning_callback_rejects_promise() {
    let text = "export declare function onClick(h: () => void): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      Some(false)
    );
    let text = "export declare function onClick(label: string, h: (e: Event) => void): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 1),
      Some(false)
    );
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", Some("h"), 0),
      Some(false)
    );
  }

  #[test]
  fn promise_returning_callback_accepts() {
    let text = "export declare function onClick(h: () => Promise<number>): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      Some(true)
    );
    let text = "export declare const load: (h: () => PromiseLike<void>) => void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "load", None, 0),
      Some(true)
    );
    // One `Promise` overload among undecidable ones still allows.
    let text = "export declare function f(h: Handler): void;\n\
                export declare function f(h: () => Promise<void>): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "f", None, 0),
      Some(true)
    );
  }

  #[test]
  fn undecidable_shapes_stay_unknown() {
    // A named handler alias, `any`, and a missing declaration are
    // not positive evidence either way.
    let text = "export declare function onClick(h: Handler): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      None
    );
    let text = "export declare function onClick(h: any): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      None
    );
    let text = "export declare function other(h: () => void): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      None
    );
    let text = "export declare function onClick(h: () => Result): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      None
    );
  }
}

#[cfg(test)]
mod resolve_dts_tests {
  use std::path::PathBuf;

  use super::{parse_json, resolve_dts, resolved_dts_in};

  fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
      "togi-types-resolve-dts-{name}-{}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
  }

  fn write(dir: &std::path::Path, rel: &str, text: &str) -> PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
  }

  #[test]
  fn resolve_dts_prefers_sibling_declarations_over_js_entries() {
    let dir = temp_dir("sibling");
    write(
      &dir,
      "dist/index.js",
      "export function f(x) { return x; }\n",
    );
    write(
      &dir,
      "dist/index.d.ts",
      "export function f(x: number): number;\n",
    );
    let js_json = parse_json("{\"exports\":{\".\":{\"import\":\"./dist/index.js\"}}}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&js_json), "", None),
      Some(dir.join("dist/index.d.ts"))
    );

    // `.mjs` prefers `.d.mts`, falling back to `.d.ts`, never `.mjs`.
    write(&dir, "dist/esm.mjs", "export const x = 1;\n");
    write(&dir, "dist/esm.d.ts", "export declare const x: number;\n");
    let mjs_json = parse_json("{\"exports\":{\".\":{\"import\":\"./dist/esm.mjs\"}}}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&mjs_json), "", None),
      Some(dir.join("dist/esm.d.ts"))
    );
    write(&dir, "dist/esm.d.mts", "export declare const x: number;\n");
    assert_eq!(
      resolve_dts(&dir, Some(&mjs_json), "", None),
      Some(dir.join("dist/esm.d.mts"))
    );

    // `.cjs` prefers `.d.cts`, falling back to `.d.ts`, never `.cjs`.
    write(&dir, "dist/cjs.cjs", "exports.x = 1;\n");
    write(&dir, "dist/cjs.d.ts", "export declare const x: number;\n");
    let cjs_json = parse_json("{\"exports\":{\".\":{\"require\":\"./dist/cjs.cjs\"}}}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&cjs_json), "", None),
      Some(dir.join("dist/cjs.d.ts"))
    );
    write(&dir, "dist/cjs.d.cts", "export declare const x: number;\n");
    assert_eq!(
      resolve_dts(&dir, Some(&cjs_json), "", None),
      Some(dir.join("dist/cjs.d.cts"))
    );

    // Non-declaration files (`.js`, `.ts`) alone never resolve as `.d.ts`.
    write(&dir, "dist/only.js", "export const y = 1;\n");
    let js_without_dts =
      parse_json("{\"exports\":{\".\":{\"import\":\"./dist/only.js\"}}}").unwrap();
    assert_eq!(resolve_dts(&dir, Some(&js_without_dts), "", None), None);

    write(&dir, "src/only.ts", "export const y: number = 1;\n");
    let ts_source_only =
      parse_json("{\"exports\":{\".\":{\"import\":\"./src/only.ts\"}}}").unwrap();
    assert_eq!(resolve_dts(&dir, Some(&ts_source_only), "", None), None);

    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn resolve_dts_falls_back_to_top_level_types_when_js_export_has_no_sibling_dts() {
    let dir = temp_dir("top-level-types");
    write(
      &dir,
      "dist/index.js",
      "export function f(x) { return x; }\n",
    );
    write(
      &dir,
      "types/index.d.ts",
      "export function f(x: number): number;\n",
    );
    write(&dir, "internal.d.ts", "export function secret(): void;\n");

    // Shorthand string `exports` pointing to JS with top-level `types`.
    let str_json =
      parse_json("{\"types\":\"./types/index.d.ts\",\"exports\":\"./dist/index.js\"}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&str_json), "", None),
      Some(dir.join("types/index.d.ts"))
    );

    // Condition-object `exports` pointing to JS with top-level `types`.
    let obj_json = parse_json(
      "{\"types\":\"./types/index.d.ts\",\"exports\":{\".\":{\"import\":\"./dist/index.js\"}}}",
    )
    .unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&obj_json), "", None),
      Some(dir.join("types/index.d.ts"))
    );
    // Unmatched subpath still respects the `exports` boundary.
    assert_eq!(resolve_dts(&dir, Some(&obj_json), "internal", None), None);

    // Once a sibling `.d.ts` exists beside the exported JS entry,
    // `exports` wins over top-level `types`.
    write(
      &dir,
      "dist/index.d.ts",
      "export function f(x: number): number;\n",
    );
    assert_eq!(
      resolve_dts(&dir, Some(&obj_json), "", None),
      Some(dir.join("dist/index.d.ts"))
    );

    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn resolved_dts_in_breaks_pattern_score_ties_by_key_length() {
    let dir = temp_dir("score-tie");
    write(&dir, "a-a.d.ts", "export declare const a: number;\n");
    write(&dir, "b-ab-c.d.ts", "export declare const b: number;\n");
    // Both patterns match `./ab-cd` with the `*` at the same offset
    // (score tie). The compiler's tiebreak is the longer key:
    // `./*b-cd` (capture `a`) beats `./*d` (capture `ab-c`), even
    // though `./*d` is lexicographically greater.
    let json = parse_json(
      "{\"exports\":{\
       \"./*b-cd\":{\"types\":\"./a-*.d.ts\"},\
       \"./*d\":{\"types\":\"./b-*.d.ts\"}}}",
    )
    .unwrap();
    assert_eq!(
      resolved_dts_in(&dir, Some(&json), "ab-cd"),
      Some(dir.join("a-a.d.ts"))
    );
    assert_eq!(
      resolve_dts(&dir, Some(&json), "ab-cd", None),
      Some(dir.join("a-a.d.ts"))
    );
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn resolved_dts_in_duplicate_keys_keep_last_value() {
    let dir = temp_dir("dup-keys");
    write(&dir, "a.d.ts", "export declare const a: number;\n");
    write(&dir, "b.d.ts", "export declare const b: number;\n");
    write(&dir, "dead.d.ts", "export declare const dead: number;\n");
    // Duplicate keys keep the last value (`serde_json`, as Node):
    // a duplicated `types` resolves to `b.d.ts`, and a duplicated
    // `exports` resolves through its last value only.
    let types_json = parse_json("{\"types\":\"./a.d.ts\",\"types\":\"./b.d.ts\"}").unwrap();
    assert_eq!(
      resolved_dts_in(&dir, Some(&types_json), ""),
      Some(dir.join("b.d.ts"))
    );
    let exports_json = parse_json(
      "{\"exports\":\"./dead.d.ts\",\
       \"exports\":{\".\":{\"types\":\"./a.d.ts\"}},\
       \"exports\":{\".\":{\"types\":\"./b.d.ts\"}}}",
    )
    .unwrap();
    assert_eq!(
      resolved_dts_in(&dir, Some(&exports_json), ""),
      Some(dir.join("b.d.ts"))
    );
    let _ = std::fs::remove_dir_all(&dir);
  }
}
