#![expect(clippy::redundant_closure)]
#![expect(clippy::too_many_arguments)]
use biome_rowan::AstNode;

use crate::{
  TogiSyntaxElement as SyntaxElement,
  TogiSyntaxNode as SyntaxNode,
  TogiSyntaxToken as SyntaxToken,
  *,
};
pub fn togi_array_expression(
  l_brack_token: SyntaxToken,
  elements: TogiArrayElementList,
  r_brack_token: SyntaxToken,
) -> TogiArrayExpression {
  TogiArrayExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ARRAY_EXPRESSION,
    [
      Some(SyntaxElement::Token(l_brack_token)),
      Some(SyntaxElement::Node(elements.into_syntax())),
      Some(SyntaxElement::Token(r_brack_token)),
    ],
  ))
}
pub fn togi_array_pattern(
  l_brack_token: SyntaxToken,
  elements: TogiArrayPatternElementList,
  r_brack_token: SyntaxToken,
) -> TogiArrayPattern {
  TogiArrayPattern::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ARRAY_PATTERN,
    [
      Some(SyntaxElement::Token(l_brack_token)),
      Some(SyntaxElement::Node(elements.into_syntax())),
      Some(SyntaxElement::Token(r_brack_token)),
    ],
  ))
}
pub fn togi_array_rest_pattern(dot2_token: SyntaxToken) -> TogiArrayRestPatternBuilder {
  TogiArrayRestPatternBuilder {
    dot2_token,
    pattern: None,
  }
}
pub struct TogiArrayRestPatternBuilder {
  dot2_token: SyntaxToken,
  pattern: Option<AnyTogiPattern>,
}
impl TogiArrayRestPatternBuilder {
  pub fn with_pattern(mut self, pattern: AnyTogiPattern) -> Self {
    self.pattern = Some(pattern);
    self
  }

  pub fn build(self) -> TogiArrayRestPattern {
    TogiArrayRestPattern::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_ARRAY_REST_PATTERN,
      [
        Some(SyntaxElement::Token(self.dot2_token)),
        self
          .pattern
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_assignment_statement(
  target: AnyTogiExpression,
  operator_token: SyntaxToken,
  value: AnyTogiExpression,
) -> TogiAssignmentStatement {
  TogiAssignmentStatement::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ASSIGNMENT_STATEMENT,
    [
      Some(SyntaxElement::Node(target.into_syntax())),
      Some(SyntaxElement::Token(operator_token)),
      Some(SyntaxElement::Node(value.into_syntax())),
    ],
  ))
}
pub fn togi_attribute(
  hash_token: SyntaxToken,
  l_brack_token: SyntaxToken,
  name: TogiName,
  r_brack_token: SyntaxToken,
) -> TogiAttributeBuilder {
  TogiAttributeBuilder {
    hash_token,
    l_brack_token,
    name,
    r_brack_token,
    arguments: None,
  }
}
pub struct TogiAttributeBuilder {
  hash_token: SyntaxToken,
  l_brack_token: SyntaxToken,
  name: TogiName,
  r_brack_token: SyntaxToken,
  arguments: Option<TogiAttributeArguments>,
}
impl TogiAttributeBuilder {
  pub fn with_arguments(mut self, arguments: TogiAttributeArguments) -> Self {
    self.arguments = Some(arguments);
    self
  }

  pub fn build(self) -> TogiAttribute {
    TogiAttribute::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_ATTRIBUTE, [
      Some(SyntaxElement::Token(self.hash_token)),
      Some(SyntaxElement::Token(self.l_brack_token)),
      Some(SyntaxElement::Node(self.name.into_syntax())),
      self
        .arguments
        .map(|token| SyntaxElement::Node(token.into_syntax())),
      Some(SyntaxElement::Token(self.r_brack_token)),
    ]))
  }
}
pub fn togi_attribute_arguments(
  l_paren_token: SyntaxToken,
  items: TogiAttributeArgumentList,
  r_paren_token: SyntaxToken,
) -> TogiAttributeArguments {
  TogiAttributeArguments::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ATTRIBUTE_ARGUMENTS,
    [
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(items.into_syntax())),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_attribute_assignment(
  name: TogiName,
  colon_token: SyntaxToken,
  value: AnyTogiExpression,
) -> TogiAttributeAssignment {
  TogiAttributeAssignment::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ATTRIBUTE_ASSIGNMENT,
    [
      Some(SyntaxElement::Node(name.into_syntax())),
      Some(SyntaxElement::Token(colon_token)),
      Some(SyntaxElement::Node(value.into_syntax())),
    ],
  ))
}
pub fn togi_attributes(items: TogiAttributeList) -> TogiAttributes {
  TogiAttributes::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_ATTRIBUTES, [
    Some(SyntaxElement::Node(items.into_syntax())),
  ]))
}
pub fn togi_await_expression(
  argument: AnyTogiExpression,
  dot_token: SyntaxToken,
  await_token: SyntaxToken,
) -> TogiAwaitExpression {
  TogiAwaitExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_AWAIT_EXPRESSION,
    [
      Some(SyntaxElement::Node(argument.into_syntax())),
      Some(SyntaxElement::Token(dot_token)),
      Some(SyntaxElement::Token(await_token)),
    ],
  ))
}
pub fn togi_binary_expression(
  left: AnyTogiExpression,
  operator_token: SyntaxToken,
  right: AnyTogiExpression,
) -> TogiBinaryExpression {
  TogiBinaryExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BINARY_EXPRESSION,
    [
      Some(SyntaxElement::Node(left.into_syntax())),
      Some(SyntaxElement::Token(operator_token)),
      Some(SyntaxElement::Node(right.into_syntax())),
    ],
  ))
}
pub fn togi_block_expression(
  l_curly_token: SyntaxToken,
  statements: TogiStatementList,
  r_curly_token: SyntaxToken,
) -> TogiBlockExpression {
  TogiBlockExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BLOCK_EXPRESSION,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Node(statements.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
    ],
  ))
}
pub fn togi_boolean_literal_expression(value_token: SyntaxToken) -> TogiBooleanLiteralExpression {
  TogiBooleanLiteralExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BOOLEAN_LITERAL_EXPRESSION,
    [Some(SyntaxElement::Token(value_token))],
  ))
}
pub fn togi_break_expression(break_token: SyntaxToken) -> TogiBreakExpression {
  TogiBreakExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BREAK_EXPRESSION,
    [Some(SyntaxElement::Token(break_token))],
  ))
}
pub fn togi_break_statement(break_token: SyntaxToken) -> TogiBreakStatement {
  TogiBreakStatement::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BREAK_STATEMENT,
    [Some(SyntaxElement::Token(break_token))],
  ))
}
pub fn togi_call_arguments(
  l_curly_token: SyntaxToken,
  l_paren_token: SyntaxToken,
  items: TogiArgumentList,
  r_curly_token: SyntaxToken,
  r_paren_token: SyntaxToken,
) -> TogiCallArguments {
  TogiCallArguments::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_CALL_ARGUMENTS,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(items.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_call_expression(
  callee: AnyTogiExpression,
  arguments: TogiCallArguments,
) -> TogiCallExpression {
  TogiCallExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_CALL_EXPRESSION,
    [
      Some(SyntaxElement::Node(callee.into_syntax())),
      Some(SyntaxElement::Node(arguments.into_syntax())),
    ],
  ))
}
pub fn togi_cast_expression(
  argument: AnyTogiExpression,
  as_token: SyntaxToken,
  ty: AnyTogiType,
) -> TogiCastExpression {
  TogiCastExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_CAST_EXPRESSION,
    [
      Some(SyntaxElement::Node(argument.into_syntax())),
      Some(SyntaxElement::Token(as_token)),
      Some(SyntaxElement::Node(ty.into_syntax())),
    ],
  ))
}
pub fn togi_closure_expression(
  parameters: AnyTogiClosureParameters,
  fat_arrow_token: SyntaxToken,
  body: AnyTogiArmBody,
) -> TogiClosureExpression {
  TogiClosureExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_CLOSURE_EXPRESSION,
    [
      Some(SyntaxElement::Node(parameters.into_syntax())),
      Some(SyntaxElement::Token(fat_arrow_token)),
      Some(SyntaxElement::Node(body.into_syntax())),
    ],
  ))
}
pub fn togi_compose_expression(
  left: AnyTogiExpression,
  rangle2_token: SyntaxToken,
  right: AnyTogiExpression,
) -> TogiComposeExpression {
  TogiComposeExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_COMPOSE_EXPRESSION,
    [
      Some(SyntaxElement::Node(left.into_syntax())),
      Some(SyntaxElement::Token(rangle2_token)),
      Some(SyntaxElement::Node(right.into_syntax())),
    ],
  ))
}
pub fn togi_continue_expression(continue_token: SyntaxToken) -> TogiContinueExpression {
  TogiContinueExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_CONTINUE_EXPRESSION,
    [Some(SyntaxElement::Token(continue_token))],
  ))
}
pub fn togi_continue_statement(continue_token: SyntaxToken) -> TogiContinueStatement {
  TogiContinueStatement::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_CONTINUE_STATEMENT,
    [Some(SyntaxElement::Token(continue_token))],
  ))
}
pub fn togi_effect(name: TogiName) -> TogiEffectBuilder {
  TogiEffectBuilder {
    name,
    type_arguments: None,
  }
}
pub struct TogiEffectBuilder {
  name: TogiName,
  type_arguments: Option<TogiTypeArguments>,
}
impl TogiEffectBuilder {
  pub fn with_type_arguments(mut self, type_arguments: TogiTypeArguments) -> Self {
    self.type_arguments = Some(type_arguments);
    self
  }

  pub fn build(self) -> TogiEffect {
    TogiEffect::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_EFFECT, [
      Some(SyntaxElement::Node(self.name.into_syntax())),
      self
        .type_arguments
        .map(|token| SyntaxElement::Node(token.into_syntax())),
    ]))
  }
}
pub fn togi_effect_alias_declaration(
  effect_token: SyntaxToken,
  name: TogiName,
  eq_token: SyntaxToken,
  effects: AnyTogiEffectTerm,
) -> TogiEffectAliasDeclarationBuilder {
  TogiEffectAliasDeclarationBuilder {
    effect_token,
    name,
    eq_token,
    effects,
    attributes: None,
    export_token: None,
    type_parameters: None,
  }
}
pub struct TogiEffectAliasDeclarationBuilder {
  effect_token: SyntaxToken,
  name: TogiName,
  eq_token: SyntaxToken,
  effects: AnyTogiEffectTerm,
  attributes: Option<TogiAttributes>,
  export_token: Option<SyntaxToken>,
  type_parameters: Option<TogiTypeParameters>,
}
impl TogiEffectAliasDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_export_token(mut self, export_token: SyntaxToken) -> Self {
    self.export_token = Some(export_token);
    self
  }

  pub fn with_type_parameters(mut self, type_parameters: TogiTypeParameters) -> Self {
    self.type_parameters = Some(type_parameters);
    self
  }

  pub fn build(self) -> TogiEffectAliasDeclaration {
    TogiEffectAliasDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self.export_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Token(self.effect_token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .type_parameters
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.eq_token)),
        Some(SyntaxElement::Node(self.effects.into_syntax())),
      ],
    ))
  }
}
pub fn togi_effect_ctl_operation(
  ctl_token: SyntaxToken,
  name: TogiName,
  parameters: TogiParameters,
) -> TogiEffectCtlOperationBuilder {
  TogiEffectCtlOperationBuilder {
    ctl_token,
    name,
    parameters,
    return_type: None,
    effects: None,
  }
}
pub struct TogiEffectCtlOperationBuilder {
  ctl_token: SyntaxToken,
  name: TogiName,
  parameters: TogiParameters,
  return_type: Option<TogiReturnType>,
  effects: Option<TogiEffectRow>,
}
impl TogiEffectCtlOperationBuilder {
  pub fn with_return_type(mut self, return_type: TogiReturnType) -> Self {
    self.return_type = Some(return_type);
    self
  }

