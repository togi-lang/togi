use std::iter::once;

use biome_rowan::AstNode;

use crate::{TogiSyntaxToken as SyntaxToken, generated::nodes::*};
impl TogiArrayExpression {
  pub fn with_l_brack_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_elements(self, element: TogiArrayElementList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_brack_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiArrayPattern {
  pub fn with_l_brack_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_elements(self, element: TogiArrayPatternElementList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_brack_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiArrayRestPattern {
  pub fn with_dot2_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_pattern(self, element: Option<AnyTogiPattern>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiAssignmentStatement {
  pub fn with_target(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_operator_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_value(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiAttribute {
  pub fn with_hash_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_l_brack_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_arguments(self, element: Option<TogiAttributeArguments>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_r_brack_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }
}
impl TogiAttributeArguments {
  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_items(self, element: TogiAttributeArgumentList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiAttributeAssignment {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_colon_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_value(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiAttributes {
  pub fn with_items(self, element: TogiAttributeList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiAwaitExpression {
  pub fn with_argument(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_dot_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_await_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiBinaryExpression {
  pub fn with_left(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_operator_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_right(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiBlockExpression {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_statements(self, element: TogiStatementList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiBooleanLiteralExpression {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiBreakExpression {
  pub fn with_break_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiBreakStatement {
  pub fn with_break_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiCallArguments {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_items(self, element: TogiArgumentList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }
}
impl TogiCallExpression {
  pub fn with_callee(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_arguments(self, element: TogiCallArguments) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiCastExpression {
  pub fn with_argument(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_as_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_ty(self, element: AnyTogiType) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiClosureExpression {
  pub fn with_parameters(self, element: AnyTogiClosureParameters) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_fat_arrow_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_body(self, element: AnyTogiArmBody) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiComposeExpression {
  pub fn with_left(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_rangle2_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_right(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiContinueExpression {
  pub fn with_continue_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiContinueStatement {
  pub fn with_continue_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiEffect {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_arguments(self, element: Option<TogiTypeArguments>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiEffectAliasDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_effect_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_parameters(self, element: Option<TogiTypeParameters>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_eq_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(5usize ..= 5usize, once(Some(element.into()))),
    )
  }

  pub fn with_effects(self, element: AnyTogiEffectTerm) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(6usize ..= 6usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiEffectCtlOperation {
  pub fn with_ctl_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_parameters(self, element: TogiParameters) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_return_type(self, element: Option<TogiReturnType>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_effects(self, element: Option<TogiEffectRow>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiEffectDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_effect_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_parameters(self, element: Option<TogiTypeParameters>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(5usize ..= 5usize, once(Some(element.into()))),
    )
  }

  pub fn with_operations(self, element: TogiEffectOperationList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(6usize ..= 6usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(7usize ..= 7usize, once(Some(element.into()))),
    )
  }
}
impl TogiEffectFnOperation {
  pub fn with_fn_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_parameters(self, element: TogiParameters) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_return_type(self, element: Option<TogiReturnType>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_effects(self, element: Option<TogiEffectRow>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiEffectRow {
  pub fn with_with_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_effects(self, element: AnyTogiEffectTerm) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiEffectSum {
  pub fn with_left(self, element: AnyTogiEffectTerm) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_plus_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_right(self, element: AnyTogiEffectTerm) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiElseClause {
  pub fn with_else_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_body(self, element: AnyTogiElseBody) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiEnumDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_enum_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_parameters(self, element: Option<TogiTypeParameters>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(5usize ..= 5usize, once(Some(element.into()))),
    )
  }

  pub fn with_variants(self, element: TogiVariantList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(6usize ..= 6usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(7usize ..= 7usize, once(Some(element.into()))),
    )
  }
}
impl TogiEnumVariant {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_fields(self, element: Option<TogiVariantFields>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiExportAllDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_star_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_as_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_name(self, element: Option<TogiName>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_source_clause(self, element: Option<TogiModuleSourceClause>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      5usize ..= 5usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiExportDefaultDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_default_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_expression(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiExportNamedDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_specifiers(self, element: TogiExportSpecifierList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }

  pub fn with_source_clause(self, element: Option<TogiModuleSourceClause>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      5usize ..= 5usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiExportSpecifier {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_as_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_alias(self, element: Option<TogiName>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiExpressionBody {
  pub fn with_eq_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_expression(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiExpressionCondition {
  pub fn with_expression(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiExpressionStatement {
  pub fn with_expression(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiField {
  pub fn with_name(self, element: Option<TogiName>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_colon_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_ty(self, element: AnyTogiType) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiFnClosureExpression {
  pub fn with_fn_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_parameters(self, element: TogiParameters) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_return_type(self, element: Option<TogiReturnType>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_effects(self, element: Option<TogiEffectRow>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_body(self, element: AnyTogiFunctionBody) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiFnDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_fn_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_receiver(self, element: Option<TogiMethodReceiver>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_parameters(self, element: Option<TogiTypeParameters>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      5usize ..= 5usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_parameters(self, element: TogiParameters) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(6usize ..= 6usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_return_type(self, element: Option<TogiReturnType>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      7usize ..= 7usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_effects(self, element: Option<TogiEffectRow>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      8usize ..= 8usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_body(self, element: AnyTogiFunctionBody) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(9usize ..= 9usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiForStatement {
  pub fn with_for_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_pattern(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_in_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_iterable(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_body(self, element: TogiBlockExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiFunctionType {
  pub fn with_fn_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_parameters(self, element: TogiFunctionTypeParameters) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_return_type(self, element: Option<TogiReturnType>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_effects(self, element: Option<TogiEffectRow>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiFunctionTypeParameters {
  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_items(self, element: TogiFunctionTypeParameterList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiGenericParameter {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_bounds(self, element: Option<TogiTypeBounds>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiHandleExpression {
  pub fn with_handle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_expression(self, element: AnyTogiHandleSubject) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_clauses(self, element: TogiHandlerClauseList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }
}
impl TogiIdentifierPattern {
  pub fn with_mut_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiIfExpression {
  pub fn with_if_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_condition(self, element: AnyTogiIfCondition) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_then_branch(self, element: TogiBlockExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_else_branch(self, element: Option<TogiElseClause>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiImportDeclaration {
  pub fn with_import_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_default_specifier(self, element: Option<TogiImportDefaultSpecifier>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_comma_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_specifiers(self, element: Option<AnyTogiImportSpecifiers>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_source_clause(self, element: Option<TogiModuleSourceClause>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiImportDefaultSpecifier {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiImportMetaExpression {
  pub fn with_import_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_dot_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_meta(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiImportSpecifier {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_as_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_alias(self, element: Option<TogiName>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiIndexExpression {
  pub fn with_object(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_l_brack_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_index(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_brack_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxAttribute {
  pub fn with_name(self, element: AnyTogiJsxTagName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_initializer(self, element: Option<TogiJsxAttributeInitializerClause>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiJsxAttributeInitializerClause {
  pub fn with_eq_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_value(self, element: AnyTogiJsxAttributeValue) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiJsxClosingElement {
  pub fn with_l_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_slash_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: Option<AnyTogiJsxTagName>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_r_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxClosingFragment {
  pub fn with_l_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_slash_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_r_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxElementExpression {
  pub fn with_opening_tag(self, element: TogiJsxOpeningElement) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_children(self, element: TogiJsxChildList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_closing_tag(self, element: TogiJsxClosingElement) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiJsxExpressionAttributeValue {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_expression(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxExpressionChild {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_expression(self, element: Option<AnyTogiExpression>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxFragmentExpression {
  pub fn with_opening_tag(self, element: TogiJsxOpeningFragment) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_children(self, element: TogiJsxChildList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_closing_tag(self, element: TogiJsxClosingFragment) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiJsxMemberName {
  pub fn with_object(self, element: AnyTogiJsxTagName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_dot_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_member(self, element: TogiJsxName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiJsxName {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxNamespaceName {
  pub fn with_namespace(self, element: TogiJsxName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_colon_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiJsxName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiJsxOpeningElement {
  pub fn with_l_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: AnyTogiJsxTagName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_attributes(self, element: TogiJsxAttributeList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxOpeningFragment {
  pub fn with_l_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_r_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxSelfClosingElementExpression {
  pub fn with_l_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: AnyTogiJsxTagName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_attributes(self, element: TogiJsxAttributeList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_slash_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }

  pub fn with_r_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxSpreadAttribute {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_dot3_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_argument(self, element: Option<AnyTogiExpression>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxString {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiJsxText {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiLetCondition {
  pub fn with_let_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_pattern(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_eq_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_expression(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiLetElseClause {
  pub fn with_else_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_body(self, element: TogiBlockExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiLetStatement {
  pub fn with_let_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_pattern(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_annotation(self, element: Option<TogiTypeAnnotation>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_eq_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }

  pub fn with_initializer(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_else_clause(self, element: Option<TogiLetElseClause>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      5usize ..= 5usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiLiteralPattern {
  pub fn with_minus_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }
}
impl TogiLiteralType {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiMatchArm {
  pub fn with_pattern(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_guard(self, element: Option<TogiMatchGuard>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_fat_arrow_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_body(self, element: AnyTogiArmBody) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_comma_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into())),
    ))
  }
}
impl TogiMatchExpression {
  pub fn with_match_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_subject(self, element: Option<AnyTogiExpression>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_arms(self, element: TogiMatchArmList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }
}
impl TogiMatchGuard {
  pub fn with_if_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_condition(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiMemberExpression {
  pub fn with_object(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_dot_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_member(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_arguments(self, element: Option<TogiTurbofish>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      3usize ..= 3usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiMethodReceiver {
  pub fn with_ty(self, element: TogiMethodReceiverType) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_colon2_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }
}
impl TogiMethodReceiverType {
  pub fn with_names(self, element: TogiTypeNameList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_colon2_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_type_arguments(self, element: Option<TogiMethodReceiverTypeArguments>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiMethodReceiverTypeArguments {
  pub fn with_l_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_items(self, element: TogiMethodReceiverTypeArgumentList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiModule {
  pub fn with_bom_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_items(self, element: TogiItemList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_eof_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiModuleSourceClause {
  pub fn with_from_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_source(self, element: TogiStringLiteralExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiName {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiNamedArgument {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_colon_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_value(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiNamedImports {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_specifiers(self, element: TogiImportSpecifierList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiNamespaceSpecifier {
  pub fn with_star_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_as_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiNewExpression {
  pub fn with_new_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_callee(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_arguments(self, element: TogiCallArguments) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiNumberLiteralExpression {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiOperationClause {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_parameters(self, element: TogiParameters) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_fat_arrow_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_body(self, element: AnyTogiArmBody) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_comma_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into())),
    ))
  }
}
impl TogiOrPattern {
  pub fn with_left(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_pipe_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_right(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiParameter {
  pub fn with_pattern(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_annotation(self, element: Option<TogiTypeAnnotation>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiParameters {
  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_items(self, element: TogiParameterList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiParenthesizedExpression {
  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_expression(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiParenthesizedType {
  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_ty(self, element: AnyTogiType) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiPathExpression {
  pub fn with_segments(self, element: TogiPathSegmentList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_arguments(self, element: Option<TogiTurbofish>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiPipeClosureExpression {
  pub fn with_l_pipe_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_parameters(self, element: TogiPipeParameterList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_pipe_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_body(self, element: AnyTogiArmBody) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiPipeExpression {
  pub fn with_left(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_pipe_gt_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_right(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiPipeParameter {
  pub fn with_mut_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_annotation(self, element: Option<TogiTypeAnnotation>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      2usize ..= 2usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiPropagateExpression {
  pub fn with_argument(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_question_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }
}
impl TogiRangeExpression {
  pub fn with_start(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_operator_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_end(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiRangePattern {
  pub fn with_start(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_operator_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_end(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiRecordExpression {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_members(self, element: TogiRecordMemberList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiRecordField {
  pub fn with_key(self, element: AnyTogiRecordKey) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_colon_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_value(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiRecordPattern {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_fields(self, element: TogiRecordPatternFieldList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiRecordPatternField {
  pub fn with_key(self, element: AnyTogiRecordKey) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_colon_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_pattern(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiRecordType {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_fields(self, element: TogiFieldList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiReferenceType {
  pub fn with_names(self, element: TogiTypeNameList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_arguments(self, element: Option<TogiTypeArguments>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiRefinementType {
  pub fn with_ty(self, element: AnyTogiType) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_where_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_predicate(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiRestPattern {
  pub fn with_dot2_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiReturnClause {
  pub fn with_return_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_parameters(self, element: TogiParameters) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_fat_arrow_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_body(self, element: AnyTogiArmBody) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_comma_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into())),
    ))
  }
}
impl TogiReturnExpression {
  pub fn with_return_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_value(self, element: Option<AnyTogiExpression>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiReturnStatement {
  pub fn with_return_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_value(self, element: Option<AnyTogiExpression>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiReturnType {
  pub fn with_thin_arrow_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_ty(self, element: AnyTogiType) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiSelf {
  pub fn with_self_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiShorthandRecordField {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiSpreadExpression {
  pub fn with_dot3_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_argument(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiStringLiteralExpression {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
impl TogiStructDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_struct_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_parameters(self, element: Option<TogiTypeParameters>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_fields(self, element: Option<TogiStructFields>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      5usize ..= 5usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiStructFields {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_fields(self, element: TogiFieldList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }
}
impl TogiTaggedTemplateExpression {
  pub fn with_tag(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_template(self, element: TogiTemplateExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiTemplateElement {
  pub fn with_expression(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_chunk_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }
}
impl TogiTemplateExpression {
  pub fn with_head_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_elements(self, element: TogiTemplateElementList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiTryExpression {
  pub fn with_argument(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_dot_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_try_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiTupleExpression {
  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_elements(self, element: TogiTupleElementList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiTuplePattern {
  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_elements(self, element: TogiPatternList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiTupleType {
  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_elements(self, element: TogiTupleTypeElementList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiTurbofish {
  pub fn with_colon2_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_arguments(self, element: TogiTypeArguments) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiTypeAliasDeclaration {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_export_token(self, element: Option<SyntaxToken>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into())),
    ))
  }

  pub fn with_type_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }

  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_type_parameters(self, element: Option<TogiTypeParameters>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      4usize ..= 4usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_eq_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(5usize ..= 5usize, once(Some(element.into()))),
    )
  }

  pub fn with_ty(self, element: AnyTogiType) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(6usize ..= 6usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiTypeAnnotation {
  pub fn with_colon_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_ty(self, element: AnyTogiType) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiTypeArguments {
  pub fn with_l_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_items(self, element: TogiTypeArgumentList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiTypeBounds {
  pub fn with_colon_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_bounds(self, element: TogiTypeBoundList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiTypeParameters {
  pub fn with_l_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_parameters(self, element: TogiGenericParameterList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_angle_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into()))),
    )
  }
}
impl TogiUnaryExpression {
  pub fn with_operator_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_argument(self, element: AnyTogiExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiUnionType {
  pub fn with_types(self, element: TogiUnionTypeList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiUnsafeExpression {
  pub fn with_unsafe_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_body(self, element: TogiBlockExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiVariantFields {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_fields(self, element: TogiFieldList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }
}
impl TogiVariantPattern {
  pub fn with_segments(self, element: TogiPathSegmentList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_arguments(self, element: Option<TogiVariantPatternArguments>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      1usize ..= 1usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }
}
impl TogiVariantPatternArguments {
  pub fn with_l_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }

  pub fn with_l_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_fields(self, element: TogiVariantPatternFieldList) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_r_curly_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into()))),
    )
  }

  pub fn with_r_paren_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(4usize ..= 4usize, once(Some(element.into()))),
    )
  }
}
impl TogiVariantPatternField {
  pub fn with_name(self, element: TogiName) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_colon_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_pattern(self, element: AnyTogiPattern) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiWhileStatement {
  pub fn with_attributes(self, element: Option<TogiAttributes>) -> Self {
    Self::unwrap_cast(self.syntax.splice_slots(
      0usize ..= 0usize,
      once(element.map(|element| element.into_syntax().into())),
    ))
  }

  pub fn with_while_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(1usize ..= 1usize, once(Some(element.into()))),
    )
  }

  pub fn with_condition(self, element: AnyTogiIfCondition) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(2usize ..= 2usize, once(Some(element.into_syntax().into()))),
    )
  }

  pub fn with_body(self, element: TogiBlockExpression) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(3usize ..= 3usize, once(Some(element.into_syntax().into()))),
    )
  }
}
impl TogiWildcardPattern {
  pub fn with_value_token(self, element: SyntaxToken) -> Self {
    Self::unwrap_cast(
      self
        .syntax
        .splice_slots(0usize ..= 0usize, once(Some(element.into()))),
    )
  }
}
