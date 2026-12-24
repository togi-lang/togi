use super::{
  BTreeMap,
  BTreeSet,
  BindingKind,
  ConstructorKind,
  ConstructorTarget,
  Db,
  EnumItem,
  ExportedDecl,
  ImportBindingKind,
  Item,
  ModuleItemTree,
  Package,
  SourceFile,
  StructItem,
  exported_decl,
  imports::split_bare_specifier,
  module_item_tree,
  target_module,
};

/// An enum declaration's constructor data, independent of the owning
/// tree's type arena (field types never matter to resolution).
#[derive(Debug, Clone)]
pub(super) struct EnumDecl {
  /// The declaration this enum was traced to — `module path` + declared
  /// name — so the same enum reached under two local names (a direct
  /// import and a barrel alias) is one enum for bare-variant purposes.
  pub(super) origin: (String, String),
  /// The name this enum is usable under in the importing module.
  pub(super) name: String,
  /// The discriminant key (ADR-0020).
  pub(super) tag: String,
  /// Variants in declaration order: name and declared field names.
  pub(super) variants: Vec<(String, Vec<Option<String>>)>,
}

impl EnumDecl {
  pub(super) fn from_item(item: &EnumItem, local_name: &str) -> Self {
    Self {
      origin: (String::new(), item.name.clone()),
      name: local_name.to_owned(),
      tag: item.tag.clone(),
      variants: item
        .variants
        .iter()
        .map(|variant| {
          (
            variant.name.clone(),
            variant
              .fields
              .iter()
              .map(|field| field.name.clone())
              .collect(),
          )
        })
        .collect(),
    }
  }

  pub(super) fn target(&self, variant: &str) -> Option<ConstructorTarget> {
    self
      .variants
      .iter()
      .find(|(name, _)| name == variant)
      .map(|(name, fields)| ConstructorTarget {
        kind: ConstructorKind::Variant,
        enum_name: self.name.clone(),
        name: name.clone(),
        tag: self.tag.clone(),
        fields: fields.clone(),
        invariants: Vec::new(),
      })
  }
}

/// The constructor target of a struct declaration.
pub(super) fn struct_target(item: &StructItem) -> ConstructorTarget {
  ConstructorTarget {
    kind: ConstructorKind::Struct,
    enum_name: String::new(),
    name: item.name.clone(),
    tag: String::new(),
    fields: item.fields.iter().map(|field| field.name.clone()).collect(),
    invariants: item.invariants.clone(),
  }
}

/// The built-in `Option`/`Result` variants (ADR-0015).
pub(super) fn builtin_variant(name: &str) -> Option<ConstructorTarget> {
  let (kind, fields) = match name {
    "Some" => (ConstructorKind::Some, vec![Some("value".to_owned())]),
    "None" => (ConstructorKind::None, Vec::new()),
    "Ok" => (ConstructorKind::Ok, vec![Some("value".to_owned())]),
    "Err" => (ConstructorKind::Err, vec![Some("error".to_owned())]),
    _ => return None,
  };
  Some(ConstructorTarget {
    kind,
    enum_name: String::new(),
    name: name.to_owned(),
    tag: String::new(),
    fields,
    invariants: Vec::new(),
  })
}

/// The constructors in scope for one module: its own declarations, the
/// declarations its imports bring in (traced to their origins), and its
/// namespace imports. Built from position-free item trees only.
#[derive(Default)]
pub(super) struct CtorEnv {
  /// Local struct declarations, by name.
  pub(super) local_structs: BTreeMap<String, ConstructorTarget>,
  /// Local enum declarations, in source order.
  pub(super) local_enums: Vec<EnumDecl>,
  /// Imported structs, by local name.
  pub(super) imported_structs: BTreeMap<String, ConstructorTarget>,
  /// Imported enums, in import order (each under its local name).
  pub(super) imported_enums: Vec<EnumDecl>,
  /// Namespace imports (direct or through a re-exported namespace), by
  /// local name: the module whose exports they stand for.
  pub(super) namespaces: BTreeMap<String, SourceFile>,
  /// Locals of imports that failed to link (missing extension, unresolved
  /// module, or missing export): they resolve as unknown values, so no
  /// follow-on diagnostic is reported for them — nor, while any import
  /// failed, for `PascalCase` names that may be variants of an imported
  /// enum whose module never linked (ADR-0031 cascade suppression).
  pub(super) failed_import_locals: BTreeSet<String>,
}

