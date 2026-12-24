use super::{
  BTreeSet,
  Body,
  Expr,
  ExprId,
  IfCondition,
  Statement,
  module_diag::{
    body_bound_names,
    ns_block_map,
    ns_fn_return_origin,
    ns_pipe_capture_origin_for,
    ns_resolve_closure_value,
    ns_trace_closures,
  },
  ns_origin::{
    NsArgOrigin,
    NsCallCtx,
    NsOrigin,
    NsWrite,
    ns_eval_args,
    ns_layered_resolve,
    ns_seed_params,
    ns_seeded_resolve,
  },
  selectors::{apply_selector, pattern_bind_selectors},
};

/// Every binding write of `body`: `let`s and plain-name assignments
/// from its statements and every nested block's statements, plus
/// `if`/`while`-let and match-arm pattern binds (their subjects are
/// the transfer sources).
pub(super) fn collect_ns_writes(body: &Body) -> Vec<NsWrite> {
  fn push_stmt(body: &Body, stmt: &Statement, writes: &mut Vec<NsWrite>) {
    match stmt {
      Statement::Let { pattern, init, .. } => writes.push(NsWrite {
        pattern: Some(*pattern),
        init: *init,
        assign: None,
        compound: false,
      }),
      Statement::Assign {
        target,
        operator,
        value,
      } =>
        if let Some(Expr::Name(name)) = body.exprs.get(target.index()).cloned() {
          writes.push(NsWrite {
            pattern: None,
            init: *value,
            assign: Some(name),
            compound: operator.is_some(),
          });
        },
      Statement::While {
        condition: IfCondition::Let { pattern, value },
        ..
      } => writes.push(NsWrite {
        pattern: Some(*pattern),
        init: *value,
        assign: None,
        compound: false,
      }),
      _ => {},
    }
  }
  let mut writes = Vec::new();
  for stmt in &body.statements {
    push_stmt(body, stmt, &mut writes);
  }
  for expr in &body.exprs {
    match expr {
      Expr::Block { statements, .. } =>
        for stmt in statements {
          push_stmt(body, stmt, &mut writes);
        },
      Expr::If {
        condition: IfCondition::Let { pattern, value },
        ..
      } => writes.push(NsWrite {
        pattern: Some(*pattern),
        init: *value,
        assign: None,
        compound: false,
      }),
      Expr::Match { subject, arms } =>
        for arm in arms {
          writes.push(NsWrite {
            pattern: Some(arm.pattern),
            init: *subject,
            assign: None,
            compound: false,
          });
        },
      _ => {},
    }
  }
  writes
}

/// The origin each write of `body` gives its bound names under
/// `resolve`: a name derives only when every write to it derives
/// the same origin (a must-analysis over the body's writes).
pub(super) fn ns_write_origins(
  body: &Body,
  write: &NsWrite,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) -> Vec<(String, Option<NsOrigin>)> {
  if write.compound {
    return write
      .assign
      .clone()
      .map_or_else(Vec::new, |name| vec![(name, None)]);
  }
  if let Some(name) = &write.assign {
    return vec![(
      name.clone(),
      ns_origin_of_value(body, write.init, resolve, depth, ctx),
    )];
  }
  let Some(pattern) = write.pattern else {
    return Vec::new();
  };
  let init_origin = ns_origin_of_value(body, write.init, resolve, depth, ctx);
  pattern_bind_selectors(body, pattern, &|_, _| false)
    .into_iter()
    .map(|(name, selectors)| {
      let mut candidates: Vec<Option<NsOrigin>> = selectors
        .iter()
        .map(|selector| {
          init_origin
            .clone()
            .and_then(|origin| apply_selector(origin, selector))
        })
        .collect();
      let origin = if !candidates.is_empty()
        && candidates
          .iter()
          .all(|candidate| candidate == &candidates[0])
      {
        candidates.remove(0)
      } else {
        None
      };
      (name, origin)
    })
    .collect()
}

