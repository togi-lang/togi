use togi_hir::{CallArg, Expr, ExprId, JsxTag};
use togi_types::Type;

use super::{
  Interaction,
  InteractionKind,
  ModuleChecker,
  await_::name_extern_init,
  packages::{is_checkable, is_concrete},
};

impl ModuleChecker<'_> {
  /// Records a boundary interaction when `value` is extern-typed
  /// and `ty` can be checked (never for `Unknown`/`Extern` targets,
  /// which accept anything).
  pub(super) fn maybe_boundary(
    &self,
    index: usize,
    value: ExprId,
    ty: Type,
    found: &mut Vec<Interaction>,
  ) {
    if is_checkable(&ty) && self.extern_tainted(index, value) {
      found.push(Interaction {
        ctx: index,
        kind: InteractionKind::Boundary {
          value,
          ty,
          compound: false,
        },
      });
    }
  }

  /// The boundary check for a `let pattern: T = init` (or the
  /// binding's inferred type when unannotated, which is concrete
  /// only when inference actually determined one).
  pub(super) fn let_boundary(
    &self,
    index: usize,
    pattern: togi_hir::PatternId,
    init: ExprId,
    found: &mut Vec<Interaction>,
  ) {
    let ctx = &self.contexts[index];
    // Only a simple `let name[: T] = …` binding: for a destructuring
    // pattern the binding type is a field type, not the subject's.
    match ctx.body.patterns.get(pattern.index()) {
      Some(togi_hir::Pattern::Bind { .. } | togi_hir::Pattern::Identifier { .. }) => {},
      _ => return,
    }
    if let Some(binding) = ctx
      .types
      .bindings
      .iter()
      .find(|binding| binding.pattern == pattern)
    {
      let ty = binding.ty.clone();
      self.maybe_boundary(index, init, ty, found);
    }
  }

  /// The boundary check for a function `return`/tail expression
  /// against the body's declared return type.
  pub(super) fn return_boundary(&self, index: usize, expr: ExprId, found: &mut Vec<Interaction>) {
    if let Some(ret) = self.contexts[index].types.return_type.clone() {
      self.maybe_boundary(index, expr, ret, found);
    }
  }

  /// Boundary checks for positional arguments of a call to a togi
  /// function (same-module or `.tg`-imported) whose parameter has a
  /// concrete annotated type.
  pub(super) fn param_boundaries(
    &self,
    index: usize,
    callee: ExprId,
    args: &[CallArg],
    found: &mut Vec<Interaction>,
  ) {
    let ctx = &self.contexts[index];
    if ctx.resolved.contains_key(&callee) {
      return;
    }
    let name = match ctx.body.exprs.get(callee.index()) {
      Some(Expr::Name(name)) => name.as_str(),
      Some(Expr::Path(segments)) if segments.len() == 1 => segments[0].as_str(),
      _ => return,
    };
    if ctx.declared_names.contains(name) || self.imported_locals.contains(name) {
      return;
    }
    let Some(params) = self.fn_params.get(name) else {
      return;
    };
    let mut position = 0_usize;
    for arg in args {
      match arg {
        CallArg::Positional(value) => {
          if let Some((_, Some(ty))) = params.get(position) {
            self.maybe_boundary(index, *value, ty.clone(), found);
          }
          position += 1;
        },
        CallArg::Named { key, value } => {
          if let Some((_, Some(ty))) = params.iter().find(|(name, _)| name == key) {
            self.maybe_boundary(index, *value, ty.clone(), found);
          }
        },
        CallArg::Spread(_) => {},
      }
    }
  }

  /// The subject type of a `let` pattern (its annotation when
  /// written, else the inferred type): the expected type threaded
  /// into the initializer walk so composite literals decompose
  /// against it (audit #51).
  pub(super) fn pattern_subject_ty(
    &self,
    index: usize,
    pattern: togi_hir::PatternId,
  ) -> Option<Type> {
    self.contexts[index]
      .types
      .pattern_types
      .iter()
      .find(|(pat, _)| *pat == pattern)
      .map(|(_, ty)| ty.clone())
  }

  /// The type of the most recent binding named `name` in this
  /// context (assignment targets resolve through it).
  pub(super) fn binding_ty_by_name(&self, index: usize, name: &str) -> Option<Type> {
    self.contexts[index]
      .types
      .bindings
      .iter()
      .rev()
      .find(|binding| binding.name == name)
      .map(|binding| binding.ty.clone())
  }

  /// The expected type of an assignment to `target`: a name's
  /// binding type, an index's element type, a member's field type.
  pub(super) fn assign_target_ty(&self, index: usize, target: ExprId) -> Option<Type> {
    let ctx = &self.contexts[index];
    match ctx.body.exprs.get(target.index())?.clone() {
      Expr::Name(name) => self.binding_ty_by_name(index, &name),
      Expr::Path(segments) if segments.len() == 1 => self.binding_ty_by_name(index, &segments[0]),
      Expr::Index { object, .. } => elem_ty_of(ctx.expr_type(object).as_ref()?),
      Expr::Member { object, name } => {
        let object_ty = ctx.expr_type(object)?;
        self.field_ty(index, &object_ty, &name)
      },
      _ => None,
    }
  }

  /// The field type `name` of `ty` (record field, or a struct
  /// field of a nominal type in this package; generic parameters
  /// in the field type are left unresolved rather than guessed).
  pub(super) fn field_ty(&self, index: usize, ty: &Type, name: &str) -> Option<Type> {
    let _ = index;
    match ty.data() {
      togi_types::TypeData::Record { fields, .. } => fields
        .iter()
        .find(|(field_name, _)| field_name == name)
        .map(|(_, field_ty)| field_ty.clone()),
      togi_types::TypeData::Nominal { decl, .. } => {
        let file = togi_db::package_file(self.db, self.package, decl.module.clone())?;
        let tree = togi_hir::module_item_tree(self.db, file);
        let item = tree.items.iter().find_map(|item| match item {
          togi_hir::Item::Struct(struct_item) if struct_item.name == decl.name =>
            Some(struct_item.id),
          _ => None,
        })?;
        let fields = togi_types::struct_fields(self.db, self.package, file, item);
        fields
          .fields
          .iter()
          .find(|field| field.name.as_deref() == Some(name))
          .map(|field| field.ty.clone())
          .filter(|field_ty| !mentions_param(field_ty))
      },
      _ => None,
    }
  }

  /// Element-boundary checks for a composite literal at `id`
  /// (array/tuple elements, record/struct fields) against the
  /// effective expected type: the threaded annotation when
  /// concrete, else the literal's own concrete composite type
  /// (a struct literal's nominal type carries its field types).
  pub(super) fn literal_boundaries(
    &self,
    index: usize,
    id: ExprId,
    expected: Option<Type>,
    found: &mut Vec<Interaction>,
  ) {
    let ctx = &self.contexts[index];
    let Some(expr) = ctx.body.exprs.get(id.index()).cloned() else {
      return;
    };
    let eff = expected
      .filter(is_concrete)
      .or_else(|| ctx.expr_type(id).filter(is_concrete));
    let Some(eff) = eff else { return };
    match &expr {
      Expr::Array(elems) | Expr::Tuple(elems) => {
        use togi_types::TypeData;
        let elem_tys: Vec<Option<Type>> = match eff.data() {
          TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
            elems.iter().map(|_| Some((**elem).clone())).collect(),
          TypeData::Tuple(type_elems) => elems
            .iter()
            .enumerate()
            .map(|(position, _)| type_elems.get(position).cloned())
            .collect(),
          _ => Vec::new(),
        };
        for (elem, elem_ty) in elems.iter().zip(elem_tys) {
          if let Some(elem_ty) = elem_ty {
            self.maybe_boundary(index, *elem, elem_ty.clone(), found);
            // Decompose nested composite literals against their
            // expected type too: an array element typed as a tuple
            // (a `Map::new` entry `(K, V)`) whose items include an
            // extern value must boundary-check each item against
            // its expected part type, exactly as the array itself
            // decomposes against its element type.
            self.literal_boundaries(index, *elem, Some(elem_ty), found);
          }
        }
      },
      Expr::Record { fields } =>
        for field in fields {
          let key = match field {
            togi_hir::RecordField::Field { key, .. } => key.clone(),
            togi_hir::RecordField::Spread(_) => continue,
          };
          if let Some(field_ty) = self.field_ty(index, &eff, &key) {
            self.maybe_boundary(index, field.value(), field_ty, found);
          }
        },
      _ => {},
    }
  }

  /// Payload boundaries for an `Option`/`Result` constructor call
  /// (`Some(extern)`, `Ok(extern)`): the payload type comes from
  /// the call's own inferred type, so an annotated or returned
  /// constructor is checked elementwise (audit #51).
  pub(super) fn ctor_boundaries(
    &self,
    index: usize,
    call_id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    expected: Option<&Type>,
    found: &mut Vec<Interaction>,
  ) {
    let ctx = &self.contexts[index];
    let Some(togi_hir::ResolvedExpr::Constructor(target)) = ctx.resolved.get(&callee).cloned()
    else {
      return;
    };
    let ty = ctx.expr_type(call_id);
    // Struct constructor: one boundary per field argument against
    // the nominal type's field types (named or positional).
    if let Some(nominal) = ty
      .clone()
      .filter(|ty| matches!(ty.data(), togi_types::TypeData::Nominal { .. }))
      && target.enum_name.is_empty()
      && target.name != "Some"
      && target.name != "Ok"
    {
      let mut position = 0_usize;
      for arg in args {
        let (value, field_name) = match arg {
          CallArg::Positional(value) => {
            let field_name = target.fields.get(position).cloned().flatten();
            position += 1;
            (*value, field_name)
          },
          CallArg::Named { key, value } => (*value, Some(key.clone())),
          CallArg::Spread(_) => continue,
        };
        if let Some(field_name) = field_name
          && let Some(field_ty) = self.field_ty(index, &nominal, &field_name)
        {
          self.maybe_boundary(index, value, field_ty, found);
        }
      }
      return;
    }
    // `Some(payload)` / `Ok(payload)`: the payload type comes from
    // the threaded expected type first (the annotation the
    // constructor was inferred against), else the call's type.
    let payload = expected
      .and_then(Type::option_inner)
      .or_else(|| expected.and_then(Type::result_args).map(|(ok, _)| ok))
      .or_else(|| ty.as_ref().and_then(Type::option_inner))
      .or_else(|| ty.as_ref().and_then(Type::result_args).map(|(ok, _)| ok));
    let Some(payload) = payload else { return };
    for arg in args {
      let CallArg::Positional(value) = arg else {
        continue;
      };
      self.maybe_boundary(index, *value, payload, found);
      return;
    }
  }

  /// The first parameter type of the pipe target `right` when it
  /// is a bare togi function name (audit #51: `extern |> fn`).
  pub(super) fn pipe_first_param_ty(&self, index: usize, right: ExprId) -> Option<Type> {
    let ctx = &self.contexts[index];
    let name = match ctx.body.exprs.get(right.index()) {
      Some(Expr::Name(name)) => name.as_str(),
      Some(Expr::Path(segments)) if segments.len() == 1 => segments[0].as_str(),
      Some(Expr::Call { callee, .. }) => match ctx.body.exprs.get(callee.index()) {
        Some(Expr::Name(name)) => name.as_str(),
        Some(Expr::Path(segments)) if segments.len() == 1 => segments[0].as_str(),
        _ => return None,
      },
      _ => return None,
    };
    self
      .fn_params
      .get(name)
      .and_then(|params| params.first())
      .and_then(|(_, ty)| ty.clone())
  }

  /// Whether `object` is a nullable extern value: its togi type
  /// is `Extern` (possibly under one `.await`, via `externish`),
  /// or it is a plain name bound to an extern initializer whose
  /// use-site type inference may have rewritten. The one shared
  /// nullable-extern predicate for the shadow checker: the wider
  /// `externish || name_extern_init` semantics (not strict
  /// `is_extern`) are preserved at every former copy site.
  pub(super) fn is_nullable_extern(&self, index: usize, object: ExprId, use_id: ExprId) -> bool {
    self.externish(index, object) || name_extern_init(self, index, object, use_id)
  }

  /// Whether expr `id` is a member/index rooted at an `Extern` value.
  pub(super) fn is_extern_member_or_index(&self, index: usize, id: ExprId) -> bool {
    let ctx = &self.contexts[index];
    match ctx.body.exprs.get(id.index()) {
      Some(Expr::Member { object, .. } | Expr::Index { object, .. }) =>
        ctx.expr_type(*object).is_some_and(|ty| ty.is_extern()),
      _ => false,
    }
  }

  /// Whether `id` is a closure under transparent wrappers
  /// (`.await`/`.try`/`?`/`...`/`unsafe`), i.e. a callback argument.
  pub(super) fn is_wrapped_closure(&self, index: usize, mut id: ExprId) -> bool {
    let ctx = &self.contexts[index];
    for _ in 0 .. 8 {
      match ctx.body.exprs.get(id.index()) {
        Some(Expr::Closure { .. }) => return true,
        Some(
          Expr::Await(inner)
          | Expr::Try(inner)
          | Expr::Propagate(inner)
          | Expr::Spread(inner)
          | Expr::Unsafe(inner),
        ) => id = *inner,
        _ => return false,
      }
    }
    false
  }

  /// Whether the JSX element `id` must be shadow-checked: every
  /// intrinsic element, and a component whose tag expression has an
  /// extern type (or is rooted at an imported/extern-bound name).
  /// Local togi components return `false` (props already checked).
  pub(super) fn is_shadow_jsx(&self, index: usize, id: ExprId, tag: &JsxTag) -> bool {
    match tag {
      JsxTag::Intrinsic(name) => !name.is_empty(),
      JsxTag::Component(tag_expr) => self.is_extern_tag(index, *tag_expr, id),
      JsxTag::Fragment => false,
    }
  }

  fn is_extern_tag(&self, index: usize, tag_expr: ExprId, use_id: ExprId) -> bool {
    let ctx = &self.contexts[index];
    if ctx.resolved.contains_key(&tag_expr) {
      return false;
    }
    if ctx.expr_type(tag_expr).is_some_and(|ty| ty.is_extern()) {
      return true;
    }
    let mut root = tag_expr;
    while let Some(Expr::Member { object, .. } | Expr::Index { object, .. }) =
      ctx.body.exprs.get(root.index())
    {
      root = *object;
    }
    if ctx.expr_type(root).is_some_and(|ty| ty.is_extern()) {
      return true;
    }
    let name = match ctx.body.exprs.get(root.index()) {
      Some(Expr::Name(name)) => Some(name.as_str()),
      Some(Expr::Path(segments)) if segments.len() == 1 => Some(segments[0].as_str()),
      _ => None,
    };
    name.is_some_and(|name| {
      self.imported_locals.contains(name) || name_extern_init(self, index, root, use_id)
    })
  }

  /// Whether `id` is an extern interaction root: a call/`new` on an
  /// `Extern` callee, or a member/index on an `Extern` object (the
  /// outermost such expression; pipes into an extern call count).
  pub(super) fn is_interaction_root(&self, index: usize, id: ExprId) -> bool {
    let ctx = &self.contexts[index];
    // A recorded `unwrapOr` intrinsic on a nullable extern
    // receiver is still an extern interaction: its receiver's
    // shadow type (`string | null`, `string | undefined`) has no
    // `unwrapOr` method, so the call must be emitted whole for
    // the `??` spelling (which also type-checks the default)
    // instead of the bare callee member becoming a detached
    // interaction. The receiver is nullable-extern when it is
    // `Extern`-typed or a plain name bound to an extern
    // initializer — the annotated form (`let mode:
    // Option<String> = process.env[…]`) stamps the binding
    // `Option<String>` while the initializer stays `Extern`. A
    // genuine `Option` receiver (`Some(…)`, a parameter) is
    // neither, and keeps the intrinsic exclusion.
    let nullable_extern_unwrap_or = matches!(
      ctx.body.exprs.get(id.index()).cloned(),
      Some(Expr::Call { callee, args, .. })
        if args.len() == 1
          && !ctx.resolved.contains_key(&callee)
          && matches!(
            ctx.body.exprs.get(callee.index()).cloned(),
            Some(Expr::Member { object, name })
              if togi_types::IntrinsicCallKind::from_method(&name)
                == Some(togi_types::IntrinsicCallKind::UnwrapOr)
                && self.is_nullable_extern(index, object, id)
          )
    );
    if ctx.resolved.contains_key(&id)
      || ctx.types.method_calls.iter().any(|(call, _)| *call == id)
      || (!nullable_extern_unwrap_or
        && ctx
          .types
          .intrinsic_calls
          .iter()
          .any(|(call, _)| *call == id))
    {
      return false;
    }
    let Some(expr) = ctx.body.exprs.get(id.index()) else {
      return false;
    };
    match expr {
      Expr::Call { callee, .. } | Expr::New { callee, .. } =>
        ctx.expr_type(*callee).is_some_and(|ty| ty.is_extern())
          || name_extern_init(self, index, *callee, id),
      Expr::Template { tag: Some(tag), .. } =>
        ctx.expr_type(*tag).is_some_and(|ty| ty.is_extern())
          || name_extern_init(self, index, *tag, id),
      Expr::Member { object, .. } | Expr::Index { object, .. } =>
        ctx.expr_type(*object).is_some_and(|ty| ty.is_extern())
          || name_extern_init(self, index, *object, id),
      Expr::Pipe { right, .. } => match ctx.body.exprs.get(right.index()) {
        Some(Expr::Call { callee, .. }) => ctx.expr_type(*callee).is_some_and(|ty| ty.is_extern()),
        _ => false,
      },
      _ => false,
    }
  }
}