  pub fn with_effects(mut self, effects: TogiEffectRow) -> Self {
    self.effects = Some(effects);
    self
  }

  pub fn build(self) -> TogiEffectCtlOperation {
    TogiEffectCtlOperation::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_EFFECT_CTL_OPERATION,
      [
        Some(SyntaxElement::Token(self.ctl_token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        Some(SyntaxElement::Node(self.parameters.into_syntax())),
        self
          .return_type
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self
          .effects
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_effect_declaration(
  effect_token: SyntaxToken,
  name: TogiName,
  l_curly_token: SyntaxToken,
  operations: TogiEffectOperationList,
  r_curly_token: SyntaxToken,
) -> TogiEffectDeclarationBuilder {
  TogiEffectDeclarationBuilder {
    effect_token,
    name,
    l_curly_token,
    operations,
    r_curly_token,
    attributes: None,
    export_token: None,
    type_parameters: None,
  }
}
pub struct TogiEffectDeclarationBuilder {
  effect_token: SyntaxToken,
  name: TogiName,
  l_curly_token: SyntaxToken,
  operations: TogiEffectOperationList,
  r_curly_token: SyntaxToken,
  attributes: Option<TogiAttributes>,
  export_token: Option<SyntaxToken>,
  type_parameters: Option<TogiTypeParameters>,
}
impl TogiEffectDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_export_token(mut self, export_token: SyntaxToken) -> Self {
    self.export_token = Some(export_token);
    self
  }

  pub fn with_type_parameters(mut self, type_parameters: TogiTypeParameters) -> Self {
    self.type_parameters = Some(type_parameters);
    self
  }

  pub fn build(self) -> TogiEffectDeclaration {
    TogiEffectDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_EFFECT_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self.export_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Token(self.effect_token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .type_parameters
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.l_curly_token)),
        Some(SyntaxElement::Node(self.operations.into_syntax())),
        Some(SyntaxElement::Token(self.r_curly_token)),
      ],
    ))
  }
}
pub fn togi_effect_fn_operation(
  fn_token: SyntaxToken,
  name: TogiName,
  parameters: TogiParameters,
) -> TogiEffectFnOperationBuilder {
  TogiEffectFnOperationBuilder {
    fn_token,
    name,
    parameters,
    return_type: None,
    effects: None,
  }
}
pub struct TogiEffectFnOperationBuilder {
  fn_token: SyntaxToken,
  name: TogiName,
  parameters: TogiParameters,
  return_type: Option<TogiReturnType>,
  effects: Option<TogiEffectRow>,
}
impl TogiEffectFnOperationBuilder {
  pub fn with_return_type(mut self, return_type: TogiReturnType) -> Self {
    self.return_type = Some(return_type);
    self
  }

  pub fn with_effects(mut self, effects: TogiEffectRow) -> Self {
    self.effects = Some(effects);
    self
  }

  pub fn build(self) -> TogiEffectFnOperation {
    TogiEffectFnOperation::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_EFFECT_FN_OPERATION,
      [
        Some(SyntaxElement::Token(self.fn_token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        Some(SyntaxElement::Node(self.parameters.into_syntax())),
        self
          .return_type
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self
          .effects
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_effect_row(with_token: SyntaxToken, effects: AnyTogiEffectTerm) -> TogiEffectRow {
  TogiEffectRow::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_EFFECT_ROW, [
    Some(SyntaxElement::Token(with_token)),
    Some(SyntaxElement::Node(effects.into_syntax())),
  ]))
}
pub fn togi_effect_sum(
  left: AnyTogiEffectTerm,
  plus_token: SyntaxToken,
  right: AnyTogiEffectTerm,
) -> TogiEffectSum {
  TogiEffectSum::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_EFFECT_SUM, [
    Some(SyntaxElement::Node(left.into_syntax())),
    Some(SyntaxElement::Token(plus_token)),
    Some(SyntaxElement::Node(right.into_syntax())),
  ]))
}
pub fn togi_else_clause(else_token: SyntaxToken, body: AnyTogiElseBody) -> TogiElseClause {
  TogiElseClause::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ELSE_CLAUSE,
    [
      Some(SyntaxElement::Token(else_token)),
      Some(SyntaxElement::Node(body.into_syntax())),
    ],
  ))
}
pub fn togi_enum_declaration(
  enum_token: SyntaxToken,
  name: TogiName,
  l_curly_token: SyntaxToken,
  variants: TogiVariantList,
  r_curly_token: SyntaxToken,
) -> TogiEnumDeclarationBuilder {
  TogiEnumDeclarationBuilder {
    enum_token,
    name,
    l_curly_token,
    variants,
    r_curly_token,
    attributes: None,
    export_token: None,
    type_parameters: None,
  }
}
pub struct TogiEnumDeclarationBuilder {
  enum_token: SyntaxToken,
  name: TogiName,
  l_curly_token: SyntaxToken,
  variants: TogiVariantList,
  r_curly_token: SyntaxToken,
  attributes: Option<TogiAttributes>,
  export_token: Option<SyntaxToken>,
  type_parameters: Option<TogiTypeParameters>,
}
impl TogiEnumDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_export_token(mut self, export_token: SyntaxToken) -> Self {
    self.export_token = Some(export_token);
    self
  }

  pub fn with_type_parameters(mut self, type_parameters: TogiTypeParameters) -> Self {
    self.type_parameters = Some(type_parameters);
    self
  }

  pub fn build(self) -> TogiEnumDeclaration {
    TogiEnumDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_ENUM_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self.export_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Token(self.enum_token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .type_parameters
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.l_curly_token)),
        Some(SyntaxElement::Node(self.variants.into_syntax())),
        Some(SyntaxElement::Token(self.r_curly_token)),
      ],
    ))
  }
}
pub fn togi_enum_variant(name: TogiName) -> TogiEnumVariantBuilder {
  TogiEnumVariantBuilder {
    name,
    attributes: None,
    fields: None,
  }
}
pub struct TogiEnumVariantBuilder {
  name: TogiName,
  attributes: Option<TogiAttributes>,
  fields: Option<TogiVariantFields>,
}
impl TogiEnumVariantBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_fields(mut self, fields: TogiVariantFields) -> Self {
    self.fields = Some(fields);
    self
  }

  pub fn build(self) -> TogiEnumVariant {
    TogiEnumVariant::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_ENUM_VARIANT,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .fields
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_export_all_declaration(
  export_token: SyntaxToken,
  star_token: SyntaxToken,
) -> TogiExportAllDeclarationBuilder {
  TogiExportAllDeclarationBuilder {
    export_token,
    star_token,
    attributes: None,
    as_token: None,
    name: None,
    source_clause: None,
  }
}
pub struct TogiExportAllDeclarationBuilder {
  export_token: SyntaxToken,
  star_token: SyntaxToken,
  attributes: Option<TogiAttributes>,
  as_token: Option<SyntaxToken>,
  name: Option<TogiName>,
  source_clause: Option<TogiModuleSourceClause>,
}
impl TogiExportAllDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_as_token(mut self, as_token: SyntaxToken) -> Self {
    self.as_token = Some(as_token);
    self
  }

  pub fn with_name(mut self, name: TogiName) -> Self {
    self.name = Some(name);
    self
  }

  pub fn with_source_clause(mut self, source_clause: TogiModuleSourceClause) -> Self {
    self.source_clause = Some(source_clause);
    self
  }

  pub fn build(self) -> TogiExportAllDeclaration {
    TogiExportAllDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.export_token)),
        Some(SyntaxElement::Token(self.star_token)),
        self.as_token.map(|token| SyntaxElement::Token(token)),
        self
          .name
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self
          .source_clause
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_export_default_declaration(
  export_token: SyntaxToken,
  default_token: SyntaxToken,
  expression: AnyTogiExpression,
) -> TogiExportDefaultDeclarationBuilder {
  TogiExportDefaultDeclarationBuilder {
    export_token,
    default_token,
    expression,
    attributes: None,
  }
}
pub struct TogiExportDefaultDeclarationBuilder {
  export_token: SyntaxToken,
  default_token: SyntaxToken,
  expression: AnyTogiExpression,
  attributes: Option<TogiAttributes>,
}
impl TogiExportDefaultDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn build(self) -> TogiExportDefaultDeclaration {
    TogiExportDefaultDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.export_token)),
        Some(SyntaxElement::Token(self.default_token)),
        Some(SyntaxElement::Node(self.expression.into_syntax())),
      ],
    ))
  }
}
pub fn togi_export_named_declaration(
  export_token: SyntaxToken,
  l_curly_token: SyntaxToken,
  specifiers: TogiExportSpecifierList,
  r_curly_token: SyntaxToken,
) -> TogiExportNamedDeclarationBuilder {
  TogiExportNamedDeclarationBuilder {
    export_token,
    l_curly_token,
    specifiers,
    r_curly_token,
    attributes: None,
    source_clause: None,
  }
}
pub struct TogiExportNamedDeclarationBuilder {
  export_token: SyntaxToken,
  l_curly_token: SyntaxToken,
  specifiers: TogiExportSpecifierList,
  r_curly_token: SyntaxToken,
  attributes: Option<TogiAttributes>,
  source_clause: Option<TogiModuleSourceClause>,
}
impl TogiExportNamedDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_source_clause(mut self, source_clause: TogiModuleSourceClause) -> Self {
    self.source_clause = Some(source_clause);
    self
  }

  pub fn build(self) -> TogiExportNamedDeclaration {
    TogiExportNamedDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.export_token)),
        Some(SyntaxElement::Token(self.l_curly_token)),
        Some(SyntaxElement::Node(self.specifiers.into_syntax())),
        Some(SyntaxElement::Token(self.r_curly_token)),
        self
          .source_clause
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_export_specifier(name: TogiName) -> TogiExportSpecifierBuilder {
  TogiExportSpecifierBuilder {
    name,
    as_token: None,
    alias: None,
  }
}
pub struct TogiExportSpecifierBuilder {
  name: TogiName,
  as_token: Option<SyntaxToken>,
  alias: Option<TogiName>,
}
impl TogiExportSpecifierBuilder {
  pub fn with_as_token(mut self, as_token: SyntaxToken) -> Self {
    self.as_token = Some(as_token);
    self
  }

  pub fn with_alias(mut self, alias: TogiName) -> Self {
    self.alias = Some(alias);
    self
  }

  pub fn build(self) -> TogiExportSpecifier {
    TogiExportSpecifier::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_EXPORT_SPECIFIER,
      [
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self.as_token.map(|token| SyntaxElement::Token(token)),
        self
          .alias
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_expression_body(
  eq_token: SyntaxToken,
  expression: AnyTogiExpression,
) -> TogiExpressionBody {
  TogiExpressionBody::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_EXPRESSION_BODY,
    [
      Some(SyntaxElement::Token(eq_token)),
      Some(SyntaxElement::Node(expression.into_syntax())),
    ],
  ))
}
pub fn togi_expression_condition(expression: AnyTogiExpression) -> TogiExpressionCondition {
  TogiExpressionCondition::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_EXPRESSION_CONDITION,
    [Some(SyntaxElement::Node(expression.into_syntax()))],
  ))
}
pub fn togi_expression_statement(expression: AnyTogiExpression) -> TogiExpressionStatement {
  TogiExpressionStatement::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_EXPRESSION_STATEMENT,
    [Some(SyntaxElement::Node(expression.into_syntax()))],
  ))
}
pub fn togi_field(ty: AnyTogiType) -> TogiFieldBuilder {
  TogiFieldBuilder {
    ty,
    name: None,
    colon_token: None,
  }
}
pub struct TogiFieldBuilder {
  ty: AnyTogiType,
  name: Option<TogiName>,
  colon_token: Option<SyntaxToken>,
}
impl TogiFieldBuilder {
  pub fn with_name(mut self, name: TogiName) -> Self {
    self.name = Some(name);
    self
  }

