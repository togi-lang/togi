use super::{
  BTreeSet,
  Db,
  DeclKey,
  DeclKind,
  DeclOrigin,
  EffectApp,
  EffectRow,
  FieldSig,
  Item,
  ItemId,
  LowerCtx,
  ModuleItemTree,
  Package,
  SourceFile,
  StructFields,
  StructItem,
  Type,
  TypeIssue,
  generic_map,
  owner_key,
  resolve_type_path,
  togi_hir,
};

/// One lowered effect operation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OperationSig {
  /// The operation name.
  pub name: String,
  /// Whether declared `ctl`.
  pub ctl: bool,
  /// Parameter types, in order (an unannotated parameter is `Unknown`).
  pub params: Vec<Type>,
  /// The return type (`()` when omitted).
  pub ret: Type,
  /// The declared native effects (`with Async` / `with Js`, ADR-0016):
  /// performing the operation adds them to the performer's row.
  pub effects: EffectRow,
}

/// A lowered `effect` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectDecl {
  /// The effect name (empty for a non-effect item).
  pub name: String,
  /// The declaration key of the effect.
  pub decl: DeclKey,
  /// Generic parameter names, in order.
  pub generic_params: Vec<String>,
  /// The owner key for this declaration's generic parameters.
  pub owner: String,
  /// Operations, in declaration order.
  pub operations: Vec<OperationSig>,
  /// Lowering problems, in source order.
  pub issues: Vec<TypeIssue>,
}

/// Lowers the `effect` item `item` in `file`: its operations' types
/// with the effect's generic parameters rigid.
#[salsa::tracked(returns(clone))]
pub fn effect_decl(db: &dyn Db, package: Package, file: SourceFile, item: ItemId) -> EffectDecl {
  let tree = togi_hir::module_item_tree(db, file);
  let Some(Item::Effect(effect_item)) = item.get(&tree) else {
    return EffectDecl {
      name: String::new(),
      decl: DeclKey::core(""),
      generic_params: Vec::new(),
      owner: String::new(),
      operations: Vec::new(),
      issues: Vec::new(),
    };
  };
  let effect_item = effect_item.clone();
  let path = file.path(db).to_owned();
  let owner = owner_key(&path, &effect_item.name);
  let mut ctx = LowerCtx::new(
    db,
    package,
    file,
    &tree,
    generic_map(&owner, &effect_item.generic_params),
  );
  let mut operations = Vec::new();
  for operation in &effect_item.operations {
    let params = operation
      .params
      .iter()
      .map(|param| {
        param
          .ty
          .map_or_else(Type::unknown, |ty| ctx.lower(&tree, file, ty, true))
      })
      .collect();
    let ret = operation
      .return_type
      .map_or_else(Type::unit, |ty| ctx.lower(&tree, file, ty, false));
    // ADR-0016: only the natives may be declared (HIR lowering already
    // errors on any other term); keep just those here.
    let mut effects = EffectRow::empty();
    for term in &operation.effects {
      if matches!(term.name.as_str(), "Async" | "Js") {
        let app = EffectApp {
          decl: DeclKey::core(term.name.clone()),
          name: term.name.clone(),
          args: Vec::new(),
        };
        if !effects.effects.contains(&app) {
          effects.effects.push(app);
        }
      }
    }
    operations.push(OperationSig {
      name: operation.name.clone(),
      ctl: operation.ctl,
      params,
      ret,
      effects,
    });
  }
  let mut issues = ctx.issues;
  dedup_issues(&mut issues);
  EffectDecl {
    name: effect_item.name.clone(),
    decl: DeclKey::new(path, effect_item.name.clone()),
    generic_params: effect_item.generic_params,
    owner,
    operations,
    issues,
  }
}

/// Whether the effect declaration `decl` declares at least one `ctl`
/// operation (ADR-0016): codegen emits functions whose row contains
/// such an effect as generators.
#[must_use]
pub fn effect_has_ctl(db: &dyn Db, package: Package, decl: &DeclKey) -> bool {
  let Some(file) = togi_db::package_file(db, package, decl.module.clone()) else {
    return false;
  };
  let tree = togi_hir::module_item_tree(db, file);
  tree.items.iter().any(|item| {
    matches!(item, Item::Effect(effect) if effect.name == decl.name) && {
      let decl = effect_decl(db, package, file, item.id());
      decl.operations.iter().any(|operation| operation.ctl)
    }
  })
}

/// Resolves the effect declaration `name` used in `file` (a local or
/// imported effect) to its origin, if it is one.
#[must_use]
pub fn resolve_effect_origin(
  db: &dyn Db,
  package: Package,
  tree: &ModuleItemTree,
  file: SourceFile,
  name: &str,
) -> Option<DeclOrigin> {
  let origin = resolve_type_path(db, package, tree, file, &[name.to_owned()])?;
  (origin.kind == DeclKind::Effect).then_some(origin)
}

/// Drops exact duplicate issues (a cycle can be reported through two
/// expansion paths); order is otherwise discovery order, and the
/// rangeful queries sort by CST range anyway.
pub(super) fn dedup_issues(issues: &mut Vec<TypeIssue>) {
  let mut seen = BTreeSet::new();
  issues.retain(|issue| seen.insert((issue.code.clone(), issue.message.clone())));
}

pub(super) fn lower_decl_fields(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &ModuleItemTree,
  struct_item: &StructItem,
) -> StructFields {
  let path = file.path(db).to_owned();
  let owner = owner_key(&path, &struct_item.name);
  let mut ctx = LowerCtx::new(
    db,
    package,
    file,
    tree,
    generic_map(&owner, &struct_item.generic_params),
  );
  let fields = struct_item
    .fields
    .iter()
    .map(|field| FieldSig {
      name: field.name.clone(),
      ty: ctx.lower(tree, file, field.ty, false),
    })
    .collect();
  let mut issues = ctx.issues;
  dedup_issues(&mut issues);
  StructFields {
    name: struct_item.name.clone(),
    generic_params: struct_item.generic_params.clone(),
    owner,
    fields,
    issues,
  }
}
