//! Which `ctl` handles need the general driver (ADR-0016), with no
//! `Emitter`: the classification `handle_is_inline` makes during
//! lowering, taken from a body's resolution and inference alone, so
//! `togi check` can report the same handles before any output exists.
//! For each non-inline handle: the offending clause body, the
//! offending expression, and why it is not inline.

use std::collections::{BTreeMap, BTreeSet};

use togi_db::{Db, Package, SourceFile};
use togi_hir::{
  Body,
  CallArg,
  Expr,
  ExprId,
  HandlerClause,
  IfCondition,
  JsxTag,
  PatternId,
  ResolvedExpr,
  Statement as HirStatement,
};

use crate::analysis::expr_contains_await;

/// Why a `ctl` handle is not an inline loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverReason {
  /// A `resume` use that is not a tail call (computing with its
  /// result, in a loop/`try`, passed as a value, …).
  ResumeNotTail,
  /// The clause binds its own `resume`, so its calls are not the
  /// handler continuation.
  ResumeBound,
  /// The `return` clause mentions `resume`.
  ResumeInReturn,
  /// A direct `eval` reads the clause scope as text.
  EvalReadsScope,
  /// An async handle inside a synchronous generator context.
  AsyncHandleInSyncGenerator,
  /// The handled expression calls an async generator and is not a
  /// single handled call.
  HandledCallsAsyncGenerator,
  /// The handle awaits but the enclosing context cannot await.
  AwaitWithoutAsyncContext,
  /// A clause calls a generator function or performs a `ctl`
  /// operation outside a generator context.
  ClauseCallsGenerator,
  /// A clause in a synchronous generator calls an async generator.
  ClauseCallsAsyncGenerator,
}

impl DriverReason {
  /// Whether the cause is a use of `resume`.
  #[must_use]
  pub const fn is_resume(self) -> bool {
    matches!(
      self,
      Self::ResumeNotTail | Self::ResumeBound | Self::ResumeInReturn
    )
  }
}

/// One non-inline `ctl` handle: its clause and offending expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverNeed {
  /// The item whose body contains the handle.
  pub item: togi_hir::ItemId,
  /// The `handle` expression.
  pub handle: ExprId,
  /// The operation clause that needs the driver (`return` clause
  /// body for [`DriverReason::ResumeInReturn`]); `None` for
  /// handle-level reasons.
  pub clause: Option<ExprId>,
  /// The offending expression (the `resume` use for resume reasons).
  pub at: ExprId,
  /// Why it is not inline.
  pub reason: DriverReason,
}

/// The lowering context `handle_is_inline` reads from the emitter.
#[derive(Clone, Copy, Debug)]
pub struct DriverContext {
  /// Inside a generator function.
  pub in_gen: bool,
  /// Inside an async generator function.
  pub in_async_gen: bool,
  /// The concrete variant being lowered.
  pub variant: togi_types::ConcreteMode,
  /// The enclosing context is a real function (`fn_target != 0`).
  pub has_fn_target: bool,
}

/// Resolution and inference inputs for the classification.
pub struct DriverInput<'a> {
  /// The body being classified.
  pub body: &'a Body,
  /// Per-expression resolution (`resolve_body`).
  pub expr_resolved: &'a BTreeMap<u32, ResolvedExpr>,
  /// Per-expression pruned types (inference).
  pub expr_types: &'a BTreeMap<u32, togi_types::Type>,
  /// Per-call conventions (inference).
  pub call_conventions: &'a BTreeMap<u32, togi_types::FnConvention>,
  /// Per-value conventions (inference).
  pub value_conventions: &'a BTreeMap<u32, togi_types::ValueConvention>,
  /// Effect declarations known to declare a `ctl` operation.
  pub ctl_effect_decls: &'a BTreeSet<togi_types::DeclKey>,
  /// Callees inference recorded as named polymorphic targets.
  pub poly_callees: &'a BTreeSet<u32>,
  /// `(effect, operation)` per clause of each `handle`.
  pub handle_effects: &'a BTreeMap<u32, Vec<(String, String)>>,
  /// The `ctl` clauses of each `handle`.
  pub ctl_handle_effects: &'a BTreeMap<u32, Vec<(String, String)>>,
  /// The lowering context.
  pub ctx: DriverContext,
}

/// How one clause uses `resume`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ClauseResume {
  /// Every path ends in a tail `resume`.
  Tail,
  /// No path resumes.
  None,
  /// Some other use needs the driver.
  Other,
}

#[derive(Clone, Copy)]
struct ResumeWalk {
  tail: bool,
  in_loop: bool,
  in_try: bool,
}

#[derive(Default)]
struct ResumeFound {
  any: bool,
  tail: bool,
  first: Option<ExprId>,
  other: Option<(DriverReason, ExprId)>,
  binds: bool,
}

fn pattern_binds_resume(body: &Body, pattern: PatternId) -> bool {
  let mut binds = Vec::new();
  let classified = BTreeMap::new();
  crate::patterns::pattern_binds(body, pattern, &classified, &mut binds, 0);
  binds.iter().any(|(name, _)| name == "resume")
}

fn is_resume_call(body: &Body, id: ExprId) -> bool {
  match body.exprs.get(id.index()) {
    Some(Expr::Call { callee, args, .. }) =>
      matches!(body.exprs.get(callee.index()), Some(Expr::Name(name)) if name == "resume")
        && args.iter().all(|arg| matches!(arg, CallArg::Positional(_)))
        && args.len() <= 1,
    _ => false,
  }
}

