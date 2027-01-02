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
use togi_db::{Db, Package, dts_surface, dts_tags, external_is_file, external_text};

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
/// boundary). A manifest path that leaves the package is ignored.
fn resolve_dts(
  pkg_dir: &Path,
  pkg_json: Option<&Json>,
  sub: &str,
  ctx: ExtCtx<'_>,
) -> Option<PathBuf> {
  dts_candidates(pkg_dir, pkg_json, sub)
    .into_iter()
    .find(|p| dts_tags::stays_inside(pkg_dir, p) && ext_is_file(ctx, p) && is_dts_path(p))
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
  let iface = bare_pkg_interface(db, package, specifier)?;
  let module_key = format!("node_modules/{}", iface.pkg);
  let (signature, dts) = iface.tag("fn", imported)?;
  parse_fn_signature(&signature, &module_key).map(|ty| (ty, dts))
}

/// The `@togi fn …` tag body of `imported` from bare package
/// `specifier`, attributes included, with its parameter count.
pub(crate) fn bare_pkg_fn_tag(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  imported: &str,
) -> Option<(String, usize)> {
  let iface = bare_pkg_interface(db, package, specifier)?;
  let (sig, _dts) = iface.tag("fn", imported)?;
  let ty = parse_fn_signature(&sig, &format!("node_modules/{}", iface.pkg))?;
  let crate::ty::TypeData::Function { params, .. } = ty.data() else {
    return None;
  };
  Some((sig, params.len()))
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
    /// The built-in bounds on each generic parameter, parallel to
    /// `generics`.
    bounds: Vec<Vec<togi_hir::BuiltinBound>>,
    /// The `#[derive(...)]` traits the tag declares.
    derives: togi_hir::DeriveFlags,
    /// Fields in declaration order.
    fields: BarePkgFields,
  },
  /// `enum Name<…> { … }`.
  Enum {
    /// The discriminant key (`#[tag('…')]`, else `type`).
    tag: String,
    /// Generic parameter names, in order.
    generics: Vec<String>,
    /// The built-in bounds on each generic parameter, parallel to
    /// `generics`.
    bounds: Vec<Vec<togi_hir::BuiltinBound>>,
    /// The `#[derive(...)]` traits the tag declares.
    derives: togi_hir::DeriveFlags,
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
  let iface = bare_pkg_interface(db, package, specifier)?;
  let module_key = format!("node_modules/{}", iface.pkg);
  let tag = |keyword| iface.tag(keyword, imported).map(|(signature, _)| signature);
  tag("struct")
    .and_then(|signature| parse_struct_tag(&signature, &module_key))
    .or_else(|| tag("enum").and_then(|signature| parse_enum_tag(&signature, &module_key)))
    .map(|(_, decl)| decl)
}

/// The lowered signature of the exported method `receiver$method`
/// (or, when `receiver` is empty, the plain function `method`) from
/// bare package `specifier`'s `@togi` interface, if any.
///
/// Receiver generics carry the type's owner and merged bounds (the
/// struct's bounds plus any the receiver narrowed to), the
/// function's own carry its owner; bound-evidence parameters are
/// stripped.
#[must_use]
pub fn bare_pkg_method_signature(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  receiver: &str,
  method: &str,
) -> Option<crate::signatures::FnSignature> {
  let iface = bare_pkg_interface(db, package, specifier)?;
  let module_key = format!("node_modules/{}", iface.pkg);
  let js_name = if receiver.is_empty() {
    method.to_owned()
  } else {
    format!("{receiver}${method}")
  };
  let (signature, _dts) = iface.tag("fn", &js_name)?;
  // An aliased receiver (`Item as Renamed`, exported `Renamed$label`)
  // resolves cleanly alongside the origin: rewrite the origin
  // receiver name in the tag to the exported one, so the `self`
  // (and any returned) type parses as the nominal the consumer
  // named.
  let signature = if receiver.is_empty() {
    signature
  } else {
    match iface.tag_origin("fn", &js_name) {
      Some(origin) if !origin.starts_with(&format!("{receiver}$")) => {
        let origin_receiver = origin.split('$').next().unwrap_or(&origin);
        if origin_receiver == receiver {
          signature
        } else {
          rewrite_receiver_name(&signature, origin_receiver, receiver)
        }
      },
      _ => signature,
    }
  };
  let decl = if receiver.is_empty() {
    None
  } else {
    iface
      .tag("struct", receiver)
      .and_then(|(tag, _)| parse_struct_tag(&tag, &module_key))
      .map(|(_, decl)| decl)
      .or_else(|| {
        iface
          .tag("enum", receiver)
          .and_then(|(tag, _)| parse_enum_tag(&tag, &module_key))
          .map(|(_, decl)| decl)
      })
  };
  parse_bare_fn_tag(
    &signature,
    &module_key,
    if receiver.is_empty() {
      None
    } else {
      Some(receiver)
    },
    method,
    decl.as_ref(),
  )
}

