use togi_hir::{CallArg, Expr, ExprId, JsxTag, Statement};

use super::{BodyCtx, ModuleChecker};

/// Whether `id` contains an `.await` without crossing a nested
/// closure boundary (such a closure is emitted `async`).
pub(super) fn expr_contains_await(ctx: &BodyCtx, id: ExprId, depth: usize) -> bool {
  if depth > 256 {
    return false;
  }
  let Some(expr) = ctx.body.exprs.get(id.index()) else {
    return false;
  };
  match expr {
    Expr::Await(_) => true,
    // Nested closures are a boundary: their awaits are their own.
    Expr::Call { callee, args, .. } =>
      expr_contains_await(ctx, *callee, depth + 1)
        || args
          .iter()
          .any(|arg| expr_contains_await(ctx, call_arg_value(arg), depth + 1)),
    Expr::New { callee, args } =>
      expr_contains_await(ctx, *callee, depth + 1)
        || args
          .iter()
          .any(|arg| expr_contains_await(ctx, *arg, depth + 1)),
    Expr::Member { object, .. } => expr_contains_await(ctx, *object, depth + 1),
    Expr::Index { object, index } =>
      expr_contains_await(ctx, *object, depth + 1) || expr_contains_await(ctx, *index, depth + 1),
    Expr::Try(inner)
    | Expr::Propagate(inner)
    | Expr::Spread(inner)
    | Expr::Unsafe(inner)
    | Expr::Return(Some(inner)) => expr_contains_await(ctx, *inner, depth + 1),
    Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
      expr_contains_await(ctx, *left, depth + 1) || expr_contains_await(ctx, *right, depth + 1),
    Expr::Unary { arg, .. } => expr_contains_await(ctx, *arg, depth + 1),
    Expr::Array(elems) | Expr::Tuple(elems) => elems
      .iter()
      .any(|elem| expr_contains_await(ctx, *elem, depth + 1)),
    Expr::Record { fields } => fields
      .iter()
      .any(|field| expr_contains_await(ctx, field.value(), depth + 1)),
    Expr::Template { exprs, tag, .. } => tag
      .iter()
      .chain(exprs.iter())
      .any(|expr| expr_contains_await(ctx, *expr, depth + 1)),
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } =>
      condition_contains_await(ctx, condition, depth + 1)
        || expr_contains_await(ctx, *then_branch, depth + 1)
        || else_branch.is_some_and(|branch| expr_contains_await(ctx, branch, depth + 1)),
    Expr::Range { start, end, .. } =>
      expr_contains_await(ctx, *start, depth + 1) || expr_contains_await(ctx, *end, depth + 1),
    Expr::Match { subject, arms } =>
      expr_contains_await(ctx, *subject, depth + 1)
        || arms.iter().any(|arm| {
          arm
            .guard
            .is_some_and(|guard| expr_contains_await(ctx, guard, depth + 1))
            || expr_contains_await(ctx, arm.body, depth + 1)
        }),
    Expr::Handle { expr, clauses } =>
      expr_contains_await(ctx, *expr, depth + 1)
        || clauses.iter().any(|clause| {
          let body = match clause {
            togi_hir::HandlerClause::Operation { body, .. }
            | togi_hir::HandlerClause::Return { body, .. } => body,
          };
          expr_contains_await(ctx, *body, depth + 1)
        }),
    Expr::Jsx {
      tag,
      attributes,
      children,
    } =>
      matches!(tag, JsxTag::Component(tag_expr) if expr_contains_await(ctx, *tag_expr, depth + 1))
        || attributes
          .iter()
          .any(|attribute| expr_contains_await(ctx, attribute.value(), depth + 1))
        || children
          .iter()
          .any(|child| expr_contains_await(ctx, *child, depth + 1)),
    Expr::Block { statements, tail } =>
      statements
        .iter()
        .any(|statement| statement_contains_await(ctx, statement, depth + 1))
        || tail.is_some_and(|tail| expr_contains_await(ctx, tail, depth + 1)),
    _ => false,
  }
}

pub(super) fn condition_contains_await(
  ctx: &BodyCtx,
  condition: &togi_hir::IfCondition,
  depth: usize,
) -> bool {
  match condition {
    togi_hir::IfCondition::Expr(expr) => expr_contains_await(ctx, *expr, depth),
    togi_hir::IfCondition::Let { value, .. } => expr_contains_await(ctx, *value, depth),
  }
}

pub(super) fn statement_contains_await(ctx: &BodyCtx, statement: &Statement, depth: usize) -> bool {
  match statement {
    Statement::Let {
      init, else_block, ..
    } =>
      expr_contains_await(ctx, *init, depth)
        || else_block.is_some_and(|expr| expr_contains_await(ctx, expr, depth)),
    Statement::Assign { target, value, .. } =>
      expr_contains_await(ctx, *target, depth) || expr_contains_await(ctx, *value, depth),
    Statement::Expr(expr) | Statement::Return(Some(expr)) => expr_contains_await(ctx, *expr, depth),
    Statement::For { iterable, body, .. } => {
      let iterable_awaits = match iterable {
        togi_hir::ForIterable::Expr(expr) => expr_contains_await(ctx, *expr, depth),
        togi_hir::ForIterable::Range { start, end, .. } =>
          expr_contains_await(ctx, *start, depth) || expr_contains_await(ctx, *end, depth),
      };
      iterable_awaits || expr_contains_await(ctx, *body, depth)
    },
    Statement::While { condition, body } =>
      condition_contains_await(ctx, condition, depth) || expr_contains_await(ctx, *body, depth),
    _ => false,
  }
}

pub(super) const fn call_arg_value(arg: &CallArg) -> ExprId {
  match arg {
    CallArg::Positional(expr) | CallArg::Spread(expr) => *expr,
    CallArg::Named { value, .. } => *value,
  }
}

/// Whether `id` (in context `ctx_index`) is a plain name whose
/// `let` initializer is `Extern`-typed. Needed because inference
/// stamps a use of an extern-bound variable in callee position
/// with a synthetic function type, hiding the binding's `Extern`
/// type from `expr_type` (ADR-0019 slice C).
pub(super) fn name_extern_init(
  checker: &ModuleChecker<'_>,
  ctx_index: usize,
  id: ExprId,
  use_id: ExprId,
) -> bool {
  let ctx = &checker.contexts[ctx_index];
  let name = match ctx.body.exprs.get(id.index()) {
    Some(Expr::Name(name)) => name.as_str(),
    Some(Expr::Path(segments)) if segments.len() == 1 => segments[0].as_str(),
    _ => return false,
  };
  checker
    .find_init(ctx_index, name, use_id)
    .and_then(|(init_ctx, init)| checker.contexts[init_ctx].expr_type(init))
    .is_some_and(|ty| ty.is_extern())
}