/// The element type of a collection type (array/set/promise
/// element, map value, `JsArray` element), for index assignment
/// and index-expression expectations.
fn elem_ty_of(ty: &Type) -> Option<Type> {
  use togi_types::TypeData;
  match ty.data() {
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => Some((**elem).clone()),
    TypeData::Map(_, value) => Some((**value).clone()),
    TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "JsArray" =>
      args.first().cloned(),
    _ => None,
  }
}

/// Whether `ty` mentions a generic parameter anywhere.
fn mentions_param(ty: &Type) -> bool {
  use togi_types::TypeData;
  match ty.data() {
    TypeData::Param { .. } => true,
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => mentions_param(elem),
    TypeData::Map(key, value) => mentions_param(key) || mentions_param(value),
    TypeData::Tuple(elems) | TypeData::Union(elems) => elems.iter().any(mentions_param),
    TypeData::Nominal { args, .. } => args.iter().any(mentions_param),
    TypeData::Record { fields, .. } => fields.iter().any(|(_, ty)| mentions_param(ty)),
    TypeData::Function { params, ret, .. } =>
      params.iter().any(mentions_param) || mentions_param(ret),
    _ => false,
  }
}

impl ModuleChecker<'_> {
  /// Audit #54: a detached boundary whose probe type is
  /// top-level `unknown` had no inference site for its generics
  /// (a return-only type parameter inferred from the annotation
  /// itself, or an `any`/`unknown` value), so the contextual
  /// shadow assignment proved nothing. Diagnose it here at the
  /// boundary value. Structured probe types keep the contextual
  /// verdict (callback inference sites still propagate).
  pub(super) fn boundary_probe_diagnostics(
    &self,
    probe_types: &[(String, crate::shadow::ProjectedType)],
  ) -> Vec<togi_db::Diagnostic> {
    let mut out = Vec::new();
    let mut seen: Vec<(u32, u32, String)> = Vec::new();
    for (index, interaction) in self.interactions.iter().enumerate() {
      let InteractionKind::Boundary {
        value,
        ty,
        compound: false,
      } = &interaction.kind
      else {
        continue;
      };
      let probe_name = format!("__togi_bprobe_{index}");
      let Some((_, crate::shadow::ProjectedType::Unknown)) =
        probe_types.iter().find(|(name, _)| name == &probe_name)
      else {
        continue;
      };
      let range = self.contexts[interaction.ctx].range(*value);
      let ty_text = self.ts_type(ty, &[], false);
      let key = (
        u32::from(range.start()),
        u32::from(range.end()),
        ty_text.clone(),
      );
      if seen.contains(&key) {
        continue;
      }
      seen.push(key);
      out.push(togi_db::Diagnostic::new(
        super::EXTERN_TYPE_ERROR_CODE,
        format!(
          "TS2322: Type 'unknown' is not assignable to type '{ty_text}' (value has no inferred type; a return-only generic or any/unknown cannot cross this boundary)"
        ),
        self.contexts[interaction.ctx].range(*value),
      ));
    }
    out
  }
}