  pub fn with_colon_token(mut self, colon_token: SyntaxToken) -> Self {
    self.colon_token = Some(colon_token);
    self
  }

  pub fn build(self) -> TogiField {
    TogiField::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_FIELD, [
      self
        .name
        .map(|token| SyntaxElement::Node(token.into_syntax())),
      self.colon_token.map(|token| SyntaxElement::Token(token)),
      Some(SyntaxElement::Node(self.ty.into_syntax())),
    ]))
  }
}
pub fn togi_fn_closure_expression(
  fn_token: SyntaxToken,
  parameters: TogiParameters,
  body: AnyTogiFunctionBody,
) -> TogiFnClosureExpressionBuilder {
  TogiFnClosureExpressionBuilder {
    fn_token,
    parameters,
    body,
    return_type: None,
    effects: None,
  }
}
pub struct TogiFnClosureExpressionBuilder {
  fn_token: SyntaxToken,
  parameters: TogiParameters,
  body: AnyTogiFunctionBody,
  return_type: Option<TogiReturnType>,
  effects: Option<TogiEffectRow>,
}
impl TogiFnClosureExpressionBuilder {
  pub fn with_return_type(mut self, return_type: TogiReturnType) -> Self {
    self.return_type = Some(return_type);
    self
  }

  pub fn with_effects(mut self, effects: TogiEffectRow) -> Self {
    self.effects = Some(effects);
    self
  }

  pub fn build(self) -> TogiFnClosureExpression {
    TogiFnClosureExpression::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_FN_CLOSURE_EXPRESSION,
      [
        Some(SyntaxElement::Token(self.fn_token)),
        Some(SyntaxElement::Node(self.parameters.into_syntax())),
        self
          .return_type
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self
          .effects
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Node(self.body.into_syntax())),
      ],
    ))
  }
}
pub fn togi_fn_declaration(
  fn_token: SyntaxToken,
  name: TogiName,
  parameters: TogiParameters,
  body: AnyTogiFunctionBody,
) -> TogiFnDeclarationBuilder {
  TogiFnDeclarationBuilder {
    fn_token,
    name,
    parameters,
    body,
    attributes: None,
    export_token: None,
    receiver: None,
    type_parameters: None,
    return_type: None,
    effects: None,
  }
}
pub struct TogiFnDeclarationBuilder {
  fn_token: SyntaxToken,
  name: TogiName,
  parameters: TogiParameters,
  body: AnyTogiFunctionBody,
  attributes: Option<TogiAttributes>,
  export_token: Option<SyntaxToken>,
  receiver: Option<TogiMethodReceiver>,
  type_parameters: Option<TogiTypeParameters>,
  return_type: Option<TogiReturnType>,
  effects: Option<TogiEffectRow>,
}
impl TogiFnDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_export_token(mut self, export_token: SyntaxToken) -> Self {
    self.export_token = Some(export_token);
    self
  }

  pub fn with_receiver(mut self, receiver: TogiMethodReceiver) -> Self {
    self.receiver = Some(receiver);
    self
  }

  pub fn with_type_parameters(mut self, type_parameters: TogiTypeParameters) -> Self {
    self.type_parameters = Some(type_parameters);
    self
  }

  pub fn with_return_type(mut self, return_type: TogiReturnType) -> Self {
    self.return_type = Some(return_type);
    self
  }

  pub fn with_effects(mut self, effects: TogiEffectRow) -> Self {
    self.effects = Some(effects);
    self
  }

  pub fn build(self) -> TogiFnDeclaration {
    TogiFnDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_FN_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self.export_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Token(self.fn_token)),
        self
          .receiver
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .type_parameters
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Node(self.parameters.into_syntax())),
        self
          .return_type
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self
          .effects
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Node(self.body.into_syntax())),
      ],
    ))
  }
}
pub fn togi_for_statement(
  for_token: SyntaxToken,
  pattern: AnyTogiPattern,
  in_token: SyntaxToken,
  iterable: AnyTogiExpression,
  body: TogiBlockExpression,
) -> TogiForStatement {
  TogiForStatement::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_FOR_STATEMENT,
    [
      Some(SyntaxElement::Token(for_token)),
      Some(SyntaxElement::Node(pattern.into_syntax())),
      Some(SyntaxElement::Token(in_token)),
      Some(SyntaxElement::Node(iterable.into_syntax())),
      Some(SyntaxElement::Node(body.into_syntax())),
    ],
  ))
}
pub fn togi_function_type(
  fn_token: SyntaxToken,
  parameters: TogiFunctionTypeParameters,
) -> TogiFunctionTypeBuilder {
  TogiFunctionTypeBuilder {
    fn_token,
    parameters,
    return_type: None,
    effects: None,
  }
}
pub struct TogiFunctionTypeBuilder {
  fn_token: SyntaxToken,
  parameters: TogiFunctionTypeParameters,
  return_type: Option<TogiReturnType>,
  effects: Option<TogiEffectRow>,
}
impl TogiFunctionTypeBuilder {
  pub fn with_return_type(mut self, return_type: TogiReturnType) -> Self {
    self.return_type = Some(return_type);
    self
  }

  pub fn with_effects(mut self, effects: TogiEffectRow) -> Self {
    self.effects = Some(effects);
    self
  }

  pub fn build(self) -> TogiFunctionType {
    TogiFunctionType::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_FUNCTION_TYPE,
      [
        Some(SyntaxElement::Token(self.fn_token)),
        Some(SyntaxElement::Node(self.parameters.into_syntax())),
        self
          .return_type
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self
          .effects
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_function_type_parameters(
  l_paren_token: SyntaxToken,
  items: TogiFunctionTypeParameterList,
  r_paren_token: SyntaxToken,
) -> TogiFunctionTypeParameters {
  TogiFunctionTypeParameters::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_FUNCTION_TYPE_PARAMETERS,
    [
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(items.into_syntax())),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_generic_parameter(name: TogiName) -> TogiGenericParameterBuilder {
  TogiGenericParameterBuilder { name, bounds: None }
}
pub struct TogiGenericParameterBuilder {
  name: TogiName,
  bounds: Option<TogiTypeBounds>,
}
impl TogiGenericParameterBuilder {
  pub fn with_bounds(mut self, bounds: TogiTypeBounds) -> Self {
    self.bounds = Some(bounds);
    self
  }

  pub fn build(self) -> TogiGenericParameter {
    TogiGenericParameter::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_GENERIC_PARAMETER,
      [
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .bounds
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_handle_expression(
  handle_token: SyntaxToken,
  expression: AnyTogiHandleSubject,
  l_curly_token: SyntaxToken,
  clauses: TogiHandlerClauseList,
  r_curly_token: SyntaxToken,
) -> TogiHandleExpression {
  TogiHandleExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_HANDLE_EXPRESSION,
    [
      Some(SyntaxElement::Token(handle_token)),
      Some(SyntaxElement::Node(expression.into_syntax())),
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Node(clauses.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
    ],
  ))
}
pub fn togi_identifier_pattern(name: TogiName) -> TogiIdentifierPatternBuilder {
  TogiIdentifierPatternBuilder {
    name,
    mut_token: None,
  }
}
pub struct TogiIdentifierPatternBuilder {
  name: TogiName,
  mut_token: Option<SyntaxToken>,
}
impl TogiIdentifierPatternBuilder {
  pub fn with_mut_token(mut self, mut_token: SyntaxToken) -> Self {
    self.mut_token = Some(mut_token);
    self
  }

  pub fn build(self) -> TogiIdentifierPattern {
    TogiIdentifierPattern::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN,
      [
        self.mut_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
      ],
    ))
  }
}
pub fn togi_if_expression(
  if_token: SyntaxToken,
  condition: AnyTogiIfCondition,
  then_branch: TogiBlockExpression,
) -> TogiIfExpressionBuilder {
  TogiIfExpressionBuilder {
    if_token,
    condition,
    then_branch,
    else_branch: None,
  }
}
pub struct TogiIfExpressionBuilder {
  if_token: SyntaxToken,
  condition: AnyTogiIfCondition,
  then_branch: TogiBlockExpression,
  else_branch: Option<TogiElseClause>,
}
impl TogiIfExpressionBuilder {
  pub fn with_else_branch(mut self, else_branch: TogiElseClause) -> Self {
    self.else_branch = Some(else_branch);
    self
  }

  pub fn build(self) -> TogiIfExpression {
    TogiIfExpression::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_IF_EXPRESSION,
      [
        Some(SyntaxElement::Token(self.if_token)),
        Some(SyntaxElement::Node(self.condition.into_syntax())),
        Some(SyntaxElement::Node(self.then_branch.into_syntax())),
        self
          .else_branch
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_import_declaration(import_token: SyntaxToken) -> TogiImportDeclarationBuilder {
  TogiImportDeclarationBuilder {
    import_token,
    default_specifier: None,
    comma_token: None,
    specifiers: None,
    source_clause: None,
  }
}
pub struct TogiImportDeclarationBuilder {
  import_token: SyntaxToken,
  default_specifier: Option<TogiImportDefaultSpecifier>,
  comma_token: Option<SyntaxToken>,
  specifiers: Option<AnyTogiImportSpecifiers>,
  source_clause: Option<TogiModuleSourceClause>,
}
impl TogiImportDeclarationBuilder {
  pub fn with_default_specifier(mut self, default_specifier: TogiImportDefaultSpecifier) -> Self {
    self.default_specifier = Some(default_specifier);
    self
  }

  pub fn with_comma_token(mut self, comma_token: SyntaxToken) -> Self {
    self.comma_token = Some(comma_token);
    self
  }

  pub fn with_specifiers(mut self, specifiers: AnyTogiImportSpecifiers) -> Self {
    self.specifiers = Some(specifiers);
    self
  }

  pub fn with_source_clause(mut self, source_clause: TogiModuleSourceClause) -> Self {
    self.source_clause = Some(source_clause);
    self
  }

  pub fn build(self) -> TogiImportDeclaration {
    TogiImportDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_IMPORT_DECLARATION,
      [
        Some(SyntaxElement::Token(self.import_token)),
        self
          .default_specifier
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self.comma_token.map(|token| SyntaxElement::Token(token)),
        self
          .specifiers
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self
          .source_clause
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_import_default_specifier(name: TogiName) -> TogiImportDefaultSpecifier {
  TogiImportDefaultSpecifier::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_IMPORT_DEFAULT_SPECIFIER,
    [Some(SyntaxElement::Node(name.into_syntax()))],
  ))
}
pub fn togi_import_meta_expression(
  import_token: SyntaxToken,
  dot_token: SyntaxToken,
  meta: TogiName,
) -> TogiImportMetaExpression {
  TogiImportMetaExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_IMPORT_META_EXPRESSION,
    [
      Some(SyntaxElement::Token(import_token)),
      Some(SyntaxElement::Token(dot_token)),
      Some(SyntaxElement::Node(meta.into_syntax())),
    ],
  ))
}
pub fn togi_import_specifier(name: TogiName) -> TogiImportSpecifierBuilder {
  TogiImportSpecifierBuilder {
    name,
    as_token: None,
    alias: None,
  }
}
pub struct TogiImportSpecifierBuilder {
  name: TogiName,
  as_token: Option<SyntaxToken>,
  alias: Option<TogiName>,
}
impl TogiImportSpecifierBuilder {
  pub fn with_as_token(mut self, as_token: SyntaxToken) -> Self {
    self.as_token = Some(as_token);
    self
  }

  pub fn with_alias(mut self, alias: TogiName) -> Self {
    self.alias = Some(alias);
    self
  }

  pub fn build(self) -> TogiImportSpecifier {
    TogiImportSpecifier::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_IMPORT_SPECIFIER,
      [
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self.as_token.map(|token| SyntaxElement::Token(token)),
        self
          .alias
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_index_expression(
  object: AnyTogiExpression,
  l_brack_token: SyntaxToken,
  index: AnyTogiExpression,
  r_brack_token: SyntaxToken,
) -> TogiIndexExpression {
  TogiIndexExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_INDEX_EXPRESSION,
    [
      Some(SyntaxElement::Node(object.into_syntax())),
      Some(SyntaxElement::Token(l_brack_token)),
      Some(SyntaxElement::Node(index.into_syntax())),
      Some(SyntaxElement::Token(r_brack_token)),
    ],
  ))
}
pub fn togi_jsx_attribute(name: AnyTogiJsxTagName) -> TogiJsxAttributeBuilder {
  TogiJsxAttributeBuilder {
    name,
    initializer: None,
  }
}
pub struct TogiJsxAttributeBuilder {
  name: AnyTogiJsxTagName,
  initializer: Option<TogiJsxAttributeInitializerClause>,
}
impl TogiJsxAttributeBuilder {
  pub fn with_initializer(mut self, initializer: TogiJsxAttributeInitializerClause) -> Self {
    self.initializer = Some(initializer);
    self
  }

  pub fn build(self) -> TogiJsxAttribute {
    TogiJsxAttribute::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_JSX_ATTRIBUTE,
      [
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .initializer
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_jsx_attribute_initializer_clause(
  eq_token: SyntaxToken,
  value: AnyTogiJsxAttributeValue,
) -> TogiJsxAttributeInitializerClause {
  TogiJsxAttributeInitializerClause::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE,
    [
      Some(SyntaxElement::Token(eq_token)),
      Some(SyntaxElement::Node(value.into_syntax())),
    ],
  ))
}
pub fn togi_jsx_closing_element(
  l_angle_token: SyntaxToken,
  slash_token: SyntaxToken,
  r_angle_token: SyntaxToken,
) -> TogiJsxClosingElementBuilder {
  TogiJsxClosingElementBuilder {
    l_angle_token,
    slash_token,
    r_angle_token,
    name: None,
  }
}
pub struct TogiJsxClosingElementBuilder {
  l_angle_token: SyntaxToken,
  slash_token: SyntaxToken,
  r_angle_token: SyntaxToken,
  name: Option<AnyTogiJsxTagName>,
}
impl TogiJsxClosingElementBuilder {
  pub fn with_name(mut self, name: AnyTogiJsxTagName) -> Self {
    self.name = Some(name);
    self
  }

  pub fn build(self) -> TogiJsxClosingElement {
    TogiJsxClosingElement::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_JSX_CLOSING_ELEMENT,
      [
        Some(SyntaxElement::Token(self.l_angle_token)),
        Some(SyntaxElement::Token(self.slash_token)),
        self
          .name
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.r_angle_token)),
      ],
    ))
  }
}
pub fn togi_jsx_closing_fragment(
  l_angle_token: SyntaxToken,
  slash_token: SyntaxToken,
  r_angle_token: SyntaxToken,
) -> TogiJsxClosingFragment {
  TogiJsxClosingFragment::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_CLOSING_FRAGMENT,
    [
      Some(SyntaxElement::Token(l_angle_token)),
      Some(SyntaxElement::Token(slash_token)),
      Some(SyntaxElement::Token(r_angle_token)),
    ],
  ))
}
pub fn togi_jsx_element_expression(
  opening_tag: TogiJsxOpeningElement,
  children: TogiJsxChildList,
  closing_tag: TogiJsxClosingElement,
) -> TogiJsxElementExpression {
  TogiJsxElementExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_ELEMENT_EXPRESSION,
    [
      Some(SyntaxElement::Node(opening_tag.into_syntax())),
      Some(SyntaxElement::Node(children.into_syntax())),
      Some(SyntaxElement::Node(closing_tag.into_syntax())),
    ],
  ))
}
pub fn togi_jsx_expression_attribute_value(
  l_curly_token: SyntaxToken,
  expression: AnyTogiExpression,
  r_curly_token: SyntaxToken,
) -> TogiJsxExpressionAttributeValue {
  TogiJsxExpressionAttributeValue::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Node(expression.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
    ],
  ))
}
pub fn togi_jsx_expression_child(
  l_curly_token: SyntaxToken,
  r_curly_token: SyntaxToken,
) -> TogiJsxExpressionChildBuilder {
  TogiJsxExpressionChildBuilder {
    l_curly_token,
    r_curly_token,
    expression: None,
  }
}
pub struct TogiJsxExpressionChildBuilder {
  l_curly_token: SyntaxToken,
  r_curly_token: SyntaxToken,
  expression: Option<AnyTogiExpression>,
}
impl TogiJsxExpressionChildBuilder {
  pub fn with_expression(mut self, expression: AnyTogiExpression) -> Self {
    self.expression = Some(expression);
    self
  }