impl CtorEnv {
  pub(super) fn struct_in_scope(&self, name: &str) -> Option<ConstructorTarget> {
    self
      .local_structs
      .get(name)
      .or_else(|| self.imported_structs.get(name))
      .cloned()
  }

  /// Every constructor a bare `name` could denote, in scope order:
  /// local enums, imported enums, then built-in `Option`/`Result`.
  pub(super) fn variant_candidates(&self, name: &str) -> Vec<ConstructorTarget> {
    let mut out = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for decl in self.local_enums.iter().chain(&self.imported_enums) {
      // The same origin enum under two local names is one candidate.
      if !seen.insert((decl.origin.0.clone(), decl.origin.1.clone())) {
        continue;
      }
      if let Some(target) = decl.target(name) {
        out.push(target);
      }
    }
    if let Some(target) = builtin_variant(name) {
      out.push(target);
    }
    out
  }

  /// Every bare variant name usable in this module, plus the qualified
  /// numeric constants: the candidates an unknown-variant suggestion is
  /// drawn from.
  pub(super) fn variant_names(&self) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = [
      "Some",
      "None",
      "Ok",
      "Err",
      "Number::NaN",
      "Number::Infinity",
    ]
    .iter()
    .map(|name| (*name).to_owned())
    .collect();
    for decl in self.local_enums.iter().chain(&self.imported_enums) {
      for (variant, _) in &decl.variants {
        names.insert(variant.clone());
      }
    }
    names
  }

  /// Resolves `Type::Item` against the enums in scope (built-in
  /// `Option`/`Result` first, as before) and then the imported/local
  /// enums usable under `ty`.
  pub(super) fn qualified_variant(&self, ty: &str, item: &str) -> Option<ConstructorTarget> {
    match ty {
      "Option" => {
        return builtin_variant(item)
          .filter(|target| matches!(target.kind, ConstructorKind::Some | ConstructorKind::None));
      },
      "Result" => {
        return builtin_variant(item)
          .filter(|target| matches!(target.kind, ConstructorKind::Ok | ConstructorKind::Err));
      },
      _ => {},
    }
    for decl in self.local_enums.iter().chain(&self.imported_enums) {
      if decl.name == ty
        && let Some(target) = decl.target(item)
      {
        return Some(target);
      }
    }
    None
  }
}

/// Whether `target` is a variant whose single field has no name: it is
/// stored under `value` (ADR-0021), not under `'0'`.
pub(super) fn single_unnamed_variant(target: &ConstructorTarget) -> bool {
  target.kind == ConstructorKind::Variant && target.fields.len() == 1 && target.fields[0].is_none()
}

/// The runtime key of a constructor field at `index`: `None` when the
/// field is the value itself (`Some(x)`, a newtype struct), the declared
/// name when written, `value` for the unnamed single field of a variant,
/// the index as a string for a bare field type, and `fallback` when no
/// declared field matched.
pub(super) fn field_runtime_key(
  target: &ConstructorTarget,
  index: Option<usize>,
  fallback: &str,
) -> Option<String> {
  if target.kind == ConstructorKind::Some {
    return None;
  }
  match index {
    Some(index) => {
      if target.kind == ConstructorKind::Struct
        && target.fields.len() == 1
        && target.fields[0].is_none()
      {
        return None;
      }
      if single_unnamed_variant(target) {
        return Some("value".to_owned());
      }
      Some(
        target
          .fields
          .get(index)
          .cloned()
          .flatten()
          .unwrap_or_else(|| index.to_string()),
      )
    },
    None => Some(if fallback.is_empty() {
      if single_unnamed_variant(target) {
        "value".to_owned()
      } else {
        "0".to_owned()
      }
    } else {
      fallback.to_owned()
    }),
  }
}

/// What `module` declares as `imported` (a struct or enum declaration),
/// whether or not it exports it: the lenient fallback for a failed import
/// (a missing export names a declaration the target has but does not
/// export), so its variants still resolve and only the link diagnostic
/// stands.
pub(super) fn lenient_declared_decl(
  db: &dyn Db,
  module: SourceFile,
  imported: &str,
  local_name: &str,
) -> Option<ExportedDecl> {
  let tree = module_item_tree(db, module);
  for item in &tree.items {
    match item {
      Item::Struct(item) if item.name == imported => {
        return Some(ExportedDecl::Struct(struct_target(item)));
      },
      Item::Enum(item) if item.name == imported => {
        let mut decl = EnumDecl::from_item(item, local_name);
        decl.origin = (module.path(db).to_owned(), imported.to_owned());
        return Some(ExportedDecl::Enum(decl));
      },
      _ => {},
    }
  }
  None
}

