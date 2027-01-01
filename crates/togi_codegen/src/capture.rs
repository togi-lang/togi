use std::collections::BTreeSet;

use togi_hir::{
  self,
  Body,
  CallArg,
  Expr,
  ExprId,
  ForIterable,
  IfCondition,
  JsxTag,
  Statement as HirStatement,
};

/// Whether any of `names` is referenced inside a nested closure,
/// local `fn` or handler clause of `statements`/`tail` — capturing
/// such a name would observe the loop-carried parameter of a later
/// `_tco` iteration instead of the call's own binding, so a function
/// that captures a parameter never qualifies for tail-call emission.
/// Conservative: a nested binding shadowing the name still counts.
pub fn params_captured(
  body: &Body,
  statements: &[HirStatement],
  tail: Option<ExprId>,
  names: &BTreeSet<String>,
) -> bool {
  statements
    .iter()
    .any(|stmt| stmt_captures_param(body, stmt, names, false, 0))
    || tail.is_some_and(|tail| expr_captures_param(body, tail, names, false, 0))
}

#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind, each recursing into sub-expressions"
)]
pub fn expr_captures_param(
  body: &Body,
  id: ExprId,
  names: &BTreeSet<String>,
  in_closure: bool,
  depth: usize,
) -> bool {
  if depth > 512 {
    return false;
  }
  let Some(expr) = body.exprs.get(id.index()) else {
    return false;
  };
  match expr {
    Expr::Name(name) => in_closure && names.contains(name),
    Expr::Block { statements, tail } =>
      statements
        .iter()
        .any(|stmt| stmt_captures_param(body, stmt, names, in_closure, depth + 1))
        || tail.is_some_and(|tail| expr_captures_param(body, tail, names, in_closure, depth + 1)),
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(condition) =>
          expr_captures_param(body, *condition, names, in_closure, depth + 1),
        IfCondition::Let { value, .. } =>
          expr_captures_param(body, *value, names, in_closure, depth + 1),
      };
      in_condition
        || expr_captures_param(body, *then_branch, names, in_closure, depth + 1)
        || else_branch
          .is_some_and(|else_id| expr_captures_param(body, else_id, names, in_closure, depth + 1))
    },
    Expr::Match { subject, arms } =>
      expr_captures_param(body, *subject, names, in_closure, depth + 1)
        || arms.iter().any(|arm| {
          arm
            .guard
            .is_some_and(|guard| expr_captures_param(body, guard, names, in_closure, depth + 1))
            || expr_captures_param(body, arm.body, names, in_closure, depth + 1)
        }),
    Expr::Closure { body: inner, .. } => expr_captures_param(body, *inner, names, true, depth + 1),
    Expr::Unsafe(inner) => expr_captures_param(body, *inner, names, in_closure, depth + 1),
    Expr::Handle { expr, clauses } =>
      expr_captures_param(body, *expr, names, in_closure, depth + 1)
        || clauses.iter().any(|clause| {
          let clause_body = match clause {
            togi_hir::HandlerClause::Operation { body, .. }
            | togi_hir::HandlerClause::Return { body, .. } => *body,
          };
          expr_captures_param(body, clause_body, names, true, depth + 1)
        }),
    Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
      expr_captures_param(body, *left, names, in_closure, depth + 1)
        || expr_captures_param(body, *right, names, in_closure, depth + 1),
    Expr::Unary { arg, .. }
    | Expr::Try(arg)
    | Expr::Propagate(arg)
    | Expr::Await(arg)
    | Expr::Spread(arg) => expr_captures_param(body, *arg, names, in_closure, depth + 1),
    Expr::Return(value) =>
      value.is_some_and(|value| expr_captures_param(body, value, names, in_closure, depth + 1)),
    Expr::Array(elements) | Expr::Tuple(elements) => elements
      .iter()
      .any(|e| expr_captures_param(body, *e, names, in_closure, depth + 1)),
    Expr::Record { fields } => fields
      .iter()
      .any(|f| expr_captures_param(body, f.value(), names, in_closure, depth + 1)),
    Expr::Jsx {
      tag,
      attributes,
      children,
    } =>
      matches!(tag, JsxTag::Component(component) if expr_captures_param(body, *component, names, in_closure, depth + 1))
        || attributes
          .iter()
          .any(|a| expr_captures_param(body, a.value(), names, in_closure, depth + 1))
        || children
          .iter()
          .any(|e| expr_captures_param(body, *e, names, in_closure, depth + 1)),
    Expr::Template { exprs, tag, .. } => tag
      .iter()
      .chain(exprs.iter())
      .any(|e| expr_captures_param(body, *e, names, in_closure, depth + 1)),
    Expr::Range { start, end, .. } =>
      expr_captures_param(body, *start, names, in_closure, depth + 1)
        || expr_captures_param(body, *end, names, in_closure, depth + 1),
    Expr::New { callee, args } =>
      expr_captures_param(body, *callee, names, in_closure, depth + 1)
        || args
          .iter()
          .any(|a| expr_captures_param(body, *a, names, in_closure, depth + 1)),
    Expr::Call { callee, args, .. } =>
      expr_captures_param(body, *callee, names, in_closure, depth + 1)
        || args.iter().any(|arg| match arg {
          CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
            expr_captures_param(body, *value, names, in_closure, depth + 1),
        }),
    Expr::Index { object, index } =>
      expr_captures_param(body, *object, names, in_closure, depth + 1)
        || expr_captures_param(body, *index, names, in_closure, depth + 1),
    Expr::Member { object, .. } => expr_captures_param(body, *object, names, in_closure, depth + 1),
    Expr::Path(_)
    | Expr::StringLiteral(_)
    | Expr::NumberLiteral(_)
    | Expr::BooleanLiteral(_)
    | Expr::Break
    | Expr::Continue
    | Expr::ImportMeta
    | Expr::Unsupported { .. } => false,
  }
}