  pub fn build(self) -> TogiJsxExpressionChild {
    TogiJsxExpressionChild::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_JSX_EXPRESSION_CHILD,
      [
        Some(SyntaxElement::Token(self.l_curly_token)),
        self
          .expression
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.r_curly_token)),
      ],
    ))
  }
}
pub fn togi_jsx_fragment_expression(
  opening_tag: TogiJsxOpeningFragment,
  children: TogiJsxChildList,
  closing_tag: TogiJsxClosingFragment,
) -> TogiJsxFragmentExpression {
  TogiJsxFragmentExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_FRAGMENT_EXPRESSION,
    [
      Some(SyntaxElement::Node(opening_tag.into_syntax())),
      Some(SyntaxElement::Node(children.into_syntax())),
      Some(SyntaxElement::Node(closing_tag.into_syntax())),
    ],
  ))
}
pub fn togi_jsx_member_name(
  object: AnyTogiJsxTagName,
  dot_token: SyntaxToken,
  member: TogiJsxName,
) -> TogiJsxMemberName {
  TogiJsxMemberName::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_MEMBER_NAME,
    [
      Some(SyntaxElement::Node(object.into_syntax())),
      Some(SyntaxElement::Token(dot_token)),
      Some(SyntaxElement::Node(member.into_syntax())),
    ],
  ))
}
pub fn togi_jsx_name(value_token: SyntaxToken) -> TogiJsxName {
  TogiJsxName::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_JSX_NAME, [
    Some(SyntaxElement::Token(value_token)),
  ]))
}
pub fn togi_jsx_namespace_name(
  namespace: TogiJsxName,
  colon_token: SyntaxToken,
  name: TogiJsxName,
) -> TogiJsxNamespaceName {
  TogiJsxNamespaceName::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_NAMESPACE_NAME,
    [
      Some(SyntaxElement::Node(namespace.into_syntax())),
      Some(SyntaxElement::Token(colon_token)),
      Some(SyntaxElement::Node(name.into_syntax())),
    ],
  ))
}
pub fn togi_jsx_opening_element(
  l_angle_token: SyntaxToken,
  name: AnyTogiJsxTagName,
  attributes: TogiJsxAttributeList,
  r_angle_token: SyntaxToken,
) -> TogiJsxOpeningElement {
  TogiJsxOpeningElement::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_OPENING_ELEMENT,
    [
      Some(SyntaxElement::Token(l_angle_token)),
      Some(SyntaxElement::Node(name.into_syntax())),
      Some(SyntaxElement::Node(attributes.into_syntax())),
      Some(SyntaxElement::Token(r_angle_token)),
    ],
  ))
}
pub fn togi_jsx_opening_fragment(
  l_angle_token: SyntaxToken,
  r_angle_token: SyntaxToken,
) -> TogiJsxOpeningFragment {
  TogiJsxOpeningFragment::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_OPENING_FRAGMENT,
    [
      Some(SyntaxElement::Token(l_angle_token)),
      Some(SyntaxElement::Token(r_angle_token)),
    ],
  ))
}
pub fn togi_jsx_self_closing_element_expression(
  l_angle_token: SyntaxToken,
  name: AnyTogiJsxTagName,
  attributes: TogiJsxAttributeList,
  slash_token: SyntaxToken,
  r_angle_token: SyntaxToken,
) -> TogiJsxSelfClosingElementExpression {
  TogiJsxSelfClosingElementExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION,
    [
      Some(SyntaxElement::Token(l_angle_token)),
      Some(SyntaxElement::Node(name.into_syntax())),
      Some(SyntaxElement::Node(attributes.into_syntax())),
      Some(SyntaxElement::Token(slash_token)),
      Some(SyntaxElement::Token(r_angle_token)),
    ],
  ))
}
pub fn togi_jsx_spread_attribute(
  l_curly_token: SyntaxToken,
  dot3_token: SyntaxToken,
  r_curly_token: SyntaxToken,
) -> TogiJsxSpreadAttributeBuilder {
  TogiJsxSpreadAttributeBuilder {
    l_curly_token,
    dot3_token,
    r_curly_token,
    argument: None,
  }
}
pub struct TogiJsxSpreadAttributeBuilder {
  l_curly_token: SyntaxToken,
  dot3_token: SyntaxToken,
  r_curly_token: SyntaxToken,
  argument: Option<AnyTogiExpression>,
}
impl TogiJsxSpreadAttributeBuilder {
  pub fn with_argument(mut self, argument: AnyTogiExpression) -> Self {
    self.argument = Some(argument);
    self
  }

  pub fn build(self) -> TogiJsxSpreadAttribute {
    TogiJsxSpreadAttribute::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_JSX_SPREAD_ATTRIBUTE,
      [
        Some(SyntaxElement::Token(self.l_curly_token)),
        Some(SyntaxElement::Token(self.dot3_token)),
        self
          .argument
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.r_curly_token)),
      ],
    ))
  }
}
pub fn togi_jsx_string(value_token: SyntaxToken) -> TogiJsxString {
  TogiJsxString::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_JSX_STRING, [
    Some(SyntaxElement::Token(value_token)),
  ]))
}
pub fn togi_jsx_text(value_token: SyntaxToken) -> TogiJsxText {
  TogiJsxText::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_JSX_TEXT, [
    Some(SyntaxElement::Token(value_token)),
  ]))
}
pub fn togi_let_condition(
  let_token: SyntaxToken,
  pattern: AnyTogiPattern,
  eq_token: SyntaxToken,
  expression: AnyTogiExpression,
) -> TogiLetCondition {
  TogiLetCondition::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_LET_CONDITION,
    [
      Some(SyntaxElement::Token(let_token)),
      Some(SyntaxElement::Node(pattern.into_syntax())),
      Some(SyntaxElement::Token(eq_token)),
      Some(SyntaxElement::Node(expression.into_syntax())),
    ],
  ))
}
pub fn togi_let_else_clause(
  else_token: SyntaxToken,
  body: TogiBlockExpression,
) -> TogiLetElseClause {
  TogiLetElseClause::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_LET_ELSE_CLAUSE,
    [
      Some(SyntaxElement::Token(else_token)),
      Some(SyntaxElement::Node(body.into_syntax())),
    ],
  ))
}
pub fn togi_let_statement(
  let_token: SyntaxToken,
  pattern: AnyTogiPattern,
  eq_token: SyntaxToken,
  initializer: AnyTogiExpression,
) -> TogiLetStatementBuilder {
  TogiLetStatementBuilder {
    let_token,
    pattern,
    eq_token,
    initializer,
    type_annotation: None,
    else_clause: None,
  }
}
pub struct TogiLetStatementBuilder {
  let_token: SyntaxToken,
  pattern: AnyTogiPattern,
  eq_token: SyntaxToken,
  initializer: AnyTogiExpression,
  type_annotation: Option<TogiTypeAnnotation>,
  else_clause: Option<TogiLetElseClause>,
}
impl TogiLetStatementBuilder {
  pub fn with_type_annotation(mut self, type_annotation: TogiTypeAnnotation) -> Self {
    self.type_annotation = Some(type_annotation);
    self
  }

  pub fn with_else_clause(mut self, else_clause: TogiLetElseClause) -> Self {
    self.else_clause = Some(else_clause);
    self
  }

