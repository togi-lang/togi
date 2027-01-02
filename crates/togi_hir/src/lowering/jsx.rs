use super::{
  AnyTogiExpression,
  AnyTogiJsxAttribute,
  AnyTogiJsxAttributeValue,
  AnyTogiJsxChild,
  AnyTogiJsxTagName,
  AstNode,
  BodyBuilder,
  Expr,
  ExprId,
  JsxAttribute,
  JsxTag,
  TextRange,
  clean_jsx_text,
  decode_jsx_entities,
  decode_jsx_string,
  jsx_name_text,
  jsx_tag_name_text,
};

impl BodyBuilder {
  /// Lowers a JSX element (or, with `name`/`attributes` absent, keeps it
  /// quietly unsupported for a bogus opening tag).
  pub(super) fn lower_jsx_element(
    &mut self,
    opening: Option<togi_syntax::TogiJsxOpeningElement>,
    children: &togi_syntax::TogiJsxChildList,
    range: TextRange,
  ) -> ExprId {
    let Some(opening) = opening else {
      return self.unsupported_expr("bogus expressions".to_owned(), range, true);
    };
    let tag = opening.name().ok().map_or_else(
      || JsxTag::Intrinsic(String::new()),
      |name| self.lower_jsx_tag(&name),
    );
    let attributes = self.lower_jsx_attributes(&opening.attributes(), range);
    let children = self.lower_jsx_children(children);
    self.push_expr(
      Expr::Jsx {
        tag,
        attributes,
        children,
      },
      range,
    )
  }

  pub(super) fn lower_jsx_self_closing(
    &mut self,
    element: &togi_syntax::TogiJsxSelfClosingElementExpression,
    range: TextRange,
  ) -> ExprId {
    let tag = element.name().ok().map_or_else(
      || JsxTag::Intrinsic(String::new()),
      |name| self.lower_jsx_tag(&name),
    );
    let attributes = self.lower_jsx_attributes(&element.attributes(), range);
    // The attribute list slot can be missing on a bogus node; the
    // generated accessor already tolerates that.
    self.push_expr(
      Expr::Jsx {
        tag,
        attributes,
        children: Vec::new(),
      },
      range,
    )
  }

  /// A JSX tag: a member chain or a `PascalCase` name is a component
  /// (a value reference); anything else is an intrinsic string tag.
  pub(super) fn lower_jsx_tag(&mut self, name: &AnyTogiJsxTagName) -> JsxTag {
    match name {
      AnyTogiJsxTagName::TogiJsxMemberName(_) => self.lower_jsx_tag_expr(name).map_or_else(
        || JsxTag::Intrinsic(jsx_tag_name_text(name)),
        JsxTag::Component,
      ),
      AnyTogiJsxTagName::TogiJsxNamespaceName(_) => JsxTag::Intrinsic(jsx_tag_name_text(name)),
      AnyTogiJsxTagName::TogiJsxName(jsx_name) => {
        let text = jsx_name
          .value_token()
          .map_or_else(|_| String::new(), |token| token.text_trimmed().to_owned());
        if text.chars().next().is_some_and(char::is_uppercase) {
          let range = jsx_name.range();
          JsxTag::Component(self.push_expr(Expr::Name(text), range))
        } else {
          JsxTag::Intrinsic(text)
        }
      },
    }
  }

  /// The value expression of a component tag (`UI.Card` →
  /// `Member { Name("UI"), "Card" }`); `None` when a namespace name
  /// appears inside the chain (an intrinsic tag instead).
  pub(super) fn lower_jsx_tag_expr(&mut self, name: &AnyTogiJsxTagName) -> Option<ExprId> {
    match name {
      AnyTogiJsxTagName::TogiJsxName(jsx_name) => {
        let text = jsx_name.value_token().ok()?.text_trimmed().to_owned();
        Some(self.push_expr(Expr::Name(text), jsx_name.range()))
      },
      AnyTogiJsxTagName::TogiJsxMemberName(member) => {
        let object = self.lower_jsx_tag_expr(&member.object().ok()?)?;
        let member_name = jsx_name_text(&member.member().ok()?);
        let range = member.range();
        Some(self.push_expr(
          Expr::Member {
            object,
            name: member_name,
          },
          range,
        ))
      },
      AnyTogiJsxTagName::TogiJsxNamespaceName(_) => None,
    }
  }

