use std::collections::{BTreeMap, BTreeSet};

use togi_hir::{
  self,
  Body,
  CallArg,
  Expr,
  ExprId,
  ForIterable,
  IfCondition,
  JsxTag,
  PatternId,
  ResolvedPattern,
  Statement as HirStatement,
};

use crate::{emitter::Emitter, patterns::pattern_binds};

#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the assignment walk"
)]
pub fn assigns_in_expr(body: &Body, id: ExprId, name: &str, depth: usize) -> bool {
  if depth > 512 {
    return false;
  }
  let Some(expr) = body.exprs.get(id.index()) else {
    return false;
  };
  match expr {
    Expr::Block { statements, tail } =>
      statements
        .iter()
        .any(|stmt| assigns_in_stmt(body, stmt, name, depth + 1))
        || tail.is_some_and(|tail| assigns_in_expr(body, tail, name, depth + 1)),
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(condition) => assigns_in_expr(body, *condition, name, depth + 1),
        IfCondition::Let { value, .. } => assigns_in_expr(body, *value, name, depth + 1),
      };
      in_condition
        || assigns_in_expr(body, *then_branch, name, depth + 1)
        || else_branch.is_some_and(|else_id| assigns_in_expr(body, else_id, name, depth + 1))
    },
    Expr::Match { subject, arms } =>
      assigns_in_expr(body, *subject, name, depth + 1)
        || arms.iter().any(|arm| {
          arm
            .guard
            .is_some_and(|guard| assigns_in_expr(body, guard, name, depth + 1))
            || assigns_in_expr(body, arm.body, name, depth + 1)
        }),
    Expr::Closure { body: inner, .. } | Expr::Unsafe(inner) =>
      assigns_in_expr(body, *inner, name, depth + 1),
    Expr::Handle { expr, clauses } =>
      assigns_in_expr(body, *expr, name, depth + 1)
        || clauses.iter().any(|clause| {
          let body_id = match clause {
            togi_hir::HandlerClause::Operation { body, .. }
            | togi_hir::HandlerClause::Return { body, .. } => *body,
          };
          assigns_in_expr(body, body_id, name, depth + 1)
        }),
    Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
      assigns_in_expr(body, *left, name, depth + 1)
        || assigns_in_expr(body, *right, name, depth + 1),
    Expr::Unary { arg, .. }
    | Expr::Try(arg)
    | Expr::Propagate(arg)
    | Expr::Await(arg)
    | Expr::Spread(arg) => assigns_in_expr(body, *arg, name, depth + 1),
    Expr::Return(value) => value.is_some_and(|value| assigns_in_expr(body, value, name, depth + 1)),
    Expr::Array(elements) | Expr::Tuple(elements) => elements
      .iter()
      .any(|e| assigns_in_expr(body, *e, name, depth + 1)),
    Expr::Record { fields } => fields
      .iter()
      .any(|f| assigns_in_expr(body, f.value(), name, depth + 1)),
    Expr::Jsx {
      tag,
      attributes,
      children,
    } =>
      matches!(tag, JsxTag::Component(component) if assigns_in_expr(body, *component, name, depth + 1))
        || attributes
          .iter()
          .any(|a| assigns_in_expr(body, a.value(), name, depth + 1))
        || children
          .iter()
          .any(|e| assigns_in_expr(body, *e, name, depth + 1)),
    Expr::Template { exprs, tag, .. } => tag
      .iter()
      .chain(exprs.iter())
      .any(|e| assigns_in_expr(body, *e, name, depth + 1)),
    Expr::Range { start, end, .. } =>
      assigns_in_expr(body, *start, name, depth + 1) || assigns_in_expr(body, *end, name, depth + 1),
    Expr::New { callee, args } =>
      assigns_in_expr(body, *callee, name, depth + 1)
        || args
          .iter()
          .any(|a| assigns_in_expr(body, *a, name, depth + 1)),
    Expr::Call { callee, args, .. } =>
      assigns_in_expr(body, *callee, name, depth + 1)
        || args.iter().any(|arg| match arg {
          CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
            assigns_in_expr(body, *value, name, depth + 1),
        }),
    Expr::Index { object, index } =>
      assigns_in_expr(body, *object, name, depth + 1)
        || assigns_in_expr(body, *index, name, depth + 1),
    Expr::Member { object, .. } => assigns_in_expr(body, *object, name, depth + 1),
    Expr::Name(_)
    | Expr::Path(_)
    | Expr::StringLiteral(_)
    | Expr::NumberLiteral(_)
    | Expr::BooleanLiteral(_)
    | Expr::Break
    | Expr::Continue
    | Expr::ImportMeta
    | Expr::Unsupported { .. } => false,
  }
}
pub fn assigns_in_stmt(body: &Body, stmt: &HirStatement, name: &str, depth: usize) -> bool {
  if depth > 512 {
    return false;
  }
  match stmt {
    HirStatement::Assign { target, value, .. } => {
      let is_name = matches!(
        body.exprs.get(target.index()),
        Some(Expr::Name(target_name)) if target_name == name
      );
      is_name || assigns_in_expr(body, *value, name, depth + 1)
    },
    HirStatement::Let {
      init, else_block, ..
    } =>
      assigns_in_expr(body, *init, name, depth + 1)
        || else_block.is_some_and(|else_id| assigns_in_expr(body, else_id, name, depth + 1)),
    HirStatement::Expr(expr) => assigns_in_expr(body, *expr, name, depth + 1),
    HirStatement::Return(value) =>
      value.is_some_and(|value| assigns_in_expr(body, value, name, depth + 1)),
    HirStatement::For {
      pattern: _,
      iterable,
      body: loop_body,
    } => {
      let in_iterable = match iterable {
        ForIterable::Expr(iterable) => assigns_in_expr(body, *iterable, name, depth + 1),
        ForIterable::Range { start, end, .. } =>
          assigns_in_expr(body, *start, name, depth + 1)
            || assigns_in_expr(body, *end, name, depth + 1),
      };
      in_iterable || assigns_in_expr(body, *loop_body, name, depth + 1)
    },
    HirStatement::While {
      condition,
      body: loop_body,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(condition) => assigns_in_expr(body, *condition, name, depth + 1),
        IfCondition::Let { value, .. } => assigns_in_expr(body, *value, name, depth + 1),
      };
      in_condition || assigns_in_expr(body, *loop_body, name, depth + 1)
    },
    HirStatement::LocalFn { .. }
    | HirStatement::Break
    | HirStatement::Continue
    | HirStatement::Unsupported { .. } => false,
  }
}

