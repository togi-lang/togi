use std::collections::{BTreeMap, BTreeSet};

use togi_db::{Db, Package, SourceFile};
use togi_hir::{Expr, Item, ItemId, ModuleItemTree, Pattern};
use togi_types::{BodyTypes, DeclKey, EffectApp, EffectRow, Type, TypeData};

use super::{
  Ctx,
  jsx_source::{jsx_module_specifier, resolve_jsx_import_source},
  util::{json_quote, relative_js_specifier},
};

impl<'a> Ctx<'a> {
  pub(super) fn new(
    db: &'a dyn Db,
    package: Package,
    file: SourceFile,
    tree: &'a ModuleItemTree,
  ) -> Self {
    let module = file.path(db).to_owned();
    let mut listed = BTreeMap::new();
    for item in &tree.items {
      if let Item::ExportNamed(item) = item
        && item.source.is_none()
      {
        for specifier in &item.specifiers {
          listed.insert(specifier.name.clone(), specifier.exported().to_owned());
        }
      }
    }
    let jsx_import_source = resolve_jsx_import_source(db, package, package.root(db), file.path(db));
    let mut ctx = Self {
      db,
      package,
      file,
      module,
      tree,
      imports: BTreeMap::new(),
      listed,
      emitted: BTreeSet::new(),
      bodies: BTreeMap::new(),
      jsx_import_source,
      jsx_alias: "_TogiJsx".to_owned(),
      jsx_used: std::cell::Cell::new(false),
      all_user_names: BTreeSet::new(),
      module_js_names: BTreeMap::new(),
      let_js_names: BTreeMap::new(),
    };
    ctx.compute_module_js_names();
    ctx.collect_imports();
    ctx.jsx_alias = ctx.fresh_jsx_alias();
    ctx.compute_emitted();
    ctx
  }

  /// Simulates codegen's module scopes so declaration emission
  /// agrees with the emitted JavaScript's internal names: seed
  /// bindings (`fn` js names, import locals) in item order, then
  /// top-level `let` bindings in order (see codegen's
  /// `seed_module_scope`/`final_module_scope`). The maps key the
  /// written name to the JavaScript name it was renamed to (a
  /// reserved word gets its underscore form, ticket 01 item 2);
  /// exports keep their public name through an alias in both
  /// outputs. Top-level `let` names come from body inference, in
  /// binding order (later bindings shadow earlier ones).
  fn compute_module_js_names(&mut self) {
    self.all_user_names = collect_user_names(self.db, self.file, self.tree);
    let all = self.all_user_names.clone();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let bind = |name: &str, taken: &mut BTreeSet<String>, map: &mut BTreeMap<String, String>| {
      let js = togi_hir::js_binding_candidate(name, taken, &all, false);
      taken.insert(js.clone());
      map.insert(name.to_owned(), js);
    };
    let mut module_js_names: BTreeMap<String, String> = BTreeMap::new();
    for item in &self.tree.items {
      match item {
        Item::Function(item) => bind(&item.js_name(), &mut taken, &mut module_js_names),
        Item::Import(item) =>
          for binding in &item.bindings {
            bind(&binding.local, &mut taken, &mut module_js_names);
          },
        _ => {},
      }
    }
    self.module_js_names = module_js_names;
    let top_ids: Vec<ItemId> = self
      .tree
      .items
      .iter()
      .filter_map(|item| match item {
        Item::TopLevel(item) => Some(item.id),
        _ => None,
      })
      .collect();
    let mut let_js_names: BTreeMap<String, String> = BTreeMap::new();
    for id in top_ids {
      let bindings = self.body_types(id).bindings.clone();
      for binding in &bindings {
        bind(&binding.name, &mut taken, &mut let_js_names);
      }
    }
    self.let_js_names = let_js_names;
  }

  /// The inferred body types of `item`, memoized.
  pub(super) fn body_types(&mut self, item: ItemId) -> &BodyTypes {
    self
      .bodies
      .entry(item)
      .or_insert_with(|| togi_types::infer_body(self.db, self.package, self.file, item))
  }