struct ResumeWalker<'a> {
  handle_effects: &'a BTreeMap<u32, Vec<(String, String)>>,
  ctl_handle_effects: &'a BTreeMap<u32, Vec<(String, String)>>,
}

impl ResumeWalker<'_> {
  fn note_other(found: &mut ResumeFound, reason: DriverReason, at: ExprId) {
    found.any = true;
    found.first.get_or_insert(at);
    found.other.get_or_insert((reason, at));
  }

  fn walk_call(
    &self,
    body: &Body,
    id: ExprId,
    ctx: ResumeWalk,
    found: &mut ResumeFound,
    depth: usize,
  ) {
    found.any = true;
    found.first.get_or_insert(id);
    if is_resume_call(body, id) && ctx.tail && !ctx.in_loop && !ctx.in_try {
      found.tail = true;
    } else {
      found.other.get_or_insert((DriverReason::ResumeNotTail, id));
    }
    if let Some(Expr::Call { args, .. }) = body.exprs.get(id.index()).cloned() {
      for arg in &args {
        match arg {
          CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } => {
            self.walk_expr(
              body,
              *value,
              ResumeWalk { tail: false, ..ctx },
              found,
              depth + 1,
            );
          },
        }
      }
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, like the inline walk"
  )]
  fn walk_expr(
    &self,
    body: &Body,
    id: ExprId,
    ctx: ResumeWalk,
    found: &mut ResumeFound,
    depth: usize,
  ) {
    if depth > 512 {
      found.other.get_or_insert((DriverReason::ResumeNotTail, id));
      return;
    }
    let Some(expr) = body.exprs.get(id.index()).cloned() else {
      return;
    };
    let plain = ResumeWalk { tail: false, ..ctx };
    match expr {
      Expr::Call { callee, args, .. } => {
        if matches!(body.exprs.get(callee.index()), Some(Expr::Name(name)) if name == "eval") {
          Self::note_other(found, DriverReason::EvalReadsScope, id);
        }
        let is_resume_callee =
          matches!(body.exprs.get(callee.index()), Some(Expr::Name(name)) if name == "resume");
        if is_resume_callee {
          self.walk_call(body, id, ctx, found, depth);
          return;
        }
        self.walk_expr(body, callee, plain, found, depth + 1);
        for arg in &args {
          match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } => {
              self.walk_expr(body, *value, plain, found, depth + 1);
            },
          }
        }
      },
      Expr::Name(name) =>
        if name == "resume" {
          Self::note_other(found, DriverReason::ResumeNotTail, id);
        },
      Expr::Path(segments) =>
        if segments.len() == 1 && segments[0] == "resume" {
          Self::note_other(found, DriverReason::ResumeNotTail, id);
        },
      Expr::Return(value) =>
        if let Some(value) = value {
          if is_resume_call(body, value) {
            self.walk_call(
              body,
              value,
              ResumeWalk {
                tail: true,
                ..plain
              },
              found,
              depth + 1,
            );
          } else {
            self.walk_expr(body, value, plain, found, depth + 1);
          }
        },
      Expr::Try(arg) => self.walk_expr(
        body,
        arg,
        ResumeWalk {
          tail: false,
          in_try: true,
          ..ctx
        },
        found,
        depth + 1,
      ),
      Expr::Block { statements, tail } => {
        for stmt in &statements {
          self.walk_stmt(body, stmt, plain, found, depth + 1);
        }
        if let Some(tail) = tail {
          self.walk_expr(body, tail, ctx, found, depth + 1);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        match condition {
          IfCondition::Expr(c) => self.walk_expr(body, c, plain, found, depth + 1),
          IfCondition::Let { pattern, value } => {
            if pattern_binds_resume(body, pattern) {
              found.binds = true;
            }
            self.walk_expr(body, value, plain, found, depth + 1);
          },
        }
        self.walk_expr(body, then_branch, ctx, found, depth + 1);
        if let Some(else_branch) = else_branch {
          self.walk_expr(body, else_branch, ctx, found, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.walk_expr(body, subject, plain, found, depth + 1);
        for arm in &arms {
          if pattern_binds_resume(body, arm.pattern) {
            found.binds = true;
          }
          if let Some(guard) = arm.guard {
            self.walk_expr(body, guard, plain, found, depth + 1);
          }
          self.walk_expr(body, arm.body, ctx, found, depth + 1);
        }
      },
      Expr::Unsafe(inner) => self.walk_expr(body, inner, ctx, found, depth + 1),
      Expr::Handle {
        expr: handled,
        clauses,
      } => {
        self.walk_expr(body, handled, ctx, found, depth + 1);
        let fresh = ResumeWalk {
          tail: false,
          in_loop: false,
          in_try: false,
        };
        let mut op_index = 0_usize;
        for clause in &clauses {
          match clause {
            HandlerClause::Operation { name, body: cb, .. } => {
              let effect_op = self
                .handle_effects
                .get(&id.0)
                .and_then(|effects| effects.get(op_index));
              op_index += 1;
              let nested_ctl = effect_op.is_some_and(|(effect, op)| {
                op == name
                  && self
                    .ctl_handle_effects
                    .get(&id.0)
                    .is_some_and(|ctl| ctl.iter().any(|(e, o)| e == effect && o == op))
              });
              if !nested_ctl {
                self.walk_expr(body, *cb, fresh, found, depth + 1);
              }
            },
            HandlerClause::Return { body: cb, .. } =>
              self.walk_expr(body, *cb, fresh, found, depth + 1),
          }
        }
      },
      Expr::Closure {
        params,
        body: cbody,
        ..
      } => {
        let binds = params.iter().any(|param| {
          param.name == "resume"
            || param
              .pattern
              .is_some_and(|pattern| pattern_binds_resume(body, pattern))
        });
        if !binds {
          self.walk_expr(
            body,
            cbody,
            ResumeWalk {
              tail: false,
              in_loop: false,
              in_try: false,
            },
            found,
            depth + 1,
          );
        }
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.walk_expr(body, left, plain, found, depth + 1);
        self.walk_expr(body, right, plain, found, depth + 1);
      },
      Expr::Unary { arg, .. } | Expr::Propagate(arg) | Expr::Await(arg) | Expr::Spread(arg) =>
        self.walk_expr(body, arg, plain, found, depth + 1),
      Expr::Array(elements) | Expr::Tuple(elements) =>
        for e in &elements {
          self.walk_expr(body, *e, plain, found, depth + 1);
        },
      Expr::Record { fields } =>
        for f in &fields {
          self.walk_expr(body, f.value(), plain, found, depth + 1);
        },
      Expr::New { callee, args } => {
        self.walk_expr(body, callee, plain, found, depth + 1);
        for arg in &args {
          self.walk_expr(body, *arg, plain, found, depth + 1);
        }
      },
      Expr::Index { object, index } => {
        self.walk_expr(body, object, plain, found, depth + 1);
        self.walk_expr(body, index, plain, found, depth + 1);
      },
      Expr::Member { object, .. } => self.walk_expr(body, object, plain, found, depth + 1),
      Expr::Template { exprs, tag, .. } =>
        for e in tag.iter().chain(exprs.iter()) {
          self.walk_expr(body, *e, plain, found, depth + 1);
        },
      Expr::Range { start, end, .. } => {
        self.walk_expr(body, start, plain, found, depth + 1);
        self.walk_expr(body, end, plain, found, depth + 1);
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let JsxTag::Component(component) = tag {
          self.walk_expr(body, component, plain, found, depth + 1);
        }
        for a in &attributes {
          self.walk_expr(body, a.value(), plain, found, depth + 1);
        }
        for c in &children {
          self.walk_expr(body, *c, plain, found, depth + 1);
        }
      },
      Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. } => {},
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per statement kind, like the inline walk"
  )]
  fn walk_stmt(
    &self,
    body: &Body,
    stmt: &HirStatement,
    ctx: ResumeWalk,
    found: &mut ResumeFound,
    depth: usize,
  ) {
    let plain = ResumeWalk { tail: false, ..ctx };
    match stmt {
      HirStatement::Let {
        pattern,
        init,
        else_block,
        ..
      } => {
        if pattern_binds_resume(body, *pattern) {
          found.binds = true;
        }
        self.walk_expr(body, *init, plain, found, depth + 1);
        if let Some(else_block) = else_block {
          self.walk_expr(body, *else_block, plain, found, depth + 1);
        }
      },
      HirStatement::Assign { target, value, .. } => {
        self.walk_expr(body, *target, plain, found, depth + 1);
        self.walk_expr(body, *value, plain, found, depth + 1);
      },
      HirStatement::Expr(expr) => self.walk_expr(body, *expr, plain, found, depth + 1),
      HirStatement::Return(value) =>
        if let Some(value) = value {
          if is_resume_call(body, *value) {
            self.walk_call(
              body,
              *value,
              ResumeWalk {
                tail: true,
                ..plain
              },
              found,
              depth + 1,
            );
          } else {
            self.walk_expr(body, *value, plain, found, depth + 1);
          }
        },
      HirStatement::For {
        pattern,
        iterable,
        body: loop_body,
        ..
      } => {
        if pattern_binds_resume(body, *pattern) {
          found.binds = true;
        }
        match iterable {
          togi_hir::ForIterable::Expr(id) => self.walk_expr(body, *id, plain, found, depth + 1),
          togi_hir::ForIterable::Range { start, end, .. } => {
            self.walk_expr(body, *start, plain, found, depth + 1);
            self.walk_expr(body, *end, plain, found, depth + 1);
          },
        }
        self.walk_expr(
          body,
          *loop_body,
          ResumeWalk {
            tail: false,
            in_loop: true,
            ..ctx
          },
          found,
          depth + 1,
        );
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        match condition {
          IfCondition::Expr(id) => self.walk_expr(body, *id, plain, found, depth + 1),
          IfCondition::Let { pattern, value } => {
            if pattern_binds_resume(body, *pattern) {
              found.binds = true;
            }
            self.walk_expr(body, *value, plain, found, depth + 1);
          },
        }
        self.walk_expr(
          body,
          *loop_body,
          ResumeWalk {
            tail: false,
            in_loop: true,
            ..ctx
          },
          found,
          depth + 1,
        );
      },
      HirStatement::LocalFn { definition, .. } => self.walk_expr(
        body,
        *definition,
        ResumeWalk {
          tail: false,
          in_loop: false,
          in_try: false,
        },
        found,
        depth + 1,
      ),
      HirStatement::Break | HirStatement::Continue | HirStatement::Unsupported { .. } => {},
    }
  }
}

