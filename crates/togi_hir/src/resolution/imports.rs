use super::{
  BTreeMap,
  BTreeSet,
  DUPLICATE_ITEM_CODE,
  Db,
  Diagnostic,
  EXPORT_STAR_CLASH_CODE,
  Fix,
  FixSafety,
  IMPORT_CYCLE_CODE,
  Item,
  MISSING_EXPORT_CODE,
  MISSING_EXTENSION_CODE,
  ModuleItemTree,
  Package,
  SourceFile,
  TAG_FIELD_CLASH_CODE,
  TextEdit,
  TextRange,
  TextSize,
  UNNAMED_FIELD_CODE,
  UNRESOLVED_MODULE_CODE,
  did_you_mean,
  export_origin,
};

/// The exports a relative `.tg` specifier in another module resolves to.
pub(super) enum LinkTarget<'db> {
  /// Not a relative togi path: passes through unchecked (ADR-0031).
  External,
  /// No file with the resolved package-relative path.
  Missing,
  /// The target module's expanded exports.
  Found(&'db crate::ModuleExports),
}

pub(super) fn link_target<'db>(
  db: &'db dyn Db,
  package: Package,
  from_path: &str,
  source: &str,
) -> LinkTarget<'db> {
  let Some(target_path) = crate::resolve_togi_specifier(from_path, source) else {
    return LinkTarget::External;
  };
  togi_db::package_file(db, package, target_path).map_or(LinkTarget::Missing, |target| {
    LinkTarget::Found(crate::lowering::module_exports(db, package, target))
  })
}

/// The `togi/unresolved-module` diagnostic for a `.tg` specifier naming
/// no file in the package.
pub(super) fn unresolved_module(source: &str, range: TextRange) -> Diagnostic {
  Diagnostic::new(
    UNRESOLVED_MODULE_CODE,
    format!("module `{source}` was not found in this package"),
    range,
  )
}

/// `togi/unnamed-field` diagnostics for one struct or variant declaration
/// (ADR-0021): a declaration with more than one field must name every
/// field, because construction and matching then name fields too. One
/// diagnostic per unnamed field, pointing at that field.
pub(super) fn unnamed_field_diagnostics(
  display: &str,
  fields: &[crate::TypeField],
  field_ranges: Option<&Vec<TextRange>>,
) -> Vec<Diagnostic> {
  if fields.len() < 2 {
    return Vec::new();
  }
  fields
    .iter()
    .enumerate()
    .filter(|(_, field)| field.name.is_none())
    .map(|(index, _)| {
      let range = field_ranges
        .and_then(|ranges| ranges.get(index))
        .copied()
        .unwrap_or_else(|| TextRange::empty(TextSize::from(0)));
      Diagnostic::new(
        UNNAMED_FIELD_CODE,
        format!("`{display}` has more than one field, so every field must have a name"),
        range,
      )
    })
    .collect()
}

/// The package-relative path a relative `specifier` written in the module
/// at `from_path` names, folding `.`/`..` lexically (`.` past the package
/// root is kept, so the result simply matches no file).
pub(super) fn relative_package_path(from_path: &str, specifier: &str) -> String {
  let mut segments: Vec<&str> = from_path
    .rsplit_once('/')
    .map_or_else(Vec::new, |(dir, _)| dir.split('/').collect());
  for segment in specifier.split('/') {
    match segment {
      "" | "." => {},
      ".." =>
        if matches!(segments.last().copied(), Some("..") | None) {
          segments.push("..");
        } else {
          segments.pop();
        },
      segment => segments.push(segment),
    }
  }
  segments.join("/")
}

