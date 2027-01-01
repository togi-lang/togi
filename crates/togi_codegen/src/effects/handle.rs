use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  Expression,
  ObjectPropertyKind,
  SpreadElement,
  Statement,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, ExprId};

use crate::{
  emitter::{Emitter, span_of},
  expr::value::ValueTarget,
};

/// The parts of a `handle` lowering, bundled for the helpers.
#[derive(Clone, Copy)]
pub struct HandleParts<'a> {
  /// The `handle` expression itself (its clause effects key it).
  pub id: ExprId,
  /// The handled expression.
  pub expr: ExprId,
  /// The handler clauses, in order.
  pub clauses: &'a [togi_hir::HandlerClause],
  /// Where the handled value goes.
  pub target: &'a ValueTarget,
}

impl<'a> Emitter<'a> {
  /// The handlers object a `handle` builds: the outer evidence
  /// spread (when there is one), then one `{ Page: { op: arrow } }`
  /// entry per handled effect, clauses grouped by effect name in
  /// first-appearance order. Clause arrows are lowered with the
  /// outer evidence in scope, so clause bodies run as ordinary
  /// enclosing code (ADR-0007).
  #[allow(
    clippy::too_many_arguments,
    reason = "the handle parts bundled like the other lowering helpers"
  )]
  pub fn handlers_object(
    &mut self,
    span: Span,
    clauses: &[togi_hir::HandlerClause],
    clause_effects: &[(String, String)],
    ctl_effects: &[(String, String)],
    ctl_async: bool,
    body: &Body,
    map: &BodySourceMap,
  ) -> Expression<'a> {
    let mut properties = ArenaVec::new_in(&self.builder);
    if let Some(evidence) = &self.evidence {
      let spread = self.ident_expr(span, evidence);
      properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
        span,
        spread,
        &self.builder,
      )));
    }
    let mut groups: Vec<(String, Vec<(String, Expression<'a>)>)> = Vec::new();
    let mut effects = clause_effects.iter();
    for clause in clauses {
      let togi_hir::HandlerClause::Operation {
        name,
        params,
        body: clause_body,
      } = clause
      else {
        continue;
      };
      let Some((effect, _)) = effects.next() else {
        continue;
      };
      let with_resume = ctl_effects
        .iter()
        .any(|(ctl_effect, ctl_op)| ctl_effect == effect && ctl_op == name);
      let arrow = self.lower_clause_arrow(
        body,
        map,
        span,
        params,
        *clause_body,
        with_resume,
        ctl_async,
        false,
        false,
        false,
      );
      let group_index = groups
        .iter()
        .position(|(seen, _)| seen == effect)
        .unwrap_or_else(|| {
          groups.push((effect.clone(), Vec::new()));
          groups.len() - 1
        });
      groups[group_index].1.push((name.clone(), arrow));
    }
    for (effect, operations) in groups {
      let mut op_properties = ArenaVec::new_in(&self.builder);
      for (operation, arrow) in operations {
        op_properties.push(self.field_property(span, &operation, arrow));
      }
      let object = Expression::new_object_expression(span, op_properties, &self.builder);
      properties.push(self.field_property(span, &effect, object));
    }
    Expression::new_object_expression(span, properties, &self.builder)
  }

  /// A `handle` expression lowered for `target` (ADR-0007): a block
  /// declaring the new evidence (`const $h1 = { ...$h, Log: { … } }`,
  /// or just the new object with no outer evidence), the handled
  /// expression evaluated inside it with that evidence, then — when
  /// a `return(x) => …` clause is written — its arrow applied to
  /// the result with the outer evidence restored. Without a return
  /// clause the handled value goes straight to the target, in tail
  /// position returning from inside the block.
  #[allow(
    clippy::too_many_lines,
    reason = "the handle parts bundled like the other lowering helpers"
  )]
  pub fn lower_handle_to(
    &mut self,
    parts: HandleParts<'_>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let HandleParts {
      id,
      expr,
      clauses,
      target,
    } = parts;
    let span = span_of(map.expr_range(id));
    let saved_tco = self.tco.take();
    let outer_evidence = self.evidence.clone();
    let clause_effects = self.handle_effects.get(&id.0).cloned().unwrap_or_default();
    let return_clause = clauses.iter().find_map(|clause| match clause {
      togi_hir::HandlerClause::Return { params, body } => Some((params.clone(), *body)),
      togi_hir::HandlerClause::Operation { .. } => None,
    });
    let ctl_effects = self
      .ctl_handle_effects
      .get(&id.0)
      .cloned()
      .unwrap_or_default();
    if !ctl_effects.is_empty()
      && self.handle_is_inline(body, expr, clauses, &clause_effects, &ctl_effects)
    {
      self.lower_handle_inline_to(
        HandleParts {
          id,
          expr,
          clauses,
          target,
        },
        body,
        map,
        sink,
        &clause_effects,
        &ctl_effects,
        return_clause.as_ref(),
      );
      self.tco = saved_tco;
      return;
    }
    if !ctl_effects.is_empty() {
      self.lower_handle_ctl_to(
        HandleParts {
          id,
          expr,
          clauses,
          target,
        },
        body,
        map,
        sink,
        &clause_effects,
        &ctl_effects,
        return_clause.as_ref(),
      );
      self.tco = saved_tco;
      return;
    }
    let object = self.handlers_object(
      span,
      clauses,
      &clause_effects,
      &ctl_effects,
      false,
      body,
      map,
    );
    let new_evidence = self.evidence_name_after(outer_evidence.as_deref());
    let mut block: Vec<Statement<'a>> = vec![self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &new_evidence,
      Some(object),
    )];
    let temp = return_clause.as_ref().map(|_| self.fresh_temp());
    self.push_scope();
    if let Some(scope) = self.scopes.last_mut() {
      scope.js_names.insert(new_evidence.clone());
    }
    let saved_evidence = self.evidence.clone();
    self.evidence = Some(new_evidence);
    if let Some(temp) = &temp {
      self.assign_expr_to(expr, temp, body, map, &mut block);
    } else {
      match target {
        ValueTarget::Assign(name) => {
          let name = name.clone();
          self.assign_expr_to(expr, &name, body, map, &mut block);
        },
        ValueTarget::Return | ValueTarget::ReturnUnit => {
          self.emit_value_to(expr, target.clone(), body, map, &mut block);
        },
        ValueTarget::Discard => {
          self.lower_expr_statement_into(expr, body, map, &mut block);
        },
      }
    }
    self.evidence = saved_evidence;
    self.pop_scope();
    if let Some(temp) = &temp {
      sink.push(self.declare_temp(span, temp));
    }
    sink.push(self.block_statement(span, block));
    if let (Some((params, clause_body)), Some(temp)) = (return_clause, temp) {
      let arrow = self.lower_clause_arrow(
        body,
        map,
        span,
        &params,
        clause_body,
        false,
        false,
        false,
        true,
        false,
      );
      let mut arguments = ArenaVec::new_in(&self.builder);
      arguments.push(Argument::from(self.ident_expr(span, &temp)));
      let applied =
        Expression::new_call_expression(span, arrow, None, arguments, false, &self.builder);
      match target {
        ValueTarget::Assign(name) => {
          let name = name.clone();
          sink.push(self.assign_to(span, &name, applied));
        },
        ValueTarget::Return | ValueTarget::ReturnUnit => {
          self.emit_return_into(span, Some(applied), body, map, sink);
        },
        ValueTarget::Discard => {
          sink.push(self.expr_statement(span, applied));
        },
      }
    }
    self.tco = saved_tco;
  }
}