/// A struct/enum declaration a bare package's `@togi` interface tags
/// export as `imported`, for constructor resolution: HIR needs only
/// names (fields, variants, discriminant) — the typed fields live in
/// `togi_types::pkg_interface`. `None` for uninstalled packages,
/// non-togi or unreadable interfaces, and non-struct/enum exports
/// (the import then resolves as a plain value, as before).
fn bare_pkg_decl(
  db: &dyn Db,
  package: Package,
  source: &str,
  imported: &str,
  local: &str,
) -> Option<ExportedDecl> {
  let (pkg, sub) = split_bare_specifier(source)?;
  let root = package.root(db);
  if root.is_empty() {
    return None;
  }
  let mut pkg_dir = None;
  for anc in std::path::Path::new(root).ancestors() {
    let cand = anc.join("node_modules").join(&pkg);
    if togi_db::external_is_file(
      db,
      package,
      togi_db::external::path_key(&cand.join("package.json")),
    ) || cand.is_dir()
    {
      pkg_dir = Some(cand);
      break;
    }
  }
  let pkg_dir = pkg_dir?;
  let pkg_json: Option<serde_json::Value> = togi_db::external_text(
    db,
    package,
    togi_db::external::path_key(&pkg_dir.join("package.json")),
  )
  .and_then(|text| serde_json::from_str(&text).ok());
  let dts = bare_pkg_dts(db, package, &pkg_dir, pkg_json.as_ref(), &sub)?;
  let text = togi_db::external_text(db, package, togi_db::external::path_key(&dts))?;
  if !interface_readable(&text) {
    return None;
  }
  let origin = format!("node_modules/{pkg}");
  for sig in bare_tag_signatures(&text, "struct") {
    if let Some((name, rest)) = tag_decl_head(&sig, "struct")
      && name == imported
    {
      let fields = tag_field_names(rest);
      return Some(ExportedDecl::Struct(ConstructorTarget {
        kind: ConstructorKind::Struct,
        enum_name: String::new(),
        name: imported.to_owned(),
        tag: String::new(),
        fields,
        invariants: Vec::new(),
      }));
    }
  }
  for sig in bare_tag_signatures(&text, "enum") {
    if let Some((name, rest)) = tag_decl_head(&sig, "enum")
      && name == imported
    {
      let variants = tag_variants(rest);
      // `EnumDecl::from_item` cannot be used (no item tree); these
      // fields are exactly what resolution reads.
      let decl = EnumDecl {
        origin: (origin, imported.to_owned()),
        name: local.to_owned(),
        tag: tag_attr_value(&sig),
        variants,
      };
      return Some(ExportedDecl::Enum(decl));
    }
  }
  None
}

/// Whether `text` carries a readable supported `@togi-interface`
/// version (current or previous, ADR-0028), mirroring
/// `togi_types::pkg_interface::interface_version`.
fn interface_readable(text: &str) -> bool {
  let Some(after) = text.split("@togi-interface").nth(1) else {
    return false;
  };
  let rest = after.trim_start();
  let digits_len = rest.chars().take_while(char::is_ascii_digit).count();
  if digits_len == 0 {
    return false;
  }
  if rest
    .chars()
    .nth(digits_len)
    .is_some_and(|ch| !(ch.is_whitespace() || ch == '*'))
  {
    return false;
  }
  rest[.. digits_len]
    .parse::<u32>()
    .is_ok_and(|version| version <= 1)
}

