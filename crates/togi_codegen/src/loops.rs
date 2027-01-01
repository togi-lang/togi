use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  AssignmentOperator,
  AssignmentTarget,
  BinaryOperator,
  BindingPattern,
  Expression,
  ForStatementInit,
  ForStatementLeft,
  IdentifierReference,
  SimpleAssignmentTarget,
  Statement,
  UnaryOperator,
  UpdateOperator,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  CallArg,
  Expr,
  ExprId,
  ForIterable,
  HandlerClause,
  IfCondition,
  JsxTag,
  Pattern,
  PatternId,
  Statement as HirStatement,
};

use crate::{
  emitter::{Emitter, ExitLoop, PatternUseCtx, span_of},
  expr::value::ValueTarget,
};

impl<'a> Emitter<'a> {
  /// `let` when [`Self::loop_entry_copy`] assigns the variable
  /// (it was `loop_variable` copy kind in `nested_writes`).
  pub const fn loop_variable_kind(mutable: bool, copies: bool) -> VariableDeclarationKind {
    if mutable || copies {
      VariableDeclarationKind::Let
    } else {
      VariableDeclarationKind::Const
    }
  }

  pub fn lower_for_plain_into(
    &mut self,
    pattern: PatternId,
    iterable_expr: ExprId,
    loop_body: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let pattern_span = span_of(map.pattern_range(pattern));
    let (name, mutable) = match body.pattern(pattern) {
      Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable } =>
        (name.clone(), *mutable),
      _ => (String::new(), false),
    };
    let right = self.lower_expr(body, map, iterable_expr, sink);
    let mut body_sink = Vec::new();
    self.push_scope();
    let js = self.bind_here(&name);
    let leaving = self
      .leaving_shape(body, iterable_expr, 0)
      .below(&[crate::copies::Step::Elem]);
    let ty = self.pattern_types.get(&pattern.0).cloned();
    let copy = self.loop_entry_copy(
      pattern_span,
      &name,
      mutable,
      &js,
      ty.as_ref(),
      Some(leaving),
    );
    let kind = Self::loop_variable_kind(mutable, copy.is_some());
    body_sink.extend(copy);
    self.emit_block_contents(body, map, loop_body, &mut body_sink, ValueTarget::Discard);
    self.pop_scope();
    let left = ForStatementLeft::VariableDeclaration(self.variable_declaration_boxed(
      pattern_span,
      kind,
      &js,
      None,
    ));
    sink.push(Statement::new_for_of_statement(
      pattern_span,
      false,
      left,
      right,
      self.block_statement(pattern_span, body_sink),
      &self.builder,
    ));
  }

  #[allow(
    clippy::too_many_lines,
    reason = "both loop shapes (plain bind and pattern) in one lowering"
  )]
  pub fn lower_for_into(
    &mut self,
    pattern: PatternId,
    iterable: &ForIterable,
    loop_body: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let pattern_span = span_of(map.pattern_range(pattern));
    let plain_bind = match body.pattern(pattern) {
      Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable }
        if name != "_" && !self.pattern_is_ctor(pattern) =>
        Some((name.clone(), *mutable)),
      _ => None,
    };
    if let Some((name, _mutable)) = plain_bind
      && !Self::body_assigns_to(body, loop_body, &name, 0)
      && let ForIterable::Expr(iterable_expr) = iterable
    {
      let loop_id = self.fresh_exit_id();
      self.exit_loops.push(ExitLoop {
        id: loop_id,
        serial: self.exit_region.serial,
      });
      self.lower_for_plain_into(pattern, *iterable_expr, loop_body, body, map, sink);
      self.exit_loops.pop();
      return;
    }
    let loop_var = self.fresh_temp();
    let right = match iterable {
      ForIterable::Expr(iterable) => Some(self.lower_expr(body, map, *iterable, sink)),
      ForIterable::Range { .. } => None,
    };
    let range_parts = match iterable {
      ForIterable::Range {
        start,
        end,
        inclusive,
      } => {
        // Bounds lower into private sinks and flush in order, so
        // the end bound's statements never run before the start
        // bound is evaluated (captured first when they exist).
        let mut start_sink: Vec<Statement<'a>> = Vec::new();
        let start_expr = self.lower_expr(body, map, *start, &mut start_sink);
        let end_temp = self.fresh_temp();
        let end_span = span_of(map.expr_range(*end));
        let mut end_sink: Vec<Statement<'a>> = Vec::new();
        let end_expr = self.lower_expr(body, map, *end, &mut end_sink);
        sink.append(&mut start_sink);
        // The end bound always lands in a temp declaration before
        // the `for`, so any non-trivial end expression (a call, a
        // read) would evaluate before the for-init start; capture
        // the start first unless the end cannot observe order.
        let capture_start = !Self::is_temp_ident(&start_expr)
          && !Self::is_literal_expr(&start_expr)
          && (!end_sink.is_empty()
            || !(Self::is_temp_ident(&end_expr) || Self::is_literal_expr(&end_expr)));
        let start_expr = if capture_start {
          let start_span = span_of(map.expr_range(*start));
          self.capture_expr_temp(start_span, start_expr, sink)
        } else {
          start_expr
        };
        sink.append(&mut end_sink);
        sink.push(self.variable_statement(
          end_span,
          VariableDeclarationKind::Const,
          &end_temp,
          Some(end_expr),
        ));
        Some((start_expr, end_temp, *inclusive))
      },
      ForIterable::Expr(_) => None,
    };
    let mut body_sink = Vec::new();
    self.push_scope();
    let saved_decode_temps = std::mem::take(&mut self.decode_temps);
    {
      let mut path = Vec::new();
      self.declare_decode_temps(body, map, pattern, &loop_var, &mut path, &mut body_sink);
    }
    let mut path = Vec::new();
    let saved_use_ctx = self.pattern_use_ctx.replace(PatternUseCtx::Body(loop_body));
    let saved_subject = self.copies.pattern_subject.take();
    if let ForIterable::Expr(iterable_expr) = iterable {
      self.copies.pattern_subject = Some((
        self.pattern_subject_of_elem(body, *iterable_expr),
        Some(*iterable_expr),
      ));
    }
    self.emit_pattern_bindings(body, map, pattern, &loop_var, &mut path, &mut body_sink);
    self.copies.pattern_subject = saved_subject;
    self.pattern_use_ctx = saved_use_ctx;
    let loop_id = self.fresh_exit_id();
    self.exit_loops.push(ExitLoop {
      id: loop_id,
      serial: self.exit_region.serial,
    });
    // Bounds-check elision (Decision 2): a `for i in 0..xs.length`
    // frame lets `xs[i]` reads in the body skip their check. The
    // frame is pushed for every range loop binding a plain name
    // (eligible or not, so an inner same-named loop variable
    // shadows an outer eligible one) and popped with the loop.
    let bounds_frame = self.range_bounds_frame(pattern, iterable, loop_body, body);
    if let Some(frame) = &bounds_frame {
      self.bounds_frames.push(frame.clone());
    }
    self.emit_block_contents(body, map, loop_body, &mut body_sink, ValueTarget::Discard);
    if bounds_frame.is_some() {
      self.bounds_frames.pop();
    }
    self.exit_loops.pop();
    self.decode_temps = saved_decode_temps;
    self.pop_scope();
    let js_body = self.block_statement(pattern_span, body_sink);
    match iterable {
      ForIterable::Expr(_) => {
        let right = right.expect("iterable lowered above");
        let left = ForStatementLeft::VariableDeclaration(self.variable_declaration_boxed(
          pattern_span,
          VariableDeclarationKind::Const,
          &loop_var,
          None,
        ));
        sink.push(Statement::new_for_of_statement(
          pattern_span,
          false,
          left,
          right,
          js_body,
          &self.builder,
        ));
      },
      ForIterable::Range { .. } => {
        let parts = range_parts.expect("bounds lowered above");
        self.lower_for_range(pattern_span, &loop_var, parts, js_body, sink);
      },
    }
  }

  pub fn lower_for_range(
    &self,
    span: Span,
    loop_var: &str,
    parts: (Expression<'a>, String, bool),
    js_body: Statement<'a>,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let (start_expr, end_temp, inclusive) = parts;
    let init = ForStatementInit::VariableDeclaration(self.variable_declaration_boxed(
      span,
      VariableDeclarationKind::Let,
      loop_var,
      Some(start_expr),
    ));
    let test = Expression::new_binary_expression(
      span,
      self.ident_expr(span, loop_var),
      if inclusive {
        BinaryOperator::LessEqualThan
      } else {
        BinaryOperator::LessThan
      },
      self.ident_expr(span, &end_temp),
      &self.builder,
    );
    let update_target = SimpleAssignmentTarget::AssignmentTargetIdentifier(
      IdentifierReference::boxed(span, self.ident(loop_var), &self.builder),
    );
    let update = Expression::new_update_expression(
      span,
      UpdateOperator::Increment,
      false,
      update_target,
      &self.builder,
    );
    sink.push(Statement::new_for_statement(
      span,
      Some(init),
      Some(test),
      Some(update),
      js_body,
      &self.builder,
    ));
  }

  pub fn variable_declaration_boxed(
    &self,
    span: Span,
    kind: VariableDeclarationKind,
    js_name: &str,
    init: Option<Expression<'a>>,
  ) -> oxc_allocator::ArenaBox<'a, oxc_ast::ast::VariableDeclaration<'a>> {
    let binding = BindingPattern::new_binding_identifier(span, self.ident(js_name), &self.builder);
    let mut declarations = ArenaVec::new_in(&self.builder);
    declarations.push(oxc_ast::ast::VariableDeclarator::new(
      span,
      binding,
      None,
      init,
      false,
      &self.builder,
    ));
    oxc_ast::ast::VariableDeclaration::boxed(span, kind, declarations, false, &self.builder)
  }

  /// Emits the `#[invariant(...)]` runtime checks of the loop
  /// identified by (`condition`, `loop_body`) into `sink`, in source
  /// order (ADR-0029), mirroring the `ensures`/`requires` guard shape:
  /// `contract violation: invariant in <fn> (<text>)`.
  ///
  /// Callers place the emitted statements at the loop head, before
  /// the condition is evaluated, so they run on entry and at every
  /// iteration — including a loop whose condition is already false:
  /// reaching the head asserts the invariant even if the body never
  /// runs. (Verification initiation is guard-conditioned instead;
  /// the runtime check is deliberately stricter.)
  pub fn emit_loop_invariant_checks(
    &mut self,
    condition: IfCondition,
    loop_body: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    for index in 0 .. body.loop_invariants.len() {
      let invariant = body.loop_invariants[index].clone();
      if invariant.condition != condition || invariant.body != loop_body {
        continue;
      }
      let span = span_of(map.expr_range(invariant.expr));
      let test = self.lower_expr(body, map, invariant.expr, sink);
      sink.push(self.contract_check(span, test, "invariant", Some(&invariant.text)));
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "both while shapes (expression and let) with their head checks in one lowering"
  )]
  pub fn lower_while_into(
    &mut self,
    condition: IfCondition,
    loop_body: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let span = match condition {
      IfCondition::Expr(id) => span_of(map.expr_range(id)),
      IfCondition::Let { pattern, .. } => span_of(map.pattern_range(pattern)),
    };
    // Invariant checks lower in the scope at the loop statement,
    // before the condition and before the body scope opens.
    let mut head_sink: Vec<Statement<'a>> = Vec::new();
    self.emit_loop_invariant_checks(condition, loop_body, body, map, &mut head_sink);
    let mut body_sink = Vec::new();
    match condition {
      IfCondition::Expr(condition) => {
        // The condition lowers into a private sink: statements it
        // emits (a `match` scrutinee arm, a short-circuit branch)
        // belong inside the loop, re-evaluated every iteration —
        // never hoisted above the loop where they would run once.
        // A statement-free condition keeps the plain `while (test)`.
        let mut cond_sink: Vec<Statement<'a>> = Vec::new();
        let test = self.lower_expr(body, map, condition, &mut cond_sink);
        self.push_scope();
        let loop_id = self.fresh_exit_id();
        self.exit_loops.push(ExitLoop {
          id: loop_id,
          serial: self.exit_region.serial,
        });
        self.emit_block_contents(body, map, loop_body, &mut body_sink, ValueTarget::Discard);
        self.exit_loops.pop();
        self.pop_scope();
        if cond_sink.is_empty() && head_sink.is_empty() {
          sink.push(Statement::new_while_statement(
            span,
            test,
            self.block_statement(span, body_sink),
            &self.builder,
          ));
        } else if !head_sink.is_empty() {
          // Invariant checks precede the condition at the loop head:
          // `for (;;) { <checks> <cond stmts> if (!(test)) break; body }`.
          let mut loop_sink = head_sink;
          loop_sink.append(&mut cond_sink);
          loop_sink.push(Statement::new_if_statement(
            span,
            Expression::new_unary_expression(span, UnaryOperator::LogicalNot, test, &self.builder),
            self.block_statement(span, vec![Statement::new_break_statement(
              span,
              None,
              &self.builder,
            )]),
            None,
            &self.builder,
          ));
          loop_sink.append(&mut body_sink);
          sink.push(Statement::new_for_statement(
            span,
            None,
            None,
            None,
            self.block_statement(span, loop_sink),
            &self.builder,
          ));
        } else {
          cond_sink.push(Statement::new_if_statement(
            span,
            Expression::new_unary_expression(span, UnaryOperator::LogicalNot, test, &self.builder),
            self.block_statement(span, vec![Statement::new_break_statement(
              span,
              None,
              &self.builder,
            )]),
            None,
            &self.builder,
          ));
          cond_sink.append(&mut body_sink);
          sink.push(Statement::new_for_statement(
            span,
            None,
            None,
            None,
            self.block_statement(span, cond_sink),
            &self.builder,
          ));
        }
      },
      IfCondition::Let { pattern, value } => {
        // `while let Some(x) = next()`: the value is evaluated and
        // assigned to the subject temporary at the top of every
        // iteration, then the pattern test alone decides exit. The
        // assignment must not double as the test (`(_t = v) && …`
        // exits on a falsy payload such as `0`, `''`, or `false`),
        // and the value's own statements run inside the loop.
        let subject = self.fresh_temp();
        let mut value_sink: Vec<Statement<'a>> = Vec::new();
        let value_expr = self.lower_expr(body, map, value, &mut value_sink);
        let test = self.pattern_test(body, map, pattern, &subject, &mut Vec::new(), 0);
        self.push_scope();
        let saved_decode_temps = std::mem::take(&mut self.decode_temps);
        {
          let mut path = Vec::new();
          self.declare_decode_temps(body, map, pattern, &subject, &mut path, &mut body_sink);
        }
        let mut path = Vec::new();
        let saved_use_ctx = self.pattern_use_ctx.replace(PatternUseCtx::Body(loop_body));
        let saved_subject = self.copies.pattern_subject.take();
        self.copies.pattern_subject = Some((self.pattern_subject_of(body, value), Some(value)));
        self.emit_pattern_bindings(body, map, pattern, &subject, &mut path, &mut body_sink);
        self.copies.pattern_subject = saved_subject;
        self.pattern_use_ctx = saved_use_ctx;
        let loop_id = self.fresh_exit_id();
        self.exit_loops.push(ExitLoop {
          id: loop_id,
          serial: self.exit_region.serial,
        });
        self.emit_block_contents(body, map, loop_body, &mut body_sink, ValueTarget::Discard);
        self.exit_loops.pop();
        self.decode_temps = saved_decode_temps;
        self.pop_scope();
        let assign = Expression::new_assignment_expression(
          span,
          AssignmentOperator::Assign,
          AssignmentTarget::from(SimpleAssignmentTarget::AssignmentTargetIdentifier(
            IdentifierReference::boxed(span, self.ident(&subject), &self.builder),
          )),
          value_expr,
          &self.builder,
        );
        // Invariant checks lead the iteration, before the value is
        // evaluated (pattern bindings are not in their scope).
        let mut merged_sink = head_sink;
        merged_sink.append(&mut value_sink);
        value_sink = merged_sink;
        value_sink.push(self.expr_statement(span, assign));
        if let Some(test) = test {
          value_sink.push(Statement::new_if_statement(
            span,
            Expression::new_unary_expression(span, UnaryOperator::LogicalNot, test, &self.builder),
            self.block_statement(span, vec![Statement::new_break_statement(
              span,
              None,
              &self.builder,
            )]),
            None,
            &self.builder,
          ));
        }
        value_sink.append(&mut body_sink);
        sink.push(self.declare_temp(span, &subject));
        sink.push(Statement::new_for_statement(
          span,
          None,
          None,
          None,
          self.block_statement(span, value_sink),
          &self.builder,
        ));
      },
    }
  }

  /// Whether `object`'s type is an `Array` or `JsArray` — the
  /// object types whose `object[i]` indexing carries the runtime
  /// bounds check (Decision 2). Tuple, string, `Map` and record
  /// indexing keep their plain computed-member emission.
  pub fn is_checked_array_object(&self, object: ExprId) -> bool {
    self
      .expr_types
      .get(&object.0)
      .is_some_and(|ty| matches!(ty.data(), togi_types::TypeData::Array(_)) || ty.is_js_array())
  }

  /// Whether `object[index]` may skip its bounds check: the index
  /// is exactly the variable of an enclosing eligible
  /// `for i in 0..xs.length` frame and the object is exactly that
  /// frame's array name. The innermost frame binding the index
  /// name decides, so a shadowing loop variable never inherits
  /// an outer frame's eligibility.
  pub fn index_bounds_elided(&self, body: &Body, object: ExprId, index: ExprId) -> bool {
    let (Some(Expr::Name(array)), Some(Expr::Name(var))) = (
      body.exprs.get(object.index()),
      body.exprs.get(index.index()),
    ) else {
      return false;
    };
    self
      .bounds_frames
      .iter()
      .rev()
      .find(|(bound, _)| bound == var)
      .is_some_and(|(_, eligible)| eligible.as_deref() == Some(array.as_str()))
  }

  /// The elision frame of a `for` over `iterable`: `Some` for a
  /// range loop binding a plain name — `(var, Some(array))` when
  /// it is `for var in 0..array.length` (exclusive, zero start)
  /// over a checked array the body never writes, `(var, None)`
  /// otherwise (the frame still shadows outer eligibility).
  fn range_bounds_frame(
    &self,
    pattern: PatternId,
    iterable: &ForIterable,
    loop_body: ExprId,
    body: &Body,
  ) -> Option<(String, Option<String>)> {
    let ForIterable::Range {
      start,
      end,
      inclusive,
    } = iterable
    else {
      return None;
    };
    let var = match body.pattern(pattern) {
      Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } if name != "_" => name.clone(),
      _ => return None,
    };
    if *inclusive {
      return Some((var, None));
    }
    let starts_at_zero = matches!(
      body.exprs.get(start.index()),
      Some(Expr::NumberLiteral(text))
        if text.replace('_', "").parse::<i64>() == Ok(0)
    );
    let array = match body.exprs.get(end.index()) {
      Some(Expr::Member {
        object,
        name: member,
      }) if member == "length" => match body.exprs.get(object.index()) {
        Some(Expr::Name(array)) if self.is_checked_array_object(*object) =>
          Some((array.clone(), *object)),
        _ => None,
      },
      _ => None,
    };
    let eligible = starts_at_zero
      .then_some(array)
      .flatten()
      .and_then(|(array, object)| {
        // A `JsArray` is a live JS reference: an alias
        // (`let ys = xs`) shares it, and an outer closure,
        // handler, or JS call holding it can shrink it mid-loop
        // without the body scan ever seeing a write. Elision is
        // therefore only ever sound for a value-semantics
        // `Array`, where `togi/mutable-capture` guarantees no
        // outer closure/handler can mutate a local `xs` — never
        // elide a live `JsArray` at all.
        let live = self
          .expr_types
          .get(&object.0)
          .is_some_and(togi_types::Type::is_js_array);
        (!live && !self.loop_body_blocks_elision(body, loop_body, &array, &var, 0)).then_some(array)
      });
    Some((var, eligible))
  }

  /// Whether one call/`new` argument lets the loop array (or a
  /// closure capturing it or the loop variable) escape to code
  /// outside the scan's sight.
  fn elision_arg_escapes(body: &Body, value: ExprId, array: &str, index: &str) -> bool {
    matches!(body.exprs.get(value.index()), Some(Expr::Name(name)) if name == array)
      || (matches!(body.exprs.get(value.index()), Some(Expr::Closure { .. }))
        && Self::expr_mentions(body, value, &[array.to_owned(), index.to_owned()], 0))
  }

  /// Whether `root` (a loop body) does anything that could make
  /// `array[index]` (the loop variable) out of bounds on a later
  /// iteration — the conservative scan behind elision: any write
  /// rooted at `array` or `index`, any binding shadowing either
  /// name, a mutating method call on `array`, `array` handed to
  /// a call (or a closure capturing either name handed to a
  /// call), or `eval`. Anything
  /// unexpected (depth overflow included) counts as blocking:
  /// elision must be 100% sound.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, mirroring the other body walks"
  )]
  fn loop_body_blocks_elision(
    &self,
    body: &Body,
    root: ExprId,
    array: &str,
    index: &str,
    depth: usize,
  ) -> bool {
    if depth > 512 {
      return true;
    }
    let Some(expr) = body.exprs.get(root.index()) else {
      return true;
    };
    match expr {
      Expr::Block { statements, tail } =>
        statements
          .iter()
          .any(|stmt| self.stmt_blocks_elision(body, stmt, array, index, depth + 1))
          || tail
            .is_some_and(|tail| self.loop_body_blocks_elision(body, tail, array, index, depth + 1)),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) =>
            self.loop_body_blocks_elision(body, *condition, array, index, depth + 1),
          IfCondition::Let { pattern, value } =>
            self.pattern_binds_name(body, *pattern, array)
              || self.pattern_binds_name(body, *pattern, index)
              || self.loop_body_blocks_elision(body, *value, array, index, depth + 1),
        };
        in_condition
          || self.loop_body_blocks_elision(body, *then_branch, array, index, depth + 1)
          || else_branch.is_some_and(|else_id| {
            self.loop_body_blocks_elision(body, else_id, array, index, depth + 1)
          })
      },
      Expr::Match { subject, arms } =>
        self.loop_body_blocks_elision(body, *subject, array, index, depth + 1)
          || arms.iter().any(|arm| {
            self.pattern_binds_name(body, arm.pattern, array)
              || self.pattern_binds_name(body, arm.pattern, index)
              || arm.guard.is_some_and(|guard| {
                self.loop_body_blocks_elision(body, guard, array, index, depth + 1)
              })
              || self.loop_body_blocks_elision(body, arm.body, array, index, depth + 1)
          }),
      Expr::Closure {
        params,
        body: inner,
        ..
      } =>
        params.iter().any(|param| {
          param.name == array
            || param.name == index
            || param.pattern.is_some_and(|pattern| {
              self.pattern_binds_name(body, pattern, array)
                || self.pattern_binds_name(body, pattern, index)
            })
        }) || self.loop_body_blocks_elision(body, *inner, array, index, depth + 1),
      Expr::Unsafe(inner) => self.loop_body_blocks_elision(body, *inner, array, index, depth + 1),
      Expr::Handle { expr, clauses } =>
        self.loop_body_blocks_elision(body, *expr, array, index, depth + 1)
          || clauses.iter().any(|clause| {
            let (params, clause_body) = match clause {
              HandlerClause::Operation { params, body, .. }
              | HandlerClause::Return { params, body } => (params, *body),
            };
            params.iter().any(|param| {
              param.name == array
                || param.name == index
                || param.pattern.is_some_and(|pattern| {
                  self.pattern_binds_name(body, pattern, array)
                    || self.pattern_binds_name(body, pattern, index)
                })
            }) || self.loop_body_blocks_elision(body, clause_body, array, index, depth + 1)
          }),
      Expr::Call { callee, args, .. } => {
        const MUTATING: [&str; 13] = [
          "push",
          "pop",
          "shift",
          "unshift",
          "splice",
          "sort",
          "reverse",
          "fill",
          "copyWithin",
          "clear",
          "remove",
          "add",
          "delete",
        ];
        let mutating_receiver = matches!(
          body.exprs.get(callee.index()),
          Some(Expr::Member { object, name })
            if MUTATING.contains(&name.as_str())
              && matches!(body.exprs.get(object.index()), Some(Expr::Name(receiver)) if receiver == array)
        );
        let eval_call = matches!(
          body.exprs.get(callee.index()),
          Some(Expr::Name(name)) if name == "eval"
        );
        let escapes = args.iter().any(|arg| {
          let value = match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              *value,
          };
          Self::elision_arg_escapes(body, value, array, index)
        });
        mutating_receiver
          || eval_call
          || escapes
          || self.loop_body_blocks_elision(body, *callee, array, index, depth + 1)
          || args.iter().any(|arg| {
            let value = match arg {
              CallArg::Positional(value)
              | CallArg::Spread(value)
              | CallArg::Named { value, .. } => value,
            };
            self.loop_body_blocks_elision(body, *value, array, index, depth + 1)
          })
      },
      Expr::Pipe { left, right } =>
        matches!(body.exprs.get(left.index()), Some(Expr::Name(name)) if name == array)
          || self.loop_body_blocks_elision(body, *left, array, index, depth + 1)
          || self.loop_body_blocks_elision(body, *right, array, index, depth + 1),
      Expr::Binary { left, right, .. } =>
        self.loop_body_blocks_elision(body, *left, array, index, depth + 1)
          || self.loop_body_blocks_elision(body, *right, array, index, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => self.loop_body_blocks_elision(body, *arg, array, index, depth + 1),
      Expr::Return(value) => value
        .is_some_and(|value| self.loop_body_blocks_elision(body, value, array, index, depth + 1)),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| self.loop_body_blocks_elision(body, *e, array, index, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| self.loop_body_blocks_elision(body, f.value(), array, index, depth + 1)),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, JsxTag::Component(component) if self.loop_body_blocks_elision(body, *component, array, index, depth + 1))
          || attributes.iter().any(|attribute| {
            self.loop_body_blocks_elision(body, attribute.value(), array, index, depth + 1)
          })
          || children
            .iter()
            .any(|e| self.loop_body_blocks_elision(body, *e, array, index, depth + 1)),
      Expr::Template { exprs, tag, .. } => tag
        .iter()
        .chain(exprs.iter())
        .any(|e| self.loop_body_blocks_elision(body, *e, array, index, depth + 1)),
      Expr::Range { start, end, .. } =>
        self.loop_body_blocks_elision(body, *start, array, index, depth + 1)
          || self.loop_body_blocks_elision(body, *end, array, index, depth + 1),
      Expr::New { callee, args } =>
        args
          .iter()
          .any(|arg| Self::elision_arg_escapes(body, *arg, array, index))
          || self.loop_body_blocks_elision(body, *callee, array, index, depth + 1)
          || args
            .iter()
            .any(|arg| self.loop_body_blocks_elision(body, *arg, array, index, depth + 1)),
      Expr::Index {
        object: obj_id,
        index: idx_id,
      } =>
        self.loop_body_blocks_elision(body, *obj_id, array, index, depth + 1)
          || self.loop_body_blocks_elision(body, *idx_id, array, index, depth + 1),
      Expr::Member { object, .. } =>
        self.loop_body_blocks_elision(body, *object, array, index, depth + 1),
      Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue => false,
      // Anything unexpected blocks elision (see the doc comment).
      Expr::ImportMeta | Expr::Unsupported { .. } => true,
    }
  }

  fn stmt_blocks_elision(
    &self,
    body: &Body,
    stmt: &HirStatement,
    array: &str,
    index: &str,
    depth: usize,
  ) -> bool {
    if depth > 512 {
      return true;
    }
    match stmt {
      HirStatement::Let {
        pattern,
        init,
        else_block,
        ..
      } =>
        self.pattern_binds_name(body, *pattern, array)
          || self.pattern_binds_name(body, *pattern, index)
          || self.loop_body_blocks_elision(body, *init, array, index, depth + 1)
          || else_block.is_some_and(|else_id| {
            self.loop_body_blocks_elision(body, else_id, array, index, depth + 1)
          }),
      HirStatement::Assign { target, value, .. } => {
        let root = target_root_name(body, *target);
        root.as_deref() == Some(array)
          || root.as_deref() == Some(index)
          || self.loop_body_blocks_elision(body, *target, array, index, depth + 1)
          || self.loop_body_blocks_elision(body, *value, array, index, depth + 1)
      },
      HirStatement::Expr(expr) =>
        self.loop_body_blocks_elision(body, *expr, array, index, depth + 1),
      HirStatement::Return(value) => value
        .is_some_and(|value| self.loop_body_blocks_elision(body, value, array, index, depth + 1)),
      HirStatement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        let in_iterable = match iterable {
          ForIterable::Expr(iterable) =>
            self.loop_body_blocks_elision(body, *iterable, array, index, depth + 1),
          ForIterable::Range { start, end, .. } =>
            self.loop_body_blocks_elision(body, *start, array, index, depth + 1)
              || self.loop_body_blocks_elision(body, *end, array, index, depth + 1),
        };
        self.pattern_binds_name(body, *pattern, array)
          || self.pattern_binds_name(body, *pattern, index)
          || in_iterable
          || self.loop_body_blocks_elision(body, *loop_body, array, index, depth + 1)
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) =>
            self.loop_body_blocks_elision(body, *condition, array, index, depth + 1),
          IfCondition::Let { pattern, value } =>
            self.pattern_binds_name(body, *pattern, array)
              || self.pattern_binds_name(body, *pattern, index)
              || self.loop_body_blocks_elision(body, *value, array, index, depth + 1),
        };
        in_condition || self.loop_body_blocks_elision(body, *loop_body, array, index, depth + 1)
      },
      HirStatement::LocalFn { name, definition } =>
        name == array
          || name == index
          || self.loop_body_blocks_elision(body, *definition, array, index, depth + 1),
      HirStatement::Break | HirStatement::Continue | HirStatement::Unsupported { .. } => false,
    }
  }
}

/// The bare name at the root of a member/index chain (`xs[i].f`
/// roots at `xs`), if the chain bottoms out at a name.
fn target_root_name(body: &Body, mut id: ExprId) -> Option<String> {
  loop {
    match body.exprs.get(id.index())? {
      Expr::Member { object, .. } | Expr::Index { object, .. } => id = *object,
      Expr::Name(name) => return Some(name.clone()),
      _ => return None,
    }
  }
}
