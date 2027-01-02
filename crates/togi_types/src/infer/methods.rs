use super::{
  ArgContext,
  ArgRef,
  BTreeMap,
  Checker,
  EffectRow,
  ExprId,
  HirTypeId,
  IssueAt,
  ItemId,
  MethodCall,
  MethodDecl,
  MethodTarget,
  MethodValue,
  NO_METHOD_CODE,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  contains_unknown,
  decl_key_of,
  fn_effect_row,
  fn_return_type,
  item_signature,
  method_suggestion,
  resolve_decl_for_path,
  visible_methods_of_decl,
};

impl Checker<'_> {
  /// Instantiates a method signature into a function type (with the
  /// `self` parameter included): the receiver type's parameters take
  /// the receiver's arguments (fresh variables for a qualified call,
  /// where the first argument binds them), and the method's own
  /// generic parameters take a turbofish's types or fresh variables.
  /// An unannotated private method's return type comes from
  /// [`fn_return_type`] in its declaring module.
  pub(super) fn instantiate_method(
    &mut self,
    method: &MethodDecl,
    receiver_ty: Option<&Type>,
    given: Option<&[Type]>,
  ) -> Type {
    let sig = method.signature.clone();
    let receiver_args: Vec<Type> =
      receiver_ty.map_or_else(Vec::new, |ty| match self.resolve(ty).data() {
        TypeData::Nominal { args, .. } => args.clone(),
        _ => Vec::new(),
      });
    let mut map: BTreeMap<(String, u32), Type> = BTreeMap::new();
    for index in 0 .. sig.type_generic_params.len() {
      let ty = receiver_args
        .get(index)
        .cloned()
        .unwrap_or_else(|| self.fresh());
      map.insert(
        (
          sig.type_owner.clone(),
          u32::try_from(index).unwrap_or(u32::MAX),
        ),
        ty,
      );
    }
    for index in 0 .. sig.generic_params.len() {
      let ty = given
        .and_then(|given| given.get(index).cloned())
        .unwrap_or_else(|| self.fresh());
      map.insert(
        (sig.owner.clone(), u32::try_from(index).unwrap_or(u32::MAX)),
        ty,
      );
    }
    // Parameters and the return instantiate through
    // `instantiate_with` (for both the method's and its receiver
    // type's owners), not plain substitution: a nested function
    // type's `with e` must freshen to the same row variable as the
    // method's own row (F9: `Box::apply<e>(f: fn(..) with e)` kept
    // the rigid parameter, so a `ctl` callback never fitted).
    self.instantiate_row_vars.clear();
    let instantiate = |checker: &mut Self, map: &mut BTreeMap<(String, u32), Type>, ty: &Type| {
      let ty = checker.instantiate_with(map, &sig.owner, ty);
      checker.instantiate_with(map, &sig.type_owner, &ty)
    };
    let mut params: Vec<Type> = Vec::new();
    for param in &sig.params {
      let ty = match &param.ty {
        Some(ty) => instantiate(self, &mut map, ty),
        None => self.fresh(),
      };
      params.push(ty);
    }
    let is_self_call = (method.file, method.item) == (self.file, self.item_id);
    let inferred_ret = if sig.return_type.is_none() && !is_self_call {
      fn_return_type(self.db, self.package, method.file, method.item)
        .filter(|ret| !contains_unknown(ret))
    } else {
      None
    };
    let ret_source = inferred_ret.or_else(|| sig.return_type.clone());
    let ret = match &ret_source {
      Some(ty) => instantiate(self, &mut map, ty),
      None => self.fresh(),
    };
    let row_source = sig.effects.clone().or_else(|| {
      if method.file == self.file
        && let Some(row) = self
          .scc_overrides
          .as_ref()
          .and_then(|overrides| overrides.get(&method.item).cloned())
      {
        Some(row)
      } else if is_self_call {
        None
      } else {
        Some(fn_effect_row(
          self.db,
          self.package,
          method.file,
          method.item,
        ))
      }
    });
    let owners = vec![sig.owner.clone(), sig.type_owner];
    let row = row_source.map_or_else(EffectRow::empty, |declared| {
      self.instantiate_effect_row(&declared, &owners, &map)
    });
    self.instantiated_generics = map;
    Type::function_with_effects(params, ret, row)
  }

  /// Validates a turbofish on a method call against the method's own
  /// generic parameters, lowering the written types. `None` (with a
  /// diagnostic already issued) on an arity mismatch.
  pub(super) fn method_given(
    &mut self,
    call_id: ExprId,
    sig: &crate::signatures::FnSignature,
    type_args: &[HirTypeId],
  ) -> Option<Vec<Type>> {
    if type_args.is_empty() {
      return Some(Vec::new());
    }
    if type_args.len() != sig.generic_params.len() {
      let expected = sig.generic_params.len();
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected {expected} type argument{}, found {}",
          if expected == 1 { "" } else { "s" },
          type_args.len()
        ),
        IssueAt::Expr(call_id),
      ));
      return None;
    }
    Some(
      type_args
        .iter()
        .map(|id| self.body_type(*id, false, IssueAt::Expr(call_id)))
        .collect(),
    )
  }

  /// The convention of a method's declared row (its minimal
  /// variant, ADR-0007): its written row, else its inferred row
  /// from the declaring module.
  pub(super) fn method_concrete(&self, method: &MethodDecl) -> super::ConcreteMode {
    let row = method.signature.effects.clone().or_else(|| {
      if (method.file, method.item) == (self.file, self.item_id) {
        None
      } else {
        Some(fn_effect_row(
          self.db,
          self.package,
          method.file,
          method.item,
        ))
      }
    });
    row.map_or(super::ConcreteMode::Direct, |row| {
      self.convention_of_row(&row).concrete()
    })
  }

  /// Records a settled method call and its callee value for codegen.
  pub(super) fn record_method(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    method: &MethodDecl,
    receiver: Option<ExprId>,
    arity: usize,
  ) {
    let (js_name, module) = self.method_js(method);
    let concrete = self.method_concrete(method);
    self.method_calls.insert(call_id, MethodCall {
      js_name: js_name.clone(),
      module: module.clone(),
      has_self: method.signature.has_self,
      receiver,
      concrete,
    });
    self.method_values.insert(callee, MethodValue {
      js_name,
      module,
      receiver,
      arity,
      concrete,
    });
  }

  /// Records only a method value (no call) for codegen.
  pub(super) fn record_method_value(
    &mut self,
    id: ExprId,
    method: &MethodDecl,
    receiver: Option<ExprId>,
    arity: usize,
  ) {
    let (js_name, module) = self.method_js(method);
    let concrete = self.method_concrete(method);
    self.method_values.insert(id, MethodValue {
      js_name,
      module,
      receiver,
      arity,
      concrete,
    });
  }

  /// The method `target` names, from its declaring module.
  pub(super) fn method_decl_of(&self, target: &MethodTarget) -> Option<MethodDecl> {
    let file = togi_db::package_file(self.db, self.package, target.module.clone())?;
    let item = ItemId(target.item);
    Some(MethodDecl {
      file,
      item,
      signature: item_signature(self.db, self.package, file, item).clone(),
      exported: target.exported,
      bare_specifier: None,
    })
  }

  /// Whether the type named `type_name` (resolved from this module)
  /// derives the trait `name` (`hash`/`encode`/`decode`/`inspect`/
  /// `default`/`cmp`).
  fn type_derives(&self, type_name: &str, name: &str) -> bool {
    let Some(origin) =
      resolve_decl_for_path(self.db, self.package, self.file, &[type_name.to_owned()])
    else {
      return false;
    };
    let tree = togi_hir::module_item_tree(self.db, origin.file);
    let derives = match origin.item.get(tree) {
      Some(togi_hir::Item::Struct(item)) => item.derives,
      Some(togi_hir::Item::Enum(item)) => item.derives,
      _ => return false,
    };
    match name {
      "hash" => derives.hash,
      "encode" => derives.encode,
      "decode" => derives.decode,
      "inspect" => derives.inspect,
      "default" => derives.default,
      "cmp" => derives.ord,
      _ => false,
    }
  }

  /// Reports `togi/no-method` for a receiver type with an optional
  /// did-you-mean over its visible methods.
  pub(super) fn no_method(
    &mut self,
    callee: ExprId,
    type_name: &str,
    name: &str,
    methods: &[MethodDecl],
  ) {
    let candidates: Vec<String> = methods
      .iter()
      .map(|method| method.signature.name.clone())
      .collect();
    let suggestion = method_suggestion(name, &candidates);
    let mut suffix = suggestion.map_or_else(String::new, |s| format!("; did you mean `{s}`?"));
    // Derived traits are associated functions, not methods:
    // `c1.hash()` on a `Hash`-deriving `Counter` means
    // `Counter::hash(c1)`.
    if suffix.is_empty()
      && matches!(
        name,
        "hash" | "encode" | "decode" | "inspect" | "default" | "cmp"
      )
      && self.type_derives(type_name, name)
    {
      suffix = format!("; did you mean `{type_name}::{name}(...)`?");
    }
    self.issues.push(TypeIssue::new(
      NO_METHOD_CODE,
      format!("`{type_name}` has no method `{name}`{suffix}"),
      IssueAt::Expr(callee),
    ));
  }

  /// The bare specifier importing the nominal type `ty` (under the
  /// `node_modules/<pkg>` module key) and its imported name, if any.
  pub(super) fn bare_import_for(&self, ty: &Type) -> Option<(String, String)> {
    let TypeData::Nominal { decl, .. } = ty.data() else {
      return None;
    };
    if decl.module == "core" || !decl.module.starts_with("node_modules/") {
      return None;
    }
    for item in &self.tree.items {
      let togi_hir::Item::Import(import) = item else {
        continue;
      };
      let Some(source) = import.source.as_deref() else {
        continue;
      };
      if crate::pkg_interface::bare_pkg_module_key(source).as_ref() != Some(&decl.module) {
        continue;
      }
      if import
        .bindings
        .iter()
        .any(|binding| binding.imported == decl.name)
      {
        return Some((source.to_owned(), decl.name.clone()));
      }
    }
    // Indirect package types (`main.tg` -> `./lib.tg` -> `'dep'`):
    // the current file may not import the nominal at all, so derive
    // the specifier from the nominal's own module key
    // (`node_modules/<pkg>`) when the package's `@togi` tag declares
    // it.
    let specifier = decl.module.strip_prefix("node_modules/")?;
    if crate::pkg_interface::bare_pkg_type_decl(self.db, self.package, specifier, &decl.name)
      .is_some()
    {
      return Some((specifier.to_owned(), decl.name.clone()));
    }
    None
  }

  /// The exported methods of a bare-package nominal type `ty` from
  /// its `@togi` interface, as method declarations over the tag
  /// signatures (no source item exists for them). `None` when `ty`
  /// is no imported bare-package type.
  pub(super) fn bare_methods_of(&self, ty: &Type) -> Option<Vec<MethodDecl>> {
    let (source, imported) = self.bare_import_for(ty)?;
    let mut out = Vec::new();
    for method_name in
      crate::pkg_interface::bare_pkg_method_names(self.db, self.package, &source, &imported)
    {
      let Some(signature) = crate::pkg_interface::bare_pkg_method_signature(
        self.db,
        self.package,
        &source,
        &imported,
        &method_name,
      ) else {
        continue;
      };
      out.push(MethodDecl {
        file: self.file,
        item: ItemId(u32::MAX),
        signature,
        exported: true,
        bare_specifier: Some(source.clone()),
      });
    }
    Some(out)
  }

  /// Whether a bare-package nominal type declares a field (or enum
  /// variant field) named `name` in its `@togi` tag.
  pub(super) fn bare_has_field(&self, ty: &Type, name: &str) -> bool {
    let Some((source, imported)) = self.bare_import_for(ty) else {
      return false;
    };
    let Some(decl) =
      crate::pkg_interface::bare_pkg_type_decl(self.db, self.package, &source, &imported)
    else {
      return false;
    };
    match &decl {
      crate::pkg_interface::BarePkgTypeDecl::Struct { fields, .. } => fields
        .iter()
        .any(|(field, _)| field.as_deref() == Some(name)),
      crate::pkg_interface::BarePkgTypeDecl::Enum { variants, .. } => variants
        .iter()
        .flat_map(|(_, fields)| fields.iter())
        .any(|(field, _)| field.as_deref() == Some(name)),
    }
  }

  /// Applies a dot call to a method when the receiver's nominal type
  /// declares one. `None` when the receiver is no user nominal type
  /// (records, `Extern`, collections and core types keep their
  /// existing member-call paths) or when a field of that name exists
  /// (the field keeps the call — see `member_result`). A nominal
  /// receiver with neither is `togi/no-method`.
  #[allow(
    clippy::too_many_arguments,
    reason = "a call-site bundle mirroring apply_intrinsic"
  )]
  pub(super) fn apply_method_member(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    object: ExprId,
    name: &str,
    object_ty: &Type,
    arg_refs: &[ArgRef],
    type_args: &[HirTypeId],
  ) -> Option<Type> {
    let pruned = self.resolve(object_ty);
    let (methods, type_name) = if let Some(origin) = self.nominal_origin(&pruned) {
      (
        visible_methods_of_decl(self.db, self.package, origin, self.file),
        decl_key_of(self.db, origin).name,
      )
    } else {
      let methods = self.bare_methods_of(&pruned)?;
      let type_name = match pruned.data() {
        TypeData::Nominal { decl, .. } => decl.name.clone(),
        _ => String::new(),
      };
      (methods, type_name)
    };
    let Some(method) = methods.iter().find(|m| m.signature.name == name) else {
      if self.has_nominal_field(&pruned, name) || self.bare_has_field(&pruned, name) {
        return None;
      }
      self.no_method(callee, &type_name, name, &methods);
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Some(Type::extern_());
    };
    let method = method.clone();
    let Some(given) = self.method_given(call_id, &method.signature, type_args) else {
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Some(Type::extern_());
    };
    let fn_ty = self.instantiate_method(&method, Some(object_ty), Some(&given));
    let instantiated = self.instantiated_generics.clone();
    let TypeData::Function {
      params,
      ret,
      effects: row,
    } = fn_ty.data().clone()
    else {
      return Some(Type::extern_());
    };
    let explicit: &[Type] = if method.signature.has_self && !params.is_empty() {
      &params[1 ..]
    } else {
      &params
    };
    self.record_method(call_id, callee, &method, Some(object), explicit.len());
    let dropped = Type::function_with_effects(explicit.to_vec(), (*ret).clone(), row.clone());
    self.expr_types.insert(callee, dropped);
    let has_spread = arg_refs.iter().any(|arg| arg.spread);
    if !has_spread && explicit.len() != arg_refs.len() {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected {} arguments, found {}",
          explicit.len(),
          arg_refs.len()
        ),
        IssueAt::Expr(call_id),
      ));
    }
    let context = ArgContext::from_signature(&method.signature, format!("{type_name}::{name}"));
    for (index, arg) in arg_refs.iter().enumerate() {
      if arg.spread {
        let _ = self.infer(arg.expr, None);
      } else if let Some(expected) = explicit.get(index) {
        let expected = expected.clone();
        let before = self.issues.len();
        self.infer(arg.expr, Some(&expected));
        if let Some(param) = context.params.get(index) {
          for issue in &mut self.issues[before ..] {
            if issue.at == IssueAt::Expr(arg.expr)
              && issue.code == TYPE_MISMATCH_CODE
              && issue.message.starts_with("expected ")
            {
              issue.message = format!(
                "{} (parameter `{param}` of `{}`)",
                issue.message, context.callee
              );
            }
          }
        }
      } else {
        let _ = self.infer(arg.expr, None);
      }
    }
    let callee_name = format!("{type_name}::{name}");
    self.check_call_bounds(call_id, &method.signature, &callee_name, &instantiated);
    self.trace_method_call(call_id, &method, &row, explicit, arg_refs);
    self.add_row(&row, call_id);
    self.call_rows.insert(call_id, row);
    Some((*ret).clone())
  }
}
