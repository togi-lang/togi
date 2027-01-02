use togi_hir::{ArrayPatternElement, Body, Expr, ExprId, Pattern, PatternId, Statement};
use togi_types::TypeData;

use super::{
  Interaction,
  InteractionKind,
  ModuleChecker,
  await_::name_extern_init,
  packages::discard_unit,
};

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
      if let Some(interactions) = self.guard_sequence(
        index,
        statement,
        &statements[position ..],
        tail,
        0,
        // The body tail of a `-> ()` function is discarded (S5):
        // never boundary-check it (or a guard sequence ending in
        // it) against `void`. Explicit `return`s below keep
        // `body_ret`.
        discard_unit(body_ret.clone()),
      ) {
        found.extend(interactions);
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
      // A `-> ()` tail value is discarded (S5), not returned:
      // skip its `void` boundary (the tail itself is still walked,
      // so errors inside it still report). Explicit `return`
      // statements above keep the full `body_ret` check.
      let tail_ret = discard_unit(body_ret);
      if tail_ret.is_some() {
        self.return_boundary(index, tail, found);
      }
      self.walk_expr_ret(index, tail, false, found, 0, tail_ret.clone(), tail_ret);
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

  /// Whether `id`'s value reaches an extern value through local
  /// bindings: a call to a local closure/`fn` whose body touches
  /// extern values, a pipe through one, an argument carried
  /// through a call, and the plain `Extern` cases of
  /// [`Self::externish`]. The boundary this creates is what keeps
  /// an unannotated local wrapper from laundering a `number`/`any`
  /// into an `Int` (its result type is unified at the call site,
  /// so the call itself looks concrete to togi).
  pub(super) fn extern_tainted(&self, index: usize, id: ExprId) -> bool {
    let mut visited = rustc_hash::FxHashSet::default();
    self.tainted_go(index, id, &mut visited, 0)
  }

  fn tainted_go(
    &self,
    index: usize,
    id: ExprId,
    visited: &mut rustc_hash::FxHashSet<(usize, usize)>,
    depth: usize,
  ) -> bool {
    if depth > 32 || !visited.insert((index, id.index())) {
      return false;
    }
    let ctx = &self.contexts[index];
    if ctx.expr_type(id).is_some_and(|ty| ty.is_extern()) {
      return true;
    }
    match ctx.body.exprs.get(id.index()).cloned() {
      Some(Expr::Await(inner)) =>
        ctx
          .expr_type(inner)
          .is_some_and(|ty| matches!(ty.data(), TypeData::Promise(elem) if elem.is_extern()))
          || self.tainted_go(index, inner, visited, depth + 1),
      Some(
        Expr::Try(inner) | Expr::Propagate(inner) | Expr::Unsafe(inner) | Expr::Spread(inner),
      ) => self.tainted_go(index, inner, visited, depth + 1),
      // A call launders extern values only through a local
      // definition: its own body reaching them, or an argument
      // carried through it. Constructor and extern calls are
      // already bounded at their payloads/whole by `externish`.
      Some(Expr::Call { callee, args, .. }) =>
        self.callee_definition_tainted(index, callee, id, visited, depth)
          || (self.has_local_definition(index, callee, id)
            && args.iter().any(|arg| {
              self.tainted_go(
                index,
                super::await_::call_arg_value(arg),
                visited,
                depth + 1,
              )
            }))
          // `Map::new(entries)` / `Set::new(items)` carry their
          // argument into the result, so an extern-tainted entries
          // literal/variable taints the whole call at a boundary.
          || (matches!(
            ctx.resolved.get(&callee),
            Some(togi_hir::ResolvedExpr::BuiltinNew(_))
          ) && args.iter().any(|arg| {
            self.tainted_go(
              index,
              super::await_::call_arg_value(arg),
              visited,
              depth + 1,
            )
          })),
      Some(Expr::New { callee, args }) =>
        self.callee_definition_tainted(index, callee, id, visited, depth)
          || (self.has_local_definition(index, callee, id)
            && args
              .iter()
              .any(|&arg| self.tainted_go(index, arg, visited, depth + 1))),
      // A member/index of a call result (`make().field`): the
      // call's taint, not a plain name's.
      Some(Expr::Member { object, .. } | Expr::Index { object, .. }) =>
        matches!(
          ctx.body.exprs.get(object.index()),
          Some(Expr::Call { .. } | Expr::New { .. } | Expr::Pipe { .. })
        ) && self.tainted_go(index, object, visited, depth + 1),
      Some(Expr::Pipe { left, right }) =>
        self.tainted_go(index, left, visited, depth + 1)
          || self.pipe_target_tainted(index, right, id, visited, depth),
      _ => false,
    }
  }

  /// Whether `right` of a pipe is (or calls) a local definition
  /// whose body reaches extern values.
  fn pipe_target_tainted(
    &self,
    index: usize,
    right: ExprId,
    use_id: ExprId,
    visited: &mut rustc_hash::FxHashSet<(usize, usize)>,
    depth: usize,
  ) -> bool {
    let ctx = &self.contexts[index];
    match ctx.body.exprs.get(right.index()).cloned() {
      Some(Expr::Call { callee, .. }) =>
        self.callee_definition_tainted(index, callee, use_id, visited, depth),
      Some(Expr::Name(name)) => self.definition_tainted(index, &name, use_id, visited, depth),
      Some(Expr::Path(segments)) if segments.len() == 1 =>
        self.definition_tainted(index, &segments[0], use_id, visited, depth),
      _ => false,
    }
  }

  /// Whether `callee` is a locally defined closure/`fn` (a name
  /// bound to one, a local `fn` statement, a same-module `fn`, or
  /// a closure literal), as opposed to an extern/constructor.
  fn has_local_definition(&self, index: usize, callee: ExprId, use_id: ExprId) -> bool {
    let ctx = &self.contexts[index];
    match ctx.body.exprs.get(callee.index()).cloned() {
      Some(Expr::Closure { .. }) => true,
      Some(Expr::Name(name)) => self.local_definition(index, &name, use_id).is_some(),
      Some(Expr::Path(segments)) if segments.len() == 1 =>
        self.local_definition(index, &segments[0], use_id).is_some(),
      _ => false,
    }
  }

  /// Whether calling `callee` reaches extern values through its
  /// local definition's body.
  fn callee_definition_tainted(
    &self,
    index: usize,
    callee: ExprId,
    use_id: ExprId,
    visited: &mut rustc_hash::FxHashSet<(usize, usize)>,
    depth: usize,
  ) -> bool {
    let ctx = &self.contexts[index];
    match ctx.body.exprs.get(callee.index()).cloned() {
      Some(Expr::Closure { body, .. }) => self.tainted_go(index, body, visited, depth + 1),
      Some(Expr::Name(name)) => self.definition_tainted(index, &name, use_id, visited, depth),
      Some(Expr::Path(segments)) if segments.len() == 1 =>
        self.definition_tainted(index, &segments[0], use_id, visited, depth),
      // An extern callee's own type already taints via the
      // `Extern` check on the call; a member callee on an extern
      // object likewise.
      Some(Expr::Member { .. } | Expr::Index { .. }) =>
        ctx.expr_type(callee).is_some_and(|ty| ty.is_extern()),
      _ => false,
    }
  }

  /// The `(context, expression)` a name's local definition body
  /// lives at: a `let`-bound closure (chains followed), a local
  /// `fn` statement, or a same-module `fn`'s result expression.
  fn local_definition(&self, index: usize, name: &str, use_id: ExprId) -> Option<(usize, ExprId)> {
    if let Some((init_ctx, init)) = self.find_init(index, name, use_id) {
      let init_ctx_ref = &self.contexts[init_ctx];
      return match init_ctx_ref.body.exprs.get(init.index()).cloned() {
        Some(Expr::Closure { .. } | Expr::Name(_) | Expr::Path(_)) => Some((init_ctx, init)),
        _ => None,
      };
    }
    let ctx = &self.contexts[index];
    let mut statements: Vec<&Statement> = ctx.body.statements.iter().collect();
    for expr in &ctx.body.exprs {
      if let Expr::Block {
        statements: block, ..
      } = expr
      {
        statements.extend(block.iter());
      }
    }
    for statement in statements {
      if let Statement::LocalFn {
        name: fn_name,
        definition,
      } = statement
        && fn_name == name
      {
        return Some((index, *definition));
      }
    }
    for item in &self.tree.items {
      let togi_hir::Item::Function(item) = item else {
        continue;
      };
      if item.name != name && item.js_name() != name {
        continue;
      }
      let other = self.contexts.iter().position(|ctx| ctx.item == item.id)?;
      let other_ctx = &self.contexts[other];
      if let Some(tail) = other_ctx.body.tail {
        return Some((other, tail));
      }
      for statement in &other_ctx.body.statements {
        if let Statement::Return(Some(expr)) = statement {
          return Some((other, *expr));
        }
      }
      return None;
    }
    None
  }

  /// Whether the local definition `name`'s body reaches extern
  /// values (see [`Self::local_definition`]).
  fn definition_tainted(
    &self,
    index: usize,
    name: &str,
    use_id: ExprId,
    visited: &mut rustc_hash::FxHashSet<(usize, usize)>,
    depth: usize,
  ) -> bool {
    let Some((def_ctx, def_expr)) = self.local_definition(index, name, use_id) else {
      return false;
    };
    // A definition in another context (a same-module `fn`) whose
    // result type at this call is already concrete is
    // interface-backed: its own context vouched for the result
    // (a `new Promise` tail is merely `Extern` there before its
    // executor unifies), so following its body would only
    // re-prove a placeholder. Local definitions share this
    // context's unification, so they are always followed.
    if def_ctx != index
      && self.contexts[index]
        .expr_type(use_id)
        .is_some_and(|ty| super::packages::is_concrete(&ty))
    {
      return false;
    }
    let def_body = &self.contexts[def_ctx].body;
    match def_body.exprs.get(def_expr.index()).cloned() {
      Some(Expr::Closure { body, .. }) => self.tainted_go(def_ctx, body, visited, depth + 1),
      // The chain continues at `def_expr` itself: a `use_id` from
      // the caller's context is not a valid expression there.
      Some(Expr::Name(next)) =>
        self.definition_tainted(def_ctx, &next, def_expr, visited, depth + 1),
      Some(Expr::Path(segments)) if segments.len() == 1 =>
        self.definition_tainted(def_ctx, &segments[0], def_expr, visited, depth + 1),
      // A same-module `fn`'s result expression.
      _ => self.tainted_go(def_ctx, def_expr, visited, depth + 1),
    }
  }

  /// Whether a closure body reaches a value from outside togi:
  /// a call/`new` on an extern callee, a name bound to an extern
  /// initializer, or a member/index rooted at an imported or
  /// global name. A member of a closure parameter (whose type
  /// inference may still read `Extern` at the use site) is not a
  /// source: the parameter's type is fixed by the call site.
  /// Whether `name`'s local definition (a `let` closure or a
  /// local `fn` in this context) reaches an extern source in its
  /// body. Same-context only: a definition in another context is
  /// interface-backed and vouched for there.
  pub(super) fn local_definition_reaches_extern(
    &self,
    index: usize,
    name: &str,
    use_id: ExprId,
  ) -> bool {
    let Some((def_ctx, def_expr)) = self.local_definition(index, name, use_id) else {
      return false;
    };
    if def_ctx != index {
      return false;
    }
    match self.contexts[def_ctx].body.exprs.get(def_expr.index()) {
      Some(Expr::Closure { body, .. }) => self.closure_body_reaches_extern(def_ctx, *body),
      _ => self.extern_tainted(def_ctx, def_expr),
    }
  }

  pub(super) fn closure_body_reaches_extern(&self, index: usize, body: ExprId) -> bool {
    let mut visited = rustc_hash::FxHashSet::default();
    self.extern_source_scan(index, body, &mut visited, 0)
  }

  fn extern_source_scan(
    &self,
    index: usize,
    id: ExprId,
    visited: &mut rustc_hash::FxHashSet<(usize, usize)>,
    depth: usize,
  ) -> bool {
    if depth > 32 || !visited.insert((index, id.index())) {
      return false;
    }
    let ctx = &self.contexts[index];
    // The root name/shape of a member or index chain.
    let root_is_extern = |mut root: ExprId| loop {
      match ctx.body.exprs.get(root.index()) {
        Some(Expr::Member { object, .. } | Expr::Index { object, .. }) => root = *object,
        Some(Expr::Name(name)) => {
          return self.imported_locals.contains(name)
            || (togi_hir::JS_GLOBALS.contains(&name.as_str())
              && !ctx.declared_names.contains(name))
            || name_extern_init(self, index, root, id);
        },
        Some(Expr::ImportMeta) => return true,
        Some(Expr::Path(segments)) if segments.len() == 1 => {
          let name = &segments[0];
          return self.imported_locals.contains(name)
            || (togi_hir::JS_GLOBALS.contains(&name.as_str())
              && !ctx.declared_names.contains(name))
            || name_extern_init(self, index, root, id);
        },
        _ => return false,
      }
    };
    match ctx.body.exprs.get(id.index()).cloned() {
      Some(Expr::Call { callee, .. } | Expr::New { callee, .. }) => {
        if !self.has_local_definition(index, callee, id)
          && (ctx.expr_type(callee).is_some_and(|ty| ty.is_extern())
            || name_extern_init(self, index, callee, id))
        {
          return true;
        }
      },
      Some(Expr::Member { .. } | Expr::Index { .. }) =>
        if root_is_extern(id) {
          return true;
        },
      Some(Expr::Name(_) | Expr::Path(_)) if name_extern_init(self, index, id, id) => {
        return true;
      },
      Some(Expr::ImportMeta) => return true,
      _ => {},
    }
    super::walk::expr_children(ctx, id)
      .iter()
      .any(|&child| self.extern_source_scan(index, child, visited, depth + 1))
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

/// Whether `inner` is `pattern` or a pattern inside it.
pub(super) fn pattern_contains(
  body: &Body,
  pattern: PatternId,
  inner: PatternId,
  depth: usize,
) -> bool {
  if pattern == inner {
    return true;
  }
  if depth > 32 {
    return false;
  }
  let inside = |pattern: PatternId| pattern_contains(body, pattern, inner, depth + 1);
  match body.patterns.get(pattern.index()) {
    Some(Pattern::Tuple(elems) | Pattern::Or(elems)) => elems.iter().any(|elem| inside(*elem)),
    Some(Pattern::Array(elems)) => elems.iter().any(|elem| match elem {
      ArrayPatternElement::Pattern(pattern) | ArrayPatternElement::Rest(Some(pattern)) =>
        inside(*pattern),
      ArrayPatternElement::Rest(None) => false,
    }),
    Some(Pattern::Record { fields, .. }) => fields.iter().any(|field| inside(field.pattern)),
    Some(Pattern::PathVariant { fields, .. }) => fields.iter().any(|field| inside(field.pattern)),
    _ => false,
  }
}

/// One step from a destructuring pattern's subject to the binding
/// inside it (`[1]`, `.name`), for shadow reconstruction.
#[derive(Clone, Debug)]
pub(super) enum PathSeg {
  TupleIndex(usize),
  ArrayIndex(usize),
  Key(String),
}

/// The accessor path from `pattern`'s subject to the binding of
/// `name` inside it, empty for a plain name binding. Unlike
/// [`pattern_origin_expr`] this traces composite patterns over a
/// computed initializer, which the shadow can only spell by
/// re-evaluating that initializer and indexing into it.
pub(super) fn pattern_path(
  body: &Body,
  pattern: PatternId,
  name: &str,
  depth: usize,
) -> Option<Vec<PathSeg>> {
  if depth > 32 {
    return None;
  }
  match body.patterns.get(pattern.index())? {
    Pattern::Bind { name: bound, .. } | Pattern::Identifier { name: bound, .. }
      if bound == name =>
      Some(Vec::new()),
    Pattern::Tuple(elems) => elems.iter().enumerate().find_map(|(position, elem)| {
      pattern_path(body, *elem, name, depth + 1).map(|mut path| {
        path.insert(0, PathSeg::TupleIndex(position));
        path
      })
    }),
    Pattern::Array(elems) => {
      let mut position = 0_usize;
      for elem in elems {
        match elem {
          ArrayPatternElement::Pattern(elem_pattern) => {
            if let Some(mut path) = pattern_path(body, *elem_pattern, name, depth + 1) {
              path.insert(0, PathSeg::ArrayIndex(position));
              return Some(path);
            }
            position += 1;
          },
          ArrayPatternElement::Rest(_) => return None,
        }
      }
      None
    },
    Pattern::Or(alts) => alts
      .iter()
      .find_map(|alt| pattern_path(body, *alt, name, depth + 1)),
    Pattern::Record { fields, .. } => fields.iter().find_map(|field| {
      pattern_path(body, field.pattern, name, depth + 1).map(|mut path| {
        path.insert(0, PathSeg::Key(field.key.clone()));
        path
      })
    }),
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
