use togi_hir::{Body, ExprId};

fn statement_references(body: &Body, stmt: &togi_hir::Statement, target: &str) -> bool {
  match stmt {
    togi_hir::Statement::Let {
      init, else_block, ..
    } =>
      hir_references(body, *init, target)
        || else_block.is_some_and(|block| hir_references(body, block, target)),
    togi_hir::Statement::Assign {
      target: t, value, ..
    } => hir_references(body, *t, target) || hir_references(body, *value, target),
    togi_hir::Statement::Expr(id) | togi_hir::Statement::Return(Some(id)) =>
      hir_references(body, *id, target),
    togi_hir::Statement::LocalFn { definition, .. } => hir_references(body, *definition, target),
    togi_hir::Statement::For {
      iterable,
      body: loop_body,
      ..
    } => {
      let iterable = match iterable {
        togi_hir::ForIterable::Expr(id) => hir_references(body, *id, target),
        togi_hir::ForIterable::Range { start, end, .. } =>
          hir_references(body, *start, target) || hir_references(body, *end, target),
      };
      iterable || hir_references(body, *loop_body, target)
    },
    togi_hir::Statement::While {
      condition,
      body: loop_body,
    } => {
      let condition_ok = match condition {
        togi_hir::IfCondition::Expr(id) => hir_references(body, *id, target),
        togi_hir::IfCondition::Let { value, .. } => hir_references(body, *value, target),
      };
      condition_ok || hir_references(body, *loop_body, target)
    },
    togi_hir::Statement::Return(None)
    | togi_hir::Statement::Break
    | togi_hir::Statement::Continue
    | togi_hir::Statement::Unsupported { .. } => false,
  }
}

/// Whether the HIR expression rooted at `id` references `target`.
///
/// The syntactic spec-slop test; works even when the clause is
/// outside the pure fragment and cannot lower.
#[must_use]
pub fn hir_references(body: &Body, id: ExprId, target: &str) -> bool {
  match body.expr(id) {
    togi_hir::Expr::Name(name) => name == target,
    togi_hir::Expr::Path(segments) => segments.iter().any(|segment| segment == target),
    togi_hir::Expr::ImportMeta
    | togi_hir::Expr::StringLiteral(_)
    | togi_hir::Expr::NumberLiteral(_)
    | togi_hir::Expr::BooleanLiteral(_)
    | togi_hir::Expr::Break
    | togi_hir::Expr::Continue
    | togi_hir::Expr::Unsupported { .. }
    | togi_hir::Expr::Return(None) => false,
    togi_hir::Expr::Binary { left, right, .. } | togi_hir::Expr::Pipe { left, right } =>
      hir_references(body, *left, target) || hir_references(body, *right, target),
    togi_hir::Expr::Unary { arg, .. } => hir_references(body, *arg, target),
    togi_hir::Expr::Array(items) | togi_hir::Expr::Tuple(items) =>
      items.iter().any(|item| hir_references(body, *item, target)),
    togi_hir::Expr::Record { fields } => fields
      .iter()
      .any(|field| hir_references(body, field.value(), target)),
    togi_hir::Expr::Template { exprs, tag, .. } =>
      tag.iter().any(|tag| hir_references(body, *tag, target))
        || exprs.iter().any(|expr| hir_references(body, *expr, target)),
    togi_hir::Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let condition_ok = match condition {
        togi_hir::IfCondition::Expr(condition_id) => hir_references(body, *condition_id, target),
        togi_hir::IfCondition::Let { value, .. } => hir_references(body, *value, target),
      };
      condition_ok
        || hir_references(body, *then_branch, target)
        || else_branch.is_some_and(|branch| hir_references(body, branch, target))
    },
    togi_hir::Expr::Range { start, end, .. } =>
      hir_references(body, *start, target) || hir_references(body, *end, target),
    togi_hir::Expr::Spread(id)
    | togi_hir::Expr::Unsafe(id)
    | togi_hir::Expr::Propagate(id)
    | togi_hir::Expr::Try(id)
    | togi_hir::Expr::Await(id) => hir_references(body, *id, target),
    togi_hir::Expr::New { callee, args } =>
      hir_references(body, *callee, target)
        || args.iter().any(|arg| hir_references(body, *arg, target)),
    togi_hir::Expr::Index { object, index } =>
      hir_references(body, *object, target) || hir_references(body, *index, target),
    togi_hir::Expr::Match { subject, arms } =>
      hir_references(body, *subject, target)
        || arms.iter().any(|arm| {
          arm
            .guard
            .is_some_and(|guard| hir_references(body, guard, target))
            || hir_references(body, arm.body, target)
        }),
    togi_hir::Expr::Return(Some(value)) => hir_references(body, *value, target),
    togi_hir::Expr::Member { object, .. } => hir_references(body, *object, target),
    togi_hir::Expr::Call { callee, args, .. } =>
      hir_references(body, *callee, target)
        || args.iter().any(|arg| match arg {
          togi_hir::CallArg::Positional(arg_id) | togi_hir::CallArg::Spread(arg_id) =>
            hir_references(body, *arg_id, target),
          togi_hir::CallArg::Named { value, .. } => hir_references(body, *value, target),
        }),
    togi_hir::Expr::Closure {
      body: closure_body, ..
    } => hir_references(body, *closure_body, target),
    togi_hir::Expr::Handle { expr, clauses } =>
      hir_references(body, *expr, target)
        || clauses.iter().any(|clause| {
          let clause_body = match clause {
            togi_hir::HandlerClause::Operation { body, .. }
            | togi_hir::HandlerClause::Return { body, .. } => body,
          };
          hir_references(body, *clause_body, target)
        }),
    togi_hir::Expr::Jsx {
      tag,
      attributes,
      children,
    } => {
      let tag_ok = match tag {
        togi_hir::JsxTag::Component(component) => hir_references(body, *component, target),
        togi_hir::JsxTag::Intrinsic(_) | togi_hir::JsxTag::Fragment => false,
      };
      tag_ok
        || attributes.iter().any(|attribute| match attribute {
          togi_hir::JsxAttribute::Field { value, .. } | togi_hir::JsxAttribute::Spread(value) =>
            hir_references(body, *value, target),
        })
        || children
          .iter()
          .any(|child| hir_references(body, *child, target))
    },
    togi_hir::Expr::Block { statements, tail } =>
      statements
        .iter()
        .any(|stmt| statement_references(body, stmt, target))
        || tail.is_some_and(|tail_id| hir_references(body, tail_id, target)),
  }
}
