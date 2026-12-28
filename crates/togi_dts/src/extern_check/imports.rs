use std::{
  fmt::Write as _,
  path::{Path, PathBuf},
};

use togi_hir::{ImportBindingKind, Item};
use togi_syntax::TextRange;

use super::{
  ModuleChecker,
  packages::{is_installed, resolved_declaration, specifier_has_types},
  paths::{is_ident, normalize_path, quote_string},
};

impl ModuleChecker<'_> {
  /// Emits import lines for every non-togi import, declaring `any`
  /// for packages that are not installed.
  pub(super) fn process_imports(&mut self) {
    let items = self.tree.items.clone();
    let with_map = togi_hir::module_item_tree_with_source_map(self.db, self.file);
    let item_range = |id: togi_hir::ItemId| with_map.source_map.item(id).range;
    for item in &items {
      match item {
        Item::Import(item) => {
          let Some(spec) = &item.source else { continue };
          if togi_hir::is_togi_specifier(spec) {
            continue;
          }
          self.emit_import(item.bindings.as_slice(), spec, item_range(item.id));
        },
        Item::ExportNamed(item) => {
          let Some(spec) = &item.source else { continue };
          if togi_hir::is_togi_specifier(spec) {
            continue;
          }
          if let Some(shadow_spec) = self.installed_specifier(spec) {
            let parts: Vec<String> = item
              .specifiers
              .iter()
              .map(|s| {
                s.alias
                  .as_ref()
                  .map_or_else(|| s.name.clone(), |alias| format!("{} as {alias}", s.name))
              })
              .collect();
            self.import_line_ranges.push(Some(item_range(item.id)));
            self.import_lines.push(format!(
              "export {{ {} }} from {};",
              parts.join(", "),
              quote_string(&shadow_spec)
            ));
          }
        },
        Item::ExportAll(item) => {
          let Some(spec) = &item.source else { continue };
          if togi_hir::is_togi_specifier(spec) {
            continue;
          }
          if let Some(shadow_spec) = self.installed_specifier(spec) {
            let line = item.name.as_ref().map_or_else(
              || format!("export * from {};", quote_string(&shadow_spec)),
              |name| format!("export * as {name} from {};", quote_string(&shadow_spec)),
            );
            self.import_line_ranges.push(Some(item_range(item.id)));
            self.import_lines.push(line);
          }
        },
        _ => {},
      }
    }
  }

  /// The specifier to import in the shadow file, or `None` when
  /// there is nothing to import types from. An installed package
  /// without types keeps its specifier: TypeScript then reports
  /// `TS7016`, unless the project's `tsconfig.json` declares it.
  pub(super) fn installed_specifier(&self, spec: &str) -> Option<String> {
    if spec.starts_with("./") || spec.starts_with("../") {
      return self
        .find_relative_dts(spec)
        .map(|dts| declaration_specifier(&dts));
    }
    if let Some(declaration) = resolved_declaration(&self.resolver, &self.containing_file, spec) {
      return Some(declaration_specifier(&declaration));
    }
    // togi's own manifest resolution also honors a top-level
    // `types` field beside an `exports` map, which neither TS nor
    // oxc_resolver follows; import that declaration directly.
    if let Some(declaration) = togi_types::bare_pkg_resolved_dts(self.db, self.package, spec) {
      return Some(declaration_specifier(&declaration));
    }
    let known = specifier_has_types(&self.resolver, &self.containing_file, spec)
      || is_installed(&self.containing_file, spec);
    known.then(|| spec.to_owned())
  }

  pub(super) fn emit_import(
    &mut self,
    bindings: &[togi_hir::ImportBinding],
    spec: &str,
    range: TextRange,
  ) {
    let Some(shadow_spec) = self.installed_specifier(spec) else {
      for binding in bindings {
        if is_ident(&binding.local) && !self.any_locals.contains(&binding.local) {
          self.any_locals.push(binding.local.clone());
        }
      }
      return;
    };
    if bindings.is_empty() {
      self.import_line_ranges.push(Some(range));
      self
        .import_lines
        .push(format!("import {};", quote_string(&shadow_spec)));
      return;
    }
    let mut default_name: Option<String> = None;
    let mut namespace_name: Option<String> = None;
    let mut named: Vec<String> = Vec::new();
    for binding in bindings {
      // A reserved local (`package`) binds under its renamed
      // shadow spelling (`package_`); uses emit the same.
      let local_shadow = togi_hir::js_binding_base(&binding.local);
      match binding.kind {
        ImportBindingKind::Default => default_name = Some(local_shadow),
        ImportBindingKind::Namespace => namespace_name = Some(local_shadow),
        ImportBindingKind::Named => {
          named.push(if binding.imported == binding.local {
            if local_shadow == binding.local {
              binding.imported.clone()
            } else {
              format!("{} as {local_shadow}", binding.imported)
            }
          } else {
            format!("{} as {local_shadow}", binding.imported)
          });
        },
      }
    }
    if let Some(ns) = namespace_name {
      self.import_line_ranges.push(Some(range));
      self.import_lines.push(format!(
        "import * as {ns} from {};",
        quote_string(&shadow_spec)
      ));
      return;
    }
    let mut head = String::from("import ");
    if let Some(default) = default_name {
      head.push_str(&default);
      if !named.is_empty() {
        head.push_str(", ");
      }
    }
    if !named.is_empty() {
      let _ = write!(head, "{{ {} }}", named.join(", "));
    }
    let _ = write!(head, " from {};", quote_string(&shadow_spec));
    self.import_line_ranges.push(Some(range));
    self.import_lines.push(head);
  }

  /// The local names of the import statement at `range`.
  pub(super) fn locals_imported_at(&self, range: TextRange) -> Vec<String> {
    let with_map = togi_hir::module_item_tree_with_source_map(self.db, self.file);
    self
      .tree
      .items
      .iter()
      .filter_map(|item| match item {
        Item::Import(item) if with_map.source_map.item(item.id).range == range =>
          Some(&item.bindings),
        _ => None,
      })
      .flatten()
      .map(|binding| binding.local.clone())
      .collect()
  }

  /// The declaration file of a relative non-togi specifier, looked
  /// up from the source file's directory as JavaScript does.
  pub(super) fn find_relative_dts(&self, spec: &str) -> Option<PathBuf> {
    let target = normalize_path(&self.containing_file.parent()?.join(spec));
    let text = target.to_string_lossy();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(stem) = text.strip_suffix(".js") {
      candidates.push(PathBuf::from(format!("{stem}.d.ts")));
    } else if let Some(stem) = text.strip_suffix(".mjs") {
      candidates.push(PathBuf::from(format!("{stem}.d.mts")));
    } else if let Some(stem) = text.strip_suffix(".cjs") {
      candidates.push(PathBuf::from(format!("{stem}.d.cts")));
    }
    candidates.push(target.with_extension("d.ts"));
    candidates.push(PathBuf::from(format!("{text}.d.ts")));
    candidates.push(target.join("index.d.ts"));
    candidates.into_iter().find(|candidate| {
      togi_db::external_is_file(
        self.db,
        self.package,
        togi_db::external::path_key(candidate),
      )
    })
  }
}

/// The absolute specifier TypeScript resolves to the declaration file
/// `dts` itself, so that the file's own relative imports resolve too.
fn declaration_specifier(dts: &Path) -> String {
  let text = dts.to_string_lossy().replace('\\', "/");
  for (declaration, script) in [(".d.ts", ".js"), (".d.mts", ".mjs"), (".d.cts", ".cjs")] {
    if let Some(stem) = text.strip_suffix(declaration) {
      return format!("{stem}{script}");
    }
  }
  text
}