/// Whether `id` contains an `.await` of its own — nested closures do
/// not count, since an await inside a closure makes only that closure
/// `async`. Decides the `async` marker on `fn`s and closures (ADR-0007:
/// a function whose own body awaits is emitted `async`).
pub fn expr_contains_await(body: &Body, id: ExprId, depth: usize) -> bool {
  if depth > 512 {
    return false;
  }
  let Some(expr) = body.exprs.get(id.index()) else {
    return false;
  };
  match expr {
    Expr::Await(_) => true,
    Expr::Block { statements, tail } =>
      statements
        .iter()
        .any(|stmt| stmt_contains_await(body, stmt, depth + 1))
        || tail.is_some_and(|tail| expr_contains_await(body, tail, depth + 1)),
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(condition) => expr_contains_await(body, *condition, depth + 1),
        IfCondition::Let { value, .. } => expr_contains_await(body, *value, depth + 1),
      };
      in_condition
        || expr_contains_await(body, *then_branch, depth + 1)
        || else_branch.is_some_and(|else_id| expr_contains_await(body, else_id, depth + 1))
    },
    Expr::Match { subject, arms } =>
      expr_contains_await(body, *subject, depth + 1)
        || arms.iter().any(|arm| {
          arm
            .guard
            .is_some_and(|guard| expr_contains_await(body, guard, depth + 1))
            || expr_contains_await(body, arm.body, depth + 1)
        }),
    Expr::Unsafe(inner) => expr_contains_await(body, *inner, depth + 1),
    Expr::Handle { expr, clauses } =>
      expr_contains_await(body, *expr, depth + 1)
        || clauses.iter().any(|clause| {
          let clause_body = match clause {
            togi_hir::HandlerClause::Operation { body, .. }
            | togi_hir::HandlerClause::Return { body, .. } => *body,
          };
          expr_contains_await(body, clause_body, depth + 1)
        }),
    Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
      expr_contains_await(body, *left, depth + 1) || expr_contains_await(body, *right, depth + 1),
    Expr::Unary { arg, .. } | Expr::Try(arg) | Expr::Propagate(arg) | Expr::Spread(arg) =>
      expr_contains_await(body, *arg, depth + 1),
    Expr::Return(value) => value.is_some_and(|value| expr_contains_await(body, value, depth + 1)),
    Expr::Array(elements) | Expr::Tuple(elements) => elements
      .iter()
      .any(|e| expr_contains_await(body, *e, depth + 1)),
    Expr::Record { fields } => fields
      .iter()
      .any(|f| expr_contains_await(body, f.value(), depth + 1)),
    Expr::Jsx {
      tag,
      attributes,
      children,
    } =>
      matches!(tag, JsxTag::Component(component) if expr_contains_await(body, *component, depth + 1))
        || attributes
          .iter()
          .any(|a| expr_contains_await(body, a.value(), depth + 1))
        || children
          .iter()
          .any(|e| expr_contains_await(body, *e, depth + 1)),
    Expr::Template { exprs, tag, .. } => tag
      .iter()
      .chain(exprs.iter())
      .any(|e| expr_contains_await(body, *e, depth + 1)),
    Expr::Range { start, end, .. } =>
      expr_contains_await(body, *start, depth + 1) || expr_contains_await(body, *end, depth + 1),
    Expr::New { callee, args } =>
      expr_contains_await(body, *callee, depth + 1)
        || args
          .iter()
          .any(|a| expr_contains_await(body, *a, depth + 1)),
    Expr::Call { callee, args, .. } =>
      expr_contains_await(body, *callee, depth + 1)
        || args.iter().any(|arg| match arg {
          CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
            expr_contains_await(body, *value, depth + 1),
        }),
    Expr::Index { object, index } =>
      expr_contains_await(body, *object, depth + 1) || expr_contains_await(body, *index, depth + 1),
    Expr::Member { object, .. } => expr_contains_await(body, *object, depth + 1),
    Expr::Closure { .. }
    | Expr::Name(_)
    | Expr::Path(_)
    | Expr::StringLiteral(_)
    | Expr::NumberLiteral(_)
    | Expr::BooleanLiteral(_)
    | Expr::Break
    | Expr::Continue
    | Expr::ImportMeta
    | Expr::Unsupported { .. } => false,
  }
}