/// Classifies one clause body: how it uses `resume`, and (for
/// `Other`) the first offending expression and why.
#[must_use]
pub fn classify_clause_resume(
  body: &Body,
  clause_body: ExprId,
  handle_effects: &BTreeMap<u32, Vec<(String, String)>>,
  ctl_handle_effects: &BTreeMap<u32, Vec<(String, String)>>,
) -> (ClauseResume, Option<(DriverReason, ExprId)>) {
  let walker = ResumeWalker {
    handle_effects,
    ctl_handle_effects,
  };
  let mut found = ResumeFound::default();
  walker.walk_expr(
    body,
    clause_body,
    ResumeWalk {
      tail: true,
      in_loop: false,
      in_try: false,
    },
    &mut found,
    0,
  );
  if found.binds && found.any {
    return (
      ClauseResume::Other,
      Some((
        DriverReason::ResumeBound,
        found.first.unwrap_or(clause_body),
      )),
    );
  }
  if let Some(other) = found.other {
    return (ClauseResume::Other, Some(other));
  }
  if found.tail {
    (ClauseResume::Tail, None)
  } else {
    (ClauseResume::None, None)
  }
}

/// The first `resume` mention at the clause's own level, if any.
#[must_use]
pub fn first_resume_in_clause(
  body: &Body,
  clause_body: ExprId,
  handle_effects: &BTreeMap<u32, Vec<(String, String)>>,
  ctl_handle_effects: &BTreeMap<u32, Vec<(String, String)>>,
) -> Option<ExprId> {
  return_clause_resume(body, clause_body, handle_effects, ctl_handle_effects)
}

