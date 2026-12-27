use togi_hir::{ArrayPatternElement, Body, Expr, ExprId, Pattern, PatternId, Statement};
use togi_types::TypeData;

use super::{Interaction, InteractionKind, ModuleChecker};

impl ModuleChecker<'_> {
  pub(super) fn collect_interactions(&mut self) {
    let mut found: Vec<Interaction> = Vec::new();
    for index in 0 .. self.contexts.len() {
      self.collect_in_context(index, &mut found);
    }
    self.interactions = found;
  }

  pub(super) fn collect_in_context(&mut self, index: usize, found: &mut Vec<Interaction>) {
    let statements: Vec<Statement> = self.contexts[index].body.statements.clone();
    let tail = self.contexts[index].body.tail;
    let body_ret = self.contexts[index].types.return_type.clone();
    let mut seq_emitted = false;
    for (position, statement) in statements.iter().enumerate() {
      // Early-exit guard at body level: emit the rest of the body
      // as one sequence so shadow tsrs narrows after the guard.
      if let Some(interaction) = self.guard_sequence(
        index,
        statement,
        &statements[position ..],
        tail,
        0,
        body_ret.clone(),
      ) {
        found.push(interaction);
        seq_emitted = true;
        break;
      }
      match statement {
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.let_boundary(index, *pattern, *init, found);
          let init_expected = self.pattern_subject_ty(index, *pattern);
          self.walk_expr_exp(index, *init, init_expected, found, 0);
          if let Some(else_block) = else_block {
            self.walk_expr(index, *else_block, false, found, 0);
          }
        },
        Statement::Assign { target, value, .. } => {
          self.note_projection_write(index, *target);
          if self.is_extern_member_or_index(index, *target) {
            found.push(Interaction {
              ctx: index,
              kind: InteractionKind::Assign {
                target: *target,
                value: *value,
              },
            });
            self.walk_expr(index, *target, true, found, 0);
          } else {
            self.walk_expr(index, *target, false, found, 0);
          }
          let value_expected = self.assign_target_ty(index, *target);
          self.walk_expr_exp(index, *value, value_expected, found, 0);
        },
        Statement::Expr(expr) => {
          self.walk_expr(index, *expr, false, found, 0);
        },
        Statement::Return(Some(expr)) => {
          self.return_boundary(index, *expr, found);
          self.walk_expr_ret(
            index,
            *expr,
            false,
            found,
            0,
            body_ret.clone(),
            body_ret.clone(),
          );
        },
        Statement::Return(None)
        | Statement::Break
        | Statement::Continue
        | Statement::Unsupported { .. } => {},
        Statement::LocalFn { definition, .. } => {
          self.walk_expr(index, *definition, false, found, 0);
        },
        Statement::For { iterable, body, .. } => {
          match iterable {
            togi_hir::ForIterable::Expr(expr) => self.walk_expr(index, *expr, false, found, 0),
            togi_hir::ForIterable::Range { start, end, .. } => {
              self.walk_expr(index, *start, false, found, 0);
              self.walk_expr(index, *end, false, found, 0);
            },
          }
          self.walk_expr(index, *body, false, found, 0);
        },
        Statement::While { condition, body } => {
          self.walk_condition(index, *condition, found);
          self.walk_expr(index, *body, false, found, 0);
        },
      }
    }
    if !seq_emitted && let Some(tail) = tail {
      self.return_boundary(index, tail, found);
      self.walk_expr_ret(index, tail, false, found, 0, body_ret.clone(), body_ret);
    }
  }

  pub(super) fn walk_condition(
    &mut self,
    index: usize,
    condition: togi_hir::IfCondition,
    found: &mut Vec<Interaction>,
  ) {
    match condition {
      togi_hir::IfCondition::Expr(expr) => self.walk_expr(index, expr, false, found, 0),
      togi_hir::IfCondition::Let { value, .. } => self.walk_expr(index, value, false, found, 0),
    }
  }

  /// The initializer expression `name`'s visible `let` binding
  /// originates from at `use_id`: same-context first, then top-level
  /// contexts (module-level `let`s are separate body items whose
  /// bindings later contexts use as module values). Tuple-pattern
  /// bindings trace to their initializer element; an untraceable
  /// origin (a composite pattern over a non-literal initializer)
  /// yields `None` rather than falling through to an outer binding.
  pub(super) fn find_init(
    &self,
    ctx_index: usize,
    name: &str,
    use_id: ExprId,
  ) -> Option<(usize, ExprId)> {
    let (init_ctx, pattern, init) = self.find_binding(ctx_index, name, use_id)?;
    let origin = pattern_origin_expr(&self.contexts[init_ctx].body, pattern, init, name, 0)?;
    Some((init_ctx, origin))
  }

  /// The visible `let` binding `name` at `use_id` as `(context,
  /// pattern, initializer)`: scope-aware, so a binding inside a
  /// block that does not enclose the use (an inner-block shadow, a
  /// sibling branch, a closure body) is never selected, and within
  /// the use's context only bindings preceding the use count.
  pub(super) fn find_binding(
    &self,
    ctx_index: usize,
    name: &str,
    use_id: ExprId,
  ) -> Option<(usize, PatternId, ExprId)> {
    if let Some(found) = self.scoped_binding(ctx_index, ctx_index, name, use_id) {
      return Some(found);
    }
    let mut found: Option<(usize, PatternId, ExprId)> = None;
    for (index, ctx) in self.contexts.iter().enumerate() {
      if index == ctx_index || !ctx.top_level {
        continue;
      }
      if let Some(binding) = self.scoped_binding(index, ctx_index, name, use_id) {
        let prefer = index <= ctx_index;
        if found.is_none() || prefer {
          found = Some(binding);
        }
      }
    }
    found
  }

  /// The binding `name` from context `let_ctx` visible at `use_id`
  /// (in context `use_ctx`), if any. Visibility is by source range:
  /// every block enclosing the `let` pattern must also enclose the
  /// use; in the use's own context the `let` must additionally
  /// precede the use and not be its own initializer or `else` block.
  /// Among visible bindings the innermost scope wins, then the
  /// latest preceding `let`. Empty ranges (synthetic expressions)
  /// fall back to arena order.
  fn scoped_binding(
    &self,
    let_ctx: usize,
    use_ctx: usize,
    name: &str,
    use_id: ExprId,
  ) -> Option<(usize, PatternId, ExprId)> {
    let use_range = self.contexts[use_ctx].range(use_id);
    let use_span = (u32::from(use_range.start()), u32::from(use_range.end()));
    let contains = |outer: (u32, u32), inner: (u32, u32)| outer.0 <= inner.0 && inner.1 <= outer.1;
    let mut candidates = self.let_candidates(let_ctx, name);
    if candidates.is_empty() {
      return None;
    }
    let same_ctx = let_ctx == use_ctx;
    let ranged = use_span.0 < use_span.1
      && candidates
        .iter()
        .all(|candidate| candidate.pat_start < candidate.init_range.1);
    if !ranged {
      candidates.sort_by_key(|candidate| candidate.init.index());
      let picked = if same_ctx {
        candidates
          .iter()
          .rev()
          .find(|candidate| candidate.init.index() < use_id.index())
          .or_else(|| candidates.first())
      } else {
        candidates.first()
      };
      return picked.map(|candidate| (let_ctx, candidate.pattern, candidate.init));
    }
    let mut visible: Vec<&LetCandidate> = candidates
      .iter()
      .filter(|candidate| {
        candidate
          .enclosing
          .iter()
          .all(|block| contains(*block, use_span))
          && !candidate
            .else_range
            .is_some_and(|range| contains(range, use_span))
          && (!same_ctx
            || (candidate.pat_start < use_span.0 && !contains(candidate.init_range, use_span)))
      })
      .collect();
    visible.sort_by(|a, b| {
      b.enclosing
        .len()
        .cmp(&a.enclosing.len())
        .then_with(|| b.pat_start.cmp(&a.pat_start))
        .then_with(|| b.init.index().cmp(&a.init.index()))
    });
    visible
      .first()
      .map(|candidate| (let_ctx, candidate.pattern, candidate.init))
  }

  /// Every `let` in context `let_ctx` whose pattern binds `name`,
  /// with the source ranges needed for scope checks.
  fn let_candidates(&self, let_ctx: usize, name: &str) -> Vec<LetCandidate> {
    let lctx = &self.contexts[let_ctx];
    let to_span =
      |range: togi_syntax::TextRange| (u32::from(range.start()), u32::from(range.end()));
    let contains = |outer: (u32, u32), inner: (u32, u32)| outer.0 <= inner.0 && inner.1 <= outer.1;
    let block_ranges: Vec<(u32, u32)> = lctx
      .body
      .exprs
      .iter()
      .enumerate()
      .filter_map(|(index, expr)| {
        if matches!(expr, Expr::Block { .. }) {
          let range = lctx.range(ExprId(u32::try_from(index).unwrap_or(u32::MAX)));
          Some(to_span(range))
        } else {
          None
        }
      })
      .filter(|range| range.0 < range.1)
      .collect();
    let mut candidates: Vec<LetCandidate> = Vec::new();
    let mut scan = |statements: &[Statement]| {
      for statement in statements {
        let Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } = statement
        else {
          continue;
        };
        if pattern_binding_mutable(&lctx.body, *pattern, name, 0).is_none() {
          continue;
        }
        let pat_span = to_span(lctx.source_map.pattern_range(*pattern));
        candidates.push(LetCandidate {
          pattern: *pattern,
          init: *init,
          pat_start: pat_span.0,
          enclosing: block_ranges
            .iter()
            .copied()
            .filter(|block| contains(*block, pat_span))
            .collect(),
          init_range: to_span(lctx.range(*init)),
          else_range: else_block.map(|else_id| to_span(lctx.range(else_id))),
        });
      }
    };
    scan(&lctx.body.statements);
    for expr in &lctx.body.exprs {
      if let Expr::Block { statements, .. } = expr {
        scan(statements);
      }
    }
    candidates
  }

  /// Whether `id`'s togi type is `Extern` (possibly under one
  /// `.await`): the values a boundary probe can say something about.
  pub(super) fn externish(&self, index: usize, id: ExprId) -> bool {
    let ctx = &self.contexts[index];
    if ctx.expr_type(id).is_some_and(|ty| ty.is_extern()) {
      return true;
    }
    match ctx.body.exprs.get(id.index()) {
      Some(Expr::Await(inner)) => ctx.expr_type(*inner).is_some_and(|ty| {
        ty.is_extern() || matches!(ty.data(), TypeData::Promise(inner) if inner.is_extern())
      }),
      _ => false,
    }
  }
}