/// The `.d.ts` a bare specifier's subpath resolves to under
/// `pkg_dir`: the `exports` entry's `types`-preferred strings, then
/// the `types`/`typings` fields, then the conventional fallbacks;
/// no fallback past an `exports` boundary that does not match.
#[allow(
  clippy::too_many_lines,
  reason = "one branch per exports shape, mirroring `togi_types` resolution"
)]
fn bare_pkg_dts(
  db: &dyn Db,
  package: Package,
  pkg_dir: &std::path::Path,
  pkg_json: Option<&serde_json::Value>,
  sub: &str,
) -> Option<std::path::PathBuf> {
  use serde_json::Value as Json;
  let mut cands: Vec<std::path::PathBuf> = Vec::new();
  let mut push_candidate = |rel: &str| {
    let rel = rel.strip_prefix("./").unwrap_or(rel);
    if rel.is_empty() {
      return;
    }
    let path = pkg_dir.join(rel);
    let name = path
      .file_name()
      .and_then(|n| n.to_str())
      .unwrap_or_default()
      .to_owned();
    if name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts") {
      cands.push(path);
      return;
    }
    match path.extension().and_then(|e| e.to_str()) {
      Some("js") => cands.push(path.with_extension("d.ts")),
      Some("mjs") => {
        cands.push(path.with_extension("d.mts"));
        cands.push(path.with_extension("d.ts"));
      },
      Some("cjs") => {
        cands.push(path.with_extension("d.cts"));
        cands.push(path.with_extension("d.ts"));
      },
      None if !name.contains('.') => {
        cands.push(path.with_extension("d.ts"));
        cands.push(path.with_extension("d.mts"));
        cands.push(path.with_extension("d.cts"));
        cands.push(path.join("index.d.ts"));
      },
      _ => {},
    }
  };
  let mut has_exports = false;
  let mut exports_matched = false;
  if let Some(json) = pkg_json
    && let Some(exports) = json.get("exports")
  {
    has_exports = true;
    let key = if sub.is_empty() {
      ".".to_owned()
    } else {
      format!("./{sub}")
    };
    let collect = |value: &Json, strings: &mut Vec<String>| {
      collect_condition_strings(value, strings);
    };
    match exports {
      Json::String(_) | Json::Array(_) =>
        if sub.is_empty() {
          exports_matched = true;
          let mut strings = Vec::new();
          collect(exports, &mut strings);
          for s in strings {
            push_candidate(&s);
          }
        },
      Json::Object(entries) => {
        if !entries.is_empty() && entries.iter().all(|(k, _)| !k.starts_with('.')) {
          if sub.is_empty() {
            exports_matched = true;
            let mut strings = Vec::new();
            collect(exports, &mut strings);
            for s in strings {
              push_candidate(&s);
            }
          }
        } else {
          let mut scored: Vec<(usize, &Json)> = Vec::new();
          for (k, v) in entries {
            let matched = k.find('*').map_or_else(
              || k == &key,
              |star| {
                let (pre, suf) = (&k[.. star], &k[star + 1 ..]);
                key.len() >= pre.len() + suf.len() && key.starts_with(pre) && key.ends_with(suf)
              },
            );
            if matched {
              scored.push((k.find('*').unwrap_or(k.len()), v));
            }
          }
          exports_matched = !scored.is_empty();
          scored.sort_by_key(|entry| std::cmp::Reverse(entry.0));
          for (_, v) in scored {
            let mut strings = Vec::new();
            collect(v, &mut strings);
            for s in strings {
              push_candidate(&s);
            }
          }
        }
      },
      _ => {},
    }
    if sub.is_empty() {
      for field in ["types", "typings"] {
        if let Some(s) = json.get(field).and_then(Json::as_str) {
          push_candidate(s);
        }
      }
    }
    if !exports_matched {
      return None;
    }
  }
  if !has_exports {
    if sub.is_empty() {
      push_candidate("index.d.ts");
      push_candidate("dist/index.d.ts");
    } else {
      push_candidate(&format!("./{sub}"));
    }
  }
  cands
    .into_iter()
    .find(|path| togi_db::external_is_file(db, package, togi_db::external::path_key(path)))
}

/// The string leaves of an exports value, `types`-condition first
/// (a present preferred condition hides the rest, as in Node
/// resolution in `togi_types`).
fn collect_condition_strings(value: &serde_json::Value, out: &mut Vec<String>) {
  use serde_json::Value as Json;
  match value {
    Json::String(s) => out.push(s.clone()),
    Json::Array(items) =>
      for item in items {
        collect_condition_strings(item, out);
      },
    Json::Object(entries) => {
      for key in ["types", "typings", "import", "default", "require"] {
        if let Some(inner) = entries.get(key) {
          collect_condition_strings(inner, out);
          return;
        }
      }
      for (_, inner) in entries {
        collect_condition_strings(inner, out);
      }
    },
    _ => {},
  }
}

/// Every `@togi <keyword> …` tag body in `text`, mirroring
/// `togi_dts::interface::parse_togi_dts_interface`.
fn bare_tag_signatures(text: &str, keyword: &str) -> Vec<String> {
  let mut out = Vec::new();
  let mut rest = text;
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
    let body = after[.. end].trim().trim_start_matches('*').trim();
    let stripped = strip_tag_attrs(body);
    if stripped.starts_with(keyword) && stripped[keyword.len() ..].starts_with(char::is_whitespace)
    {
      out.push(body.to_owned());
    }
    rest = &after[end ..];
  }
  out
}

