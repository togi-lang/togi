use super::{
  BTreeMap,
  BTreeSet,
  Body,
  Diagnostic,
  Expr,
  ExprId,
  HandlerClause,
  IfCondition,
  MISSING_EXPORT_CODE,
  PatternId,
  Statement,
  TextRange,
  module_diag::{ns_block_map, ns_resolve_closure_value},
  ns_fold::ns_origin_of_value,
  ns_origin::{
    NsArgOrigin,
    NsCallCtx,
    NsOrigin,
    ns_eval_args,
    ns_layered_resolve,
    ns_seed_params,
    ns_selector_agree_origin,
  },
  pattern_names,
  selectors::pattern_bind_selectors,
};

/// State of the traced-body scan: the namespace table, the item
/// body's ranges, and the diagnostics already emitted by this scan
/// (so a closure called twice, or nested traced calls reaching the
/// same member, diagnose once).
pub(super) struct NsTracedScan<'a> {
  pub(super) namespaces: &'a [(String, String, BTreeSet<String>)],
  pub(super) expr_ranges: &'a [TextRange],
  pub(super) pattern_ranges: &'a [TextRange],
  pub(super) member_seen: BTreeSet<(usize, String)>,
  pub(super) destructure_seen: BTreeSet<(usize, String)>,
}

impl NsTracedScan<'_> {
  fn member_diag(
    &mut self,
    diagnostics: &mut Vec<Diagnostic>,
    expr_index: usize,
    namespace: usize,
    member: &str,
  ) {
    if !self.member_seen.insert((expr_index, member.to_owned())) {
      return;
    }
    let (source, exports) = (&self.namespaces[namespace].1, &self.namespaces[namespace].2);
    if exports.contains(member) {
      return;
    }
    let Some(range) = self.expr_ranges.get(expr_index).copied() else {
      return;
    };
    let message = format!(
      "module `{source}` does not export `{member}` (only the exports of the \
       entry module named by its package.json `exports` are public)"
    );
    diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, range));
  }

  fn destructure_diag(
    &mut self,
    diagnostics: &mut Vec<Diagnostic>,
    pattern_index: usize,
    fallback: Option<TextRange>,
    namespace: usize,
    field: &str,
  ) {
    if !self
      .destructure_seen
      .insert((pattern_index, field.to_owned()))
    {
      return;
    }
    let (source, exports) = (&self.namespaces[namespace].1, &self.namespaces[namespace].2);
    if exports.contains(field) {
      return;
    }
    let Some(range) = self.pattern_ranges.get(pattern_index).copied().or(fallback) else {
      return;
    };
    let message = format!(
      "module `{source}` does not export `{field}` (only the exports of the \
       entry module named by its package.json `exports` are public)"
    );
    diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, range));
  }
}

/// The traced-body scan of one item body: member accesses and
/// destructures *inside* a closure body that a call in this body
/// traces (with seeded parameter origins) are diagnosed against
/// the entry exports, exactly as a member access on the call
/// result is. Bodies defined in other items (`module_seeds`
/// closures) are skipped — their ranges are not this item's — as
/// are closures no call traces (their parameters carry no seeded
/// origin). `traced` marks being inside a traced closure body;
/// outside one, top-level members keep their existing scans.
#[allow(clippy::too_many_arguments, reason = "one tracing context")]
pub(super) fn ns_scan_traced_stmts(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  statements: &[Statement],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  ctx: Option<&NsCallCtx<'_>>,
  traced: bool,
  depth: usize,
) {
  for statement in statements {
    ns_scan_traced_stmt(
      scan,
      diagnostics,
      body,
      statement,
      resolve,
      layers,
      ctx,
      traced,
      depth,
    );
  }
}

