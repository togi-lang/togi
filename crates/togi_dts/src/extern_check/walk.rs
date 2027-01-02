use togi_hir::{Expr, ExprId, IfCondition, JsxTag, RecordField, Statement};

use super::{
  Builder,
  Interaction,
  InteractionKind,
  ModuleChecker,
  await_::{call_arg_value, name_extern_init},
  packages::discard_unit,
};

impl ModuleChecker<'_> {
  pub(super) fn walk_expr(
    &mut self,
    index: usize,
    id: ExprId,
    covered: bool,
    found: &mut Vec<Interaction>,
    depth: usize,
  ) {
    self.walk_expr_ret(index, id, covered, found, depth, None, None);
  }

  /// [`Self::walk_expr`] with an expected type for `id` (the
  /// annotation/`return`/parameter/assignment type it flows into),
  /// so composite literals and branch values decompose against it
  /// (audit #51).
  pub(super) fn walk_expr_exp(
    &mut self,
    index: usize,
    id: ExprId,
    expected: Option<togi_types::Type>,
    found: &mut Vec<Interaction>,
    depth: usize,
  ) {
    self.walk_expr_ret(index, id, false, found, depth, None, expected);
  }

  /// Like [`Self::walk_expr`], carrying the declared return type of
  /// the enclosing function when `id` sits in return position (the
  /// body tail, an explicit `return` value, or a branch/block tail
  /// inheriting one): a compound `Seq`/`If` built here stores it so
  /// emission can boundary-check its tail against it.
  #[allow(
    clippy::too_many_arguments,
    reason = "one tracing context: position, coverage, return and expected types"
  )]
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the tracing walk"
  )]
  pub(super) fn walk_expr_ret(
    &mut self,
    index: usize,
    id: ExprId,
    covered: bool,
    found: &mut Vec<Interaction>,
    depth: usize,
    ret: Option<togi_types::Type>,
    expected: Option<togi_types::Type>,
  ) {
    if depth > 256 {
      return;
    }
    let root = !covered && self.is_interaction_root(index, id);
    if root {
      found.push(Interaction {
        ctx: index,
        kind: InteractionKind::Expr(id),
      });
    }
    // Audit #51: a value flowing into a concrete expected type
    // (annotation, return, parameter, assignment target, pipe
    // input) is boundary-checked at this entry point; composite
    // literals decompose below instead of matching here.
    if let Some(expected_ty) = &expected {
      self.maybe_boundary(index, id, expected_ty.clone(), found);
    }
    let spine_covered = covered || root;
    // ADR-0024: classify mutating calls on extern receivers for
    // collection projection (deduped inside; visits here may repeat).
    self.note_projection_candidate(index, id);
    let Some(expr) = self.contexts[index].body.exprs.get(id.index()).cloned() else {
      return;
    };
    if matches!(expr, Expr::Array(_) | Expr::Tuple(_) | Expr::Record { .. }) {
      self.literal_boundaries(index, id, expected.clone(), found);
    }
    match expr {
      Expr::Call { callee, args, .. } => self.walk_call(
        index,
        spine_covered,
        id,
        callee,
        &args,
        found,
        depth,
        expected.as_ref(),
      ),
      Expr::New { callee, args } =>
        self.walk_new(index, spine_covered, callee, &args, found, depth),
      Expr::Member { object, .. } => self.walk_expr(index, object, spine_covered, found, depth + 1),
      Expr::Index { object, index: at } => {
        self.walk_expr(index, object, spine_covered, found, depth + 1);
        if let Some(object_ty) = self.contexts[index].expr_type(object) {
          use togi_types::TypeData;
          let key_ty = match object_ty.data() {
            TypeData::Array(_) | TypeData::Set(_) => Some(togi_types::Type::int()),
            TypeData::Map(key, _) => Some((**key).clone()),
            TypeData::Nominal { decl, .. } if decl.module == "core" && decl.name == "JsArray" =>
              Some(togi_types::Type::int()),
            _ => None,
          };
          if let Some(key_ty) = key_ty {
            self.maybe_boundary(index, at, key_ty, found);
          }
        }
        self.walk_expr(index, at, false, found, depth + 1);
      },
      // The expected type is already boundary-checked at the
      // `await`/`?` node itself (against the awaited/unwrapped
      // value); recursing with it would re-check the inner
      // promise/`Result` against that type as a second,
      // differently-spanned boundary. `.try` likewise wraps its
      // operand in a fresh `Result`, so a `Result<T, E>` expected
      // type must not be forwarded into the operand either.
      // `unsafe` below is transparent, so it keeps the expected type.
      Expr::Await(inner) | Expr::Propagate(inner) | Expr::Try(inner) =>
        self.walk_expr_ret(index, inner, covered, found, depth + 1, ret, None),
      Expr::Unsafe(inner) =>
        self.walk_expr_ret(index, inner, covered, found, depth + 1, ret, expected),
      Expr::Spread(inner) => self.walk_expr(index, inner, covered, found, depth + 1),
      Expr::Binary { left, right, .. } => {
        self.walk_expr(index, left, false, found, depth + 1);
        self.walk_expr(index, right, false, found, depth + 1);
      },
      Expr::Unary { arg, .. } => self.walk_expr(index, arg, false, found, depth + 1),
      Expr::Array(elems) | Expr::Tuple(elems) =>
        for elem in &elems {
          self.walk_expr(index, *elem, false, found, depth + 1);
        },
      Expr::Record { fields } =>
        for field in &fields {
          self.walk_expr(index, field.value(), false, found, depth + 1);
        },
      Expr::Template { exprs, tag, .. } => {
        // An extern-tagged template is an interaction root (see
        // `is_interaction_root`): its tag and interpolations are
        // covered by that root, exactly as an extern call's are.
        if let Some(tag) = tag {
          self.walk_expr(index, tag, spine_covered, found, depth + 1);
        }
        for expr in &exprs {
          self.walk_expr(index, *expr, spine_covered, found, depth + 1);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        // A branch tail of a `-> ()` position is discarded (S5):
        // its value is not checked against `void` (explicit
        // `return`s inside the branches keep their own check via
        // `return_position_ty`).
        let branch_ret = discard_unit(ret.clone());
        let branch_expected = discard_unit(expected.clone());
        // Guard-shaped `if`: one compound interaction keeps the
        // real control flow so shadow tsrs narrows inside the
        // branches (and sub-interactions are not re-emitted
        // detached, which would lose the narrowing).
        let compound = if covered {
          None
        } else {
          self.compound_if(
            index,
            condition,
            then_branch,
            else_branch,
            branch_ret.as_ref(),
            branch_expected.as_ref(),
          )
        };
        if let Some(inner) = compound {
          found.push(Interaction {
            ctx: index,
            kind: InteractionKind::If {
              id,
              return_ty: branch_ret,
              in_closure: self.closure_depth > 0,
            },
          });
          found.extend(compound_boundaries(inner));
        } else {
          self.walk_condition(index, condition, found);
          self.walk_expr_ret(
            index,
            then_branch,
            false,
            found,
            depth + 1,
            branch_ret.clone(),
            branch_expected.clone(),
          );
          if let Some(else_branch) = else_branch {
            self.walk_expr_ret(
              index,
              else_branch,
              false,
              found,
              depth + 1,
              branch_ret,
              branch_expected,
            );
          }
        }
      },
      Expr::Pipe { left, right } => {
        let pipe_expected = self.pipe_first_param_ty(index, right);
        self.walk_expr_exp(index, left, pipe_expected, found, depth + 1);
        self.walk_expr(index, right, spine_covered, found, depth + 1);
      },
      Expr::Range { start, end, .. } => {
        self.walk_expr(index, start, false, found, depth + 1);
        self.walk_expr(index, end, false, found, depth + 1);
      },
      Expr::Match { subject, arms } => self.walk_match_arm(
        index,
        subject,
        &arms,
        found,
        depth,
        ret.as_ref(),
        expected.as_ref(),
      ),
      Expr::Closure { body, .. } => {
        self.closure_depth += 1;
        // A closure boundary resets the return context: the body
        // is walked with no enclosing `ret`/`expected` (arrows
        // carry no return annotation, and an extern callback's
        // return type is the callee's, judged by shadow tsrs in
        // context, not by the enclosing function's `return_ty`).
        // Explicit `return`s inside are likewise gated by
        // `closure_depth` in `return_position_ty`. The outer
        // `ret`/`expected` are untouched by the callee-side values
        // here and apply again after the closure.
        // Propagate `covered`: a closure already emitted inside an
        // enclosing extern call keeps its body covered.
        self.walk_expr(index, body, covered, found, depth + 1);
        self.closure_depth -= 1;
      },
      Expr::Handle { expr, clauses } => self.walk_handle(index, expr, &clauses, found, depth),
      Expr::Jsx { .. } => self.walk_jsx(index, id, spine_covered, found, depth),
      Expr::Block { statements, tail } => {
        self.walk_block(index, &statements, tail, found, depth + 1, ret, expected);
      },
      Expr::Return(Some(inner)) => {
        let inner_ret = self.return_position_ty(index, inner, found);
        self.walk_expr_ret(
          index,
          inner,
          false,
          found,
          depth + 1,
          inner_ret.clone(),
          inner_ret,
        );
      },
      Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Return(None)
      | Expr::Break
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. } => {},
    }
  }

  /// The return-position type for an explicit `return` value at
  /// closure depth zero (recording its detached boundary), else
  /// `None` inside closures.
  fn return_position_ty(
    &self,
    index: usize,
    expr: ExprId,
    found: &mut Vec<Interaction>,
  ) -> Option<togi_types::Type> {
    (self.closure_depth == 0)
      .then(|| {
        self.return_boundary(index, expr, found);
        self.contexts[index].types.return_type.clone()
      })
      .flatten()
  }

  #[allow(
    clippy::too_many_arguments,
    reason = "one tracing context: position, return and expected types"
  )]
  pub(super) fn walk_block(
    &mut self,
    index: usize,
    statements: &[Statement],
    tail: Option<ExprId>,
    found: &mut Vec<Interaction>,
    depth: usize,
    ret: Option<togi_types::Type>,
    expected: Option<togi_types::Type>,
  ) {
    for (position, statement) in statements.iter().enumerate() {
      // Early-exit guard `if (cond) { return … }` followed by uses
      // of the narrowed value: emit the rest of this block as one
      // sequence so tsrs narrows after the guard.
      if let Some(interactions) = self.guard_sequence(
        index,
        statement,
        &statements[position ..],
        tail,
        depth,
        ret.clone(),
      ) {
        found.extend(interactions);
        return;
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
          self.walk_expr_exp(index, *init, init_expected, found, depth);
          if let Some(else_block) = else_block {
            self.walk_expr(index, *else_block, false, found, depth);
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
            self.walk_expr(index, *target, true, found, depth);
          } else {
            self.walk_expr(index, *target, false, found, depth);
          }
          let value_expected = self.assign_target_ty(index, *target);
          self.walk_expr_exp(index, *value, value_expected, found, depth);
        },
        Statement::Expr(expr) => {
          self.walk_expr(index, *expr, false, found, depth);
        },
        Statement::Return(Some(expr)) => {
          let inner_ret = self.return_position_ty(index, *expr, found);
          self.walk_expr_ret(
            index,
            *expr,
            false,
            found,
            depth,
            inner_ret.clone(),
            inner_ret,
          );
        },
        Statement::Return(None)
        | Statement::Break
        | Statement::Continue
        | Statement::Unsupported { .. } => {},
        Statement::LocalFn { definition, .. } => {
          self.walk_expr(index, *definition, false, found, depth);
        },
        Statement::For { iterable, body, .. } => {
          match iterable {
            togi_hir::ForIterable::Expr(expr) => self.walk_expr(index, *expr, false, found, depth),
            togi_hir::ForIterable::Range { start, end, .. } => {
              self.walk_expr(index, *start, false, found, depth);
              self.walk_expr(index, *end, false, found, depth);
            },
          }
          self.walk_expr(index, *body, false, found, depth);
        },
        Statement::While { condition, body } => {
          self.walk_condition(index, *condition, found);
          self.walk_expr(index, *body, false, found, depth);
        },
      }
    }
    if let Some(tail) = tail {
      // A block tail inheriting `()` is discarded (S5), like a
      // function tail; explicit `return` statements above keep
      // their check via `return_position_ty`.
      let tail_expected = discard_unit(expected.or_else(|| ret.clone()));
      let tail_ret = discard_unit(ret);
      self.walk_expr_ret(index, tail, false, found, depth, tail_ret, tail_expected);
    }
  }

  #[allow(
    clippy::too_many_arguments,
    reason = "one tracing context: return and expected types"
  )]
  fn walk_match_arm(
    &mut self,
    index: usize,
    subject: ExprId,
    arms: &[togi_hir::MatchArm],
    found: &mut Vec<Interaction>,
    depth: usize,
    ret: Option<&togi_types::Type>,
    expected: Option<&togi_types::Type>,
  ) {
    self.walk_expr(index, subject, false, found, depth + 1);
    // Match arms in a `-> ()` position discard their values (S5).
    let arm_ret = ret.and_then(|ty| discard_unit(Some(ty.clone())));
    let arm_expected = expected.and_then(|ty| discard_unit(Some(ty.clone())));
    for arm in arms {
      if let Some(guard) = arm.guard {
        self.walk_expr(index, guard, false, found, depth + 1);
      }
      self.walk_expr_ret(
        index,
        arm.body,
        false,
        found,
        depth + 1,
        arm_ret.clone(),
        arm_expected.clone(),
      );
    }
  }

  fn walk_handle(
    &mut self,
    index: usize,
    expr: ExprId,
    clauses: &[togi_hir::HandlerClause],
    found: &mut Vec<Interaction>,
    depth: usize,
  ) {
    self.walk_expr(index, expr, false, found, depth + 1);
    for clause in clauses {
      match clause {
        togi_hir::HandlerClause::Operation { body, .. }
        | togi_hir::HandlerClause::Return { body, .. } => {
          self.walk_expr(index, *body, false, found, depth + 1);
        },
      }
    }
  }

  fn walk_jsx(
    &mut self,
    index: usize,
    id: ExprId,
    covered: bool,
    found: &mut Vec<Interaction>,
    depth: usize,
  ) {
    let Some(Expr::Jsx {
      tag,
      attributes,
      children,
    }) = self.contexts[index].body.exprs.get(id.index()).cloned()
    else {
      return;
    };
    let is_shadow = !covered && self.is_shadow_jsx(index, id, &tag);
    if is_shadow {
      found.push(Interaction {
        ctx: index,
        kind: InteractionKind::Jsx(id),
      });
    }
    let child_covered = covered || is_shadow;
    if let JsxTag::Component(tag_expr) = tag {
      self.walk_expr(index, tag_expr, false, found, depth + 1);
    }
    for attribute in &attributes {
      self.walk_expr(index, attribute.value(), false, found, depth + 1);
    }
    for child in &children {
      self.walk_expr(index, *child, child_covered, found, depth + 1);
    }
  }

  #[allow(
    clippy::too_many_arguments,
    reason = "one tracing context: call shape plus expected type"
  )]
  fn walk_call(
    &mut self,
    index: usize,
    spine_covered: bool,
    call_id: ExprId,
    callee: ExprId,
    args: &[togi_hir::CallArg],
    found: &mut Vec<Interaction>,
    depth: usize,
    expected: Option<&togi_types::Type>,
  ) {
    self.param_boundaries(index, callee, args, found);
    self.ctor_boundaries(index, call_id, callee, args, expected, found);
    // The callee member of a recorded intrinsic call on a
    // nullable-extern receiver is not a standalone extern
    // interaction: emitted alone it spells `recv.unwrapOr`/
    // `recv.isSome` against the receiver's shadow union, which
    // has no such method. The call itself is the interaction
    // (the `??`/null-test spelling). Other receivers keep the
    // uncovered walk: the callee member is how compound-`if`
    // detection finds refined-receiver intrinsics to spell.
    let callee_covered = spine_covered
      || (self.contexts[index]
        .types
        .intrinsic_calls
        .iter()
        .any(|(call, _)| *call == call_id)
        && matches!(
          self.contexts[index].body.exprs.get(callee.index()).cloned(),
          Some(Expr::Member { object, .. })
            if self.is_nullable_extern(index, object, call_id)
        ));
    self.walk_expr(index, callee, callee_covered, found, depth + 1);
    // Expected types from the callee's own function type (methods,
    // builtins, closures with known signatures): the bare-name
    // togi-function case already ran through `param_boundaries`
    // (which also covers named arguments).
    let fn_params: Vec<togi_types::Type> =
      self.contexts[index]
        .expr_type(callee)
        .map_or_else(Vec::new, |ty| match ty.data() {
          togi_types::TypeData::Function { params, .. } => params.clone(),
          _ => Vec::new(),
        });
    // `Map::new(entries)` / `Set::new(items)`: the entry/item
    // collection's expected type comes from the call's inferred
    // result type (or the outer expected type it flows into), so a
    // literal argument decomposes against `Array<(K, V)>` /
    // `Array<T>` — and a variable holding `Extern` entries is
    // boundary-checked against it — even when the constructor's
    // recorded function type carries unresolved variables.
    let builtin_new_arg_ty = match self.contexts[index].resolved.get(&callee).cloned() {
      Some(togi_hir::ResolvedExpr::BuiltinNew(name)) => {
        use togi_types::TypeData;
        let result_ty = expected
          .cloned()
          .or_else(|| self.contexts[index].expr_type(call_id));
        match (
          name.as_str(),
          result_ty.as_ref().map(togi_types::Type::data),
        ) {
          ("Map", Some(TypeData::Map(key, value))) =>
            Some(togi_types::Type::array(togi_types::Type::tuple(vec![
              (**key).clone(),
              (**value).clone(),
            ]))),
          ("Set", Some(TypeData::Set(elem))) => Some(togi_types::Type::array((**elem).clone())),
          _ => None,
        }
      },
      _ => None,
    };
    let mut position = 0_usize;
    for arg in args {
      // A closure argument of an already-emitted extern call is
      // emitted as a real arrow inside that call (ADR-0019), so
      // its body must not be re-emitted as a detached interaction
      // (where its parameters would degrade to `any`).
      let arg_covered = spine_covered && self.is_wrapped_closure(index, call_arg_value(arg));
      let is_positional = matches!(
        arg,
        togi_hir::CallArg::Positional(_) | togi_hir::CallArg::Spread(_)
      );
      let arg_expected = if is_positional {
        let pos = position;
        position += 1;
        if pos == 0 && builtin_new_arg_ty.is_some() {
          builtin_new_arg_ty.clone()
        } else {
          fn_params.get(pos).cloned()
        }
      } else {
        None
      };
      if arg_covered {
        self.walk_expr(index, call_arg_value(arg), arg_covered, found, depth + 1);
      } else {
        self.walk_expr_ret(
          index,
          call_arg_value(arg),
          false,
          found,
          depth + 1,
          None,
          arg_expected,
        );
      }
    }
  }

  fn walk_new(
    &mut self,
    index: usize,
    spine_covered: bool,
    callee: ExprId,
    args: &[ExprId],
    found: &mut Vec<Interaction>,
    depth: usize,
  ) {
    self.walk_expr(index, callee, spine_covered, found, depth + 1);
    for arg in args {
      let arg_covered = spine_covered && self.is_wrapped_closure(index, *arg);
      self.walk_expr(index, *arg, arg_covered, found, depth + 1);
    }
  }

  /// The interactions inside an `if` that should become one compound
  /// shadow statement: an emittable condition touching an extern
  /// value, with at least one interaction in the condition or
  /// branches. `None` when the `if` is walked branch by branch.
  fn compound_if(
    &mut self,
    index: usize,
    condition: IfCondition,
    then_branch: ExprId,
    else_branch: Option<ExprId>,
    ret: Option<&togi_types::Type>,
    expected: Option<&togi_types::Type>,
  ) -> Option<Vec<Interaction>> {
    let IfCondition::Expr(condition_expr) = condition else {
      return None;
    };
    if !self.condition_touches_extern(index, condition_expr)
      || !self.condition_emittable(index, condition_expr)
    {
      return None;
    }
    let mut inner: Vec<Interaction> = Vec::new();
    self.walk_expr(index, condition_expr, false, &mut inner, 0);
    for branch in std::iter::once(then_branch).chain(else_branch) {
      self.walk_expr_ret(
        index,
        branch,
        false,
        &mut inner,
        0,
        ret.cloned(),
        expected.cloned(),
      );
    }
    (!inner.is_empty()).then_some(inner)
  }

  /// The compound interaction for an early-exit guard statement
  /// (`if (cond) { return … }` with no `else`) followed by extern
  /// interactions in the rest of its block, if `statement` is one,
  /// and the boundaries inside it.
  pub(super) fn guard_sequence(
    &mut self,
    index: usize,
    statement: &Statement,
    rest: &[Statement],
    tail: Option<ExprId>,
    depth: usize,
    tail_ret: Option<togi_types::Type>,
  ) -> Option<Vec<Interaction>> {
    let Statement::Expr(if_id) = statement else {
      return None;
    };
    let Some(Expr::If {
      condition: IfCondition::Expr(condition_expr),
      then_branch,
      else_branch: None,
    }) = self.contexts[index].body.exprs.get(if_id.index()).cloned()
    else {
      return None;
    };
    if !self.branch_diverges(index, then_branch)
      || !self.condition_touches_extern(index, condition_expr)
      || !self.condition_emittable(index, condition_expr)
    {
      return None;
    }
    // A guard sequence ending in a discarded `()` tail (S5), or
    // collected inside a closure (whose returns are its own, not
    // the enclosing function's), carries no enclosing return type
    // for its tail; explicit `return`s keep their own check (in
    // the walk via `return_position_ty`, at emission via the
    // interaction's `in_closure` flag).
    let tail_ret = discard_unit(tail_ret);
    let in_closure = self.closure_depth > 0;
    let mut inner: Vec<Interaction> = Vec::new();
    self.walk_expr_ret(
      index,
      then_branch,
      false,
      &mut inner,
      depth,
      tail_ret.clone(),
      tail_ret.clone(),
    );
    let in_guard = inner.len();
    self.walk_block(
      index,
      &rest[1 ..],
      tail,
      &mut inner,
      depth,
      tail_ret.clone(),
      tail_ret.clone(),
    );
    if inner.len() == in_guard {
      return None;
    }
    let mut found = vec![Interaction {
      ctx: index,
      kind: InteractionKind::Seq {
        statements: rest.to_vec(),
        tail,
        return_ty: tail_ret,
        in_closure,
      },
    }];
    found.extend(compound_boundaries(inner));
    Some(found)
  }

  /// Whether a branch always leaves the enclosing function/loop:
  /// a bare `return`/`break`/`continue`, or a block whose tail or
  /// a top-level statement is one.
  fn branch_diverges(&self, index: usize, id: ExprId) -> bool {
    let ctx = &self.contexts[index];
    match ctx.body.exprs.get(id.index()) {
      Some(Expr::Return(_) | Expr::Break | Expr::Continue) => true,
      Some(Expr::Block { statements, tail }) => {
        let tail_diverges = tail.is_some_and(|tail| {
          matches!(
            ctx.body.exprs.get(tail.index()),
            Some(Expr::Return(_) | Expr::Break | Expr::Continue)
          )
        });
        tail_diverges
          || statements.iter().any(|statement| {
            matches!(
              statement,
              Statement::Return(_) | Statement::Break | Statement::Continue
            ) || matches!(statement, Statement::Expr(expr)
              if matches!(ctx.body.exprs.get(expr.index()),
                Some(Expr::Return(_) | Expr::Break | Expr::Continue)))
          })
      },
      _ => false,
    }
  }

  /// Whether `id` can be spelled in shadow TS (dry-run emission
  /// into a throwaway builder; declarations are discarded).
  fn condition_emittable(&self, index: usize, id: ExprId) -> bool {
    Builder::new(self, index).emit_expr(id)
  }

  /// Whether any sub-expression of a condition is rooted at an
  /// extern value (an interaction root, or a name bound to an
  /// extern initializer): only those guards can narrow extern
  /// values in shadow TS.
  fn condition_touches_extern(&self, index: usize, id: ExprId) -> bool {
    let ctx = &self.contexts[index];
    let mut stack: Vec<(ExprId, usize)> = vec![(id, 0)];
    while let Some((current, depth)) = stack.pop() {
      if depth > 256 {
        continue;
      }
      if self.is_interaction_root(index, current) || name_extern_init(self, index, current, current)
      {
        return true;
      }
      for child in expr_children(ctx, current) {
        stack.push((child, depth + 1));
      }
    }
    false
  }
}