/// The lowered signature of the plain exported function `name`
/// from bare package `specifier`, with its generic bounds intact
/// (unlike [`bare_pkg_fn_type`], which discards them), if any.
#[must_use]
pub fn bare_pkg_fn_signature(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  name: &str,
) -> Option<crate::signatures::FnSignature> {
  bare_pkg_method_signature(db, package, specifier, "", name)
}

/// The exported method names on `receiver` in bare package
/// `specifier`'s `@togi` interface, in declaration order.
#[must_use]
pub fn bare_pkg_method_names(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  receiver: &str,
) -> Vec<String> {
  let Some(iface) = bare_pkg_interface(db, package, specifier) else {
    return Vec::new();
  };
  let prefix = format!("{receiver}$");
  iface
    .tags
    .iter()
    .filter(|((keyword, _), _)| keyword == "fn")
    .filter_map(|((_, name), _)| name.strip_prefix(&prefix).map(ToOwned::to_owned))
    .collect()
}

/// The lowered signature of the export named `js_name` (`Type$name`
/// for a method, the plain name otherwise) from bare package
/// `specifier`, for codegen's bound-evidence recovery.
#[must_use]
pub fn bare_pkg_signature_by_js_name(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  js_name: &str,
) -> Option<crate::signatures::FnSignature> {
  match js_name.rsplit_once('$') {
    Some((receiver, method)) if !receiver.is_empty() && !method.is_empty() =>
      bare_pkg_method_signature(db, package, specifier, receiver, method),
    _ => bare_pkg_method_signature(db, package, specifier, "", js_name),
  }
}

/// Replaces whole-identifier occurrences of `from` with `to` in a
/// `@togi fn` tag (the receiver rewrite for an aliased re-export).
fn rewrite_receiver_name(signature: &str, from: &str, to: &str) -> String {
  let is_ident = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '$';
  let mut out = String::with_capacity(signature.len());
  let mut rest = signature;
  while let Some(at) = rest.find(from) {
    let before_ok = rest[.. at]
      .chars()
      .next_back()
      .is_none_or(|ch| !is_ident(ch));
    let after_ok = rest[at + from.len() ..]
      .chars()
      .next()
      .is_none_or(|ch| !is_ident(ch));
    out.push_str(&rest[.. at]);
    if before_ok && after_ok {
      out.push_str(to);
    } else {
      out.push_str(from);
    }
    rest = &rest[at + from.len() ..];
  }
  out.push_str(rest);
  out
}

