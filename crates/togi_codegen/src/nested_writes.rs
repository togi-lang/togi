//! Copies for bodies with a nested mutating call (`c.items.push(1)`,
//! `ys[0].push(1)`, ADR-0006). Such a call writes below the top level of
//! its root, so a value that shares only a nested array with the root
//! shows the write. In these bodies every value read from an existing one
//! is copied when it is bound, stored, passed or taken out of a pattern,
//! at any depth. Other bodies keep the narrower copies of
//! `collection_clone_kind`.

use oxc_ast::ast::{
  ArrowFunctionBody,
  AssignmentOperator,
  Expression,
  Statement,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_db::{Db, SourceFile};
use togi_hir::{Body, Expr, ExprId, Item, ItemId};
use togi_types::{MUTATING_COLLECTION_METHODS, Type, TypeData};

use crate::{emitter::Emitter, stmt::CollectionClone};

/// Whether `ty` is a togi collection, not a live `JsArray`/`JsMap`.
fn is_collection(ty: &Type) -> bool {
  matches!(
    ty.data(),
    TypeData::Array(_) | TypeData::Map(..) | TypeData::Set(_)
  )
}

/// The payload of `Option<T>` when it is stored as `T | undefined`.
pub fn plain_option_payload(ty: &Type) -> Option<Type> {
  ty.option_inner()
    .filter(|inner| inner.option_inner().is_none())
}

impl<'a> Emitter<'a> {
  /// Whether `item` needs the copies of this module. Top-level
  /// statements share their bindings, so one of them decides for all.
  pub fn item_has_nested_writes(&self, db: &dyn Db, file: SourceFile, item: ItemId) -> bool {
    let tree = togi_hir::module_item_tree(db, file);
    let has = |item: ItemId| {
      let body = togi_hir::function_body(db, file, item);
      let candidates: Vec<ExprId> = body
        .exprs
        .iter()
        .filter_map(|expr| nested_receiver(&body, expr))
        .collect();
      if candidates.is_empty() {
        return false;
      }
      let types = togi_types::infer_body(db, self.package, file, item);
      candidates
        .into_iter()
        .any(|receiver| types.expr_type(receiver).is_some_and(is_collection))
    };
    if matches!(item.get(&tree), Some(Item::TopLevel(_))) {
      tree
        .items
        .iter()
        .filter(|item| matches!(item, Item::TopLevel(_)))
        .any(|item| has(item.id()))
    } else {
      has(item)
    }
  }

  /// The copy a read of `id` needs in a body with a nested write:
  /// every expression but one that builds its value.
  pub fn nested_write_clone_kind(&self, body: &Body, id: ExprId) -> Option<CollectionClone> {
    let builds_value = match body.expr(id) {
      Expr::Array(_)
      | Expr::Tuple(_)
      | Expr::Record { .. }
      | Expr::New { .. }
      | Expr::Closure { .. }
      // `unsafe { Array::fromJsUnchecked(…) }` promises an alias.
      | Expr::Unsafe(_) => true,
      Expr::Call { callee, .. } =>
        self.ctor_of_expr(*callee).is_some()
          || matches!(
            body.expr(*callee),
            Expr::Path(segments)
              if segments.len() == 2
                && (segments[0] == "Map" || segments[0] == "Set")
                && segments[1] == "new"
          ),
      _ => false,
    };
    if builds_value {
      return None;
    }
    self.clone_kind_of_type(self.expr_types.get(&id.0)?)
  }

  /// `value`, copied when the body has a nested write.
  pub fn clone_for_nested_write(
    &self,
    body: &Body,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    if self.nested_writes {
      self.maybe_clone_collection(body, span, id, value)
    } else {
      value
    }
  }

  /// `fill` and `copyWithin` put one element into several slots: gives
  /// each slot its own copy, so a write to one does not show in another.
  pub fn separate_slots(
    &self,
    body: &Body,
    callee: ExprId,
    span: Span,
    call: Expression<'a>,
  ) -> Expression<'a> {
    let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()) else {
      return call;
    };
    if !self.nested_writes || !matches!(name.as_str(), "fill" | "copyWithin") {
      return call;
    }
    let Some(TypeData::Array(elem)) = self.expr_types.get(&object.0).map(Type::data) else {
      return call;
    };
    let Some(kind) = self.clone_kind_of_type(elem) else {
      return call;
    };
    // `call.map((slot, index, all) => all[index] = copy(slot))`
    // The arrow refers to nothing but these parameters.
    let names = ["slot", "index", "all"].map(|part| format!("_togi_{part}"));
    let [slot, index, all] = &names;
    let copy = self.clone_value_typed(span, Some(elem), kind, self.ident_expr(span, slot));
    let place = Expression::new_computed_member_expression(
      span,
      self.ident_expr(span, all),
      self.ident_expr(span, index),
      false,
      &self.builder,
    );
    let assign = Expression::new_assignment_expression(
      span,
      AssignmentOperator::Assign,
      self.assignment_target(span, place),
      copy,
      &self.builder,
    );
    let arrow = Expression::new_arrow_function_expression(
      span,
      false,
      None,
      self.formal_params(&names, &[], span),
      None,
      ArrowFunctionBody::from(assign),
      &self.builder,
    );
    self.call_expr(span, self.member_expr(span, call, "map"), vec![arrow])
  }

  /// The copy at the top of a `for` body: a `mut` variable is the
  /// body's own value, and with a nested write a plain one must not show
  /// a write to the array it came from.
  pub fn loop_variable_copy(
    &self,
    span: Span,
    pattern: togi_hir::PatternId,
    mutable: bool,
    js: &str,
  ) -> Option<Statement<'a>> {
    if !mutable && !self.nested_writes {
      return None;
    }
    let ty = self.pattern_types.get(&pattern.0)?;
    let kind = self.clone_kind_of_type(ty)?;
    Some(self.entry_copy_statement(span, js, Some(ty), kind))
  }

  /// `let` when [`Self::loop_variable_copy`] assigns the variable.
  pub const fn loop_variable_kind(mutable: bool, copies: bool) -> VariableDeclarationKind {
    if mutable || copies {
      VariableDeclarationKind::Let
    } else {
      VariableDeclarationKind::Const
    }
  }
}

/// The receiver of a mutating call on a field or an element.
fn nested_receiver(body: &Body, expr: &Expr) -> Option<ExprId> {
  let Expr::Call { callee, .. } = expr else {
    return None;
  };
  let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()) else {
    return None;
  };
  let nested = matches!(
    body.exprs.get(object.index()),
    Some(Expr::Member { .. } | Expr::Index { .. })
  );
  (nested && MUTATING_COLLECTION_METHODS.contains(&name.as_str())).then_some(*object)
}
