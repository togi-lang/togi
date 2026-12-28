use std::collections::BTreeSet;

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  ArrayExpressionElement,
  Expression,
  JSXAttribute,
  JSXAttributeItem,
  JSXAttributeName,
  JSXAttributeValue,
  JSXChild,
  JSXClosingElement,
  JSXClosingFragment,
  JSXElementName,
  JSXExpression,
  JSXExpressionContainer,
  JSXIdentifier,
  JSXMemberExpression,
  JSXMemberExpressionObject,
  JSXOpeningElement,
  JSXOpeningFragment,
  JSXSpreadAttribute,
  JSXText,
  ObjectPropertyKind,
  PropertyKey,
  SpreadElement,
  Statement,
};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, Expr, ExprId, JsxAttribute, JsxTag};
use togi_types::TypeData;

use crate::emitter::{Emitter, span_of};

/// The local name for a JSX runtime helper: the conventional `_jsx` /
/// `_jsxs` / `_Fragment` spelling, suffixed (`_jsx$1`, …) when a user
/// name in this module already claims it.
pub fn jsx_helper_name(preferred: &str, all_user_names: &BTreeSet<String>) -> String {
  if !all_user_names.contains(preferred) {
    return preferred.to_owned();
  }
  let mut suffix = 1_u32;
  loop {
    let candidate = format!("{preferred}${suffix}");
    if !all_user_names.contains(&candidate) {
      return candidate;
    }
    suffix += 1;
  }
}

impl<'a> Emitter<'a> {
  /// Whether the component tag expression names a one-props-parameter
  /// function returning `Jsx` whose single parameter is props-shaped
  /// (a record or a nominal struct type): evidence can then travel
  /// as a `$h` prop on a stable component reference instead of an
  /// inline wrapper arrow (which remounts on every render).
  pub fn jsx_tag_stable_evidence(&self, component: ExprId) -> bool {
    if !self.expr_needs_evidence(component) {
      return false;
    }
    let Some(ty) = self.expr_types.get(&component.0) else {
      return false;
    };
    let TypeData::Function { params, ret, .. } = ty.data() else {
      return false;
    };
    if params.len() != 1 || !ret.is_jsx() {
      return false;
    }
    matches!(
      params[0].data(),
      TypeData::Record { .. } | TypeData::Nominal { .. }
    )
  }