/// Parses one trusted `@togi fn …` tag into a [`crate::signatures::FnSignature`];
/// `receiver` is the method's type, `decl` its declaration if read.
#[allow(
  clippy::too_many_lines,
  reason = "one pass over the tag: generics split, receiver merge, params, result"
)]
fn parse_bare_fn_tag(
  signature: &str,
  module: &str,
  receiver: Option<&str>,
  method: &str,
  decl: Option<&BarePkgTypeDecl>,
) -> Option<crate::signatures::FnSignature> {
  let body = strip_attrs(signature);
  let after_fn = body.strip_prefix("fn")?.trim_start();
  let name_end = after_fn
    .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
    .unwrap_or(after_fn.len());
  if &after_fn[.. name_end] != method {
    return None;
  }
  let rest = after_fn[name_end ..].trim_start();
  let (generics, rest) = if let Some(stripped) = rest.strip_prefix('<') {
    let full = format!("<{stripped}");
    let close = matching(&full, 0, '<', '>')?;
    let parsed = parse_generics_text(&full[1 .. close]);
    (parsed, rest[close + 1 ..].trim_start())
  } else {
    ((Vec::new(), Vec::new()), rest)
  };
  let (tag_generics, tag_bounds) = generics;
  let open = rest.find('(')?;
  let close = matching(rest, open, '(', ')')?;
  let params_text = &rest[open + 1 .. close];
  let tail = &rest[close + 1 ..];
  let arrow = tail.find("->")?;
  let (ret_text, row_text) = split_with(tail[arrow + 2 ..].trim());
  let param_texts: Vec<String> = if params_text.trim().is_empty() {
    Vec::new()
  } else {
    split_top_level(params_text, ',')
      .into_iter()
      .filter(|text| !is_evidence_param(text, &tag_generics))
      .collect()
  };
  // Receiver generics: the type declaration's own parameters when
  // read, else the generic arguments of a `self: Type<…>` parameter.
  let decl_head: Option<(&[String], &[Vec<togi_hir::BuiltinBound>])> = match decl {
    Some(
      BarePkgTypeDecl::Struct {
        generics, bounds, ..
      }
      | BarePkgTypeDecl::Enum {
        generics, bounds, ..
      },
    ) => Some((generics, bounds)),
    None => None,
  };
  let receiver_params: Vec<String> = if let Some((names, _)) = decl_head {
    names.to_vec()
  } else if receiver.is_some() {
    param_texts.first().map_or_else(Vec::new, |first| {
      let ty_text = param_ty_text(first).trim();
      match ty_text.find('<') {
        Some(lt) if matching(ty_text, lt, '<', '>').is_some_and(|c| c == ty_text.len() - 1) =>
          split_top_level(&ty_text[lt + 1 .. ty_text.len() - 1], ',')
            .iter()
            .map(|arg| arg.trim().to_owned())
            .filter(|arg| tag_generics.contains(arg))
            .collect(),
        _ => Vec::new(),
      }
    })
  } else {
    Vec::new()
  };
  let tag_bound_for = |name: &str| -> Vec<togi_hir::BuiltinBound> {
    tag_generics
      .iter()
      .position(|generic| generic == name)
      .and_then(|index| tag_bounds.get(index).cloned())
      .unwrap_or_default()
  };
  let type_generic_bounds: Vec<Vec<togi_hir::BuiltinBound>> = receiver_params
    .iter()
    .enumerate()
    .map(|(index, name)| {
      let mut merged = decl_head
        .and_then(|(_, bounds)| bounds.get(index).cloned())
        .unwrap_or_default();
      for bound in tag_bound_for(name) {
        if !merged.contains(&bound) {
          merged.push(bound);
        }
      }
      merged
    })
    .collect();
  let own_generics: Vec<String> = tag_generics
    .iter()
    .filter(|name| !receiver_params.contains(name))
    .cloned()
    .collect();
  let own_bounds: Vec<Vec<togi_hir::BuiltinBound>> = own_generics
    .iter()
    .map(|name| tag_bound_for(name))
    .collect();
  let type_owner = receiver.map_or_else(String::new, |name| format!("{module}#{name}"));
  let owner = receiver.map_or_else(
    || format!("{module}#{method}"),
    |name| format!("{module}#{name}::{method}"),
  );
  let generic_owners: Vec<(String, u32)> = tag_generics
    .iter()
    .map(|name| {
      receiver_params
        .iter()
        .position(|param| param == name)
        .map_or_else(
          || {
            let index = own_generics
              .iter()
              .position(|param| param == name)
              .unwrap_or(u32::MAX as usize);
            (owner.clone(), u32::try_from(index).unwrap_or(u32::MAX))
          },
          |index| (type_owner.clone(), u32::try_from(index).unwrap_or(u32::MAX)),
        )
    })
    .collect();
  let ctx = TypeCtx {
    generics: tag_generics.clone(),
    generic_owners,
    owner: owner.clone(),
    module: module.to_owned(),
  };
  let params: Vec<crate::signatures::ParamSig> = param_texts
    .iter()
    .enumerate()
    .map(|(index, text)| {
      let head = top_level_colon(text).map_or_else(
        || text.trim().to_owned(),
        |colon| {
          text[.. colon]
            .trim()
            .trim_start_matches("mut ")
            .trim()
            .to_owned()
        },
      );
      let name = if head.is_empty() || head.starts_with('$') {
        format!("arg{index}")
      } else {
        head
      };
      crate::signatures::ParamSig {
        name,
        ty: Some(parse_type(param_ty_text(text), &ctx)),
        mutable: text.trim_start().starts_with("mut "),
        pattern_text: None,
      }
    })
    .collect();
  let row = row_text.map_or_else(EffectRow::empty, |text| parse_row(text, &ctx));
  Some(crate::signatures::FnSignature {
    name: method.to_owned(),
    exported: true,
    receiver_type_name: receiver.map(ToOwned::to_owned),
    has_self: receiver.is_some() && params.first().is_some_and(|param| param.name == "self"),
    type_generic_params: receiver_params,
    type_generic_bounds,
    type_owner,
    generic_params: own_generics,
    generic_bounds: own_bounds,
    owner,
    params,
    return_type: Some(parse_type(ret_text, &ctx)),
    effects: Some(row),
    issues: Vec::new(),
  })
}