/// One `let` binding `name`, with the source ranges scope checks
/// need: the pattern start, the blocks enclosing it, and the
/// initializer and `else` block ranges.
struct LetCandidate {
  pattern: PatternId,
  init: ExprId,
  pat_start: u32,
  enclosing: Vec<(u32, u32)>,
  init_range: (u32, u32),
  else_range: Option<(u32, u32)>,
}

/// The `mut` flag of the binding `name` inside `pattern`, searching
/// composite patterns recursively; `None` when `pattern` does not
/// bind `name`.
pub(super) fn pattern_binding_mutable(
  body: &Body,
  pattern: PatternId,
  name: &str,
  depth: usize,
) -> Option<bool> {
  if depth > 32 {
    return None;
  }
  match body.patterns.get(pattern.index())? {
    Pattern::Bind {
      name: bound,
      mutable,
    }
    | Pattern::Identifier {
      name: bound,
      mutable,
    } if bound == name => Some(*mutable),
    Pattern::Tuple(elems) => elems
      .iter()
      .find_map(|elem| pattern_binding_mutable(body, *elem, name, depth + 1)),
    Pattern::Array(elems) => elems.iter().find_map(|elem| {
      let elem_pattern = match elem {
        ArrayPatternElement::Pattern(pattern) | ArrayPatternElement::Rest(Some(pattern)) =>
          Some(*pattern),
        ArrayPatternElement::Rest(None) => None,
      };
      elem_pattern.and_then(|pattern| pattern_binding_mutable(body, pattern, name, depth + 1))
    }),
    Pattern::Or(alts) => alts
      .iter()
      .find_map(|alt| pattern_binding_mutable(body, *alt, name, depth + 1)),
    Pattern::Record { fields, .. } => fields
      .iter()
      .find_map(|field| pattern_binding_mutable(body, field.pattern, name, depth + 1)),
    Pattern::PathVariant { fields, .. } => fields
      .iter()
      .find_map(|field| pattern_binding_mutable(body, field.pattern, name, depth + 1)),
    Pattern::Range { start, end, .. } => pattern_binding_mutable(body, *start, name, depth + 1)
      .or_else(|| pattern_binding_mutable(body, *end, name, depth + 1)),
    _ => None,
  }
}

