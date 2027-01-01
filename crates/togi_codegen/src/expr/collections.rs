use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  ArrayExpressionElement,
  ArrowFunctionBody,
  Expression,
  ObjectPropertyKind,
  SpreadElement,
  Statement,
  TemplateElement,
  TemplateElementValue,
};
use oxc_span::Span;
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  CallArg,
  ConstructorKind,
  ConstructorTarget,
  Expr,
  ExprId,
  RecordField,
};

use crate::{
  emitter::{Emitter, is_valid_ident, span_of},
  expr::value::{IfParts, ValueTarget},
};

/// The parts of a constructor call lowering, bundled for the helpers.
#[derive(Clone, Copy)]
pub struct ConstructParts<'a> {
  pub target: &'a ConstructorTarget,
  pub args: &'a [CallArg],
  pub span: Span,
  pub call_id: Option<ExprId>,
}

impl<'a> Emitter<'a> {
  pub fn lower_array_like(
    &mut self,
    elements: &[ExprId],
    empty_is_undefined: bool,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    if elements.is_empty() && empty_is_undefined {
      return self.ident_expr(span, "undefined");
    }
    // Elements lower sequentially (see `lower_exprs_seq`): a later
    // element's statements run after earlier elements are evaluated.
    let operand_ids: Vec<ExprId> = elements
      .iter()
      .map(|element| match body.exprs.get(element.index()) {
        Some(Expr::Spread(inner)) => *inner,
        _ => *element,
      })
      .collect();
    let values = self.lower_exprs_seq(&operand_ids, body, map, sink);
    let mut lowered = ArenaVec::new_in(&self.builder);
    for ((element, value), operand_id) in elements.iter().zip(values).zip(operand_ids.iter()) {
      let element_span = span_of(map.expr_range(*element));
      let value = self.transfer_copy(body, element_span, *operand_id, value);
      if let Some(Expr::Spread(_)) = body.exprs.get(element.index()) {
        lowered.push(ArrayExpressionElement::new_spread_element(
          element_span,
          value,
          &self.builder,
        ));
      } else {
        lowered.push(value.into());
      }
    }
    Expression::new_array_expression(span, lowered, &self.builder)
  }