/// Whether the clause body mentions `resume` at its own level, and
/// the first such expression.
fn return_clause_resume(
  body: &Body,
  clause_body: ExprId,
  handle_effects: &BTreeMap<u32, Vec<(String, String)>>,
  ctl_handle_effects: &BTreeMap<u32, Vec<(String, String)>>,
) -> Option<ExprId> {
  let walker = ResumeWalker {
    handle_effects,
    ctl_handle_effects,
  };
  let mut found = ResumeFound::default();
  walker.walk_expr(
    body,
    clause_body,
    ResumeWalk {
      tail: false,
      in_loop: false,
      in_try: false,
    },
    &mut found,
    0,
  );
  found.any.then(|| found.first.unwrap_or(clause_body))
}

fn row_has_ctl(input: &DriverInput<'_>, row: &togi_types::EffectRow) -> bool {
  row
    .effects
    .iter()
    .any(|app| input.ctl_effect_decls.contains(&app.decl))
}

fn convention_of_row(
  input: &DriverInput<'_>,
  row: &togi_types::EffectRow,
) -> togi_types::FnConvention {
  togi_types::FnConvention {
    is_async: row
      .effects
      .iter()
      .any(|app| app.is_native() && app.name == "Async"),
    is_ctl: row_has_ctl(input, row),
    enclosing: row
      .vars
      .iter()
      .any(|var| matches!(var, togi_types::EffectVar::Param { .. })),
  }
}

fn convention_of_type(input: &DriverInput<'_>, ty: &togi_types::Type) -> togi_types::FnConvention {
  match ty.data() {
    togi_types::TypeData::Function {
      params,
      ret,
      effects,
    } => {
      let mut joined = convention_of_row(input, effects);
      for param in params {
        let c = convention_of_type(input, param);
        joined.is_async |= c.is_async;
        joined.is_ctl |= c.is_ctl;
        joined.enclosing |= c.enclosing;
      }
      let c = convention_of_type(input, ret);
      joined.is_async |= c.is_async;
      joined.is_ctl |= c.is_ctl;
      joined.enclosing |= c.enclosing;
      joined
    },
    togi_types::TypeData::Array(elem) | togi_types::TypeData::Set(elem) =>
      convention_of_type(input, elem),
    togi_types::TypeData::Promise(inner) => convention_of_type(input, inner),
    togi_types::TypeData::Map(key, value) => {
      let mut joined = convention_of_type(input, key);
      let c = convention_of_type(input, value);
      joined.is_async |= c.is_async;
      joined.is_ctl |= c.is_ctl;
      joined.enclosing |= c.enclosing;
      joined
    },
    togi_types::TypeData::Tuple(elems) | togi_types::TypeData::Union(elems) => {
      let mut joined = togi_types::FnConvention::default();
      for elem in elems {
        let c = convention_of_type(input, elem);
        joined.is_async |= c.is_async;
        joined.is_ctl |= c.is_ctl;
        joined.enclosing |= c.enclosing;
      }
      joined
    },
    togi_types::TypeData::Record { fields, .. } => {
      let mut joined = togi_types::FnConvention::default();
      for (_, field_ty) in fields {
        let c = convention_of_type(input, field_ty);
        joined.is_async |= c.is_async;
        joined.is_ctl |= c.is_ctl;
        joined.enclosing |= c.enclosing;
      }
      joined
    },
    togi_types::TypeData::Nominal { args, .. } => {
      let mut joined = togi_types::FnConvention::default();
      for arg in args {
        let c = convention_of_type(input, arg);
        joined.is_async |= c.is_async;
        joined.is_ctl |= c.is_ctl;
        joined.enclosing |= c.enclosing;
      }
      joined
    },
    _ => togi_types::FnConvention::default(),
  }
}