/// The sub-expression of `init` that `name`'s binding in `pattern`
/// originates from, tracing tuple/array/record destructuring over a
/// literal tuple/array/record initializer elementwise. `None` when
/// the pattern does not bind `name` or the origin cannot be traced
/// (a composite pattern over a computed initializer).
pub(super) fn pattern_origin_expr(
  body: &Body,
  pattern: PatternId,
  init: ExprId,
  name: &str,
  depth: usize,
) -> Option<ExprId> {
  if depth > 32 {
    return None;
  }
  match body.patterns.get(pattern.index())? {
    Pattern::Bind { name: bound, .. } | Pattern::Identifier { name: bound, .. }
      if bound == name =>
      Some(init),
    Pattern::Tuple(elems) => {
      let Some(Expr::Tuple(init_elems) | Expr::Array(init_elems)) = body.exprs.get(init.index())
      else {
        return None;
      };
      elems.iter().enumerate().find_map(|(position, elem)| {
        pattern_binding_mutable(body, *elem, name, depth + 1)?;
        let origin = *init_elems.get(position)?;
        pattern_origin_expr(body, *elem, origin, name, depth + 1)
      })
    },
    Pattern::Array(elems) => {
      let (Expr::Array(init_elems) | Expr::Tuple(init_elems)) = body.exprs.get(init.index())?
      else {
        return None;
      };
      let mut position = 0_usize;
      for elem in elems {
        match elem {
          ArrayPatternElement::Pattern(elem_pattern) => {
            if pattern_binding_mutable(body, *elem_pattern, name, depth + 1).is_some() {
              let origin = *init_elems.get(position)?;
              return pattern_origin_expr(body, *elem_pattern, origin, name, depth + 1);
            }
            position += 1;
          },
          // A rest element's slice has no single origin expression,
          // and positions after it shift: stop tracing.
          ArrayPatternElement::Rest(_) => return None,
        }
      }
      None
    },
    Pattern::Or(alts) => alts
      .iter()
      .find_map(|alt| pattern_origin_expr(body, *alt, init, name, depth + 1)),
    Pattern::Record { fields, .. } => {
      let Expr::Record {
        fields: init_fields,
      } = body.exprs.get(init.index())?
      else {
        return None;
      };
      fields.iter().find_map(|field| {
        pattern_binding_mutable(body, field.pattern, name, depth + 1)?;
        let origin = init_fields.iter().find_map(|init_field| match init_field {
          togi_hir::RecordField::Field { key, value } if *key == field.key => Some(*value),
          _ => None,
        })?;
        pattern_origin_expr(body, field.pattern, origin, name, depth + 1)
      })
    },
    _ => None,
  }
}