  pub fn lower_record_expr(
    &mut self,
    fields: &[togi_hir::RecordField],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    // Field values lower sequentially (see `lower_exprs_seq`).
    let operand_ids: Vec<ExprId> = fields.iter().map(RecordField::value).collect();
    let values = self.lower_exprs_seq(&operand_ids, body, map, sink);
    let mut properties = ArenaVec::new_in(&self.builder);
    for (field, lowered) in fields.iter().zip(values) {
      if let RecordField::Spread(value_id) = field {
        let field_span = span_of(map.expr_range(*value_id));
        let lowered = self.transfer_copy(body, field_span, *value_id, lowered);
        properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
          field_span,
          lowered,
          &self.builder,
        )));
        continue;
      }
      let RecordField::Field {
        key,
        value: value_id,
      } = field
      else {
        continue;
      };
      let field_span = span_of(map.expr_range(*value_id));
      // Value semantics (ADR-0006): a collection field read from an
      // existing binding is copied into the record/struct, so
      // `Holder { xs: s_arr }` never aliases `s_arr`.
      let copied = !self.leaving_shape(body, *value_id, 0).is_empty()
        && self.copy_needed(body, *value_id, None);
      let value = self.transfer_copy(body, field_span, *value_id, lowered);
      // A computed `['__proto__']` key cannot be shorthand, and a
      // copied field always spells its key out.
      let shorthand = key != "__proto__"
        && !copied
        && matches!(body.exprs.get(value_id.index()), Some(Expr::Name(name)) if *name == *key && self.lookup(name) == *key && self.ctor_of_expr(*value_id).is_none() && self.guard_path_expr(field_span, name).is_none());
      let key = self.object_property_key(field_span, key);
      let property =
        oxc_ast::ast::ObjectProperty::boxed(field_span, key, value, shorthand, &self.builder);
      properties.push(ObjectPropertyKind::ObjectProperty(property));
    }
    Expression::new_object_expression(span, properties, &self.builder)
  }

  /// Builds the runtime value of a constructor call from resolved
  /// per-field slots (declaration order) plus any extra named arguments.
  pub fn build_construct(
    &self,
    span: Span,
    target: &ConstructorTarget,
    slots: Vec<Option<Expression<'a>>>,
    extras: Vec<(String, Expression<'a>)>,
  ) -> Expression<'a> {
    let first_slot = |slots: Vec<Option<Expression<'a>>>| {
      slots
        .into_iter()
        .next()
        .flatten()
        .unwrap_or_else(|| self.undefined_expr(span))
    };
    match target.kind {
      ConstructorKind::Struct => {
        let is_newtype = target.fields.len() == 1 && target.fields[0].is_none();
        if is_newtype {
          return first_slot(slots);
        }
        let mut properties = Vec::new();
        for (index, value) in slots.into_iter().enumerate() {
          if let Some(value) = value {
            properties.push((Self::field_key(target, index), value));
          }
        }
        properties.extend(extras);
        self.make_object(span, properties)
      },
      ConstructorKind::Variant => {
        if target.fields.is_empty() {
          return Expression::new_string_literal(
            span,
            self.alloc(&target.name),
            None,
            &self.builder,
          );
        }
        let mut properties = vec![(
          target.tag.clone(),
          Expression::new_string_literal(span, self.alloc(&target.name), None, &self.builder),
        )];
        for (index, value) in slots.into_iter().enumerate() {
          if let Some(value) = value {
            properties.push((Self::field_key(target, index), value));
          }
        }
        properties.extend(extras);
        self.make_object(span, properties)
      },
      ConstructorKind::Some => first_slot(slots),
      ConstructorKind::None => self.undefined_expr(span),
      ConstructorKind::Ok => self.make_object(span, vec![
        (
          "ok".to_owned(),
          Expression::new_boolean_literal(span, true, &self.builder),
        ),
        ("value".to_owned(), first_slot(slots)),
      ]),
      ConstructorKind::Err => self.make_object(span, vec![
        (
          "ok".to_owned(),
          Expression::new_boolean_literal(span, false, &self.builder),
        ),
        ("error".to_owned(), first_slot(slots)),
      ]),
    }
  }

  /// Resolves constructor arguments to per-field slots: positionals fill
  /// declaration slots in order, named arguments fill their field (or
  /// become extra properties when the field is not declared).
  pub fn resolve_slots(
    target: &ConstructorTarget,
    args: Vec<(Option<String>, Expression<'a>)>,
  ) -> (Vec<Option<Expression<'a>>>, Vec<(String, Expression<'a>)>) {
    let mut slots: Vec<Option<Expression<'a>>> = (0 .. target.fields.len()).map(|_| None).collect();
    let mut extras = Vec::new();
    let mut positional = 0_usize;
    for (key, value) in args {
      match key {
        None => {
          if positional < slots.len() {
            slots[positional] = Some(value);
          } else {
            extras.push((positional.to_string(), value));
          }
          positional += 1;
        },
        Some(key) => {
          if let Some(index) = target
            .fields
            .iter()
            .position(|field| field.as_deref() == Some(key.as_str()))
          {
            slots[index] = Some(value);
          } else {
            extras.push((key, value));
          }
        },
      }
    }
    (slots, extras)
  }

  /// A constructor used as a value: an inline arrow whose parameters
  /// are the declared fields (ADR-0021). No helper is emitted; the
  /// arrow body is the same construction a call would build.
  pub fn lower_constructor_value(
    &mut self,
    span: Span,
    target: &ConstructorTarget,
    payload_ty: Option<&togi_types::Type>,
  ) -> Expression<'a> {
    let mut params: Vec<String> = Vec::new();
    for (index, field) in target.fields.iter().enumerate() {
      let mut name = field
        .clone()
        .filter(|name| is_valid_ident(name))
        .unwrap_or_else(|| format!("_p{index}"));
      while params.contains(&name) {
        name.push('_');
      }
      params.push(name);
    }
    let slots: Vec<Option<Expression<'a>>> = params
      .iter()
      .map(|name| Some(self.ident_expr(span, name)))
      .collect();
    let body = match payload_ty {
      Some(payload_ty) if target.kind == ConstructorKind::Some =>
        self.encode_some_expr(span, payload_ty, || self.ident_expr(span, &params[0])),
      _ => self.build_construct(span, target, slots, Vec::new()),
    };
    let formal = self.formal_params(&params, &[], span);
    let arrow_body = if target.invariants.is_empty() {
      ArrowFunctionBody::from(body)
    } else {
      let mut fn_body = Vec::new();
      let guarded = self.guard_struct_invariants(span, target, body, &mut fn_body);
      fn_body.push(Statement::new_return_statement(
        span,
        Some(guarded),
        &self.builder,
      ));
      ArrowFunctionBody::FunctionBody(self.function_body_boxed(span, fn_body))
    };
    Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      arrow_body,
      &self.builder,
    )
  }

  pub fn lower_template_expr(
    &mut self,
    quasis: &[String],
    exprs: &[ExprId],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let values = self.lower_exprs_seq(exprs, body, map, sink);
    let mut lowered_exprs = ArenaVec::new_in(&self.builder);
    for (value, expr_id) in values.into_iter().zip(exprs.iter()) {
      // A non-scalar interpolation routes through `Inspect`
      // evidence (`Type$inspect(x)` / `$inspect_T(x)`) instead of
      // JavaScript's `[object Object]`; scalars interpolate
      // directly, as before.
      let value = match self.expr_types.get(&expr_id.0) {
        Some(ty) if self.template_needs_inspect(ty) => {
          let ty = ty.clone();
          self.inspect_call(span, &ty, value)
        },
        _ => value,
      };
      lowered_exprs.push(value);
    }
    let mut lowered_quasis = ArenaVec::new_in(&self.builder);
    let count = quasis.len();
    for (index, quasi) in quasis.iter().enumerate() {
      // `quasi` is the decoded text; `raw` is printed verbatim between
      // the backticks, so it must be re-escaped as template source.
      let raw = template_raw(quasi);
      let element = TemplateElement::new(
        span,
        TemplateElementValue {
          raw: self.alloc(&raw).into(),
          cooked: Some(self.alloc(quasi).into()),
        },
        index + 1 == count,
        &self.builder,
      );
      lowered_quasis.push(element);
    }
    Expression::new_template_literal(span, lowered_quasis, lowered_exprs, &self.builder)
  }

  pub fn lower_if_expr(
    &mut self,
    id: ExprId,
    parts: IfParts,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let span = parts.span;
    self.lower_ternary(id, body, map, sink).unwrap_or_else(|| {
      let temp = self.fresh_temp();
      sink.push(self.declare_temp(span, &temp));
      self.lower_if_to_target(parts, &ValueTarget::assign(&temp), body, map, sink);
      self.ident_expr(span, &temp)
    })
  }

  /// One `key: value` property of a struct-update object.
  pub fn field_property(
    &self,
    span: Span,
    key: &str,
    value: Expression<'a>,
  ) -> ObjectPropertyKind<'a> {
    let property_key = self.object_property_key(span, key);
    ObjectPropertyKind::ObjectProperty(oxc_ast::ast::ObjectProperty::boxed(
      span,
      property_key,
      value,
      false,
      &self.builder,
    ))
  }

  #[allow(
    clippy::too_many_lines,
    reason = "both constructor argument shapes lower sequentially in one place"
  )]
  pub fn lower_construct(
    &mut self,
    parts: ConstructParts<'_>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let ConstructParts {
      target,
      args,
      span,
      call_id,
    } = parts;
    let multi_named = target.fields.len() > 1 && target.fields.iter().all(Option::is_some);
    let pun_field = |value: ExprId| -> Option<String> {
      if !multi_named {
        return None;
      }
      match body.exprs.get(value.index()) {
        Some(Expr::Name(name))
          if target
            .fields
            .iter()
            .any(|field| field.as_deref() == Some(name.as_str())) =>
          Some(name.clone()),
        _ => None,
      }
    };
    if target.kind == ConstructorKind::Struct
      && target.fields.len() > 1
      && args.iter().any(|arg| matches!(arg, CallArg::Spread(_)))
    {
      // Arguments lower sequentially (see `lower_exprs_seq` via
      // `flush_operands_seq`): an earlier field's value is captured
      // before a later field's statements run.
      enum SpreadEntry {
        Spread(Span),
        Named(Span, String),
        Pun(Span, String),
        Dropped,
      }
      let mut entries: Vec<SpreadEntry> = Vec::new();
      let mut arg_ids: Vec<ExprId> = Vec::new();
      let mut probed: Vec<(Vec<Statement<'a>>, Expression<'a>)> = Vec::new();
      for arg in args {
        let (value_id, entry) = match arg {
          CallArg::Spread(value) => (*value, SpreadEntry::Spread(span_of(map.expr_range(*value)))),
          CallArg::Named { key, value } => (
            *value,
            SpreadEntry::Named(span_of(map.expr_range(*value)), key.clone()),
          ),
          CallArg::Positional(value) => {
            let entry = pun_field(*value).map_or(SpreadEntry::Dropped, |field| {
              SpreadEntry::Pun(span_of(map.expr_range(*value)), field)
            });
            (*value, entry)
          },
        };
        let value_span = span_of(map.expr_range(value_id));
        let mut private: Vec<Statement<'a>> = Vec::new();
        let lowered_value = self.lower_expr(body, map, value_id, &mut private);
        // Value semantics (ADR-0006): constructor fields copy
        // collections read from existing bindings (see
        // `lower_record_expr`); a spread entry already copies by
        // spreading, so it is not cloned again.
        let lowered_value = self.transfer_copy(body, value_span, value_id, lowered_value);
        entries.push(entry);
        arg_ids.push(value_id);
        probed.push((private, lowered_value));
      }
      let values = self.flush_operands_seq(&arg_ids, body, map, probed, sink);
      let mut properties = ArenaVec::new_in(&self.builder);
      for (entry, value) in entries.into_iter().zip(values) {
        match entry {
          SpreadEntry::Spread(value_span) => {
            properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
              value_span,
              value,
              &self.builder,
            )));
          },
          SpreadEntry::Named(value_span, key) => {
            properties.push(self.field_property(value_span, &key, value));
          },
          SpreadEntry::Pun(value_span, field) => {
            properties.push(self.field_property(value_span, &field, value));
          },
          SpreadEntry::Dropped => {},
        }
      }
      let built = Expression::new_object_expression(span, properties, &self.builder);
      return self.guard_struct_invariants(span, target, built, sink);
    }
    // Main path: same sequential lowering for constructor fields.
    let mut keys: Vec<Option<String>> = Vec::new();
    let mut arg_ids: Vec<ExprId> = Vec::new();
    let mut probed: Vec<(Vec<Statement<'a>>, Expression<'a>)> = Vec::new();
    for arg in args {
      let (value_id, key) = match arg {
        CallArg::Positional(value) | CallArg::Spread(value) => (*value, pun_field(*value)),
        CallArg::Named { key, value } => (*value, Some(key.clone())),
      };
      let arg_span = span_of(map.expr_range(value_id));
      let mut private: Vec<Statement<'a>> = Vec::new();
      let lowered_value = self.lower_expr(body, map, value_id, &mut private);
      // Value semantics (ADR-0006): constructor fields copy
      // collections read from existing bindings (see
      // `lower_record_expr`).
      let value = self.transfer_copy(body, arg_span, value_id, lowered_value);
      keys.push(key);
      arg_ids.push(value_id);
      probed.push((private, value));
    }
    let values = self.flush_operands_seq(&arg_ids, body, map, probed, sink);
    let lowered: Vec<(Option<String>, Expression<'a>)> = keys.into_iter().zip(values).collect();
    let (mut slots, extras) = Self::resolve_slots(target, lowered);
    if target.kind == ConstructorKind::Some
      && let Some(payload_ty) = call_id.and_then(|id| self.some_payloads.get(&id.0).cloned())
      && let Some(slot) = slots.first_mut()
      && slot.is_some()
    {
      let value = slot.take().expect("checked above");
      *slot = Some(self.encode_some_value(span, &payload_ty, value, sink));
    }
    let built = self.build_construct(span, target, slots, extras);
    self.guard_struct_invariants(span, target, built, sink)
  }

  /// Emits runtime `#[invariant(...)]` checks on struct construction
  /// (ADR-0029), binding `self` to a fresh temporary holding the
  /// constructed struct.
  fn guard_struct_invariants(
    &mut self,
    span: Span,
    target: &ConstructorTarget,
    built: Expression<'a>,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    if target.invariants.is_empty() {
      return built;
    }
    let temp = self.fresh_temp();
    sink.push(self.variable_statement(
      span,
      oxc_ast::ast::VariableDeclarationKind::Const,
      &temp,
      Some(built),
    ));
    let saved_fn_name = std::mem::replace(&mut self.contract_fn_name, target.name.clone());
    self.push_inline_scope();
    if let Some(scope) = self.scopes.last_mut() {
      scope.map.insert("self".to_owned(), temp.clone());
      scope.js_names.insert(temp.clone());
    }
    // The snippet is a standalone body whose `ExprId`s collide with
    // the enclosing body's by arena index, so every per-body side
    // table is cleared while it lowers and restored afterwards.
    let saved_resolved = std::mem::take(&mut self.expr_resolved);
    let saved_method_calls = std::mem::take(&mut self.method_calls);
    let saved_method_values = std::mem::take(&mut self.method_values);
    let saved_expr_types = std::mem::take(&mut self.expr_types);
    let saved_intrinsic_calls = std::mem::take(&mut self.intrinsic_calls);
    let saved_some_payloads = std::mem::take(&mut self.some_payloads);
    let saved_decode_calls = std::mem::take(&mut self.decode_calls);
    let saved_propagates = std::mem::take(&mut self.propagates);
    let saved_decode_temps = std::mem::take(&mut self.decode_temps);
    let saved_handle_effects = std::mem::take(&mut self.handle_effects);
    let saved_ctl_handle_effects = std::mem::take(&mut self.ctl_handle_effects);
    let saved_bound_calls = std::mem::take(&mut self.bound_calls);
    let saved_bound_values = std::mem::take(&mut self.bound_values);
    let saved_bound_param_names = std::mem::take(&mut self.bound_param_names);
    let saved_ord_shapes = std::mem::take(&mut self.ord_shapes);
    let saved_inspect_nominals = std::mem::take(&mut self.inspect_nominals);
    let saved_hash_nominals = std::mem::take(&mut self.hash_nominals);
    for inv_text in &target.invariants {
      if let Some(with) = togi_hir::lower_expr_snippet(inv_text)
        && let Some(tail) = with.body.tail
      {
        let test = self.lower_expr(&with.body, &with.source_map, tail, sink);
        sink.push(self.contract_check(span, test, "invariant", Some(inv_text)));
      }
    }
    self.expr_resolved = saved_resolved;
    self.method_calls = saved_method_calls;
    self.method_values = saved_method_values;
    self.expr_types = saved_expr_types;
    self.intrinsic_calls = saved_intrinsic_calls;
    self.some_payloads = saved_some_payloads;
    self.decode_calls = saved_decode_calls;
    self.propagates = saved_propagates;
    self.decode_temps = saved_decode_temps;
    self.handle_effects = saved_handle_effects;
    self.ctl_handle_effects = saved_ctl_handle_effects;
    self.bound_calls = saved_bound_calls;
    self.bound_values = saved_bound_values;
    self.bound_param_names = saved_bound_param_names;
    self.ord_shapes = saved_ord_shapes;
    self.inspect_nominals = saved_inspect_nominals;
    self.hash_nominals = saved_hash_nominals;
    self.pop_scope();
    self.contract_fn_name = saved_fn_name;
    self.ident_expr(span, &temp)
  }
}