  /// Whether `name` is exported by a local `export { … }` list.
  pub(super) fn is_listed(&self, name: &str) -> bool {
    self.listed.contains_key(name)
  }

  /// The exported name a listed local `name` is exported as.
  pub(super) fn listed_alias(&self, name: &str) -> Option<&str> {
    self.listed.get(name).map(String::as_str)
  }

  /// Whether a type declaration named `name` is exported (directly or
  /// through a local export list).
  pub(super) fn type_exported(&self, exported: bool, name: &str) -> bool {
    exported || self.is_listed(name)
  }

  /// The exported names declaration items cover, so a local export
  /// list does not re-declare them (and a listed method or type is
  /// emitted even though its own item is not marked `export`).
  pub(super) fn compute_emitted(&mut self) {
    let tree = self.tree;
    for item in &tree.items {
      let (names, covered): (Vec<String>, bool) = match item {
        Item::Function(item) => (
          vec![item.js_name()],
          item.is_exported_value(tree)
            || self.is_listed(&item.js_name())
            || self.is_listed(&item.name),
        ),
        Item::Struct(item) => (
          vec![item.name.clone()],
          self.type_exported(item.exported, &item.name),
        ),
        Item::Enum(item) => (
          vec![item.name.clone()],
          self.type_exported(item.exported, &item.name),
        ),
        Item::TypeAlias(item) => (
          vec![item.name.clone()],
          self.type_exported(item.exported, &item.name),
        ),
        Item::Effect(item) => (
          vec![item.name.clone()],
          self.type_exported(item.exported, &item.name),
        ),
        _ => (Vec::new(), false),
      };
      if covered {
        for name in names {
          if let Some(alias) = self.listed_alias(&name) {
            self.emitted.insert(alias.to_owned());
          }
          self.emitted.insert(name);
        }
      }
    }
  }

  /// Every foreign nominal/effect declaration an emitted signature
  /// mentions, in encounter order.
  pub(super) fn collect_imports(&mut self) {
    let mut decls: Vec<DeclKey> = Vec::new();
    let tree_items: Vec<Item> = self.tree.items.clone();
    for item in &tree_items {
      match item {
        Item::Function(item) => self.collect_function_imports(item, &mut decls),
        Item::Struct(item) if self.type_exported(item.exported, &item.name) => {
          let fields = togi_types::struct_fields(self.db, self.package, self.file, item.id);
          for field in &fields.fields {
            collect_type(&field.ty, &mut decls, 0);
          }
        },
        Item::Enum(item) if self.type_exported(item.exported, &item.name) => {
          let variants = togi_types::enum_variants(self.db, self.package, self.file, item.id);
          for variant in &variants.variants {
            for field in &variant.fields {
              collect_type(&field.ty, &mut decls, 0);
            }
          }
        },
        Item::TypeAlias(item) if self.type_exported(item.exported, &item.name) => {
          let target = togi_types::type_alias_target(self.db, self.package, self.file, item.id);
          if let Some(ty) = &target.ty {
            collect_type(ty, &mut decls, 0);
          }
        },
        Item::Effect(item) => {
          let decl = togi_types::effect_decl(self.db, self.package, self.file, item.id);
          for operation in &decl.operations {
            for ty in &operation.params {
              collect_type(ty, &mut decls, 0);
            }
            collect_type(&operation.ret, &mut decls, 0);
          }
        },
        Item::TopLevel(item) => {
          let body = togi_types::infer_body(self.db, self.package, self.file, item.id);
          let listed = body
            .bindings
            .iter()
            .any(|binding| self.is_listed(&binding.name));
          if listed {
            for binding in &body.bindings {
              collect_type(&binding.ty, &mut decls, 0);
            }
          }
        },
        Item::ExportDefault(item) => {
          let ty = self.default_type(item.id);
          collect_type(&ty, &mut decls, 0);
        },
        _ => {},
      }
    }
    // Assign TypeScript names, aliasing on collision with a local
    // declaration name or an earlier import of the same spelling.
    let mut taken: BTreeSet<String> = self
      .tree
      .items
      .iter()
      .filter_map(|item| match item {
        Item::Struct(item) => Some(item.name.clone()),
        Item::Enum(item) => Some(item.name.clone()),
        Item::TypeAlias(item) => Some(item.name.clone()),
        Item::Effect(item) => Some(item.name.clone()),
        Item::EffectAlias(item) => Some(item.name.clone()),
        _ => None,
      })
      .collect();
    for decl in decls {
      if decl.module == self.module || decl.module == "core" || self.imports.contains_key(&decl) {
        continue;
      }
      let mut candidate = decl.name.clone();
      let mut suffix = 2_u32;
      while taken.contains(&candidate) {
        candidate = format!("{}${suffix}", decl.name);
        suffix += 1;
      }
      taken.insert(candidate.clone());
      self.imports.insert(decl, candidate);
    }
  }