fn call_mode(
  input: &DriverInput<'_>,
  call_id: ExprId,
  callee: ExprId,
) -> Option<togi_types::ConcreteMode> {
  if input.poly_callees.contains(&callee.0)
    && let Some(ty) = input.expr_types.get(&callee.0)
  {
    return Some(convention_of_type(input, ty).effective(input.ctx.variant));
  }
  if let Some(convention) = input.call_conventions.get(&call_id.0) {
    return Some(convention.effective(input.ctx.variant));
  }
  input
    .expr_types
    .get(&callee.0)
    .and_then(togi_types::Type::effect_row)
    .map(|row| convention_of_row(input, &row).effective(input.ctx.variant))
}

fn callee_is_gen(input: &DriverInput<'_>, id: ExprId) -> bool {
  !matches!(
    input.expr_resolved.get(&id.0),
    Some(ResolvedExpr::Operation(_))
  ) && input
    .expr_types
    .get(&id.0)
    .and_then(togi_types::Type::effect_row)
    .is_some_and(|row| row_has_ctl(input, &row))
}

fn array_callback_mode(
  input: &DriverInput<'_>,
  call_id: ExprId,
  cb: ExprId,
) -> Option<togi_types::ConcreteMode> {
  if let Some(vc) = input.value_conventions.get(&cb.0) {
    return Some(vc.own.effective(input.ctx.variant));
  }
  if let Some(convention) = input.call_conventions.get(&call_id.0) {
    return Some(convention.effective(input.ctx.variant));
  }
  input
    .expr_types
    .get(&cb.0)
    .and_then(togi_types::Type::effect_row)
    .map(|row| convention_of_row(input, &row).effective(input.ctx.variant))
}

fn hom_mode(
  input: &DriverInput<'_>,
  body: &Body,
  id: ExprId,
  callee: ExprId,
  args: &[CallArg],
) -> Option<togi_types::ConcreteMode> {
  let Expr::Member { object, name } = body.exprs.get(callee.index())? else {
    return None;
  };
  // An `Option`/`Result` combinator (its receiver's settled type is
  // an `Option`/`Result`) invokes its callback at the callback's own
  // convention in the branch, exactly like an `Array` hom callback.
  let is_option_result = input
    .expr_types
    .get(&object.0)
    .is_some_and(|ty| ty.option_inner().is_some() || ty.result_args().is_some());
  let is_intrinsic_combinator = is_option_result
    && matches!(
      name.as_str(),
      "map" | "mapErr" | "andThen" | "orElse" | "unwrapOrElse"
    );
  if !is_intrinsic_combinator
    && !matches!(
      name.as_str(),
      "map" | "filter" | "forEach" | "find" | "findIndex" | "some" | "every" | "flatMap" | "reduce"
    )
  {
    return None;
  }
  let cb = args.iter().find_map(|arg| match arg {
    CallArg::Positional(value) => Some(*value),
    _ => None,
  })?;
  array_callback_mode(input, id, cb)
}

/// Which conventions [`first_gen_call`] reports: async generators
/// only (the async-generator-delegation checks), any generator
/// (a `ctl` operation included), or any async convention
/// (`Async` or `AsyncGen`, an async handle's check — a combinator
/// callback invoked with `await` has no syntactic `.await`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum GenCallFilter {
  AsyncGenOnly,
  AnyGen,
  Async,
}

