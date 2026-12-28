use std::path::Path;

use rustc_hash::FxHashSet;
use togi_hir::Item;
use togi_types::{DeclKey, Type};

use super::{
  ModuleChecker,
  packages::exported_type_names,
  paths::{generics_decl, key_text, quote_string},
};

impl ModuleChecker<'_> {
  /// Serves every other package module as a virtual sibling `.d.ts`
  /// (from [`crate::emit_dts`]) and registers import aliases for
  /// its exported type names.
  pub(super) fn process_foreign_siblings(&mut self) {
    let files = self.package.files(self.db);
    let mut per_module: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for other in files {
      if *other == self.file {
        continue;
      }
      let Some(dts_text) = crate::emit_dts(self.db, self.package, *other) else {
        continue;
      };
      let rel = other.path(self.db).to_owned();
      let sibling_name = Path::new(&rel)
        .with_extension("d.ts")
        .to_string_lossy()
        .replace('\\', "/");
      let stem: String = Path::new(&rel)
        .with_extension("")
        .to_string_lossy()
        .chars()
        .map(|c| match c {
          '/' | '\\' | '-' | '.' => '_',
          c => c,
        })
        .collect();
      let mut imports: Vec<(String, String)> = Vec::new();
      for name in exported_type_names(&dts_text) {
        let alias = format!("__togi_{stem}_{name}");
        self
          .foreign_type_names
          .insert(DeclKey::new(rel.clone(), name.clone()), alias.clone());
        imports.push((name, alias));
      }
      self.siblings.push((sibling_name, dts_text));
      if !imports.is_empty() {
        per_module.push((rel, imports));
      }
    }
    for (rel, imports) in per_module {
      let spec = format!("./{}", Path::new(&rel).with_extension("").to_string_lossy());
      let parts: Vec<String> = imports
        .iter()
        .map(|(name, alias)| format!("{name} as {alias}"))
        .collect();
      self.import_line_ranges.push(None);
      self.import_lines.push(format!(
        "import type {{ {} }} from {};",
        parts.join(", "),
        quote_string(&spec)
      ));
    }
  }

  /// Shadow names for this module's local type declarations,
  /// suffixed on collision with an import or foreign alias.
  pub(super) fn assign_local_type_names(&mut self) {
    let mut taken: FxHashSet<String> = self.imported_locals.clone();
    taken.extend(self.foreign_type_names.values().cloned());
    for item in &self.tree.items {
      let name = match item {
        Item::Struct(item) => Some(&item.name),
        Item::Enum(item) => Some(&item.name),
        Item::TypeAlias(item) => Some(&item.name),
        _ => None,
      };
      let Some(name) = name else { continue };
      let mut candidate = togi_hir::js_binding_base(name);
      let mut suffix = 2_u32;
      while taken.contains(&candidate) {
        candidate = format!("{name}$shadow{suffix}");
        suffix += 1;
      }
      taken.insert(candidate.clone());
      self.local_type_names.insert(name.clone(), candidate);
    }
  }

  pub(super) fn shadow_type_name(&self, name: &str) -> String {
    self
      .local_type_names
      .get(name)
      .cloned()
      .unwrap_or_else(|| name.to_owned())
  }

  /// The shadow TypeScript declarations of this module's local
  /// `struct`/`enum`/`type` items (runtime shapes: a one-field
  /// struct is its field type, an enum a discriminated union).
  pub(super) fn local_type_declarations(&self) -> Vec<String> {
    let mut lines = Vec::new();
    for item in &self.tree.items {
      match item {
        Item::Struct(item) => {
          let fields = togi_types::struct_fields(self.db, self.package, self.file, item.id);
          let generics = generics_decl(&item.generic_params);
          let shadow = self.shadow_type_name(&item.name);
          if fields.fields.len() == 1 && fields.fields[0].name.is_none() {
            let inner = self.ts_type(&fields.fields[0].ty, &item.generic_params, false);
            lines.push(format!("type {shadow}{generics} = {inner};"));
          } else if fields.fields.is_empty() {
            lines.push(format!("type {shadow}{generics} = {{}};"));
          } else {
            let members: Vec<String> = fields
              .fields
              .iter()
              .enumerate()
              .map(|(index, field)| {
                let name = field
                  .name
                  .clone()
                  .unwrap_or_else(|| format!("field{index}"));
                format!(
                  "{}: {}",
                  key_text(&name),
                  self.ts_type(&field.ty, &item.generic_params, false)
                )
              })
              .collect();
            lines.push(format!(
              "type {shadow}{generics} = {{ {} }};",
              members.join("; ")
            ));
          }
        },
        Item::Enum(item) => {
          let variants = togi_types::enum_variants(self.db, self.package, self.file, item.id);
          let generics = generics_decl(&item.generic_params);
          let shadow = self.shadow_type_name(&item.name);
          let mut members: Vec<String> = Vec::new();
          for variant in &variants.variants {
            if variant.fields.is_empty() {
              members.push(quote_string(&variant.name));
            } else {
              let mut parts = vec![format!(
                "{}: {}",
                key_text(&variants.tag),
                quote_string(&variant.name)
              )];
              for field in &variant.fields {
                let name = field.name.clone().unwrap_or_else(|| "value".to_owned());
                parts.push(format!(
                  "{}: {}",
                  key_text(&name),
                  self.ts_type(&field.ty, &item.generic_params, false)
                ));
              }
              members.push(format!("{{ {} }}", parts.join("; ")));
            }
          }
          let body = if members.is_empty() {
            "never".to_owned()
          } else {
            members.join(" | ")
          };
          lines.push(format!("type {shadow}{generics} = {body};"));
        },
        Item::TypeAlias(item) => {
          let target = togi_types::type_alias_target(self.db, self.package, self.file, item.id);
          let ty = target.ty.unwrap_or_else(Type::unknown);
          let generics = generics_decl(&item.generic_params);
          let shadow = self.shadow_type_name(&item.name);
          lines.push(format!(
            "type {shadow}{generics} = {};",
            self.ts_type(&ty, &item.generic_params, false)
          ));
        },
        _ => {},
      }
    }
    lines
  }
}