  /// The type of an `export default` item's expression.
  pub(super) fn default_type(&mut self, item: ItemId) -> Type {
    let body_hir = togi_hir::function_body(self.db, self.file, item);
    let tail = body_hir.tail;
    let types = self.body_types(item).clone();
    tail
      .and_then(|tail| types.expr_type(tail).cloned())
      .unwrap_or_else(|| types.return_type.clone().unwrap_or_else(Type::unknown))
  }

  /// The import lines for every foreign declaration used, grouped by
  /// module specifier.
  pub(super) fn import_lines(&self) -> Vec<String> {
    let mut by_specifier: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (decl, ts_name) in &self.imports {
      let specifier = relative_js_specifier(&self.module, &decl.module);
      let member = if *ts_name == decl.name {
        ts_name.clone()
      } else {
        format!("{} as {ts_name}", decl.name)
      };
      by_specifier
        .entry(specifier)
        .or_default()
        .push((ts_name.clone(), member));
    }
    let mut lines: Vec<String> = by_specifier
      .into_iter()
      .map(|(specifier, mut members)| {
        members.sort();
        let members: Vec<String> = members.into_iter().map(|(_, member)| member).collect();
        format!(
          "import type {{ {} }} from {};",
          members.join(", "),
          json_quote(&specifier)
        )
      })
      .collect();
    if self.jsx_used.get()
      && let Some(source) = &self.jsx_import_source
    {
      let specifier = jsx_module_specifier(source)
        .replace('\\', "\\\\")
        .replace('\'', "\\'");
      lines.push(format!(
        "import type {{ JSX as {} }} from '{specifier}';",
        self.jsx_alias
      ));
    }
    lines
  }

  /// `_TogiJsx`, suffixed on collision with a local declaration
  /// name or an imported name, for the JSX namespace import.
  fn fresh_jsx_alias(&self) -> String {
    let mut taken: BTreeSet<String> = self.imports.values().cloned().collect();
    for item in &self.tree.items {
      let name = match item {
        Item::Struct(item) => Some(item.name.clone()),
        Item::Enum(item) => Some(item.name.clone()),
        Item::TypeAlias(item) => Some(item.name.clone()),
        Item::Effect(item) => Some(item.name.clone()),
        Item::EffectAlias(item) => Some(item.name.clone()),
        Item::Function(item) => Some(item.js_name()),
        _ => None,
      };
      if let Some(name) = name {
        taken.insert(name);
      }
    }
    let mut candidate = "_TogiJsx".to_owned();
    let mut suffix = 2_u32;
    while taken.contains(&candidate) {
      candidate = format!("_TogiJsx${suffix}");
      suffix += 1;
    }
    candidate
  }

  /// The TypeScript name of a declaration used in this module.
  pub(super) fn ts_name(&self, decl: &DeclKey) -> String {
    if decl.module == self.module {
      decl.name.clone()
    } else {
      self
        .imports
        .get(decl)
        .cloned()
        .unwrap_or_else(|| decl.name.clone())
    }
  }