pub fn stmt_captures_param(
  body: &Body,
  stmt: &HirStatement,
  names: &BTreeSet<String>,
  in_closure: bool,
  depth: usize,
) -> bool {
  if depth > 512 {
    return false;
  }
  match stmt {
    HirStatement::Let {
      init, else_block, ..
    } =>
      expr_captures_param(body, *init, names, in_closure, depth + 1)
        || else_block
          .is_some_and(|else_id| expr_captures_param(body, else_id, names, in_closure, depth + 1)),
    HirStatement::Assign { target, value, .. } =>
      expr_captures_param(body, *target, names, in_closure, depth + 1)
        || expr_captures_param(body, *value, names, in_closure, depth + 1),
    HirStatement::Expr(expr) => expr_captures_param(body, *expr, names, in_closure, depth + 1),
    HirStatement::Return(value) =>
      value.is_some_and(|value| expr_captures_param(body, value, names, in_closure, depth + 1)),
    HirStatement::For {
      iterable,
      body: loop_body,
      ..
    } => {
      let in_iterable = match iterable {
        ForIterable::Expr(iterable) =>
          expr_captures_param(body, *iterable, names, in_closure, depth + 1),
        ForIterable::Range { start, end, .. } =>
          expr_captures_param(body, *start, names, in_closure, depth + 1)
            || expr_captures_param(body, *end, names, in_closure, depth + 1),
      };
      in_iterable || expr_captures_param(body, *loop_body, names, in_closure, depth + 1)
    },
    HirStatement::While {
      condition,
      body: loop_body,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(condition) =>
          expr_captures_param(body, *condition, names, in_closure, depth + 1),
        IfCondition::Let { value, .. } =>
          expr_captures_param(body, *value, names, in_closure, depth + 1),
      };
      in_condition || expr_captures_param(body, *loop_body, names, in_closure, depth + 1)
    },
    HirStatement::LocalFn { definition, .. } =>
      expr_captures_param(body, *definition, names, in_closure, depth + 1),
    HirStatement::Break | HirStatement::Continue | HirStatement::Unsupported { .. } => false,
  }
}