#[allow(clippy::too_many_arguments, reason = "one tracing context")]
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the tracing walk"
)]
fn ns_scan_traced_stmt(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  statement: &Statement,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  ctx: Option<&NsCallCtx<'_>>,
  traced: bool,
  depth: usize,
) {
  let layered = ns_layered_resolve(resolve, layers.to_vec());
  match statement {
    Statement::Let { pattern, init, .. } => {
      if traced {
        ns_scan_destructure(
          scan,
          diagnostics,
          body,
          *init,
          *pattern,
          &layered,
          ctx,
          depth,
        );
      }
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *init,
        resolve,
        layers,
        ctx,
        traced,
        depth,
      );
    },
    Statement::Assign { target, value, .. } => {
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *target,
        resolve,
        layers,
        ctx,
        traced,
        depth,
      );
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *value,
        resolve,
        layers,
        ctx,
        traced,
        depth,
      );
    },
    Statement::Expr(id) | Statement::Return(Some(id)) => {
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *id,
        resolve,
        layers,
        ctx,
        traced,
        depth,
      );
    },
    Statement::LocalFn { .. }
    | Statement::Return(None)
    | Statement::Break
    | Statement::Continue
    | Statement::Unsupported { .. } => {},
    Statement::For {
      pattern,
      iterable,
      body: loop_body,
    } => {
      if let togi_hir::ForIterable::Expr(id) = iterable {
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          *id,
          resolve,
          layers,
          ctx,
          traced,
          depth,
        );
      }
      let mut overlay: BTreeMap<String, Option<NsOrigin>> = BTreeMap::new();
      for name in pattern_names(body, *pattern) {
        overlay.insert(name, None);
      }
      let mut inner_layers = vec![overlay];
      inner_layers.extend(layers.iter().cloned());
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *loop_body,
        resolve,
        &inner_layers,
        ctx,
        traced,
        depth + 1,
      );
    },
    Statement::While {
      condition,
      body: loop_body,
    } => {
      let mut inner_layers: Vec<BTreeMap<String, Option<NsOrigin>>> = layers.to_vec();
      match condition {
        IfCondition::Expr(id) => {
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            *id,
            resolve,
            layers,
            ctx,
            traced,
            depth,
          );
        },
        IfCondition::Let { pattern, value } => {
          if traced {
            ns_scan_destructure(
              scan,
              diagnostics,
              body,
              *value,
              *pattern,
              &layered,
              ctx,
              depth,
            );
          }
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            *value,
            resolve,
            layers,
            ctx,
            traced,
            depth,
          );
          let overlay = ns_scan_pattern_overlay(body, *value, *pattern, &layered, ctx, depth);
          inner_layers.insert(0, overlay);
        },
      }
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *loop_body,
        resolve,
        &inner_layers,
        ctx,
        traced,
        depth + 1,
      );
    },
  }
}

/// The layer a pattern binding contributes in a traced scan: each
/// bound name's origin through its selectors from the source
/// origin under `resolve`.
fn ns_scan_pattern_overlay(
  body: &Body,
  source: ExprId,
  pattern: PatternId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) -> BTreeMap<String, Option<NsOrigin>> {
  let source_origin = ns_origin_of_value(body, source, resolve, depth, ctx);
  let mut overlay = BTreeMap::new();
  for (name, selectors) in pattern_bind_selectors(body, pattern, &|_, _| false) {
    overlay.insert(
      name,
      ns_selector_agree_origin(source_origin.as_ref(), &selectors),
    );
  }
  overlay
}

/// Diagnoses a destructure of a namespace-valued source at its
/// pattern, when `traced` (the caller checks): a missing-export
/// field names the entry member it fails to name.
#[allow(clippy::too_many_arguments, reason = "one tracing context")]
fn ns_scan_destructure(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  source: ExprId,
  pattern: PatternId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) {
  let Some(NsOrigin::Namespace(index)) = ns_origin_of_value(body, source, resolve, depth + 1, ctx)
  else {
    return;
  };
  let fallback = scan.expr_ranges.get(source.index()).copied();
  for (_name, selectors) in pattern_bind_selectors(body, pattern, &|_, _| false) {
    let Some(Some(field)) = selectors.first().and_then(|s| s.first()) else {
      continue;
    };
    scan.destructure_diag(diagnostics, pattern.index(), fallback, index, field);
  }
}

/// Scans one traced call (`callee` applied to already-evaluated
/// `args` in call order): every closure the callee resolves to in
/// `body` is scanned with its parameters seeded by `args`.
#[allow(clippy::too_many_arguments, reason = "one tracing context")]
fn ns_scan_traced_call(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  callee: ExprId,
  args: &[NsArgOrigin],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) {
  let layered = ns_layered_resolve(resolve, layers.to_vec());
  let Some(closures) = ns_resolve_closure_value(
    body,
    callee,
    &layered,
    ctx,
    depth + 1,
    &mut BTreeSet::new(),
    layers,
    false,
  ) else {
    return;
  };
  for closure in &closures {
    if closure.module_seeds {
      continue;
    }
    let seeded = ns_seed_params(&closure.body, &closure.params, args);
    let mut inner_layers = vec![seeded];
    inner_layers.extend(closure.layers.iter().cloned());
    ns_scan_traced_expr(
      scan,
      diagnostics,
      &closure.body,
      closure.inner,
      resolve,
      &inner_layers,
      ctx,
      true,
      depth + 1,
    );
  }
}