  fn collect_function_imports(&self, item: &togi_hir::FnItem, decls: &mut Vec<DeclKey>) {
    if item.is_exported_value(self.tree) || self.is_listed(&item.name) {
      let signature = togi_types::item_signature(self.db, self.package, self.file, item.id);
      for param in &signature.params {
        if let Some(ty) = &param.ty {
          collect_type(ty, decls, 0);
        }
      }
      let ret = signature
        .return_type
        .clone()
        .or_else(|| togi_types::fn_return_type(self.db, self.package, self.file, item.id));
      if let Some(ret) = &ret {
        collect_type(ret, decls, 0);
      }
      collect_row(
        &togi_types::fn_effect_row(self.db, self.package, self.file, item.id),
        decls,
        0,
      );
      let body = togi_types::infer_body(self.db, self.package, self.file, item.id);
      for ty in &body.param_types {
        collect_type(ty, decls, 0);
      }
      if let Some(ret) = &body.return_type {
        collect_type(ret, decls, 0);
      }
    }
  }
}

/// Every foreign declaration `ty` (transitively) mentions, in
/// encounter order. Depth is capped against cyclic shapes.
fn collect_type(ty: &Type, out: &mut Vec<DeclKey>, depth: usize) {
  if depth > 64 {
    return;
  }
  match ty.data() {
    TypeData::Nominal { decl, args, .. } => {
      out.push(decl.clone());
      for arg in args {
        collect_type(arg, out, depth + 1);
      }
    },
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => {
      collect_type(elem, out, depth + 1);
    },
    TypeData::Map(key, value) => {
      collect_type(key, out, depth + 1);
      collect_type(value, out, depth + 1);
    },
    TypeData::Tuple(elems) =>
      for elem in elems {
        collect_type(elem, out, depth + 1);
      },
    TypeData::Function {
      params,
      ret,
      effects,
    } => {
      for param in params {
        collect_type(param, out, depth + 1);
      }
      collect_type(ret, out, depth + 1);
      collect_row(effects, out, depth + 1);
    },
    TypeData::Record { fields, .. } =>
      for (_, field_ty) in fields {
        collect_type(field_ty, out, depth + 1);
      },
    TypeData::Union(members) =>
      for member in members {
        collect_type(member, out, depth + 1);
      },
    _ => {},
  }
}

/// Every foreign effect declaration in `row` (and its arguments).
fn collect_row(row: &EffectRow, out: &mut Vec<DeclKey>, depth: usize) {
  for app in &row.effects {
    collect_app(app, out, depth);
  }
}

/// Every name the user wrote anywhere in the module (bindings,
/// references, parameters, pattern leaves, `fn` names) — the same
/// set codegen's scope renaming avoids, so a renamed candidate
/// predicts the emitted internal name.
fn collect_user_names(db: &dyn Db, file: SourceFile, tree: &ModuleItemTree) -> BTreeSet<String> {
  let mut names = BTreeSet::new();
  for item in &tree.items {
    match item {
      Item::Function(item) => {
        names.insert(item.name.clone());
        names.insert(item.js_name());
      },
      Item::Import(item) =>
        for binding in &item.bindings {
          names.insert(binding.local.clone());
        },
      Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          names.insert(specifier.name.clone());
          names.insert(specifier.exported().to_owned());
        },
      Item::ExportAll(item) =>
        if let Some(name) = &item.name {
          names.insert(name.clone());
        },
      _ => {},
    }
    let with = togi_hir::function_body_with_source_map(db, file, item.id());
    for param in &with.body.params {
      names.insert(param.name.clone());
    }
    for expr in &with.body.exprs {
      match expr {
        Expr::Name(name) => {
          names.insert(name.clone());
        },
        Expr::Closure { params, .. } =>
          for param in params {
            names.insert(param.name.clone());
          },
        _ => {},
      }
    }
    for pattern in &with.body.patterns {
      match pattern {
        Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } => {
          names.insert(name.clone());
        },
        Pattern::PathVariant { segments, .. } => {
          names.extend(segments.iter().cloned());
        },
        _ => {},
      }
    }
  }
  names
}

/// One effect application: its declaration plus its type arguments.
fn collect_app(app: &EffectApp, out: &mut Vec<DeclKey>, depth: usize) {
  out.push(app.decl.clone());
  for arg in &app.args {
    collect_type(arg, out, depth + 1);
  }
}