/// The first own-level call in `id` calling a generator/async
/// generator per `filter`, a `ctl` operation included only for
/// [`GenCallFilter::AnyGen`].
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind, like the inline walk"
)]
fn first_gen_call(
  input: &DriverInput<'_>,
  body: &Body,
  id: ExprId,
  filter: GenCallFilter,
  depth: usize,
) -> Option<ExprId> {
  if depth > 512 {
    return None;
  }
  let expr = body.exprs.get(id.index()).cloned()?;
  let any = |mode: &togi_types::ConcreteMode| match filter {
    GenCallFilter::AsyncGenOnly => *mode == togi_types::ConcreteMode::AsyncGen,
    GenCallFilter::AnyGen => matches!(
      mode,
      togi_types::ConcreteMode::Gen | togi_types::ConcreteMode::AsyncGen
    ),
    GenCallFilter::Async => mode.is_async(),
  };
  match expr {
    Expr::Call { callee, args, .. } => {
      let is_ctl_op = matches!(
        input.expr_resolved.get(&callee.0),
        Some(ResolvedExpr::Operation(target)) if target.ctl
      );
      let mode_hit = hom_mode(input, body, id, callee, &args).is_some_and(|mode| any(&mode))
        || call_mode(input, id, callee).is_some_and(|mode| any(&mode))
        || (filter == GenCallFilter::AnyGen && callee_is_gen(input, callee));
      let is_op = matches!(input.expr_resolved.get(&callee.0), Some(ResolvedExpr::Operation(_)));
      if (!is_op && mode_hit) || (filter == GenCallFilter::AnyGen && is_ctl_op) {
        return Some(id);
      }
      first_gen_call(input, body, callee, filter, depth + 1)
        .or_else(|| {
          args.iter().find_map(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              first_gen_call(input, body, *value, filter, depth + 1),
          })
        })
    },
    Expr::Block { statements, tail } => statements
      .iter()
      .find_map(|stmt| first_gen_stmt(input, body, stmt, filter, depth + 1))
      .or_else(|| tail.and_then(|tail| first_gen_call(input, body, tail, filter, depth + 1))),
    Expr::If { condition, then_branch, else_branch } => {
      let in_condition = match condition {
        IfCondition::Expr(c) => first_gen_call(input, body, c, filter, depth + 1),
        IfCondition::Let { value, .. } => first_gen_call(input, body, value, filter, depth + 1),
      };
      in_condition
        .or_else(|| first_gen_call(input, body, then_branch, filter, depth + 1))
        .or_else(|| else_branch.and_then(|e| first_gen_call(input, body, e, filter, depth + 1)))
    },
    Expr::Match { subject, arms } =>
      first_gen_call(input, body, subject, filter, depth + 1).or_else(|| {
        arms.iter().find_map(|arm| {
          arm.guard
            .and_then(|g| first_gen_call(input, body, g, filter, depth + 1))
            .or_else(|| first_gen_call(input, body, arm.body, filter, depth + 1))
        })
      }),
    Expr::Unsafe(inner) => first_gen_call(input, body, inner, filter, depth + 1),
    Expr::Handle { expr: handled, .. } => first_gen_call(input, body, handled, filter, depth + 1),
    Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
      first_gen_call(input, body, left, filter, depth + 1)
        .or_else(|| first_gen_call(input, body, right, filter, depth + 1)),
    Expr::Unary { arg, .. }
    | Expr::Try(arg)
    | Expr::Propagate(arg)
    | Expr::Await(arg)
    | Expr::Spread(arg) => first_gen_call(input, body, arg, filter, depth + 1),
    Expr::Return(value) =>
      value.and_then(|value| first_gen_call(input, body, value, filter, depth + 1)),
    Expr::Array(elements) | Expr::Tuple(elements) => elements
      .iter()
      .find_map(|e| first_gen_call(input, body, *e, filter, depth + 1)),
    Expr::Record { fields } => fields
      .iter()
      .find_map(|f| first_gen_call(input, body, f.value(), filter, depth + 1)),
    Expr::New { callee, args } =>
      first_gen_call(input, body, callee, filter, depth + 1).or_else(|| {
        args.iter()
          .find_map(|a| first_gen_call(input, body, *a, filter, depth + 1))
      }),
    Expr::Index { object, index } =>
      first_gen_call(input, body, object, filter, depth + 1)
        .or_else(|| first_gen_call(input, body, index, filter, depth + 1)),
    Expr::Member { object, .. } => first_gen_call(input, body, object, filter, depth + 1),
    Expr::Template { exprs, tag, .. } => tag
      .iter()
      .chain(exprs.iter())
      .find_map(|e| first_gen_call(input, body, *e, filter, depth + 1)),
    Expr::Range { start, end, .. } =>
      first_gen_call(input, body, start, filter, depth + 1)
        .or_else(|| first_gen_call(input, body, end, filter, depth + 1)),
    Expr::Jsx { tag, attributes, children } =>
      (matches!(tag, JsxTag::Component(c) if first_gen_call(input, body, c, filter, depth + 1).is_some())
        .then(|| match tag {
          JsxTag::Component(c) => first_gen_call(input, body, c, filter, depth + 1),
          _ => None,
        })
        .flatten())
      .or_else(|| {
        attributes
          .iter()
          .find_map(|a| first_gen_call(input, body, a.value(), filter, depth + 1))
      })
      .or_else(|| {
        children
          .iter()
          .find_map(|c| first_gen_call(input, body, *c, filter, depth + 1))
      }),
    Expr::Closure { .. }
    | Expr::Name(_)
    | Expr::Path(_)
    | Expr::StringLiteral(_)
    | Expr::NumberLiteral(_)
    | Expr::BooleanLiteral(_)
    | Expr::Break
    | Expr::Continue
    | Expr::ImportMeta
    | Expr::Unsupported { .. } => None,
  }
}

fn first_gen_stmt(
  input: &DriverInput<'_>,
  body: &Body,
  stmt: &HirStatement,
  filter: GenCallFilter,
  depth: usize,
) -> Option<ExprId> {
  match stmt {
    HirStatement::Let {
      init, else_block, ..
    } => first_gen_call(input, body, *init, filter, depth + 1)
      .or_else(|| else_block.and_then(|e| first_gen_call(input, body, e, filter, depth + 1))),
    HirStatement::Assign { target, value, .. } =>
      first_gen_call(input, body, *target, filter, depth + 1)
        .or_else(|| first_gen_call(input, body, *value, filter, depth + 1)),
    HirStatement::Expr(expr) => first_gen_call(input, body, *expr, filter, depth + 1),
    HirStatement::Return(value) =>
      value.and_then(|value| first_gen_call(input, body, value, filter, depth + 1)),
    HirStatement::For {
      iterable,
      body: loop_body,
      ..
    } => {
      let in_iterable = match iterable {
        togi_hir::ForIterable::Expr(e) => first_gen_call(input, body, *e, filter, depth + 1),
        togi_hir::ForIterable::Range { start, end, .. } =>
          first_gen_call(input, body, *start, filter, depth + 1)
            .or_else(|| first_gen_call(input, body, *end, filter, depth + 1)),
      };
      in_iterable.or_else(|| first_gen_call(input, body, *loop_body, filter, depth + 1))
    },
    HirStatement::While {
      condition,
      body: loop_body,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(c) => first_gen_call(input, body, *c, filter, depth + 1),
        IfCondition::Let { value, .. } => first_gen_call(input, body, *value, filter, depth + 1),
      };
      in_condition.or_else(|| first_gen_call(input, body, *loop_body, filter, depth + 1))
    },
    HirStatement::LocalFn { .. }
    | HirStatement::Break
    | HirStatement::Continue
    | HirStatement::Unsupported { .. } => None,
  }
}