/// Whether an `@togi-interface` version is one this build reads
/// precisely (the current version and the one before, ADR-0028).
fn interface_readable(version: u32) -> bool {
  (PREVIOUS_INTERFACE_VERSION ..= SUPPORTED_INTERFACE_VERSION).contains(&version)
}

/// One trusted `@togi` tag reachable from a package's entry
/// `.d.ts`, keyed by `(keyword, exported name)`: its origin file
/// (inside the package) and the name the declaration has there.
/// An alias re-export maps the exported name to a differently
/// named origin, so the two halves of the key need not match.
type InterfaceTag = ((String, String), (PathBuf, String));

/// The resolved `@togi` interface of `specifier`: its package, the
/// entry `.d.ts`, every file reached from it through re-exports
/// (for signature lookup), and the tag table those files export.
/// `None` when no readable supported interface resolves
/// (uninstalled, non-togi, or an unreadable version, which warns
/// once as in [`bare_pkg_fn_type_with_origin`]).
struct BareInterface {
  pkg: String,
  /// `(keyword, exported name) -> (origin file, origin name)`, in
  /// first-exported order.
  tags: Vec<InterfaceTag>,
  /// Every `.d.ts` text the tags were collected from, by path.
  texts: BTreeMap<PathBuf, String>,
}

impl BareInterface {
  /// The trusted `@togi <keyword> …` signature exported as `name`,
  /// with the path of the file declaring it.
  fn tag(&self, keyword: &str, name: &str) -> Option<(String, PathBuf)> {
    let ((_, _), (file, origin)) = self
      .tags
      .iter()
      .find(|((found_keyword, found_name), _)| found_keyword == keyword && found_name == name)?;
    let text = self.texts.get(file)?;
    Some((dts_tags::declared_tag(text, keyword, origin)?, file.clone()))
  }

  /// The origin (declaring-file) name the tag exported as `name`
  /// maps to, if any.
  fn tag_origin(&self, keyword: &str, name: &str) -> Option<String> {
    self
      .tags
      .iter()
      .find(|((found_keyword, found_name), _)| found_keyword == keyword && found_name == name)
      .map(|(_, (_, origin))| origin.clone())
  }
}

/// A re-export statement of a `.d.ts`: `export * from …` (namespace
/// re-exports excluded, their names are not top-level exports) or
/// `export { A, B as C } from …`, with its module specifier.
enum DtsReexport {
  Star(String),
  Named(Vec<(String, String)>, String),
}

/// The word `word` in `text` at or after `from`, skipping matches
/// glued to identifier characters (`export` inside `reexport`).
fn find_word(text: &str, word: &str) -> Option<usize> {
  let ident = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '$';
  let mut from = 0_usize;
  while let Some(at) = text[from ..].find(word) {
    let start = from + at;
    let end = start + word.len();
    let before_ok = text[.. start]
      .chars()
      .next_back()
      .is_none_or(|ch| !ident(ch));
    let after_ok = text[end ..].chars().next().is_none_or(|ch| !ident(ch));
    if before_ok && after_ok {
      return Some(start);
    }
    from = start + 1;
  }
  None
}

/// The first quoted string of `text`, decoded (escapes kept
/// literal except for the quote and backslash, enough for module
/// specifiers).
fn quoted_specifier(text: &str) -> Option<String> {
  let text = text.trim_start();
  let quote = text.chars().next()?;
  if quote != '\'' && quote != '"' {
    return None;
  }
  let mut out = String::new();
  let mut chars = text[1 ..].chars();
  while let Some(ch) = chars.next() {
    match ch {
      '\\' => match chars.next() {
        Some(escaped @ ('\'' | '"' | '\\')) => out.push(escaped),
        Some(other) => {
          out.push('\\');
          out.push(other);
        },
        None => out.push('\\'),
      },
      ch if ch == quote => return Some(out),
      _ => out.push(ch),
    }
  }
  None
}

/// Whether `name` is a plain identifier usable as an export name.
fn is_export_name(name: &str) -> bool {
  !name.is_empty()
    && name
      .chars()
      .next()
      .is_some_and(|ch| ch.is_alphabetic() || ch == '_' || ch == '$')
    && name
      .chars()
      .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
}

