use super::{
  BTreeSet,
  Body,
  ConstructorKind,
  ConstructorTarget,
  Db,
  EnumDecl,
  ImportBindingKind,
  Item,
  ModuleItemTree,
  Package,
  Pattern,
  PatternId,
  SourceFile,
  index_of_pattern,
  module_exports,
  module_item_tree,
  struct_target,
};

/// Whether a constructor's declared fields all have names (the
/// brace-delimited form, ADR-0021). The built-in `Some`/`Ok`/`Err`
/// targets carry their runtime key (`value`/`error`) as a field name
/// but are single unnamed fields, written with parentheses.
pub(super) fn target_is_named(target: &ConstructorTarget) -> bool {
  matches!(
    target.kind,
    ConstructorKind::Struct | ConstructorKind::Variant
  ) && !target.fields.is_empty()
    && target.fields.iter().all(Option::is_some)
}

/// How a constructor is named in diagnostics (`Shape::Rect`, `Item`).
pub(super) fn ctor_display(target: &ConstructorTarget) -> String {
  if target.enum_name.is_empty() {
    target.name.clone()
  } else {
    format!("{}::{}", target.enum_name, target.name)
  }
}

/// The name a bare-identifier pattern binds, when it binds one (`_` and
/// wildcards bind nothing).
pub(super) fn pattern_bind_name(body: &Body, pattern: PatternId) -> Option<String> {
  match body.patterns.get(index_of_pattern(pattern)) {
    Some(Pattern::Bind { name, .. } | Pattern::Identifier { name, .. }) if name != "_" =>
      Some(name.clone()),
    _ => None,
  }
}

/// The module in `package` a relative togi `source` written in the
/// module at `from_path` names, if any file has that path.
pub(super) fn target_module(
  db: &dyn Db,
  package: Package,
  from_path: &str,
  source: &str,
) -> Option<SourceFile> {
  let target_path = crate::resolve_togi_specifier(from_path, source)?;
  togi_db::package_file(db, package, target_path)
}

/// The import binding introducing `local` in `tree`, if any.
pub(super) fn import_binding<'a>(
  tree: &'a ModuleItemTree,
  local: &str,
) -> Option<(&'a crate::ImportItem, &'a crate::ImportBinding)> {
  for item in &tree.items {
    if let Item::Import(item) = item
      && let Some(binding) = item.bindings.iter().find(|binding| binding.local == local)
    {
      return Some((item, binding));
    }
  }
  None
}

/// The origin declaration of a name `module` exports as `exported`:
/// the (file, local name) where the declaration actually lives, traced
/// through local exports, re-exports (`export { … } from`, named or
/// aliased) and `export *` chains. Reads only position-free item trees
/// and `module_exports`, so a body edit in any exporter backdates it.
/// `None` when the name is not exported (or only reachable through an
/// external/unknown star).
pub(super) fn export_origin(
  db: &dyn Db,
  package: Package,
  module: SourceFile,
  exported: &str,
  visited: &mut BTreeSet<(String, String)>,
) -> Option<(SourceFile, String)> {
  let path = module.path(db).to_owned();
  if !visited.insert((path.clone(), exported.to_owned())) {
    return Some((module, exported.to_owned()));
  }
  let tree = module_item_tree(db, module);
  // Direct declarations and explicit exports win over stars (ADR-0018).
  for item in &tree.items {
    match item {
      Item::Function(item) if item.exported && !item.is_method() && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::Struct(item) if item.exported && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::Enum(item) if item.exported && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::TypeAlias(item) if item.exported && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::Effect(item)
        if item.exported
          && (item.name == exported || item.operations.iter().any(|op| op.name == exported)) =>
      {
        return Some((module, exported.to_owned()));
      },
      Item::EffectAlias(item) if item.exported && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::ExportDefault(_) if exported == "default" => {
        return Some((module, exported.to_owned()));
      },
      Item::ExportAll(item) if item.name.as_deref() == Some(exported) => {
        return Some((module, exported.to_owned()));
      },
      Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          if specifier.exported() != exported {
            continue;
          }
          return match &item.source {
            None =>
              if let Some((import_item, binding)) = import_binding(tree, &specifier.name) {
                if binding.kind == ImportBindingKind::Namespace {
                  Some((module, specifier.name.clone()))
                } else {
                  target_module(db, package, &path, import_item.source.as_deref()?)
                    .and_then(|target| {
                      export_origin(db, package, target, &binding.imported, visited)
                    })
                    .or_else(|| Some((module, specifier.name.clone())))
                }
              } else {
                Some((module, specifier.name.clone()))
              },
            Some(source) => target_module(db, package, &path, source)
              .and_then(|target| export_origin(db, package, target, &specifier.name, visited))
              .or_else(|| Some((module, exported.to_owned()))),
          };
        },
      _ => {},
    }
  }
  // Stars: follow the first target that exports the name.
  for item in &tree.items {
    if let Item::ExportAll(item) = item
      && item.name.is_none()
      && let Some(source) = &item.source
      && let Some(target) = target_module(db, package, &path, source)
      && module_exports(db, package, target).exports(exported)
      && let Some(origin) = export_origin(db, package, target, exported, visited)
    {
      return Some(origin);
    }
  }
  None
}