  pub(super) fn lower_jsx_attributes(
    &mut self,
    list: &togi_syntax::TogiJsxAttributeList,
    range: TextRange,
  ) -> Vec<JsxAttribute> {
    let mut attributes = Vec::new();
    for attribute in list {
      match attribute {
        AnyTogiJsxAttribute::TogiJsxSpreadAttribute(spread) => {
          let value = self.lower_required_expr(spread.argument(), range);
          attributes.push(JsxAttribute::Spread(value));
        },
        AnyTogiJsxAttribute::TogiJsxAttribute(attribute) => {
          let key = attribute
            .name()
            .ok()
            .map_or_else(String::new, |name| jsx_tag_name_text(&name));
          let attr_range = attribute.range();
          let value = match attribute.initializer() {
            None => self.push_expr(Expr::BooleanLiteral(true), attr_range),
            Some(initializer) => match initializer.value() {
              Ok(AnyTogiJsxAttributeValue::TogiJsxString(string)) => {
                let text = string.value_token().map_or_else(
                  |_| String::new(),
                  |token| decode_jsx_string(token.text_trimmed()),
                );
                self.push_expr(Expr::StringLiteral(text), string.range())
              },
              Ok(AnyTogiJsxAttributeValue::TogiJsxExpressionAttributeValue(value)) =>
                self.lower_required_expr(value.expression().ok(), attr_range),
              Ok(AnyTogiJsxAttributeValue::TogiStringLiteralExpression(literal)) =>
                self.lower_expr(&AnyTogiExpression::TogiStringLiteralExpression(literal)),
              Ok(AnyTogiJsxAttributeValue::TogiTemplateExpression(template)) =>
                self.lower_expr(&AnyTogiExpression::TogiTemplateExpression(template)),
              Ok(AnyTogiJsxAttributeValue::TogiJsxElementExpression(element)) =>
                self.lower_expr(&AnyTogiExpression::TogiJsxElementExpression(element)),
              Ok(AnyTogiJsxAttributeValue::TogiJsxFragmentExpression(fragment)) =>
                self.lower_expr(&AnyTogiExpression::TogiJsxFragmentExpression(fragment)),
              Ok(AnyTogiJsxAttributeValue::TogiJsxSelfClosingElementExpression(element)) => self
                .lower_expr(&AnyTogiExpression::TogiJsxSelfClosingElementExpression(
                  element,
                )),
              Err(_) => self.unsupported_expr("bogus expressions".to_owned(), attr_range, true),
            },
          };
          attributes.push(JsxAttribute::Field { key, value });
        },
      }
    }
    attributes
  }

  pub(super) fn lower_jsx_children(&mut self, list: &togi_syntax::TogiJsxChildList) -> Vec<ExprId> {
    let mut children = Vec::new();
    for child in list {
      match child {
        AnyTogiJsxChild::TogiJsxText(text) => {
          let raw = text
            .value_token()
            .map_or_else(|_| String::new(), |token| token.text_trimmed().to_owned());
          let cleaned = decode_jsx_entities(&clean_jsx_text(&raw));
          if !cleaned.is_empty() {
            let text_range = text.range();
            children.push(self.push_expr(Expr::StringLiteral(cleaned), text_range));
          }
        },
        AnyTogiJsxChild::TogiJsxExpressionChild(expression_child) => {
          if let Some(expression) = expression_child.expression() {
            children.push(self.lower_expr(&expression));
          }
        },
        AnyTogiJsxChild::TogiJsxElementExpression(element) => {
          children.push(self.lower_expr(&AnyTogiExpression::TogiJsxElementExpression(element)));
        },
        AnyTogiJsxChild::TogiJsxFragmentExpression(fragment) => {
          children.push(self.lower_expr(&AnyTogiExpression::TogiJsxFragmentExpression(fragment)));
        },
        AnyTogiJsxChild::TogiJsxSelfClosingElementExpression(element) => {
          children.push(
            self.lower_expr(&AnyTogiExpression::TogiJsxSelfClosingElementExpression(
              element,
            )),
          );
        },
      }
    }
    children
  }
}