/// Every `export *` / `export { … }` re-export statement of a
/// `.d.ts`, wherever line breaks fall inside the statement.
fn dts_reexports(text: &str) -> Vec<DtsReexport> {
  let mut out = Vec::new();
  let mut rest = text;
  while let Some(at) = find_word(rest, "export") {
    let after = &rest[at + "export".len() ..];
    let Some(end) = after.find(';') else {
      break;
    };
    let statement = &after[.. end];
    rest = &after[end + 1 ..];
    // The `from` introducing the specifier follows the braces (a
    // specifier may itself be named `from`).
    let search_from = statement
      .find('{')
      .and_then(|open| statement[open ..].find('}').map(|close| open + close + 1))
      .unwrap_or(0);
    let Some(from) = find_word(&statement[search_from ..], "from").map(|at| at + search_from)
    else {
      continue;
    };
    let Some(specifier) = quoted_specifier(&statement[from + "from".len() ..]) else {
      continue;
    };
    let body = statement[.. from].trim();
    let body = body
      .strip_prefix("type ")
      .or_else(|| body.strip_prefix("type\t"))
      .map_or(body, |tail| tail.trim_start())
      .trim();
    if body.starts_with('*') {
      if !body.contains(" as ") {
        out.push(DtsReexport::Star(specifier));
      }
    } else if let Some(close) = body.find('}') {
      let inner = body
        .trim_start_matches('{')
        .trim_end_matches([' ', '\t', '\n', '\r']);
      let inner = &inner[.. inner.find('}').unwrap_or(inner.len()).min(close)];
      let mut named = Vec::new();
      for part in inner.split(',') {
        let part = part.trim();
        let part = part
          .strip_prefix("type ")
          .or_else(|| part.strip_prefix("type\t"))
          .map_or(part, |tail| tail.trim_start())
          .trim();
        if part.is_empty() {
          continue;
        }
        let (original, alias) = match part.split_once(" as ") {
          Some((original, alias)) => (original.trim(), alias.trim()),
          None => (part, part),
        };
        if is_export_name(original) && is_export_name(alias) {
          named.push((original.to_owned(), alias.to_owned()));
        }
      }
      out.push(DtsReexport::Named(named, specifier));
    }
  }
  out
}

/// The `.d.ts` a relative re-export specifier written in `from_file`
/// names inside `pkg_dir`: `.js` to `.d.ts` and friends (the same
/// candidates [`add_candidate`] tries for an entry, relative to the
/// re-exporting file). A path leaving the package never resolves.
fn resolve_relative_dts(
  from_file: &Path,
  specifier: &str,
  pkg_dir: &Path,
  ctx: ExtCtx<'_>,
) -> Option<PathBuf> {
  if !specifier.starts_with("./") && !specifier.starts_with("../") {
    return None;
  }
  let base = from_file.parent()?.join(specifier);
  let mut candidates: Vec<PathBuf> = Vec::new();
  if is_dts_path(&base) {
    candidates.push(base.clone());
  }
  let name = base
    .file_name()
    .and_then(|name| name.to_str())
    .unwrap_or_default();
  match base.extension().and_then(|ext| ext.to_str()) {
    Some("js") => candidates.push(base.with_extension("d.ts")),
    Some("mjs") => {
      candidates.push(base.with_extension("d.mts"));
      candidates.push(base.with_extension("d.ts"));
    },
    Some("cjs") => {
      candidates.push(base.with_extension("d.cts"));
      candidates.push(base.with_extension("d.ts"));
    },
    _ if !name.contains('.') => {
      candidates.push(base.with_extension("d.ts"));
      candidates.push(base.with_extension("d.mts"));
      candidates.push(base.with_extension("d.cts"));
      candidates.push(base.join("index.d.ts"));
      candidates.push(base.join("index.d.mts"));
      candidates.push(base.join("index.d.cts"));
    },
    _ => {},
  }
  candidates
    .into_iter()
    .find(|candidate| dts_tags::stays_inside(pkg_dir, candidate) && ext_is_file(ctx, candidate))
}

/// Collects the exported `@togi` tags of one `.d.ts` and, through
/// its re-exports, of the files they name (recursively, cycle-
/// safe, never leaving the package). A named re-export brings in
/// the named origin under its alias, plus the origin's
/// `Name$companion` tags under their own names; a star brings in
/// everything the target exports. Files whose interface version
/// this build cannot read contribute no tags (the plain-`.d.ts`
/// fallback covers them), warning once like the entry does.
struct InterfaceCollector<'a> {
  db: &'a dyn Db,
  package: Package,
  pkg: String,
  pkg_dir: PathBuf,
  texts: BTreeMap<PathBuf, String>,
  visited: BTreeSet<PathBuf>,
}

