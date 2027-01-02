use std::collections::{BTreeMap, BTreeSet};

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{Argument, Expression, Statement};
use oxc_span::Span;
use togi_db::{Db, SourceFile};
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  CallArg,
  ConstructorTarget,
  Expr,
  ExprId,
  NeverKind,
  ResolvedExpr,
  ResolvedPattern,
};

use crate::emitter::{Emitter, span_of};

impl<'a> Emitter<'a> {
  /// Loads the resolution side tables for one body item (closures in
  /// the same body share them).
  #[allow(
    clippy::too_many_lines,
    reason = "one load per inference side table, in one pass"
  )]
  pub fn set_resolved(&mut self, db: &dyn Db, file: SourceFile, item: togi_hir::ItemId) {
    let resolved = togi_hir::resolve_body(db, self.package, file, item);
    self.expr_resolved = resolved
      .exprs
      .iter()
      .cloned()
      .map(|(id, resolved)| (id.0, resolved))
      .collect();
    self.pattern_resolved = resolved
      .patterns
      .iter()
      .cloned()
      .map(|(id, resolved)| (id.0, resolved))
      .collect();
    let types = togi_types::infer_body(db, self.package, file, item);
    for (id, target) in types.expr_ctors.clone() {
      self
        .expr_resolved
        .insert(id.0, ResolvedExpr::Constructor(target));
    }
    for (id, info) in types.pattern_ctors.clone() {
      self
        .pattern_resolved
        .insert(id.0, ResolvedPattern::Constructor(info));
    }
    self.exhaustive_matches = types
      .exhaustive_matches
      .iter()
      .copied()
      .map(|id| id.0)
      .collect();
    self.propagates = types
      .propagates
      .iter()
      .map(|(id, kind)| (id.0, *kind))
      .collect();
    self.intrinsic_calls = types
      .intrinsic_calls
      .iter()
      .map(|(id, call)| (id.0, call.clone()))
      .collect();
    self.some_payloads = types
      .some_payloads
      .iter()
      .map(|(id, ty)| (id.0, ty.clone()))
      .collect();
    self.decode_calls = types
      .decode_calls
      .iter()
      .map(|(id, ty)| (id.0, ty.clone()))
      .collect();
    self.expr_types = types
      .expr_types
      .iter()
      .map(|(id, ty)| (id.0, ty.clone()))
      .collect();
    self.body_param_types.clone_from(&types.param_types);
    self.pattern_types = types
      .pattern_types
      .iter()
      .map(|(id, ty)| (id.0, ty.clone()))
      .collect();
    self.method_calls = types
      .method_calls
      .iter()
      .map(|(id, call)| (id.0, call.clone()))
      .collect();
    self.method_values = types
      .method_values
      .iter()
      .map(|(id, value)| (id.0, value.clone()))
      .collect();
    self.call_conventions = types
      .call_conventions
      .iter()
      .map(|(id, convention)| (id.0, *convention))
      .collect();
    self.value_conventions = types
      .value_conventions
      .iter()
      .map(|(id, convention)| (id.0, *convention))
      .collect();
    // This body's slice of the module-wide variant plan (ADR-0007).
    let item_index = u32::try_from(item.index()).unwrap_or(u32::MAX);
    self.poly_targets = self
      .plan_targets
      .get(&item_index)
      .cloned()
      .unwrap_or_default();
    self.local_fn_modes = self
      .plan_local_modes
      .get(&item_index)
      .cloned()
      .unwrap_or_default();
    self.alias_init_modes = self
      .plan_alias_inits
      .iter()
      .filter(|((owner, _), _)| *owner == item_index)
      .map(|((_, expr), mode)| (*expr, *mode))
      .collect();
    self.handle_effects = types
      .handle_effects
      .iter()
      .map(|(id, effects)| (id.0, effects.clone()))
      .collect();
    self.ctl_handle_effects = types
      .ctl_handle_effects
      .iter()
      .map(|(id, effects)| (id.0, effects.clone()))
      .collect();
    self.ctl_effect_decls = BTreeSet::new();
    for ty in self.expr_types.values() {
      if let Some(row) = ty.effect_row() {
        for app in &row.effects {
          if togi_types::effect_has_ctl(db, self.package, &app.decl) {
            self.ctl_effect_decls.insert(app.decl.clone());
          }
        }
      }
    }
    for resolved in self.expr_resolved.values() {
      if let ResolvedExpr::Operation(target) = resolved
        && target.ctl
      {
        self.ctl_effect_decls.insert(togi_types::DeclKey::new(
          target.module.clone(),
          target.effect.clone(),
        ));
      }
    }
    self.load_eq_shapes(db);
    self.load_ord_shapes(db);
    self.load_inspect_nominals(db);
    self.compute_bound_specs(db, file, item, types);
    self.load_plain_object_nominals(db);
    // The copy plan (ADR-0006): this body's written shapes unioned
    // with the module-wide union, plus call retentions for the
    // leaving/newness analyses.
    {
      let tree = togi_hir::module_item_tree(db, file);
      let module = std::rc::Rc::clone(self.copies.module.get_or_insert_with(|| {
        std::rc::Rc::new(crate::copies::module_copies(db, self.package, file))
      }));
      let body = togi_hir::function_body(db, file, item);
      let (mut_self_calls, js_receivers) = self.mut_self_and_js_calls(db, body);
      // `.0` on a one-field newtype is a transparent (zero-step)
      // access: the copy plan must not record an element step for it.
      let transparent: BTreeSet<u32> = body
        .exprs
        .iter()
        .enumerate()
        .filter_map(|(index, expr)| match expr {
          Expr::Member { object, name } if self.is_newtype_zero(*object, name) =>
            u32::try_from(index).ok(),
          _ => None,
        })
        .collect();
      let mut plan =
        crate::copies::compute_plan(body, &mut_self_calls, &js_receivers, &transparent);
      plan.results = crate::copies::result_leaves(
        body,
        matches!(item.get(tree), Some(togi_hir::Item::Function(_))),
      );
      plan.item_index = match item.get(tree) {
        Some(togi_hir::Item::TopLevel(_) | togi_hir::Item::ExportDefault(_)) => tree
          .items
          .iter()
          .position(|tree_item| tree_item.id() == item),
        _ => None,
      };
      plan.shapes.clone_from(&module.shapes);
      for (name, shape) in crate::copies::body_shapes(body, &transparent) {
        plan.shapes.entry(name).or_default().union(&shape);
      }
      plan.module = module;
      self.copies.plan = Some(plan);
      self.copies.pattern_subject = None;
      self.compute_call_retentions(db, file, body);
    }
    self.operation_arities = BTreeMap::new();
    let mut arity_cache: BTreeMap<(String, u32, String), Option<usize>> = BTreeMap::new();
    for (index, resolved) in &self.expr_resolved {
      let ResolvedExpr::Operation(target) = resolved else {
        continue;
      };
      let key = (target.module.clone(), target.item, target.operation.clone());
      let arity = arity_cache.entry(key).or_insert_with(|| {
        let origin = togi_db::package_file(db, self.package, target.module.clone())?;
        let decl = togi_types::effect_decl(db, self.package, origin, togi_hir::ItemId(target.item));
        decl
          .operations
          .iter()
          .find(|operation| operation.name == target.operation)
          .map(|operation| operation.params.len())
      });
      if let Some(arity) = arity {
        self.operation_arities.insert(*index, *arity);
      }
    }
  }

  /// The constructor target `id` was classified as, if any.
  pub fn ctor_of_expr(&self, id: ExprId) -> Option<&ConstructorTarget> {
    match self.expr_resolved.get(&id.0) {
      Some(ResolvedExpr::Constructor(target)) => Some(target),
      _ => None,
    }
  }

  /// The `Never` built-in `id` was classified as (`panic`/`unreachable`).
  pub fn never_kind_of(&self, id: ExprId) -> Option<NeverKind> {
    match self.expr_resolved.get(&id.0) {
      Some(ResolvedExpr::Never(kind)) => Some(*kind),
      _ => None,
    }
  }

  /// Whether `id` is a call to `panic`/`unreachable`, or a bare use of one
  /// of those names: in both cases it is emitted as a throw statement.
  pub fn is_never_call(&self, body: &Body, id: ExprId) -> bool {
    match body.exprs.get(id.index()) {
      Some(Expr::Call { callee, .. }) => self.never_kind_of(*callee).is_some(),
      Some(Expr::Name(_)) => self.never_kind_of(id).is_some(),
      _ => false,
    }
  }

  /// Whether `id`'s recorded type is `()` (S5): in a return, assign
  /// or value slot the expression is evaluated for its effects and
  /// discarded, so a trailing non-`()` value the checker allowed it
  /// to drop never leaks as a JavaScript result.
  pub fn expr_is_unit(&self, id: ExprId) -> bool {
    self
      .expr_types
      .get(&id.0)
      .is_some_and(|ty| matches!(ty.data(), togi_types::TypeData::Unit))
  }

  /// Whether `id` must be emitted as a statement and yields no value:
  /// a `return`/`break`/`continue` expression or a `panic`/`unreachable`
  /// call (ADR-0008/0013).
  pub fn is_never_statement_expr(&self, body: &Body, id: ExprId) -> bool {
    matches!(
      body.exprs.get(id.index()),
      Some(Expr::Return(_) | Expr::Break | Expr::Continue)
    ) || self.is_never_call(body, id)
  }

  /// `throw new Error(message)` for `panic`/`unreachable` (ADR-0013): an
  /// inline throw through the statement sink, never a helper (ADR-0014).
  /// With no message argument the built-in's own name is the message, so
  /// `unreachable()` still throws an `Error`.
  pub fn throw_statement(
    &self,
    span: Span,
    kind: NeverKind,
    argument: Option<Expression<'a>>,
  ) -> Statement<'a> {
    let default = match kind {
      NeverKind::Panic => "panic",
      NeverKind::Unreachable => "unreachable",
    };
    let message = argument.unwrap_or_else(|| {
      Expression::new_string_literal(span, self.alloc(default), None, &self.builder)
    });
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(message));
    let error = Expression::new_new_expression(
      span,
      self.ident_expr(span, "Error"),
      None,
      arguments,
      &self.builder,
    );
    Statement::new_throw_statement(span, error, &self.builder)
  }

  /// Emits a `panic`/`unreachable` call (or bare name) at `id` as a throw
  /// statement into `sink`; returns whether `id` was one. The message
  /// argument is lowered first, so any statements it hoists (a flattened
  /// `match` subject, say) land before the throw.
  pub fn emit_throw_for_never(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    id: ExprId,
    sink: &mut Vec<Statement<'a>>,
  ) -> bool {
    let span = span_of(map.expr_range(id));
    match body.expr(id).clone() {
      Expr::Call { callee, args, .. } => {
        let Some(kind) = self.never_kind_of(callee) else {
          return false;
        };
        let argument = args.iter().find_map(|arg| match arg {
          CallArg::Positional(value) => Some(*value),
          _ => None,
        });
        let argument = argument.map(|value| self.lower_expr(body, map, value, sink));
        sink.push(self.throw_statement(span, kind, argument));
        true
      },
      Expr::Name(_) => {
        let Some(kind) = self.never_kind_of(id) else {
          return false;
        };
        sink.push(self.throw_statement(span, kind, None));
        true
      },
      _ => false,
    }
  }
}
