use super::{
  BTreeSet,
  BinaryOp,
  Body,
  Checker,
  Expr,
  ExprId,
  INT_EXPECTED_CODE,
  IfCondition,
  IssueAt,
  NEEDLESS_AWAIT_CODE,
  Pattern,
  Statement,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  UnaryOp,
  number_literal_type,
  type_mentions_extern,
};

/// Whether an integer literal spelling exceeds
/// `Number.MAX_SAFE_INTEGER` (9007199254740991).
pub(super) fn exceeds_safe_integer_literal(text: &str) -> bool {
  let clean_full: String = text.chars().filter(|ch| *ch != '_').collect();
  // A leading `-`/`+` (a negated literal pattern or expression) does
  // not change the magnitude being checked.
  let clean: String = clean_full
    .strip_prefix('-')
    .or_else(|| clean_full.strip_prefix('+'))
    .unwrap_or(&clean_full)
    .to_owned();
  if clean.ends_with('n') {
    return false;
  }
  let lower = clean.to_ascii_lowercase();
  let parsed = if let Some(hex) = lower.strip_prefix("0x") {
    u64::from_str_radix(hex, 16).ok()
  } else if let Some(bin) = lower.strip_prefix("0b") {
    u64::from_str_radix(bin, 2).ok()
  } else if let Some(oct) = lower.strip_prefix("0o") {
    u64::from_str_radix(oct, 8).ok()
  } else if clean.chars().all(|ch| ch.is_ascii_digit()) && !clean.is_empty() {
    clean.parse::<u64>().ok()
  } else {
    return false;
  };
  parsed.is_none_or(|value| !togi_kernel::is_safe_magnitude(value))
}

/// The expressions of `body` whose value is discarded: the direct
/// operands of expression statements and loop bodies, `let _ = …`
/// initializers, and — transitively — the block tails, `if`
/// branches, `match` arm bodies and `unsafe` bodies of a discarded
/// expression. An `if` without `else` produces `undefined` on the
/// untaken path, so it may type as its then-branch value only here
/// (S23, #50); everywhere else the missing `else` is diagnosed.
pub(super) fn discarded_value_exprs(body: &Body) -> BTreeSet<ExprId> {
  let mut discarded: BTreeSet<ExprId> = BTreeSet::new();
  let mut seed = |statements: &[Statement]| {
    for statement in statements {
      match statement {
        Statement::Expr(id) => {
          discarded.insert(*id);
        },
        Statement::Let { pattern, init, .. }
          if matches!(body.patterns.get(pattern.index()), Some(Pattern::Wildcard)) =>
        {
          discarded.insert(*init);
        },
        Statement::For {
          body: loop_body, ..
        }
        | Statement::While {
          body: loop_body, ..
        } => {
          discarded.insert(*loop_body);
        },
        _ => {},
      }
    }
  };
  seed(&body.statements);
  for expr in &body.exprs {
    if let Expr::Block { statements, .. } = expr {
      seed(statements);
    }
  }
  // Propagate through the value-transparent constructs until the
  // set settles (branch/tail/arm ids may be seeded in any order).
  loop {
    let mut changed = false;
    for (index, expr) in body.exprs.iter().enumerate() {
      let id = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
      if !discarded.contains(&id) {
        continue;
      }
      let mut add = |target: ExprId| changed |= discarded.insert(target);
      match expr {
        Expr::Block {
          tail: Some(tail), ..
        } => add(*tail),
        Expr::If {
          then_branch,
          else_branch,
          ..
        } => {
          add(*then_branch);
          if let Some(else_branch) = else_branch {
            add(*else_branch);
          }
        },
        Expr::Match { arms, .. } =>
          for arm in arms {
            add(arm.body);
          },
        Expr::Unsafe(inner) => add(*inner),
        _ => {},
      }
    }
    if !changed {
      break;
    }
  }
  discarded
}

/// The `if`s without `else` that may type as `()` instead of erroring:
/// the tail (through blocks/`unsafe`) of an unannotated closure body,
/// plus the item body tail when the item is a function with no declared
/// return type. A concrete non-`()` expected type still rejects them
/// (`infer_if` checks), and an `if` anywhere else (a `let` initializer,
/// a call argument) keeps the S23 error.
pub(super) fn unit_tail_if_exprs(body: &Body, include_item_tail: bool) -> BTreeSet<ExprId> {
  fn collect_tail(body: &Body, id: ExprId, out: &mut BTreeSet<ExprId>) {
    match body.exprs.get(id.index()) {
      Some(Expr::Block {
        tail: Some(tail), ..
      }) => collect_tail(body, *tail, out),
      Some(Expr::Unsafe(inner)) => collect_tail(body, *inner, out),
      Some(Expr::If {
        else_branch: None, ..
      }) => {
        out.insert(id);
      },
      _ => {},
    }
  }
  let mut out = BTreeSet::new();
  for expr in &body.exprs {
    if let Expr::Closure {
      return_type: None,
      body: body_id,
      ..
    } = expr
    {
      collect_tail(body, *body_id, &mut out);
    }
  }
  if include_item_tail && let Some(tail) = body.tail {
    collect_tail(body, tail, &mut out);
  }
  out
}