  /// The JSX element name for a preserved tag, or `None` for shapes
  /// JSX names cannot express (which fall back to the runtime call).
  pub fn jsx_element_name(
    &self,
    body: &Body,
    span: Span,
    tag: &JsxTag,
  ) -> Option<JSXElementName<'a>> {
    match tag {
      JsxTag::Intrinsic(name) => Some(JSXElementName::new_identifier(
        span,
        self.alloc(name),
        &self.builder,
      )),
      JsxTag::Fragment => None,
      JsxTag::Component(component) => self.jsx_component_name(body, span, *component),
    }
  }

  fn jsx_component_name(&self, body: &Body, span: Span, id: ExprId) -> Option<JSXElementName<'a>> {
    match body.expr(id) {
      Expr::Name(name) => {
        let js = self.lookup(name);
        Some(JSXElementName::new_identifier_reference(
          span,
          self.ident(&js),
          &self.builder,
        ))
      },
      Expr::Member { object, name } => {
        let object = self.jsx_member_object(body, span, *object)?;
        Some(JSXElementName::new_member_expression(
          span,
          object,
          JSXIdentifier::new(span, self.alloc(name), &self.builder),
          &self.builder,
        ))
      },
      _ => None,
    }
  }

  fn jsx_member_object(
    &self,
    body: &Body,
    span: Span,
    id: ExprId,
  ) -> Option<JSXMemberExpressionObject<'a>> {
    match body.expr(id) {
      Expr::Name(name) => {
        let js = self.lookup(name);
        Some(JSXMemberExpressionObject::IdentifierReference(
          oxc_ast::ast::IdentifierReference::boxed(span, self.ident(&js), &self.builder),
        ))
      },
      Expr::Member { object, name } => {
        let inner = self.jsx_member_object(body, span, *object)?;
        Some(JSXMemberExpressionObject::MemberExpression(
          JSXMemberExpression::boxed(
            span,
            inner,
            JSXIdentifier::new(span, self.alloc(name), &self.builder),
            &self.builder,
          ),
        ))
      },
      _ => None,
    }
  }

  /// Native JSX (`"jsx": "preserve"`): `<Tag prop={val}>…</Tag>`,
  /// `<>…</>`, `<div {...spread} />`. Effectful stable components
  /// carry `$h={$h}` as an ordinary attribute, never a wrapper.
  #[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    reason = "one function builds the preserved tag, attributes and children"
  )]
  pub fn lower_jsx_preserved(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    span: Span,
    tag: &JsxTag,
    attributes: &[JsxAttribute],
    children: &[ExprId],
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let passes_evidence = matches!(tag, JsxTag::Component(c) if self.jsx_tag_stable_evidence(*c));
    let mut attrs = ArenaVec::new_in(&self.builder);
    for attribute in attributes {
      match attribute {
        JsxAttribute::Spread(value_id) => {
          let attr_span = span_of(map.expr_range(*value_id));
          let value = self.lower_expr(body, map, *value_id, sink);
          attrs.push(JSXAttributeItem::SpreadAttribute(
            JSXSpreadAttribute::boxed(attr_span, value, &self.builder),
          ));
        },
        JsxAttribute::Field {
          key,
          value: value_id,
        } => {
          let attr_span = span_of(map.expr_range(*value_id));
          let value = if let Expr::StringLiteral(text) = body.expr(*value_id) {
            if text.contains(['"', '\'', '\n', '\r', '&']) {
              JSXAttributeValue::new_expression_container(
                attr_span,
                JSXExpression::from(Expression::new_string_literal(
                  attr_span,
                  self.alloc(text),
                  None,
                  &self.builder,
                )),
                &self.builder,
              )
            } else {
              JSXAttributeValue::new_string_literal(
                attr_span,
                self.alloc(text),
                None,
                &self.builder,
              )
            }
          } else {
            // An attribute callback is JavaScript's to call: bind
            // an evidence-needing value to the evidence here
            // (ADR-0016).
            let lowered = self.lower_expr(body, map, *value_id, sink);
            let lowered = if self.arg_needs_unbound_evidence(*value_id) {
              self.evidence_bound_value(attr_span, *value_id, lowered)
            } else {
              lowered
            };
            JSXAttributeValue::new_expression_container(
              attr_span,
              JSXExpression::from(lowered),
              &self.builder,
            )
          };
          attrs.push(JSXAttributeItem::Attribute(JSXAttribute::boxed(
            attr_span,
            JSXAttributeName::new_identifier(attr_span, self.alloc(key), &self.builder),
            Some(value),
            &self.builder,
          )));
        },
      }
    }
    if passes_evidence {
      let evidence = self.evidence_argument(span);
      attrs.push(JSXAttributeItem::Attribute(JSXAttribute::boxed(
        span,
        JSXAttributeName::new_identifier(span, self.alloc("$h"), &self.builder),
        Some(JSXAttributeValue::new_expression_container(
          span,
          JSXExpression::from(evidence),
          &self.builder,
        )),
        &self.builder,
      )));
    }
    let mut child_nodes = ArenaVec::new_in(&self.builder);
    for child in children {
      let child_span = span_of(map.expr_range(*child));
      if let Expr::StringLiteral(text) = body.expr(*child) {
        if text.contains(['<', '>', '{', '}', '&', '\n', '\r']) {
          child_nodes.push(JSXChild::ExpressionContainer(
            JSXExpressionContainer::boxed(
              child_span,
              JSXExpression::from(Expression::new_string_literal(
                child_span,
                self.alloc(text),
                None,
                &self.builder,
              )),
              &self.builder,
            ),
          ));
        } else {
          child_nodes.push(JSXChild::Text(JSXText::boxed(
            child_span,
            self.alloc(text),
            None,
            &self.builder,
          )));
        }
        continue;
      }
      let value = self.lower_expr(body, map, *child, sink);
      child_nodes.push(match value {
        Expression::JSXElement(element) => JSXChild::Element(element),
        Expression::JSXFragment(fragment) => JSXChild::Fragment(fragment),
        other => JSXChild::ExpressionContainer(JSXExpressionContainer::boxed(
          child_span,
          JSXExpression::from(other),
          &self.builder,
        )),
      });
    }
    self.jsx_preserved_used = true;
    if matches!(tag, JsxTag::Fragment) {
      Some(Expression::new_jsx_fragment(
        span,
        JSXOpeningFragment::new(span, &self.builder),
        child_nodes,
        JSXClosingFragment::new(span, &self.builder),
        &self.builder,
      ))
    } else {
      let name = self.jsx_element_name(body, span, tag)?;
      let closing_name = self.jsx_element_name(body, span, tag)?;
      let opening = JSXOpeningElement::boxed(span, name, None, attrs, &self.builder);
      let closing = if children.is_empty() {
        None
      } else {
        Some(JSXClosingElement::boxed(span, closing_name, &self.builder))
      };
      Some(Expression::new_jsx_element(
        span,
        opening,
        child_nodes,
        closing,
        &self.builder,
      ))
    }
  }

  /// A JSX element/fragment as a call of the standard automatic JSX
  /// runtime (ADR-0018): `_jsx(tag, props)` / `_jsxs(tag, props)` with
  /// `key` as the third argument, `children` inside props (a single
  /// child directly, two or more as an array — which selects `jsxs`).
  /// No custom helper is invented: the runtime is `react/jsx-runtime`.
  /// Effectful one-props components keep a stable reference and carry
  /// the evidence as a `$h` prop instead of a wrapper arrow.
  #[allow(
    clippy::too_many_lines,
    reason = "one function builds the tag, props (incl. key/children) and the runtime call"
  )]
  pub fn lower_jsx_expr(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    id: ExprId,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let span = span_of(map.expr_range(id));
    let Expr::Jsx {
      tag,
      attributes,
      children,
    } = body.expr(id).clone()
    else {
      return Expression::new_null_literal(span, &self.builder);
    };
    if self.jsx_preserve
      && let Some(expr) =
        self.lower_jsx_preserved(body, map, span, &tag, &attributes, &children, sink)
    {
      return expr;
    }
    let passes_evidence = matches!(&tag, JsxTag::Component(c) if self.jsx_tag_stable_evidence(*c));
    let tag_expr = match &tag {
      JsxTag::Intrinsic(name) =>
        Expression::new_string_literal(span, self.alloc(name), None, &self.builder),
      JsxTag::Component(component) => {
        let needs_evidence = self.expr_needs_evidence(*component);
        let saved_callee = self.callee.replace(*component);
        let value = self.lower_expr(body, map, *component, sink);
        self.callee = saved_callee;
        if needs_evidence && !passes_evidence {
          self.evidence_forwarding_arrow(span, *component, value, togi_types::ConcreteMode::Direct)
        } else {
          value
        }
      },
      JsxTag::Fragment => {
        self.fragment_used = true;
        self.ident_expr(span, &self.fragment_helper.clone())
      },
    };
    let mut properties = ArenaVec::new_in(&self.builder);
    let mut key_expr: Option<Expression<'a>> = None;
    for attribute in &attributes {
      match attribute {
        JsxAttribute::Spread(value_id) => {
          let attr_span = span_of(map.expr_range(*value_id));
          let value = self.lower_expr(body, map, *value_id, sink);
          properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
            attr_span,
            value,
            &self.builder,
          )));
        },
        JsxAttribute::Field {
          key,
          value: value_id,
        } => {
          let attr_span = span_of(map.expr_range(*value_id));
          let value = self.lower_expr(body, map, *value_id, sink);
          // An attribute callback is JavaScript's to call: bind an
          // evidence-needing value to the evidence here (ADR-0016).
          let value = if self.arg_needs_unbound_evidence(*value_id) {
            self.evidence_bound_value(attr_span, *value_id, value)
          } else {
            value
          };
          if key == "key" {
            key_expr = Some(value);
            continue;
          }
          let property_key = self.object_property_key(attr_span, key);
          properties.push(ObjectPropertyKind::ObjectProperty(
            oxc_ast::ast::ObjectProperty::boxed(
              attr_span,
              property_key,
              value,
              false,
              &self.builder,
            ),
          ));
        },
      }
    }
    if passes_evidence {
      let shorthand = self.evidence.as_deref() == Some("$h");
      properties.push(ObjectPropertyKind::ObjectProperty(
        oxc_ast::ast::ObjectProperty::boxed(
          span,
          PropertyKey::new_static_identifier(span, self.ident("$h"), &self.builder),
          self.evidence_argument(span),
          shorthand,
          &self.builder,
        ),
      ));
    }
    if children.len() == 1 {
      let child = children[0];
      let child_span = span_of(map.expr_range(child));
      let value = self.lower_expr(body, map, child, sink);
      properties.push(ObjectPropertyKind::ObjectProperty(
        oxc_ast::ast::ObjectProperty::boxed(
          child_span,
          PropertyKey::new_static_identifier(child_span, self.ident("children"), &self.builder),
          value,
          false,
          &self.builder,
        ),
      ));
    } else if children.len() > 1 {
      let mut elements = ArenaVec::new_in(&self.builder);
      let mut first_span = span;
      for (index, child) in children.iter().enumerate() {
        let child_span = span_of(map.expr_range(*child));
        if index == 0 {
          first_span = child_span;
        }
        let value = self.lower_expr(body, map, *child, sink);
        elements.push(ArrayExpressionElement::from(value));
      }
      let array = Expression::new_array_expression(first_span, elements, &self.builder);
      properties.push(ObjectPropertyKind::ObjectProperty(
        oxc_ast::ast::ObjectProperty::boxed(
          first_span,
          PropertyKey::new_static_identifier(first_span, self.ident("children"), &self.builder),
          array,
          false,
          &self.builder,
        ),
      ));
    }
    let props = Expression::new_object_expression(span, properties, &self.builder);
    // Two or more children use jsxs; otherwise jsx.
    let (helper, used) = if children.len() > 1 {
      (self.jsxs_helper.clone(), &mut self.jsxs_used)
    } else {
      (self.jsx_helper.clone(), &mut self.jsx_used)
    };
    *used = true;
    let mut args = vec![tag_expr, props];
    if let Some(key_expr) = key_expr {
      args.push(key_expr);
    }
    self.call_expr(span, self.ident_expr(span, &helper), args)
  }
}