/// The `togi/missing-extension` diagnostic for a relative specifier with
/// no extension (ADR-0031 requires one): `None` when `source` is not
/// relative or already carries an extension (a `.css` side-effect import
/// passes through unchecked). The fix appends the extension of the file
/// that exists in the package (`.tg` first, then `.tgx`), when one does.
pub(super) fn missing_extension_diagnostic(
  db: &dyn Db,
  package: Package,
  from_path: &str,
  source: &str,
  range: TextRange,
) -> Option<Diagnostic> {
  if !(source.starts_with("./") || source.starts_with("../")) {
    // ADR-0031: a bare subpath blocked by the installed package's
    // `package.json` `exports` boundary is an unresolved module.
    // Uninstalled packages (no `package.json`) stay lenient.
    return exports_boundary_diagnostic(db, package, source, range);
  }
  if std::path::Path::new(source).extension().is_some() {
    return None;
  }
  let resolved = relative_package_path(from_path, source);
  let existing = ["tg", "tgx"]
    .iter()
    .find(|ext| togi_db::package_file(db, package, format!("{resolved}.{ext}")).is_some())
    .map(|ext| (*ext).to_owned());
  let message = existing.as_ref().map_or_else(
    || format!("module `{source}` needs an extension (`.tg`, `.tgx` or `.js`)"),
    |ext| format!("module `{source}` needs an extension; write `{source}.{ext}`"),
  );
  let mut diagnostic = Diagnostic::new(MISSING_EXTENSION_CODE, message, range);
  if let Some(ext) = existing {
    let at = TextSize::from(u32::from(range.end()).saturating_sub(1));
    diagnostic = diagnostic.with_fix(Fix {
      safety: FixSafety::Exact,
      message: format!("add the `.{ext}` extension"),
      edits: vec![TextEdit {
        range: TextRange::empty(at),
        replacement: format!(".{ext}"),
      }],
    });
  }
  Some(diagnostic)
}

/// ADR-0031 `exports` boundary: when `source` is a bare subpath import
/// of an installed package whose `package.json` defines `exports`, and
/// `./<subpath>` matches no `exports` key (exact or `*` pattern), the
/// import is blocked. No installed `package.json` → `None` (lenient).
fn exports_boundary_diagnostic(
  db: &dyn Db,
  package: Package,
  source: &str,
  range: TextRange,
) -> Option<Diagnostic> {
  let (pkg, sub) = split_bare_specifier(source)?;
  let root = package.root(db);
  if root.is_empty() {
    return None;
  }
  let base = std::path::Path::new(root);
  let mut found = None;
  for anc in base.ancestors() {
    let cand = anc.join("node_modules").join(&pkg).join("package.json");
    if togi_db::external_is_file(db, package, togi_db::external::path_key(&cand)) {
      found = Some(cand);
      break;
    }
  }
  let text = togi_db::external_text(db, package, togi_db::external::path_key(&found?))?;
  let keys = exports_keys(&text)?;
  let wanted = if sub.is_empty() {
    ".".to_owned()
  } else {
    format!("./{sub}")
  };
  let exported = keys.iter().any(|key| match_export_key(key, &wanted));
  if exported {
    None
  } else {
    Some(Diagnostic::new(
      UNRESOLVED_MODULE_CODE,
      format!(
        "subpath '{wanted}' is not exported by package '{pkg}' (blocked by package.json exports)"
      ),
      range,
    ))
  }
}

