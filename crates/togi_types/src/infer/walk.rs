use super::{
  BTreeMap,
  BTreeSet,
  Body,
  CallArg,
  Expr,
  ExprId,
  ForIterable,
  IfCondition,
  JsxAttribute,
  MAX_DEPTH,
  RecordField,
  Statement,
  pattern_names,
  walk_expr,
};

pub(super) fn walk_statements(
  body: &Body,
  statements: &[Statement],
  bound: &mut BTreeSet<String>,
  targets: &BTreeMap<String, usize>,
  edges: &mut BTreeSet<usize>,
  depth: usize,
) {
  if depth > MAX_DEPTH {
    return;
  }
  // Local `fn` names are hoisted over the whole statement list, so
  // references to them never count as references to an item of the
  // same name (ticket 04).
  for statement in statements {
    if let Statement::LocalFn { name, .. } = statement {
      bound.insert(name.clone());
    }
  }
  for statement in statements {
    match statement {
      Statement::LocalFn { definition, .. } => {
        walk_expr(body, *definition, bound, targets, edges, depth + 1);
      },
      Statement::Let {
        pattern,
        init,
        else_block,
        ..
      } => {
        walk_expr(body, *init, bound, targets, edges, depth + 1);
        if let Some(else_id) = else_block {
          walk_expr(body, *else_id, bound, targets, edges, depth + 1);
        }
        for name in pattern_names(body, *pattern) {
          bound.insert(name);
        }
      },
      Statement::Assign {
        target,
        value,
        operator: _,
      } => {
        walk_expr(body, *target, bound, targets, edges, depth + 1);
        walk_expr(body, *value, bound, targets, edges, depth + 1);
      },
      Statement::Expr(id) => walk_expr(body, *id, bound, targets, edges, depth + 1),
      Statement::Return(value) =>
        if let Some(id) = value {
          walk_expr(body, *id, bound, targets, edges, depth + 1);
        },
      Statement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        match iterable {
          ForIterable::Range { start, end, .. } => {
            walk_expr(body, *start, bound, targets, edges, depth + 1);
            walk_expr(body, *end, bound, targets, edges, depth + 1);
          },
          ForIterable::Expr(id) => walk_expr(body, *id, bound, targets, edges, depth + 1),
        }
        let mut inner = bound.clone();
        for name in pattern_names(body, *pattern) {
          inner.insert(name);
        }
        walk_expr(body, *loop_body, &inner, targets, edges, depth + 1);
      },
      Statement::While {
        condition,
        body: loop_body,
      } => {
        let mut inner = bound.clone();
        match condition {
          IfCondition::Expr(id) => walk_expr(body, *id, bound, targets, edges, depth + 1),
          IfCondition::Let { pattern, value } => {
            walk_expr(body, *value, bound, targets, edges, depth + 1);
            for name in pattern_names(body, *pattern) {
              inner.insert(name);
            }
          },
        }
        walk_expr(body, *loop_body, &inner, targets, edges, depth + 1);
      },
      Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
    }
  }
}

/// Whether a contract expression uses a form that is never pure
/// (ADR-0029): `.await`, `?`, `.try`, `handle`, or a function/loop
/// exit. Closure bodies are not descended into (creating a closure
/// performs nothing); effects a clause actually performs are caught
/// separately by the checker's effect-frame delta.
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the purity walk"
)]
pub(super) fn contract_impure_form(body: &Body, root: ExprId) -> bool {
  let mut stack = vec![root];
  let mut steps = 0_usize;
  while let Some(id) = stack.pop() {
    steps += 1;
    if steps > 10_000 {
      return true;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      continue;
    };
    match expr {
      Expr::Await(_)
      | Expr::Propagate(_)
      | Expr::Try(_)
      | Expr::Handle { .. }
      | Expr::Return(_)
      | Expr::Break
      | Expr::Continue => return true,
      Expr::Binary { left, right, .. }
      | Expr::Range {
        start: left,
        end: right,
        ..
      }
      | Expr::Index {
        object: left,
        index: right,
        ..
      }
      | Expr::Pipe { left, right } => {
        stack.push(*left);
        stack.push(*right);
      },
      Expr::Unary { arg, .. }
      | Expr::Spread(arg)
      | Expr::Unsafe(arg)
      | Expr::Member { object: arg, .. } => stack.push(*arg),
      Expr::Array(elems) | Expr::Tuple(elems) => stack.extend(elems.iter().copied()),
      Expr::Record { fields } => stack.extend(fields.iter().map(RecordField::value)),
      Expr::Template { exprs, tag, .. } => {
        stack.extend(tag.iter().copied());
        stack.extend(exprs.iter().copied());
      },
      Expr::Call { callee, args, .. } => {
        stack.push(*callee);
        for arg in args {
          match arg {
            CallArg::Positional(arg) | CallArg::Spread(arg) | CallArg::Named { value: arg, .. } => {
              stack.push(*arg);
            },
          }
        }
      },
      Expr::New { callee, args } => {
        stack.push(*callee);
        stack.extend(args.iter().copied());
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        match condition {
          IfCondition::Expr(cond) => stack.push(*cond),
          IfCondition::Let { value, .. } => stack.push(*value),
        }
        stack.push(*then_branch);
        if let Some(else_branch) = else_branch {
          stack.push(*else_branch);
        }
      },
      Expr::Match { subject, arms } => {
        stack.push(*subject);
        for arm in arms {
          if let Some(guard) = arm.guard {
            stack.push(guard);
          }
          stack.push(arm.body);
        }
      },
      Expr::Block { statements, tail } => {
        for statement in statements {
          match statement {
            Statement::Let {
              init, else_block, ..
            } => {
              stack.push(*init);
              if let Some(else_block) = else_block {
                stack.push(*else_block);
              }
            },
            Statement::Expr(e) => stack.push(*e),
            Statement::Assign { target, value, .. } => {
              stack.push(*target);
              stack.push(*value);
              return true;
            },
            Statement::Return(_) => return true,
            Statement::LocalFn { definition, .. } => stack.push(*definition),
            Statement::For { iterable, body, .. } => {
              match iterable {
                ForIterable::Expr(e) => stack.push(*e),
                ForIterable::Range { start, end, .. } => {
                  stack.push(*start);
                  stack.push(*end);
                },
              }
              stack.push(*body);
            },
            Statement::While { condition, body } => {
              match condition {
                IfCondition::Expr(cond) => stack.push(*cond),
                IfCondition::Let { value, .. } => stack.push(*value),
              }
              stack.push(*body);
            },
            Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
          }
        }
        if let Some(tail) = tail {
          stack.push(*tail);
        }
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(tag) = tag {
          stack.push(*tag);
        }
        stack.extend(attributes.iter().map(JsxAttribute::value));
        stack.extend(children.iter().copied());
      },
      Expr::Closure { .. }
      | Expr::ImportMeta
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Unsupported { .. } => {},
    }
  }
  false
}