/// The namespace origin of the value at `expr` under `resolve`: a
/// plain name through its binding, a member/path step naming the
/// first exported member, wrappers recursing, and a call/pipe result
/// traced through the callee's resolved declaration (a same-module
/// `fn`'s return expressions, or a closure's body) when `ctx` is
/// present. Unresolvable callees carry no origin.
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the tracing walk"
)]
pub(super) fn ns_origin_of_value(
  body: &Body,
  expr: ExprId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  depth: usize,
  ctx: Option<&NsCallCtx<'_>>,
) -> Option<NsOrigin> {
  if depth > 64 {
    return None;
  }
  match body.exprs.get(expr.index())?.clone() {
    Expr::Name(name) => {
      if name == "$capture" {
        if let Some(origin) = resolve(&name) {
          return Some(origin);
        }
        return ns_pipe_capture_origin_for(body, expr, resolve, ctx, depth);
      }
      resolve(&name)
    },
    Expr::Path(segments) => {
      let root = resolve(segments.first()?)?;
      Some(match root {
        NsOrigin::Namespace(index) => segments
          .get(1)
          .map_or(NsOrigin::Namespace(index), |second| {
            NsOrigin::Member(index, second.clone())
          }),
        member @ NsOrigin::Member(..) => member,
      })
    },
    Expr::Member { object, name } => {
      match ns_origin_of_value(body, object, resolve, depth + 1, ctx)? {
        NsOrigin::Namespace(index) => Some(NsOrigin::Member(index, name)),
        member @ NsOrigin::Member(..) => Some(member),
      }
    },
    Expr::Call { callee, args, .. } => {
      let arg_origins = ns_eval_args(body, &args, resolve, depth + 1, ctx);
      ns_call_origin(body, callee, &arg_origins, resolve, depth + 1, ctx)
    },
    Expr::Pipe { left, right } => {
      let left_arg = NsArgOrigin {
        named: None,
        origin: ns_origin_of_value(body, left, resolve, depth + 1, ctx),
        spread: false,
      };
      match body.exprs.get(right.index())?.clone() {
        Expr::Closure {
          params,
          body: inner,
          ..
        } => {
          let seeded = ns_seed_params(body, &params, &[left_arg]);
          let substituted = ns_seeded_resolve(resolve, seeded);
          ns_origin_of_value(body, inner, &substituted, depth + 1, ctx)
        },
        Expr::Call { callee, args, .. } => {
          let mut arg_origins = vec![left_arg];
          arg_origins.extend(ns_eval_args(body, &args, resolve, depth + 1, ctx));
          ns_call_origin(body, callee, &arg_origins, resolve, depth + 1, ctx)
        },
        _ => ns_call_origin(body, right, &[left_arg], resolve, depth + 1, ctx),
      }
    },
    Expr::Unsafe(inner) | Expr::Return(Some(inner)) =>
      ns_origin_of_value(body, inner, resolve, depth + 1, ctx),
    Expr::Block { statements, tail } => {
      // Every exit must agree: direct `return`s under the block
      // map in effect at their statement, plus the tail under the
      // final map (mirroring `traced_block_value_provenance`).
      let mut result: Option<NsOrigin> = None;
      let mut seen_exit = false;
      for (index, statement) in statements.iter().enumerate() {
        let Statement::Return(value) = statement else {
          continue;
        };
        let origin = value.and_then(|value| {
          let at_point = ns_block_map(
            body,
            &statements[.. index],
            resolve,
            ctx,
            depth + 1,
            &[],
            false,
          );
          let layered = ns_layered_resolve(resolve, vec![at_point]);
          ns_origin_of_value(body, value, &layered, depth + 1, ctx)
        })?;
        if !seen_exit {
          result = Some(origin);
          seen_exit = true;
        } else if result.as_ref() != Some(&origin) {
          return None;
        }
      }
      if let Some(tail) = tail {
        let block_map = ns_block_map(body, &statements, resolve, ctx, depth + 1, &[], false);
        let layered = ns_layered_resolve(resolve, vec![block_map]);
        let origin = ns_origin_of_value(body, tail, &layered, depth + 1, ctx)?;
        if !seen_exit {
          result = Some(origin);
        } else if result.as_ref() != Some(&origin) {
          return None;
        }
      }
      result
    },
    Expr::Index { object, .. } => match ns_origin_of_value(body, object, resolve, depth + 1, ctx) {
      Some(member @ NsOrigin::Member(..)) => Some(member),
      _ => None,
    },
    _ => None,
  }
}

/// The origin of calling `callee` in `body` with arguments `args`
/// (already evaluated under `resolve`): a closure callee traces
/// its body with parameters substituted by `args`, a plain name
/// traces a same-module `fn`'s returns or a local closure
/// binding's bodies, and anything else carries no origin. A name
/// bound anywhere in `body` (a parameter, a `let`, a closure
/// parameter) shadows the module `fn` and traces only through
/// its local closure writes.
fn ns_call_origin(
  body: &Body,
  callee: ExprId,
  args: &[NsArgOrigin],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  depth: usize,
  ctx: Option<&NsCallCtx<'_>>,
) -> Option<NsOrigin> {
  match body.exprs.get(callee.index())?.clone() {
    Expr::Closure {
      params,
      body: inner,
      ..
    } => {
      let seeded = ns_seed_params(body, &params, args);
      let substituted = ns_seeded_resolve(resolve, seeded);
      ns_origin_of_value(body, inner, &substituted, depth + 1, ctx)
    },
    Expr::Name(name) => {
      let bound = body_bound_names(body).contains(&name);
      if let Some(closures) = ns_resolve_closure_value(
        body,
        callee,
        resolve,
        ctx,
        depth + 1,
        &mut BTreeSet::new(),
        &[],
        false,
      ) {
        return ns_trace_closures(&closures, args, resolve, ctx, depth + 1);
      }
      if bound {
        return None;
      }
      let ctx = ctx?;
      ns_fn_return_origin(ctx, &name, args, depth + 1)
    },
    _ => ns_resolve_closure_value(
      body,
      callee,
      resolve,
      ctx,
      depth + 1,
      &mut BTreeSet::new(),
      &[],
      false,
    )
    .and_then(|closures| ns_trace_closures(&closures, args, resolve, ctx, depth + 1)),
  }
}