  pub fn build(self) -> TogiLetStatement {
    TogiLetStatement::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_LET_STATEMENT,
      [
        Some(SyntaxElement::Token(self.let_token)),
        Some(SyntaxElement::Node(self.pattern.into_syntax())),
        self
          .type_annotation
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.eq_token)),
        Some(SyntaxElement::Node(self.initializer.into_syntax())),
        self
          .else_clause
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_literal_pattern(value_token: SyntaxToken) -> TogiLiteralPatternBuilder {
  TogiLiteralPatternBuilder {
    value_token,
    minus_token: None,
  }
}
pub struct TogiLiteralPatternBuilder {
  value_token: SyntaxToken,
  minus_token: Option<SyntaxToken>,
}
impl TogiLiteralPatternBuilder {
  pub fn with_minus_token(mut self, minus_token: SyntaxToken) -> Self {
    self.minus_token = Some(minus_token);
    self
  }

  pub fn build(self) -> TogiLiteralPattern {
    TogiLiteralPattern::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_LITERAL_PATTERN,
      [
        self.minus_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Token(self.value_token)),
      ],
    ))
  }
}
pub fn togi_literal_type(value_token: SyntaxToken) -> TogiLiteralType {
  TogiLiteralType::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_LITERAL_TYPE,
    [Some(SyntaxElement::Token(value_token))],
  ))
}
pub fn togi_match_arm(
  pattern: AnyTogiPattern,
  fat_arrow_token: SyntaxToken,
  body: AnyTogiArmBody,
) -> TogiMatchArmBuilder {
  TogiMatchArmBuilder {
    pattern,
    fat_arrow_token,
    body,
    guard: None,
    comma_token: None,
  }
}
pub struct TogiMatchArmBuilder {
  pattern: AnyTogiPattern,
  fat_arrow_token: SyntaxToken,
  body: AnyTogiArmBody,
  guard: Option<TogiMatchGuard>,
  comma_token: Option<SyntaxToken>,
}
impl TogiMatchArmBuilder {
  pub fn with_guard(mut self, guard: TogiMatchGuard) -> Self {
    self.guard = Some(guard);
    self
  }

  pub fn with_comma_token(mut self, comma_token: SyntaxToken) -> Self {
    self.comma_token = Some(comma_token);
    self
  }

  pub fn build(self) -> TogiMatchArm {
    TogiMatchArm::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_MATCH_ARM, [
      Some(SyntaxElement::Node(self.pattern.into_syntax())),
      self
        .guard
        .map(|token| SyntaxElement::Node(token.into_syntax())),
      Some(SyntaxElement::Token(self.fat_arrow_token)),
      Some(SyntaxElement::Node(self.body.into_syntax())),
      self.comma_token.map(|token| SyntaxElement::Token(token)),
    ]))
  }
}
pub fn togi_match_expression(
  match_token: SyntaxToken,
  l_curly_token: SyntaxToken,
  arms: TogiMatchArmList,
  r_curly_token: SyntaxToken,
) -> TogiMatchExpressionBuilder {
  TogiMatchExpressionBuilder {
    match_token,
    l_curly_token,
    arms,
    r_curly_token,
    subject: None,
  }
}
pub struct TogiMatchExpressionBuilder {
  match_token: SyntaxToken,
  l_curly_token: SyntaxToken,
  arms: TogiMatchArmList,
  r_curly_token: SyntaxToken,
  subject: Option<AnyTogiExpression>,
}
impl TogiMatchExpressionBuilder {
  pub fn with_subject(mut self, subject: AnyTogiExpression) -> Self {
    self.subject = Some(subject);
    self
  }

  pub fn build(self) -> TogiMatchExpression {
    TogiMatchExpression::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_MATCH_EXPRESSION,
      [
        Some(SyntaxElement::Token(self.match_token)),
        self
          .subject
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.l_curly_token)),
        Some(SyntaxElement::Node(self.arms.into_syntax())),
        Some(SyntaxElement::Token(self.r_curly_token)),
      ],
    ))
  }
}
pub fn togi_match_guard(if_token: SyntaxToken, condition: AnyTogiExpression) -> TogiMatchGuard {
  TogiMatchGuard::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_MATCH_GUARD,
    [
      Some(SyntaxElement::Token(if_token)),
      Some(SyntaxElement::Node(condition.into_syntax())),
    ],
  ))
}
pub fn togi_member_expression(
  object: AnyTogiExpression,
  dot_token: SyntaxToken,
  member: TogiName,
) -> TogiMemberExpressionBuilder {
  TogiMemberExpressionBuilder {
    object,
    dot_token,
    member,
    type_arguments: None,
  }
}
pub struct TogiMemberExpressionBuilder {
  object: AnyTogiExpression,
  dot_token: SyntaxToken,
  member: TogiName,
  type_arguments: Option<TogiTurbofish>,
}
impl TogiMemberExpressionBuilder {
  pub fn with_type_arguments(mut self, type_arguments: TogiTurbofish) -> Self {
    self.type_arguments = Some(type_arguments);
    self
  }

  pub fn build(self) -> TogiMemberExpression {
    TogiMemberExpression::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_MEMBER_EXPRESSION,
      [
        Some(SyntaxElement::Node(self.object.into_syntax())),
        Some(SyntaxElement::Token(self.dot_token)),
        Some(SyntaxElement::Node(self.member.into_syntax())),
        self
          .type_arguments
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_method_receiver(
  ty: TogiMethodReceiverType,
  colon2_token: SyntaxToken,
) -> TogiMethodReceiver {
  TogiMethodReceiver::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_METHOD_RECEIVER,
    [
      Some(SyntaxElement::Node(ty.into_syntax())),
      Some(SyntaxElement::Token(colon2_token)),
    ],
  ))
}
pub fn togi_method_receiver_type(names: TogiTypeNameList) -> TogiMethodReceiverTypeBuilder {
  TogiMethodReceiverTypeBuilder {
    names,
    colon2_token: None,
    type_arguments: None,
  }
}
pub struct TogiMethodReceiverTypeBuilder {
  names: TogiTypeNameList,
  colon2_token: Option<SyntaxToken>,
  type_arguments: Option<TogiMethodReceiverTypeArguments>,
}
impl TogiMethodReceiverTypeBuilder {
  pub fn with_colon2_token(mut self, colon2_token: SyntaxToken) -> Self {
    self.colon2_token = Some(colon2_token);
    self
  }

  pub fn with_type_arguments(mut self, type_arguments: TogiMethodReceiverTypeArguments) -> Self {
    self.type_arguments = Some(type_arguments);
    self
  }

  pub fn build(self) -> TogiMethodReceiverType {
    TogiMethodReceiverType::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE,
      [
        Some(SyntaxElement::Node(self.names.into_syntax())),
        self.colon2_token.map(|token| SyntaxElement::Token(token)),
        self
          .type_arguments
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_method_receiver_type_arguments(
  l_angle_token: SyntaxToken,
  items: TogiMethodReceiverTypeArgumentList,
  r_angle_token: SyntaxToken,
) -> TogiMethodReceiverTypeArguments {
  TogiMethodReceiverTypeArguments::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS,
    [
      Some(SyntaxElement::Token(l_angle_token)),
      Some(SyntaxElement::Node(items.into_syntax())),
      Some(SyntaxElement::Token(r_angle_token)),
    ],
  ))
}
pub fn togi_module(items: TogiItemList, eof_token: SyntaxToken) -> TogiModuleBuilder {
  TogiModuleBuilder {
    items,
    eof_token,
    bom_token: None,
  }
}
pub struct TogiModuleBuilder {
  items: TogiItemList,
  eof_token: SyntaxToken,
  bom_token: Option<SyntaxToken>,
}
impl TogiModuleBuilder {
  pub fn with_bom_token(mut self, bom_token: SyntaxToken) -> Self {
    self.bom_token = Some(bom_token);
    self
  }

  pub fn build(self) -> TogiModule {
    TogiModule::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_MODULE, [
      self.bom_token.map(|token| SyntaxElement::Token(token)),
      Some(SyntaxElement::Node(self.items.into_syntax())),
      Some(SyntaxElement::Token(self.eof_token)),
    ]))
  }
}
pub fn togi_module_source_clause(
  source: TogiStringLiteralExpression,
) -> TogiModuleSourceClauseBuilder {
  TogiModuleSourceClauseBuilder {
    source,
    from_token: None,
  }
}
pub struct TogiModuleSourceClauseBuilder {
  source: TogiStringLiteralExpression,
  from_token: Option<SyntaxToken>,
}
impl TogiModuleSourceClauseBuilder {
  pub fn with_from_token(mut self, from_token: SyntaxToken) -> Self {
    self.from_token = Some(from_token);
    self
  }

  pub fn build(self) -> TogiModuleSourceClause {
    TogiModuleSourceClause::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_MODULE_SOURCE_CLAUSE,
      [
        self.from_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Node(self.source.into_syntax())),
      ],
    ))
  }
}
pub fn togi_name(value_token: SyntaxToken) -> TogiName {
  TogiName::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_NAME, [Some(
    SyntaxElement::Token(value_token),
  )]))
}
pub fn togi_named_argument(
  name: TogiName,
  colon_token: SyntaxToken,
  value: AnyTogiExpression,
) -> TogiNamedArgument {
  TogiNamedArgument::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_NAMED_ARGUMENT,
    [
      Some(SyntaxElement::Node(name.into_syntax())),
      Some(SyntaxElement::Token(colon_token)),
      Some(SyntaxElement::Node(value.into_syntax())),
    ],
  ))
}
pub fn togi_named_imports(
  l_curly_token: SyntaxToken,
  specifiers: TogiImportSpecifierList,
  r_curly_token: SyntaxToken,
) -> TogiNamedImports {
  TogiNamedImports::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_NAMED_IMPORTS,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Node(specifiers.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
    ],
  ))
}
pub fn togi_namespace_specifier(
  star_token: SyntaxToken,
  as_token: SyntaxToken,
  name: TogiName,
) -> TogiNamespaceSpecifier {
  TogiNamespaceSpecifier::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_NAMESPACE_SPECIFIER,
    [
      Some(SyntaxElement::Token(star_token)),
      Some(SyntaxElement::Token(as_token)),
      Some(SyntaxElement::Node(name.into_syntax())),
    ],
  ))
}
pub fn togi_new_expression(
  new_token: SyntaxToken,
  callee: AnyTogiExpression,
  arguments: TogiCallArguments,
) -> TogiNewExpression {
  TogiNewExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_NEW_EXPRESSION,
    [
      Some(SyntaxElement::Token(new_token)),
      Some(SyntaxElement::Node(callee.into_syntax())),
      Some(SyntaxElement::Node(arguments.into_syntax())),
    ],
  ))
}
pub fn togi_number_literal_expression(value_token: SyntaxToken) -> TogiNumberLiteralExpression {
  TogiNumberLiteralExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_NUMBER_LITERAL_EXPRESSION,
    [Some(SyntaxElement::Token(value_token))],
  ))
}
pub fn togi_operation_clause(
  name: TogiName,
  parameters: TogiParameters,
  fat_arrow_token: SyntaxToken,
  body: AnyTogiArmBody,
) -> TogiOperationClauseBuilder {
  TogiOperationClauseBuilder {
    name,
    parameters,
    fat_arrow_token,
    body,
    comma_token: None,
  }
}
pub struct TogiOperationClauseBuilder {
  name: TogiName,
  parameters: TogiParameters,
  fat_arrow_token: SyntaxToken,
  body: AnyTogiArmBody,
  comma_token: Option<SyntaxToken>,
}
impl TogiOperationClauseBuilder {
  pub fn with_comma_token(mut self, comma_token: SyntaxToken) -> Self {
    self.comma_token = Some(comma_token);
    self
  }