pub fn stmt_contains_await(body: &Body, stmt: &HirStatement, depth: usize) -> bool {
  if depth > 512 {
    return false;
  }
  match stmt {
    HirStatement::Let {
      init, else_block, ..
    } =>
      expr_contains_await(body, *init, depth + 1)
        || else_block.is_some_and(|else_id| expr_contains_await(body, else_id, depth + 1)),
    HirStatement::Assign { target, value, .. } =>
      expr_contains_await(body, *target, depth + 1) || expr_contains_await(body, *value, depth + 1),
    HirStatement::Expr(expr) => expr_contains_await(body, *expr, depth + 1),
    HirStatement::Return(value) =>
      value.is_some_and(|value| expr_contains_await(body, value, depth + 1)),
    HirStatement::For {
      iterable,
      body: loop_body,
      ..
    } => {
      let in_iterable = match iterable {
        ForIterable::Expr(iterable) => expr_contains_await(body, *iterable, depth + 1),
        ForIterable::Range { start, end, .. } =>
          expr_contains_await(body, *start, depth + 1) || expr_contains_await(body, *end, depth + 1),
      };
      in_iterable || expr_contains_await(body, *loop_body, depth + 1)
    },
    HirStatement::While {
      condition,
      body: loop_body,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(condition) => expr_contains_await(body, *condition, depth + 1),
        IfCondition::Let { value, .. } => expr_contains_await(body, *value, depth + 1),
      };
      in_condition || expr_contains_await(body, *loop_body, depth + 1)
    },
    HirStatement::LocalFn { .. }
    | HirStatement::Break
    | HirStatement::Continue
    | HirStatement::Unsupported { .. } => false,
  }
}

/// Whether a `fn` body's own statements or tail contain an `.await`.
pub fn body_contains_await(body: &Body) -> bool {
  body
    .statements
    .iter()
    .any(|stmt| stmt_contains_await(body, stmt, 0))
    || body
      .tail
      .is_some_and(|tail| expr_contains_await(body, tail, 0))
}

