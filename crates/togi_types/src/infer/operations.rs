use super::{
  ArgRef,
  BTreeSet,
  Checker,
  DeclKey,
  DeclOrigin,
  EFFECT_MISMATCH_CODE,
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
  helpers::native_async_app,
  local_decl,
};

/// The parameters, the return type and whether the operation declares
/// `Async`, for each `std` operation without generics: all but the
/// ones of `Task`.
fn std_plain_signature(effect: &str, operation: &str) -> Option<(Vec<Type>, Type, bool)> {
  match (effect, operation) {
    ("Clock", "now") => Some((vec![], Type::number(), false)),
    ("Console", "log" | "error" | "warn") => Some((vec![Type::string()], Type::unit(), false)),
    ("Net", "fetch") => Some((vec![Type::string()], Type::string(), true)),
    ("Random", "randomInt") => Some((vec![Type::int(), Type::int()], Type::int(), false)),
    _ => None,
  }
}

/// The declaration of a `std` effect as a `handle` sees it, or `None`
/// for `Task`, whose generic operations no clause can implement.
fn std_effect_decl(effect: &str, operations: &[&str]) -> Option<crate::signatures::EffectDecl> {
  let operations = operations
    .iter()
    .map(|operation| {
      let (params, ret, waits) = std_plain_signature(effect, operation)?;
      Some(crate::signatures::OperationSig {
        name: (*operation).to_owned(),
        ctl: false,
        params,
        ret,
        effects: EffectRow {
          effects: if waits {
            vec![native_async_app()]
          } else {
            Vec::new()
          },
          vars: Vec::new(),
        },
      })
    })
    .collect::<Option<Vec<_>>>()?;
  Some(crate::signatures::EffectDecl {
    name: effect.to_owned(),
    decl: DeclKey::core(effect),
    generic_params: Vec::new(),
    owner: String::new(),
    operations,
    issues: Vec::new(),
  })
}