#[allow(clippy::too_many_arguments, reason = "one tracing context")]
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the tracing walk"
)]
pub(super) fn ns_scan_traced_expr(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  id: ExprId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  ctx: Option<&NsCallCtx<'_>>,
  traced: bool,
  depth: usize,
) {
  if depth > 64 {
    return;
  }
  let Some(expr) = body.exprs.get(id.index()).cloned() else {
    return;
  };
  let layered = ns_layered_resolve(resolve, layers.to_vec());
  match expr {
    Expr::Member { object, name } => {
      if traced
        && let Some(NsOrigin::Namespace(index)) =
          ns_origin_of_value(body, object, &layered, depth + 1, ctx)
      {
        scan.member_diag(diagnostics, id.index(), index, &name);
      }
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        object,
        resolve,
        layers,
        ctx,
        traced,
        depth + 1,
      );
    },
    Expr::Call { callee, args, .. } => {
      let arg_origins = ns_eval_args(body, &args, &layered, depth + 1, ctx);
      ns_scan_traced_call(
        scan,
        diagnostics,
        body,
        callee,
        &arg_origins,
        resolve,
        layers,
        ctx,
        depth,
      );
      // A closure-literal callee's body is scanned through the
      // traced call above; every other callee shape is walked.
      if !matches!(body.exprs.get(callee.index()), Some(Expr::Closure { .. })) {
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          callee,
          resolve,
          layers,
          ctx,
          traced,
          depth + 1,
        );
      }
      for arg in &args {
        let arg_id = match arg {
          togi_hir::CallArg::Positional(arg_id)
          | togi_hir::CallArg::Named { value: arg_id, .. }
          | togi_hir::CallArg::Spread(arg_id) => *arg_id,
        };
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          arg_id,
          resolve,
          layers,
          ctx,
          traced,
          depth + 1,
        );
      }
    },
    Expr::Pipe { left, right } => {
      let left_arg = NsArgOrigin {
        named: None,
        origin: ns_origin_of_value(body, left, &layered, depth + 1, ctx),
        spread: false,
      };
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        left,
        resolve,
        layers,
        ctx,
        traced,
        depth + 1,
      );
      match body.exprs.get(right.index()).cloned() {
        Some(Expr::Closure {
          params,
          body: inner,
          ..
        }) => {
          let seeded = ns_seed_params(body, &params, &[left_arg]);
          let mut inner_layers = vec![seeded];
          inner_layers.extend(layers.iter().cloned());
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            inner,
            resolve,
            &inner_layers,
            ctx,
            traced,
            depth + 1,
          );
        },
        Some(Expr::Call { callee, args, .. }) => {
          let mut arg_origins = vec![left_arg];
          arg_origins.extend(ns_eval_args(body, &args, &layered, depth + 1, ctx));
          ns_scan_traced_call(
            scan,
            diagnostics,
            body,
            callee,
            &arg_origins,
            resolve,
            layers,
            ctx,
            depth,
          );
          if !matches!(body.exprs.get(callee.index()), Some(Expr::Closure { .. })) {
            ns_scan_traced_expr(
              scan,
              diagnostics,
              body,
              callee,
              resolve,
              layers,
              ctx,
              traced,
              depth + 1,
            );
          }
          for arg in &args {
            let arg_id = match arg {
              togi_hir::CallArg::Positional(arg_id)
              | togi_hir::CallArg::Named { value: arg_id, .. }
              | togi_hir::CallArg::Spread(arg_id) => *arg_id,
            };
            ns_scan_traced_expr(
              scan,
              diagnostics,
              body,
              arg_id,
              resolve,
              layers,
              ctx,
              traced,
              depth + 1,
            );
          }
        },
        _ => {
          ns_scan_traced_call(
            scan,
            diagnostics,
            body,
            right,
            &[left_arg],
            resolve,
            layers,
            ctx,
            depth,
          );
          if !matches!(body.exprs.get(right.index()), Some(Expr::Closure { .. })) {
            ns_scan_traced_expr(
              scan,
              diagnostics,
              body,
              right,
              resolve,
              layers,
              ctx,
              traced,
              depth + 1,
            );
          }
        },
      }
    },
    Expr::Block { statements, tail } => {
      for (index, statement) in statements.iter().enumerate() {
        let at_point = ns_block_map(
          body,
          &statements[.. index],
          resolve,
          ctx,
          depth + 1,
          layers,
          false,
        );
        let mut stmt_layers = vec![at_point];
        stmt_layers.extend(layers.iter().cloned());
        ns_scan_traced_stmt(
          scan,
          diagnostics,
          body,
          statement,
          resolve,
          &stmt_layers,
          ctx,
          traced,
          depth + 1,
        );
      }
      if let Some(tail) = tail {
        let final_map = ns_block_map(body, &statements, resolve, ctx, depth + 1, layers, false);
        let mut tail_layers = vec![final_map];
        tail_layers.extend(layers.iter().cloned());
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          tail,
          resolve,
          &tail_layers,
          ctx,
          traced,
          depth + 1,
        );
      }
    },
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let mut branch_layers: Vec<BTreeMap<String, Option<NsOrigin>>> = layers.to_vec();
      match condition {
        IfCondition::Expr(cond) => {
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            cond,
            resolve,
            layers,
            ctx,
            traced,
            depth + 1,
          );
        },
        IfCondition::Let { pattern, value } => {
          let cond_layered = ns_layered_resolve(resolve, layers.to_vec());
          if traced {
            ns_scan_destructure(
              scan,
              diagnostics,
              body,
              value,
              pattern,
              &cond_layered,
              ctx,
              depth,
            );
          }
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            value,
            resolve,
            layers,
            ctx,
            traced,
            depth + 1,
          );
          let overlay = ns_scan_pattern_overlay(body, value, pattern, &cond_layered, ctx, depth);
          branch_layers.insert(0, overlay);
        },
      }
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        then_branch,
        resolve,
        &branch_layers,
        ctx,
        traced,
        depth + 1,
      );
      if let Some(else_id) = else_branch {
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          else_id,
          resolve,
          &branch_layers,
          ctx,
          traced,
          depth + 1,
        );
      }
    },
    Expr::Match { subject, arms } => {
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        subject,
        resolve,
        layers,
        ctx,
        traced,
        depth + 1,
      );
      for arm in &arms {
        let overlay = ns_scan_pattern_overlay(body, subject, arm.pattern, &layered, ctx, depth);
        let mut arm_layers = vec![overlay];
        arm_layers.extend(layers.iter().cloned());
        if traced {
          ns_scan_destructure(
            scan,
            diagnostics,
            body,
            subject,
            arm.pattern,
            &layered,
            ctx,
            depth,
          );
        }
        if let Some(guard) = arm.guard {
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            guard,
            resolve,
            &arm_layers,
            ctx,
            traced,
            depth + 1,
          );
        }
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          arm.body,
          resolve,
          &arm_layers,
          ctx,
          traced,
          depth + 1,
        );
      }
    },
    // A closure literal's body is scanned only through a traced
    // call (see the `Call` arm); uncalled, it carries no seeded
    // parameter origins.
    Expr::Closure { .. } => {},
    _ =>
      for child in ns_scan_expr_children(body, id) {
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          child,
          resolve,
          layers,
          ctx,
          traced,
          depth + 1,
        );
      },
  }
}

