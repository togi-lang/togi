use super::{
  ArgRef,
  BTreeSet,
  Checker,
  DeclKey,
  DeclOrigin,
  EffectApp,
  EffectRow,
  EffectVar,
  ExprId,
  IssueAt,
  Item,
  ItemId,
  MethodDecl,
  NO_METHOD_CODE,
  OperationTarget,
  SourceFile,
  Type,
  TypeData,
  TypeIssue,
  effect_decl,
  local_decl,
};

impl Checker<'_> {
  /// The fixed signature of a `std` prelude operation (ADR-0016:
  /// `Clock`, `Console`, `Net`, `Random`; ADR-0030: `Task`), whose
  /// names mirror `STD_EFFECTS` in `togi_hir` resolution. The `Task`
  /// combinators are generic exactly as ADR-0030 writes them: the
  /// closure's row is a fresh row variable the argument binds, and
  /// the performed row is `Task` joined with it.
  pub(super) fn std_operation_type(&mut self, target: &OperationTarget) -> Option<Type> {
    let app = EffectApp {
      decl: DeclKey::core(target.effect.clone()),
      name: target.effect.clone(),
      args: Vec::new(),
    };
    let plain = |params: Vec<Type>, ret: Type| {
      Some(Type::function_with_effects(params, ret, EffectRow {
        effects: vec![app.clone()],
        vars: Vec::new(),
      }))
    };
    match (target.effect.as_str(), target.operation.as_str()) {
      ("Clock", "now") => plain(vec![], Type::number()),
      ("Console", "log" | "error" | "warn") => plain(vec![Type::string()], Type::unit()),
      ("Net", "fetch") => plain(vec![Type::string()], Type::string()),
      ("Random", "randomInt") => plain(vec![Type::int(), Type::int()], Type::int()),
      ("Task", "sleep") => plain(vec![Type::number()], Type::unit()),
      ("Task", "spawn") => {
        // ADR-0030 writes the closure as returning `()`, but a
        // generic result (discarded) accepts that as the `()` case
        // and the common `spawn(() => loadUser(0))` shape besides;
        // `spawn` itself still returns `()`.
        let t = self.fresh();
        let e = self.fresh_row_var();
        let task = Type::function_with_effects(vec![], t, EffectRow {
          effects: Vec::new(),
          vars: vec![EffectVar::Var(e)],
        });
        Some(Type::function_with_effects(
          vec![task],
          Type::unit(),
          EffectRow {
            effects: vec![app],
            vars: vec![EffectVar::Var(e)],
          },
        ))
      },
      ("Task", "all") => {
        let t = self.fresh();
        let e = self.fresh_row_var();
        let task = Type::function_with_effects(vec![], t.clone(), EffectRow {
          effects: Vec::new(),
          vars: vec![EffectVar::Var(e)],
        });
        Some(Type::function_with_effects(
          vec![Type::array(task)],
          Type::array(t),
          EffectRow {
            effects: vec![app],
            vars: vec![EffectVar::Var(e)],
          },
        ))
      },
      ("Task", "race") => {
        let t = self.fresh();
        let e = self.fresh_row_var();
        let task = Type::function_with_effects(vec![], t.clone(), EffectRow {
          effects: Vec::new(),
          vars: vec![EffectVar::Var(e)],
        });
        Some(Type::function_with_effects(
          vec![Type::array(task)],
          t,
          EffectRow {
            effects: vec![app],
            vars: vec![EffectVar::Var(e)],
          },
        ))
      },
      ("Task", "allMap") => {
        let a = self.fresh();
        let b = self.fresh();
        let e = self.fresh_row_var();
        let f = Type::function_with_effects(vec![a.clone()], b.clone(), EffectRow {
          effects: Vec::new(),
          vars: vec![EffectVar::Var(e)],
        });
        Some(Type::function_with_effects(
          vec![Type::array(a), f],
          Type::array(b),
          EffectRow {
            effects: vec![app],
            vars: vec![EffectVar::Var(e)],
          },
        ))
      },
      _ => None,
    }
  }

  /// Instantiates an effect operation's function type: the effect's
  /// generic parameters become fresh variables, its declaration
  /// becomes the row (`Log` for `Log.log`).
  pub(super) fn operation_type(&mut self, target: &OperationTarget) -> Option<Type> {
    // A `std` prelude operation (ADR-0016/0030) is declared by no
    // module: its signature is the fixed one below, under the
    // pseudo-module `core` like the natives.
    if target.module == "core" {
      return self.std_operation_type(target);
    }
    let file = togi_db::package_file(self.db, self.package, target.module.clone())?;
    let decl = effect_decl(self.db, self.package, file, ItemId(target.item));
    let operation = decl
      .operations
      .iter()
      .find(|operation| operation.name == target.operation)?
      .clone();
    self.instantiate_row_vars.clear();
    let map = self.instantiate_params(&decl.owner, &decl.generic_params, &[]);
    let params: Vec<Type> = operation
      .params
      .iter()
      .map(|param| Self::subst_params(&map, param))
      .collect();
    let ret = Self::subst_params(&map, &operation.ret);
    let args: Vec<Type> = decl
      .generic_params
      .iter()
      .enumerate()
      .map(|(index, _)| {
        map
          .get(&(decl.owner.clone(), u32::try_from(index).unwrap_or(u32::MAX)))
          .cloned()
          .unwrap_or_else(Type::unknown)
      })
      .collect();
    let app = EffectApp {
      decl: decl.decl.clone(),
      name: decl.name.clone(),
      args,
    };
    // ADR-0016: the operation's declared native effects (`with Async`)
    // join the performer's row alongside the effect itself.
    let mut effects = vec![app];
    for declared in &operation.effects.effects {
      if !effects.contains(declared) {
        effects.push(declared.clone());
      }
    }
    Some(Type::function_with_effects(params, ret, EffectRow {
      effects,
      vars: Vec::new(),
    }))
  }

  /// Applies a call performing an effect operation: arguments are
  /// checked against the operation signature and the operation's
  /// effect joins the performed row (unless handled); codegen emits
  /// `fn` operations by evidence passing and `ctl` operations as
  /// generator yields (ADR-0007/0016).
  pub(super) fn apply_operation(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    target: &OperationTarget,
    arg_refs: &[ArgRef],
  ) -> Type {
    let target = target.clone();
    let origin_file = togi_db::package_file(self.db, self.package, target.module.clone());
    if origin_file.is_some_and(|file| file != self.file) && !target.exported {
      self.issues.push(TypeIssue::new(
        NO_METHOD_CODE,
        format!(
          "`{}` has no operation `{}`",
          target.effect, target.operation
        ),
        IssueAt::Expr(callee),
      ));
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Type::extern_();
    }
    let Some(fn_ty) = self.operation_type(&target) else {
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Type::extern_();
    };
    self.expr_types.insert(callee, fn_ty.clone());
    if let Some(decl) = fn_ty
      .effect_row()
      .and_then(|row| row.effects.first().map(|app| app.decl.clone()))
    {
      self.record_handled_op_call(&decl, &target.operation, arg_refs);
    }
    self.apply_function(call_id, callee, &fn_ty, arg_refs, None)
  }

  /// Every effect in scope (local and imported) whose declaration is
  /// `decl`, with its file and item, for handler-clause resolution.
  pub(super) fn effects_for_operation(
    &self,
    operation: &str,
  ) -> Vec<(crate::signatures::EffectDecl, SourceFile, ItemId)> {
    let mut out: Vec<(crate::signatures::EffectDecl, SourceFile, ItemId)> = Vec::new();
    let mut push = |decl: crate::signatures::EffectDecl, file: SourceFile, item: ItemId| {
      if decl
        .operations
        .iter()
        .any(|candidate| candidate.name == operation)
        && !out.iter().any(|(seen, _, _)| seen.decl == decl.decl)
      {
        out.push((decl, file, item));
      }
    };
    for item in &self.tree.items {
      if let Item::Effect(effect_item) = item {
        push(
          effect_decl(self.db, self.package, self.file, effect_item.id),
          self.file,
          effect_item.id,
        );
      }
    }
    let from_path = self.file.path(self.db);
    for item in &self.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      let Some(source) = import.source.as_deref() else {
        continue;
      };
      let Some(target) = crate::signatures::target_module(self.db, self.package, from_path, source)
      else {
        continue;
      };
      for binding in &import.bindings {
        if binding.kind == togi_hir::ImportBindingKind::Namespace {
          continue;
        }
        let Some((origin_file, origin_name)) = crate::signatures::export_origin(
          self.db,
          self.package,
          target,
          &binding.imported,
          &mut BTreeSet::new(),
        ) else {
          continue;
        };
        let origin_tree = togi_hir::module_item_tree(self.db, origin_file);
        for origin_item in &origin_tree.items {
          if let Item::Effect(effect_item) = origin_item
            && (effect_item.name == origin_name
              || effect_item
                .operations
                .iter()
                .any(|candidate| candidate.name == origin_name))
          {
            push(
              effect_decl(self.db, self.package, origin_file, effect_item.id),
              origin_file,
              effect_item.id,
            );
          }
        }
      }
    }
    out
  }

  /// The declaration origin of a nominal receiver type, when it is a
  /// user `struct`/`enum` (never the core `Option`/`Result`).
  pub(super) fn nominal_origin(&self, ty: &Type) -> Option<DeclOrigin> {
    let (decl, _) = match ty.data() {
      TypeData::Nominal { decl, args, .. } => (decl.clone(), args.clone()),
      _ => return None,
    };
    if decl.module == "core" {
      return None;
    }
    let file = togi_db::package_file(self.db, self.package, decl.module)?;
    let tree = togi_hir::module_item_tree(self.db, file);
    let origin = local_decl(&tree, file, &decl.name)?;
    (origin.kind != crate::signatures::DeclKind::Alias).then_some(origin)
  }

  /// Whether the nominal type `ty` declares a field (or, for an enum,
  /// a variant field or the tag) named `name`.
  pub(super) fn has_nominal_field(&mut self, ty: &Type, name: &str) -> bool {
    if self.nominal_field(ty, name).is_some() {
      return true;
    }
    if let Some(record) = self.nominal_as_record(ty)
      && let TypeData::Record { fields, .. } = record.data()
    {
      return fields.iter().any(|(field_name, _)| field_name == name);
    }
    false
  }

  /// The JavaScript name and declaring module of a resolved method.
  pub(super) fn method_js(&self, method: &MethodDecl) -> (String, String) {
    let type_name = method
      .signature
      .receiver_type_name
      .clone()
      .unwrap_or_default();
    (
      format!("{}${}", type_name, method.signature.name),
      method.file.path(self.db).to_owned(),
    )
  }
}