impl Checker<'_> {
  /// The fixed signature of a `std` prelude operation (ADR-0016:
  /// `Clock`, `Console`, `Net`, `Random`; ADR-0030: `Task`), whose
  /// names mirror `STD_EFFECTS` in `togi_hir` resolution. The `Task`
  /// combinators are generic exactly as ADR-0030 writes them: the
  /// closure's row is a fresh row variable the argument binds, and
  /// the performed row is `Task` joined with it. Every operation that
  /// waits (all of `Task` but `spawn`, and `Net.fetch`) also performs
  /// `Async`, so its call is awaited.
  pub(super) fn std_operation_type(&mut self, target: &OperationTarget) -> Option<Type> {
    let app = EffectApp {
      decl: DeclKey::core(target.effect.clone()),
      name: target.effect.clone(),
      args: Vec::new(),
    };
    let row = |effects: Vec<EffectApp>, vars: Vec<EffectVar>| EffectRow { effects, vars };
    let waiting = |params: Vec<Type>, ret: Type, vars: Vec<EffectVar>| {
      Some(Type::function_with_effects(
        params,
        ret,
        row(vec![app.clone(), native_async_app()], vars),
      ))
    };
    if let Some((params, ret, waits)) = std_plain_signature(&target.effect, &target.operation) {
      return if waits {
        waiting(params, ret, Vec::new())
      } else {
        Some(Type::function_with_effects(
          params,
          ret,
          row(vec![app], Vec::new()),
        ))
      };
    }
    match (target.effect.as_str(), target.operation.as_str()) {
      ("Task", "sleep") => waiting(vec![Type::number()], Type::unit(), Vec::new()),
      ("Task", "spawn") => {
        // ADR-0030 writes the closure as returning `()`, but a
        // generic result (discarded) accepts that as the `()` case
        // and the common `spawn(() => loadUser(0).await)` shape
        // besides; `spawn` itself still returns `()`. The closure's
        // `Async` is named by the parameter rather than bound into
        // `e`: nothing waits for the task, so it stops here.
        let t = self.fresh();
        let e = EffectVar::Var(self.fresh_row_var());
        let task =
          Type::function_with_effects(vec![], t, row(vec![native_async_app()], vec![e.clone()]));
        Some(Type::function_with_effects(
          vec![task],
          Type::unit(),
          row(vec![app], vec![e]),
        ))
      },
      ("Task", "all" | "race") => {
        let t = self.fresh();
        let e = EffectVar::Var(self.fresh_row_var());
        let task = Type::function_with_effects(vec![], t.clone(), row(Vec::new(), vec![e.clone()]));
        let ret = if target.operation == "all" {
          Type::array(t)
        } else {
          t
        };
        waiting(vec![Type::array(task)], ret, vec![e])
      },
      ("Task", "allMap") => {
        let a = self.fresh();
        let b = self.fresh();
        let e = EffectVar::Var(self.fresh_row_var());
        let f =
          Type::function_with_effects(vec![a.clone()], b.clone(), row(Vec::new(), vec![e.clone()]));
        waiting(vec![Type::array(a), f], Type::array(b), vec![e])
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
    if target.module == "core"
      && target.effect == "Task"
      && let Some(row) = fn_ty.effect_row()
    {
      self
        .task_calls
        .push((call_id, target.operation.clone(), row));
    }
    self.apply_function(call_id, callee, &fn_ty, arg_refs, None)
  }

  /// Rejects a `Task` operation whose closures perform a `ctl` effect
  /// (ADR-0030): the handler calls a closure as a plain or `async`
  /// function and cannot drive its generator frames. Run once the
  /// whole body is inferred, when the closure's row is known; the
  /// operation's own row holds only `Task` and `Async` beside it.
  pub(super) fn check_task_closure_rows(&mut self) {
    for (call_id, operation, row) in std::mem::take(&mut self.task_calls) {
      let ctl_names: Vec<String> = self
        .resolve_row(&row)
        .effects
        .iter()
        .filter(|app| {
          !app.is_native() && crate::signatures::effect_has_ctl(self.db, self.package, &app.decl)
        })
        .map(|app| format!("`{}`", app.name))
        .collect();
      if !ctl_names.is_empty() {
        self.issues.push(TypeIssue::new(
          EFFECT_MISMATCH_CODE,
          format!(
            "a closure performing ctl effect{} {} cannot be passed to `Task::{operation}`: \
             its handler cannot drive generator frames; handle the effect inside the closure",
            if ctl_names.len() == 1 { "" } else { "s" },
            ctl_names.join(", ")
          ),
          IssueAt::Expr(call_id),
        ));
      }
    }
  }

  /// The `std` effect providing `operation` with its operations,
  /// unless this module declares or imports an effect of that name,
  /// which shadows it whole (as in `togi_hir` resolution).
  fn std_effect_for_operation(
    &self,
    operation: &str,
  ) -> Option<(ItemId, &'static str, &'static [&'static str])> {
    let (index, (effect, operations)) = togi_hir::STD_EFFECTS
      .iter()
      .enumerate()
      .find(|(_, (_, operations))| operations.contains(&operation))?;
    let shadowed =
      crate::signatures::resolve_effect_origin(self.db, self.package, self.tree, self.file, effect)
        .is_some();
    (!shadowed).then(|| {
      (
        ItemId(u32::try_from(index).unwrap_or(u32::MAX)),
        *effect,
        *operations,
      )
    })
  }

  /// Whether a clause named `operation` means an operation of the
  /// `std` effect `Task`, which a `handle` cannot replace.
  pub(super) fn is_std_task_operation(&self, operation: &str) -> bool {
    self
      .std_effect_for_operation(operation)
      .is_some_and(|(_, effect, _)| effect == "Task")
  }

  /// Every effect in scope that declares `operation`, with its file
  /// and item, for handler-clause resolution: the local and imported
  /// ones, or else the `std` one, since a declared effect wins an
  /// unqualified operation name.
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
    if out.is_empty()
      && let Some((item, effect, operations)) = self.std_effect_for_operation(operation)
      && let Some(decl) = std_effect_decl(effect, operations)
    {
      out.push((decl, self.file, item));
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
    let origin = local_decl(tree, file, &decl.name)?;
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
    let module = method
      .bare_specifier
      .clone()
      .unwrap_or_else(|| method.file.path(self.db).to_owned());
    (format!("{}${}", type_name, method.signature.name), module)
  }
}
