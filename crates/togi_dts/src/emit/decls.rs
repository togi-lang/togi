use togi_hir::{Item, ItemId};
use togi_types::Type;

use super::{
  Ctx,
  util::{generics_str, json_quote, key, needs_parens, param_name},
};

impl Ctx<'_> {
  /// Renders an exported struct: a branded type for a one-field
  /// newtype, an interface otherwise (ADR-0021).
  pub(super) fn struct_blocks(&self, item: &togi_hir::StructItem) -> Vec<String> {
    let fields = togi_types::struct_fields(self.db, self.package, self.file, item.id);
    let generics = generics_str(&item.generic_params);
    let decl = if fields.fields.len() == 1 && fields.fields[0].name.is_none() {
      let inner_ty = &fields.fields[0].ty;
      let inner = self.ty(inner_ty, true);
      let inner = if needs_parens(inner_ty) {
        format!("({inner})")
      } else {
        inner
      };
      format!(
        "export type {}{} = {inner} & {{ readonly __togi_brand: {} }};",
        item.name,
        generics,
        json_quote(&item.name)
      )
    } else {
      let mut members: Vec<String> = Vec::new();
      for (index, field) in fields.fields.iter().enumerate() {
        let name = field
          .name
          .clone()
          .unwrap_or_else(|| format!("field{index}"));
        members.push(format!("{}: {}", key(&name), self.ty(&field.ty, false)));
      }
      if members.is_empty() {
        format!("export interface {}{generics} {{}}", item.name)
      } else {
        format!(
          "export interface {}{generics} {{\n  {};\n}}",
          item.name,
          members.join(";\n  ")
        )
      }
    };
    let mut blocks = vec![decl];
    blocks.extend(self.derived_blocks(&item.name, &item.generic_params, item.derives));
    if let Some(alias) = self.listed_alias(&item.name)
      && alias != item.name
    {
      let call = if item.generic_params.is_empty() {
        item.name.clone()
      } else {
        format!("{}<{}>", item.name, item.generic_params.join(", "))
      };
      blocks.push(format!("export type {alias}{generics} = {call};"));
    }
    blocks
  }

  /// Renders an exported enum as a discriminated union (ADR-0020).
  pub(super) fn enum_blocks(&self, item: &togi_hir::EnumItem) -> Vec<String> {
    let variants = togi_types::enum_variants(self.db, self.package, self.file, item.id);
    let generics = generics_str(&item.generic_params);
    let mut members: Vec<String> = Vec::new();
    for variant in &variants.variants {
      if variant.fields.is_empty() {
        members.push(json_quote(&variant.name));
        continue;
      }
      let mut parts = vec![format!(
        "{}: {}",
        key(&variants.tag),
        json_quote(&variant.name)
      )];
      for field in &variant.fields {
        let name = field.name.clone().unwrap_or_else(|| "value".to_owned());
        parts.push(format!("{}: {}", key(&name), self.ty(&field.ty, false)));
      }
      members.push(format!("{{ {} }}", parts.join("; ")));
    }
    let body = if members.is_empty() {
      "never".to_owned()
    } else {
      members.join(" | ")
    };
    let mut blocks = vec![format!("export type {}{generics} = {body};", item.name)];
    blocks.extend(self.derived_blocks(&item.name, &item.generic_params, item.derives));
    if let Some(alias) = self.listed_alias(&item.name)
      && alias != item.name
    {
      let call = if item.generic_params.is_empty() {
        item.name.clone()
      } else {
        format!("{}<{}>", item.name, item.generic_params.join(", "))
      };
      blocks.push(format!("export type {alias}{generics} = {call};"));
    }
    blocks
  }

  /// Renders an exported `type` alias.
  pub(super) fn alias_blocks(&self, item: &togi_hir::TypeAliasItem) -> Vec<String> {
    let target = togi_types::type_alias_target(self.db, self.package, self.file, item.id);
    let ty = target.ty.unwrap_or_else(Type::unknown);
    let generics = generics_str(&item.generic_params);
    let mut blocks = vec![format!(
      "export type {}{generics} = {};",
      item.name,
      self.ty(&ty, false)
    )];
    if let Some(alias) = self.listed_alias(&item.name)
      && alias != item.name
    {
      let call = if item.generic_params.is_empty() {
        item.name.clone()
      } else {
        format!("{}<{}>", item.name, item.generic_params.join(", "))
      };
      blocks.push(format!("export type {alias}{generics} = {call};"));
    }
    blocks
  }

  /// Renders an effect declaration as an interface whose members are
  /// its operations (the handler shape, ADR-0016).
  pub(super) fn effect_blocks(&self, item: &togi_hir::EffectItem) -> Vec<String> {
    let decl = togi_types::effect_decl(self.db, self.package, self.file, item.id);
    let generics = generics_str(&item.generic_params);
    let prefix = if self.type_exported(item.exported, &item.name) {
      "export "
    } else {
      ""
    };
    let mut members: Vec<String> = Vec::new();
    for (op_index, operation) in decl.operations.iter().enumerate() {
      let hir_op = item.operations.get(op_index);
      let mut params: Vec<String> = Vec::new();
      for (index, ty) in operation.params.iter().enumerate() {
        let name = hir_op.and_then(|op| op.params.get(index)).map_or_else(
          || format!("arg{index}"),
          |param| param_name(&param.name, index),
        );
        params.push(format!("{name}: {}", self.ty(ty, false)));
      }
      // ADR-0016: an operation declaring `with Async` returns a
      // Promise from its handler, like an `Async` function.
      members.push(format!(
        "{}({}): {};",
        operation.name,
        params.join(", "),
        self.promise_ret(&operation.ret, &operation.effects)
      ));
    }
    let body = if members.is_empty() {
      format!("{prefix}interface {}{generics} {{}}", item.name)
    } else {
      format!(
        "{prefix}interface {}{generics} {{\n  {}\n}}",
        item.name,
        members.join("\n  ")
      )
    };
    let mut blocks = vec![body];
    if let Some(alias) = self.listed_alias(&item.name)
      && alias != item.name
    {
      let call = if item.generic_params.is_empty() {
        item.name.clone()
      } else {
        format!("{}<{}>", item.name, item.generic_params.join(", "))
      };
      blocks.push(format!("export type {alias}{generics} = {call};"));
    }
    blocks
  }

  /// Whether `name` exported by the togi module `source` names is
  /// type-only there (a `struct`/`enum`/`type`/`effect` with no
  /// JavaScript runtime export), so a re-export of it must use
  /// `export type`.
  pub(super) fn target_is_type_only(&self, source: &str, name: &str) -> bool {
    let Some(target_path) = togi_hir::resolve_togi_specifier(&self.module, source) else {
      return false;
    };
    let Some(target) = togi_db::package_file(self.db, self.package, target_path) else {
      return false;
    };
    let exports = togi_hir::module_exports(self.db, self.package, target);
    exports.type_names.iter().any(|ty| ty == name) && !exports.exports_value(name)
  }

  /// Renders a local `export { … }` list: a `const` for each exported
  /// top-level `let` (inferred type), a re-export for each exported
  /// import; declarations are already covered by their items.
  pub(super) fn export_named_local(&mut self, item: &togi_hir::ExportNamedItem) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    for specifier in &item.specifiers {
      let exported = specifier.exported().to_owned();
      if self.emitted.contains(&exported) {
        continue;
      }
      if let Some((source, imported, kind)) = self.import_binding(&specifier.name) {
        let rewritten = togi_hir::rewrite_specifier(&source);
        let type_only = kind != togi_hir::ImportBindingKind::Namespace
          && self.target_is_type_only(&source, &imported);
        let type_keyword = if type_only { "type " } else { "" };
        let block = if kind == togi_hir::ImportBindingKind::Namespace {
          format!("export * as {exported} from {};", json_quote(&rewritten))
        } else if imported == exported {
          format!(
            "export {type_keyword}{{ {imported} }} from {};",
            json_quote(&rewritten)
          )
        } else {
          format!(
            "export {type_keyword}{{ {imported} as {exported} }} from {};",
            json_quote(&rewritten)
          )
        };
        blocks.push(block);
        self.emitted.insert(exported);
        continue;
      }
      if let Some(ty) = self.let_binding_type(&specifier.name) {
        let ty_text = self.ty(&ty, false);
        if togi_hir::is_js_reserved_word(&exported) {
          // Mirror the emitted JavaScript: declare under the
          // renamed internal name, alias the public name back.
          let internal = self
            .let_js_names
            .get(&specifier.name)
            .cloned()
            .unwrap_or_else(|| togi_hir::js_binding_base(&specifier.name));
          blocks.push(format!("declare const {internal}: {ty_text};"));
          blocks.push(format!("export {{ {internal} as {exported} }};"));
        } else {
          blocks.push(format!("export const {exported}: {ty_text};"));
        }
        self.emitted.insert(exported);
      }
    }
    blocks
  }

  /// The runtime companion names declared for the type `name`
  /// re-exported from the `.tg` module `source`: each derived
  /// helper the origin declaration derives (`Type$eq`, … — every
  /// one has a declaration in the target `.d.ts`, `Arbitrary`
  /// emitting none) plus each exported method on the type
  /// (`Type$label`, …), in origin spelling (an aliased re-export
  /// renames the prefix at the call site).
  /// Empty for non-type names and unresolvable specifiers.
  pub(super) fn type_companion_names(&self, source: &str, name: &str) -> Vec<String> {
    let Some(target_path) = togi_hir::resolve_togi_specifier(&self.module, source) else {
      return Vec::new();
    };
    let Some(target) = togi_db::package_file(self.db, self.package, target_path) else {
      return Vec::new();
    };
    let Some((origin_file, origin_name)) = togi_types::signatures::export_origin(
      self.db,
      self.package,
      target,
      name,
      &mut std::collections::BTreeSet::new(),
    ) else {
      return Vec::new();
    };
    let tree = togi_hir::module_item_tree(self.db, origin_file);
    let mut out: Vec<String> = Vec::new();
    for item in &tree.items {
      let derives = match item {
        Item::Struct(item) if item.name == origin_name => item.derives,
        Item::Enum(item) if item.name == origin_name => item.derives,
        _ => continue,
      };
      for (kind, derives_kind) in [
        ("eq", derives.eq),
        ("cmp", derives.ord),
        ("hash", derives.hash),
        ("inspect", derives.inspect),
        ("decode", derives.decode),
        ("encode", derives.encode),
        ("default", derives.default),
      ] {
        if derives_kind {
          let companion = format!("{origin_name}${kind}");
          if !out.contains(&companion) {
            out.push(companion);
          }
        }
      }
    }
    for item in &tree.items {
      if let Item::Function(item) = item
        && !item.is_test
        && item
          .receiver
          .as_ref()
          .is_some_and(|receiver| receiver.base_name() == origin_name)
        && item.is_exported_value(tree)
      {
        let companion = item.js_name();
        if !out.contains(&companion) {
          out.push(companion);
        }
      }
    }
    out
  }

  /// Renders `export { … } from '…'`, rewriting `.tg` to `.js`.
  /// Specifiers that are type-only in the target module (a
  /// `struct`/`enum`/`type`/`effect` with no JavaScript runtime
  /// export) go in an `export type { … }` statement; the rest keep
  /// the value form.
  pub(super) fn export_named_from(&mut self, item: &togi_hir::ExportNamedItem) -> Vec<String> {
    let Some(source) = &item.source else {
      return Vec::new();
    };
    let render = |specifiers: &[String]| {
      format!(
        "export {{ {} }} from {};",
        specifiers.join(", "),
        json_quote(&togi_hir::rewrite_specifier(source))
      )
    };
    let mut values: Vec<String> = Vec::new();
    let mut types: Vec<String> = Vec::new();
    // `(local, exported)` companion pairs, deduplicated by exported
    // name across specifiers and statements (module-wide).
    let mut companions: Vec<(String, String)> = Vec::new();
    for specifier in &item.specifiers {
      let text = specifier.alias.as_ref().map_or_else(
        || specifier.name.clone(),
        |alias| format!("{} as {alias}", specifier.name),
      );
      self.emitted_exports.insert(specifier.exported().to_owned());
      if self.target_is_type_only(source, &specifier.name) {
        types.push(text);
      } else {
        values.push(text);
      }
      // A re-exported type also carries its runtime companions
      // (derived helpers and exported methods) as values, matching
      // the emitted JavaScript barrel. Under an alias the
      // companions take the exported prefix (`Item$eq as
      // Renamed$eq`); otherwise they keep the origin spelling.
      let exported_plain = specifier.exported().to_owned();
      let aliased = exported_plain != specifier.name;
      for companion in self.type_companion_names(source, &specifier.name) {
        let exported_companion = if aliased {
          companion.find('$').map_or_else(
            || companion.clone(),
            |at| format!("{exported_plain}{}", &companion[at ..]),
          )
        } else {
          companion.clone()
        };
        if companions
          .iter()
          .any(|(_, exported)| *exported == exported_companion)
        {
          continue;
        }
        companions.push((companion, exported_companion));
      }
    }
    let value_names: std::collections::BTreeSet<String> = item
      .specifiers
      .iter()
      .filter(|specifier| !self.target_is_type_only(source, &specifier.name))
      .map(|specifier| specifier.exported().to_owned())
      .collect();
    let companions: Vec<String> = companions
      .into_iter()
      .filter(|(_, exported)| {
        !value_names.contains(exported) && self.emitted_exports.insert(exported.clone())
      })
      .map(|(local, exported)| {
        if local == exported {
          local
        } else {
          format!("{local} as {exported}")
        }
      })
      .collect();
    let mut blocks = Vec::new();
    if !values.is_empty() {
      blocks.push(render(&values));
    }
    if !types.is_empty() {
      blocks.push(format!(
        "export type {{ {} }} from {};",
        types.join(", "),
        json_quote(&togi_hir::rewrite_specifier(source))
      ));
    }
    if !companions.is_empty() {
      blocks.push(render(&companions));
    }
    blocks
  }

  /// Renders `export * … from '…'`, rewriting `.tg` to `.js`.
  pub(super) fn export_all_block(item: &togi_hir::ExportAllItem) -> Option<String> {
    let source = item.source.as_ref()?;
    let rewritten = json_quote(&togi_hir::rewrite_specifier(source));
    Some(item.name.as_ref().map_or_else(
      || format!("export * from {rewritten};"),
      |name| format!("export * as {name} from {rewritten};"),
    ))
  }

  /// The import binding introducing local `name`, if any: its source,
  /// the imported name, and its kind.
  pub(super) fn import_binding(
    &self,
    name: &str,
  ) -> Option<(String, String, togi_hir::ImportBindingKind)> {
    for item in &self.tree.items {
      if let Item::Import(item) = item
        && let Some(binding) = item.bindings.iter().find(|binding| binding.local == name)
      {
        return Some((
          item.source.clone().unwrap_or_default(),
          binding.imported.clone(),
          binding.kind,
        ));
      }
    }
    None
  }

  /// The inferred type of a top-level binding named `name` (the last
  /// binding wins, as in togi shadowing).
  pub(super) fn let_binding_type(&self, name: &str) -> Option<Type> {
    let top_level_ids: Vec<ItemId> = self
      .tree
      .items
      .iter()
      .filter_map(|item| match item {
        Item::TopLevel(item) => Some(item.id),
        _ => None,
      })
      .collect();
    let mut found: Option<Type> = None;
    for id in top_level_ids {
      let bindings = self.body_types(id).bindings.clone();
      for binding in bindings {
        if binding.name == name {
          found = Some(binding.ty);
        }
      }
    }
    found
  }
}