impl InterfaceCollector<'_> {
  fn collect(&mut self, file: &Path, text: &str, depth: usize) -> Vec<InterfaceTag> {
    let mut out: Vec<InterfaceTag> = Vec::new();
    if depth > 32 {
      return out;
    }
    let key = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    if !self.visited.insert(key) {
      return out;
    }
    self
      .texts
      .entry(file.to_path_buf())
      .or_insert_with(|| text.to_owned());
    for keyword in ["fn", "struct", "enum", "type", "effect"] {
      for tag in dts_tags::declared_tags(text, keyword) {
        push_tag(
          &mut out,
          (
            (keyword.to_owned(), tag.name.clone()),
            (file.to_path_buf(), tag.name),
          ),
        );
      }
    }
    let ctx = Some((self.db, self.package));
    for reexport in dts_reexports(text) {
      let (specifier, named) = match &reexport {
        DtsReexport::Star(specifier) => (specifier, None),
        DtsReexport::Named(list, specifier) => (specifier, Some(list)),
      };
      let Some(target) = resolve_relative_dts(file, specifier, &self.pkg_dir, ctx) else {
        continue;
      };
      let Some(target_text) = ext_text(ctx, &target) else {
        continue;
      };
      match interface_version(&target_text) {
        Some(version) if interface_readable(version) => {},
        Some(_) => {
          warn_unreadable_interface(&self.pkg, &target);
          continue;
        },
        None if has_togi_tags(&target_text) => {
          warn_unreadable_interface(&self.pkg, &target);
          continue;
        },
        None => continue,
      }
      let sub = self.collect(&target, &target_text, depth + 1);
      match named {
        None =>
          for entry in sub {
            push_tag(&mut out, entry);
          },
        Some(list) =>
          for (original, alias) in list {
            let prefix = format!("{original}$");
            for ((keyword, name), origin) in &sub {
              if name == original {
                push_tag(&mut out, ((keyword.clone(), alias.clone()), origin.clone()));
              } else if let Some(suffix) = name.strip_prefix(&prefix) {
                // A companion/method tag (`Item$label`) is reachable
                // under its origin name and, under an alias
                // (`Item as Renamed`), under the exported name
                // (`Renamed$label`) — the name a consumer naming
                // `Renamed` resolves the receiver by.
                push_tag(&mut out, ((keyword.clone(), name.clone()), origin.clone()));
                if alias != original {
                  push_tag(
                    &mut out,
                    (
                      (keyword.clone(), format!("{alias}${suffix}")),
                      origin.clone(),
                    ),
                  );
                }
              }
            }
          },
      }
    }
    out
  }
}

fn push_tag(tags: &mut Vec<InterfaceTag>, entry: InterfaceTag) {
  if !tags.contains(&entry) {
    tags.push(entry);
  }
}