/// The single handled call when `expr` is one generator-producing
/// call (through empty blocks and `unsafe`), as in the inline walk.
fn single_handled_call(input: &DriverInput<'_>, body: &Body, mut id: ExprId) -> Option<ExprId> {
  loop {
    match body.exprs.get(id.index()).cloned()? {
      Expr::Block { statements, tail } if statements.is_empty() => {
        id = tail?;
      },
      Expr::Unsafe(inner) => {
        id = inner;
      },
      Expr::Call { callee, args, .. } => {
        if !matches!(
          body.exprs.get(callee.index()),
          Some(Expr::Name(_) | Expr::Path(_))
        ) {
          return None;
        }
        if matches!(
          input.expr_resolved.get(&callee.0),
          Some(ResolvedExpr::Operation(_))
        ) {
          return None;
        }
        let mode = call_mode(input, id, callee);
        let is_gen = callee_is_gen(input, callee)
          || matches!(
            mode,
            Some(togi_types::ConcreteMode::Gen | togi_types::ConcreteMode::AsyncGen)
          );
        if !is_gen {
          return None;
        }
        let args_pure = args.iter().all(|arg| match arg {
          CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
            first_gen_call(input, body, *value, GenCallFilter::AnyGen, 0).is_none()
              && !expr_contains_await(body, *value, 0),
        });
        return args_pure.then_some(id);
      },
      _ => return None,
    }
  }
}

const fn clause_body_of(clause: &HandlerClause) -> ExprId {
  match clause {
    HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
  }
}

fn handle_is_async(
  input: &DriverInput<'_>,
  body: &Body,
  expr: ExprId,
  clauses: &[HandlerClause],
) -> bool {
  expr_contains_await(body, expr, 0)
    || first_gen_call(input, body, expr, GenCallFilter::Async, 0).is_some()
    || clauses.iter().any(|clause| {
      let clause_body = clause_body_of(clause);
      expr_contains_await(body, clause_body, 0)
        || first_gen_call(input, body, clause_body, GenCallFilter::Async, 0).is_some()
    })
}

/// Why the handle at `handle` needs the general driver, if it is
/// not inline (empty = inline loop). Resume reasons are reported
/// once per offending clause; context reasons once per handle.
/// Mirrors `handle_is_inline`'s checks and order.
#[must_use]
#[allow(
  clippy::too_many_lines,
  reason = "the same check order as handle_is_inline in one pass"
)]
pub fn handle_driver_needs(
  input: &DriverInput<'_>,
  handle: ExprId,
  expr: ExprId,
  clauses: &[HandlerClause],
) -> Vec<DriverNeed> {
  let body = input.body;
  let item = togi_hir::ItemId(0);
  let clause_effects = input
    .handle_effects
    .get(&handle.0)
    .cloned()
    .unwrap_or_default();
  let ctl_effects = input
    .ctl_handle_effects
    .get(&handle.0)
    .cloned()
    .unwrap_or_default();
  if ctl_effects.is_empty() {
    return Vec::new();
  }
  let make = |clause, at, reason| DriverNeed {
    item,
    handle,
    clause,
    at,
    reason,
  };
  let mut needs = Vec::new();
  let mut effects = clause_effects.iter();
  for clause in clauses {
    let HandlerClause::Operation {
      name,
      body: clause_body,
      ..
    } = clause
    else {
      continue;
    };
    let Some((effect, _)) = effects.next() else {
      continue;
    };
    let is_ctl = ctl_effects.iter().any(|(e, o)| e == effect && o == name);
    if is_ctl {
      let (class, other) = classify_clause_resume(
        body,
        *clause_body,
        input.handle_effects,
        input.ctl_handle_effects,
      );
      if class == ClauseResume::Other
        && let Some((reason, at)) = other
      {
        needs.push(make(Some(*clause_body), at, reason));
      }
    }
  }
  for clause in clauses {
    if let HandlerClause::Return {
      body: clause_body, ..
    } = clause
      && let Some(at) = return_clause_resume(
        body,
        *clause_body,
        input.handle_effects,
        input.ctl_handle_effects,
      )
    {
      needs.push(make(Some(*clause_body), at, DriverReason::ResumeInReturn));
    }
  }
  if !needs.is_empty() {
    return needs;
  }
  let ctx = &input.ctx;
  let is_async = handle_is_async(input, body, expr, clauses);
  if is_async && ctx.in_gen && !ctx.in_async_gen {
    return vec![make(None, handle, DriverReason::AsyncHandleInSyncGenerator)];
  }
  if single_handled_call(input, body, expr).is_none()
    && !is_async
    && let Some(at) = first_gen_call(input, body, expr, GenCallFilter::AsyncGenOnly, 0)
  {
    return vec![make(None, at, DriverReason::HandledCallsAsyncGenerator)];
  }
  let awaits = is_async
    || clauses
      .iter()
      .any(|clause| expr_contains_await(body, clause_body_of(clause), 0));
  if awaits
    && !ctx.in_async_gen
    && ctx.variant != togi_types::ConcreteMode::Async
    && ctx.has_fn_target
  {
    let at = if expr_contains_await(body, expr, 0) {
      expr
    } else {
      clauses
        .iter()
        .map(clause_body_of)
        .find(|clause_body| expr_contains_await(body, *clause_body, 0))
        .unwrap_or(handle)
    };
    return vec![make(None, at, DriverReason::AwaitWithoutAsyncContext)];
  }
  for clause in clauses {
    let clause_body = clause_body_of(clause);
    if !ctx.in_gen
      && !ctx.in_async_gen
      && let Some(at) = first_gen_call(input, body, clause_body, GenCallFilter::AnyGen, 0)
    {
      return vec![make(
        Some(clause_body),
        at,
        DriverReason::ClauseCallsGenerator,
      )];
    }
    if ctx.in_gen
      && !ctx.in_async_gen
      && let Some(at) = first_gen_call(input, body, clause_body, GenCallFilter::AsyncGenOnly, 0)
    {
      return vec![make(
        Some(clause_body),
        at,
        DriverReason::ClauseCallsAsyncGenerator,
      )];
    }
  }
  Vec::new()
}