/// The tail `if`-with-`else`/`match` expressions of an
/// omitted-return function (or unannotated closure): while the
/// expected return type is still an unconstrained variable,
/// branches that agree pin it (a value-returning tail) and
/// branches that disagree discard the tail to `()` instead of
/// erroring — the statement-like shape
/// (`fn f(b: Bool) { if b { xs.push(2) } else { m.set('k', 1) } }`).
/// An `if` without `else` stays with [`unit_tail_if_exprs`].
pub(super) fn flexible_tail_exprs(body: &Body, include_item_tail: bool) -> BTreeSet<ExprId> {
  fn collect_flexible_tail(body: &Body, id: ExprId, out: &mut BTreeSet<ExprId>) {
    match body.exprs.get(id.index()) {
      Some(Expr::Block {
        tail: Some(tail), ..
      }) => collect_flexible_tail(body, *tail, out),
      Some(Expr::Unsafe(inner)) => collect_flexible_tail(body, *inner, out),
      Some(Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
      }) => {
        out.insert(id);
        let (then_branch, else_branch) = (*then_branch, *else_branch);
        collect_flexible_tail(body, then_branch, out);
        collect_flexible_tail(body, else_branch, out);
      },
      Some(Expr::Match { arms, .. }) => {
        out.insert(id);
        for arm in arms.clone() {
          collect_flexible_tail(body, arm.body, out);
        }
      },
      _ => {},
    }
  }
  let mut out = BTreeSet::new();
  for expr in &body.exprs {
    if let Expr::Closure {
      return_type: None,
      body: body_id,
      ..
    } = expr
    {
      // Only block-body closures discard a differing tail; an
      // expression-body closure keeps its inferred return type.
      if matches!(body.exprs.get(body_id.index()), Some(Expr::Block { .. })) {
        collect_flexible_tail(body, *body_id, &mut out);
      }
    }
  }
  if include_item_tail && let Some(tail) = body.tail {
    collect_flexible_tail(body, tail, &mut out);
  }
  out
}

