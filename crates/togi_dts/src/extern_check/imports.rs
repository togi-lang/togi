use std::{fmt::Write as _, path::PathBuf};

use togi_hir::{ImportBindingKind, Item};
use togi_syntax::TextRange;

use super::{
  ModuleChecker,
  packages::specifier_has_types,
  paths::{is_ident, normalize_path, quote_string},
};

impl ModuleChecker<'_> {
  /// Emits import lines (and relative-`.d.ts` siblings) for every
  /// non-togi import, declaring `any` for packages with no
  /// installed types.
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

  /// The specifier to import in the shadow file when the package
  /// has installed types (rewritten for relative `.d.ts` files),
  /// or `None` when it does not.
  pub(super) fn installed_specifier(&mut self, spec: &str) -> Option<String> {
    if spec.starts_with("./") || spec.starts_with("../") {
      let dts = self.find_relative_dts(spec)?;
      let text = togi_db::external_text(self.db, self.package, togi_db::external::path_key(&dts))?;
      let index = self.siblings.len();
      self
        .siblings
        .push((format!("__togi_sib_{index}.d.ts"), text));
      Some(format!("./__togi_sib_{index}"))
    } else if specifier_has_types(&self.resolver, &self.containing_file, spec) {
      Some(spec.to_owned())
    } else {
      None
    }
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
      match binding.kind {
        ImportBindingKind::Default => default_name = Some(binding.local.clone()),
        ImportBindingKind::Namespace => namespace_name = Some(binding.local.clone()),
        ImportBindingKind::Named => {
          named.push(if binding.imported == binding.local {
            binding.imported.clone()
          } else {
            format!("{} as {}", binding.imported, binding.local)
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
    let _ = range;
    self.import_line_ranges.push(Some(range));
    self.import_lines.push(head);
  }

  /// Finds a sibling `.d.ts` for a relative non-togi specifier,
  /// trying the plausible on-disk bases (the project root, its
  /// `src/`, and the source file's directory under either).
  pub(super) fn find_relative_dts(&self, spec: &str) -> Option<PathBuf> {
    let parent = self.file_path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut bases: Vec<PathBuf> = Vec::new();
    for root in [&self.effective_root, &self.project_root] {
      for suffix in ["", "src"] {
        let base = if suffix.is_empty() {
          root.clone()
        } else {
          root.join(suffix)
        };
        bases.push(base.join(parent));
        bases.push(base);
      }
    }
    bases.sort();
    bases.dedup();
    for base in bases {
      let target = normalize_path(&base.join(spec));
      let mut candidates: Vec<PathBuf> = Vec::new();
      if let Some(stem) = target.to_string_lossy().strip_suffix(".js") {
        candidates.push(PathBuf::from(format!("{stem}.d.ts")));
      } else if let Some(stem) = target.to_string_lossy().strip_suffix(".mjs") {
        candidates.push(PathBuf::from(format!("{stem}.d.mts")));
      } else if let Some(stem) = target.to_string_lossy().strip_suffix(".cjs") {
        candidates.push(PathBuf::from(format!("{stem}.d.cts")));
      }
      let mut with_ext = target.clone();
      with_ext.set_extension("d.ts");
      candidates.push(with_ext);
      candidates.push(PathBuf::from(format!("{}.d.ts", target.to_string_lossy())));
      candidates.push(target.join("index.d.ts"));
      for candidate in candidates {
        if togi_db::external_is_file(
          self.db,
          self.package,
          togi_db::external::path_key(&candidate),
        ) {
          return Some(candidate);
        }
      }
    }
    None
  }
}