/// The resolved `@togi` interface of `specifier`, following
/// re-export chains within the package's `.d.ts` files (barrel
/// entries). `None` when no readable supported interface resolves
/// (uninstalled, non-togi, or an unreadable version, which warns
/// once as in [`bare_pkg_fn_type_with_origin`]).
fn bare_pkg_interface(db: &dyn Db, package: Package, specifier: &str) -> Option<BareInterface> {
  let ctx = Some((db, package));
  let (pkg, sub) = split_bare(specifier)?;
  let root = package.root(db);
  let pkg_dir = find_pkg_dir(root, &pkg, ctx)?;
  let pkg_json = fs_read_json(ctx, &pkg_dir.join("package.json"));
  let dts = resolve_dts(&pkg_dir, pkg_json.as_ref(), &sub, ctx)?;
  let text = external_text(db, package, togi_db::external::path_key(&dts))?;
  match interface_version(&text) {
    Some(version) if interface_readable(version) => {},
    // A newer format than this build reads: plain-`.d.ts` fallback.
    Some(_) => {
      warn_unreadable_interface(&pkg, &dts);
      return None;
    },
    // Tags survived but the header is gone: a stripped togi package.
    None if has_togi_tags(&text) => {
      warn_unreadable_interface(&pkg, &dts);
      return None;
    },
    None => return None,
  }
  let mut collector = InterfaceCollector {
    db,
    package,
    pkg: pkg.clone(),
    pkg_dir,
    texts: BTreeMap::new(),
    visited: BTreeSet::new(),
  };
  let tags = collector.collect(&dts, &text, 0);
  Some(BareInterface {
    pkg,
    tags,
    texts: collector.texts,
  })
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
  let token = clause?.source().ok()?.value_token().ok()?;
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
      TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION
        if TogiExportDefaultDeclaration::cast(node).is_some() =>
      {
        out.insert("default".to_owned());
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
  dts_surface::interface_version(dts, true)
}

/// Whether `text` carries any `@togi` tag; see
/// `togi_db::dts_surface::has_togi_tags`.
fn has_togi_tags(text: &str) -> bool {
  dts_surface::has_togi_tags(text)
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

fn strip_attrs(signature: &str) -> &str {
  dts_surface::strip_attrs(signature)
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
  dts_surface::split_top_level_trimmed(text, sep)
}

/// The text after the top-level ` with ` in `text`, if any.
fn split_with(text: &str) -> (&str, Option<&str>) {
  dts_surface::find_top_level_str(text, " with ").map_or((text, None), |index| {
    (&text[.. index], Some(text[index + 6 ..].trim()))
  })
}

struct TypeCtx {
  generics: Vec<String>,
  /// Per-generic `(owner, index within that owner)` parallel to
  /// `generics` (a method's receiver parameters carry the type's
  /// owner and indexes, its own the function's); empty falls back
  /// to `owner` with the combined index for every parameter.
  generic_owners: Vec<(String, u32)>,
  owner: String,
  module: String,
}

impl TypeCtx {
  fn owner_at(&self, index: usize) -> (String, u32) {
    self
      .generic_owners
      .get(index)
      .cloned()
      .unwrap_or_else(|| (self.owner.clone(), u32::try_from(index).unwrap_or(u32::MAX)))
  }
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
        let (owner, param_index) = ctx.owner_at(idx);
        return Type::param(owner, param_index, name.to_owned());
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
  dts_surface::matching(text, open, open_ch, close_ch)
}

fn top_level_colon(text: &str) -> Option<usize> {
  dts_surface::find_top_level_arrow_aware(text, ':')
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
    // A lowercase term naming one of the declaration's generics is
    // its effect parameter (`with e`, ADR-0007), not a concrete
    // effect: importers freshen it per use like a type parameter.
    if bare
      .chars()
      .next()
      .is_some_and(|first| first.is_lowercase() || first == '_')
      && let Some(index) = ctx.generics.iter().position(|g| g == bare)
    {
      let (owner, param_index) = ctx.owner_at(index);
      out.vars.push(crate::ty::EffectVar::Param {
        owner,
        index: param_index,
        name: bare.to_owned(),
      });
      continue;
    }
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
/// Parses generic parameter texts (`T: Eq + Ord`, `U`, `e`) into
/// `(names, bounds)` with bounds parallel to names. Unknown bound
/// names are dropped (they are not built-in bounds).
fn parse_generics_text(inner: &str) -> (Vec<String>, Vec<Vec<togi_hir::BuiltinBound>>) {
  let mut names = Vec::new();
  let mut bounds: Vec<Vec<togi_hir::BuiltinBound>> = Vec::new();
  if inner.trim().is_empty() {
    return (names, bounds);
  }
  for part in split_top_level(inner, ',') {
    let part = part.trim().trim_start_matches("type ").trim();
    if part.is_empty() {
      continue;
    }
    let (name_text, bounds_text) = top_level_colon(part).map_or((part, None), |colon| {
      (part[.. colon].trim(), Some(part[colon + 1 ..].trim()))
    });
    let name = name_text
      .split_whitespace()
      .next()
      .unwrap_or_default()
      .trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '_'))
      .to_owned();
    if name.is_empty() {
      continue;
    }
    let mut declared = Vec::new();
    if let Some(bounds_text) = bounds_text {
      for piece in split_top_level(bounds_text, '+') {
        let piece = piece.trim();
        let bare = piece.rsplit("::").next().unwrap_or(piece);
        if let Some(bound) = togi_hir::BuiltinBound::from_name(bare)
          && !declared.contains(&bound)
        {
          declared.push(bound);
        }
      }
    }
    names.push(name);
    bounds.push(declared);
  }
  (names, bounds)
}

/// Whether the parameter text `param` is a bound-evidence parameter
/// (`$eq_T`, `$ord_T$2`, …) for one of `generics`: emitted by
/// `togi_dts` after the written parameters, never a written one.
fn is_evidence_param(param: &str, generics: &[String]) -> bool {
  let Some(colon) = top_level_colon(param) else {
    return false;
  };
  let head = param[.. colon].trim();
  let Some(rest) = head.strip_prefix('$') else {
    return false;
  };
  let Some((bound_name, generic)) = rest.split_once('_') else {
    return false;
  };
  if togi_hir::BuiltinBound::from_name(
    &bound_name
      .chars()
      .next()
      .map_or_else(String::new, |first| first.to_ascii_uppercase().to_string()),
  )
  .is_none()
    && !matches!(
      bound_name.to_ascii_lowercase().as_str(),
      "eq" | "ord" | "hash" | "inspect"
    )
  {
    return false;
  }
  let generic = match generic.rsplit_once('$') {
    Some((base, suffix)) if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) =>
      base,
    _ => generic,
  };
  generics.iter().any(|name| name == generic)
}