  pub fn build(self) -> TogiOperationClause {
    TogiOperationClause::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_OPERATION_CLAUSE,
      [
        Some(SyntaxElement::Node(self.name.into_syntax())),
        Some(SyntaxElement::Node(self.parameters.into_syntax())),
        Some(SyntaxElement::Token(self.fat_arrow_token)),
        Some(SyntaxElement::Node(self.body.into_syntax())),
        self.comma_token.map(|token| SyntaxElement::Token(token)),
      ],
    ))
  }
}
pub fn togi_or_pattern(
  left: AnyTogiPattern,
  pipe_token: SyntaxToken,
  right: AnyTogiPattern,
) -> TogiOrPattern {
  TogiOrPattern::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_OR_PATTERN, [
    Some(SyntaxElement::Node(left.into_syntax())),
    Some(SyntaxElement::Token(pipe_token)),
    Some(SyntaxElement::Node(right.into_syntax())),
  ]))
}
pub fn togi_parameter(pattern: AnyTogiPattern) -> TogiParameterBuilder {
  TogiParameterBuilder {
    pattern,
    type_annotation: None,
  }
}
pub struct TogiParameterBuilder {
  pattern: AnyTogiPattern,
  type_annotation: Option<TogiTypeAnnotation>,
}
impl TogiParameterBuilder {
  pub fn with_type_annotation(mut self, type_annotation: TogiTypeAnnotation) -> Self {
    self.type_annotation = Some(type_annotation);
    self
  }

  pub fn build(self) -> TogiParameter {
    TogiParameter::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_PARAMETER, [
      Some(SyntaxElement::Node(self.pattern.into_syntax())),
      self
        .type_annotation
        .map(|token| SyntaxElement::Node(token.into_syntax())),
    ]))
  }
}
pub fn togi_parameters(
  l_paren_token: SyntaxToken,
  items: TogiParameterList,
  r_paren_token: SyntaxToken,
) -> TogiParameters {
  TogiParameters::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_PARAMETERS, [
    Some(SyntaxElement::Token(l_paren_token)),
    Some(SyntaxElement::Node(items.into_syntax())),
    Some(SyntaxElement::Token(r_paren_token)),
  ]))
}
pub fn togi_parenthesized_expression(
  l_paren_token: SyntaxToken,
  expression: AnyTogiExpression,
  r_paren_token: SyntaxToken,
) -> TogiParenthesizedExpression {
  TogiParenthesizedExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PARENTHESIZED_EXPRESSION,
    [
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(expression.into_syntax())),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_parenthesized_type(
  l_paren_token: SyntaxToken,
  ty: AnyTogiType,
  r_paren_token: SyntaxToken,
) -> TogiParenthesizedType {
  TogiParenthesizedType::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PARENTHESIZED_TYPE,
    [
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(ty.into_syntax())),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_path_expression(segments: TogiPathSegmentList) -> TogiPathExpressionBuilder {
  TogiPathExpressionBuilder {
    segments,
    type_arguments: None,
  }
}
pub struct TogiPathExpressionBuilder {
  segments: TogiPathSegmentList,
  type_arguments: Option<TogiTurbofish>,
}
impl TogiPathExpressionBuilder {
  pub fn with_type_arguments(mut self, type_arguments: TogiTurbofish) -> Self {
    self.type_arguments = Some(type_arguments);
    self
  }

  pub fn build(self) -> TogiPathExpression {
    TogiPathExpression::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_PATH_EXPRESSION,
      [
        Some(SyntaxElement::Node(self.segments.into_syntax())),
        self
          .type_arguments
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_pipe_closure_expression(
  l_pipe_token: SyntaxToken,
  parameters: TogiPipeParameterList,
  r_pipe_token: SyntaxToken,
  body: AnyTogiArmBody,
) -> TogiPipeClosureExpression {
  TogiPipeClosureExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PIPE_CLOSURE_EXPRESSION,
    [
      Some(SyntaxElement::Token(l_pipe_token)),
      Some(SyntaxElement::Node(parameters.into_syntax())),
      Some(SyntaxElement::Token(r_pipe_token)),
      Some(SyntaxElement::Node(body.into_syntax())),
    ],
  ))
}
pub fn togi_pipe_expression(
  left: AnyTogiExpression,
  pipe_gt_token: SyntaxToken,
  right: AnyTogiExpression,
) -> TogiPipeExpression {
  TogiPipeExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PIPE_EXPRESSION,
    [
      Some(SyntaxElement::Node(left.into_syntax())),
      Some(SyntaxElement::Token(pipe_gt_token)),
      Some(SyntaxElement::Node(right.into_syntax())),
    ],
  ))
}
pub fn togi_pipe_parameter(name: TogiName) -> TogiPipeParameterBuilder {
  TogiPipeParameterBuilder {
    name,
    mut_token: None,
    type_annotation: None,
  }
}
pub struct TogiPipeParameterBuilder {
  name: TogiName,
  mut_token: Option<SyntaxToken>,
  type_annotation: Option<TogiTypeAnnotation>,
}
impl TogiPipeParameterBuilder {
  pub fn with_mut_token(mut self, mut_token: SyntaxToken) -> Self {
    self.mut_token = Some(mut_token);
    self
  }

  pub fn with_type_annotation(mut self, type_annotation: TogiTypeAnnotation) -> Self {
    self.type_annotation = Some(type_annotation);
    self
  }

  pub fn build(self) -> TogiPipeParameter {
    TogiPipeParameter::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_PIPE_PARAMETER,
      [
        self.mut_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .type_annotation
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_propagate_expression(
  argument: AnyTogiExpression,
  question_token: SyntaxToken,
) -> TogiPropagateExpression {
  TogiPropagateExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PROPAGATE_EXPRESSION,
    [
      Some(SyntaxElement::Node(argument.into_syntax())),
      Some(SyntaxElement::Token(question_token)),
    ],
  ))
}
pub fn togi_range_expression(
  start: AnyTogiExpression,
  operator_token: SyntaxToken,
  end: AnyTogiExpression,
) -> TogiRangeExpression {
  TogiRangeExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RANGE_EXPRESSION,
    [
      Some(SyntaxElement::Node(start.into_syntax())),
      Some(SyntaxElement::Token(operator_token)),
      Some(SyntaxElement::Node(end.into_syntax())),
    ],
  ))
}
pub fn togi_range_pattern(
  start: AnyTogiPattern,
  operator_token: SyntaxToken,
  end: AnyTogiPattern,
) -> TogiRangePattern {
  TogiRangePattern::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RANGE_PATTERN,
    [
      Some(SyntaxElement::Node(start.into_syntax())),
      Some(SyntaxElement::Token(operator_token)),
      Some(SyntaxElement::Node(end.into_syntax())),
    ],
  ))
}
pub fn togi_record_expression(
  l_curly_token: SyntaxToken,
  members: TogiRecordMemberList,
  r_curly_token: SyntaxToken,
) -> TogiRecordExpression {
  TogiRecordExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RECORD_EXPRESSION,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Node(members.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
    ],
  ))
}
pub fn togi_record_field(
  key: AnyTogiRecordKey,
  colon_token: SyntaxToken,
  value: AnyTogiExpression,
) -> TogiRecordField {
  TogiRecordField::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RECORD_FIELD,
    [
      Some(SyntaxElement::Node(key.into_syntax())),
      Some(SyntaxElement::Token(colon_token)),
      Some(SyntaxElement::Node(value.into_syntax())),
    ],
  ))
}
pub fn togi_record_pattern(
  l_curly_token: SyntaxToken,
  fields: TogiRecordPatternFieldList,
  r_curly_token: SyntaxToken,
) -> TogiRecordPattern {
  TogiRecordPattern::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RECORD_PATTERN,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Node(fields.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
    ],
  ))
}
pub fn togi_record_pattern_field(
  key: AnyTogiRecordKey,
  colon_token: SyntaxToken,
  pattern: AnyTogiPattern,
) -> TogiRecordPatternField {
  TogiRecordPatternField::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RECORD_PATTERN_FIELD,
    [
      Some(SyntaxElement::Node(key.into_syntax())),
      Some(SyntaxElement::Token(colon_token)),
      Some(SyntaxElement::Node(pattern.into_syntax())),
    ],
  ))
}
pub fn togi_record_type(
  l_curly_token: SyntaxToken,
  fields: TogiFieldList,
  r_curly_token: SyntaxToken,
) -> TogiRecordType {
  TogiRecordType::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RECORD_TYPE,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Node(fields.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
    ],
  ))
}
pub fn togi_reference_type(names: TogiTypeNameList) -> TogiReferenceTypeBuilder {
  TogiReferenceTypeBuilder {
    names,
    type_arguments: None,
  }
}
pub struct TogiReferenceTypeBuilder {
  names: TogiTypeNameList,
  type_arguments: Option<TogiTypeArguments>,
}
impl TogiReferenceTypeBuilder {
  pub fn with_type_arguments(mut self, type_arguments: TogiTypeArguments) -> Self {
    self.type_arguments = Some(type_arguments);
    self
  }

  pub fn build(self) -> TogiReferenceType {
    TogiReferenceType::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_REFERENCE_TYPE,
      [
        Some(SyntaxElement::Node(self.names.into_syntax())),
        self
          .type_arguments
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_refinement_type(
  ty: AnyTogiType,
  where_token: SyntaxToken,
  predicate: AnyTogiExpression,
) -> TogiRefinementType {
  TogiRefinementType::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_REFINEMENT_TYPE,
    [
      Some(SyntaxElement::Node(ty.into_syntax())),
      Some(SyntaxElement::Token(where_token)),
      Some(SyntaxElement::Node(predicate.into_syntax())),
    ],
  ))
}
pub fn togi_rest_pattern(dot2_token: SyntaxToken) -> TogiRestPattern {
  TogiRestPattern::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_REST_PATTERN,
    [Some(SyntaxElement::Token(dot2_token))],
  ))
}
pub fn togi_return_clause(
  return_token: SyntaxToken,
  parameters: TogiParameters,
  fat_arrow_token: SyntaxToken,
  body: AnyTogiArmBody,
) -> TogiReturnClauseBuilder {
  TogiReturnClauseBuilder {
    return_token,
    parameters,
    fat_arrow_token,
    body,
    comma_token: None,
  }
}
pub struct TogiReturnClauseBuilder {
  return_token: SyntaxToken,
  parameters: TogiParameters,
  fat_arrow_token: SyntaxToken,
  body: AnyTogiArmBody,
  comma_token: Option<SyntaxToken>,
}
impl TogiReturnClauseBuilder {
  pub fn with_comma_token(mut self, comma_token: SyntaxToken) -> Self {
    self.comma_token = Some(comma_token);
    self
  }

  pub fn build(self) -> TogiReturnClause {
    TogiReturnClause::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_RETURN_CLAUSE,
      [
        Some(SyntaxElement::Token(self.return_token)),
        Some(SyntaxElement::Node(self.parameters.into_syntax())),
        Some(SyntaxElement::Token(self.fat_arrow_token)),
        Some(SyntaxElement::Node(self.body.into_syntax())),
        self.comma_token.map(|token| SyntaxElement::Token(token)),
      ],
    ))
  }
}
pub fn togi_return_expression(return_token: SyntaxToken) -> TogiReturnExpressionBuilder {
  TogiReturnExpressionBuilder {
    return_token,
    value: None,
  }
}
pub struct TogiReturnExpressionBuilder {
  return_token: SyntaxToken,
  value: Option<AnyTogiExpression>,
}
impl TogiReturnExpressionBuilder {
  pub fn with_value(mut self, value: AnyTogiExpression) -> Self {
    self.value = Some(value);
    self
  }