/// Drops leading `#[…]` attribute groups from a tag signature.
fn strip_tag_attrs(signature: &str) -> &str {
  let mut body = signature.trim_start();
  while let Some(rest) = body.strip_prefix("#[")
    && let Some(end) = rest.find(']')
  {
    body = rest[end + 1 ..].trim_start();
  }
  body
}

/// The `#[tag('…')]` discriminant of an enum tag, else `type`.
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

/// The `(name, rest)` of a tag signature: the identifier after the
/// keyword, any `<…>` generics skipped, and the remaining text.
fn tag_decl_head<'a>(signature: &'a str, keyword: &str) -> Option<(String, &'a str)> {
  let body = strip_tag_attrs(signature);
  let after = body.strip_prefix(keyword)?.trim_start();
  let end = after
    .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
    .unwrap_or(after.len());
  if end == 0 {
    return None;
  }
  let name = after[.. end].to_owned();
  let rest = after[end ..].trim_start();
  if rest.starts_with('<') {
    let close = matching_tag(rest, 0, '<', '>')?;
    return Some((name, rest[close + 1 ..].trim_start()));
  }
  Some((name, rest))
}

/// The index of the bracket closing the one at `open`, if any (the
/// `>` of `->` does not close `<…>`).
fn matching_tag(text: &str, open: usize, open_ch: char, close_ch: char) -> Option<usize> {
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  for (index, ch) in text.char_indices() {
    if index < open {
      continue;
    }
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

/// Splits `text` on top-level commas (inside `<>`, `()`, `{}`, `[]`
/// commas do not split).
fn split_tag_top_level(text: &str) -> Vec<&str> {
  let mut parts = Vec::new();
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  let mut start = 0_usize;
  for (index, ch) in text.char_indices() {
    match ch {
      '<' | '(' | '{' | '[' => depth += 1,
      '>' if prev == Some('-') => {},
      '>' | ')' | '}' | ']' => depth -= 1,
      ',' if depth <= 0 => {
        parts.push(&text[start .. index]);
        start = index + 1;
      },
      _ => {},
    }
    prev = Some(ch);
  }
  parts.push(&text[start ..]);
  parts
}

/// The top-level `:` of one field part, if any.
fn tag_top_level_colon(text: &str) -> Option<usize> {
  let mut depth: i32 = 0;
  let mut prev: Option<char> = None;
  for (index, ch) in text.char_indices() {
    match ch {
      '<' | '(' | '{' | '[' => depth += 1,
      '>' if prev == Some('-') => {},
      '>' | ')' | '}' | ']' => depth -= 1,
      ':' if depth <= 0 => return Some(index),
      _ => {},
    }
    prev = Some(ch);
  }
  None
}

/// The field names of a struct tag body: named fields from a
/// `{ … }` body, one unnamed field per `(…)` part, none for a unit.
fn tag_field_names(rest: &str) -> Vec<Option<String>> {
  if rest.starts_with('(') {
    let Some(close) = matching_tag(rest, 0, '(', ')') else {
      return Vec::new();
    };
    let inner = &rest[1 .. close];
    if inner.trim().is_empty() {
      return Vec::new();
    }
    return split_tag_top_level(inner)
      .iter()
      .filter(|part| !part.trim().is_empty())
      .map(|_| None)
      .collect();
  }
  if rest.starts_with('{') {
    let Some(close) = matching_tag(rest, 0, '{', '}') else {
      return Vec::new();
    };
    let inner = &rest[1 .. close];
    if inner.trim().is_empty() {
      return Vec::new();
    }
    return split_tag_top_level(inner)
      .iter()
      .filter(|part| !part.trim().is_empty())
      .map(|part| tag_top_level_colon(part).map(|colon| part[.. colon].trim().to_owned()))
      .collect();
  }
  Vec::new()
}

/// The variants of an enum tag body: `(name, field names)` per
/// comma-separated member.
fn tag_variants(rest: &str) -> Vec<(String, Vec<Option<String>>)> {
  let Some(close) = rest
    .starts_with('{')
    .then(|| matching_tag(rest, 0, '{', '}'))
  else {
    return Vec::new();
  };
  let Some(close) = close else {
    return Vec::new();
  };
  let inner = &rest[1 .. close];
  if inner.trim().is_empty() {
    return Vec::new();
  }
  let mut out = Vec::new();
  for part in split_tag_top_level(inner) {
    let part = part.trim();
    if part.is_empty() {
      continue;
    }
    let end = part
      .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
      .unwrap_or(part.len());
    if end == 0 {
      continue;
    }
    out.push((
      part[.. end].to_owned(),
      tag_field_names(part[end ..].trim_start()),
    ));
  }
  out
}

/// Whether a relative specifier carries no file extension (ADR-0031
/// requires one).
pub(super) fn missing_extension_specifier(source: &str) -> bool {
  (source.starts_with("./") || source.starts_with("../"))
    && std::path::Path::new(source).extension().is_none()
}

/// Builds the constructor environment of one module: its local
/// declarations, plus what each import brings in (traced through
/// re-exports to its origin declaration), and the binding kind each
/// import local carries in the module scope.
pub(super) fn ctor_env(
  db: &dyn Db,
  package: Package,
  from_path: &str,
  tree: &ModuleItemTree,
) -> (CtorEnv, BTreeMap<String, BindingKind>) {
  let mut env = CtorEnv::default();
  let mut import_kinds: BTreeMap<String, BindingKind> = BTreeMap::new();
  for module_item in &tree.items {
    match module_item {
      Item::Struct(module_item) => {
        env
          .local_structs
          .insert(module_item.name.clone(), struct_target(module_item));
      },
      Item::Enum(module_item) => {
        let mut decl = EnumDecl::from_item(module_item, &module_item.name);
        decl.origin = (from_path.to_owned(), module_item.name.clone());
        env.local_enums.push(decl);
      },
      Item::Import(module_item) => {
        // A failed link (missing extension, unresolved module, missing
        // export) makes the import's locals resolve as unknown, so uses
        // of them — and of the variants of an imported enum — produce no
        // follow-on diagnostics (ADR-0031). Where the target file can
        // still be found (an extensionless specifier naming an existing
        // `.tg`/`.tgx` file, or a declaration the target does not
        // export), its constructors are brought in leniently instead.
        let source = module_item.source.as_deref();
        let missing_extension = source.is_some_and(missing_extension_specifier);
        let target = source.and_then(|source| {
          target_module(db, package, from_path, source).or_else(|| {
            if missing_extension {
              ["tg", "tgx"]
                .iter()
                .find_map(|ext| target_module(db, package, from_path, &format!("{source}.{ext}")))
            } else {
              None
            }
          })
        });
        let togi_relative_unresolved = source.is_some_and(|source| {
          crate::resolve_togi_specifier(from_path, source).is_some() && target.is_none()
        });
        for binding in &module_item.bindings {
          let exported = target.is_some_and(|module| {
            binding.kind == ImportBindingKind::Namespace
              || crate::lowering::module_exports(db, package, module).exports(&binding.imported)
          });
          if missing_extension || togi_relative_unresolved || (target.is_some() && !exported) {
            env.failed_import_locals.insert(binding.local.clone());
          }
          let decl = match (target, binding.kind) {
            (Some(module), ImportBindingKind::Namespace) => Some(ExportedDecl::Namespace(module)),
            (Some(module), ImportBindingKind::Named) =>
              exported_decl(db, package, module, &binding.imported, &binding.local)
                .or_else(|| lenient_declared_decl(db, module, &binding.imported, &binding.local)),
            (Some(module), ImportBindingKind::Default) =>
              exported_decl(db, package, module, "default", &binding.local),
            _ => None,
          };
          // No source module: a bare package's `@togi` struct/enum
          // tags are the declaration (ADR-0028).
          let decl = decl.or_else(|| {
            if binding.kind == ImportBindingKind::Named {
              source.and_then(|source| {
                bare_pkg_decl(db, package, source, &binding.imported, &binding.local)
              })
            } else {
              None
            }
          });
          let kind = match decl {
            Some(ExportedDecl::Struct(target)) => {
              env.imported_structs.insert(binding.local.clone(), target);
              BindingKind::ImportStruct
            },
            Some(ExportedDecl::Enum(decl)) => {
              env.imported_enums.push(decl);
              BindingKind::ImportEnum
            },
            Some(ExportedDecl::Namespace(module)) => {
              env.namespaces.insert(binding.local.clone(), module);
              BindingKind::ImportNamespace
            },
            None => BindingKind::Value,
          };
          import_kinds.insert(binding.local.clone(), kind);
        }
      },
      _ => {},
    }
  }
  (env, import_kinds)
}