/// Child expressions of one expression for the traced scan's
/// generic recursion (the shapes with traced-call meaning are
/// handled by `ns_scan_traced_expr` itself).
fn ns_scan_expr_children(body: &Body, id: ExprId) -> Vec<ExprId> {
  let Some(expr) = body.exprs.get(id.index()) else {
    return Vec::new();
  };
  match expr {
    Expr::Unary { arg, .. }
    | Expr::Spread(arg)
    | Expr::Propagate(arg)
    | Expr::Try(arg)
    | Expr::Await(arg)
    | Expr::Unsafe(arg) => vec![*arg],
    Expr::Index { object, index } => vec![*object, *index],
    Expr::Return(value) | Expr::Block { tail: value, .. } => value.iter().copied().collect(),
    Expr::Array(elems) | Expr::Tuple(elems) => elems.clone(),
    Expr::Template { exprs, tag, .. } => tag.iter().chain(exprs.iter()).copied().collect(),
    Expr::Binary { left, right, .. } => vec![*left, *right],
    Expr::Record { fields } => fields
      .iter()
      .map(|field| match field {
        togi_hir::RecordField::Field { value, .. } => *value,
        togi_hir::RecordField::Spread(spread) => *spread,
      })
      .collect(),
    Expr::Range { start, end, .. } => vec![*start, *end],
    Expr::New { callee, args } => {
      let mut ids = vec![*callee];
      ids.extend(args.iter().copied());
      ids
    },
    Expr::Handle { expr, clauses } => {
      let mut ids = vec![*expr];
      for clause in clauses {
        match clause {
          HandlerClause::Operation {
            body: clause_body, ..
          }
          | HandlerClause::Return {
            body: clause_body, ..
          } => ids.push(*clause_body),
        }
      }
      ids
    },
    Expr::Jsx {
      tag,
      attributes,
      children,
    } => {
      let mut ids = Vec::new();
      if let togi_hir::JsxTag::Component(tag_expr) = tag {
        ids.push(*tag_expr);
      }
      for attribute in attributes {
        ids.push(attribute.value());
      }
      ids.extend(children.iter().copied());
      ids
    },
    _ => Vec::new(),
  }
}
