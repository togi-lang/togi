use super::{
  BTreeMap,
  BTreeSet,
  Body,
  CallArg,
  Expr,
  ExprId,
  HandlerClause,
  IfCondition,
  MAX_DEPTH,
  RecordField,
  note_reference,
  note_reference_found,
  pattern_names,
  walk_statements,
};

#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the reference walk"
)]
pub(super) fn walk_expr(
  body: &Body,
  id: ExprId,
  bound: &BTreeSet<String>,
  targets: &BTreeMap<String, usize>,
  edges: &mut BTreeSet<usize>,
  depth: usize,
) {
  if depth > MAX_DEPTH {
    return;
  }
  let Some(expr) = body.exprs.get(id.index()) else {
    return;
  };
  // Scoped forms (binders) live in their own walk to keep this dispatch
  // readable.
  if matches!(
    expr,
    Expr::Closure { .. }
      | Expr::Block { .. }
      | Expr::If { .. }
      | Expr::Match { .. }
      | Expr::Handle { .. }
  ) {
    walk_scoped_expr(body, expr, bound, targets, edges, depth);
    return;
  }
  match expr {
    Expr::Name(name) => note_reference(name, bound, targets, edges),
    Expr::Path(segments) =>
      if segments.len() == 2 {
        // A qualified method reference targets the method item.
        let qualified = format!("{}::{}", segments[0], segments[1]);
        if !note_reference_found(&qualified, bound, targets, edges)
          && let Some(first) = segments.first()
        {
          note_reference(first, bound, targets, edges);
        }
      } else if let Some(first) = segments.first() {
        note_reference(first, bound, targets, edges);
      },
    Expr::Member { object, .. } => walk_expr(body, *object, bound, targets, edges, depth + 1),
    Expr::Call { callee, args, .. } => {
      walk_expr(body, *callee, bound, targets, edges, depth + 1);
      for arg in args {
        match arg {
          CallArg::Positional(arg_id)
          | CallArg::Spread(arg_id)
          | CallArg::Named { value: arg_id, .. } => {
            walk_expr(body, *arg_id, bound, targets, edges, depth + 1);
          },
        }
      }
    },
    Expr::Record { fields } =>
      for field in fields {
        match field {
          RecordField::Field { value, .. } => {
            walk_expr(body, *value, bound, targets, edges, depth + 1);
          },
          RecordField::Spread(spread) => {
            walk_expr(body, *spread, bound, targets, edges, depth + 1);
          },
        }
      },
    Expr::Jsx {
      tag,
      attributes,
      children,
    } => {
      if let togi_hir::JsxTag::Component(tag_expr) = tag {
        walk_expr(body, *tag_expr, bound, targets, edges, depth + 1);
      }
      for attribute in attributes {
        walk_expr(body, attribute.value(), bound, targets, edges, depth + 1);
      }
      for child in children {
        walk_expr(body, *child, bound, targets, edges, depth + 1);
      }
    },
    Expr::Array(elems) | Expr::Tuple(elems) =>
      for elem in elems {
        walk_expr(body, *elem, bound, targets, edges, depth + 1);
      },
    Expr::Template { exprs, tag, .. } =>
      for elem in tag.iter().chain(exprs.iter()) {
        walk_expr(body, *elem, bound, targets, edges, depth + 1);
      },
    Expr::Unary { arg, .. } => walk_expr(body, *arg, bound, targets, edges, depth + 1),
    Expr::Binary {
      left: a, right: b, ..
    }
    | Expr::Range {
      start: a, end: b, ..
    }
    | Expr::Index {
      object: a,
      index: b,
    }
    | Expr::Pipe { left: a, right: b } => {
      walk_expr(body, *a, bound, targets, edges, depth + 1);
      walk_expr(body, *b, bound, targets, edges, depth + 1);
    },
    Expr::New { callee, args } => {
      walk_expr(body, *callee, bound, targets, edges, depth + 1);
      for arg in args {
        walk_expr(body, *arg, bound, targets, edges, depth + 1);
      }
    },
    Expr::Propagate(inner)
    | Expr::Try(inner)
    | Expr::Await(inner)
    | Expr::Unsafe(inner)
    | Expr::Spread(inner) => walk_expr(body, *inner, bound, targets, edges, depth + 1),
    Expr::Return(value) =>
      if let Some(inner) = value {
        walk_expr(body, *inner, bound, targets, edges, depth + 1);
      },
    // Closure/Block/If/Match/Handle were handled by walk_scoped_expr above.
    Expr::Closure { .. }
    | Expr::ImportMeta
    | Expr::Block { .. }
    | Expr::If { .. }
    | Expr::Match { .. }
    | Expr::Handle { .. }
    | Expr::StringLiteral(_)
    | Expr::NumberLiteral(_)
    | Expr::BooleanLiteral(_)
    | Expr::Break
    | Expr::Continue
    | Expr::Unsupported { .. } => {},
  }
}

/// The binder-introducing forms of the reference walk: closures,
/// blocks, `if` (let-condition binds in the then branch only) and
/// `match` arms (pattern names bind in guard and body).
pub(super) fn walk_scoped_expr(
  body: &Body,
  expr: &Expr,
  bound: &BTreeSet<String>,
  targets: &BTreeMap<String, usize>,
  edges: &mut BTreeSet<usize>,
  depth: usize,
) {
  match expr {
    Expr::Closure {
      params,
      body: inner,
      ..
    } => {
      let mut inner_bound = bound.clone();
      for param in params {
        inner_bound.insert(param.name.clone());
      }
      walk_expr(body, *inner, &inner_bound, targets, edges, depth + 1);
    },
    Expr::Block { statements, tail } => {
      let mut inner_bound = bound.clone();
      walk_statements(
        body,
        statements,
        &mut inner_bound,
        targets,
        edges,
        depth + 1,
      );
      if let Some(tail) = tail {
        walk_expr(body, *tail, &inner_bound, targets, edges, depth + 1);
      }
    },
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let mut inner_bound = bound.clone();
      match condition {
        IfCondition::Expr(cond) => walk_expr(body, *cond, bound, targets, edges, depth + 1),
        IfCondition::Let { pattern, value } => {
          walk_expr(body, *value, bound, targets, edges, depth + 1);
          for name in pattern_names(body, *pattern) {
            inner_bound.insert(name);
          }
        },
      }
      walk_expr(body, *then_branch, &inner_bound, targets, edges, depth + 1);
      if let Some(else_id) = else_branch {
        walk_expr(body, *else_id, bound, targets, edges, depth + 1);
      }
    },
    Expr::Match { subject, arms } => {
      walk_expr(body, *subject, bound, targets, edges, depth + 1);
      for arm in arms {
        let mut inner_bound = bound.clone();
        for name in pattern_names(body, arm.pattern) {
          inner_bound.insert(name);
        }
        if let Some(guard) = arm.guard {
          walk_expr(body, guard, &inner_bound, targets, edges, depth + 1);
        }
        walk_expr(body, arm.body, &inner_bound, targets, edges, depth + 1);
      }
    },
    Expr::Handle { expr, clauses } => {
      walk_expr(body, *expr, bound, targets, edges, depth + 1);
      for clause in clauses {
        let (params, clause_body) = match clause {
          HandlerClause::Operation { params, body, .. }
          | HandlerClause::Return { params, body } => (params, *body),
        };
        let mut inner_bound = bound.clone();
        for param in params {
          inner_bound.insert(param.name.clone());
        }
        walk_expr(body, clause_body, &inner_bound, targets, edges, depth + 1);
      }
    },
    _ => {},
  }
}