/// The `#[derive(...)]` traits a tag signature declares.
fn tag_derives(signature: &str) -> togi_hir::DeriveFlags {
  let mut flags = togi_hir::DeriveFlags::default();
  let Some(start) = signature.find("derive(") else {
    return flags;
  };
  let rest = &signature[start + "derive(".len() ..];
  let Some(end) = rest.find(')') else {
    return flags;
  };
  for part in rest[.. end].split(',') {
    match part.trim() {
      "Eq" => flags.eq = true,
      "Ord" => flags.ord = true,
      "Inspect" => flags.inspect = true,
      "Decode" => flags.decode = true,
      "Encode" => flags.encode = true,
      "Default" => flags.default = true,
      "Hash" => flags.hash = true,
      "Arbitrary" => flags.arbitrary = true,
      _ => {},
    }
  }
  flags
}

/// `None` when the shape is not a plain function or has no
/// parameters/return (an unannotated parameter degrades to
/// `Unknown`, matching the interim discipline).
fn parse_fn_signature(signature: &str, module: &str) -> Option<Type> {
  let name = fn_signature_name(signature)?;
  let body = strip_attrs(signature);
  let after_name = body.strip_prefix("fn")?.trim_start();
  let rest = &after_name[name.len() ..];
  // Optional generics `<T: Eq, E>` between name and `(`.
  let (generics, rest) = if let Some(stripped) = rest.strip_prefix('<') {
    // find matching '>' — reuse matching on a reconstructed view
    let full = format!("<{stripped}");
    let close = matching(&full, 0, '<', '>')?;
    let inner = &full[1 .. close];
    let (gens, _bounds) = parse_generics_text(inner);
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
    generics: generics.clone(),
    generic_owners: Vec::new(),
    owner,
    module: module.to_owned(),
  };
  let params: Vec<Type> = if params_text.trim().is_empty() {
    Vec::new()
  } else {
    split_top_level(params_text, ',')
      .iter()
      .filter(|p| !is_evidence_param(p, &generics))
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

type TagDeclHead<'a> = (
  String,
  Vec<String>,
  Vec<Vec<togi_hir::BuiltinBound>>,
  &'a str,
);

/// The `(name, generics, bounds, rest)` of a `struct`/`enum` tag
/// signature: the identifier after the keyword, any `<…>` generics,
/// and the text after them.
fn tag_decl_head<'a>(signature: &'a str, keyword: &str) -> Option<TagDeclHead<'a>> {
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
    let (generics, bounds) = parse_generics_text(inner);
    return Some((name, generics, bounds, rest[close + 1 ..].trim_start()));
  }
  Some((name, Vec::new(), Vec::new(), rest))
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
  let (name, generics, bounds, rest) = tag_decl_head(signature, "struct")?;
  let derives = tag_derives(signature);
  let ctx = TypeCtx {
    generics: generics.clone(),
    generic_owners: Vec::new(),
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
  Some((name, BarePkgTypeDecl::Struct {
    generics,
    bounds,
    derives,
    fields,
  }))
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
  let (name, generics, bounds, rest) = tag_decl_head(signature, "enum")?;
  let derives = tag_derives(signature);
  let ctx = TypeCtx {
    generics: generics.clone(),
    generic_owners: Vec::new(),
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
    bounds,
    derives,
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
  dts_surface::param_accepts_promise_in_text(
    &text,
    imported,
    arg_name,
    arg_index,
    dts_surface::PromiseUnionMode::AnyPromiseFirst,
  )
}

#[cfg(test)]
mod tests;