  pub fn build(self) -> TogiReturnExpression {
    TogiReturnExpression::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_RETURN_EXPRESSION,
      [
        Some(SyntaxElement::Token(self.return_token)),
        self
          .value
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_return_statement(return_token: SyntaxToken) -> TogiReturnStatementBuilder {
  TogiReturnStatementBuilder {
    return_token,
    value: None,
  }
}
pub struct TogiReturnStatementBuilder {
  return_token: SyntaxToken,
  value: Option<AnyTogiExpression>,
}
impl TogiReturnStatementBuilder {
  pub fn with_value(mut self, value: AnyTogiExpression) -> Self {
    self.value = Some(value);
    self
  }

  pub fn build(self) -> TogiReturnStatement {
    TogiReturnStatement::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_RETURN_STATEMENT,
      [
        Some(SyntaxElement::Token(self.return_token)),
        self
          .value
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_return_type(thin_arrow_token: SyntaxToken, ty: AnyTogiType) -> TogiReturnType {
  TogiReturnType::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RETURN_TYPE,
    [
      Some(SyntaxElement::Token(thin_arrow_token)),
      Some(SyntaxElement::Node(ty.into_syntax())),
    ],
  ))
}
pub fn togi_self(self_token: SyntaxToken) -> TogiSelf {
  TogiSelf::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_SELF, [Some(
    SyntaxElement::Token(self_token),
  )]))
}
pub fn togi_shorthand_record_field(name: TogiName) -> TogiShorthandRecordField {
  TogiShorthandRecordField::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_SHORTHAND_RECORD_FIELD,
    [Some(SyntaxElement::Node(name.into_syntax()))],
  ))
}
pub fn togi_spread_expression(
  dot3_token: SyntaxToken,
  argument: AnyTogiExpression,
) -> TogiSpreadExpression {
  TogiSpreadExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_SPREAD_EXPRESSION,
    [
      Some(SyntaxElement::Token(dot3_token)),
      Some(SyntaxElement::Node(argument.into_syntax())),
    ],
  ))
}
pub fn togi_string_literal_expression(value_token: SyntaxToken) -> TogiStringLiteralExpression {
  TogiStringLiteralExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_STRING_LITERAL_EXPRESSION,
    [Some(SyntaxElement::Token(value_token))],
  ))
}
pub fn togi_struct_declaration(
  struct_token: SyntaxToken,
  name: TogiName,
) -> TogiStructDeclarationBuilder {
  TogiStructDeclarationBuilder {
    struct_token,
    name,
    attributes: None,
    export_token: None,
    type_parameters: None,
    fields: None,
  }
}
pub struct TogiStructDeclarationBuilder {
  struct_token: SyntaxToken,
  name: TogiName,
  attributes: Option<TogiAttributes>,
  export_token: Option<SyntaxToken>,
  type_parameters: Option<TogiTypeParameters>,
  fields: Option<TogiStructFields>,
}
impl TogiStructDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_export_token(mut self, export_token: SyntaxToken) -> Self {
    self.export_token = Some(export_token);
    self
  }

  pub fn with_type_parameters(mut self, type_parameters: TogiTypeParameters) -> Self {
    self.type_parameters = Some(type_parameters);
    self
  }

  pub fn with_fields(mut self, fields: TogiStructFields) -> Self {
    self.fields = Some(fields);
    self
  }

  pub fn build(self) -> TogiStructDeclaration {
    TogiStructDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_STRUCT_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self.export_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Token(self.struct_token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .type_parameters
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self
          .fields
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_struct_fields(
  l_curly_token: SyntaxToken,
  l_paren_token: SyntaxToken,
  fields: TogiFieldList,
  r_curly_token: SyntaxToken,
  r_paren_token: SyntaxToken,
) -> TogiStructFields {
  TogiStructFields::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_STRUCT_FIELDS,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(fields.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_tagged_template_expression(
  tag: AnyTogiExpression,
  template: TogiTemplateExpression,
) -> TogiTaggedTemplateExpression {
  TogiTaggedTemplateExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TAGGED_TEMPLATE_EXPRESSION,
    [
      Some(SyntaxElement::Node(tag.into_syntax())),
      Some(SyntaxElement::Node(template.into_syntax())),
    ],
  ))
}
pub fn togi_template_element(
  expression: AnyTogiExpression,
  chunk_token: SyntaxToken,
) -> TogiTemplateElement {
  TogiTemplateElement::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TEMPLATE_ELEMENT,
    [
      Some(SyntaxElement::Node(expression.into_syntax())),
      Some(SyntaxElement::Token(chunk_token)),
    ],
  ))
}
pub fn togi_template_expression(
  head_token: SyntaxToken,
  elements: TogiTemplateElementList,
) -> TogiTemplateExpression {
  TogiTemplateExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TEMPLATE_EXPRESSION,
    [
      Some(SyntaxElement::Token(head_token)),
      Some(SyntaxElement::Node(elements.into_syntax())),
    ],
  ))
}
pub fn togi_try_expression(
  argument: AnyTogiExpression,
  dot_token: SyntaxToken,
  try_token: SyntaxToken,
) -> TogiTryExpression {
  TogiTryExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TRY_EXPRESSION,
    [
      Some(SyntaxElement::Node(argument.into_syntax())),
      Some(SyntaxElement::Token(dot_token)),
      Some(SyntaxElement::Token(try_token)),
    ],
  ))
}
pub fn togi_tuple_expression(
  l_paren_token: SyntaxToken,
  elements: TogiTupleElementList,
  r_paren_token: SyntaxToken,
) -> TogiTupleExpression {
  TogiTupleExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TUPLE_EXPRESSION,
    [
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(elements.into_syntax())),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_tuple_pattern(
  l_paren_token: SyntaxToken,
  elements: TogiPatternList,
  r_paren_token: SyntaxToken,
) -> TogiTuplePattern {
  TogiTuplePattern::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TUPLE_PATTERN,
    [
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(elements.into_syntax())),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_tuple_type(
  l_paren_token: SyntaxToken,
  elements: TogiTupleTypeElementList,
  r_paren_token: SyntaxToken,
) -> TogiTupleType {
  TogiTupleType::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_TUPLE_TYPE, [
    Some(SyntaxElement::Token(l_paren_token)),
    Some(SyntaxElement::Node(elements.into_syntax())),
    Some(SyntaxElement::Token(r_paren_token)),
  ]))
}
pub fn togi_turbofish(colon2_token: SyntaxToken, arguments: TogiTypeArguments) -> TogiTurbofish {
  TogiTurbofish::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_TURBOFISH, [
    Some(SyntaxElement::Token(colon2_token)),
    Some(SyntaxElement::Node(arguments.into_syntax())),
  ]))
}
pub fn togi_type_alias_declaration(
  type_token: SyntaxToken,
  name: TogiName,
  eq_token: SyntaxToken,
  ty: AnyTogiType,
) -> TogiTypeAliasDeclarationBuilder {
  TogiTypeAliasDeclarationBuilder {
    type_token,
    name,
    eq_token,
    ty,
    attributes: None,
    export_token: None,
    type_parameters: None,
  }
}
pub struct TogiTypeAliasDeclarationBuilder {
  type_token: SyntaxToken,
  name: TogiName,
  eq_token: SyntaxToken,
  ty: AnyTogiType,
  attributes: Option<TogiAttributes>,
  export_token: Option<SyntaxToken>,
  type_parameters: Option<TogiTypeParameters>,
}
impl TogiTypeAliasDeclarationBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn with_export_token(mut self, export_token: SyntaxToken) -> Self {
    self.export_token = Some(export_token);
    self
  }

  pub fn with_type_parameters(mut self, type_parameters: TogiTypeParameters) -> Self {
    self.type_parameters = Some(type_parameters);
    self
  }

  pub fn build(self) -> TogiTypeAliasDeclaration {
    TogiTypeAliasDeclaration::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        self.export_token.map(|token| SyntaxElement::Token(token)),
        Some(SyntaxElement::Token(self.type_token)),
        Some(SyntaxElement::Node(self.name.into_syntax())),
        self
          .type_parameters
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.eq_token)),
        Some(SyntaxElement::Node(self.ty.into_syntax())),
      ],
    ))
  }
}
pub fn togi_type_annotation(colon_token: SyntaxToken, ty: AnyTogiType) -> TogiTypeAnnotation {
  TogiTypeAnnotation::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TYPE_ANNOTATION,
    [
      Some(SyntaxElement::Token(colon_token)),
      Some(SyntaxElement::Node(ty.into_syntax())),
    ],
  ))
}
pub fn togi_type_arguments(
  l_angle_token: SyntaxToken,
  items: TogiTypeArgumentList,
  r_angle_token: SyntaxToken,
) -> TogiTypeArguments {
  TogiTypeArguments::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TYPE_ARGUMENTS,
    [
      Some(SyntaxElement::Token(l_angle_token)),
      Some(SyntaxElement::Node(items.into_syntax())),
      Some(SyntaxElement::Token(r_angle_token)),
    ],
  ))
}
pub fn togi_type_bounds(colon_token: SyntaxToken, bounds: TogiTypeBoundList) -> TogiTypeBounds {
  TogiTypeBounds::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TYPE_BOUNDS,
    [
      Some(SyntaxElement::Token(colon_token)),
      Some(SyntaxElement::Node(bounds.into_syntax())),
    ],
  ))
}
pub fn togi_type_parameters(
  l_angle_token: SyntaxToken,
  parameters: TogiGenericParameterList,
  r_angle_token: SyntaxToken,
) -> TogiTypeParameters {
  TogiTypeParameters::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TYPE_PARAMETERS,
    [
      Some(SyntaxElement::Token(l_angle_token)),
      Some(SyntaxElement::Node(parameters.into_syntax())),
      Some(SyntaxElement::Token(r_angle_token)),
    ],
  ))
}
pub fn togi_unary_expression(
  operator_token: SyntaxToken,
  argument: AnyTogiExpression,
) -> TogiUnaryExpression {
  TogiUnaryExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_UNARY_EXPRESSION,
    [
      Some(SyntaxElement::Token(operator_token)),
      Some(SyntaxElement::Node(argument.into_syntax())),
    ],
  ))
}
pub fn togi_union_type(types: TogiUnionTypeList) -> TogiUnionType {
  TogiUnionType::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_UNION_TYPE, [
    Some(SyntaxElement::Node(types.into_syntax())),
  ]))
}
pub fn togi_unsafe_expression(
  unsafe_token: SyntaxToken,
  body: TogiBlockExpression,
) -> TogiUnsafeExpression {
  TogiUnsafeExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_UNSAFE_EXPRESSION,
    [
      Some(SyntaxElement::Token(unsafe_token)),
      Some(SyntaxElement::Node(body.into_syntax())),
    ],
  ))
}
pub fn togi_variant_fields(
  l_curly_token: SyntaxToken,
  l_paren_token: SyntaxToken,
  fields: TogiFieldList,
  r_curly_token: SyntaxToken,
  r_paren_token: SyntaxToken,
) -> TogiVariantFields {
  TogiVariantFields::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_VARIANT_FIELDS,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(fields.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_variant_pattern(segments: TogiPathSegmentList) -> TogiVariantPatternBuilder {
  TogiVariantPatternBuilder {
    segments,
    arguments: None,
  }
}
pub struct TogiVariantPatternBuilder {
  segments: TogiPathSegmentList,
  arguments: Option<TogiVariantPatternArguments>,
}
impl TogiVariantPatternBuilder {
  pub fn with_arguments(mut self, arguments: TogiVariantPatternArguments) -> Self {
    self.arguments = Some(arguments);
    self
  }

  pub fn build(self) -> TogiVariantPattern {
    TogiVariantPattern::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_VARIANT_PATTERN,
      [
        Some(SyntaxElement::Node(self.segments.into_syntax())),
        self
          .arguments
          .map(|token| SyntaxElement::Node(token.into_syntax())),
      ],
    ))
  }
}
pub fn togi_variant_pattern_arguments(
  l_curly_token: SyntaxToken,
  l_paren_token: SyntaxToken,
  fields: TogiVariantPatternFieldList,
  r_curly_token: SyntaxToken,
  r_paren_token: SyntaxToken,
) -> TogiVariantPatternArguments {
  TogiVariantPatternArguments::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_VARIANT_PATTERN_ARGUMENTS,
    [
      Some(SyntaxElement::Token(l_curly_token)),
      Some(SyntaxElement::Token(l_paren_token)),
      Some(SyntaxElement::Node(fields.into_syntax())),
      Some(SyntaxElement::Token(r_curly_token)),
      Some(SyntaxElement::Token(r_paren_token)),
    ],
  ))
}
pub fn togi_variant_pattern_field(
  name: TogiName,
  colon_token: SyntaxToken,
  pattern: AnyTogiPattern,
) -> TogiVariantPatternField {
  TogiVariantPatternField::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_VARIANT_PATTERN_FIELD,
    [
      Some(SyntaxElement::Node(name.into_syntax())),
      Some(SyntaxElement::Token(colon_token)),
      Some(SyntaxElement::Node(pattern.into_syntax())),
    ],
  ))
}
pub fn togi_while_statement(
  while_token: SyntaxToken,
  condition: AnyTogiIfCondition,
  body: TogiBlockExpression,
) -> TogiWhileStatementBuilder {
  TogiWhileStatementBuilder {
    while_token,
    condition,
    body,
    attributes: None,
  }
}
pub struct TogiWhileStatementBuilder {
  while_token: SyntaxToken,
  condition: AnyTogiIfCondition,
  body: TogiBlockExpression,
  attributes: Option<TogiAttributes>,
}
impl TogiWhileStatementBuilder {
  pub fn with_attributes(mut self, attributes: TogiAttributes) -> Self {
    self.attributes = Some(attributes);
    self
  }

