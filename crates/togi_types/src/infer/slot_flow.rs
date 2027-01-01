//! Slot propagation after solving (ADR-0007): a function value
//! nested in a composite expression — an `if`/`match` branch, a
//! block tail, a record field, an array/tuple element, or a
//! function's return value — flows into the composite's slot.
//! Bidirectional inference only recorded an expected type for a
//! child an outer context typed (a parameter, an annotation), so a
//! branch of an unannotated `let f = if … { ctl } else { pure }`
//! recorded none and codegen never adapted the pure branch to the
//! joined convention. This pass fills the missing expected types
//! from the composite's own pruned type (or the slot propagated
//! into it, recursively), so every nested function value records
//! the slot it flows into.

use super::{
  Checker,
  ConstructorKind,
  Expr,
  ExprId,
  ForIterable,
  HandlerClause,
  IfCondition,
  RecordField,
  ResolvedExpr,
  Statement,
  Type,
  TypeData,
  decl_key_of,
};

const MAX_DEPTH: usize = 512;

impl Checker<'_> {
  /// Fills `expected_types` for expressions inference checked
  /// without one, propagating each composite's slot to the
  /// function values nested in it. Runs after solving, before
  /// the value conventions are computed from `expected_types`.
  pub(super) fn propagate_expr_slots(&mut self) {
    let ret = self.signature.return_type.clone();
    for statement in self.body.statements.clone() {
      self.slot_statement(&statement, ret.as_ref(), 0);
    }
    if let Some(tail) = self.body.tail {
      self.slot_expr(tail, ret.as_ref(), ret.as_ref(), 0);
    }
  }

  fn slot_statement(&mut self, statement: &Statement, ret: Option<&Type>, depth: usize) {
    if depth > MAX_DEPTH {
      return;
    }
    match statement {
      Statement::Let {
        init, else_block, ..
      } => {
        self.slot_expr(*init, None, ret, depth + 1);
        if let Some(else_block) = else_block {
          self.slot_expr(*else_block, None, ret, depth + 1);
        }
      },
      Statement::Assign { target, value, .. } => {
        self.slot_expr(*target, None, ret, depth + 1);
        let inherited = self.pruned_type_of(*target);
        self.slot_expr(*value, inherited.as_ref(), ret, depth + 1);
      },
      Statement::Expr(id) => self.slot_expr(*id, None, ret, depth + 1),
      Statement::Return(id) =>
        if let Some(id) = id {
          self.slot_expr(*id, ret, ret, depth + 1);
        },
      Statement::LocalFn { definition, .. } => {
        self.slot_expr(*definition, None, ret, depth + 1);
      },
      Statement::For { iterable, body, .. } => {
        match iterable {
          ForIterable::Expr(id) => self.slot_expr(*id, None, ret, depth + 1),
          ForIterable::Range { start, end, .. } => {
            self.slot_expr(*start, None, ret, depth + 1);
            self.slot_expr(*end, None, ret, depth + 1);
          },
        }
        self.slot_expr(*body, None, ret, depth + 1);
      },
      Statement::While { condition, body } => {
        match condition {
          IfCondition::Expr(id) => self.slot_expr(*id, None, ret, depth + 1),
          IfCondition::Let { value, .. } => self.slot_expr(*value, None, ret, depth + 1),
        }
        self.slot_expr(*body, None, ret, depth + 1);
      },
      Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
    }
  }

  /// The pruned type inference settled on for `id`, if recorded.
  fn pruned_type_of(&self, id: ExprId) -> Option<Type> {
    self.expr_types.get(&id).map(|ty| self.prune(ty))
  }

  /// The parameter types (with names where the callee form carries
  /// them) a call to `callee` passes its arguments into, after
  /// solving. `slot` is the call expression's own slot (its
  /// effective expected type), used when the callee records no
  /// function type — constructor calls, whose parameters are read
  /// off the result type the call flows into (falling back to the
  /// type the call settled on).
  fn call_param_slots(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    slot: Option<&Type>,
  ) -> Vec<(Option<String>, Type)> {
    if let Some(ty) = self.pruned_type_of(callee)
      && let TypeData::Function { params, .. } = ty.data()
    {
      return params.iter().map(|param| (None, param.clone())).collect();
    }
    let Some(ResolvedExpr::Constructor(target)) = self.resolved_exprs.get(&callee).cloned() else {
      return Vec::new();
    };
    let result = slot.cloned().or_else(|| self.pruned_type_of(call_id));
    let Some(result) = result else {
      return Vec::new();
    };
    let one = |ty: Type| vec![(Some("value".to_owned()), ty)];
    match target.kind {
      ConstructorKind::Some => result.option_inner().map_or_else(Vec::new, one),
      ConstructorKind::None => Vec::new(),
      ConstructorKind::Ok => result
        .result_args()
        .map_or_else(Vec::new, |(ok, _)| one(ok)),
      ConstructorKind::Err => result
        .result_args()
        .map_or_else(Vec::new, |(_, err)| one(err)),
      ConstructorKind::Struct | ConstructorKind::Variant => {
        let is_variant = target.kind == ConstructorKind::Variant;
        let segments = self.path_segments(callee);
        let expected_args = |decl: &crate::ty::DeclKey| match result.data() {
          TypeData::Nominal {
            decl: found, args, ..
          } if found == decl => args.clone(),
          _ => Vec::new(),
        };
        let fields = if let Some(origin) = self.constructor_origin(&target, &segments) {
          let decl = decl_key_of(self.db, origin);
          let given = expected_args(&decl);
          let variant_name = is_variant.then_some(target.name.as_str());
          self.constructor_fields(origin, variant_name, &given).0
        } else if let Some((decl, fields, _)) = self.bare_pkg_ctor_fields(&target, &segments, &[]) {
          let given = expected_args(&decl);
          match self.bare_pkg_ctor_fields(&target, &segments, &given) {
            Some((_, fields, _)) => fields,
            None => fields,
          }
        } else {
          Vec::new()
        };
        fields
          .into_iter()
          .map(|field| (field.name, field.ty))
          .collect()
      },
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression form, like the other inference walks"
  )]
  fn slot_expr(&mut self, id: ExprId, inherited: Option<&Type>, ret: Option<&Type>, depth: usize) {
    if depth > MAX_DEPTH {
      return;
    }
    let Some(expr) = self.body.exprs.get(id.index()).cloned() else {
      return;
    };
    // The slot this expression flows into: the expected type
    // inference recorded, else the slot propagated from its
    // composite parent, else — for a composite itself — its own
    // pruned type, which is the join its branches flow into.
    let composite = matches!(
      expr,
      Expr::If { .. }
        | Expr::Match { .. }
        | Expr::Block { .. }
        | Expr::Array(_)
        | Expr::Tuple(_)
        | Expr::Record { .. }
    );
    let effective = self
      .expected_types
      .get(&id)
      .cloned()
      .or_else(|| inherited.cloned())
      .or_else(|| composite.then(|| self.pruned_type_of(id)).flatten());
    if !self.expected_types.contains_key(&id)
      && let Some(effective_ty) = &effective
    {
      self.expected_types.insert(id, effective_ty.clone());
    }
    let eff = effective.as_ref();
    match expr {
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        match condition {
          IfCondition::Expr(cond) => self.slot_expr(cond, None, ret, depth + 1),
          IfCondition::Let { value, .. } => self.slot_expr(value, None, ret, depth + 1),
        }
        self.slot_expr(then_branch, eff, ret, depth + 1);
        if let Some(else_branch) = else_branch {
          self.slot_expr(else_branch, eff, ret, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.slot_expr(subject, None, ret, depth + 1);
        for arm in &arms {
          if let Some(guard) = arm.guard {
            self.slot_expr(guard, None, ret, depth + 1);
          }
          self.slot_expr(arm.body, eff, ret, depth + 1);
        }
      },
      Expr::Block { statements, tail } => {
        for statement in &statements {
          self.slot_statement(statement, ret, depth + 1);
        }
        if let Some(tail) = tail {
          self.slot_expr(tail, eff, ret, depth + 1);
        }
      },
      Expr::Array(elements) => {
        let elem_ty = eff.and_then(|ty| match ty.data() {
          TypeData::Array(elem) => Some((**elem).clone()),
          _ => None,
        });
        for element in &elements {
          // A spread contributes elements the spread's own type
          // decides; leave its slot to inference's record.
          let spread = matches!(self.body.exprs.get(element.index()), Some(Expr::Spread(_)));
          self.slot_expr(
            *element,
            if spread { None } else { elem_ty.as_ref() },
            ret,
            depth + 1,
          );
        }
      },
      Expr::Tuple(elements) => {
        let elem_tys = eff.and_then(|ty| match ty.data() {
          TypeData::Tuple(elems) => Some(elems.clone()),
          _ => None,
        });
        for (index, element) in elements.iter().enumerate() {
          let elem_ty = elem_tys.as_ref().and_then(|elems| elems.get(index));
          self.slot_expr(*element, elem_ty, ret, depth + 1);
        }
      },
      Expr::Record { fields } =>
        for field in &fields {
          let field_inh = match field {
            RecordField::Field { key, .. } => eff.and_then(|ty| match ty.data() {
              TypeData::Record { fields, .. } => fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, ty)| ty.clone()),
              _ => None,
            }),
            RecordField::Spread(_) => None,
          };
          self.slot_expr(field.value(), field_inh.as_ref(), ret, depth + 1);
        },
      Expr::Closure { body, .. } => {
        let body_ret = eff.and_then(|ty| match ty.data() {
          TypeData::Function { ret, .. } => Some((**ret).clone()),
          _ => None,
        });
        self.slot_expr(body, body_ret.as_ref(), body_ret.as_ref(), depth + 1);
      },
      Expr::Return(value) =>
        if let Some(value) = value {
          self.slot_expr(value, ret, ret, depth + 1);
        },
      Expr::Handle { expr, clauses } => {
        self.slot_expr(expr, None, ret, depth + 1);
        for clause in &clauses {
          let clause_body = match clause {
            HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => body,
          };
          self.slot_expr(*clause_body, None, ret, depth + 1);
        }
      },
      Expr::Call { callee, args, .. } => {
        self.slot_expr(callee, None, ret, depth + 1);
        // The callee's parameter types after solving are the
        // arguments' slots: a constructor call (`Some(…)`, a
        // variant, a struct) records no callee type, so its
        // parameters come from the call's own slot/result type;
        // a built-in member (`xs.push`, `Map.set`, …) and a user
        // generic function record an instantiated function type
        // whose parameters carry the join the receiver/result
        // settled on.
        let slots = self.call_param_slots(id, callee, eff);
        let mut positional = 0_usize;
        for arg in &args {
          let (value, slot) = match arg {
            togi_hir::CallArg::Positional(value) => {
              let slot = slots.get(positional).map(|(_, ty)| ty.clone());
              positional += 1;
              (*value, slot)
            },
            togi_hir::CallArg::Named { key, value } => {
              let slot = slots
                .iter()
                .find(|(param, _)| param.as_deref() == Some(key.as_str()))
                .map(|(_, ty)| ty.clone());
              (*value, slot)
            },
            togi_hir::CallArg::Spread(value) => (*value, None),
          };
          self.slot_expr(value, slot.as_ref(), ret, depth + 1);
        }
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.slot_expr(left, None, ret, depth + 1);
        self.slot_expr(right, None, ret, depth + 1);
      },
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg)
      | Expr::Unsafe(arg) => self.slot_expr(arg, None, ret, depth + 1),
      Expr::New { callee, args } => {
        self.slot_expr(callee, None, ret, depth + 1);
        let slots = self.call_param_slots(id, callee, eff);
        for (index, arg) in args.iter().enumerate() {
          let slot = slots.get(index).map(|(_, ty)| ty.clone());
          self.slot_expr(*arg, slot.as_ref(), ret, depth + 1);
        }
      },
      Expr::Index { object, index } => {
        self.slot_expr(object, None, ret, depth + 1);
        self.slot_expr(index, None, ret, depth + 1);
      },
      Expr::Member { object, .. } => self.slot_expr(object, None, ret, depth + 1),
      Expr::Range { start, end, .. } => {
        self.slot_expr(start, None, ret, depth + 1);
        self.slot_expr(end, None, ret, depth + 1);
      },
      Expr::Template { exprs, tag, .. } =>
        for expr in tag.iter().chain(exprs.iter()) {
          self.slot_expr(*expr, None, ret, depth + 1);
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(component) = tag {
          self.slot_expr(component, None, ret, depth + 1);
        }
        for attribute in &attributes {
          self.slot_expr(attribute.value(), None, ret, depth + 1);
        }
        for child in &children {
          self.slot_expr(*child, None, ret, depth + 1);
        }
      },
      Expr::ImportMeta
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => {},
    }
  }
}