/// Whether `id` contains a construct tied to the enclosing function
/// or loop it was written in — `return`, `?` propagation, `.await`,
/// or a `break`/`continue` outside a loop in `id` itself. Nested
/// closures and handler clauses are their own boundary and are not
/// descended into: a closure body free of these can be emitted
/// inline where a call to the closure would have stood.
pub fn expr_escapes_enclosing_fn(body: &Body, id: ExprId, loop_depth: usize, depth: usize) -> bool {
  if depth > 512 {
    return false;
  }
  let Some(expr) = body.exprs.get(id.index()) else {
    return false;
  };
  match expr {
    Expr::Return(_) | Expr::Propagate(_) | Expr::Await(_) => true,
    Expr::Break | Expr::Continue => loop_depth == 0,
    Expr::Block { statements, tail } =>
      statements
        .iter()
        .any(|stmt| stmt_escapes_enclosing_fn(body, stmt, loop_depth, depth + 1))
        || tail.is_some_and(|tail| expr_escapes_enclosing_fn(body, tail, loop_depth, depth + 1)),
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(condition) =>
          expr_escapes_enclosing_fn(body, *condition, loop_depth, depth + 1),
        IfCondition::Let { value, .. } =>
          expr_escapes_enclosing_fn(body, *value, loop_depth, depth + 1),
      };
      in_condition
        || expr_escapes_enclosing_fn(body, *then_branch, loop_depth, depth + 1)
        || else_branch
          .is_some_and(|branch| expr_escapes_enclosing_fn(body, branch, loop_depth, depth + 1))
    },
    Expr::Match { subject, arms } =>
      expr_escapes_enclosing_fn(body, *subject, loop_depth, depth + 1)
        || arms.iter().any(|arm| {
          arm
            .guard
            .is_some_and(|guard| expr_escapes_enclosing_fn(body, guard, loop_depth, depth + 1))
            || expr_escapes_enclosing_fn(body, arm.body, loop_depth, depth + 1)
        }),
    Expr::Unsafe(inner) => expr_escapes_enclosing_fn(body, *inner, loop_depth, depth + 1),
    Expr::Handle { expr, .. } => expr_escapes_enclosing_fn(body, *expr, loop_depth, depth + 1),
    Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
      expr_escapes_enclosing_fn(body, *left, loop_depth, depth + 1)
        || expr_escapes_enclosing_fn(body, *right, loop_depth, depth + 1),
    Expr::Unary { arg, .. } | Expr::Try(arg) | Expr::Spread(arg) =>
      expr_escapes_enclosing_fn(body, *arg, loop_depth, depth + 1),
    Expr::Array(elements) | Expr::Tuple(elements) => elements
      .iter()
      .any(|element| expr_escapes_enclosing_fn(body, *element, loop_depth, depth + 1)),
    Expr::Record { fields } => fields
      .iter()
      .any(|field| expr_escapes_enclosing_fn(body, field.value(), loop_depth, depth + 1)),
    Expr::Jsx {
      tag,
      attributes,
      children,
    } =>
      matches!(tag, JsxTag::Component(component) if expr_escapes_enclosing_fn(body, *component, loop_depth, depth + 1))
        || attributes
          .iter()
          .any(|a| expr_escapes_enclosing_fn(body, a.value(), loop_depth, depth + 1))
        || children
          .iter()
          .any(|e| expr_escapes_enclosing_fn(body, *e, loop_depth, depth + 1)),
    Expr::Template { exprs, tag, .. } => tag
      .iter()
      .chain(exprs.iter())
      .any(|expr| expr_escapes_enclosing_fn(body, *expr, loop_depth, depth + 1)),
    Expr::Range { start, end, .. } =>
      expr_escapes_enclosing_fn(body, *start, loop_depth, depth + 1)
        || expr_escapes_enclosing_fn(body, *end, loop_depth, depth + 1),
    Expr::New { callee, args } =>
      expr_escapes_enclosing_fn(body, *callee, loop_depth, depth + 1)
        || args
          .iter()
          .any(|arg| expr_escapes_enclosing_fn(body, *arg, loop_depth, depth + 1)),
    Expr::Call { callee, args, .. } =>
      expr_escapes_enclosing_fn(body, *callee, loop_depth, depth + 1)
        || args.iter().any(|arg| match arg {
          CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
            expr_escapes_enclosing_fn(body, *value, loop_depth, depth + 1),
        }),
    Expr::Index { object, index } =>
      expr_escapes_enclosing_fn(body, *object, loop_depth, depth + 1)
        || expr_escapes_enclosing_fn(body, *index, loop_depth, depth + 1),
    Expr::Member { object, .. } => expr_escapes_enclosing_fn(body, *object, loop_depth, depth + 1),
    Expr::Closure { .. }
    | Expr::Name(_)
    | Expr::Path(_)
    | Expr::StringLiteral(_)
    | Expr::NumberLiteral(_)
    | Expr::BooleanLiteral(_)
    | Expr::ImportMeta
    | Expr::Unsupported { .. } => false,
  }
}

pub fn stmt_escapes_enclosing_fn(
  body: &Body,
  stmt: &HirStatement,
  loop_depth: usize,
  depth: usize,
) -> bool {
  if depth > 512 {
    return false;
  }
  match stmt {
    HirStatement::Return(_) => true,
    HirStatement::Break | HirStatement::Continue => loop_depth == 0,
    HirStatement::Let {
      init, else_block, ..
    } =>
      expr_escapes_enclosing_fn(body, *init, loop_depth, depth + 1)
        || else_block
          .is_some_and(|block| expr_escapes_enclosing_fn(body, block, loop_depth, depth + 1)),
    HirStatement::Assign { target, value, .. } =>
      expr_escapes_enclosing_fn(body, *target, loop_depth, depth + 1)
        || expr_escapes_enclosing_fn(body, *value, loop_depth, depth + 1),
    HirStatement::Expr(expr) => expr_escapes_enclosing_fn(body, *expr, loop_depth, depth + 1),
    HirStatement::For {
      iterable,
      body: loop_body,
      ..
    } => {
      let in_iterable = match iterable {
        ForIterable::Expr(iterable) =>
          expr_escapes_enclosing_fn(body, *iterable, loop_depth, depth + 1),
        ForIterable::Range { start, end, .. } =>
          expr_escapes_enclosing_fn(body, *start, loop_depth, depth + 1)
            || expr_escapes_enclosing_fn(body, *end, loop_depth, depth + 1),
      };
      in_iterable || expr_escapes_enclosing_fn(body, *loop_body, loop_depth + 1, depth + 1)
    },
    HirStatement::While {
      condition,
      body: loop_body,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(condition) =>
          expr_escapes_enclosing_fn(body, *condition, loop_depth, depth + 1),
        IfCondition::Let { value, .. } =>
          expr_escapes_enclosing_fn(body, *value, loop_depth, depth + 1),
      };
      in_condition || expr_escapes_enclosing_fn(body, *loop_body, loop_depth + 1, depth + 1)
    },
    HirStatement::LocalFn { .. } | HirStatement::Unsupported { .. } => false,
  }
}