/// Re-escapes decoded template text as JavaScript template source.
///
/// A backslash, a backtick and `${` would otherwise be read as an escape,
/// the end of the literal and a substitution. A carriage return is
/// escaped too, because template source normalizes `\r\n` and `\r` to
/// `\n`.
fn template_raw(text: &str) -> String {
  let mut raw = String::with_capacity(text.len());
  let mut chars = text.chars().peekable();
  while let Some(ch) = chars.next() {
    match ch {
      '\\' => raw.push_str("\\\\"),
      '`' => raw.push_str("\\`"),
      '\r' => raw.push_str("\\r"),
      '$' if chars.peek() == Some(&'{') => raw.push_str("\\$"),
      _ => raw.push(ch),
    }
  }
  raw
}

#[cfg(test)]
mod tests {
  use super::template_raw;

  #[test]
  fn template_raw_escapes_template_syntax() {
    assert_eq!(template_raw("plain text"), "plain text");
    assert_eq!(template_raw("a\\b"), "a\\\\b");
    assert_eq!(template_raw("tick ` tick"), "tick \\` tick");
    assert_eq!(template_raw("${x}"), "\\${x}");
    assert_eq!(template_raw("$ {x} $"), "$ {x} $");
    assert_eq!(template_raw("a\r\nb"), "a\\r\nb");
  }
}
