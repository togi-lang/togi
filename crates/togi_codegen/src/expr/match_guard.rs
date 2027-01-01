use oxc_ast::ast::{Expression, Statement};
use togi_hir::{
  self,
  ArrayPatternElement,
  BinaryOp,
  Body,
  BodySourceMap,
  CallArg,
  Expr,
  ExprId,
  IfCondition,
  JsxTag,
  MatchArm,
  Pattern,
  PatternId,
  ResolvedPattern,
  Statement as HirStatement,
};

use crate::emitter::Emitter;

impl<'a> Emitter<'a> {
  /// Whether `id` contains an `==`/`!=` on an operand mentioning one
  /// of `names` (see `guard_bind_paths`).
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, each recursing into sub-expressions"
  )]
  pub fn guard_equality_on(body: &Body, id: ExprId, names: &[String], depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return false;
    };
    match expr.clone() {
      Expr::Binary { op, left, right } =>
        (matches!(op, BinaryOp::Equal | BinaryOp::NotEqual)
          && (Self::expr_mentions(body, left, names, 0)
            || Self::expr_mentions(body, right, names, 0)))
          || Self::guard_equality_on(body, left, names, depth + 1)
          || Self::guard_equality_on(body, right, names, depth + 1),
      Expr::Block { statements, tail } =>
        statements.iter().any(|stmt| match stmt {
          HirStatement::Let {
            init, else_block, ..
          } =>
            Self::guard_equality_on(body, *init, names, depth + 1)
              || else_block.is_some_and(|id| Self::guard_equality_on(body, id, names, depth + 1)),
          HirStatement::Assign { value, .. } =>
            Self::guard_equality_on(body, *value, names, depth + 1),
          HirStatement::Expr(expr) | HirStatement::Return(Some(expr)) =>
            Self::guard_equality_on(body, *expr, names, depth + 1),
          _ => false,
        }) || tail.is_some_and(|tail| Self::guard_equality_on(body, tail, names, depth + 1)),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) =>
            Self::guard_equality_on(body, condition, names, depth + 1),
          IfCondition::Let { value, .. } => Self::guard_equality_on(body, value, names, depth + 1),
        };
        in_condition
          || Self::guard_equality_on(body, then_branch, names, depth + 1)
          || else_branch.is_some_and(|id| Self::guard_equality_on(body, id, names, depth + 1))
      },
      Expr::Match { subject, arms } =>
        Self::guard_equality_on(body, subject, names, depth + 1)
          || arms.iter().any(|arm| {
            arm
              .guard
              .is_some_and(|guard| Self::guard_equality_on(body, guard, names, depth + 1))
              || Self::guard_equality_on(body, arm.body, names, depth + 1)
          }),
      Expr::Closure { body: inner, .. } | Expr::Unsafe(inner) =>
        Self::guard_equality_on(body, inner, names, depth + 1),
      Expr::Pipe { left, right } =>
        Self::guard_equality_on(body, left, names, depth + 1)
          || Self::guard_equality_on(body, right, names, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => Self::guard_equality_on(body, arg, names, depth + 1),
      Expr::Return(value) =>
        value.is_some_and(|value| Self::guard_equality_on(body, value, names, depth + 1)),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| Self::guard_equality_on(body, *e, names, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| Self::guard_equality_on(body, f.value(), names, depth + 1)),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, JsxTag::Component(component) if Self::guard_equality_on(body, component, names, depth + 1))
          || attributes
            .iter()
            .any(|a| Self::guard_equality_on(body, a.value(), names, depth + 1))
          || children
            .iter()
            .any(|e| Self::guard_equality_on(body, *e, names, depth + 1)),
      Expr::Template { exprs, .. } => exprs
        .iter()
        .any(|e| Self::guard_equality_on(body, *e, names, depth + 1)),
      Expr::Range { start, end, .. } =>
        Self::guard_equality_on(body, start, names, depth + 1)
          || Self::guard_equality_on(body, end, names, depth + 1),
      Expr::New { callee, args } =>
        Self::guard_equality_on(body, callee, names, depth + 1)
          || args
            .iter()
            .any(|a| Self::guard_equality_on(body, *a, names, depth + 1)),
      Expr::Call { callee, args, .. } =>
        Self::guard_equality_on(body, callee, names, depth + 1)
          || args.iter().any(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              Self::guard_equality_on(body, *value, names, depth + 1),
          }),
      Expr::Index { object, index } =>
        Self::guard_equality_on(body, object, names, depth + 1)
          || Self::guard_equality_on(body, index, names, depth + 1),
      Expr::Member { object, .. } => Self::guard_equality_on(body, object, names, depth + 1),
      Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. }
      | Expr::Handle { .. } => false,
    }
  }

  /// Whether `id` mentions any of `names` as a bare name.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, each recursing into sub-expressions"
  )]
  pub fn expr_mentions(body: &Body, id: ExprId, names: &[String], depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return false;
    };
    match expr {
      Expr::Name(name) => names.iter().any(|candidate| candidate == name),
      Expr::Block { statements, tail } =>
        statements.iter().any(|stmt| match stmt {
          HirStatement::Let {
            init, else_block, ..
          } =>
            Self::expr_mentions(body, *init, names, depth + 1)
              || else_block.is_some_and(|id| Self::expr_mentions(body, id, names, depth + 1)),
          HirStatement::Assign { target, value, .. } =>
            Self::expr_mentions(body, *target, names, depth + 1)
              || Self::expr_mentions(body, *value, names, depth + 1),
          HirStatement::Expr(expr) | HirStatement::Return(Some(expr)) =>
            Self::expr_mentions(body, *expr, names, depth + 1),
          _ => false,
        }) || tail.is_some_and(|tail| Self::expr_mentions(body, tail, names, depth + 1)),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) => Self::expr_mentions(body, *condition, names, depth + 1),
          IfCondition::Let { value, .. } => Self::expr_mentions(body, *value, names, depth + 1),
        };
        in_condition
          || Self::expr_mentions(body, *then_branch, names, depth + 1)
          || else_branch.is_some_and(|else_id| Self::expr_mentions(body, else_id, names, depth + 1))
      },
      Expr::Match { subject, arms } =>
        Self::expr_mentions(body, *subject, names, depth + 1)
          || arms.iter().any(|arm| {
            arm
              .guard
              .is_some_and(|guard| Self::expr_mentions(body, guard, names, depth + 1))
              || Self::expr_mentions(body, arm.body, names, depth + 1)
          }),
      Expr::Closure { body: inner, .. } | Expr::Unsafe(inner) =>
        Self::expr_mentions(body, *inner, names, depth + 1),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        Self::expr_mentions(body, *left, names, depth + 1)
          || Self::expr_mentions(body, *right, names, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => Self::expr_mentions(body, *arg, names, depth + 1),
      Expr::Return(value) =>
        value.is_some_and(|value| Self::expr_mentions(body, value, names, depth + 1)),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| Self::expr_mentions(body, *e, names, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| Self::expr_mentions(body, f.value(), names, depth + 1)),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, JsxTag::Component(component) if Self::expr_mentions(body, *component, names, depth + 1))
          || attributes
            .iter()
            .any(|a| Self::expr_mentions(body, a.value(), names, depth + 1))
          || children
            .iter()
            .any(|e| Self::expr_mentions(body, *e, names, depth + 1)),
      Expr::Template { exprs, .. } => exprs
        .iter()
        .any(|e| Self::expr_mentions(body, *e, names, depth + 1)),
      Expr::Range { start, end, .. } =>
        Self::expr_mentions(body, *start, names, depth + 1)
          || Self::expr_mentions(body, *end, names, depth + 1),
      Expr::New { callee, args } =>
        Self::expr_mentions(body, *callee, names, depth + 1)
          || args
            .iter()
            .any(|a| Self::expr_mentions(body, *a, names, depth + 1)),
      Expr::Call { callee, args, .. } =>
        Self::expr_mentions(body, *callee, names, depth + 1)
          || args.iter().any(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              Self::expr_mentions(body, *value, names, depth + 1),
          }),
      Expr::Index { object, index } =>
        Self::expr_mentions(body, *object, names, depth + 1)
          || Self::expr_mentions(body, *index, names, depth + 1),
      Expr::Member { object, .. } => Self::expr_mentions(body, *object, names, depth + 1),
      Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. }
      | Expr::Handle { .. } => false,
    }
  }

  /// Lowers a guard with its arm bindings substituted by their access
  /// paths (see `guard_paths`), returning the guard expression.
  /// Statements a flattening guard hoists (not expected for the pure
  /// guards `guard_bind_paths` admits) land in `hoisted`.
  pub fn lower_guard_folded(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    arm: &MatchArm,
    subject_temp: &str,
    hoisted: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let guard = arm.guard?;
    let mut paths = self.guard_bind_paths(body, arm)?;
    for (base, _) in paths.values_mut() {
      subject_temp.clone_into(base);
    }
    let saved_paths = std::mem::replace(&mut self.guard_paths, paths);
    let saved_depth = self.guard_depth;
    self.guard_depth = self.scopes.len();
    let expr = self.lower_expr(body, map, guard, hoisted);
    self.guard_paths = saved_paths;
    self.guard_depth = saved_depth;
    Some(expr)
  }

  /// Whether any or-pattern appears in `pattern`.
  pub fn pattern_contains_or(&self, body: &Body, pattern: PatternId, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    match body.pattern(pattern).clone() {
      Pattern::Or(_) => true,
      Pattern::Tuple(elements) => elements
        .into_iter()
        .any(|element| self.pattern_contains_or(body, element, depth + 1)),
      Pattern::Array(elements) => elements.into_iter().any(|element| match element {
        ArrayPatternElement::Pattern(sub) | ArrayPatternElement::Rest(Some(sub)) =>
          self.pattern_contains_or(body, sub, depth + 1),
        ArrayPatternElement::Rest(None) => false,
      }),
      Pattern::Record { fields, .. } => fields
        .into_iter()
        .any(|field| self.pattern_contains_or(body, field.pattern, depth + 1)),
      Pattern::Identifier { .. } => {
        if let Some(ResolvedPattern::Constructor(info)) = self.resolved_pattern(pattern).cloned() {
          info
            .fields
            .iter()
            .any(|field| self.pattern_contains_or(body, field.pattern, depth + 1))
        } else {
          false
        }
      },
      Pattern::PathVariant { fields, .. } => {
        if let Some(ResolvedPattern::Constructor(info)) = self.resolved_pattern(pattern).cloned() {
          info
            .fields
            .iter()
            .any(|field| self.pattern_contains_or(body, field.pattern, depth + 1))
        } else {
          fields
            .into_iter()
            .any(|field| self.pattern_contains_or(body, field.pattern, depth + 1))
        }
      },
      Pattern::Bind { .. }
      | Pattern::Wildcard
      | Pattern::Rest
      | Pattern::Literal(_)
      | Pattern::Range { .. }
      | Pattern::Unsupported { .. } => false,
    }
  }

  /// Whether `pattern` only binds (or ignores) sub-values — no test
  /// beyond the discriminant a `switch` arm already matched on:
  /// bindings, wildcards, tuples and records of those. Array
  /// patterns (length test), literals, nested constructors and type
  /// tests disqualify.
  pub fn pattern_bind_only(&self, body: &Body, pattern: PatternId, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    match body.pattern(pattern).clone() {
      Pattern::Bind { .. } | Pattern::Wildcard | Pattern::Rest => true,
      Pattern::Identifier { .. } => !self.pattern_is_ctor(pattern),
      Pattern::Tuple(elements) => elements
        .into_iter()
        .all(|element| self.pattern_bind_only(body, element, depth + 1)),
      Pattern::Record { fields, .. } => fields
        .into_iter()
        .all(|field| self.pattern_bind_only(body, field.pattern, depth + 1)),
      Pattern::Array(_)
      | Pattern::Or(_)
      | Pattern::Range { .. }
      | Pattern::Literal(_)
      | Pattern::PathVariant { .. }
      | Pattern::Unsupported { .. } => false,
    }
  }
}
