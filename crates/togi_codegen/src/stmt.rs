use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  AssignmentOperator,
  AssignmentTarget,
  BindingPattern,
  Expression,
  FunctionBody,
  IdentifierReference,
  SimpleAssignmentTarget,
  Statement,
  UnaryOperator,
  VariableDeclarationKind,
};
use oxc_span::{SPAN, Span};
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  Expr,
  ExprId,
  Pattern,
  PatternId,
  Statement as HirStatement,
};

use crate::{
  effects::handle::HandleParts,
  emitter::{Emitter, assignment_operator, binary_operator, span_of},
  expr::{
    intrinsic::IntrinsicParts,
    match_expr::MatchParts,
    value::{IfParts, ValueTarget},
  },
};

/// One struct declaration's field shape for type-directed deep
/// value-semantics copies: `(runtime key, type)` pairs in declaration
/// order, with an empty key for a one-field newtype's payload. Generic
/// parameters are substituted with a use's type arguments when read.
#[derive(Debug, Clone)]
pub struct CopyShape {
  pub generic_params: Vec<String>,
  pub fields: Vec<(String, togi_types::Type)>,
}

impl<'a> Emitter<'a> {
  pub fn variable_statement(
    &self,
    span: Span,
    kind: VariableDeclarationKind,
    js_name: &str,
    init: Option<Expression<'a>>,
  ) -> Statement<'a> {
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
    Statement::new_variable_declaration(span, kind, declarations, false, &self.builder)
  }

  pub fn declare_temp(&self, span: Span, js_name: &str) -> Statement<'a> {
    self.variable_statement(span, VariableDeclarationKind::Let, js_name, None)
  }

  /// The pre-binding temporary for a `let` named `name`: the name
  /// itself, unless it is reserved in a JavaScript module, in which
  /// case a fresh temporary stands in and the binding reads it back.
  pub fn let_temp_name(&mut self, name: &str) -> String {
    if togi_hir::is_js_reserved_word(name) {
      self.fresh_temp()
    } else {
      name.to_owned()
    }
  }

  pub fn expr_statement(&self, span: Span, expr: Expression<'a>) -> Statement<'a> {
    Statement::new_expression_statement(span, expr, &self.builder)
  }

  pub fn assign_to(&self, span: Span, js_name: &str, value: Expression<'a>) -> Statement<'a> {
    let target = AssignmentTarget::from(SimpleAssignmentTarget::AssignmentTargetIdentifier(
      IdentifierReference::boxed(span, self.ident(js_name), &self.builder),
    ));
    self.expr_statement(
      span,
      Expression::new_assignment_expression(
        span,
        AssignmentOperator::Assign,
        target,
        value,
        &self.builder,
      ),
    )
  }

  pub fn block_statement(&self, span: Span, statements: Vec<Statement<'a>>) -> Statement<'a> {
    let mut body = ArenaVec::new_in(&self.builder);
    for statement in statements {
      body.push(statement);
    }
    Statement::new_block_statement(span, body, &self.builder)
  }

  /// The `else` counterpart of a branch's statements: a branch that is
  /// a single `if` stays an `if`, so chains print as `else if` rather
  /// than `else { if … }`; anything else keeps its block. A single
  /// statement carries no hoisted declarations (those would precede
  /// the `if` in the branch sink), so unwrapping cannot change which
  /// scope a declaration lands in.
  pub fn else_statement(&self, span: Span, mut statements: Vec<Statement<'a>>) -> Statement<'a> {
    if let [Statement::IfStatement(_)] = statements.as_slice() {
      return statements
        .pop()
        .expect("else_statement unwraps a verified single statement");
    }
    self.block_statement(span, statements)
  }

  pub fn function_body_boxed(
    &self,
    span: Span,
    statements: Vec<Statement<'a>>,
  ) -> oxc_allocator::ArenaBox<'a, FunctionBody<'a>> {
    let mut body = ArenaVec::new_in(&self.builder);
    for statement in statements {
      body.push(statement);
    }
    FunctionBody::boxed(span, ArenaVec::new_in(&self.builder), body, &self.builder)
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per statement kind, the assignment arm included"
  )]
  pub fn lower_statement_into(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    stmt: &HirStatement,
    sink: &mut Vec<Statement<'a>>,
  ) {
    match stmt {
      HirStatement::LocalFn { name, definition } => {
        let (name, definition) = (name.clone(), *definition);
        self.emit_local_fn(&name, definition, body, map, sink);
      },
      HirStatement::Let {
        pattern,
        init,
        else_block,
        ..
      } => {
        let (pattern, init, else_block) = (*pattern, *init, *else_block);
        self.lower_let_into(pattern, init, else_block, body, map, sink);
      },
      HirStatement::Assign {
        target,
        operator,
        value,
      } => {
        let (target, operator, value) = (*target, *operator, *value);
        let span = span_of(map.expr_range(target));
        // The right-hand side lowers into a private sink. When it
        // emitted statements (a `match`, an `if`, a block), those
        // statements must run after the target reference — and, for
        // a compound or indexed assignment, after the target's
        // object/index/old value are captured — otherwise the
        // right-hand side's mutations leak into the target the
        // final statement reads (`xs[i] = match … { i = 2; … }`
        // wrote through the new `i`). Statement-free right-hand
        // sides keep the existing single-statement emission.
        let mut value_sink: Vec<Statement<'a>> = Vec::new();
        let rhs = self.lower_expr(body, map, value, &mut value_sink);
        // A function stored into a JavaScript-side object is that
        // object's to call, with no evidence it can pass: bind it
        // to the evidence in scope here (ADR-0016). The copies
        // below still see the written value expression.
        let rhs = if operator.is_none()
          && self.arg_needs_unbound_evidence(value)
          && self.target_object_is_js(body, target)
        {
          self.evidence_bound_value(span, value, rhs)
        } else {
          rhs
        };
        // Value semantics (ADR-0006): a plain `b = a` of a
        // collection read from an existing binding/member copies.
        let rhs = if operator.is_none() {
          let rhs = self.transfer_copy(body, span, value, rhs);
          match self.access_path_for(body, target) {
            Some((root, path)) => self.entry_copy(body, span, value, rhs, &root, &path),
            None => rhs,
          }
        } else {
          rhs
        };
        let temp_name = |expr: &Expression<'a>| match expr {
          Expression::Identifier(reference) => reference.name.as_str().to_owned(),
          _ => unreachable!("capture_expr_temp returns an identifier"),
        };
        let force_temp = |emitter: &mut Self, id: ExprId, sink: &mut Vec<Statement<'a>>| {
          let mut private: Vec<Statement<'a>> = Vec::new();
          let expr = emitter.lower_expr(body, map, id, &mut private);
          sink.append(&mut private);
          let id_span = span_of(map.expr_range(id));
          emitter.capture_expr_temp(id_span, expr, sink)
        };
        let finish = |emitter: &Self,
                      sink: &mut Vec<Statement<'a>>,
                      target_expr: AssignmentTarget<'a>,
                      old: Option<Expression<'a>>,
                      rhs: Expression<'a>| {
          // With a captured old value the stored value is
          // `old <op> rhs` under a plain assignment; using the
          // compound operator too would add the current target
          // value a second time.
          let (value, assign_op) = match (operator, old) {
            (Some(op), Some(old)) => (
              Expression::new_binary_expression(
                span,
                old,
                binary_operator(op),
                rhs,
                &emitter.builder,
              ),
              AssignmentOperator::Assign,
            ),
            _ => (rhs, assignment_operator(operator)),
          };
          sink.push(emitter.expr_statement(
            span,
            Expression::new_assignment_expression(
              span,
              assign_op,
              target_expr,
              value,
              &emitter.builder,
            ),
          ));
        };
        // `.0` on a one-field newtype is the binding/access itself
        // (ADR-0021): unwrap any chain of them before dispatching,
        // so `mid.0 = …` lowers as `mid = …` and `s.id.0 = …` as
        // `s.id = …` — capturing the object into a `const` temp and
        // assigning to it would throw for a statement-producing
        // right-hand side.
        let mut target = target;
        while let Some(Expr::Member { object, name }) = body.exprs.get(target.index()).cloned() {
          if self.is_newtype_zero(object, &name) {
            target = object;
          } else {
            break;
          }
        }
        // A store through `r.get().field` / `r.get()[i]` is not a
        // pure read: suppress the `Ref.get()` peephole while the
        // target lowers, keeping the cloning `get()` lowering.
        let _ref_get_peephole_suppression = crate::expr::RefGetPeepholeSuppression::new();
        match body.expr(target).clone() {
          Expr::Index { object, index } if !value_sink.is_empty() => {
            let object_temp = force_temp(self, object, sink);
            let object_name = temp_name(&object_temp);
            let index_temp = force_temp(self, index, sink);
            let index_name = temp_name(&index_temp);
            // Bounds-check the captured object/index before the
            // right-hand side runs (Decision 2, as in
            // `lower_assignment_target`).
            if self.is_checked_array_object(object)
              && !self.index_bounds_elided(body, object, index)
            {
              sink.push(self.bounds_check_statement(span, &object_name, &index_name));
            }
            let target_expr = self.assignment_target(
              span,
              Expression::new_computed_member_expression(
                span,
                self.ident_expr(span, &object_name),
                self.ident_expr(span, &index_name),
                false,
                &self.builder,
              ),
            );
            let old = operator.map(|_| {
              let current = Expression::new_computed_member_expression(
                span,
                self.ident_expr(span, &object_name),
                self.ident_expr(span, &index_name),
                false,
                &self.builder,
              );
              self.capture_expr_temp(span, current, sink)
            });
            sink.append(&mut value_sink);
            finish(self, sink, target_expr, old, rhs);
          },
          Expr::Member { object, name } if !value_sink.is_empty() => {
            let object_temp = force_temp(self, object, sink);
            let object_name = temp_name(&object_temp);
            // `.0` on a newtype writes the captured object itself.
            let (target_expr, old) = if self.is_newtype_zero(object, &name) {
              let target_expr = self.assignment_target(span, self.ident_expr(span, &object_name));
              let old = operator
                .map(|_| self.capture_expr_temp(span, self.ident_expr(span, &object_name), sink));
              (target_expr, old)
            } else {
              let target_expr = self.assignment_target(
                span,
                self.member_expr(span, self.ident_expr(span, &object_name), &name),
              );
              let old = operator.map(|_| {
                let current = self.member_expr(span, self.ident_expr(span, &object_name), &name);
                self.capture_expr_temp(span, current, sink)
              });
              (target_expr, old)
            };
            sink.append(&mut value_sink);
            finish(self, sink, target_expr, old, rhs);
          },
          Expr::Name(name) if !value_sink.is_empty() && operator.is_some() => {
            let js = self.lookup(&name);
            let old = self.capture_expr_temp(span, self.ident_expr(span, &js), sink);
            sink.append(&mut value_sink);
            finish(
              self,
              sink,
              self.assignment_target(span, self.ident_expr(span, &js)),
              Some(old),
              rhs,
            );
          },
          _ => {
            let lowered_target = self.lower_assignment_target(span, target, body, map, sink);
            sink.append(&mut value_sink);
            finish(self, sink, lowered_target, None, rhs);
          },
        }
      },
      HirStatement::Expr(expr) => {
        let expr = *expr;
        self.lower_expr_statement_into(expr, body, map, sink);
      },
      HirStatement::Return(value) => {
        if let Some(value) = value
          && self.emit_inline_return_resume(*value, body, map, sink)
        {
        } else if self.tco.is_some()
          && let Some(value) = value
          && matches!(
            body.expr(*value),
            Expr::Call { .. }
              | Expr::Return(_)
              | Expr::If { .. }
              | Expr::Match { .. }
              | Expr::Block { .. }
              | Expr::Unsafe(_)
          )
        {
          self.emit_value_to(*value, ValueTarget::Return, body, map, sink);
        } else {
          let argument = value.map(|value| self.lower_expr(body, map, value, sink));
          self.emit_exit_return_into(SPAN, argument, body, map, sink);
        }
      },
      HirStatement::Break => {
        self.emit_exit_loop(SPAN, "break", sink);
      },
      HirStatement::Continue => {
        self.emit_exit_loop(SPAN, "continue", sink);
      },
      HirStatement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        let (pattern, iterable, loop_body) = (*pattern, iterable.clone(), *loop_body);
        self.lower_for_into(pattern, &iterable, loop_body, body, map, sink);
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let (condition, loop_body) = (*condition, *loop_body);
        self.lower_while_into(condition, loop_body, body, map, sink);
      },
      HirStatement::Unsupported { .. } => {
        sink.push(Statement::new_empty_statement(SPAN, &self.builder));
      },
    }
  }

  pub fn lower_expr_statement_into(
    &mut self,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    if self.emit_throw_for_never(body, map, id, sink) {
      return;
    }
    if self.is_never_statement_expr(body, id) {
      self.lower_expr(body, map, id, sink);
      return;
    }
    let span = span_of(map.expr_range(id));
    match body.expr(id).clone() {
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        self.lower_if_statement(
          IfParts {
            condition,
            then_branch,
            else_branch,
            span,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Match { subject, arms } => {
        self.lower_match_into(
          MatchParts {
            id,
            subject,
            arms: &arms,
            target: ValueTarget::Discard,
            span,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Unsafe(block) => {
        self.push_inline_scope();
        self.emit_block_contents(body, map, block, sink, ValueTarget::Discard);
        self.pop_scope();
      },
      Expr::Block { .. } => {
        self.push_inline_scope();
        self.emit_block_contents(body, map, id, sink, ValueTarget::Discard);
        self.pop_scope();
      },
      Expr::Handle { expr, clauses } => {
        self.lower_handle_to(
          HandleParts {
            id,
            expr,
            clauses: &clauses,
            target: &ValueTarget::Discard,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Try(argument) => {
        self.lower_try(argument, span, body, map, sink);
      },
      Expr::Propagate(argument) => {
        self.lower_propagate(id, argument, span, body, map, sink);
      },
      Expr::Call { callee, args, .. } if self.intrinsic_calls.contains_key(&id.0) => {
        if let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()).cloned() {
          let _ = self.lower_intrinsic(
            IntrinsicParts {
              id,
              object,
              name: &name,
              args: &args,
              span,
            },
            body,
            map,
            sink,
          );
        }
      },
      _ => {
        let value = self.lower_expr(body, map, id, sink);
        sink.push(self.expr_statement(span, value));
      },
    }
  }

  /// Loads the plain-object struct declarations among the nominal
  /// types in the current body (the `load_eq_shapes` walk, without
  /// the `Eq` restriction): a `struct` whose runtime value is an
  /// object, i.e. not a one-field newtype, with their field shapes
  /// for the copies module's type-directed descent.
  pub fn load_plain_object_nominals(&mut self, db: &dyn togi_db::Db) {
    use std::collections::{BTreeMap, BTreeSet};

    self.plain_object_nominals = BTreeSet::new();
    self.newtype_nominals = BTreeSet::new();
    self.copy_shapes = BTreeMap::new();

    let mut queue: Vec<togi_types::DeclKey> = Vec::new();
    for ty in self.expr_types.values() {
      crate::derive::collect_nominals(ty, &mut queue, 0);
    }
    for ty in &self.body_param_types {
      crate::derive::collect_nominals(ty, &mut queue, 0);
    }
    // This module's own plain-object structs are classified too, so
    // a same-module struct resolves by identity even when the
    // nominal never appears in an expression type (handler-clause
    // parameters carry no resolved type at their seam).
    if let Some(file) = togi_db::package_file(db, self.package, self.from_path.clone()) {
      let tree = togi_hir::module_item_tree(db, file);
      for item in &tree.items {
        if let togi_hir::Item::Struct(item) = item
          && !(item.fields.len() == 1 && item.fields[0].name.is_none())
        {
          queue.push(togi_types::DeclKey::new(
            self.from_path.clone(),
            item.name.clone(),
          ));
        }
      }
    }
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    while let Some(decl) = queue.pop() {
      if decl.module == "core" || !seen.insert((decl.module.clone(), decl.name.clone())) {
        continue;
      }
      let Some(file) = togi_db::package_file(db, self.package, decl.module.clone()) else {
        continue;
      };
      let tree = togi_hir::module_item_tree(db, file);
      let struct_item = tree.items.iter().find_map(|item| match item {
        togi_hir::Item::Struct(item) if item.name == decl.name => Some(item.clone()),
        _ => None,
      });
      let Some(item) = struct_item else {
        continue;
      };
      let is_plain_struct = !(item.fields.len() == 1 && item.fields[0].name.is_none());
      if is_plain_struct {
        self
          .plain_object_nominals
          .insert((decl.module.clone(), decl.name.clone()));
      } else {
        self
          .newtype_nominals
          .insert((decl.module.clone(), decl.name.clone()));
      }
      // Deep value-semantics copies (issue #1) read nested field
      // types from the declaration, transitively: queue every
      // nominal the fields mention so nested shapes load too.
      let fields = togi_types::struct_fields(db, self.package, file, item.id);
      let mut nested: Vec<togi_types::DeclKey> = Vec::new();
      for field in &fields.fields {
        crate::derive::collect_nominals(&field.ty, &mut nested, 0);
      }
      queue.extend(nested);
      self
        .copy_shapes
        .insert((decl.module.clone(), decl.name), CopyShape {
          generic_params: item.generic_params,
          fields: fields
            .fields
            .iter()
            .map(|field| (field.name.clone().unwrap_or_default(), field.ty.clone()))
            .collect(),
        });
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per let shape, like the other lowering helpers"
  )]
  pub fn lower_let_into(
    &mut self,
    pattern: PatternId,
    init: ExprId,
    else_block: Option<ExprId>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let pattern_span = span_of(map.pattern_range(pattern));
    let init_span = span_of(map.expr_range(init));
    match body.pattern(pattern).clone() {
      Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable }
        if name != "_" && !self.pattern_is_ctor(pattern) =>
      {
        let kind = if mutable {
          VariableDeclarationKind::Let
        } else {
          VariableDeclarationKind::Const
        };
        if self.is_pure(body, init, 0) {
          // Value semantics (ADR-0006): `let b = a` of a collection
          // read from an existing binding/member copies, so later
          // mutation of `a` cannot leak into `b`. Fresh literals
          // and primitives pass through untouched.
          let value = self.lower_expr(body, map, init, sink);
          let value = self.transfer_copy(body, init_span, init, value);
          let value = if mutable {
            self.entry_copy(body, init_span, init, value, &name, &[])
          } else {
            value
          };
          let js = self.bind_let_here(&name);
          sink.push(self.variable_statement(pattern_span, kind, &js, Some(value)));
        } else if self.direct_match_let_target(body, init, &name) {
          // A reserved name needs a fresh pre-binding temporary.
          let temp = self.let_temp_name(&name);
          sink.push(self.declare_temp(init_span, &temp));
          self.assign_expr_to(init, &temp, body, map, sink);
          let js = self.bind_let_here(&name);
          if js != temp {
            let value = self.ident_expr(init_span, &temp);
            let value = self.transfer_copy(body, init_span, init, value);
            let value = if mutable {
              self.entry_copy(body, init_span, init, value, &name, &[])
            } else {
              value
            };
            sink.push(self.variable_statement(pattern_span, kind, &js, Some(value)));
          } else if self.copy_needed(body, init, mutable.then_some(name.as_str())) {
            // The temp already carries the binding's name: copy the
            // (possibly aliasing) result in place.
            let value = self.ident_expr(init_span, &temp);
            let value = self.transfer_copy(body, init_span, init, value);
            let value = if mutable {
              self.entry_copy(body, init_span, init, value, &name, &[])
            } else {
              value
            };
            sink.push(self.assign_to(init_span, &temp, value));
          }
        } else {
          let temp = self.fresh_temp();
          sink.push(self.declare_temp(init_span, &temp));
          self.assign_expr_to(init, &temp, body, map, sink);
          let js = self.bind_let_here(&name);
          let value = self.ident_expr(init_span, &temp);
          let value = self.transfer_copy(body, init_span, init, value);
          let value = if mutable {
            self.entry_copy(body, init_span, init, value, &name, &[])
          } else {
            value
          };
          sink.push(self.variable_statement(pattern_span, kind, &js, Some(value)));
        }
      },
      Pattern::Bind { .. } | Pattern::Identifier { .. } | Pattern::Wildcard => {
        let value = self.lower_expr(body, map, init, sink);
        sink.push(self.expr_statement(init_span, value));
      },
      _ => {
        let subject = if self.is_simple_name(body, init)
          && let Some(Expr::Name(init_name)) = body.exprs.get(init.index())
        {
          self.lookup(init_name)
        } else {
          let subject = self.fresh_temp();
          if self.is_pure(body, init, 0) {
            let value = self.lower_expr(body, map, init, sink);
            sink.push(self.variable_statement(
              init_span,
              VariableDeclarationKind::Const,
              &subject,
              Some(value),
            ));
          } else {
            sink.push(self.declare_temp(init_span, &subject));
            self.assign_expr_to(init, &subject, body, map, sink);
          }
          subject
        };
        let saved_decode_temps = std::mem::take(&mut self.decode_temps);
        {
          let mut path = Vec::new();
          self.declare_decode_temps(body, map, pattern, &subject, &mut path, sink);
        }
        if let Some(else_id) = else_block
          && let Some(test) = self.pattern_test(body, map, pattern, &subject, &mut Vec::new(), 0)
        {
          let negated = Expression::new_unary_expression(
            pattern_span,
            UnaryOperator::LogicalNot,
            test,
            &self.builder,
          );
          let mut else_sink = Vec::new();
          self.push_scope();
          self.emit_block_contents(body, map, else_id, &mut else_sink, ValueTarget::Discard);
          self.pop_scope();
          sink.push(Statement::new_if_statement(
            pattern_span,
            negated,
            self.block_statement(pattern_span, else_sink),
            None,
            &self.builder,
          ));
        }
        let saved_subject = self.copies.pattern_subject.take();
        self.copies.pattern_subject = Some((self.pattern_subject_of(body, init), Some(init)));
        let mut path = Vec::new();
        self.emit_pattern_bindings(body, map, pattern, &subject, &mut path, sink);
        self.copies.pattern_subject = saved_subject;
        self.decode_temps = saved_decode_temps;
      },
    }
  }
}