  pub fn build(self) -> TogiWhileStatement {
    TogiWhileStatement::unwrap_cast(SyntaxNode::new_detached(
      TogiSyntaxKind::TOGI_WHILE_STATEMENT,
      [
        self
          .attributes
          .map(|token| SyntaxElement::Node(token.into_syntax())),
        Some(SyntaxElement::Token(self.while_token)),
        Some(SyntaxElement::Node(self.condition.into_syntax())),
        Some(SyntaxElement::Node(self.body.into_syntax())),
      ],
    ))
  }
}
pub fn togi_wildcard_pattern(value_token: SyntaxToken) -> TogiWildcardPattern {
  TogiWildcardPattern::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_WILDCARD_PATTERN,
    [Some(SyntaxElement::Token(value_token))],
  ))
}
pub fn togi_argument_list<I, S>(items: I, separators: S) -> TogiArgumentList
where
  I: IntoIterator<Item = AnyTogiArgument>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiArgumentList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ARGUMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_array_element_list<I, S>(items: I, separators: S) -> TogiArrayElementList
where
  I: IntoIterator<Item = AnyTogiExpression>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiArrayElementList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ARRAY_ELEMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_array_pattern_element_list<I, S>(items: I, separators: S) -> TogiArrayPatternElementList
where
  I: IntoIterator<Item = AnyTogiArrayPatternElement>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiArrayPatternElementList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ARRAY_PATTERN_ELEMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_attribute_argument_list<I, S>(items: I, separators: S) -> TogiAttributeArgumentList
where
  I: IntoIterator<Item = AnyTogiAttributeArgument>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiAttributeArgumentList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ATTRIBUTE_ARGUMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_attribute_list<I>(items: I) -> TogiAttributeList
where
  I: IntoIterator<Item = TogiAttribute>,
  I::IntoIter: ExactSizeIterator,
{
  TogiAttributeList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ATTRIBUTE_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_effect_operation_list<I>(items: I) -> TogiEffectOperationList
where
  I: IntoIterator<Item = AnyTogiEffectOperation>,
  I::IntoIter: ExactSizeIterator,
{
  TogiEffectOperationList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_EFFECT_OPERATION_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_export_specifier_list<I, S>(items: I, separators: S) -> TogiExportSpecifierList
where
  I: IntoIterator<Item = TogiExportSpecifier>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiExportSpecifierList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_EXPORT_SPECIFIER_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_field_list<I, S>(items: I, separators: S) -> TogiFieldList
where
  I: IntoIterator<Item = TogiField>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiFieldList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_FIELD_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_function_type_parameter_list<I, S>(
  items: I,
  separators: S,
) -> TogiFunctionTypeParameterList
where
  I: IntoIterator<Item = AnyTogiType>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiFunctionTypeParameterList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_FUNCTION_TYPE_PARAMETER_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_generic_parameter_list<I, S>(items: I, separators: S) -> TogiGenericParameterList
where
  I: IntoIterator<Item = TogiGenericParameter>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiGenericParameterList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_GENERIC_PARAMETER_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_handler_clause_list<I>(items: I) -> TogiHandlerClauseList
where
  I: IntoIterator<Item = AnyTogiHandlerClause>,
  I::IntoIter: ExactSizeIterator,
{
  TogiHandlerClauseList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_HANDLER_CLAUSE_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_import_specifier_list<I, S>(items: I, separators: S) -> TogiImportSpecifierList
where
  I: IntoIterator<Item = TogiImportSpecifier>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiImportSpecifierList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_IMPORT_SPECIFIER_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_item_list<I>(items: I) -> TogiItemList
where
  I: IntoIterator<Item = AnyTogiItem>,
  I::IntoIter: ExactSizeIterator,
{
  TogiItemList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_ITEM_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_jsx_attribute_list<I>(items: I) -> TogiJsxAttributeList
where
  I: IntoIterator<Item = AnyTogiJsxAttribute>,
  I::IntoIter: ExactSizeIterator,
{
  TogiJsxAttributeList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_jsx_child_list<I>(items: I) -> TogiJsxChildList
where
  I: IntoIterator<Item = AnyTogiJsxChild>,
  I::IntoIter: ExactSizeIterator,
{
  TogiJsxChildList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_JSX_CHILD_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_match_arm_list<I>(items: I) -> TogiMatchArmList
where
  I: IntoIterator<Item = AnyTogiMatchArm>,
  I::IntoIter: ExactSizeIterator,
{
  TogiMatchArmList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_MATCH_ARM_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_method_receiver_type_argument_list<I, S>(
  items: I,
  separators: S,
) -> TogiMethodReceiverTypeArgumentList
where
  I: IntoIterator<Item = AnyTogiMethodReceiverTypeArgument>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiMethodReceiverTypeArgumentList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE_ARGUMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_parameter_list<I, S>(items: I, separators: S) -> TogiParameterList
where
  I: IntoIterator<Item = TogiParameter>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiParameterList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PARAMETER_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_path_segment_list<I, S>(items: I, separators: S) -> TogiPathSegmentList
where
  I: IntoIterator<Item = AnyTogiPathSegment>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiPathSegmentList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PATH_SEGMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_pattern_list<I, S>(items: I, separators: S) -> TogiPatternList
where
  I: IntoIterator<Item = AnyTogiPattern>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiPatternList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PATTERN_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_pipe_parameter_list<I, S>(items: I, separators: S) -> TogiPipeParameterList
where
  I: IntoIterator<Item = TogiPipeParameter>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiPipeParameterList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_PIPE_PARAMETER_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_record_member_list<I, S>(items: I, separators: S) -> TogiRecordMemberList
where
  I: IntoIterator<Item = AnyTogiRecordMember>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiRecordMemberList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RECORD_MEMBER_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_record_pattern_field_list<I, S>(items: I, separators: S) -> TogiRecordPatternFieldList
where
  I: IntoIterator<Item = AnyTogiRecordPatternField>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiRecordPatternFieldList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_RECORD_PATTERN_FIELD_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_statement_list<I>(items: I) -> TogiStatementList
where
  I: IntoIterator<Item = AnyTogiStatement>,
  I::IntoIter: ExactSizeIterator,
{
  TogiStatementList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_STATEMENT_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_template_element_list<I>(items: I) -> TogiTemplateElementList
where
  I: IntoIterator<Item = TogiTemplateElement>,
  I::IntoIter: ExactSizeIterator,
{
  TogiTemplateElementList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TEMPLATE_ELEMENT_LIST,
    items
      .into_iter()
      .map(|item| Some(item.into_syntax().into())),
  ))
}
pub fn togi_tuple_element_list<I, S>(items: I, separators: S) -> TogiTupleElementList
where
  I: IntoIterator<Item = AnyTogiExpression>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiTupleElementList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TUPLE_ELEMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_tuple_type_element_list<I, S>(items: I, separators: S) -> TogiTupleTypeElementList
where
  I: IntoIterator<Item = AnyTogiType>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiTupleTypeElementList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TUPLE_TYPE_ELEMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_type_argument_list<I, S>(items: I, separators: S) -> TogiTypeArgumentList
where
  I: IntoIterator<Item = AnyTogiType>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiTypeArgumentList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TYPE_ARGUMENT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_type_bound_list<I, S>(items: I, separators: S) -> TogiTypeBoundList
where
  I: IntoIterator<Item = TogiName>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiTypeBoundList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TYPE_BOUND_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_type_name_list<I, S>(items: I, separators: S) -> TogiTypeNameList
where
  I: IntoIterator<Item = TogiName>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiTypeNameList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_TYPE_NAME_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_union_type_list<I, S>(items: I, separators: S) -> TogiUnionTypeList
where
  I: IntoIterator<Item = AnyTogiType>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiUnionTypeList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_UNION_TYPE_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_variant_list<I, S>(items: I, separators: S) -> TogiVariantList
where
  I: IntoIterator<Item = TogiEnumVariant>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiVariantList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_VARIANT_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_variant_pattern_field_list<I, S>(items: I, separators: S) -> TogiVariantPatternFieldList
where
  I: IntoIterator<Item = AnyTogiVariantPatternField>,
  I::IntoIter: ExactSizeIterator,
  S: IntoIterator<Item = TogiSyntaxToken>,
  S::IntoIter: ExactSizeIterator,
{
  let mut items = items.into_iter();
  let mut separators = separators.into_iter();
  let length = items.len() + separators.len();
  TogiVariantPatternFieldList::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_VARIANT_PATTERN_FIELD_LIST,
    (0 .. length).map(|index| {
      if index % 2 == 0 {
        Some(items.next()?.into_syntax().into())
      } else {
        Some(separators.next()?.into())
      }
    }),
  ))
}
pub fn togi_bogus<I>(slots: I) -> TogiBogus
where
  I: IntoIterator<Item = Option<SyntaxElement>>,
  I::IntoIter: ExactSizeIterator,
{
  TogiBogus::unwrap_cast(SyntaxNode::new_detached(TogiSyntaxKind::TOGI_BOGUS, slots))
}
pub fn togi_bogus_expression<I>(slots: I) -> TogiBogusExpression
where
  I: IntoIterator<Item = Option<SyntaxElement>>,
  I::IntoIter: ExactSizeIterator,
{
  TogiBogusExpression::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BOGUS_EXPRESSION,
    slots,
  ))
}
pub fn togi_bogus_item<I>(slots: I) -> TogiBogusItem
where
  I: IntoIterator<Item = Option<SyntaxElement>>,
  I::IntoIter: ExactSizeIterator,
{
  TogiBogusItem::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BOGUS_ITEM,
    slots,
  ))
}
pub fn togi_bogus_match_arm<I>(slots: I) -> TogiBogusMatchArm
where
  I: IntoIterator<Item = Option<SyntaxElement>>,
  I::IntoIter: ExactSizeIterator,
{
  TogiBogusMatchArm::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BOGUS_MATCH_ARM,
    slots,
  ))
}
pub fn togi_bogus_pattern<I>(slots: I) -> TogiBogusPattern
where
  I: IntoIterator<Item = Option<SyntaxElement>>,
  I::IntoIter: ExactSizeIterator,
{
  TogiBogusPattern::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BOGUS_PATTERN,
    slots,
  ))
}
pub fn togi_bogus_statement<I>(slots: I) -> TogiBogusStatement
where
  I: IntoIterator<Item = Option<SyntaxElement>>,
  I::IntoIter: ExactSizeIterator,
{
  TogiBogusStatement::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BOGUS_STATEMENT,
    slots,
  ))
}
pub fn togi_bogus_type<I>(slots: I) -> TogiBogusType
where
  I: IntoIterator<Item = Option<SyntaxElement>>,
  I::IntoIter: ExactSizeIterator,
{
  TogiBogusType::unwrap_cast(SyntaxNode::new_detached(
    TogiSyntaxKind::TOGI_BOGUS_TYPE,
    slots,
  ))
}