impl Checker<'_> {
  /// S23 (#50): an `if` without `else` in value position. The
  /// untaken path produces `undefined`, not the then-branch value,
  /// so typing it as the then type silently flows `undefined` into
  /// a typed slot. Statement position (a discarded value) and a
  /// unit then-branch (`()` on both paths, and `undefined` is the
  /// runtime form of `()`) stay legal.
  fn check_missing_else(&mut self, id: ExprId, then_ty: &Type, expected: Option<&Type>) {
    if self.discarded_values.contains(&id) {
      return;
    }
    // A tail `if` of an inferred-return closure/function (a
    // `unit_tail_ifs` entry) whose expected type is absent, a
    // variable, or `()` types as `()` — the implicit `else` falls
    // through to `()` — whether the then-branch value is discarded
    // into `()` or diverges (`return`/`panic`, i.e. `Never`).
    if self.unit_tail_ifs.contains(&id)
      && expected
        .is_none_or(|ty| matches!(self.resolve(ty).data(), TypeData::Var(_) | TypeData::Unit))
    {
      return;
    }
    if matches!(self.resolve(then_ty).data(), TypeData::Unit) {
      return;
    }
    if expected.is_some_and(|expected| matches!(self.resolve(expected).data(), TypeData::Unit)) {
      return;
    }
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      "if expression without `else` used as a value: the untaken path \
       produces `undefined`, not the then-branch value; add an `else` branch"
        .to_owned(),
      IssueAt::Expr(id),
    ));
  }

  /// The postfix shapes (`?`, `.try`, `.await`, `return`, `break`,
  /// member access), split out of `infer_inner` like `infer_simple`.
  #[allow(clippy::too_many_lines, reason = "one arm per postfix shape")]
  pub(super) fn infer_postfix(
    &mut self,
    id: ExprId,
    expr: &Expr,
    expected: Option<&Type>,
  ) -> Option<(Type, bool)> {
    let result = match expr {
      Expr::Propagate(inner) => {
        let operand = self.infer(*inner, None);
        (self.propagate_result(id, *inner, &operand), false)
      },
      // ADR-0013: anything thrown becomes the `Unknown` error slot.
      Expr::Try(inner) => {
        let operand = self.infer(*inner, None);
        (Type::result(operand, Type::unknown()), false)
      },
      Expr::Await(inner) => {
        let operand = self.infer(*inner, None);
        let result = self.await_result(&operand);
        // The `.await` rule (ADR-0007): a definitely-async call must
        // be awaited (here it is), a `Promise`/`Extern` value may be,
        // anything else is needless. Awaiting performs `Async`.
        let was_pending = self.pending_async.remove(inner);
        let resolved = self.resolve(&operand);
        let awaitable = was_pending
          || matches!(resolved.data(), TypeData::Promise(_))
          || resolved.is_extern()
          || type_mentions_extern(&resolved);
        if awaitable {
          self.perform_await(id, *inner, was_pending);
        } else {
          self.issues.push(TypeIssue::new(
            NEEDLESS_AWAIT_CODE,
            format!(
              "`.await` on a value of type {}; only a Promise or a call that definitely performs `Async` needs `.await`",
              resolved.print_abbreviated()
            ),
            IssueAt::Expr(id),
          ));
        }
        (result, false)
      },
      Expr::StringLiteral(value) => expected.map_or_else(
        || (Type::string(), false),
        |expected_ty| {
          let candidate = format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"));
          self.literal_check(id, &candidate, &Type::string(), expected_ty);
          (Type::string(), true)
        },
      ),
      Expr::NumberLiteral(text) => {
        let base = number_literal_type(text);
        // R1-1: an integer literal inferred as `Int` must be in the
        // safe range even with no `Int` expectation (`let x = …`,
        // range bounds, unary operands). `expr.rs::check_safe_int_literal`
        // reports every unsafe integer literal regardless of the
        // expected type (ADR-0017) and dedupes against this report.
        let no_int_expectation =
          expected.is_none_or(|ty| matches!(self.resolve(ty).data(), TypeData::Var(_)));
        if no_int_expectation
          && matches!(base.data(), TypeData::Int)
          && exceeds_safe_integer_literal(text)
        {
          self.issues.push(TypeIssue::new(
            INT_EXPECTED_CODE,
            format!(
              "integer literal `{text}` exceeds the safe integer range (Number.MAX_SAFE_INTEGER = 9007199254740991)"
            ),
            IssueAt::Expr(id),
          ));
        }
        expected.map_or_else(
          || (number_literal_type(text), false),
          |expected_ty| {
            self.literal_check(id, text, &base, expected_ty);
            (base, true)
          },
        )
      },
      Expr::BooleanLiteral(value) => expected.map_or_else(
        || (Type::bool_(), false),
        |expected_ty| {
          self.literal_check(id, &value.to_string(), &Type::bool_(), expected_ty);
          (Type::bool_(), true)
        },
      ),
      Expr::Return(value) => {
        self.infer_return(*value);
        (Type::never(), true)
      },
      Expr::Break | Expr::Continue => (Type::never(), true),
      Expr::Member { object, name } => {
        let object_ty = self.infer(*object, None);
        if togi_hir::is_tuple_index_name(name) {
          if let Some(index) = togi_hir::parse_tuple_index(name) {
            let ty = self.tuple_index_result(id, &object_ty, index);
            return Some((ty, false));
          }
          self.issues.push(TypeIssue::new(
            super::TUPLE_INDEX_CODE,
            format!("tuple index `.{name}` is out of range: it does not fit in a usize"),
            IssueAt::Expr(id),
          ));
          return Some((Type::extern_(), false));
        } else if let Some((_, fn_ty)) = self.namespace_function_binding(*object, name) {
          return Some((fn_ty, false));
        }
        // Access prefers a field over a same-named method; a method
        // with no field twin is a bound function value.
        if let Some(ty) = self.member_method_value(id, *object, &object_ty, name) {
          (ty, false)
        } else if name == "toJs" && self.js_conversion_value_rejected(&object_ty) {
          // ADR-0024: `toJs` is a call-form conversion only; a
          // bare member value has no copy arrow to bind and would
          // read a missing property at runtime.
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            "`toJs` must be called: `xs.toJs()` copies an `Array`/`Map` to its JavaScript reference kind, so a bare `toJs` value is not the conversion"
              .to_owned(),
            IssueAt::Expr(id),
          ));
          (Type::extern_(), false)
        } else {
          let result = self.member_result(&object_ty, name, IssueAt::Expr(id));
          self.check_no_field(id, &object_ty, name);
          (result, false)
        }
      },
      _ => return None,
    };
    Some(result)
  }

  /// The simple expression shapes, split out of `infer_inner` (which is
  /// a dispatch match) to keep each function navigable.
  pub(super) fn infer_simple(
    &mut self,
    expr: &Expr,
    expected: Option<&Type>,
  ) -> Option<(Type, bool)> {
    let result = match expr {
      Expr::Binary { op, left, right } => {
        // G3f: `&&`/`||` short-circuit, so the rhs is inferred
        // under the lhs's refinements for the polarity that
        // reaches it (`x.isSome() && x.field`). This is the sole
        // inference site for binary operands; `binary_result`
        // only sees pre-inferred types.
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
          let left_ty = self.infer(*left, None);
          self.check_bool(*left, &left_ty);
          let refs = self.guard_refinements(*left, matches!(op, BinaryOp::And));
          let pushed = !refs.is_empty();
          if pushed {
            self.push_guard_refinements(&refs);
          }
          let right_ty = self.infer(*right, None);
          if pushed {
            self.pop_guard_refinements();
          }
          self.check_bool(*right, &right_ty);
          return Some((Type::bool_(), false));
        }
        let left_ty = self.infer(*left, None);
        let right_ty = self.infer(*right, None);
        (
          self.binary_result(*op, &left_ty, &right_ty, *right, *left, true),
          false,
        )
      },
      Expr::Unary { op, arg } => {
        // `-9007199254740993` in an `Int` position infers its operand
        // against `Number` (so `literal_check` does not also flag the
        // magnitude); every other shape (including `+…`) infers
        // unchecked. Either way the inner literal is reported once —
        // by the check above or by the ungated
        // `expr.rs::check_safe_int_literal` (ADR-0017), whose dedupe
        // against the inner literal id keeps the outer check from
        // reporting the same magnitude a second time.
        let number_ty = Type::number();
        let arg_expected = if *op == UnaryOp::Negate
          && expected.is_some_and(|ty| matches!(self.resolve(ty).data(), TypeData::Int))
        {
          Some(&number_ty)
        } else {
          None
        };
        let arg_ty = self.infer(*arg, arg_expected);
        let result = self.unary_result(*op, &arg_ty, *arg);
        (result, false)
      },
      Expr::Range { start, end, .. } => {
        // A range as a value is an `Array<Int>` needing `Int` bounds
        // (the `for` form lowers elsewhere and never reaches here).
        let start_ty = self.infer(*start, None);
        let end_ty = self.infer(*end, None);
        self.check_int(*start, &start_ty);
        self.check_int(*end, &end_ty);
        (Type::array(Type::int()), false)
      },
      Expr::Spread(inner) => {
        let ty = self.infer(*inner, None);
        (ty, false)
      },
      Expr::Index { object, index } => {
        let object_ty = self.infer(*object, None);
        let index_ty = self.infer(*index, None);
        let result = self.index_result(&object_ty, &index_ty, *index);
        (result, false)
      },
      Expr::Unsafe(inner) => {
        // Everything inferred for the block runs at unsafe depth
        // > 0, which gates `Array::fromJsUnchecked` (ADR-0024).
        let saved = self.unsafe_depth;
        self.unsafe_depth += 1;
        let ty = self.infer(*inner, expected);
        self.unsafe_depth = saved;
        (ty, true)
      },
      _ => return None,
    };
    Some(result)
  }

  pub(super) fn infer_array(&mut self, elems: &[ExprId], expected: Option<&Type>) -> (Type, bool) {
    // A literal checked against `JsArray<T>` (ADR-0024) keeps the
    // live-reference type; against `Array<T>` it is a fresh copy type.
    let expected_js_elem = expected.and_then(|ty| self.resolve(ty).js_array_elem());
    let expected_elem = expected_js_elem.clone().or_else(|| {
      expected.and_then(|ty| match self.resolve(ty).data() {
        TypeData::Array(elem) => Some((**elem).clone()),
        _ => None,
      })
    });
    let mut joined: Option<Type> = None;
    for elem_id in elems {
      let elem = self.body.exprs.get(elem_id.index()).cloned();
      let elem_ty = match &elem {
        Some(Expr::Spread(inner)) => self.infer_array_spread(*inner, expected_elem.as_ref()),
        _ => self.infer(*elem_id, expected_elem.as_ref()),
      };
      // Heterogeneous elements join to `Unknown` rather than error:
      // togi has no general unions yet, and mixed arrays handed to
      // JavaScript (`['a', 1]`, `[shape, item]`) are legitimate.
      joined = Some(joined.map_or_else(
        || elem_ty.clone(),
        |current| self.join_types(&current, &elem_ty),
      ));
    }
    let handled = expected_elem.is_some();
    let elem_ty = expected_elem.unwrap_or_else(|| joined.unwrap_or_else(|| self.fresh()));
    let ty = if expected_js_elem.is_some() {
      Type::js_array(elem_ty)
    } else {
      Type::array(elem_ty)
    };
    (ty, handled)
  }

  pub(super) fn infer_tuple(&mut self, elems: &[ExprId], expected: Option<&Type>) -> (Type, bool) {
    let expected_tuple = expected.and_then(|ty| match &self.resolve(ty).data() {
      TypeData::Tuple(elems) => Some(elems.clone()),
      _ => None,
    });
    let mut lowered = Vec::new();
    for (index, elem_id) in elems.iter().enumerate() {
      let elem_expected = expected_tuple
        .as_ref()
        .and_then(|elems| elems.get(index).cloned());
      lowered.push(self.infer(*elem_id, elem_expected.as_ref()));
    }
    (Type::tuple(lowered), expected_tuple.is_some())
  }

  /// Whether `id` is a flexible tail (see [`flexible_tail_exprs`])
  /// whose expected type is still an unconstrained variable: no
  /// explicit `return <value>` or `?` has pinned it yet.
  fn flexible_tail(&self, id: ExprId, expected: Option<&Type>) -> bool {
    self.flexible_tail_exprs.contains(&id)
      && expected.is_none_or(|ty| matches!(self.resolve(ty).data(), TypeData::Var(_)))
  }

  /// Whether two branch types unify cleanly (the predicate
  /// `unify_branch` reports on, without reporting): lenient types
  /// (`Extern`/`Never`/`Unknown`/open variables) and either-way
  /// assignable pairs join; anything else disagrees.
  fn branch_types_compatible(&mut self, a: &Type, b: &Type) -> bool {
    let a_pruned = self.resolve(a);
    let b_pruned = self.resolve(b);
    let lenient = |ty: &Type| {
      ty.is_extern() || ty.is_never() || ty.is_unknown() || matches!(ty.data(), TypeData::Var(_))
    };
    lenient(&a_pruned)
      || lenient(&b_pruned)
      || self.assignable_snapshot(&a_pruned, &b_pruned)
      || self.assignable_snapshot(&b_pruned, &a_pruned)
  }

  /// Settles an unconstrained expected variable against `ty`
  /// through `assignable` (not a raw bind): an `Extern` result
  /// fits the variable without binding it, so it still prunes
  /// like any other inferred return, while a concrete type
  /// (`Int`, `()`, …) binds it.
  fn bind_expected_var(&mut self, expected: Option<&Type>, ty: &Type) {
    if let Some(expected_ty) = expected
      && matches!(self.resolve(expected_ty).data(), TypeData::Var(_))
    {
      let _ = self.assignable(expected_ty, ty);
    }
  }

  /// The joined type of a flexible tail `if`'s two branches: the
  /// branches' join when they agree, `()` (bound into the expected
  /// variable) when they disagree — the tail value is discarded,
  /// so no branch mismatch is reported.
  fn flexible_join(&mut self, expected: Option<&Type>, a: &Type, b: &Type) -> Type {
    if self.resolve(a).is_never() && self.resolve(b).is_never() {
      let never = Type::never();
      self.bind_expected_var(expected, &never);
      return never;
    }
    if self.branch_types_compatible(a, b) {
      let joined = self.join_types(a, b);
      self.bind_expected_var(expected, &joined);
      joined
    } else {
      let unit = Type::unit();
      self.bind_expected_var(expected, &unit);
      unit
    }
  }

  #[allow(clippy::too_many_lines, reason = "one arm per condition kind")]
  pub(super) fn infer_if(
    &mut self,
    id: ExprId,
    condition: &IfCondition,
    then_branch: ExprId,
    else_branch: Option<ExprId>,
    expected: Option<&Type>,
  ) -> (Type, bool) {
    // S5: a `()`-expected `if` discards each branch's value, and a
    // statement-position `if` (expected `None`, value discarded)
    // needs no branch agreement either. A tail `if` of an
    // inferred-return closure/function (`unit_tail_ifs`) also types
    // as `()` — the common `() => { if flag { side() } }` shape —
    // unless a concrete non-`()` type is expected.
    let unit_expected = expected.is_some_and(|ty| self.is_unit_ty(ty))
      || (self.unit_tail_ifs.contains(&id)
        && expected
          .is_none_or(|ty| matches!(self.resolve(ty).data(), TypeData::Var(_) | TypeData::Unit)));
    let discarded = expected.is_none() && self.discarded_values.contains(&id);
    // A flexible tail while the return variable is still open:
    // infer the branches unchecked first, then pin the variable
    // to their join — or to `()` when they disagree.
    let flexible = self.flexible_tail(id, expected);
    let branch = |this: &mut Self, branch_id: ExprId| {
      if unit_expected {
        let ty = this.infer_as_unit(branch_id);
        this.discard_to_unit(&ty)
      } else if flexible {
        this.infer(branch_id, None)
      } else {
        this.infer(branch_id, expected)
      }
    };
    // Binding facts are merged at the branch boundary: the
    // condition always runs, but each branch may not, so taint
    // after the `if` is the union of the pre-branch state and
    // every branch end (a clean assignment on one path never
    // clears taint carried by the other path), while genuine
    // evidence and provenance survive only where every snapshot
    // agrees. Straight-line flow inside a branch still applies
    // while it is inferred.
    match condition {
      IfCondition::Expr(cond) => {
        let cond_ty = self.infer(*cond, None);
        self.check_bool(*cond, &cond_ty);
        let before = self.facts_snapshot();
        // G3f: each branch is inferred under the guard's
        // refinements for its polarity (a scoped frame, popped
        // afterwards); facts snapshots/merges run exactly as
        // before, untouched by the refinement frames.
        let then_refs = self.guard_refinements(*cond, true);
        let then_pushed = !then_refs.is_empty();
        if then_pushed {
          self.push_guard_refinements(&then_refs);
        }
        let then_ty = branch(self, then_branch);
        if then_pushed {
          self.pop_guard_refinements();
        }
        let then_end = self.facts_snapshot();
        self.restore_facts(before.clone());
        if let Some(else_id) = else_branch {
          let else_refs = self.guard_refinements(*cond, false);
          let else_pushed = !else_refs.is_empty();
          if else_pushed {
            self.push_guard_refinements(&else_refs);
          }
          let else_ty = branch(self, else_id);
          if else_pushed {
            self.pop_guard_refinements();
          }
          let else_end = self.facts_snapshot();
          self.restore_merged_facts(&[before, then_end, else_end]);
          let joined = if unit_expected {
            if self.resolve(&then_ty).is_never() && self.resolve(&else_ty).is_never() {
              Type::never()
            } else {
              Type::unit()
            }
          } else if discarded {
            then_ty.clone()
          } else if flexible {
            self.flexible_join(expected, &then_ty, &else_ty)
          } else if expected.is_some() {
            self.join_types(&then_ty, &else_ty)
          } else {
            self.unify_branch(else_id, &then_ty, &else_ty)
          };
          return (joined, flexible || expected.is_some());
        }
        self.restore_merged_facts(&[before, then_end]);
        // G3f early exit: a diverging then-branch means control
        // reaches what follows only on the guard's false side,
        // so those refinements apply to the rest of the block.
        if self.expr_diverges(then_branch, 0) {
          let after_refs = self.guard_refinements(*cond, false);
          self.apply_post_exit_refinements(&after_refs);
        }
        self.check_missing_else(id, &then_ty, expected);
        // A `unit_tail_ifs` tail `if` types as `()` (the implicit
        // `else` falls through), never as the then-branch's
        // `Never` when that branch diverges. `handled = false` so
        // the caller binds/checks the expected type — a still-open
        // `Var` such as a generic `T` — against `Unit` instead of
        // leaving it to be pinned by an unrelated argument.
        if unit_expected && self.unit_tail_ifs.contains(&id) {
          return (Type::unit(), false);
        }
        (then_ty, expected.is_some())
      },
      IfCondition::Let { pattern, value } => {
        let subject = self.infer(*value, None);
        let subject = self.pattern_subject(*value, subject, [*pattern]);
        self.check_int_pattern_literal(*pattern, &subject);
        // Pattern bindings are a transfer site: they inherit
        // the subject's taint/alias/genuineness (shared helper),
        // decided before the pattern binds.
        let entries = self.value_taint_entries(*value);
        let alias_entries = self.fn_alias_entries(*value);
        let genuines = self.pattern_genuines(*value, *pattern, false);
        let provenances = self.pattern_provenances(*value, *pattern);
        let before = self.facts_snapshot();
        self.push_tracked_scope();
        let bind_before = self.bindings.len();
        self.bind_pattern(*pattern, &subject);
        self.apply_pattern_facts(
          *pattern,
          &entries,
          &alias_entries,
          &genuines,
          &provenances,
          bind_before,
        );
        let then_ty = branch(self, then_branch);
        let then_end = self.facts_snapshot();
        self.pop_tracked_scope();
        self.restore_facts(before.clone());
        if let Some(else_id) = else_branch {
          let else_ty = branch(self, else_id);
          let else_end = self.facts_snapshot();
          self.restore_merged_facts(&[before, then_end, else_end]);
          let joined = if unit_expected {
            if self.resolve(&then_ty).is_never() && self.resolve(&else_ty).is_never() {
              Type::never()
            } else {
              Type::unit()
            }
          } else if discarded {
            then_ty.clone()
          } else if flexible {
            self.flexible_join(expected, &then_ty, &else_ty)
          } else if expected.is_some() {
            self.join_types(&then_ty, &else_ty)
          } else {
            self.unify_branch(else_id, &then_ty, &else_ty)
          };
          return (joined, flexible || expected.is_some());
        }
        self.restore_merged_facts(&[before, then_end]);
        self.check_missing_else(id, &then_ty, expected);
        // As in the `Expr` condition arm above: a `unit_tail_ifs`
        // tail `if` types as `()` with `handled = false`, so an
        // open expected `Var` binds to `Unit`.
        if unit_expected && self.unit_tail_ifs.contains(&id) {
          return (Type::unit(), false);
        }
        (then_ty, expected.is_some())
      },
    }
  }

  #[allow(clippy::too_many_lines, reason = "one arm per match concern")]
  pub(super) fn infer_match(
    &mut self,
    match_id: ExprId,
    subject: ExprId,
    arms: &[togi_hir::MatchArm],
    expected: Option<&Type>,
  ) -> (Type, bool) {
    let subject_ty = self.infer(subject, None);
    let subject_ty = self.pattern_subject(subject, subject_ty, arms.iter().map(|arm| arm.pattern));
    // Branch disagreement is an error only for a concrete subject:
    // matching an `Unknown` is dynamic dispatch, whose arms may
    // legitimately produce different shapes (they join to `Unknown`).
    let strict = !matches!(
      self.resolve(&subject_ty).data(),
      TypeData::Unknown | TypeData::Extern | TypeData::Var(_) | TypeData::Never
    );
    // S5: a `()`-expected `match` discards every arm value, and a
    // statement-position `match` needs no arm agreement.
    let unit_expected = expected.is_some_and(|ty| self.is_unit_ty(ty));
    let discarded = expected.is_none() && self.discarded_values.contains(&match_id);
    // As in `infer_if`: a flexible tail match whose return
    // variable is still open pins it to the arms' join, or
    // discards itself to `()` when the arms disagree.
    // An `Unknown`-subject match (dynamic dispatch) under a still-open
    // expected variable joins its arms instead of pinning the variable
    // to the first arm: `= match value { String(s) => s, Number(n) => n + 1, .. }`
    // on an `Unknown` subject. Strict subjects keep the pinned check.
    let real_flexible = self.flexible_tail(match_id, expected);
    let unknown_join = !real_flexible
      && !strict
      && expected.is_some_and(|ty| matches!(self.resolve(ty).data(), TypeData::Var(_)));
    let flexible = real_flexible || unknown_join;
    let mut flexible_ok = true;
    let mut joined: Option<Type> = None;
    // May-analysis: each arm is an alternative path, so every arm
    // starts from the pre-match facts and the states at all arm
    // ends (plus the pre-match state) are merged afterwards.
    let before_match = self.facts_snapshot();
    let mut arm_ends: Vec<super::FactsMap> = Vec::new();
    for arm in arms {
      self.restore_facts(before_match.clone());
      self.check_int_pattern_literal(arm.pattern, &subject_ty);
      // Pattern bindings are a transfer site: each arm's binds
      // inherit the subject's taint/alias/genuineness.
      let entries = self.value_taint_entries(subject);
      let alias_entries = self.fn_alias_entries(subject);
      let genuines = self.pattern_genuines(subject, arm.pattern, false);
      let provenances = self.pattern_provenances(subject, arm.pattern);
      self.push_tracked_scope();
      let bind_before = self.bindings.len();
      self.bind_pattern(arm.pattern, &subject_ty);
      self.apply_pattern_facts(
        arm.pattern,
        &entries,
        &alias_entries,
        &genuines,
        &provenances,
        bind_before,
      );
      // G3f: a match guard refines its subject variable in the
      // arm body, exactly like an `if` condition's true side.
      let guard_refs = arm.guard.map_or_else(Vec::new, |guard| {
        let guard_ty = self.infer(guard, None);
        self.check_bool(guard, &guard_ty);
        self.guard_refinements(guard, true)
      });
      let guard_pushed = !guard_refs.is_empty();
      if guard_pushed {
        self.push_guard_refinements(&guard_refs);
      }
      let body_ty = if unit_expected {
        let ty = self.infer_as_unit(arm.body);
        self.discard_to_unit(&ty)
      } else if flexible {
        self.infer(arm.body, None)
      } else {
        self.infer(arm.body, expected)
      };
      if guard_pushed {
        self.pop_guard_refinements();
      }
      arm_ends.push(self.facts_snapshot());
      self.pop_tracked_scope();
      joined = Some(joined.map_or_else(
        || body_ty.clone(),
        |current| {
          if unit_expected {
            if self.resolve(&current).is_never() && self.resolve(&body_ty).is_never() {
              Type::never()
            } else {
              Type::unit()
            }
          } else if discarded {
            current
          } else if unknown_join {
            if self.resolve(&current).is_never() && self.resolve(&body_ty).is_never() {
              Type::never()
            } else {
              self.join_types(&current, &body_ty)
            }
          } else if flexible {
            if self.resolve(&current).is_never() && self.resolve(&body_ty).is_never() {
              Type::never()
            } else if !flexible_ok {
              Type::unit()
            } else if self.branch_types_compatible(&current, &body_ty) {
              self.join_types(&current, &body_ty)
            } else {
              flexible_ok = false;
              Type::unit()
            }
          } else if expected.is_some() || !strict {
            self.join_types(&current, &body_ty)
          } else {
            self.unify_branch(arm.body, &current, &body_ty)
          }
        },
      ));
    }
    let mut merged = vec![before_match];
    merged.extend(arm_ends);
    self.restore_merged_facts(&merged);
    self.analyze_match(match_id, &subject_ty, arms);
    // Bind the still-open return variable once, to the final
    // join — or to `()` when any arm disagreed (the tail value
    // is discarded, so no arm mismatch is reported).
    if flexible {
      let ty = joined.clone().unwrap_or_else(Type::unit);
      self.bind_expected_var(expected, &ty);
    }
    (
      joined.unwrap_or_else(Type::unit),
      flexible || expected.is_some(),
    )
  }

  pub(super) fn check_bool(&mut self, at_id: ExprId, ty: &Type) {
    let pruned = self.resolve(ty);
    match pruned.data() {
      TypeData::Bool | TypeData::Extern => {},
      // (`Unknown` falls through to the mismatch arm: ADR-0004.)
      TypeData::Var(id) => {
        let id = *id;
        let bool_ty = Type::bool_();
        let _ = self.bind_var(id, &bool_ty);
      },
      _ => {
        let bool_ty = Type::bool_();
        self.mismatch(IssueAt::Expr(at_id), &bool_ty, ty);
      },
    }
  }

  /// The element type of `value.N` (Rust-style tuple indexing): bounds
  /// checked against `TypeData::Tuple`; `.0` on a one-field newtype
  /// struct is its payload type; any other concrete non-tuple errors.
  pub(super) fn tuple_index_result(&mut self, id: ExprId, object_ty: &Type, index: usize) -> Type {
    let pruned = self.resolve(object_ty);
    match pruned.data().clone() {
      TypeData::Tuple(elems) => elems.get(index).cloned().unwrap_or_else(|| {
        let shown = self.prune(&pruned).print_abbreviated();
        self.issues.push(TypeIssue::new(
          super::TUPLE_INDEX_CODE,
          format!(
            "tuple index `.{index}` is out of range: `{shown}` has {} element(s)",
            elems.len()
          ),
          IssueAt::Expr(id),
        ));
        Type::extern_()
      }),
      TypeData::Var(var) => {
        let elems: Vec<Type> = (0 ..= index).map(|_| self.fresh()).collect();
        let elem = elems[index].clone();
        let _ = self.bind_var(var, &Type::tuple(elems));
        elem
      },
      TypeData::Unknown | TypeData::Extern | TypeData::Never | TypeData::Union(_) =>
        Type::extern_(),
      TypeData::Nominal { decl, args, .. } => {
        // A one-field unnamed newtype struct (`struct UserId(String)`)
        // is its payload at runtime (ADR-0021), so `.0` reads the
        // payload and any higher index is out of range.
        let payload = self
          .nominal_decl_origin(&decl, crate::signatures::DeclKind::Struct)
          .and_then(|origin| {
            let (fields, _) = self.constructor_fields(origin, None, &args);
            (fields.len() == 1 && fields[0].name.is_none()).then(|| fields[0].ty.clone())
          });
        match payload {
          Some(payload) if index == 0 => payload,
          Some(_) => {
            self.issues.push(TypeIssue::new(
              super::TUPLE_INDEX_CODE,
              format!(
                "tuple index `.{index}` is out of range: `{}` has 1 field, index out of range",
                decl.name
              ),
              IssueAt::Expr(id),
            ));
            Type::extern_()
          },
          None => {
            let shown = self.prune(&pruned).print_abbreviated();
            self.issues.push(TypeIssue::new(
              super::TUPLE_INDEX_CODE,
              format!(
                "cannot use tuple index `.{index}` on a value of type `{shown}`: `.N` is only for tuples"
              ),
              IssueAt::Expr(id),
            ));
            Type::extern_()
          },
        }
      },
      TypeData::Param { name, .. } => {
        self.issues.push(TypeIssue::new(
          super::TUPLE_INDEX_CODE,
          format!("cannot use tuple index `.{index}` on a value of generic type `{name}`"),
          IssueAt::Expr(id),
        ));
        Type::extern_()
      },
      _ => {
        let shown = self.prune(&pruned).print_abbreviated();
        self.issues.push(TypeIssue::new(
          super::TUPLE_INDEX_CODE,
          format!(
            "cannot use tuple index `.{index}` on a value of type `{shown}`: `.N` is only for tuples"
          ),
          IssueAt::Expr(id),
        ));
        Type::extern_()
      },
    }
  }

  pub(super) fn index_result(
    &mut self,
    object_ty: &Type,
    index_ty: &Type,
    index_id: ExprId,
  ) -> Type {
    let pruned = self.resolve(object_ty);
    if let Some(elem) = pruned.js_array_elem() {
      self.check_int(index_id, index_ty);
      return elem;
    }
    if let Some((_, value)) = pruned.js_map_args() {
      return value;
    }
    match pruned.data() {
      TypeData::Array(elem) => {
        self.check_int(index_id, index_ty);
        (**elem).clone()
      },
      TypeData::Tuple(elems) => {
        let _ = index_ty;
        let elems = elems.clone();
        let shown = self.prune(&pruned).print_abbreviated();
        let hint = match self.body.exprs.get(index_id.index()) {
          Some(Expr::NumberLiteral(text)) => togi_hir::parse_tuple_index(text)
            .map_or_else(|| "`.N`".to_owned(), |index| format!("`.{index}`")),
          _ => "`.N`".to_owned(),
        };
        self.issues.push(TypeIssue::new(
          super::TUPLE_INDEX_CODE,
          format!(
            "tuples are indexed with `.N`, not `[N]`: write `{hint}` (on a `{shown}` value), or destructure it with `let (a, b) = …`"
          ),
          IssueAt::Expr(index_id),
        ));
        match self.body.exprs.get(index_id.index()) {
          Some(Expr::NumberLiteral(text)) => togi_hir::parse_tuple_index(text)
            .and_then(|index| elems.get(index).cloned())
            .unwrap_or_else(Type::extern_),
          _ => Type::extern_(),
        }
      },
      TypeData::Str => Type::string(),
      TypeData::Map(_, value) => (**value).clone(),
      TypeData::Record { fields, .. } => {
        let fields = fields.clone();
        match self.body.exprs.get(index_id.index()) {
          Some(Expr::StringLiteral(key)) => fields
            .iter()
            .find(|(name, _)| name == key)
            .map_or_else(Type::extern_, |(_, ty)| ty.clone()),
          _ => Type::extern_(),
        }
      },
      TypeData::Var(id) => {
        let id = *id;
        let elem = self.fresh();
        let array_ty = Type::array(elem.clone());
        let _ = self.bind_var(id, &array_ty);
        elem
      },
      // #46: a rigid generic parameter cannot be indexed either.
      TypeData::Param { name, .. } => {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!("cannot index a value of generic type `{name}`"),
          IssueAt::Expr(index_id),
        ));
        Type::extern_()
      },
      // ADR-0004: an undecoded `Unknown` cannot be indexed.
      TypeData::Unknown => {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          "cannot index `Unknown`; decode it first".to_owned(),
          IssueAt::Expr(index_id),
        ));
        Type::extern_()
      },
      _ => Type::extern_(),
    }
  }
}