impl Emitter<'_> {
  /// Whether `let <name> = <init>` may assign `name` directly (see
  /// the `Bind` arm of `lower_let_into`): the initializer reaches a
  /// `match` (through blocks/`unsafe`), `name` would bind without
  /// renaming, and nothing inside the initializer binds `name` in a
  /// scope flattened into the enclosing JavaScript block.
  pub fn direct_match_let_target(&self, body: &Body, init: ExprId, name: &str) -> bool {
    fn reaches_match(body: &Body, id: ExprId, depth: usize) -> bool {
      if depth > 512 {
        return false;
      }
      match body.exprs.get(id.index()) {
        Some(Expr::Match { .. }) => true,
        Some(Expr::Block { tail, .. }) =>
          tail.is_some_and(|tail| reaches_match(body, tail, depth + 1)),
        Some(Expr::Unsafe(inner)) => reaches_match(body, *inner, depth + 1),
        _ => false,
      }
    }
    if !reaches_match(body, init, 0) {
      return false;
    }
    let shadowed = self
      .scopes
      .iter()
      .rev()
      .skip(1)
      .any(|scope| scope.map.get(name).is_some_and(|js| js == name));
    let mut taken_names: BTreeSet<String> = BTreeSet::new();
    for scope in self.scopes.iter().rev() {
      taken_names.extend(scope.js_names.iter().cloned());
      if scope.js_block {
        break;
      }
    }
    !taken_names.contains(name) && !shadowed && !self.expr_binds_name(body, init, name, 0)
  }

  /// Whether `pattern` binds `name`.
  pub fn pattern_binds_name(&self, body: &Body, pattern: PatternId, name: &str) -> bool {
    let classified: BTreeMap<PatternId, ResolvedPattern> = self
      .pattern_resolved
      .iter()
      .map(|(index, resolved)| (PatternId(*index), resolved.clone()))
      .collect();
    let mut binds = Vec::new();
    pattern_binds(body, pattern, &classified, &mut binds, 0);
    binds.iter().any(|(bound, _)| bound == name)
  }

  /// Whether lowering `id` binds `name` anywhere nested (pattern or
  /// `let` bindings, closure parameters, local `fn`s) — a
  /// conservative scan for `direct_match_let_target`.
  pub fn expr_binds_name(&self, body: &Body, id: ExprId, name: &str, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    match body.exprs.get(id.index()) {
      Some(Expr::Block { statements, tail }) =>
        statements
          .iter()
          .any(|stmt| self.stmt_binds_name(body, stmt, name, depth + 1))
          || tail.is_some_and(|tail| self.expr_binds_name(body, tail, name, depth + 1)),
      Some(Expr::If {
        condition,
        then_branch,
        else_branch,
      }) => {
        let in_condition = match condition {
          IfCondition::Expr(condition) => self.expr_binds_name(body, *condition, name, depth + 1),
          IfCondition::Let { pattern, value } =>
            self.pattern_binds_name(body, *pattern, name)
              || self.expr_binds_name(body, *value, name, depth + 1),
        };
        in_condition
          || self.expr_binds_name(body, *then_branch, name, depth + 1)
          || else_branch.is_some_and(|else_id| self.expr_binds_name(body, else_id, name, depth + 1))
      },
      Some(Expr::Match { subject, arms }) =>
        self.expr_binds_name(body, *subject, name, depth + 1)
          || arms.iter().any(|arm| {
            self.pattern_binds_name(body, arm.pattern, name)
              || arm
                .guard
                .is_some_and(|guard| self.expr_binds_name(body, guard, name, depth + 1))
              || self.expr_binds_name(body, arm.body, name, depth + 1)
          }),
      Some(Expr::Closure {
        params,
        body: inner,
        ..
      }) =>
        params.iter().any(|param| {
          param.name == name
            || param
              .pattern
              .is_some_and(|pattern| self.pattern_binds_name(body, pattern, name))
        }) || self.expr_binds_name(body, *inner, name, depth + 1),
      Some(Expr::Unsafe(inner)) => self.expr_binds_name(body, *inner, name, depth + 1),
      Some(Expr::Binary { left, right, .. } | Expr::Pipe { left, right }) =>
        self.expr_binds_name(body, *left, name, depth + 1)
          || self.expr_binds_name(body, *right, name, depth + 1),
      Some(
        Expr::Unary { arg, .. }
        | Expr::Try(arg)
        | Expr::Propagate(arg)
        | Expr::Await(arg)
        | Expr::Spread(arg),
      ) => self.expr_binds_name(body, *arg, name, depth + 1),
      Some(Expr::Return(value)) =>
        value.is_some_and(|value| self.expr_binds_name(body, value, name, depth + 1)),
      Some(Expr::Array(elements) | Expr::Tuple(elements)) => elements
        .iter()
        .any(|e| self.expr_binds_name(body, *e, name, depth + 1)),
      Some(Expr::Record { fields }) => fields
        .iter()
        .any(|f| self.expr_binds_name(body, f.value(), name, depth + 1)),
      Some(Expr::Jsx {
        tag,
        attributes,
        children,
      }) =>
        matches!(tag, JsxTag::Component(component) if self.expr_binds_name(body, *component, name, depth + 1))
          || attributes
            .iter()
            .any(|a| self.expr_binds_name(body, a.value(), name, depth + 1))
          || children
            .iter()
            .any(|e| self.expr_binds_name(body, *e, name, depth + 1)),
      Some(Expr::Template { exprs, tag, .. }) => tag
        .iter()
        .chain(exprs.iter())
        .any(|e| self.expr_binds_name(body, *e, name, depth + 1)),
      Some(Expr::Range { start, end, .. }) =>
        self.expr_binds_name(body, *start, name, depth + 1)
          || self.expr_binds_name(body, *end, name, depth + 1),
      Some(Expr::New { callee, args }) =>
        self.expr_binds_name(body, *callee, name, depth + 1)
          || args
            .iter()
            .any(|a| self.expr_binds_name(body, *a, name, depth + 1)),
      Some(Expr::Call { callee, args, .. }) =>
        self.expr_binds_name(body, *callee, name, depth + 1)
          || args.iter().any(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              self.expr_binds_name(body, *value, name, depth + 1),
          }),
      Some(Expr::Index { object, index }) =>
        self.expr_binds_name(body, *object, name, depth + 1)
          || self.expr_binds_name(body, *index, name, depth + 1),
      Some(Expr::Member { object, .. }) => self.expr_binds_name(body, *object, name, depth + 1),
      _ => false,
    }
  }

  pub fn stmt_binds_name(
    &self,
    body: &Body,
    stmt: &HirStatement,
    name: &str,
    depth: usize,
  ) -> bool {
    if depth > 512 {
      return false;
    }
    match stmt {
      HirStatement::Let {
        pattern,
        init,
        else_block,
        ..
      } =>
        self.pattern_binds_name(body, *pattern, name)
          || self.expr_binds_name(body, *init, name, depth + 1)
          || else_block.is_some_and(|id| self.expr_binds_name(body, id, name, depth + 1)),
      HirStatement::Assign { target, value, .. } =>
        self.expr_binds_name(body, *target, name, depth + 1)
          || self.expr_binds_name(body, *value, name, depth + 1),
      HirStatement::Expr(expr) => self.expr_binds_name(body, *expr, name, depth + 1),
      HirStatement::Return(value) =>
        value.is_some_and(|value| self.expr_binds_name(body, value, name, depth + 1)),
      HirStatement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        let in_iterable = match iterable {
          ForIterable::Expr(iterable) => self.expr_binds_name(body, *iterable, name, depth + 1),
          ForIterable::Range { start, end, .. } =>
            self.expr_binds_name(body, *start, name, depth + 1)
              || self.expr_binds_name(body, *end, name, depth + 1),
        };
        self.pattern_binds_name(body, *pattern, name)
          || in_iterable
          || self.expr_binds_name(body, *loop_body, name, depth + 1)
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) => self.expr_binds_name(body, *condition, name, depth + 1),
          IfCondition::Let { pattern, value } =>
            self.pattern_binds_name(body, *pattern, name)
              || self.expr_binds_name(body, *value, name, depth + 1),
        };
        in_condition || self.expr_binds_name(body, *loop_body, name, depth + 1)
      },
      HirStatement::LocalFn {
        name: fn_name,
        definition,
      } => fn_name == name || self.expr_binds_name(body, *definition, name, depth + 1),
      HirStatement::Break | HirStatement::Continue | HirStatement::Unsupported { .. } => false,
    }
  }

  /// Whether `root` (a loop body) assigns to `name` anywhere nested.
  pub fn body_assigns_to(body: &Body, root: ExprId, name: &str, depth: usize) -> bool {
    assigns_in_expr(body, root, name, depth)
  }
}