/// The boundaries among the interactions a compound statement covers.
fn compound_boundaries(inner: Vec<Interaction>) -> impl Iterator<Item = Interaction> {
  inner.into_iter().filter_map(|interaction| {
    let InteractionKind::Boundary { value, ty, .. } = interaction.kind else {
      return None;
    };
    Some(Interaction {
      ctx: interaction.ctx,
      kind: InteractionKind::Boundary {
        value,
        ty,
        compound: true,
      },
    })
  })
}

/// Direct sub-expressions of `id` (best-effort, for guard scans).
pub(super) fn expr_children(ctx: &super::BodyCtx, id: ExprId) -> Vec<ExprId> {
  let mut children: Vec<ExprId> = Vec::new();
  match ctx.body.exprs.get(id.index()) {
    Some(Expr::Binary { left, right, .. } | Expr::Pipe { left, right }) => {
      children.push(*left);
      children.push(*right);
    },
    Some(
      Expr::Unary { arg, .. }
      | Expr::Await(arg)
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Spread(arg)
      | Expr::Unsafe(arg),
    ) => children.push(*arg),
    Some(Expr::Member { object, .. }) => children.push(*object),
    Some(Expr::Index { object, index }) => {
      children.push(*object);
      children.push(*index);
    },
    Some(Expr::Call { callee, args, .. }) => {
      children.push(*callee);
      children.extend(args.iter().map(call_arg_value));
    },
    Some(Expr::New { callee, args }) => {
      children.push(*callee);
      children.extend(args.iter().copied());
    },
    Some(Expr::Array(elems) | Expr::Tuple(elems)) => children.extend(elems.iter().copied()),
    Some(Expr::Record { fields }) => children.extend(fields.iter().map(RecordField::value)),
    Some(Expr::Template { exprs, tag, .. }) => {
      children.extend(tag.iter().copied());
      children.extend(exprs.iter().copied());
    },
    Some(Expr::If {
      condition,
      then_branch,
      else_branch,
    }) => {
      match condition {
        IfCondition::Expr(expr) => children.push(*expr),
        IfCondition::Let { value, .. } => children.push(*value),
      }
      children.push(*then_branch);
      children.extend(*else_branch);
    },
    Some(Expr::Block { tail, .. }) => children.extend(*tail),
    _ => {},
  }
  children
}