/// The module a namespace export `exported` of `module` stands for
/// (`export * as ns from '…'`, or a re-export of such a namespace), so
/// `ns::Enum::Variant` through a re-exported namespace still resolves.
pub(super) fn namespace_export_target(
  db: &dyn Db,
  package: Package,
  module: SourceFile,
  exported: &str,
  visited: &mut BTreeSet<(String, String)>,
) -> Option<SourceFile> {
  let path = module.path(db).to_owned();
  if !visited.insert((path.clone(), exported.to_owned())) {
    return None;
  }
  let tree = module_item_tree(db, module);
  for item in &tree.items {
    match item {
      Item::ExportAll(item) if item.name.as_deref() == Some(exported) => {
        return item
          .source
          .as_deref()
          .and_then(|source| target_module(db, package, &path, source));
      },
      Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          if specifier.exported() != exported {
            continue;
          }
          return match &item.source {
            None => {
              let (import_item, binding) = import_binding(tree, &specifier.name)?;
              let source = import_item.source.as_deref()?;
              let target = target_module(db, package, &path, source)?;
              if binding.kind == ImportBindingKind::Namespace {
                Some(target)
              } else {
                namespace_export_target(db, package, target, &binding.imported, visited)
              }
            },
            Some(source) => {
              let target = target_module(db, package, &path, source)?;
              namespace_export_target(db, package, target, &specifier.name, visited)
            },
          };
        },
      _ => {},
    }
  }
  for item in &tree.items {
    if let Item::ExportAll(item) = item
      && item.name.is_none()
      && let Some(source) = &item.source
      && let Some(target) = target_module(db, package, &path, source)
      && module_exports(db, package, target).exports(exported)
      && let Some(found) = namespace_export_target(db, package, target, exported, visited)
    {
      return Some(found);
    }
  }
  None
}

/// What an exported name turned out to be, for constructor resolution.
pub(super) enum ExportedDecl {
  /// A struct constructor target (from its declaration).
  Struct(ConstructorTarget),
  /// An enum declaration, usable under the importing module's local name.
  Enum(EnumDecl),
  /// A module namespace: further member/variant lookups go there.
  Namespace(SourceFile),
}

/// Resolves what `module` exports as `exported` to a declaration:
/// traced through re-exports and stars to the origin item tree.
pub(super) fn exported_decl(
  db: &dyn Db,
  package: Package,
  module: SourceFile,
  exported: &str,
  local_name: &str,
) -> Option<ExportedDecl> {
  if let Some((origin_file, origin_name)) =
    export_origin(db, package, module, exported, &mut BTreeSet::new())
  {
    let tree = module_item_tree(db, origin_file);
    for item in &tree.items {
      match item {
        Item::Struct(item) if item.name == origin_name => {
          return Some(ExportedDecl::Struct(struct_target(item)));
        },
        Item::Enum(item) if item.name == origin_name => {
          let mut decl = EnumDecl::from_item(item, local_name);
          decl.origin = (origin_file.path(db).to_owned(), origin_name);
          return Some(ExportedDecl::Enum(decl));
        },
        _ => {},
      }
    }
  }
  namespace_export_target(db, package, module, exported, &mut BTreeSet::new())
    .map(ExportedDecl::Namespace)
}

/// The method `method` declared on the type `declared` in
/// `origin_file`, if any: a `fn` item whose receiver names that type
/// in its declaring module.
pub(super) fn find_method_target(
  db: &dyn Db,
  origin_file: SourceFile,
  declared: &str,
  method: &str,
) -> Option<crate::MethodTarget> {
  let tree = module_item_tree(db, origin_file);
  let type_exported = tree.items.iter().any(|item| match item {
    Item::Struct(item) => item.name == declared && item.exported,
    Item::Enum(item) => item.name == declared && item.exported,
    _ => false,
  });
  for item in &tree.items {
    if let Item::Function(item) = item
      && let Some(receiver) = &item.receiver
      && receiver.base_name() == declared
      && item.name == method
    {
      return Some(crate::MethodTarget {
        js_name: format!("{declared}${method}"),
        type_name: declared.to_owned(),
        method: method.to_owned(),
        module: origin_file.path(db).to_owned(),
        item: u32::try_from(item.id.index()).unwrap_or(u32::MAX),
        exported: item.exported || type_exported,
        has_self: item.has_self(),
      });
    }
  }
  None
}

/// The derived associated function `method` on the type `declared` in
/// `origin_file`, if the type's `#[derive(...)]` requests it
/// (ADR-0009): no `fn` item declares it.
pub(super) fn find_derived_target(
  db: &dyn Db,
  origin_file: SourceFile,
  declared: &str,
  method: &str,
) -> Option<crate::DerivedTarget> {
  let kind = match method {
    "encode" => crate::DerivedKind::Encode,
    "decode" => crate::DerivedKind::Decode,
    "inspect" => crate::DerivedKind::Inspect,
    "default" => crate::DerivedKind::Default,
    "hash" => crate::DerivedKind::Hash,
    "cmp" => crate::DerivedKind::Ord,
    _ => return None,
  };
  let tree = module_item_tree(db, origin_file);
  for item in &tree.items {
    let (name, exported, derives) = match item {
      Item::Struct(item) => (&item.name, item.exported, item.derives),
      Item::Enum(item) => (&item.name, item.exported, item.derives),
      _ => continue,
    };
    if name != declared {
      continue;
    }
    let requested = match kind {
      crate::DerivedKind::Encode => derives.encode,
      crate::DerivedKind::Decode => derives.decode,
      crate::DerivedKind::Inspect => derives.inspect,
      crate::DerivedKind::Default => derives.default,
      crate::DerivedKind::Hash => derives.hash,
      crate::DerivedKind::Ord => derives.ord,
    };
    if !requested {
      return None;
    }
    return Some(crate::DerivedTarget {
      type_name: declared.to_owned(),
      kind,
      module: origin_file.path(db).to_owned(),
      item: u32::try_from(item.id().index()).unwrap_or(u32::MAX),
      exported,
    });
  }
  None
}