/// `(package, subpath)` of a bare specifier (`pkg/a/b`, `@s/pkg/x`);
/// `None` for relative/absolute specifiers.
pub(super) fn split_bare_specifier(specifier: &str) -> Option<(String, String)> {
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
    if segs.len() < 2 || segs[1].is_empty() {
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

fn match_export_key(key: &str, wanted: &str) -> bool {
  key.find('*').map_or_else(
    || key == wanted,
    |star| {
      let (pre, suf) = (&key[.. star], &key[star + 1 ..]);
      wanted.len() >= pre.len() + suf.len() && wanted.starts_with(pre) && wanted.ends_with(suf)
    },
  )
}

/// The top-level keys of the `exports` object in `package.json` text
/// (a string `exports` counts as just `"."`); `None` when absent or
/// unparseable. Parsed with `serde_json`, so a duplicated top-level
/// `exports` key is last-wins (matching Node and the lockfile
/// parser) and anything `serde_json` rejects — trailing commas,
/// comments, a missing `:`, nesting past its depth limit — is
/// `None`, i.e. the lenient no-diagnostic outcome.
fn exports_keys(text: &str) -> Option<Vec<String>> {
  let value: serde_json::Value = serde_json::from_str(text).ok()?;
  match value.as_object()?.get("exports")? {
    serde_json::Value::String(_) => Some(vec![".".to_owned()]),
    serde_json::Value::Object(exports) => {
      let keys: Vec<String> = exports.keys().cloned().collect();
      // Conditional-exports shorthand (Node): an `exports` object
      // whose keys do not start with `.` (e.g. `{"types": …, "import": …}`)
      // exports only the package root `"."`.
      if !keys.is_empty() && keys.iter().all(|key| !key.starts_with('.')) {
        Some(vec![".".to_owned()])
      } else {
        Some(keys)
      }
    },
    _ => None,
  }
}

pub(super) fn missing_export(
  source: &str,
  imported: &str,
  exports: &crate::ModuleExports,
  range: TextRange,
) -> Diagnostic {
  let candidates: BTreeSet<String> = exports.names.iter().cloned().collect();
  let message = did_you_mean(imported, &candidates).map_or_else(
    || format!("module `{source}` does not export `{imported}`"),
    |suggestion| {
      format!("module `{source}` does not export `{imported}`; did you mean `{suggestion}`?")
    },
  );
  Diagnostic::new(MISSING_EXPORT_CODE, message, range)
}

/// The names this module exports explicitly (never through `export *`),
/// reporting a name exported twice (`togi/duplicate-item`): those names
/// win over any star clash (ADR-0018).
pub(super) fn explicit_export_names(
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
  diagnostics: &mut Vec<Diagnostic>,
) -> BTreeSet<String> {
  let mut explicit: BTreeSet<String> = BTreeSet::new();
  let mut export_name = |name: &str, range: TextRange| {
    if !explicit.insert(name.to_owned()) {
      diagnostics.push(Diagnostic::new(
        DUPLICATE_ITEM_CODE,
        format!("duplicate export of `{name}`"),
        range,
      ));
    }
  };
  for item in &tree.items {
    let item_map = map.item(item.id());
    let name_range = item_map.name.unwrap_or(item_map.range);
    match item {
      Item::Function(item) if item.is_exported_value(tree) =>
        export_name(&item.js_name(), name_range),
      Item::Struct(item) if item.exported => export_name(&item.name, name_range),
      Item::Enum(item) if item.exported => export_name(&item.name, name_range),
      Item::TypeAlias(item) if item.exported => export_name(&item.name, name_range),
      Item::Effect(item) if item.exported => {
        export_name(&item.name, name_range);
        for operation in &item.operations {
          export_name(&operation.name, name_range);
        }
      },
      Item::EffectAlias(item) if item.exported => export_name(&item.name, name_range),
      Item::ExportNamed(item) =>
        for (specifier, range) in item.specifiers.iter().zip(&item_map.specifiers) {
          export_name(specifier.exported(), *range);
        },
      Item::ExportAll(item) =>
        if let Some(name) = &item.name {
          export_name(name, item_map.range);
        },
      Item::ExportDefault(_) => export_name("default", item_map.range),
      _ => {},
    }
  }
  explicit
}

/// The link checks of one `export *` item: its target must be in the
/// package, and a name it brings in that an earlier star brought in from
/// a different origin declaration clashes (`togi/export-star-clash`).
/// `star_names` maps each name already seen to its origin key and the
/// source that brought it in, in source order across items.
pub(super) fn export_all_diagnostics(
  db: &dyn Db,
  package: Package,
  from_path: &str,
  item: &crate::ExportAllItem,
  source_range: TextRange,
  explicit: &BTreeSet<String>,
  star_names: &mut BTreeMap<String, (String, String)>,
) -> Vec<Diagnostic> {
  let mut diagnostics = Vec::new();
  let Some(source) = item.source.as_deref() else {
    return diagnostics;
  };
  if item.name.is_some() {
    return diagnostics;
  }
  match link_target(db, package, from_path, source) {
    LinkTarget::External => {},
    LinkTarget::Missing => diagnostics.push(unresolved_module(source, source_range)),
    LinkTarget::Found(exports) => {
      let target_path = crate::resolve_togi_specifier(from_path, source).unwrap_or_default();
      let target_file = togi_db::package_file(db, package, target_path.clone());
      for name in &exports.names {
        if name == "default" || explicit.contains(name) {
          continue;
        }
        let origin = target_file
          .and_then(|target| export_origin(db, package, target, name, &mut BTreeSet::new()));
        let origin_key = origin.map_or_else(
          || format!("{target_path}#{name}"),
          |(origin_file, origin_name)| format!("{}#{origin_name}", origin_file.path(db)),
        );
        match star_names.get(name) {
          Some((first_origin, first_source)) if *first_origin != origin_key => {
            diagnostics.push(Diagnostic::new(
              EXPORT_STAR_CLASH_CODE,
              format!(
                "`{name}` is brought in by both `export *` from `{first_source}` and `{source}`; export it explicitly to resolve the clash"
              ),
              source_range,
            ));
          },
          Some(_) => {},
          None => {
            star_names.insert(name.clone(), (origin_key, source.to_owned()));
          },
        }
      }
    },
  }
  diagnostics
}

/// The `togi/import-cycle` diagnostic for `file`, pointing at this
/// module's own link into the cycle.
pub(super) fn cycle_diagnostic(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  map: &crate::ModuleItemTreeSourceMap,
) -> Option<Diagnostic> {
  let cycle = import_cycle(db, package, file)?;
  let next = cycle.get(1).cloned().unwrap_or_default();
  let range = crate::lowering::module_links(db, package, file)
    .iter()
    .find(|(path, _, _)| path == &next)
    .map_or_else(
      || TextRange::empty(TextSize::from(0)),
      |(_, _, id)| map.item(*id).source.unwrap_or_else(|| map.item(*id).range),
    );
  Some(Diagnostic::new(
    IMPORT_CYCLE_CODE,
    format!("import cycle among togi modules: {}", cycle.join(" -> ")),
    range,
  ))
}

/// The first import cycle that passes through `file`, as package-relative
/// paths (`a.tg -> b.tg -> a.tg`), found by depth-first search over the
/// module links in source order. A cycle not passing through `file` is
/// reported when that module itself is resolved.
pub(super) fn import_cycle(db: &dyn Db, package: Package, file: SourceFile) -> Option<Vec<String>> {
  pub(super) fn visit(
    db: &dyn Db,
    package: Package,
    current: SourceFile,
    stack: &mut Vec<String>,
    done: &mut BTreeSet<String>,
  ) -> Option<Vec<String>> {
    for (path, target, _) in crate::lowering::module_links(db, package, current) {
      if let Some(position) = stack.iter().position(|seen| seen == &path) {
        if position == 0 {
          let mut cycle = stack.clone();
          cycle.push(path);
          return Some(cycle);
        }
        continue;
      }
      if done.contains(&path) {
        continue;
      }
      stack.push(path);
      let found = visit(db, package, target, stack, done);
      stack.pop();
      if found.is_some() {
        return found;
      }
    }
    done.insert(current.path(db).to_owned());
    None
  }
  let start = file.path(db).to_owned();
  visit(db, package, file, &mut vec![start], &mut BTreeSet::new())
}

/// `togi/tag-field-clash` diagnostics for one enum (ADR-0020): a
/// variant field named like the discriminant collides with it in the
/// runtime object; the fix picks a different discriminant with
/// `#[tag('…')]` (inserted, or replacing an existing tag's value).
pub(super) fn tag_clash_diagnostics(
  item: &crate::EnumItem,
  item_map: &crate::ItemSourceMap,
) -> Vec<Diagnostic> {
  let mut out = Vec::new();
  // A variant field named like the discriminant would collide
  // with it in the runtime object (ADR-0020); the fix picks a
  // different discriminant with `#[tag('…')]`.
  let field_names: Vec<&str> = item
    .variants
    .iter()
    .flat_map(|variant| variant.fields.iter())
    .filter_map(|field| field.name.as_deref())
    .collect();
  let new_tag = ["kind", "tag", "discriminant"]
    .iter()
    .find(|candidate| !field_names.contains(candidate) && **candidate != item.tag)
    .copied()
    .unwrap_or("kind");
  for (variant_index, variant) in item.variants.iter().enumerate() {
    for (field_index, field) in variant.fields.iter().enumerate() {
      if field.name.as_deref() == Some(item.tag.as_str()) {
        let range = item_map
          .field_ranges
          .get(variant_index)
          .and_then(|ranges| ranges.get(field_index))
          .copied()
          .unwrap_or(item_map.range);
        let edit = item_map.tag.map_or_else(
          || TextEdit {
            range: TextRange::empty(item_map.range.start()),
            replacement: format!("#[tag('{new_tag}')]\n"),
          },
          |tag_range| TextEdit {
            range: tag_range,
            replacement: format!("'{new_tag}'"),
          },
        );
        out.push(
          Diagnostic::new(
            TAG_FIELD_CLASH_CODE,
            format!(
              "variant field `{}` clashes with the discriminant tag `{}`",
              field.name.as_deref().unwrap_or_default(),
              item.tag
            ),
            range,
          )
          .with_fix(Fix {
            safety: FixSafety::Suggestion,
            message: format!("use #[tag('{new_tag}')] as the discriminant"),
            edits: vec![edit],
          }),
        );
      }
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::exports_keys;

  // --- Valid manifests: outcomes identical before and after the
  // serde_json swap (the `exports` boundary, ADR-0031).

  #[test]
  fn exports_object_keys_in_order() {
    let keys = exports_keys(
      r#"{"name":"x","exports":{".":"./index.js","./*.tg":"./*.tg","./dist/secret.js":"./dist/secret.js"}}"#,
    );
    assert_eq!(
      keys,
      Some(vec![
        ".".to_owned(),
        "./*.tg".to_owned(),
        "./dist/secret.js".to_owned()
      ])
    );
  }

  #[test]
  fn string_exports_counts_as_root() {
    assert_eq!(
      exports_keys(r#"{"exports":"./index.js"}"#),
      Some(vec![".".to_owned()])
    );
  }

  #[test]
  fn conditional_exports_shorthand_counts_as_root() {
    // Keys that do not start with `.` are conditions of the root entry.
    assert_eq!(
      exports_keys(r#"{"exports":{"types":"./index.d.ts","import":"./index.js"}}"#),
      Some(vec![".".to_owned()])
    );
  }

  #[test]
  fn mixed_conditional_and_subpath_keys_stay_literal() {
    assert_eq!(
      exports_keys(r#"{"exports":{"types":"./index.d.ts",".":"./index.js"}}"#),
      Some(vec!["types".to_owned(), ".".to_owned()])
    );
  }

  #[test]
  fn empty_exports_object_exports_nothing() {
    assert_eq!(exports_keys(r#"{"exports":{}}"#), Some(Vec::new()));
  }

  #[test]
  fn absent_or_non_object_exports_is_none() {
    // `None` keeps the boundary lenient (no diagnostic).
    assert_eq!(exports_keys(r#"{"name":"x"}"#), None);
    assert_eq!(exports_keys(r#"{"exports":["./index.js"]}"#), None);
    assert_eq!(exports_keys(r#"{"exports":42}"#), None);
    assert_eq!(exports_keys(r#"{"exports":null}"#), None);
    assert_eq!(exports_keys(r#"["./index.js"]"#), None);
    assert_eq!(exports_keys("not json"), None);
    assert_eq!(exports_keys(""), None);
  }

  // --- Intentional changes from the hand scanner to serde_json.
  // Each flip is pinned here; `None` stays the lenient no-diagnostic
  // outcome, so a now-unparseable manifest fails open exactly as an
  // absent `exports` does.

  #[test]
  fn duplicate_exports_key_last_wins() {
    // Was first-wins (hand scanner returned at the first `exports`);
    // serde_json keeps the last value, matching Node, `JSON.parse`,
    // and the lockfile parser.
    assert_eq!(
      exports_keys(r#"{"exports":{".":"./a.js"},"exports":{"./b":"./b.js"}}"#),
      Some(vec!["./b".to_owned()])
    );
  }

  #[test]
  fn duplicate_exports_entry_keys_collapse() {
    // Was preserved twice in the `Vec`; the caller only does an
    // any-match over the keys, so collapsing is unobservable there.
    assert_eq!(
      exports_keys(r#"{"exports":{".":"./a.js",".":"./b.js"}}"#),
      Some(vec![".".to_owned()])
    );
  }

  #[test]
  fn trailing_commas_are_unparseable() {
    // The hand scanner tolerated a trailing comma in the `exports`
    // object (and stopped before a top-level one after `exports`,
    // or skipped one inside a preceding nested value). Strict JSON
    // rejects all of these; npm/Node reject them too.
    assert_eq!(
      exports_keys(r#"{"exports":{".":"./a.js",}}"#),
      None,
      "trailing comma in exports object"
    );
    assert_eq!(
      exports_keys(r#"{"exports":{".":"./a.js"},}"#),
      None,
      "trailing comma at top level"
    );
    assert_eq!(
      exports_keys(r#"{"scripts":{"a":1",},"exports":{".":"./a.js"}}"#),
      None,
      "trailing comma in a preceding nested value"
    );
  }

  #[test]
  fn comments_are_unparseable() {
    // A comment after the last entry used to be skipped over by the
    // scanner's early return. `package.json` is strict JSON (no
    // comments), unlike tsconfig.
    assert_eq!(
      exports_keys(r#"{"exports":{".":"./a.js" /* note */}}"#),
      None
    );
  }

  #[test]
  fn backslash_u_escapes_are_decoded() {
    // The hand scanner turned `\uXXXX` into the literal `uXXXX`,
    // corrupting keys; serde_json decodes them (incl. in the
    // `exports` key name itself).
    assert_eq!(
      exports_keys(r#"{"exports":{"./caf\u00e9.js":"./x.js"}}"#),
      Some(vec!["./café.js".to_owned()])
    );
    assert_eq!(
      exports_keys(r#"{"exp\u006frts":{".":"./a.js"}}"#),
      Some(vec![".".to_owned()])
    );
  }

  #[test]
  fn trailing_content_is_unparseable() {
    // The hand scanner stopped at the first `exports` and ignored
    // whatever followed the top-level object.
    assert_eq!(exports_keys(r#"{"exports":{".":"./a.js"}} trailing"#), None);
  }

  #[test]
  fn missing_colon_is_unparseable() {
    // The hand scanner treated the `:` after a key as optional.
    assert_eq!(exports_keys(r#"{"exports" {".":"./a.js"}}"#), None);
    assert_eq!(exports_keys(r#"{"exports":{"." "./a.js"}}"#), None);
  }

  #[test]
  fn invalid_escape_is_unparseable() {
    // The hand scanner turned `\x` into a literal `x`.
    assert_eq!(exports_keys(r#"{"exports":{"./a\xb.js":"./x.js"}}"#), None);
  }

  #[test]
  fn manifest_nested_beyond_the_depth_limit_is_unparseable() {
    // The hand scanner's depth counter was uncapped; serde_json
    // errors past its recursion limit, so the whole manifest is
    // `None`. Real manifests nest far shallower than 128.
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    let text = format!(r#"{{"deep":{deep},"exports":{{".":"./a.js"}}}}"#);
    assert_eq!(exports_keys(&text), None);
  }
}
