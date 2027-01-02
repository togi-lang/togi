use biome_rowan::{
  AstNode,
  ParsedChildren,
  RawNodeSlots,
  RawSyntaxNode,
  SyntaxFactory,
  SyntaxKind,
};

use crate::{TogiSyntaxKind, TogiSyntaxKind::*, *};
#[derive(Debug)]
pub struct TogiSyntaxFactory;
impl SyntaxFactory for TogiSyntaxFactory {
  type Kind = TogiSyntaxKind;

  #[expect(unused_mut)]
  fn make_syntax(
    kind: Self::Kind,
    children: ParsedChildren<Self::Kind>,
  ) -> RawSyntaxNode<Self::Kind> {
    match kind {
      TOGI_BOGUS
      | TOGI_BOGUS_EXPRESSION
      | TOGI_BOGUS_ITEM
      | TOGI_BOGUS_MATCH_ARM
      | TOGI_BOGUS_PATTERN
      | TOGI_BOGUS_STATEMENT
      | TOGI_BOGUS_TYPE => RawSyntaxNode::new(kind, children.into_iter().map(Some)),
      TOGI_ARRAY_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['['] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiArrayElementList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![']'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_ARRAY_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_ARRAY_EXPRESSION, children)
      },
      TOGI_ARRAY_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['['] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiArrayPatternElementList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![']'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_ARRAY_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_ARRAY_PATTERN, children)
      },
      TOGI_ARRAY_REST_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![..] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_ARRAY_REST_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_ARRAY_REST_PATTERN, children)
      },
      TOGI_ASSIGNMENT_STATEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if matches!(
            element.kind(),
            T ! [=] | T ! [+=] | T ! [-=] | T ! [*=] | T ! [/=] | T ! [%=]
          ) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_ASSIGNMENT_STATEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_ASSIGNMENT_STATEMENT, children)
      },
      TOGI_ATTRIBUTE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [#] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['['] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiAttributeArguments::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![']'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_ATTRIBUTE.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_ATTRIBUTE, children)
      },
      TOGI_ATTRIBUTE_ARGUMENTS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiAttributeArgumentList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_ATTRIBUTE_ARGUMENTS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_ATTRIBUTE_ARGUMENTS, children)
      },
      TOGI_ATTRIBUTE_ASSIGNMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_ATTRIBUTE_ASSIGNMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_ATTRIBUTE_ASSIGNMENT, children)
      },
      TOGI_ATTRIBUTES => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributeList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_ATTRIBUTES.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_ATTRIBUTES, children)
      },
      TOGI_AWAIT_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [.] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![await] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_AWAIT_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_AWAIT_EXPRESSION, children)
      },
      TOGI_BINARY_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if matches!(
            element.kind(),
            T ! [*]
              | T ! [**]
              | T ! [/]
              | T ! [%]
              | T ! [+]
              | T ! [-]
              | T ! [<]
              | T ! [>]
              | T ! [<=]
              | T ! [>=]
              | T ! [==]
              | T ! [!=]
              | T ! [&&]
              | T ! [||]
          ) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_BINARY_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_BINARY_EXPRESSION, children)
      },
      TOGI_BLOCK_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiStatementList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_BLOCK_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_BLOCK_EXPRESSION, children)
      },
      TOGI_BOOLEAN_LITERAL_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if matches!(element.kind(), T![true] | T![false]) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_BOOLEAN_LITERAL_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_BOOLEAN_LITERAL_EXPRESSION, children)
      },
      TOGI_BREAK_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![break] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_BREAK_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_BREAK_EXPRESSION, children)
      },
      TOGI_BREAK_STATEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![break] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_BREAK_STATEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_BREAK_STATEMENT, children)
      },
      TOGI_CALL_ARGUMENTS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiArgumentList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_CALL_ARGUMENTS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_CALL_ARGUMENTS, children)
      },
      TOGI_CALL_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiCallArguments::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_CALL_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_CALL_EXPRESSION, children)
      },
      TOGI_CAST_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![as] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_CAST_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_CAST_EXPRESSION, children)
      },
      TOGI_CLOSURE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiClosureParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiArmBody::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_CLOSURE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_CLOSURE_EXPRESSION, children)
      },
      TOGI_COMPOSE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_COMPOSE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_COMPOSE_EXPRESSION, children)
      },
      TOGI_CONTINUE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![continue] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_CONTINUE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_CONTINUE_EXPRESSION, children)
      },
      TOGI_CONTINUE_STATEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![continue] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_CONTINUE_STATEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_CONTINUE_STATEMENT, children)
      },
      TOGI_EFFECT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeArguments::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_EFFECT.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_EFFECT, children)
      },
      TOGI_EFFECT_ALIAS_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<7usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![effect] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiEffectTerm::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EFFECT_ALIAS_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EFFECT_ALIAS_DECLARATION, children)
      },
      TOGI_EFFECT_CTL_OPERATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![ctl] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiReturnType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiEffectRow::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EFFECT_CTL_OPERATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EFFECT_CTL_OPERATION, children)
      },
      TOGI_EFFECT_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<8usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![effect] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiEffectOperationList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EFFECT_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EFFECT_DECLARATION, children)
      },
      TOGI_EFFECT_FN_OPERATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![fn] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiReturnType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiEffectRow::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EFFECT_FN_OPERATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EFFECT_FN_OPERATION, children)
      },
      TOGI_EFFECT_ROW => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![with] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiEffectTerm::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_EFFECT_ROW.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_EFFECT_ROW, children)
      },
      TOGI_EFFECT_SUM => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiEffectTerm::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [+] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiEffectTerm::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_EFFECT_SUM.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_EFFECT_SUM, children)
      },
      TOGI_ELSE_CLAUSE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![else] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiElseBody::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_ELSE_CLAUSE.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_ELSE_CLAUSE, children)
      },
      TOGI_ENUM_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<8usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![enum] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiVariantList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_ENUM_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_ENUM_DECLARATION, children)
      },
      TOGI_ENUM_VARIANT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiVariantFields::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_ENUM_VARIANT.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_ENUM_VARIANT, children)
      },
      TOGI_EXPORT_ALL_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<6usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [*] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![as] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiModuleSourceClause::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EXPORT_ALL_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EXPORT_ALL_DECLARATION, children)
      },
      TOGI_EXPORT_DEFAULT_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![default] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EXPORT_DEFAULT_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EXPORT_DEFAULT_DECLARATION, children)
      },
      TOGI_EXPORT_NAMED_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<6usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiExportSpecifierList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiModuleSourceClause::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EXPORT_NAMED_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EXPORT_NAMED_DECLARATION, children)
      },
      TOGI_EXPORT_SPECIFIER => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![as] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EXPORT_SPECIFIER.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EXPORT_SPECIFIER, children)
      },
      TOGI_EXPRESSION_BODY => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EXPRESSION_BODY.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EXPRESSION_BODY, children)
      },
      TOGI_EXPRESSION_CONDITION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EXPRESSION_CONDITION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EXPRESSION_CONDITION, children)
      },
      TOGI_EXPRESSION_STATEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_EXPRESSION_STATEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_EXPRESSION_STATEMENT, children)
      },
      TOGI_FIELD => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_FIELD.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_FIELD, children)
      },
      TOGI_FN_CLOSURE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![fn] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiReturnType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiEffectRow::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiFunctionBody::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_FN_CLOSURE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_FN_CLOSURE_EXPRESSION, children)
      },
      TOGI_FN_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<10usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![fn] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiMethodReceiver::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiReturnType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiEffectRow::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiFunctionBody::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_FN_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_FN_DECLARATION, children)
      },
      TOGI_FOR_STATEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![for] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![in] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiBlockExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_FOR_STATEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_FOR_STATEMENT, children)
      },
      TOGI_FUNCTION_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![fn] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiFunctionTypeParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiReturnType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiEffectRow::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_FUNCTION_TYPE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_FUNCTION_TYPE, children)
      },
      TOGI_FUNCTION_TYPE_PARAMETERS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiFunctionTypeParameterList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_FUNCTION_TYPE_PARAMETERS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_FUNCTION_TYPE_PARAMETERS, children)
      },
      TOGI_GENERIC_PARAMETER => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeBounds::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_GENERIC_PARAMETER.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_GENERIC_PARAMETER, children)
      },
      TOGI_HANDLE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![handle] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiHandleSubject::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiHandlerClauseList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_HANDLE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_HANDLE_EXPRESSION, children)
      },
      TOGI_IDENTIFIER_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![mut] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_IDENTIFIER_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_IDENTIFIER_PATTERN, children)
      },
      TOGI_IF_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![if] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiIfCondition::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiBlockExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiElseClause::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_IF_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_IF_EXPRESSION, children)
      },
      TOGI_IMPORT_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![import] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiImportDefaultSpecifier::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [,] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiImportSpecifiers::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiModuleSourceClause::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_IMPORT_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_IMPORT_DECLARATION, children)
      },
      TOGI_IMPORT_DEFAULT_SPECIFIER => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_IMPORT_DEFAULT_SPECIFIER.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_IMPORT_DEFAULT_SPECIFIER, children)
      },
      TOGI_IMPORT_META_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![import] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [.] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_IMPORT_META_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_IMPORT_META_EXPRESSION, children)
      },
      TOGI_IMPORT_SPECIFIER => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![as] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_IMPORT_SPECIFIER.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_IMPORT_SPECIFIER, children)
      },
      TOGI_INDEX_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['['] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![']'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_INDEX_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_INDEX_EXPRESSION, children)
      },
      TOGI_JSX_ATTRIBUTE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiJsxTagName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxAttributeInitializerClause::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_ATTRIBUTE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_ATTRIBUTE, children)
      },
      TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiJsxAttributeValue::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE, children)
      },
      TOGI_JSX_CLOSING_ELEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [<] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [/] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiJsxTagName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_CLOSING_ELEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_CLOSING_ELEMENT, children)
      },
      TOGI_JSX_CLOSING_FRAGMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [<] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [/] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_CLOSING_FRAGMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_CLOSING_FRAGMENT, children)
      },
      TOGI_JSX_ELEMENT_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiJsxOpeningElement::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxChildList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxClosingElement::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_ELEMENT_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_ELEMENT_EXPRESSION, children)
      },
      TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE, children)
      },
      TOGI_JSX_EXPRESSION_CHILD => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_EXPRESSION_CHILD.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_EXPRESSION_CHILD, children)
      },
      TOGI_JSX_FRAGMENT_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiJsxOpeningFragment::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxChildList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxClosingFragment::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_FRAGMENT_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_FRAGMENT_EXPRESSION, children)
      },
      TOGI_JSX_MEMBER_NAME => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiJsxTagName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [.] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_MEMBER_NAME.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_MEMBER_NAME, children)
      },
      TOGI_JSX_NAME => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == JSX_IDENT {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_JSX_NAME.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_JSX_NAME, children)
      },
      TOGI_JSX_NAMESPACE_NAME => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiJsxName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_NAMESPACE_NAME.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_NAMESPACE_NAME, children)
      },
      TOGI_JSX_OPENING_ELEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [<] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiJsxTagName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxAttributeList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_OPENING_ELEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_OPENING_ELEMENT, children)
      },
      TOGI_JSX_OPENING_FRAGMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [<] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_OPENING_FRAGMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_OPENING_FRAGMENT, children)
      },
      TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [<] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiJsxTagName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiJsxAttributeList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [/] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION, children)
      },
      TOGI_JSX_SPREAD_ATTRIBUTE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [...] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_JSX_SPREAD_ATTRIBUTE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_JSX_SPREAD_ATTRIBUTE, children)
      },
      TOGI_JSX_STRING => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == JSX_STRING_LITERAL {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_JSX_STRING.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_JSX_STRING, children)
      },
      TOGI_JSX_TEXT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == JSX_TEXT_LITERAL {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_JSX_TEXT.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_JSX_TEXT, children)
      },
      TOGI_LET_CONDITION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![let] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_LET_CONDITION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_LET_CONDITION, children)
      },
      TOGI_LET_ELSE_CLAUSE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![else] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiBlockExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_LET_ELSE_CLAUSE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_LET_ELSE_CLAUSE, children)
      },
      TOGI_LET_STATEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<6usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![let] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeAnnotation::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiLetElseClause::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_LET_STATEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_LET_STATEMENT, children)
      },
      TOGI_LITERAL_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [-] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if matches!(
            element.kind(),
            TOGI_NUMBER_LITERAL | TOGI_STRING_LITERAL | T![true] | T![false]
          ) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_LITERAL_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_LITERAL_PATTERN, children)
      },
      TOGI_LITERAL_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if matches!(
            element.kind(),
            TOGI_STRING_LITERAL | TOGI_NUMBER_LITERAL | T![true] | T![false]
          ) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_LITERAL_TYPE.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_LITERAL_TYPE, children)
      },
      TOGI_MATCH_ARM => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiMatchGuard::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiArmBody::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [,] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_MATCH_ARM.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_MATCH_ARM, children)
      },
      TOGI_MATCH_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![match] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiMatchArmList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_MATCH_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_MATCH_EXPRESSION, children)
      },
      TOGI_MATCH_GUARD => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![if] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_MATCH_GUARD.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_MATCH_GUARD, children)
      },
      TOGI_MEMBER_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [.] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTurbofish::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_MEMBER_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_MEMBER_EXPRESSION, children)
      },
      TOGI_METHOD_RECEIVER => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiMethodReceiverType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [::] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_METHOD_RECEIVER.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_METHOD_RECEIVER, children)
      },
      TOGI_METHOD_RECEIVER_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiTypeNameList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [::] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiMethodReceiverTypeArguments::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_METHOD_RECEIVER_TYPE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_METHOD_RECEIVER_TYPE, children)
      },
      TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [<] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiMethodReceiverTypeArgumentList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS, children)
      },
      TOGI_MODULE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![UNICODE_BOM] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiItemList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![EOF] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_MODULE.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_MODULE, children)
      },
      TOGI_MODULE_SOURCE_CLAUSE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![from] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiStringLiteralExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_MODULE_SOURCE_CLAUSE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_MODULE_SOURCE_CLAUSE, children)
      },
      TOGI_NAME => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == IDENT {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_NAME.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_NAME, children)
      },
      TOGI_NAMED_ARGUMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_NAMED_ARGUMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_NAMED_ARGUMENT, children)
      },
      TOGI_NAMED_IMPORTS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiImportSpecifierList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_NAMED_IMPORTS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_NAMED_IMPORTS, children)
      },
      TOGI_NAMESPACE_SPECIFIER => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [*] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![as] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_NAMESPACE_SPECIFIER.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_NAMESPACE_SPECIFIER, children)
      },
      TOGI_NEW_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![new] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiCallArguments::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_NEW_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_NEW_EXPRESSION, children)
      },
      TOGI_NUMBER_LITERAL_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == TOGI_NUMBER_LITERAL {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_NUMBER_LITERAL_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_NUMBER_LITERAL_EXPRESSION, children)
      },
      TOGI_OPERATION_CLAUSE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiArmBody::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [,] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_OPERATION_CLAUSE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_OPERATION_CLAUSE, children)
      },
      TOGI_OR_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [|] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_OR_PATTERN.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_OR_PATTERN, children)
      },
      TOGI_PARAMETER => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeAnnotation::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_PARAMETER.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_PARAMETER, children)
      },
      TOGI_PARAMETERS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiParameterList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_PARAMETERS.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_PARAMETERS, children)
      },
      TOGI_PARENTHESIZED_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_PARENTHESIZED_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_PARENTHESIZED_EXPRESSION, children)
      },
      TOGI_PARENTHESIZED_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_PARENTHESIZED_TYPE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_PARENTHESIZED_TYPE, children)
      },
      TOGI_PATH_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiPathSegmentList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTurbofish::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_PATH_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_PATH_EXPRESSION, children)
      },
      TOGI_PIPE_CLOSURE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [|] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiPipeParameterList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [|] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiArmBody::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_PIPE_CLOSURE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_PIPE_CLOSURE_EXPRESSION, children)
      },
      TOGI_PIPE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [|>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_PIPE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_PIPE_EXPRESSION, children)
      },
      TOGI_PIPE_PARAMETER => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![mut] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeAnnotation::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_PIPE_PARAMETER.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_PIPE_PARAMETER, children)
      },
      TOGI_PROPAGATE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [?] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_PROPAGATE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_PROPAGATE_EXPRESSION, children)
      },
      TOGI_RANGE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if matches!(element.kind(), T![..] | T ! [..=]) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_RANGE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_RANGE_EXPRESSION, children)
      },
      TOGI_RANGE_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if matches!(element.kind(), T![..] | T ! [..=]) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_RANGE_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_RANGE_PATTERN, children)
      },
      TOGI_RECORD_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiRecordMemberList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_RECORD_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_RECORD_EXPRESSION, children)
      },
      TOGI_RECORD_FIELD => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiRecordKey::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_RECORD_FIELD.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_RECORD_FIELD, children)
      },
      TOGI_RECORD_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiRecordPatternFieldList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_RECORD_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_RECORD_PATTERN, children)
      },
      TOGI_RECORD_PATTERN_FIELD => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiRecordKey::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_RECORD_PATTERN_FIELD.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_RECORD_PATTERN_FIELD, children)
      },
      TOGI_RECORD_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiFieldList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_RECORD_TYPE.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_RECORD_TYPE, children)
      },
      TOGI_REFERENCE_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiTypeNameList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeArguments::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_REFERENCE_TYPE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_REFERENCE_TYPE, children)
      },
      TOGI_REFINEMENT_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![where] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_REFINEMENT_TYPE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_REFINEMENT_TYPE, children)
      },
      TOGI_REST_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![..] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_REST_PATTERN.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_REST_PATTERN, children)
      },
      TOGI_RETURN_CLAUSE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![return] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiArmBody::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [,] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_RETURN_CLAUSE.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_RETURN_CLAUSE, children)
      },
      TOGI_RETURN_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![return] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_RETURN_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_RETURN_EXPRESSION, children)
      },
      TOGI_RETURN_STATEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![return] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_RETURN_STATEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_RETURN_STATEMENT, children)
      },
      TOGI_RETURN_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [->] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_RETURN_TYPE.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_RETURN_TYPE, children)
      },
      TOGI_SELF => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![self] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_SELF.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_SELF, children)
      },
      TOGI_SHORTHAND_RECORD_FIELD => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_SHORTHAND_RECORD_FIELD.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_SHORTHAND_RECORD_FIELD, children)
      },
      TOGI_SPREAD_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [...] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_SPREAD_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_SPREAD_EXPRESSION, children)
      },
      TOGI_STRING_LITERAL_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == TOGI_STRING_LITERAL {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_STRING_LITERAL_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_STRING_LITERAL_EXPRESSION, children)
      },
      TOGI_STRUCT_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<6usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![struct] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiStructFields::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_STRUCT_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_STRUCT_DECLARATION, children)
      },
      TOGI_STRUCT_FIELDS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiFieldList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_STRUCT_FIELDS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_STRUCT_FIELDS, children)
      },
      TOGI_TAGGED_TEMPLATE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTemplateExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TAGGED_TEMPLATE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TAGGED_TEMPLATE_EXPRESSION, children)
      },
      TOGI_TEMPLATE_ELEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if matches!(element.kind(), TOGI_STRING_MIDDLE | TOGI_STRING_TAIL) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TEMPLATE_ELEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TEMPLATE_ELEMENT, children)
      },
      TOGI_TEMPLATE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if matches!(element.kind(), TOGI_STRING_HEAD | TOGI_STRING_LITERAL) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTemplateElementList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TEMPLATE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TEMPLATE_EXPRESSION, children)
      },
      TOGI_TRY_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [.] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![try] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TRY_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TRY_EXPRESSION, children)
      },
      TOGI_TUPLE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTupleElementList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TUPLE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TUPLE_EXPRESSION, children)
      },
      TOGI_TUPLE_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiPatternList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TUPLE_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TUPLE_PATTERN, children)
      },
      TOGI_TUPLE_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTupleTypeElementList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_TUPLE_TYPE.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_TUPLE_TYPE, children)
      },
      TOGI_TURBOFISH => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [::] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeArguments::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_TURBOFISH.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_TURBOFISH, children)
      },
      TOGI_TYPE_ALIAS_DECLARATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<7usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![export] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![type] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeParameters::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [=] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TYPE_ALIAS_DECLARATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TYPE_ALIAS_DECLARATION, children)
      },
      TOGI_TYPE_ANNOTATION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiType::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TYPE_ANNOTATION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TYPE_ANNOTATION, children)
      },
      TOGI_TYPE_ARGUMENTS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [<] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeArgumentList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TYPE_ARGUMENTS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TYPE_ARGUMENTS, children)
      },
      TOGI_TYPE_BOUNDS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiTypeBoundList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_TYPE_BOUNDS.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_TYPE_BOUNDS, children)
      },
      TOGI_TYPE_PARAMETERS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T ! [<] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiGenericParameterList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [>] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_TYPE_PARAMETERS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_TYPE_PARAMETERS, children)
      },
      TOGI_UNARY_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if matches!(element.kind(), T ! [-] | T ! [+] | T![!]) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_UNARY_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_UNARY_EXPRESSION, children)
      },
      TOGI_UNION_TYPE => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiUnionTypeList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(TOGI_UNION_TYPE.to_bogus(), children.into_iter().map(Some));
        }
        slots.into_node(TOGI_UNION_TYPE, children)
      },
      TOGI_UNSAFE_EXPRESSION => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T![unsafe] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiBlockExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_UNSAFE_EXPRESSION.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_UNSAFE_EXPRESSION, children)
      },
      TOGI_VARIANT_FIELDS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiFieldList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_VARIANT_FIELDS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_VARIANT_FIELDS, children)
      },
      TOGI_VARIANT_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<2usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiPathSegmentList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiVariantPatternArguments::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_VARIANT_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_VARIANT_PATTERN, children)
      },
      TOGI_VARIANT_PATTERN_ARGUMENTS => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<5usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == T!['{'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['('] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiVariantPatternFieldList::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T!['}'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![')'] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_VARIANT_PATTERN_ARGUMENTS.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_VARIANT_PATTERN_ARGUMENTS, children)
      },
      TOGI_VARIANT_PATTERN_FIELD => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<3usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiName::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T ! [:] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiPattern::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_VARIANT_PATTERN_FIELD.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_VARIANT_PATTERN_FIELD, children)
      },
      TOGI_WHILE_STATEMENT => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<4usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if TogiAttributes::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if element.kind() == T![while] {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if AnyTogiIfCondition::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if let Some(element) = &current_element {
          if TogiBlockExpression::can_cast(element.kind()) {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_WHILE_STATEMENT.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_WHILE_STATEMENT, children)
      },
      TOGI_WILDCARD_PATTERN => {
        let mut elements = (&children).into_iter();
        let mut slots: RawNodeSlots<1usize> = RawNodeSlots::default();
        let mut current_element = elements.next();
        if let Some(element) = &current_element {
          if element.kind() == IDENT {
            slots.mark_present();
            current_element = elements.next();
          }
        }
        slots.next_slot();
        if current_element.is_some() {
          return RawSyntaxNode::new(
            TOGI_WILDCARD_PATTERN.to_bogus(),
            children.into_iter().map(Some),
          );
        }
        slots.into_node(TOGI_WILDCARD_PATTERN, children)
      },
      TOGI_ARGUMENT_LIST =>
        Self::make_separated_list_syntax(kind, children, AnyTogiArgument::can_cast, T ! [,], true),
      TOGI_ARRAY_ELEMENT_LIST =>
        Self::make_separated_list_syntax(kind, children, AnyTogiExpression::can_cast, T ! [,], true),
      TOGI_ARRAY_PATTERN_ELEMENT_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        AnyTogiArrayPatternElement::can_cast,
        T ! [,],
        true,
      ),
      TOGI_ATTRIBUTE_ARGUMENT_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        AnyTogiAttributeArgument::can_cast,
        T ! [,],
        true,
      ),
      TOGI_ATTRIBUTE_LIST => Self::make_node_list_syntax(kind, children, TogiAttribute::can_cast),
      TOGI_EFFECT_OPERATION_LIST =>
        Self::make_node_list_syntax(kind, children, AnyTogiEffectOperation::can_cast),
      TOGI_EXPORT_SPECIFIER_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        TogiExportSpecifier::can_cast,
        T ! [,],
        true,
      ),
      TOGI_FIELD_LIST =>
        Self::make_separated_list_syntax(kind, children, TogiField::can_cast, T ! [,], true),
      TOGI_FUNCTION_TYPE_PARAMETER_LIST =>
        Self::make_separated_list_syntax(kind, children, AnyTogiType::can_cast, T ! [,], true),
      TOGI_GENERIC_PARAMETER_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        TogiGenericParameter::can_cast,
        T ! [,],
        true,
      ),
      TOGI_HANDLER_CLAUSE_LIST =>
        Self::make_node_list_syntax(kind, children, AnyTogiHandlerClause::can_cast),
      TOGI_IMPORT_SPECIFIER_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        TogiImportSpecifier::can_cast,
        T ! [,],
        true,
      ),
      TOGI_ITEM_LIST => Self::make_node_list_syntax(kind, children, AnyTogiItem::can_cast),
      TOGI_JSX_ATTRIBUTE_LIST =>
        Self::make_node_list_syntax(kind, children, AnyTogiJsxAttribute::can_cast),
      TOGI_JSX_CHILD_LIST => Self::make_node_list_syntax(kind, children, AnyTogiJsxChild::can_cast),
      TOGI_MATCH_ARM_LIST => Self::make_node_list_syntax(kind, children, AnyTogiMatchArm::can_cast),
      TOGI_METHOD_RECEIVER_TYPE_ARGUMENT_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        AnyTogiMethodReceiverTypeArgument::can_cast,
        T ! [,],
        true,
      ),
      TOGI_PARAMETER_LIST =>
        Self::make_separated_list_syntax(kind, children, TogiParameter::can_cast, T ! [,], true),
      TOGI_PATH_SEGMENT_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        AnyTogiPathSegment::can_cast,
        T ! [::],
        false,
      ),
      TOGI_PATTERN_LIST =>
        Self::make_separated_list_syntax(kind, children, AnyTogiPattern::can_cast, T ! [,], true),
      TOGI_PIPE_PARAMETER_LIST =>
        Self::make_separated_list_syntax(kind, children, TogiPipeParameter::can_cast, T ! [,], true),
      TOGI_RECORD_MEMBER_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        AnyTogiRecordMember::can_cast,
        T ! [,],
        true,
      ),
      TOGI_RECORD_PATTERN_FIELD_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        AnyTogiRecordPatternField::can_cast,
        T ! [,],
        true,
      ),
      TOGI_STATEMENT_LIST =>
        Self::make_node_list_syntax(kind, children, AnyTogiStatement::can_cast),
      TOGI_TEMPLATE_ELEMENT_LIST =>
        Self::make_node_list_syntax(kind, children, TogiTemplateElement::can_cast),
      TOGI_TUPLE_ELEMENT_LIST =>
        Self::make_separated_list_syntax(kind, children, AnyTogiExpression::can_cast, T ! [,], true),
      TOGI_TUPLE_TYPE_ELEMENT_LIST =>
        Self::make_separated_list_syntax(kind, children, AnyTogiType::can_cast, T ! [,], true),
      TOGI_TYPE_ARGUMENT_LIST =>
        Self::make_separated_list_syntax(kind, children, AnyTogiType::can_cast, T ! [,], true),
      TOGI_TYPE_BOUND_LIST =>
        Self::make_separated_list_syntax(kind, children, TogiName::can_cast, T ! [+], false),
      TOGI_TYPE_NAME_LIST =>
        Self::make_separated_list_syntax(kind, children, TogiName::can_cast, T ! [.], false),
      TOGI_UNION_TYPE_LIST =>
        Self::make_separated_list_syntax(kind, children, AnyTogiType::can_cast, T ! [|], false),
      TOGI_VARIANT_LIST =>
        Self::make_separated_list_syntax(kind, children, TogiEnumVariant::can_cast, T ! [,], true),
      TOGI_VARIANT_PATTERN_FIELD_LIST => Self::make_separated_list_syntax(
        kind,
        children,
        AnyTogiVariantPatternField::can_cast,
        T ! [,],
        true,
      ),
      _ => unreachable!("Is {:?} a token?", kind),
    }
  }
}