/// Every non-inline `ctl` handle of one body at `ctx`.
#[must_use]
pub fn driver_needs_in_body(input: &DriverInput<'_>) -> Vec<DriverNeed> {
  let mut needs = Vec::new();
  for (index, expr) in input.body.exprs.iter().enumerate() {
    if let Expr::Handle {
      expr: handled,
      clauses,
    } = expr
    {
      let handle = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
      needs.extend(handle_driver_needs(input, handle, *handled, clauses));
    }
  }
  needs
}

/// Every non-inline `ctl` handle in `file`, with the context each
/// top-level item lowers in (a function's concrete mode; top-level
/// code is direct with no function target).
#[must_use]
pub fn ctl_driver_needs(db: &dyn Db, package: Package, file: SourceFile) -> Vec<DriverNeed> {
  let tree = togi_hir::module_item_tree(db, file);
  let mut needs = Vec::new();
  for item in &tree.items {
    if !matches!(
      item,
      togi_hir::Item::Function(_) | togi_hir::Item::TopLevel(_) | togi_hir::Item::ExportDefault(_)
    ) {
      continue;
    }
    let body_with = togi_hir::function_body_with_source_map(db, file, item.id());
    let body = &body_with.body;
    let types = togi_types::infer_body(db, package, file, item.id());
    let resolved = togi_hir::resolve_body(db, package, file, item.id());
    let expr_resolved: BTreeMap<u32, ResolvedExpr> = resolved
      .exprs
      .iter()
      .map(|(id, r)| (id.0, r.clone()))
      .collect();
    let expr_types: BTreeMap<u32, togi_types::Type> = types
      .expr_types
      .iter()
      .map(|(id, ty)| (id.0, ty.clone()))
      .collect();
    let call_conventions: BTreeMap<u32, togi_types::FnConvention> = types
      .call_conventions
      .iter()
      .map(|(id, c)| (id.0, *c))
      .collect();
    let value_conventions: BTreeMap<u32, togi_types::ValueConvention> = types
      .value_conventions
      .iter()
      .map(|(id, c)| (id.0, *c))
      .collect();
    let handle_effects: BTreeMap<u32, Vec<(String, String)>> = types
      .handle_effects
      .iter()
      .map(|(id, e)| (id.0, e.clone()))
      .collect();
    let ctl_handle_effects: BTreeMap<u32, Vec<(String, String)>> = types
      .ctl_handle_effects
      .iter()
      .map(|(id, e)| (id.0, e.clone()))
      .collect();
    let mut ctl_effect_decls: BTreeSet<togi_types::DeclKey> = BTreeSet::new();
    for ty in expr_types.values() {
      if let Some(row) = ty.effect_row() {
        for app in &row.effects {
          if togi_types::effect_has_ctl(db, package, &app.decl) {
            ctl_effect_decls.insert(app.decl.clone());
          }
        }
      }
    }
    for resolved_expr in expr_resolved.values() {
      if let ResolvedExpr::Operation(target) = resolved_expr
        && target.ctl
      {
        ctl_effect_decls.insert(togi_types::DeclKey::new(
          target.module.clone(),
          target.effect.clone(),
        ));
      }
    }
    let ctx = match item {
      togi_hir::Item::Function(_) => {
        let row = togi_types::fn_effect_row(db, package, file, item.id());
        let variant = crate::concrete_of_row(db, package, &row);
        DriverContext {
          in_gen: variant.is_ctl(),
          in_async_gen: variant == togi_types::ConcreteMode::AsyncGen,
          variant,
          has_fn_target: true,
        }
      },
      _ => DriverContext {
        in_gen: false,
        in_async_gen: false,
        variant: togi_types::ConcreteMode::Direct,
        has_fn_target: false,
      },
    };
    let input = DriverInput {
      body,
      expr_resolved: &expr_resolved,
      expr_types: &expr_types,
      call_conventions: &call_conventions,
      value_conventions: &value_conventions,
      ctl_effect_decls: &ctl_effect_decls,
      poly_callees: &BTreeSet::new(),
      handle_effects: &handle_effects,
      ctl_handle_effects: &ctl_handle_effects,
      ctx,
    };
    let mut body_needs = driver_needs_in_body(&input);
    for need in &mut body_needs {
      need.item = item.id();
    }
    needs.extend(body_needs);
  }
  needs
}
