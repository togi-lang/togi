#![allow(clippy::enum_variant_names)]
#![allow(clippy::match_like_matches_macro)]
#![allow(clippy::explicit_counter_loop)]
#![allow(dead_code)]
#![allow(unused)]
use std::fmt::{Debug, Formatter};

use biome_rowan::{
  AstNode,
  AstNodeList,
  AstNodeListIterator,
  AstNodeSlotMap,
  AstSeparatedList,
  AstSeparatedListNodesIterator,
  RawSyntaxKind,
  SyntaxKindSet,
  SyntaxResult,
  support,
};
use serde::{Serialize, Serializer, ser::SerializeSeq};

use crate::{
  TogiLanguage as Language,
  TogiSyntaxElement as SyntaxElement,
  TogiSyntaxElementChildren as SyntaxElementChildren,
  TogiSyntaxKind::{self as SyntaxKind, *},
  TogiSyntaxList as SyntaxList,
  TogiSyntaxNode as SyntaxNode,
  TogiSyntaxToken as SyntaxToken,
  macros::map_syntax_node,
};
/// Sentinel value indicating a missing element in a dynamic node, where
/// the slots are not statically known.
pub(crate) const SLOT_MAP_EMPTY_VALUE: u8 = u8::MAX;
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiArrayExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiArrayExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiArrayExpressionFields {
    TogiArrayExpressionFields {
      l_brack_token: self.l_brack_token(),
      elements: self.elements(),
      r_brack_token: self.r_brack_token(),
    }
  }

  pub fn l_brack_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn elements(&self) -> TogiArrayElementList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_brack_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiArrayExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiArrayExpressionFields {
  pub l_brack_token: SyntaxResult<SyntaxToken>,
  pub elements: TogiArrayElementList,
  pub r_brack_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiArrayPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiArrayPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiArrayPatternFields {
    TogiArrayPatternFields {
      l_brack_token: self.l_brack_token(),
      elements: self.elements(),
      r_brack_token: self.r_brack_token(),
    }
  }

  pub fn l_brack_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn elements(&self) -> TogiArrayPatternElementList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_brack_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiArrayPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiArrayPatternFields {
  pub l_brack_token: SyntaxResult<SyntaxToken>,
  pub elements: TogiArrayPatternElementList,
  pub r_brack_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiArrayRestPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiArrayRestPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiArrayRestPatternFields {
    TogiArrayRestPatternFields {
      dot2_token: self.dot2_token(),
      pattern: self.pattern(),
    }
  }

  pub fn dot2_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn pattern(&self) -> Option<AnyTogiPattern> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiArrayRestPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiArrayRestPatternFields {
  pub dot2_token: SyntaxResult<SyntaxToken>,
  pub pattern: Option<AnyTogiPattern>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiAssignmentStatement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiAssignmentStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiAssignmentStatementFields {
    TogiAssignmentStatementFields {
      target: self.target(),
      operator: self.operator(),
      value: self.value(),
    }
  }

  pub fn target(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn operator(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn value(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiAssignmentStatement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiAssignmentStatementFields {
  pub target: SyntaxResult<AnyTogiExpression>,
  pub operator: SyntaxResult<SyntaxToken>,
  pub value: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiAttribute {
  pub(crate) syntax: SyntaxNode,
}
impl TogiAttribute {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiAttributeFields {
    TogiAttributeFields {
      hash_token: self.hash_token(),
      l_brack_token: self.l_brack_token(),
      name: self.name(),
      arguments: self.arguments(),
      r_brack_token: self.r_brack_token(),
    }
  }

  pub fn hash_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn l_brack_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 2usize)
  }

  pub fn arguments(&self) -> Option<TogiAttributeArguments> {
    support::node(&self.syntax, 3usize)
  }

  pub fn r_brack_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiAttribute {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiAttributeFields {
  pub hash_token: SyntaxResult<SyntaxToken>,
  pub l_brack_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub arguments: Option<TogiAttributeArguments>,
  pub r_brack_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiAttributeArguments {
  pub(crate) syntax: SyntaxNode,
}
impl TogiAttributeArguments {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiAttributeArgumentsFields {
    TogiAttributeArgumentsFields {
      l_paren_token: self.l_paren_token(),
      items: self.items(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn items(&self) -> TogiAttributeArgumentList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiAttributeArguments {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiAttributeArgumentsFields {
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub items: TogiAttributeArgumentList,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiAttributeAssignment {
  pub(crate) syntax: SyntaxNode,
}
impl TogiAttributeAssignment {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiAttributeAssignmentFields {
    TogiAttributeAssignmentFields {
      name: self.name(),
      colon_token: self.colon_token(),
      value: self.value(),
    }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn colon_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn value(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiAttributeAssignment {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiAttributeAssignmentFields {
  pub name: SyntaxResult<TogiName>,
  pub colon_token: SyntaxResult<SyntaxToken>,
  pub value: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiAttributes {
  pub(crate) syntax: SyntaxNode,
}
impl TogiAttributes {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiAttributesFields {
    TogiAttributesFields {
      items: self.items(),
    }
  }

  pub fn items(&self) -> TogiAttributeList {
    support::list(&self.syntax, 0usize)
  }
}
impl Serialize for TogiAttributes {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiAttributesFields {
  pub items: TogiAttributeList,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiAwaitExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiAwaitExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiAwaitExpressionFields {
    TogiAwaitExpressionFields {
      argument: self.argument(),
      dot_token: self.dot_token(),
      await_token: self.await_token(),
    }
  }

  pub fn argument(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn dot_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn await_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiAwaitExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiAwaitExpressionFields {
  pub argument: SyntaxResult<AnyTogiExpression>,
  pub dot_token: SyntaxResult<SyntaxToken>,
  pub await_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiBinaryExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiBinaryExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiBinaryExpressionFields {
    TogiBinaryExpressionFields {
      left: self.left(),
      operator: self.operator(),
      right: self.right(),
    }
  }

  pub fn left(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn operator(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn right(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiBinaryExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiBinaryExpressionFields {
  pub left: SyntaxResult<AnyTogiExpression>,
  pub operator: SyntaxResult<SyntaxToken>,
  pub right: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiBlockExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiBlockExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiBlockExpressionFields {
    TogiBlockExpressionFields {
      l_curly_token: self.l_curly_token(),
      statements: self.statements(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn statements(&self) -> TogiStatementList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiBlockExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiBlockExpressionFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub statements: TogiStatementList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiBooleanLiteralExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiBooleanLiteralExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiBooleanLiteralExpressionFields {
    TogiBooleanLiteralExpressionFields {
      value: self.value(),
    }
  }

  pub fn value(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiBooleanLiteralExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiBooleanLiteralExpressionFields {
  pub value: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiBreakExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiBreakExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiBreakExpressionFields {
    TogiBreakExpressionFields {
      break_token: self.break_token(),
    }
  }

  pub fn break_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiBreakExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiBreakExpressionFields {
  pub break_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiBreakStatement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiBreakStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiBreakStatementFields {
    TogiBreakStatementFields {
      break_token: self.break_token(),
    }
  }

  pub fn break_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiBreakStatement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiBreakStatementFields {
  pub break_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiCallArguments {
  pub(crate) syntax: SyntaxNode,
}
impl TogiCallArguments {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiCallArgumentsFields {
    TogiCallArgumentsFields {
      l_curly_token: self.l_curly_token(),
      l_paren_token: self.l_paren_token(),
      items: self.items(),
      r_curly_token: self.r_curly_token(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn items(&self) -> TogiArgumentList {
    support::list(&self.syntax, 2usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiCallArguments {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiCallArgumentsFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub items: TogiArgumentList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiCallExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiCallExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiCallExpressionFields {
    TogiCallExpressionFields {
      callee: self.callee(),
      arguments: self.arguments(),
    }
  }

  pub fn callee(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn arguments(&self) -> SyntaxResult<TogiCallArguments> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiCallExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiCallExpressionFields {
  pub callee: SyntaxResult<AnyTogiExpression>,
  pub arguments: SyntaxResult<TogiCallArguments>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiCastExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiCastExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiCastExpressionFields {
    TogiCastExpressionFields {
      argument: self.argument(),
      as_token: self.as_token(),
      ty: self.ty(),
    }
  }

  pub fn argument(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn as_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn ty(&self) -> SyntaxResult<AnyTogiType> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiCastExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiCastExpressionFields {
  pub argument: SyntaxResult<AnyTogiExpression>,
  pub as_token: SyntaxResult<SyntaxToken>,
  pub ty: SyntaxResult<AnyTogiType>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiClosureExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiClosureExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiClosureExpressionFields {
    TogiClosureExpressionFields {
      parameters: self.parameters(),
      fat_arrow_token: self.fat_arrow_token(),
      body: self.body(),
    }
  }

  pub fn parameters(&self) -> SyntaxResult<AnyTogiClosureParameters> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn fat_arrow_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn body(&self) -> SyntaxResult<AnyTogiArmBody> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiClosureExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiClosureExpressionFields {
  pub parameters: SyntaxResult<AnyTogiClosureParameters>,
  pub fat_arrow_token: SyntaxResult<SyntaxToken>,
  pub body: SyntaxResult<AnyTogiArmBody>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiComposeExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiComposeExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiComposeExpressionFields {
    TogiComposeExpressionFields {
      left: self.left(),
      rangle2_token: self.rangle2_token(),
      right: self.right(),
    }
  }

  pub fn left(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn rangle2_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn right(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiComposeExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiComposeExpressionFields {
  pub left: SyntaxResult<AnyTogiExpression>,
  pub rangle2_token: SyntaxResult<SyntaxToken>,
  pub right: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiContinueExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiContinueExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiContinueExpressionFields {
    TogiContinueExpressionFields {
      continue_token: self.continue_token(),
    }
  }

  pub fn continue_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiContinueExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiContinueExpressionFields {
  pub continue_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiContinueStatement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiContinueStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiContinueStatementFields {
    TogiContinueStatementFields {
      continue_token: self.continue_token(),
    }
  }

  pub fn continue_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiContinueStatement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiContinueStatementFields {
  pub continue_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEffect {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEffect {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEffectFields {
    TogiEffectFields {
      name: self.name(),
      type_arguments: self.type_arguments(),
    }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn type_arguments(&self) -> Option<TogiTypeArguments> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiEffect {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEffectFields {
  pub name: SyntaxResult<TogiName>,
  pub type_arguments: Option<TogiTypeArguments>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEffectAliasDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEffectAliasDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEffectAliasDeclarationFields {
    TogiEffectAliasDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      effect_token: self.effect_token(),
      name: self.name(),
      type_parameters: self.type_parameters(),
      eq_token: self.eq_token(),
      effects: self.effects(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn effect_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn type_parameters(&self) -> Option<TogiTypeParameters> {
    support::node(&self.syntax, 4usize)
  }

  pub fn eq_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 5usize)
  }

  pub fn effects(&self) -> SyntaxResult<AnyTogiEffectTerm> {
    support::required_node(&self.syntax, 6usize)
  }
}
impl Serialize for TogiEffectAliasDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEffectAliasDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: Option<SyntaxToken>,
  pub effect_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub type_parameters: Option<TogiTypeParameters>,
  pub eq_token: SyntaxResult<SyntaxToken>,
  pub effects: SyntaxResult<AnyTogiEffectTerm>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEffectCtlOperation {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEffectCtlOperation {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEffectCtlOperationFields {
    TogiEffectCtlOperationFields {
      ctl_token: self.ctl_token(),
      name: self.name(),
      parameters: self.parameters(),
      return_type: self.return_type(),
      effects: self.effects(),
    }
  }

  pub fn ctl_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn parameters(&self) -> SyntaxResult<TogiParameters> {
    support::required_node(&self.syntax, 2usize)
  }

  pub fn return_type(&self) -> Option<TogiReturnType> {
    support::node(&self.syntax, 3usize)
  }

  pub fn effects(&self) -> Option<TogiEffectRow> {
    support::node(&self.syntax, 4usize)
  }
}
impl Serialize for TogiEffectCtlOperation {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEffectCtlOperationFields {
  pub ctl_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub parameters: SyntaxResult<TogiParameters>,
  pub return_type: Option<TogiReturnType>,
  pub effects: Option<TogiEffectRow>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEffectDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEffectDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEffectDeclarationFields {
    TogiEffectDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      effect_token: self.effect_token(),
      name: self.name(),
      type_parameters: self.type_parameters(),
      l_curly_token: self.l_curly_token(),
      operations: self.operations(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn effect_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn type_parameters(&self) -> Option<TogiTypeParameters> {
    support::node(&self.syntax, 4usize)
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 5usize)
  }

  pub fn operations(&self) -> TogiEffectOperationList {
    support::list(&self.syntax, 6usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 7usize)
  }
}
impl Serialize for TogiEffectDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEffectDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: Option<SyntaxToken>,
  pub effect_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub type_parameters: Option<TogiTypeParameters>,
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub operations: TogiEffectOperationList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEffectFnOperation {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEffectFnOperation {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEffectFnOperationFields {
    TogiEffectFnOperationFields {
      fn_token: self.fn_token(),
      name: self.name(),
      parameters: self.parameters(),
      return_type: self.return_type(),
      effects: self.effects(),
    }
  }

  pub fn fn_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn parameters(&self) -> SyntaxResult<TogiParameters> {
    support::required_node(&self.syntax, 2usize)
  }

  pub fn return_type(&self) -> Option<TogiReturnType> {
    support::node(&self.syntax, 3usize)
  }

  pub fn effects(&self) -> Option<TogiEffectRow> {
    support::node(&self.syntax, 4usize)
  }
}
impl Serialize for TogiEffectFnOperation {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEffectFnOperationFields {
  pub fn_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub parameters: SyntaxResult<TogiParameters>,
  pub return_type: Option<TogiReturnType>,
  pub effects: Option<TogiEffectRow>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEffectRow {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEffectRow {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEffectRowFields {
    TogiEffectRowFields {
      with_token: self.with_token(),
      effects: self.effects(),
    }
  }

  pub fn with_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn effects(&self) -> SyntaxResult<AnyTogiEffectTerm> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiEffectRow {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEffectRowFields {
  pub with_token: SyntaxResult<SyntaxToken>,
  pub effects: SyntaxResult<AnyTogiEffectTerm>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEffectSum {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEffectSum {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEffectSumFields {
    TogiEffectSumFields {
      left: self.left(),
      plus_token: self.plus_token(),
      right: self.right(),
    }
  }

  pub fn left(&self) -> SyntaxResult<AnyTogiEffectTerm> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn plus_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn right(&self) -> SyntaxResult<AnyTogiEffectTerm> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiEffectSum {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEffectSumFields {
  pub left: SyntaxResult<AnyTogiEffectTerm>,
  pub plus_token: SyntaxResult<SyntaxToken>,
  pub right: SyntaxResult<AnyTogiEffectTerm>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiElseClause {
  pub(crate) syntax: SyntaxNode,
}
impl TogiElseClause {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiElseClauseFields {
    TogiElseClauseFields {
      else_token: self.else_token(),
      body: self.body(),
    }
  }

  pub fn else_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn body(&self) -> SyntaxResult<AnyTogiElseBody> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiElseClause {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiElseClauseFields {
  pub else_token: SyntaxResult<SyntaxToken>,
  pub body: SyntaxResult<AnyTogiElseBody>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEnumDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEnumDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEnumDeclarationFields {
    TogiEnumDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      enum_token: self.enum_token(),
      name: self.name(),
      type_parameters: self.type_parameters(),
      l_curly_token: self.l_curly_token(),
      variants: self.variants(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn enum_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn type_parameters(&self) -> Option<TogiTypeParameters> {
    support::node(&self.syntax, 4usize)
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 5usize)
  }

  pub fn variants(&self) -> TogiVariantList {
    support::list(&self.syntax, 6usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 7usize)
  }
}
impl Serialize for TogiEnumDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEnumDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: Option<SyntaxToken>,
  pub enum_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub type_parameters: Option<TogiTypeParameters>,
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub variants: TogiVariantList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiEnumVariant {
  pub(crate) syntax: SyntaxNode,
}
impl TogiEnumVariant {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiEnumVariantFields {
    TogiEnumVariantFields {
      attributes: self.attributes(),
      name: self.name(),
      fields: self.fields(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn fields(&self) -> Option<TogiVariantFields> {
    support::node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiEnumVariant {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiEnumVariantFields {
  pub attributes: Option<TogiAttributes>,
  pub name: SyntaxResult<TogiName>,
  pub fields: Option<TogiVariantFields>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiExportAllDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiExportAllDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiExportAllDeclarationFields {
    TogiExportAllDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      star_token: self.star_token(),
      as_token: self.as_token(),
      name: self.name(),
      source_clause: self.source_clause(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn star_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn as_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 3usize)
  }

  pub fn name(&self) -> Option<TogiName> {
    support::node(&self.syntax, 4usize)
  }

  pub fn source_clause(&self) -> Option<TogiModuleSourceClause> {
    support::node(&self.syntax, 5usize)
  }
}
impl Serialize for TogiExportAllDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiExportAllDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: SyntaxResult<SyntaxToken>,
  pub star_token: SyntaxResult<SyntaxToken>,
  pub as_token: Option<SyntaxToken>,
  pub name: Option<TogiName>,
  pub source_clause: Option<TogiModuleSourceClause>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiExportDefaultDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiExportDefaultDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiExportDefaultDeclarationFields {
    TogiExportDefaultDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      default_token: self.default_token(),
      expression: self.expression(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn default_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 3usize)
  }
}
impl Serialize for TogiExportDefaultDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiExportDefaultDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: SyntaxResult<SyntaxToken>,
  pub default_token: SyntaxResult<SyntaxToken>,
  pub expression: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiExportNamedDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiExportNamedDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiExportNamedDeclarationFields {
    TogiExportNamedDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      l_curly_token: self.l_curly_token(),
      specifiers: self.specifiers(),
      r_curly_token: self.r_curly_token(),
      source_clause: self.source_clause(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn specifiers(&self) -> TogiExportSpecifierList {
    support::list(&self.syntax, 3usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }

  pub fn source_clause(&self) -> Option<TogiModuleSourceClause> {
    support::node(&self.syntax, 5usize)
  }
}
impl Serialize for TogiExportNamedDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiExportNamedDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: SyntaxResult<SyntaxToken>,
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub specifiers: TogiExportSpecifierList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
  pub source_clause: Option<TogiModuleSourceClause>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiExportSpecifier {
  pub(crate) syntax: SyntaxNode,
}
impl TogiExportSpecifier {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiExportSpecifierFields {
    TogiExportSpecifierFields {
      name: self.name(),
      as_token: self.as_token(),
      alias: self.alias(),
    }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn as_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn alias(&self) -> Option<TogiName> {
    support::node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiExportSpecifier {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiExportSpecifierFields {
  pub name: SyntaxResult<TogiName>,
  pub as_token: Option<SyntaxToken>,
  pub alias: Option<TogiName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiExpressionBody {
  pub(crate) syntax: SyntaxNode,
}
impl TogiExpressionBody {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiExpressionBodyFields {
    TogiExpressionBodyFields {
      eq_token: self.eq_token(),
      expression: self.expression(),
    }
  }

  pub fn eq_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiExpressionBody {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiExpressionBodyFields {
  pub eq_token: SyntaxResult<SyntaxToken>,
  pub expression: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiExpressionCondition {
  pub(crate) syntax: SyntaxNode,
}
impl TogiExpressionCondition {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiExpressionConditionFields {
    TogiExpressionConditionFields {
      expression: self.expression(),
    }
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }
}
impl Serialize for TogiExpressionCondition {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiExpressionConditionFields {
  pub expression: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiExpressionStatement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiExpressionStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiExpressionStatementFields {
    TogiExpressionStatementFields {
      expression: self.expression(),
    }
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }
}
impl Serialize for TogiExpressionStatement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiExpressionStatementFields {
  pub expression: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiField {
  pub(crate) syntax: SyntaxNode,
}
impl TogiField {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiFieldFields {
    TogiFieldFields {
      name: self.name(),
      colon_token: self.colon_token(),
      ty: self.ty(),
    }
  }

  pub fn name(&self) -> Option<TogiName> {
    support::node(&self.syntax, 0usize)
  }

  pub fn colon_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn ty(&self) -> SyntaxResult<AnyTogiType> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiField {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiFieldFields {
  pub name: Option<TogiName>,
  pub colon_token: Option<SyntaxToken>,
  pub ty: SyntaxResult<AnyTogiType>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiFnClosureExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiFnClosureExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiFnClosureExpressionFields {
    TogiFnClosureExpressionFields {
      fn_token: self.fn_token(),
      parameters: self.parameters(),
      return_type: self.return_type(),
      effects: self.effects(),
      body: self.body(),
    }
  }

  pub fn fn_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn parameters(&self) -> SyntaxResult<TogiParameters> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn return_type(&self) -> Option<TogiReturnType> {
    support::node(&self.syntax, 2usize)
  }

  pub fn effects(&self) -> Option<TogiEffectRow> {
    support::node(&self.syntax, 3usize)
  }

  pub fn body(&self) -> SyntaxResult<AnyTogiFunctionBody> {
    support::required_node(&self.syntax, 4usize)
  }
}
impl Serialize for TogiFnClosureExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiFnClosureExpressionFields {
  pub fn_token: SyntaxResult<SyntaxToken>,
  pub parameters: SyntaxResult<TogiParameters>,
  pub return_type: Option<TogiReturnType>,
  pub effects: Option<TogiEffectRow>,
  pub body: SyntaxResult<AnyTogiFunctionBody>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiFnDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiFnDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiFnDeclarationFields {
    TogiFnDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      fn_token: self.fn_token(),
      receiver: self.receiver(),
      name: self.name(),
      type_parameters: self.type_parameters(),
      parameters: self.parameters(),
      return_type: self.return_type(),
      effects: self.effects(),
      body: self.body(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn fn_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn receiver(&self) -> Option<TogiMethodReceiver> {
    support::node(&self.syntax, 3usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 4usize)
  }

  pub fn type_parameters(&self) -> Option<TogiTypeParameters> {
    support::node(&self.syntax, 5usize)
  }

  pub fn parameters(&self) -> SyntaxResult<TogiParameters> {
    support::required_node(&self.syntax, 6usize)
  }

  pub fn return_type(&self) -> Option<TogiReturnType> {
    support::node(&self.syntax, 7usize)
  }

  pub fn effects(&self) -> Option<TogiEffectRow> {
    support::node(&self.syntax, 8usize)
  }

  pub fn body(&self) -> SyntaxResult<AnyTogiFunctionBody> {
    support::required_node(&self.syntax, 9usize)
  }
}
impl Serialize for TogiFnDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiFnDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: Option<SyntaxToken>,
  pub fn_token: SyntaxResult<SyntaxToken>,
  pub receiver: Option<TogiMethodReceiver>,
  pub name: SyntaxResult<TogiName>,
  pub type_parameters: Option<TogiTypeParameters>,
  pub parameters: SyntaxResult<TogiParameters>,
  pub return_type: Option<TogiReturnType>,
  pub effects: Option<TogiEffectRow>,
  pub body: SyntaxResult<AnyTogiFunctionBody>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiForStatement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiForStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiForStatementFields {
    TogiForStatementFields {
      for_token: self.for_token(),
      pattern: self.pattern(),
      in_token: self.in_token(),
      iterable: self.iterable(),
      body: self.body(),
    }
  }

  pub fn for_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn pattern(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn in_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn iterable(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn body(&self) -> SyntaxResult<TogiBlockExpression> {
    support::required_node(&self.syntax, 4usize)
  }
}
impl Serialize for TogiForStatement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiForStatementFields {
  pub for_token: SyntaxResult<SyntaxToken>,
  pub pattern: SyntaxResult<AnyTogiPattern>,
  pub in_token: SyntaxResult<SyntaxToken>,
  pub iterable: SyntaxResult<AnyTogiExpression>,
  pub body: SyntaxResult<TogiBlockExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiFunctionType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiFunctionType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiFunctionTypeFields {
    TogiFunctionTypeFields {
      fn_token: self.fn_token(),
      parameters: self.parameters(),
      return_type: self.return_type(),
      effects: self.effects(),
    }
  }

  pub fn fn_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn parameters(&self) -> SyntaxResult<TogiFunctionTypeParameters> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn return_type(&self) -> Option<TogiReturnType> {
    support::node(&self.syntax, 2usize)
  }

  pub fn effects(&self) -> Option<TogiEffectRow> {
    support::node(&self.syntax, 3usize)
  }
}
impl Serialize for TogiFunctionType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiFunctionTypeFields {
  pub fn_token: SyntaxResult<SyntaxToken>,
  pub parameters: SyntaxResult<TogiFunctionTypeParameters>,
  pub return_type: Option<TogiReturnType>,
  pub effects: Option<TogiEffectRow>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiFunctionTypeParameters {
  pub(crate) syntax: SyntaxNode,
}
impl TogiFunctionTypeParameters {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiFunctionTypeParametersFields {
    TogiFunctionTypeParametersFields {
      l_paren_token: self.l_paren_token(),
      items: self.items(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn items(&self) -> TogiFunctionTypeParameterList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiFunctionTypeParameters {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiFunctionTypeParametersFields {
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub items: TogiFunctionTypeParameterList,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiGenericParameter {
  pub(crate) syntax: SyntaxNode,
}
impl TogiGenericParameter {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiGenericParameterFields {
    TogiGenericParameterFields {
      name: self.name(),
      bounds: self.bounds(),
    }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn bounds(&self) -> Option<TogiTypeBounds> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiGenericParameter {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiGenericParameterFields {
  pub name: SyntaxResult<TogiName>,
  pub bounds: Option<TogiTypeBounds>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiHandleExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiHandleExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiHandleExpressionFields {
    TogiHandleExpressionFields {
      handle_token: self.handle_token(),
      expression: self.expression(),
      l_curly_token: self.l_curly_token(),
      clauses: self.clauses(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn handle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiHandleSubject> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn clauses(&self) -> TogiHandlerClauseList {
    support::list(&self.syntax, 3usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiHandleExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiHandleExpressionFields {
  pub handle_token: SyntaxResult<SyntaxToken>,
  pub expression: SyntaxResult<AnyTogiHandleSubject>,
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub clauses: TogiHandlerClauseList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiIdentifierPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiIdentifierPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiIdentifierPatternFields {
    TogiIdentifierPatternFields {
      mut_token: self.mut_token(),
      name: self.name(),
    }
  }

  pub fn mut_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 0usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiIdentifierPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiIdentifierPatternFields {
  pub mut_token: Option<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiIfExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiIfExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiIfExpressionFields {
    TogiIfExpressionFields {
      if_token: self.if_token(),
      condition: self.condition(),
      then_branch: self.then_branch(),
      else_branch: self.else_branch(),
    }
  }

  pub fn if_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn condition(&self) -> SyntaxResult<AnyTogiIfCondition> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn then_branch(&self) -> SyntaxResult<TogiBlockExpression> {
    support::required_node(&self.syntax, 2usize)
  }

  pub fn else_branch(&self) -> Option<TogiElseClause> {
    support::node(&self.syntax, 3usize)
  }
}
impl Serialize for TogiIfExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiIfExpressionFields {
  pub if_token: SyntaxResult<SyntaxToken>,
  pub condition: SyntaxResult<AnyTogiIfCondition>,
  pub then_branch: SyntaxResult<TogiBlockExpression>,
  pub else_branch: Option<TogiElseClause>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiImportDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiImportDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiImportDeclarationFields {
    TogiImportDeclarationFields {
      import_token: self.import_token(),
      default_specifier: self.default_specifier(),
      comma_token: self.comma_token(),
      specifiers: self.specifiers(),
      source_clause: self.source_clause(),
    }
  }

  pub fn import_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn default_specifier(&self) -> Option<TogiImportDefaultSpecifier> {
    support::node(&self.syntax, 1usize)
  }

  pub fn comma_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 2usize)
  }

  pub fn specifiers(&self) -> Option<AnyTogiImportSpecifiers> {
    support::node(&self.syntax, 3usize)
  }

  pub fn source_clause(&self) -> Option<TogiModuleSourceClause> {
    support::node(&self.syntax, 4usize)
  }
}
impl Serialize for TogiImportDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiImportDeclarationFields {
  pub import_token: SyntaxResult<SyntaxToken>,
  pub default_specifier: Option<TogiImportDefaultSpecifier>,
  pub comma_token: Option<SyntaxToken>,
  pub specifiers: Option<AnyTogiImportSpecifiers>,
  pub source_clause: Option<TogiModuleSourceClause>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiImportDefaultSpecifier {
  pub(crate) syntax: SyntaxNode,
}
impl TogiImportDefaultSpecifier {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiImportDefaultSpecifierFields {
    TogiImportDefaultSpecifierFields { name: self.name() }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }
}
impl Serialize for TogiImportDefaultSpecifier {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiImportDefaultSpecifierFields {
  pub name: SyntaxResult<TogiName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiImportMetaExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiImportMetaExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiImportMetaExpressionFields {
    TogiImportMetaExpressionFields {
      import_token: self.import_token(),
      dot_token: self.dot_token(),
      meta: self.meta(),
    }
  }

  pub fn import_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn dot_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn meta(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiImportMetaExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiImportMetaExpressionFields {
  pub import_token: SyntaxResult<SyntaxToken>,
  pub dot_token: SyntaxResult<SyntaxToken>,
  pub meta: SyntaxResult<TogiName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiImportSpecifier {
  pub(crate) syntax: SyntaxNode,
}
impl TogiImportSpecifier {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiImportSpecifierFields {
    TogiImportSpecifierFields {
      name: self.name(),
      as_token: self.as_token(),
      alias: self.alias(),
    }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn as_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn alias(&self) -> Option<TogiName> {
    support::node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiImportSpecifier {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiImportSpecifierFields {
  pub name: SyntaxResult<TogiName>,
  pub as_token: Option<SyntaxToken>,
  pub alias: Option<TogiName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiIndexExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiIndexExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiIndexExpressionFields {
    TogiIndexExpressionFields {
      object: self.object(),
      l_brack_token: self.l_brack_token(),
      index: self.index(),
      r_brack_token: self.r_brack_token(),
    }
  }

  pub fn object(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn l_brack_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn index(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }

  pub fn r_brack_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }
}
impl Serialize for TogiIndexExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiIndexExpressionFields {
  pub object: SyntaxResult<AnyTogiExpression>,
  pub l_brack_token: SyntaxResult<SyntaxToken>,
  pub index: SyntaxResult<AnyTogiExpression>,
  pub r_brack_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxAttribute {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxAttribute {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxAttributeFields {
    TogiJsxAttributeFields {
      name: self.name(),
      initializer: self.initializer(),
    }
  }

  pub fn name(&self) -> SyntaxResult<AnyTogiJsxTagName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn initializer(&self) -> Option<TogiJsxAttributeInitializerClause> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiJsxAttribute {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxAttributeFields {
  pub name: SyntaxResult<AnyTogiJsxTagName>,
  pub initializer: Option<TogiJsxAttributeInitializerClause>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxAttributeInitializerClause {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxAttributeInitializerClause {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxAttributeInitializerClauseFields {
    TogiJsxAttributeInitializerClauseFields {
      eq_token: self.eq_token(),
      value: self.value(),
    }
  }

  pub fn eq_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn value(&self) -> SyntaxResult<AnyTogiJsxAttributeValue> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiJsxAttributeInitializerClause {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxAttributeInitializerClauseFields {
  pub eq_token: SyntaxResult<SyntaxToken>,
  pub value: SyntaxResult<AnyTogiJsxAttributeValue>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxClosingElement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxClosingElement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxClosingElementFields {
    TogiJsxClosingElementFields {
      l_angle_token: self.l_angle_token(),
      slash_token: self.slash_token(),
      name: self.name(),
      r_angle_token: self.r_angle_token(),
    }
  }

  pub fn l_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn slash_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn name(&self) -> Option<AnyTogiJsxTagName> {
    support::node(&self.syntax, 2usize)
  }

  pub fn r_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }
}
impl Serialize for TogiJsxClosingElement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxClosingElementFields {
  pub l_angle_token: SyntaxResult<SyntaxToken>,
  pub slash_token: SyntaxResult<SyntaxToken>,
  pub name: Option<AnyTogiJsxTagName>,
  pub r_angle_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxClosingFragment {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxClosingFragment {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxClosingFragmentFields {
    TogiJsxClosingFragmentFields {
      l_angle_token: self.l_angle_token(),
      slash_token: self.slash_token(),
      r_angle_token: self.r_angle_token(),
    }
  }

  pub fn l_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn slash_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn r_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiJsxClosingFragment {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxClosingFragmentFields {
  pub l_angle_token: SyntaxResult<SyntaxToken>,
  pub slash_token: SyntaxResult<SyntaxToken>,
  pub r_angle_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxElementExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxElementExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxElementExpressionFields {
    TogiJsxElementExpressionFields {
      opening_tag: self.opening_tag(),
      children: self.children(),
      closing_tag: self.closing_tag(),
    }
  }

  pub fn opening_tag(&self) -> SyntaxResult<TogiJsxOpeningElement> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn children(&self) -> TogiJsxChildList {
    support::list(&self.syntax, 1usize)
  }

  pub fn closing_tag(&self) -> SyntaxResult<TogiJsxClosingElement> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiJsxElementExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxElementExpressionFields {
  pub opening_tag: SyntaxResult<TogiJsxOpeningElement>,
  pub children: TogiJsxChildList,
  pub closing_tag: SyntaxResult<TogiJsxClosingElement>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxExpressionAttributeValue {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxExpressionAttributeValue {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxExpressionAttributeValueFields {
    TogiJsxExpressionAttributeValueFields {
      l_curly_token: self.l_curly_token(),
      expression: self.expression(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiJsxExpressionAttributeValue {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxExpressionAttributeValueFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub expression: SyntaxResult<AnyTogiExpression>,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxExpressionChild {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxExpressionChild {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxExpressionChildFields {
    TogiJsxExpressionChildFields {
      l_curly_token: self.l_curly_token(),
      expression: self.expression(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn expression(&self) -> Option<AnyTogiExpression> {
    support::node(&self.syntax, 1usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiJsxExpressionChild {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxExpressionChildFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub expression: Option<AnyTogiExpression>,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxFragmentExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxFragmentExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxFragmentExpressionFields {
    TogiJsxFragmentExpressionFields {
      opening_tag: self.opening_tag(),
      children: self.children(),
      closing_tag: self.closing_tag(),
    }
  }

  pub fn opening_tag(&self) -> SyntaxResult<TogiJsxOpeningFragment> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn children(&self) -> TogiJsxChildList {
    support::list(&self.syntax, 1usize)
  }

  pub fn closing_tag(&self) -> SyntaxResult<TogiJsxClosingFragment> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiJsxFragmentExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxFragmentExpressionFields {
  pub opening_tag: SyntaxResult<TogiJsxOpeningFragment>,
  pub children: TogiJsxChildList,
  pub closing_tag: SyntaxResult<TogiJsxClosingFragment>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxMemberName {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxMemberName {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxMemberNameFields {
    TogiJsxMemberNameFields {
      object: self.object(),
      dot_token: self.dot_token(),
      member: self.member(),
    }
  }

  pub fn object(&self) -> SyntaxResult<AnyTogiJsxTagName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn dot_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn member(&self) -> SyntaxResult<TogiJsxName> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiJsxMemberName {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxMemberNameFields {
  pub object: SyntaxResult<AnyTogiJsxTagName>,
  pub dot_token: SyntaxResult<SyntaxToken>,
  pub member: SyntaxResult<TogiJsxName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxName {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxName {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxNameFields {
    TogiJsxNameFields {
      value_token: self.value_token(),
    }
  }

  pub fn value_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiJsxName {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxNameFields {
  pub value_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxNamespaceName {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxNamespaceName {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxNamespaceNameFields {
    TogiJsxNamespaceNameFields {
      namespace: self.namespace(),
      colon_token: self.colon_token(),
      name: self.name(),
    }
  }

  pub fn namespace(&self) -> SyntaxResult<TogiJsxName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn colon_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiJsxName> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiJsxNamespaceName {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxNamespaceNameFields {
  pub namespace: SyntaxResult<TogiJsxName>,
  pub colon_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiJsxName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxOpeningElement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxOpeningElement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxOpeningElementFields {
    TogiJsxOpeningElementFields {
      l_angle_token: self.l_angle_token(),
      name: self.name(),
      attributes: self.attributes(),
      r_angle_token: self.r_angle_token(),
    }
  }

  pub fn l_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn name(&self) -> SyntaxResult<AnyTogiJsxTagName> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn attributes(&self) -> TogiJsxAttributeList {
    support::list(&self.syntax, 2usize)
  }

  pub fn r_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }
}
impl Serialize for TogiJsxOpeningElement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxOpeningElementFields {
  pub l_angle_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<AnyTogiJsxTagName>,
  pub attributes: TogiJsxAttributeList,
  pub r_angle_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxOpeningFragment {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxOpeningFragment {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxOpeningFragmentFields {
    TogiJsxOpeningFragmentFields {
      l_angle_token: self.l_angle_token(),
      r_angle_token: self.r_angle_token(),
    }
  }

  pub fn l_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn r_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }
}
impl Serialize for TogiJsxOpeningFragment {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxOpeningFragmentFields {
  pub l_angle_token: SyntaxResult<SyntaxToken>,
  pub r_angle_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxSelfClosingElementExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxSelfClosingElementExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxSelfClosingElementExpressionFields {
    TogiJsxSelfClosingElementExpressionFields {
      l_angle_token: self.l_angle_token(),
      name: self.name(),
      attributes: self.attributes(),
      slash_token: self.slash_token(),
      r_angle_token: self.r_angle_token(),
    }
  }

  pub fn l_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn name(&self) -> SyntaxResult<AnyTogiJsxTagName> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn attributes(&self) -> TogiJsxAttributeList {
    support::list(&self.syntax, 2usize)
  }

  pub fn slash_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }

  pub fn r_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiJsxSelfClosingElementExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxSelfClosingElementExpressionFields {
  pub l_angle_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<AnyTogiJsxTagName>,
  pub attributes: TogiJsxAttributeList,
  pub slash_token: SyntaxResult<SyntaxToken>,
  pub r_angle_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxSpreadAttribute {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxSpreadAttribute {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxSpreadAttributeFields {
    TogiJsxSpreadAttributeFields {
      l_curly_token: self.l_curly_token(),
      dot3_token: self.dot3_token(),
      argument: self.argument(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn dot3_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn argument(&self) -> Option<AnyTogiExpression> {
    support::node(&self.syntax, 2usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }
}
impl Serialize for TogiJsxSpreadAttribute {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxSpreadAttributeFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub dot3_token: SyntaxResult<SyntaxToken>,
  pub argument: Option<AnyTogiExpression>,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxString {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxString {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxStringFields {
    TogiJsxStringFields {
      value_token: self.value_token(),
    }
  }

  pub fn value_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiJsxString {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxStringFields {
  pub value_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiJsxText {
  pub(crate) syntax: SyntaxNode,
}
impl TogiJsxText {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiJsxTextFields {
    TogiJsxTextFields {
      value_token: self.value_token(),
    }
  }

  pub fn value_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiJsxText {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiJsxTextFields {
  pub value_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiLetCondition {
  pub(crate) syntax: SyntaxNode,
}
impl TogiLetCondition {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiLetConditionFields {
    TogiLetConditionFields {
      let_token: self.let_token(),
      pattern: self.pattern(),
      eq_token: self.eq_token(),
      expression: self.expression(),
    }
  }

  pub fn let_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn pattern(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn eq_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 3usize)
  }
}
impl Serialize for TogiLetCondition {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiLetConditionFields {
  pub let_token: SyntaxResult<SyntaxToken>,
  pub pattern: SyntaxResult<AnyTogiPattern>,
  pub eq_token: SyntaxResult<SyntaxToken>,
  pub expression: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiLetElseClause {
  pub(crate) syntax: SyntaxNode,
}
impl TogiLetElseClause {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiLetElseClauseFields {
    TogiLetElseClauseFields {
      else_token: self.else_token(),
      body: self.body(),
    }
  }

  pub fn else_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn body(&self) -> SyntaxResult<TogiBlockExpression> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiLetElseClause {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiLetElseClauseFields {
  pub else_token: SyntaxResult<SyntaxToken>,
  pub body: SyntaxResult<TogiBlockExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiLetStatement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiLetStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiLetStatementFields {
    TogiLetStatementFields {
      let_token: self.let_token(),
      pattern: self.pattern(),
      type_annotation: self.type_annotation(),
      eq_token: self.eq_token(),
      initializer: self.initializer(),
      else_clause: self.else_clause(),
    }
  }

  pub fn let_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn pattern(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn type_annotation(&self) -> Option<TogiTypeAnnotation> {
    support::node(&self.syntax, 2usize)
  }

  pub fn eq_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }

  pub fn initializer(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 4usize)
  }

  pub fn else_clause(&self) -> Option<TogiLetElseClause> {
    support::node(&self.syntax, 5usize)
  }
}
impl Serialize for TogiLetStatement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiLetStatementFields {
  pub let_token: SyntaxResult<SyntaxToken>,
  pub pattern: SyntaxResult<AnyTogiPattern>,
  pub type_annotation: Option<TogiTypeAnnotation>,
  pub eq_token: SyntaxResult<SyntaxToken>,
  pub initializer: SyntaxResult<AnyTogiExpression>,
  pub else_clause: Option<TogiLetElseClause>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiLiteralPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiLiteralPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiLiteralPatternFields {
    TogiLiteralPatternFields {
      minus_token: self.minus_token(),
      value: self.value(),
    }
  }

  pub fn minus_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 0usize)
  }

  pub fn value(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }
}
impl Serialize for TogiLiteralPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiLiteralPatternFields {
  pub minus_token: Option<SyntaxToken>,
  pub value: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiLiteralType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiLiteralType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiLiteralTypeFields {
    TogiLiteralTypeFields {
      value: self.value(),
    }
  }

  pub fn value(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiLiteralType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiLiteralTypeFields {
  pub value: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiMatchArm {
  pub(crate) syntax: SyntaxNode,
}
impl TogiMatchArm {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiMatchArmFields {
    TogiMatchArmFields {
      pattern: self.pattern(),
      guard: self.guard(),
      fat_arrow_token: self.fat_arrow_token(),
      body: self.body(),
      comma_token: self.comma_token(),
    }
  }

  pub fn pattern(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn guard(&self) -> Option<TogiMatchGuard> {
    support::node(&self.syntax, 1usize)
  }

  pub fn fat_arrow_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn body(&self) -> SyntaxResult<AnyTogiArmBody> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn comma_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiMatchArm {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiMatchArmFields {
  pub pattern: SyntaxResult<AnyTogiPattern>,
  pub guard: Option<TogiMatchGuard>,
  pub fat_arrow_token: SyntaxResult<SyntaxToken>,
  pub body: SyntaxResult<AnyTogiArmBody>,
  pub comma_token: Option<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiMatchExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiMatchExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiMatchExpressionFields {
    TogiMatchExpressionFields {
      match_token: self.match_token(),
      subject: self.subject(),
      l_curly_token: self.l_curly_token(),
      arms: self.arms(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn match_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn subject(&self) -> Option<AnyTogiExpression> {
    support::node(&self.syntax, 1usize)
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn arms(&self) -> TogiMatchArmList {
    support::list(&self.syntax, 3usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiMatchExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiMatchExpressionFields {
  pub match_token: SyntaxResult<SyntaxToken>,
  pub subject: Option<AnyTogiExpression>,
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub arms: TogiMatchArmList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiMatchGuard {
  pub(crate) syntax: SyntaxNode,
}
impl TogiMatchGuard {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiMatchGuardFields {
    TogiMatchGuardFields {
      if_token: self.if_token(),
      condition: self.condition(),
    }
  }

  pub fn if_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn condition(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiMatchGuard {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiMatchGuardFields {
  pub if_token: SyntaxResult<SyntaxToken>,
  pub condition: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiMemberExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiMemberExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiMemberExpressionFields {
    TogiMemberExpressionFields {
      object: self.object(),
      dot_token: self.dot_token(),
      member: self.member(),
      type_arguments: self.type_arguments(),
    }
  }

  pub fn object(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn dot_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn member(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 2usize)
  }

  pub fn type_arguments(&self) -> Option<TogiTurbofish> {
    support::node(&self.syntax, 3usize)
  }
}
impl Serialize for TogiMemberExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiMemberExpressionFields {
  pub object: SyntaxResult<AnyTogiExpression>,
  pub dot_token: SyntaxResult<SyntaxToken>,
  pub member: SyntaxResult<TogiName>,
  pub type_arguments: Option<TogiTurbofish>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiMethodReceiver {
  pub(crate) syntax: SyntaxNode,
}
impl TogiMethodReceiver {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiMethodReceiverFields {
    TogiMethodReceiverFields {
      ty: self.ty(),
      colon2_token: self.colon2_token(),
    }
  }

  pub fn ty(&self) -> SyntaxResult<TogiMethodReceiverType> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn colon2_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }
}
impl Serialize for TogiMethodReceiver {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiMethodReceiverFields {
  pub ty: SyntaxResult<TogiMethodReceiverType>,
  pub colon2_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiMethodReceiverType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiMethodReceiverType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiMethodReceiverTypeFields {
    TogiMethodReceiverTypeFields {
      names: self.names(),
      colon2_token: self.colon2_token(),
      type_arguments: self.type_arguments(),
    }
  }

  pub fn names(&self) -> TogiTypeNameList {
    support::list(&self.syntax, 0usize)
  }

  pub fn colon2_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn type_arguments(&self) -> Option<TogiMethodReceiverTypeArguments> {
    support::node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiMethodReceiverType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiMethodReceiverTypeFields {
  pub names: TogiTypeNameList,
  pub colon2_token: Option<SyntaxToken>,
  pub type_arguments: Option<TogiMethodReceiverTypeArguments>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiMethodReceiverTypeArguments {
  pub(crate) syntax: SyntaxNode,
}
impl TogiMethodReceiverTypeArguments {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiMethodReceiverTypeArgumentsFields {
    TogiMethodReceiverTypeArgumentsFields {
      l_angle_token: self.l_angle_token(),
      items: self.items(),
      r_angle_token: self.r_angle_token(),
    }
  }

  pub fn l_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn items(&self) -> TogiMethodReceiverTypeArgumentList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiMethodReceiverTypeArguments {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiMethodReceiverTypeArgumentsFields {
  pub l_angle_token: SyntaxResult<SyntaxToken>,
  pub items: TogiMethodReceiverTypeArgumentList,
  pub r_angle_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiModule {
  pub(crate) syntax: SyntaxNode,
}
impl TogiModule {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiModuleFields {
    TogiModuleFields {
      bom_token: self.bom_token(),
      items: self.items(),
      eof_token: self.eof_token(),
    }
  }

  pub fn bom_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 0usize)
  }

  pub fn items(&self) -> TogiItemList {
    support::list(&self.syntax, 1usize)
  }

  pub fn eof_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiModule {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiModuleFields {
  pub bom_token: Option<SyntaxToken>,
  pub items: TogiItemList,
  pub eof_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiModuleSourceClause {
  pub(crate) syntax: SyntaxNode,
}
impl TogiModuleSourceClause {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiModuleSourceClauseFields {
    TogiModuleSourceClauseFields {
      from_token: self.from_token(),
      source: self.source(),
    }
  }

  pub fn from_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 0usize)
  }

  pub fn source(&self) -> SyntaxResult<TogiStringLiteralExpression> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiModuleSourceClause {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiModuleSourceClauseFields {
  pub from_token: Option<SyntaxToken>,
  pub source: SyntaxResult<TogiStringLiteralExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiName {
  pub(crate) syntax: SyntaxNode,
}
impl TogiName {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiNameFields {
    TogiNameFields {
      value_token: self.value_token(),
    }
  }

  pub fn value_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiName {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiNameFields {
  pub value_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiNamedArgument {
  pub(crate) syntax: SyntaxNode,
}
impl TogiNamedArgument {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiNamedArgumentFields {
    TogiNamedArgumentFields {
      name: self.name(),
      colon_token: self.colon_token(),
      value: self.value(),
    }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn colon_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn value(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiNamedArgument {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiNamedArgumentFields {
  pub name: SyntaxResult<TogiName>,
  pub colon_token: SyntaxResult<SyntaxToken>,
  pub value: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiNamedImports {
  pub(crate) syntax: SyntaxNode,
}
impl TogiNamedImports {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiNamedImportsFields {
    TogiNamedImportsFields {
      l_curly_token: self.l_curly_token(),
      specifiers: self.specifiers(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn specifiers(&self) -> TogiImportSpecifierList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiNamedImports {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiNamedImportsFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub specifiers: TogiImportSpecifierList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiNamespaceSpecifier {
  pub(crate) syntax: SyntaxNode,
}
impl TogiNamespaceSpecifier {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiNamespaceSpecifierFields {
    TogiNamespaceSpecifierFields {
      star_token: self.star_token(),
      as_token: self.as_token(),
      name: self.name(),
    }
  }

  pub fn star_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn as_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiNamespaceSpecifier {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiNamespaceSpecifierFields {
  pub star_token: SyntaxResult<SyntaxToken>,
  pub as_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiNewExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiNewExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiNewExpressionFields {
    TogiNewExpressionFields {
      new_token: self.new_token(),
      callee: self.callee(),
      arguments: self.arguments(),
    }
  }

  pub fn new_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn callee(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn arguments(&self) -> SyntaxResult<TogiCallArguments> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiNewExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiNewExpressionFields {
  pub new_token: SyntaxResult<SyntaxToken>,
  pub callee: SyntaxResult<AnyTogiExpression>,
  pub arguments: SyntaxResult<TogiCallArguments>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiNumberLiteralExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiNumberLiteralExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiNumberLiteralExpressionFields {
    TogiNumberLiteralExpressionFields {
      value_token: self.value_token(),
    }
  }

  pub fn value_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiNumberLiteralExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiNumberLiteralExpressionFields {
  pub value_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiOperationClause {
  pub(crate) syntax: SyntaxNode,
}
impl TogiOperationClause {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiOperationClauseFields {
    TogiOperationClauseFields {
      name: self.name(),
      parameters: self.parameters(),
      fat_arrow_token: self.fat_arrow_token(),
      body: self.body(),
      comma_token: self.comma_token(),
    }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn parameters(&self) -> SyntaxResult<TogiParameters> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn fat_arrow_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn body(&self) -> SyntaxResult<AnyTogiArmBody> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn comma_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiOperationClause {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiOperationClauseFields {
  pub name: SyntaxResult<TogiName>,
  pub parameters: SyntaxResult<TogiParameters>,
  pub fat_arrow_token: SyntaxResult<SyntaxToken>,
  pub body: SyntaxResult<AnyTogiArmBody>,
  pub comma_token: Option<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiOrPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiOrPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiOrPatternFields {
    TogiOrPatternFields {
      left: self.left(),
      pipe_token: self.pipe_token(),
      right: self.right(),
    }
  }

  pub fn left(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn pipe_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn right(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiOrPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiOrPatternFields {
  pub left: SyntaxResult<AnyTogiPattern>,
  pub pipe_token: SyntaxResult<SyntaxToken>,
  pub right: SyntaxResult<AnyTogiPattern>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiParameter {
  pub(crate) syntax: SyntaxNode,
}
impl TogiParameter {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiParameterFields {
    TogiParameterFields {
      pattern: self.pattern(),
      type_annotation: self.type_annotation(),
    }
  }

  pub fn pattern(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn type_annotation(&self) -> Option<TogiTypeAnnotation> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiParameter {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiParameterFields {
  pub pattern: SyntaxResult<AnyTogiPattern>,
  pub type_annotation: Option<TogiTypeAnnotation>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiParameters {
  pub(crate) syntax: SyntaxNode,
}
impl TogiParameters {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiParametersFields {
    TogiParametersFields {
      l_paren_token: self.l_paren_token(),
      items: self.items(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn items(&self) -> TogiParameterList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiParameters {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiParametersFields {
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub items: TogiParameterList,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiParenthesizedExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiParenthesizedExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiParenthesizedExpressionFields {
    TogiParenthesizedExpressionFields {
      l_paren_token: self.l_paren_token(),
      expression: self.expression(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiParenthesizedExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiParenthesizedExpressionFields {
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub expression: SyntaxResult<AnyTogiExpression>,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiParenthesizedType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiParenthesizedType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiParenthesizedTypeFields {
    TogiParenthesizedTypeFields {
      l_paren_token: self.l_paren_token(),
      ty: self.ty(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn ty(&self) -> SyntaxResult<AnyTogiType> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiParenthesizedType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiParenthesizedTypeFields {
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub ty: SyntaxResult<AnyTogiType>,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiPathExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiPathExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiPathExpressionFields {
    TogiPathExpressionFields {
      segments: self.segments(),
      type_arguments: self.type_arguments(),
    }
  }

  pub fn segments(&self) -> TogiPathSegmentList {
    support::list(&self.syntax, 0usize)
  }

  pub fn type_arguments(&self) -> Option<TogiTurbofish> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiPathExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiPathExpressionFields {
  pub segments: TogiPathSegmentList,
  pub type_arguments: Option<TogiTurbofish>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiPipeClosureExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiPipeClosureExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiPipeClosureExpressionFields {
    TogiPipeClosureExpressionFields {
      l_pipe_token: self.l_pipe_token(),
      parameters: self.parameters(),
      r_pipe_token: self.r_pipe_token(),
      body: self.body(),
    }
  }

  pub fn l_pipe_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn parameters(&self) -> TogiPipeParameterList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_pipe_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn body(&self) -> SyntaxResult<AnyTogiArmBody> {
    support::required_node(&self.syntax, 3usize)
  }
}
impl Serialize for TogiPipeClosureExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiPipeClosureExpressionFields {
  pub l_pipe_token: SyntaxResult<SyntaxToken>,
  pub parameters: TogiPipeParameterList,
  pub r_pipe_token: SyntaxResult<SyntaxToken>,
  pub body: SyntaxResult<AnyTogiArmBody>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiPipeExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiPipeExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiPipeExpressionFields {
    TogiPipeExpressionFields {
      left: self.left(),
      pipe_gt_token: self.pipe_gt_token(),
      right: self.right(),
    }
  }

  pub fn left(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn pipe_gt_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn right(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiPipeExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiPipeExpressionFields {
  pub left: SyntaxResult<AnyTogiExpression>,
  pub pipe_gt_token: SyntaxResult<SyntaxToken>,
  pub right: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiPipeParameter {
  pub(crate) syntax: SyntaxNode,
}
impl TogiPipeParameter {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiPipeParameterFields {
    TogiPipeParameterFields {
      mut_token: self.mut_token(),
      name: self.name(),
      type_annotation: self.type_annotation(),
    }
  }

  pub fn mut_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 0usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn type_annotation(&self) -> Option<TogiTypeAnnotation> {
    support::node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiPipeParameter {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiPipeParameterFields {
  pub mut_token: Option<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub type_annotation: Option<TogiTypeAnnotation>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiPropagateExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiPropagateExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiPropagateExpressionFields {
    TogiPropagateExpressionFields {
      argument: self.argument(),
      question_token: self.question_token(),
    }
  }

  pub fn argument(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn question_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }
}
impl Serialize for TogiPropagateExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiPropagateExpressionFields {
  pub argument: SyntaxResult<AnyTogiExpression>,
  pub question_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRangeExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRangeExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRangeExpressionFields {
    TogiRangeExpressionFields {
      start: self.start(),
      operator: self.operator(),
      end: self.end(),
    }
  }

  pub fn start(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn operator(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn end(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiRangeExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRangeExpressionFields {
  pub start: SyntaxResult<AnyTogiExpression>,
  pub operator: SyntaxResult<SyntaxToken>,
  pub end: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRangePattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRangePattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRangePatternFields {
    TogiRangePatternFields {
      start: self.start(),
      operator: self.operator(),
      end: self.end(),
    }
  }

  pub fn start(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn operator(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn end(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiRangePattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRangePatternFields {
  pub start: SyntaxResult<AnyTogiPattern>,
  pub operator: SyntaxResult<SyntaxToken>,
  pub end: SyntaxResult<AnyTogiPattern>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRecordExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRecordExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRecordExpressionFields {
    TogiRecordExpressionFields {
      l_curly_token: self.l_curly_token(),
      members: self.members(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn members(&self) -> TogiRecordMemberList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiRecordExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRecordExpressionFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub members: TogiRecordMemberList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRecordField {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRecordField {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRecordFieldFields {
    TogiRecordFieldFields {
      key: self.key(),
      colon_token: self.colon_token(),
      value: self.value(),
    }
  }

  pub fn key(&self) -> SyntaxResult<AnyTogiRecordKey> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn colon_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn value(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiRecordField {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRecordFieldFields {
  pub key: SyntaxResult<AnyTogiRecordKey>,
  pub colon_token: SyntaxResult<SyntaxToken>,
  pub value: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRecordPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRecordPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRecordPatternFields {
    TogiRecordPatternFields {
      l_curly_token: self.l_curly_token(),
      fields: self.fields(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn fields(&self) -> TogiRecordPatternFieldList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiRecordPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRecordPatternFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub fields: TogiRecordPatternFieldList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRecordPatternField {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRecordPatternField {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRecordPatternFieldFields {
    TogiRecordPatternFieldFields {
      key: self.key(),
      colon_token: self.colon_token(),
      pattern: self.pattern(),
    }
  }

  pub fn key(&self) -> SyntaxResult<AnyTogiRecordKey> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn colon_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn pattern(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiRecordPatternField {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRecordPatternFieldFields {
  pub key: SyntaxResult<AnyTogiRecordKey>,
  pub colon_token: SyntaxResult<SyntaxToken>,
  pub pattern: SyntaxResult<AnyTogiPattern>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRecordType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRecordType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRecordTypeFields {
    TogiRecordTypeFields {
      l_curly_token: self.l_curly_token(),
      fields: self.fields(),
      r_curly_token: self.r_curly_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn fields(&self) -> TogiFieldList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiRecordType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRecordTypeFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub fields: TogiFieldList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiReferenceType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiReferenceType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiReferenceTypeFields {
    TogiReferenceTypeFields {
      names: self.names(),
      type_arguments: self.type_arguments(),
    }
  }

  pub fn names(&self) -> TogiTypeNameList {
    support::list(&self.syntax, 0usize)
  }

  pub fn type_arguments(&self) -> Option<TogiTypeArguments> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiReferenceType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiReferenceTypeFields {
  pub names: TogiTypeNameList,
  pub type_arguments: Option<TogiTypeArguments>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRefinementType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRefinementType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRefinementTypeFields {
    TogiRefinementTypeFields {
      ty: self.ty(),
      where_token: self.where_token(),
      predicate: self.predicate(),
    }
  }

  pub fn ty(&self) -> SyntaxResult<AnyTogiType> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn where_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn predicate(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiRefinementType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRefinementTypeFields {
  pub ty: SyntaxResult<AnyTogiType>,
  pub where_token: SyntaxResult<SyntaxToken>,
  pub predicate: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiRestPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiRestPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiRestPatternFields {
    TogiRestPatternFields {
      dot2_token: self.dot2_token(),
    }
  }

  pub fn dot2_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiRestPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiRestPatternFields {
  pub dot2_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiReturnClause {
  pub(crate) syntax: SyntaxNode,
}
impl TogiReturnClause {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiReturnClauseFields {
    TogiReturnClauseFields {
      return_token: self.return_token(),
      parameters: self.parameters(),
      fat_arrow_token: self.fat_arrow_token(),
      body: self.body(),
      comma_token: self.comma_token(),
    }
  }

  pub fn return_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn parameters(&self) -> SyntaxResult<TogiParameters> {
    support::required_node(&self.syntax, 1usize)
  }

  pub fn fat_arrow_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn body(&self) -> SyntaxResult<AnyTogiArmBody> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn comma_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiReturnClause {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiReturnClauseFields {
  pub return_token: SyntaxResult<SyntaxToken>,
  pub parameters: SyntaxResult<TogiParameters>,
  pub fat_arrow_token: SyntaxResult<SyntaxToken>,
  pub body: SyntaxResult<AnyTogiArmBody>,
  pub comma_token: Option<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiReturnExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiReturnExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiReturnExpressionFields {
    TogiReturnExpressionFields {
      return_token: self.return_token(),
      value: self.value(),
    }
  }

  pub fn return_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn value(&self) -> Option<AnyTogiExpression> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiReturnExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiReturnExpressionFields {
  pub return_token: SyntaxResult<SyntaxToken>,
  pub value: Option<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiReturnStatement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiReturnStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiReturnStatementFields {
    TogiReturnStatementFields {
      return_token: self.return_token(),
      value: self.value(),
    }
  }

  pub fn return_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn value(&self) -> Option<AnyTogiExpression> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiReturnStatement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiReturnStatementFields {
  pub return_token: SyntaxResult<SyntaxToken>,
  pub value: Option<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiReturnType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiReturnType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiReturnTypeFields {
    TogiReturnTypeFields {
      thin_arrow_token: self.thin_arrow_token(),
      ty: self.ty(),
    }
  }

  pub fn thin_arrow_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn ty(&self) -> SyntaxResult<AnyTogiType> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiReturnType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiReturnTypeFields {
  pub thin_arrow_token: SyntaxResult<SyntaxToken>,
  pub ty: SyntaxResult<AnyTogiType>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiSelf {
  pub(crate) syntax: SyntaxNode,
}
impl TogiSelf {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiSelfFields {
    TogiSelfFields {
      self_token: self.self_token(),
    }
  }

  pub fn self_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiSelf {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiSelfFields {
  pub self_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiShorthandRecordField {
  pub(crate) syntax: SyntaxNode,
}
impl TogiShorthandRecordField {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiShorthandRecordFieldFields {
    TogiShorthandRecordFieldFields { name: self.name() }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }
}
impl Serialize for TogiShorthandRecordField {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiShorthandRecordFieldFields {
  pub name: SyntaxResult<TogiName>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiSpreadExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiSpreadExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiSpreadExpressionFields {
    TogiSpreadExpressionFields {
      dot3_token: self.dot3_token(),
      argument: self.argument(),
    }
  }

  pub fn dot3_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn argument(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiSpreadExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiSpreadExpressionFields {
  pub dot3_token: SyntaxResult<SyntaxToken>,
  pub argument: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiStringLiteralExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiStringLiteralExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiStringLiteralExpressionFields {
    TogiStringLiteralExpressionFields {
      value_token: self.value_token(),
    }
  }

  pub fn value_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiStringLiteralExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiStringLiteralExpressionFields {
  pub value_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiStructDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiStructDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiStructDeclarationFields {
    TogiStructDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      struct_token: self.struct_token(),
      name: self.name(),
      type_parameters: self.type_parameters(),
      fields: self.fields(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn struct_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn type_parameters(&self) -> Option<TogiTypeParameters> {
    support::node(&self.syntax, 4usize)
  }

  pub fn fields(&self) -> Option<TogiStructFields> {
    support::node(&self.syntax, 5usize)
  }
}
impl Serialize for TogiStructDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiStructDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: Option<SyntaxToken>,
  pub struct_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub type_parameters: Option<TogiTypeParameters>,
  pub fields: Option<TogiStructFields>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiStructFields {
  pub(crate) syntax: SyntaxNode,
}
impl TogiStructFields {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiStructFieldsFields {
    TogiStructFieldsFields {
      l_curly_token: self.l_curly_token(),
      l_paren_token: self.l_paren_token(),
      fields: self.fields(),
      r_curly_token: self.r_curly_token(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn fields(&self) -> TogiFieldList {
    support::list(&self.syntax, 2usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiStructFields {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiStructFieldsFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub fields: TogiFieldList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTaggedTemplateExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTaggedTemplateExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTaggedTemplateExpressionFields {
    TogiTaggedTemplateExpressionFields {
      tag: self.tag(),
      template: self.template(),
    }
  }

  pub fn tag(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn template(&self) -> SyntaxResult<TogiTemplateExpression> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiTaggedTemplateExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTaggedTemplateExpressionFields {
  pub tag: SyntaxResult<AnyTogiExpression>,
  pub template: SyntaxResult<TogiTemplateExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTemplateElement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTemplateElement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTemplateElementFields {
    TogiTemplateElementFields {
      expression: self.expression(),
      chunk: self.chunk(),
    }
  }

  pub fn expression(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn chunk(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }
}
impl Serialize for TogiTemplateElement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTemplateElementFields {
  pub expression: SyntaxResult<AnyTogiExpression>,
  pub chunk: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTemplateExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTemplateExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTemplateExpressionFields {
    TogiTemplateExpressionFields {
      head: self.head(),
      elements: self.elements(),
    }
  }

  pub fn head(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn elements(&self) -> TogiTemplateElementList {
    support::list(&self.syntax, 1usize)
  }
}
impl Serialize for TogiTemplateExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTemplateExpressionFields {
  pub head: SyntaxResult<SyntaxToken>,
  pub elements: TogiTemplateElementList,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTryExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTryExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTryExpressionFields {
    TogiTryExpressionFields {
      argument: self.argument(),
      dot_token: self.dot_token(),
      try_token: self.try_token(),
    }
  }

  pub fn argument(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn dot_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn try_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiTryExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTryExpressionFields {
  pub argument: SyntaxResult<AnyTogiExpression>,
  pub dot_token: SyntaxResult<SyntaxToken>,
  pub try_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTupleExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTupleExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTupleExpressionFields {
    TogiTupleExpressionFields {
      l_paren_token: self.l_paren_token(),
      elements: self.elements(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn elements(&self) -> TogiTupleElementList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiTupleExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTupleExpressionFields {
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub elements: TogiTupleElementList,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTuplePattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTuplePattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTuplePatternFields {
    TogiTuplePatternFields {
      l_paren_token: self.l_paren_token(),
      elements: self.elements(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn elements(&self) -> TogiPatternList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiTuplePattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTuplePatternFields {
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub elements: TogiPatternList,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTupleType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTupleType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTupleTypeFields {
    TogiTupleTypeFields {
      l_paren_token: self.l_paren_token(),
      elements: self.elements(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn elements(&self) -> TogiTupleTypeElementList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiTupleType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTupleTypeFields {
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub elements: TogiTupleTypeElementList,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTurbofish {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTurbofish {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTurbofishFields {
    TogiTurbofishFields {
      colon2_token: self.colon2_token(),
      arguments: self.arguments(),
    }
  }

  pub fn colon2_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn arguments(&self) -> SyntaxResult<TogiTypeArguments> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiTurbofish {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTurbofishFields {
  pub colon2_token: SyntaxResult<SyntaxToken>,
  pub arguments: SyntaxResult<TogiTypeArguments>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTypeAliasDeclaration {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTypeAliasDeclaration {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTypeAliasDeclarationFields {
    TogiTypeAliasDeclarationFields {
      attributes: self.attributes(),
      export_token: self.export_token(),
      type_token: self.type_token(),
      name: self.name(),
      type_parameters: self.type_parameters(),
      eq_token: self.eq_token(),
      ty: self.ty(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn export_token(&self) -> Option<SyntaxToken> {
    support::token(&self.syntax, 1usize)
  }

  pub fn type_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 3usize)
  }

  pub fn type_parameters(&self) -> Option<TogiTypeParameters> {
    support::node(&self.syntax, 4usize)
  }

  pub fn eq_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 5usize)
  }

  pub fn ty(&self) -> SyntaxResult<AnyTogiType> {
    support::required_node(&self.syntax, 6usize)
  }
}
impl Serialize for TogiTypeAliasDeclaration {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTypeAliasDeclarationFields {
  pub attributes: Option<TogiAttributes>,
  pub export_token: Option<SyntaxToken>,
  pub type_token: SyntaxResult<SyntaxToken>,
  pub name: SyntaxResult<TogiName>,
  pub type_parameters: Option<TogiTypeParameters>,
  pub eq_token: SyntaxResult<SyntaxToken>,
  pub ty: SyntaxResult<AnyTogiType>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTypeAnnotation {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTypeAnnotation {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTypeAnnotationFields {
    TogiTypeAnnotationFields {
      colon_token: self.colon_token(),
      ty: self.ty(),
    }
  }

  pub fn colon_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn ty(&self) -> SyntaxResult<AnyTogiType> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiTypeAnnotation {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTypeAnnotationFields {
  pub colon_token: SyntaxResult<SyntaxToken>,
  pub ty: SyntaxResult<AnyTogiType>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTypeArguments {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTypeArguments {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTypeArgumentsFields {
    TogiTypeArgumentsFields {
      l_angle_token: self.l_angle_token(),
      items: self.items(),
      r_angle_token: self.r_angle_token(),
    }
  }

  pub fn l_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn items(&self) -> TogiTypeArgumentList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiTypeArguments {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTypeArgumentsFields {
  pub l_angle_token: SyntaxResult<SyntaxToken>,
  pub items: TogiTypeArgumentList,
  pub r_angle_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTypeBounds {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTypeBounds {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTypeBoundsFields {
    TogiTypeBoundsFields {
      colon_token: self.colon_token(),
      bounds: self.bounds(),
    }
  }

  pub fn colon_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn bounds(&self) -> TogiTypeBoundList {
    support::list(&self.syntax, 1usize)
  }
}
impl Serialize for TogiTypeBounds {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTypeBoundsFields {
  pub colon_token: SyntaxResult<SyntaxToken>,
  pub bounds: TogiTypeBoundList,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiTypeParameters {
  pub(crate) syntax: SyntaxNode,
}
impl TogiTypeParameters {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiTypeParametersFields {
    TogiTypeParametersFields {
      l_angle_token: self.l_angle_token(),
      parameters: self.parameters(),
      r_angle_token: self.r_angle_token(),
    }
  }

  pub fn l_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn parameters(&self) -> TogiGenericParameterList {
    support::list(&self.syntax, 1usize)
  }

  pub fn r_angle_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 2usize)
  }
}
impl Serialize for TogiTypeParameters {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiTypeParametersFields {
  pub l_angle_token: SyntaxResult<SyntaxToken>,
  pub parameters: TogiGenericParameterList,
  pub r_angle_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiUnaryExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiUnaryExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiUnaryExpressionFields {
    TogiUnaryExpressionFields {
      operator: self.operator(),
      argument: self.argument(),
    }
  }

  pub fn operator(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn argument(&self) -> SyntaxResult<AnyTogiExpression> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiUnaryExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiUnaryExpressionFields {
  pub operator: SyntaxResult<SyntaxToken>,
  pub argument: SyntaxResult<AnyTogiExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiUnionType {
  pub(crate) syntax: SyntaxNode,
}
impl TogiUnionType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiUnionTypeFields {
    TogiUnionTypeFields {
      types: self.types(),
    }
  }

  pub fn types(&self) -> TogiUnionTypeList {
    support::list(&self.syntax, 0usize)
  }
}
impl Serialize for TogiUnionType {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiUnionTypeFields {
  pub types: TogiUnionTypeList,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiUnsafeExpression {
  pub(crate) syntax: SyntaxNode,
}
impl TogiUnsafeExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiUnsafeExpressionFields {
    TogiUnsafeExpressionFields {
      unsafe_token: self.unsafe_token(),
      body: self.body(),
    }
  }

  pub fn unsafe_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn body(&self) -> SyntaxResult<TogiBlockExpression> {
    support::required_node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiUnsafeExpression {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiUnsafeExpressionFields {
  pub unsafe_token: SyntaxResult<SyntaxToken>,
  pub body: SyntaxResult<TogiBlockExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiVariantFields {
  pub(crate) syntax: SyntaxNode,
}
impl TogiVariantFields {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiVariantFieldsFields {
    TogiVariantFieldsFields {
      l_curly_token: self.l_curly_token(),
      l_paren_token: self.l_paren_token(),
      fields: self.fields(),
      r_curly_token: self.r_curly_token(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn fields(&self) -> TogiFieldList {
    support::list(&self.syntax, 2usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiVariantFields {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiVariantFieldsFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub fields: TogiFieldList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiVariantPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiVariantPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiVariantPatternFields {
    TogiVariantPatternFields {
      segments: self.segments(),
      arguments: self.arguments(),
    }
  }

  pub fn segments(&self) -> TogiPathSegmentList {
    support::list(&self.syntax, 0usize)
  }

  pub fn arguments(&self) -> Option<TogiVariantPatternArguments> {
    support::node(&self.syntax, 1usize)
  }
}
impl Serialize for TogiVariantPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiVariantPatternFields {
  pub segments: TogiPathSegmentList,
  pub arguments: Option<TogiVariantPatternArguments>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiVariantPatternArguments {
  pub(crate) syntax: SyntaxNode,
}
impl TogiVariantPatternArguments {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiVariantPatternArgumentsFields {
    TogiVariantPatternArgumentsFields {
      l_curly_token: self.l_curly_token(),
      l_paren_token: self.l_paren_token(),
      fields: self.fields(),
      r_curly_token: self.r_curly_token(),
      r_paren_token: self.r_paren_token(),
    }
  }

  pub fn l_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }

  pub fn l_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn fields(&self) -> TogiVariantPatternFieldList {
    support::list(&self.syntax, 2usize)
  }

  pub fn r_curly_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 3usize)
  }

  pub fn r_paren_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 4usize)
  }
}
impl Serialize for TogiVariantPatternArguments {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiVariantPatternArgumentsFields {
  pub l_curly_token: SyntaxResult<SyntaxToken>,
  pub l_paren_token: SyntaxResult<SyntaxToken>,
  pub fields: TogiVariantPatternFieldList,
  pub r_curly_token: SyntaxResult<SyntaxToken>,
  pub r_paren_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiVariantPatternField {
  pub(crate) syntax: SyntaxNode,
}
impl TogiVariantPatternField {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiVariantPatternFieldFields {
    TogiVariantPatternFieldFields {
      name: self.name(),
      colon_token: self.colon_token(),
      pattern: self.pattern(),
    }
  }

  pub fn name(&self) -> SyntaxResult<TogiName> {
    support::required_node(&self.syntax, 0usize)
  }

  pub fn colon_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn pattern(&self) -> SyntaxResult<AnyTogiPattern> {
    support::required_node(&self.syntax, 2usize)
  }
}
impl Serialize for TogiVariantPatternField {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiVariantPatternFieldFields {
  pub name: SyntaxResult<TogiName>,
  pub colon_token: SyntaxResult<SyntaxToken>,
  pub pattern: SyntaxResult<AnyTogiPattern>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiWhileStatement {
  pub(crate) syntax: SyntaxNode,
}
impl TogiWhileStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiWhileStatementFields {
    TogiWhileStatementFields {
      attributes: self.attributes(),
      while_token: self.while_token(),
      condition: self.condition(),
      body: self.body(),
    }
  }

  pub fn attributes(&self) -> Option<TogiAttributes> {
    support::node(&self.syntax, 0usize)
  }

  pub fn while_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 1usize)
  }

  pub fn condition(&self) -> SyntaxResult<AnyTogiIfCondition> {
    support::required_node(&self.syntax, 2usize)
  }

  pub fn body(&self) -> SyntaxResult<TogiBlockExpression> {
    support::required_node(&self.syntax, 3usize)
  }
}
impl Serialize for TogiWhileStatement {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiWhileStatementFields {
  pub attributes: Option<TogiAttributes>,
  pub while_token: SyntaxResult<SyntaxToken>,
  pub condition: SyntaxResult<AnyTogiIfCondition>,
  pub body: SyntaxResult<TogiBlockExpression>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TogiWildcardPattern {
  pub(crate) syntax: SyntaxNode,
}
impl TogiWildcardPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn as_fields(&self) -> TogiWildcardPatternFields {
    TogiWildcardPatternFields {
      value_token: self.value_token(),
    }
  }

  pub fn value_token(&self) -> SyntaxResult<SyntaxToken> {
    support::required_token(&self.syntax, 0usize)
  }
}
impl Serialize for TogiWildcardPattern {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.as_fields().serialize(serializer)
  }
}
#[derive(Serialize)]
pub struct TogiWildcardPatternFields {
  pub value_token: SyntaxResult<SyntaxToken>,
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiArgument {
  AnyTogiExpression(AnyTogiExpression),
  TogiNamedArgument(TogiNamedArgument),
}
impl AnyTogiArgument {
  pub fn as_any_togi_expression(&self) -> Option<&AnyTogiExpression> {
    match &self {
      AnyTogiArgument::AnyTogiExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_named_argument(&self) -> Option<&TogiNamedArgument> {
    match &self {
      AnyTogiArgument::TogiNamedArgument(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiArmBody {
  AnyTogiExpression(AnyTogiExpression),
  TogiBlockExpression(TogiBlockExpression),
}
impl AnyTogiArmBody {
  pub fn as_any_togi_expression(&self) -> Option<&AnyTogiExpression> {
    match &self {
      AnyTogiArmBody::AnyTogiExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_block_expression(&self) -> Option<&TogiBlockExpression> {
    match &self {
      AnyTogiArmBody::TogiBlockExpression(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiArrayPatternElement {
  AnyTogiPattern(AnyTogiPattern),
  TogiArrayRestPattern(TogiArrayRestPattern),
}
impl AnyTogiArrayPatternElement {
  pub fn as_any_togi_pattern(&self) -> Option<&AnyTogiPattern> {
    match &self {
      AnyTogiArrayPatternElement::AnyTogiPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_array_rest_pattern(&self) -> Option<&TogiArrayRestPattern> {
    match &self {
      AnyTogiArrayPatternElement::TogiArrayRestPattern(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiAttributeArgument {
  AnyTogiExpression(AnyTogiExpression),
  TogiAttributeAssignment(TogiAttributeAssignment),
}
impl AnyTogiAttributeArgument {
  pub fn as_any_togi_expression(&self) -> Option<&AnyTogiExpression> {
    match &self {
      AnyTogiAttributeArgument::AnyTogiExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_attribute_assignment(&self) -> Option<&TogiAttributeAssignment> {
    match &self {
      AnyTogiAttributeArgument::TogiAttributeAssignment(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiClosureParameters {
  TogiParameter(TogiParameter),
  TogiParameters(TogiParameters),
}
impl AnyTogiClosureParameters {
  pub fn as_togi_parameter(&self) -> Option<&TogiParameter> {
    match &self {
      AnyTogiClosureParameters::TogiParameter(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_parameters(&self) -> Option<&TogiParameters> {
    match &self {
      AnyTogiClosureParameters::TogiParameters(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiEffectOperation {
  TogiEffectCtlOperation(TogiEffectCtlOperation),
  TogiEffectFnOperation(TogiEffectFnOperation),
}
impl AnyTogiEffectOperation {
  pub fn as_togi_effect_ctl_operation(&self) -> Option<&TogiEffectCtlOperation> {
    match &self {
      AnyTogiEffectOperation::TogiEffectCtlOperation(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_effect_fn_operation(&self) -> Option<&TogiEffectFnOperation> {
    match &self {
      AnyTogiEffectOperation::TogiEffectFnOperation(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiEffectTerm {
  TogiEffect(TogiEffect),
  TogiEffectSum(TogiEffectSum),
}
impl AnyTogiEffectTerm {
  pub fn as_togi_effect(&self) -> Option<&TogiEffect> {
    match &self {
      AnyTogiEffectTerm::TogiEffect(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_effect_sum(&self) -> Option<&TogiEffectSum> {
    match &self {
      AnyTogiEffectTerm::TogiEffectSum(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiElseBody {
  TogiBlockExpression(TogiBlockExpression),
  TogiIfExpression(TogiIfExpression),
}
impl AnyTogiElseBody {
  pub fn as_togi_block_expression(&self) -> Option<&TogiBlockExpression> {
    match &self {
      AnyTogiElseBody::TogiBlockExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_if_expression(&self) -> Option<&TogiIfExpression> {
    match &self {
      AnyTogiElseBody::TogiIfExpression(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiExpression {
  TogiArrayExpression(TogiArrayExpression),
  TogiAwaitExpression(TogiAwaitExpression),
  TogiBinaryExpression(TogiBinaryExpression),
  TogiBogusExpression(TogiBogusExpression),
  TogiBooleanLiteralExpression(TogiBooleanLiteralExpression),
  TogiBreakExpression(TogiBreakExpression),
  TogiCallExpression(TogiCallExpression),
  TogiCastExpression(TogiCastExpression),
  TogiClosureExpression(TogiClosureExpression),
  TogiComposeExpression(TogiComposeExpression),
  TogiContinueExpression(TogiContinueExpression),
  TogiFnClosureExpression(TogiFnClosureExpression),
  TogiHandleExpression(TogiHandleExpression),
  TogiIfExpression(TogiIfExpression),
  TogiImportMetaExpression(TogiImportMetaExpression),
  TogiIndexExpression(TogiIndexExpression),
  TogiJsxElementExpression(TogiJsxElementExpression),
  TogiJsxFragmentExpression(TogiJsxFragmentExpression),
  TogiJsxSelfClosingElementExpression(TogiJsxSelfClosingElementExpression),
  TogiMatchExpression(TogiMatchExpression),
  TogiMemberExpression(TogiMemberExpression),
  TogiNewExpression(TogiNewExpression),
  TogiNumberLiteralExpression(TogiNumberLiteralExpression),
  TogiParenthesizedExpression(TogiParenthesizedExpression),
  TogiPathExpression(TogiPathExpression),
  TogiPipeClosureExpression(TogiPipeClosureExpression),
  TogiPipeExpression(TogiPipeExpression),
  TogiPropagateExpression(TogiPropagateExpression),
  TogiRangeExpression(TogiRangeExpression),
  TogiRecordExpression(TogiRecordExpression),
  TogiReturnExpression(TogiReturnExpression),
  TogiSpreadExpression(TogiSpreadExpression),
  TogiStringLiteralExpression(TogiStringLiteralExpression),
  TogiTaggedTemplateExpression(TogiTaggedTemplateExpression),
  TogiTemplateExpression(TogiTemplateExpression),
  TogiTryExpression(TogiTryExpression),
  TogiTupleExpression(TogiTupleExpression),
  TogiUnaryExpression(TogiUnaryExpression),
  TogiUnsafeExpression(TogiUnsafeExpression),
}
impl AnyTogiExpression {
  pub fn as_togi_array_expression(&self) -> Option<&TogiArrayExpression> {
    match &self {
      AnyTogiExpression::TogiArrayExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_await_expression(&self) -> Option<&TogiAwaitExpression> {
    match &self {
      AnyTogiExpression::TogiAwaitExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_binary_expression(&self) -> Option<&TogiBinaryExpression> {
    match &self {
      AnyTogiExpression::TogiBinaryExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_bogus_expression(&self) -> Option<&TogiBogusExpression> {
    match &self {
      AnyTogiExpression::TogiBogusExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_boolean_literal_expression(&self) -> Option<&TogiBooleanLiteralExpression> {
    match &self {
      AnyTogiExpression::TogiBooleanLiteralExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_break_expression(&self) -> Option<&TogiBreakExpression> {
    match &self {
      AnyTogiExpression::TogiBreakExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_call_expression(&self) -> Option<&TogiCallExpression> {
    match &self {
      AnyTogiExpression::TogiCallExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_cast_expression(&self) -> Option<&TogiCastExpression> {
    match &self {
      AnyTogiExpression::TogiCastExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_closure_expression(&self) -> Option<&TogiClosureExpression> {
    match &self {
      AnyTogiExpression::TogiClosureExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_compose_expression(&self) -> Option<&TogiComposeExpression> {
    match &self {
      AnyTogiExpression::TogiComposeExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_continue_expression(&self) -> Option<&TogiContinueExpression> {
    match &self {
      AnyTogiExpression::TogiContinueExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_fn_closure_expression(&self) -> Option<&TogiFnClosureExpression> {
    match &self {
      AnyTogiExpression::TogiFnClosureExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_handle_expression(&self) -> Option<&TogiHandleExpression> {
    match &self {
      AnyTogiExpression::TogiHandleExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_if_expression(&self) -> Option<&TogiIfExpression> {
    match &self {
      AnyTogiExpression::TogiIfExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_import_meta_expression(&self) -> Option<&TogiImportMetaExpression> {
    match &self {
      AnyTogiExpression::TogiImportMetaExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_index_expression(&self) -> Option<&TogiIndexExpression> {
    match &self {
      AnyTogiExpression::TogiIndexExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_element_expression(&self) -> Option<&TogiJsxElementExpression> {
    match &self {
      AnyTogiExpression::TogiJsxElementExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_fragment_expression(&self) -> Option<&TogiJsxFragmentExpression> {
    match &self {
      AnyTogiExpression::TogiJsxFragmentExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_self_closing_element_expression(
    &self,
  ) -> Option<&TogiJsxSelfClosingElementExpression> {
    match &self {
      AnyTogiExpression::TogiJsxSelfClosingElementExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_match_expression(&self) -> Option<&TogiMatchExpression> {
    match &self {
      AnyTogiExpression::TogiMatchExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_member_expression(&self) -> Option<&TogiMemberExpression> {
    match &self {
      AnyTogiExpression::TogiMemberExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_new_expression(&self) -> Option<&TogiNewExpression> {
    match &self {
      AnyTogiExpression::TogiNewExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_number_literal_expression(&self) -> Option<&TogiNumberLiteralExpression> {
    match &self {
      AnyTogiExpression::TogiNumberLiteralExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_parenthesized_expression(&self) -> Option<&TogiParenthesizedExpression> {
    match &self {
      AnyTogiExpression::TogiParenthesizedExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_path_expression(&self) -> Option<&TogiPathExpression> {
    match &self {
      AnyTogiExpression::TogiPathExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_pipe_closure_expression(&self) -> Option<&TogiPipeClosureExpression> {
    match &self {
      AnyTogiExpression::TogiPipeClosureExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_pipe_expression(&self) -> Option<&TogiPipeExpression> {
    match &self {
      AnyTogiExpression::TogiPipeExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_propagate_expression(&self) -> Option<&TogiPropagateExpression> {
    match &self {
      AnyTogiExpression::TogiPropagateExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_range_expression(&self) -> Option<&TogiRangeExpression> {
    match &self {
      AnyTogiExpression::TogiRangeExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_record_expression(&self) -> Option<&TogiRecordExpression> {
    match &self {
      AnyTogiExpression::TogiRecordExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_return_expression(&self) -> Option<&TogiReturnExpression> {
    match &self {
      AnyTogiExpression::TogiReturnExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_spread_expression(&self) -> Option<&TogiSpreadExpression> {
    match &self {
      AnyTogiExpression::TogiSpreadExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_string_literal_expression(&self) -> Option<&TogiStringLiteralExpression> {
    match &self {
      AnyTogiExpression::TogiStringLiteralExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_tagged_template_expression(&self) -> Option<&TogiTaggedTemplateExpression> {
    match &self {
      AnyTogiExpression::TogiTaggedTemplateExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_template_expression(&self) -> Option<&TogiTemplateExpression> {
    match &self {
      AnyTogiExpression::TogiTemplateExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_try_expression(&self) -> Option<&TogiTryExpression> {
    match &self {
      AnyTogiExpression::TogiTryExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_tuple_expression(&self) -> Option<&TogiTupleExpression> {
    match &self {
      AnyTogiExpression::TogiTupleExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_unary_expression(&self) -> Option<&TogiUnaryExpression> {
    match &self {
      AnyTogiExpression::TogiUnaryExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_unsafe_expression(&self) -> Option<&TogiUnsafeExpression> {
    match &self {
      AnyTogiExpression::TogiUnsafeExpression(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiFunctionBody {
  TogiBlockExpression(TogiBlockExpression),
  TogiExpressionBody(TogiExpressionBody),
}
impl AnyTogiFunctionBody {
  pub fn as_togi_block_expression(&self) -> Option<&TogiBlockExpression> {
    match &self {
      AnyTogiFunctionBody::TogiBlockExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_expression_body(&self) -> Option<&TogiExpressionBody> {
    match &self {
      AnyTogiFunctionBody::TogiExpressionBody(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiHandleSubject {
  AnyTogiExpression(AnyTogiExpression),
  TogiBlockExpression(TogiBlockExpression),
}
impl AnyTogiHandleSubject {
  pub fn as_any_togi_expression(&self) -> Option<&AnyTogiExpression> {
    match &self {
      AnyTogiHandleSubject::AnyTogiExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_block_expression(&self) -> Option<&TogiBlockExpression> {
    match &self {
      AnyTogiHandleSubject::TogiBlockExpression(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiHandlerClause {
  TogiOperationClause(TogiOperationClause),
  TogiReturnClause(TogiReturnClause),
}
impl AnyTogiHandlerClause {
  pub fn as_togi_operation_clause(&self) -> Option<&TogiOperationClause> {
    match &self {
      AnyTogiHandlerClause::TogiOperationClause(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_return_clause(&self) -> Option<&TogiReturnClause> {
    match &self {
      AnyTogiHandlerClause::TogiReturnClause(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiIfCondition {
  TogiExpressionCondition(TogiExpressionCondition),
  TogiLetCondition(TogiLetCondition),
}
impl AnyTogiIfCondition {
  pub fn as_togi_expression_condition(&self) -> Option<&TogiExpressionCondition> {
    match &self {
      AnyTogiIfCondition::TogiExpressionCondition(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_let_condition(&self) -> Option<&TogiLetCondition> {
    match &self {
      AnyTogiIfCondition::TogiLetCondition(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiImportSpecifiers {
  TogiNamedImports(TogiNamedImports),
  TogiNamespaceSpecifier(TogiNamespaceSpecifier),
}
impl AnyTogiImportSpecifiers {
  pub fn as_togi_named_imports(&self) -> Option<&TogiNamedImports> {
    match &self {
      AnyTogiImportSpecifiers::TogiNamedImports(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_namespace_specifier(&self) -> Option<&TogiNamespaceSpecifier> {
    match &self {
      AnyTogiImportSpecifiers::TogiNamespaceSpecifier(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiItem {
  TogiAssignmentStatement(TogiAssignmentStatement),
  TogiBogusItem(TogiBogusItem),
  TogiBreakStatement(TogiBreakStatement),
  TogiContinueStatement(TogiContinueStatement),
  TogiEffectAliasDeclaration(TogiEffectAliasDeclaration),
  TogiEffectDeclaration(TogiEffectDeclaration),
  TogiEnumDeclaration(TogiEnumDeclaration),
  TogiExportAllDeclaration(TogiExportAllDeclaration),
  TogiExportDefaultDeclaration(TogiExportDefaultDeclaration),
  TogiExportNamedDeclaration(TogiExportNamedDeclaration),
  TogiExpressionStatement(TogiExpressionStatement),
  TogiFnDeclaration(TogiFnDeclaration),
  TogiForStatement(TogiForStatement),
  TogiImportDeclaration(TogiImportDeclaration),
  TogiLetStatement(TogiLetStatement),
  TogiReturnStatement(TogiReturnStatement),
  TogiStructDeclaration(TogiStructDeclaration),
  TogiTypeAliasDeclaration(TogiTypeAliasDeclaration),
  TogiWhileStatement(TogiWhileStatement),
}
impl AnyTogiItem {
  pub fn as_togi_assignment_statement(&self) -> Option<&TogiAssignmentStatement> {
    match &self {
      AnyTogiItem::TogiAssignmentStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_bogus_item(&self) -> Option<&TogiBogusItem> {
    match &self {
      AnyTogiItem::TogiBogusItem(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_break_statement(&self) -> Option<&TogiBreakStatement> {
    match &self {
      AnyTogiItem::TogiBreakStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_continue_statement(&self) -> Option<&TogiContinueStatement> {
    match &self {
      AnyTogiItem::TogiContinueStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_effect_alias_declaration(&self) -> Option<&TogiEffectAliasDeclaration> {
    match &self {
      AnyTogiItem::TogiEffectAliasDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_effect_declaration(&self) -> Option<&TogiEffectDeclaration> {
    match &self {
      AnyTogiItem::TogiEffectDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_enum_declaration(&self) -> Option<&TogiEnumDeclaration> {
    match &self {
      AnyTogiItem::TogiEnumDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_export_all_declaration(&self) -> Option<&TogiExportAllDeclaration> {
    match &self {
      AnyTogiItem::TogiExportAllDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_export_default_declaration(&self) -> Option<&TogiExportDefaultDeclaration> {
    match &self {
      AnyTogiItem::TogiExportDefaultDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_export_named_declaration(&self) -> Option<&TogiExportNamedDeclaration> {
    match &self {
      AnyTogiItem::TogiExportNamedDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_expression_statement(&self) -> Option<&TogiExpressionStatement> {
    match &self {
      AnyTogiItem::TogiExpressionStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_fn_declaration(&self) -> Option<&TogiFnDeclaration> {
    match &self {
      AnyTogiItem::TogiFnDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_for_statement(&self) -> Option<&TogiForStatement> {
    match &self {
      AnyTogiItem::TogiForStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_import_declaration(&self) -> Option<&TogiImportDeclaration> {
    match &self {
      AnyTogiItem::TogiImportDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_let_statement(&self) -> Option<&TogiLetStatement> {
    match &self {
      AnyTogiItem::TogiLetStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_return_statement(&self) -> Option<&TogiReturnStatement> {
    match &self {
      AnyTogiItem::TogiReturnStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_struct_declaration(&self) -> Option<&TogiStructDeclaration> {
    match &self {
      AnyTogiItem::TogiStructDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_type_alias_declaration(&self) -> Option<&TogiTypeAliasDeclaration> {
    match &self {
      AnyTogiItem::TogiTypeAliasDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_while_statement(&self) -> Option<&TogiWhileStatement> {
    match &self {
      AnyTogiItem::TogiWhileStatement(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiJsxAttribute {
  TogiJsxAttribute(TogiJsxAttribute),
  TogiJsxSpreadAttribute(TogiJsxSpreadAttribute),
}
impl AnyTogiJsxAttribute {
  pub fn as_togi_jsx_attribute(&self) -> Option<&TogiJsxAttribute> {
    match &self {
      AnyTogiJsxAttribute::TogiJsxAttribute(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_spread_attribute(&self) -> Option<&TogiJsxSpreadAttribute> {
    match &self {
      AnyTogiJsxAttribute::TogiJsxSpreadAttribute(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiJsxAttributeValue {
  TogiJsxElementExpression(TogiJsxElementExpression),
  TogiJsxExpressionAttributeValue(TogiJsxExpressionAttributeValue),
  TogiJsxFragmentExpression(TogiJsxFragmentExpression),
  TogiJsxSelfClosingElementExpression(TogiJsxSelfClosingElementExpression),
  TogiJsxString(TogiJsxString),
  TogiStringLiteralExpression(TogiStringLiteralExpression),
  TogiTemplateExpression(TogiTemplateExpression),
}
impl AnyTogiJsxAttributeValue {
  pub fn as_togi_jsx_element_expression(&self) -> Option<&TogiJsxElementExpression> {
    match &self {
      AnyTogiJsxAttributeValue::TogiJsxElementExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_expression_attribute_value(&self) -> Option<&TogiJsxExpressionAttributeValue> {
    match &self {
      AnyTogiJsxAttributeValue::TogiJsxExpressionAttributeValue(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_fragment_expression(&self) -> Option<&TogiJsxFragmentExpression> {
    match &self {
      AnyTogiJsxAttributeValue::TogiJsxFragmentExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_self_closing_element_expression(
    &self,
  ) -> Option<&TogiJsxSelfClosingElementExpression> {
    match &self {
      AnyTogiJsxAttributeValue::TogiJsxSelfClosingElementExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_string(&self) -> Option<&TogiJsxString> {
    match &self {
      AnyTogiJsxAttributeValue::TogiJsxString(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_string_literal_expression(&self) -> Option<&TogiStringLiteralExpression> {
    match &self {
      AnyTogiJsxAttributeValue::TogiStringLiteralExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_template_expression(&self) -> Option<&TogiTemplateExpression> {
    match &self {
      AnyTogiJsxAttributeValue::TogiTemplateExpression(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiJsxChild {
  TogiJsxElementExpression(TogiJsxElementExpression),
  TogiJsxExpressionChild(TogiJsxExpressionChild),
  TogiJsxFragmentExpression(TogiJsxFragmentExpression),
  TogiJsxSelfClosingElementExpression(TogiJsxSelfClosingElementExpression),
  TogiJsxText(TogiJsxText),
}
impl AnyTogiJsxChild {
  pub fn as_togi_jsx_element_expression(&self) -> Option<&TogiJsxElementExpression> {
    match &self {
      AnyTogiJsxChild::TogiJsxElementExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_expression_child(&self) -> Option<&TogiJsxExpressionChild> {
    match &self {
      AnyTogiJsxChild::TogiJsxExpressionChild(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_fragment_expression(&self) -> Option<&TogiJsxFragmentExpression> {
    match &self {
      AnyTogiJsxChild::TogiJsxFragmentExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_self_closing_element_expression(
    &self,
  ) -> Option<&TogiJsxSelfClosingElementExpression> {
    match &self {
      AnyTogiJsxChild::TogiJsxSelfClosingElementExpression(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_text(&self) -> Option<&TogiJsxText> {
    match &self {
      AnyTogiJsxChild::TogiJsxText(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiJsxTagName {
  TogiJsxMemberName(TogiJsxMemberName),
  TogiJsxName(TogiJsxName),
  TogiJsxNamespaceName(TogiJsxNamespaceName),
}
impl AnyTogiJsxTagName {
  pub fn as_togi_jsx_member_name(&self) -> Option<&TogiJsxMemberName> {
    match &self {
      AnyTogiJsxTagName::TogiJsxMemberName(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_name(&self) -> Option<&TogiJsxName> {
    match &self {
      AnyTogiJsxTagName::TogiJsxName(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_jsx_namespace_name(&self) -> Option<&TogiJsxNamespaceName> {
    match &self {
      AnyTogiJsxTagName::TogiJsxNamespaceName(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiMatchArm {
  TogiBogusMatchArm(TogiBogusMatchArm),
  TogiMatchArm(TogiMatchArm),
}
impl AnyTogiMatchArm {
  pub fn as_togi_bogus_match_arm(&self) -> Option<&TogiBogusMatchArm> {
    match &self {
      AnyTogiMatchArm::TogiBogusMatchArm(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_match_arm(&self) -> Option<&TogiMatchArm> {
    match &self {
      AnyTogiMatchArm::TogiMatchArm(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiMethodReceiverTypeArgument {
  AnyTogiType(AnyTogiType),
  TogiGenericParameter(TogiGenericParameter),
}
impl AnyTogiMethodReceiverTypeArgument {
  pub fn as_any_togi_type(&self) -> Option<&AnyTogiType> {
    match &self {
      AnyTogiMethodReceiverTypeArgument::AnyTogiType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_generic_parameter(&self) -> Option<&TogiGenericParameter> {
    match &self {
      AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiPathSegment {
  TogiName(TogiName),
  TogiSelf(TogiSelf),
}
impl AnyTogiPathSegment {
  pub fn as_togi_name(&self) -> Option<&TogiName> {
    match &self {
      AnyTogiPathSegment::TogiName(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_self(&self) -> Option<&TogiSelf> {
    match &self {
      AnyTogiPathSegment::TogiSelf(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiPattern {
  TogiArrayPattern(TogiArrayPattern),
  TogiBogusPattern(TogiBogusPattern),
  TogiIdentifierPattern(TogiIdentifierPattern),
  TogiLiteralPattern(TogiLiteralPattern),
  TogiOrPattern(TogiOrPattern),
  TogiRangePattern(TogiRangePattern),
  TogiRecordPattern(TogiRecordPattern),
  TogiRestPattern(TogiRestPattern),
  TogiTuplePattern(TogiTuplePattern),
  TogiVariantPattern(TogiVariantPattern),
  TogiWildcardPattern(TogiWildcardPattern),
}
impl AnyTogiPattern {
  pub fn as_togi_array_pattern(&self) -> Option<&TogiArrayPattern> {
    match &self {
      AnyTogiPattern::TogiArrayPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_bogus_pattern(&self) -> Option<&TogiBogusPattern> {
    match &self {
      AnyTogiPattern::TogiBogusPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_identifier_pattern(&self) -> Option<&TogiIdentifierPattern> {
    match &self {
      AnyTogiPattern::TogiIdentifierPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_literal_pattern(&self) -> Option<&TogiLiteralPattern> {
    match &self {
      AnyTogiPattern::TogiLiteralPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_or_pattern(&self) -> Option<&TogiOrPattern> {
    match &self {
      AnyTogiPattern::TogiOrPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_range_pattern(&self) -> Option<&TogiRangePattern> {
    match &self {
      AnyTogiPattern::TogiRangePattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_record_pattern(&self) -> Option<&TogiRecordPattern> {
    match &self {
      AnyTogiPattern::TogiRecordPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_rest_pattern(&self) -> Option<&TogiRestPattern> {
    match &self {
      AnyTogiPattern::TogiRestPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_tuple_pattern(&self) -> Option<&TogiTuplePattern> {
    match &self {
      AnyTogiPattern::TogiTuplePattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_variant_pattern(&self) -> Option<&TogiVariantPattern> {
    match &self {
      AnyTogiPattern::TogiVariantPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_wildcard_pattern(&self) -> Option<&TogiWildcardPattern> {
    match &self {
      AnyTogiPattern::TogiWildcardPattern(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiRecordKey {
  TogiName(TogiName),
  TogiStringLiteralExpression(TogiStringLiteralExpression),
}
impl AnyTogiRecordKey {
  pub fn as_togi_name(&self) -> Option<&TogiName> {
    match &self {
      AnyTogiRecordKey::TogiName(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_string_literal_expression(&self) -> Option<&TogiStringLiteralExpression> {
    match &self {
      AnyTogiRecordKey::TogiStringLiteralExpression(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiRecordMember {
  TogiRecordField(TogiRecordField),
  TogiShorthandRecordField(TogiShorthandRecordField),
  TogiSpreadExpression(TogiSpreadExpression),
}
impl AnyTogiRecordMember {
  pub fn as_togi_record_field(&self) -> Option<&TogiRecordField> {
    match &self {
      AnyTogiRecordMember::TogiRecordField(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_shorthand_record_field(&self) -> Option<&TogiShorthandRecordField> {
    match &self {
      AnyTogiRecordMember::TogiShorthandRecordField(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_spread_expression(&self) -> Option<&TogiSpreadExpression> {
    match &self {
      AnyTogiRecordMember::TogiSpreadExpression(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiRecordPatternField {
  TogiBogusPattern(TogiBogusPattern),
  TogiIdentifierPattern(TogiIdentifierPattern),
  TogiRecordPatternField(TogiRecordPatternField),
  TogiRestPattern(TogiRestPattern),
  TogiWildcardPattern(TogiWildcardPattern),
}
impl AnyTogiRecordPatternField {
  pub fn as_togi_bogus_pattern(&self) -> Option<&TogiBogusPattern> {
    match &self {
      AnyTogiRecordPatternField::TogiBogusPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_identifier_pattern(&self) -> Option<&TogiIdentifierPattern> {
    match &self {
      AnyTogiRecordPatternField::TogiIdentifierPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_record_pattern_field(&self) -> Option<&TogiRecordPatternField> {
    match &self {
      AnyTogiRecordPatternField::TogiRecordPatternField(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_rest_pattern(&self) -> Option<&TogiRestPattern> {
    match &self {
      AnyTogiRecordPatternField::TogiRestPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_wildcard_pattern(&self) -> Option<&TogiWildcardPattern> {
    match &self {
      AnyTogiRecordPatternField::TogiWildcardPattern(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiStatement {
  TogiAssignmentStatement(TogiAssignmentStatement),
  TogiBogusStatement(TogiBogusStatement),
  TogiBreakStatement(TogiBreakStatement),
  TogiContinueStatement(TogiContinueStatement),
  TogiExpressionStatement(TogiExpressionStatement),
  TogiFnDeclaration(TogiFnDeclaration),
  TogiForStatement(TogiForStatement),
  TogiLetStatement(TogiLetStatement),
  TogiReturnStatement(TogiReturnStatement),
  TogiWhileStatement(TogiWhileStatement),
}
impl AnyTogiStatement {
  pub fn as_togi_assignment_statement(&self) -> Option<&TogiAssignmentStatement> {
    match &self {
      AnyTogiStatement::TogiAssignmentStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_bogus_statement(&self) -> Option<&TogiBogusStatement> {
    match &self {
      AnyTogiStatement::TogiBogusStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_break_statement(&self) -> Option<&TogiBreakStatement> {
    match &self {
      AnyTogiStatement::TogiBreakStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_continue_statement(&self) -> Option<&TogiContinueStatement> {
    match &self {
      AnyTogiStatement::TogiContinueStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_expression_statement(&self) -> Option<&TogiExpressionStatement> {
    match &self {
      AnyTogiStatement::TogiExpressionStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_fn_declaration(&self) -> Option<&TogiFnDeclaration> {
    match &self {
      AnyTogiStatement::TogiFnDeclaration(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_for_statement(&self) -> Option<&TogiForStatement> {
    match &self {
      AnyTogiStatement::TogiForStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_let_statement(&self) -> Option<&TogiLetStatement> {
    match &self {
      AnyTogiStatement::TogiLetStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_return_statement(&self) -> Option<&TogiReturnStatement> {
    match &self {
      AnyTogiStatement::TogiReturnStatement(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_while_statement(&self) -> Option<&TogiWhileStatement> {
    match &self {
      AnyTogiStatement::TogiWhileStatement(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiType {
  TogiBogusType(TogiBogusType),
  TogiFunctionType(TogiFunctionType),
  TogiLiteralType(TogiLiteralType),
  TogiParenthesizedType(TogiParenthesizedType),
  TogiRecordType(TogiRecordType),
  TogiReferenceType(TogiReferenceType),
  TogiRefinementType(TogiRefinementType),
  TogiTupleType(TogiTupleType),
  TogiUnionType(TogiUnionType),
}
impl AnyTogiType {
  pub fn as_togi_bogus_type(&self) -> Option<&TogiBogusType> {
    match &self {
      AnyTogiType::TogiBogusType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_function_type(&self) -> Option<&TogiFunctionType> {
    match &self {
      AnyTogiType::TogiFunctionType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_literal_type(&self) -> Option<&TogiLiteralType> {
    match &self {
      AnyTogiType::TogiLiteralType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_parenthesized_type(&self) -> Option<&TogiParenthesizedType> {
    match &self {
      AnyTogiType::TogiParenthesizedType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_record_type(&self) -> Option<&TogiRecordType> {
    match &self {
      AnyTogiType::TogiRecordType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_reference_type(&self) -> Option<&TogiReferenceType> {
    match &self {
      AnyTogiType::TogiReferenceType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_refinement_type(&self) -> Option<&TogiRefinementType> {
    match &self {
      AnyTogiType::TogiRefinementType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_tuple_type(&self) -> Option<&TogiTupleType> {
    match &self {
      AnyTogiType::TogiTupleType(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_union_type(&self) -> Option<&TogiUnionType> {
    match &self {
      AnyTogiType::TogiUnionType(item) => Some(item),
      _ => None,
    }
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub enum AnyTogiVariantPatternField {
  AnyTogiPattern(AnyTogiPattern),
  TogiVariantPatternField(TogiVariantPatternField),
}
impl AnyTogiVariantPatternField {
  pub fn as_any_togi_pattern(&self) -> Option<&AnyTogiPattern> {
    match &self {
      AnyTogiVariantPatternField::AnyTogiPattern(item) => Some(item),
      _ => None,
    }
  }

  pub fn as_togi_variant_pattern_field(&self) -> Option<&TogiVariantPatternField> {
    match &self {
      AnyTogiVariantPatternField::TogiVariantPatternField(item) => Some(item),
      _ => None,
    }
  }
}
impl AstNode for TogiArrayExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ARRAY_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ARRAY_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiArrayExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiArrayExpression")
      .field(
        "l_brack_token",
        &support::DebugSyntaxResult(self.l_brack_token()),
      )
      .field("elements", &self.elements())
      .field(
        "r_brack_token",
        &support::DebugSyntaxResult(self.r_brack_token()),
      )
      .finish()
  }
}
impl From<TogiArrayExpression> for SyntaxNode {
  fn from(n: TogiArrayExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiArrayExpression> for SyntaxElement {
  fn from(n: TogiArrayExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiArrayPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ARRAY_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ARRAY_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiArrayPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiArrayPattern")
      .field(
        "l_brack_token",
        &support::DebugSyntaxResult(self.l_brack_token()),
      )
      .field("elements", &self.elements())
      .field(
        "r_brack_token",
        &support::DebugSyntaxResult(self.r_brack_token()),
      )
      .finish()
  }
}
impl From<TogiArrayPattern> for SyntaxNode {
  fn from(n: TogiArrayPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiArrayPattern> for SyntaxElement {
  fn from(n: TogiArrayPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiArrayRestPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ARRAY_REST_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ARRAY_REST_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiArrayRestPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiArrayRestPattern")
      .field("dot2_token", &support::DebugSyntaxResult(self.dot2_token()))
      .field("pattern", &support::DebugOptionalElement(self.pattern()))
      .finish()
  }
}
impl From<TogiArrayRestPattern> for SyntaxNode {
  fn from(n: TogiArrayRestPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiArrayRestPattern> for SyntaxElement {
  fn from(n: TogiArrayRestPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiAssignmentStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ASSIGNMENT_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ASSIGNMENT_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiAssignmentStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiAssignmentStatement")
      .field("target", &support::DebugSyntaxResult(self.target()))
      .field("operator", &support::DebugSyntaxResult(self.operator()))
      .field("value", &support::DebugSyntaxResult(self.value()))
      .finish()
  }
}
impl From<TogiAssignmentStatement> for SyntaxNode {
  fn from(n: TogiAssignmentStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiAssignmentStatement> for SyntaxElement {
  fn from(n: TogiAssignmentStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiAttribute {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ATTRIBUTE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ATTRIBUTE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiAttribute {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiAttribute")
      .field("hash_token", &support::DebugSyntaxResult(self.hash_token()))
      .field(
        "l_brack_token",
        &support::DebugSyntaxResult(self.l_brack_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "arguments",
        &support::DebugOptionalElement(self.arguments()),
      )
      .field(
        "r_brack_token",
        &support::DebugSyntaxResult(self.r_brack_token()),
      )
      .finish()
  }
}
impl From<TogiAttribute> for SyntaxNode {
  fn from(n: TogiAttribute) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiAttribute> for SyntaxElement {
  fn from(n: TogiAttribute) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiAttributeArguments {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ATTRIBUTE_ARGUMENTS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ATTRIBUTE_ARGUMENTS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiAttributeArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiAttributeArguments")
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("items", &self.items())
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiAttributeArguments> for SyntaxNode {
  fn from(n: TogiAttributeArguments) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiAttributeArguments> for SyntaxElement {
  fn from(n: TogiAttributeArguments) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiAttributeAssignment {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ATTRIBUTE_ASSIGNMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ATTRIBUTE_ASSIGNMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiAttributeAssignment {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiAttributeAssignment")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "colon_token",
        &support::DebugSyntaxResult(self.colon_token()),
      )
      .field("value", &support::DebugSyntaxResult(self.value()))
      .finish()
  }
}
impl From<TogiAttributeAssignment> for SyntaxNode {
  fn from(n: TogiAttributeAssignment) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiAttributeAssignment> for SyntaxElement {
  fn from(n: TogiAttributeAssignment) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiAttributes {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ATTRIBUTES as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ATTRIBUTES
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiAttributes {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiAttributes")
      .field("items", &self.items())
      .finish()
  }
}
impl From<TogiAttributes> for SyntaxNode {
  fn from(n: TogiAttributes) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiAttributes> for SyntaxElement {
  fn from(n: TogiAttributes) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiAwaitExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_AWAIT_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_AWAIT_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiAwaitExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiAwaitExpression")
      .field("argument", &support::DebugSyntaxResult(self.argument()))
      .field("dot_token", &support::DebugSyntaxResult(self.dot_token()))
      .field(
        "await_token",
        &support::DebugSyntaxResult(self.await_token()),
      )
      .finish()
  }
}
impl From<TogiAwaitExpression> for SyntaxNode {
  fn from(n: TogiAwaitExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiAwaitExpression> for SyntaxElement {
  fn from(n: TogiAwaitExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiBinaryExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BINARY_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BINARY_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBinaryExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBinaryExpression")
      .field("left", &support::DebugSyntaxResult(self.left()))
      .field("operator", &support::DebugSyntaxResult(self.operator()))
      .field("right", &support::DebugSyntaxResult(self.right()))
      .finish()
  }
}
impl From<TogiBinaryExpression> for SyntaxNode {
  fn from(n: TogiBinaryExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBinaryExpression> for SyntaxElement {
  fn from(n: TogiBinaryExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiBlockExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BLOCK_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BLOCK_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBlockExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBlockExpression")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("statements", &self.statements())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiBlockExpression> for SyntaxNode {
  fn from(n: TogiBlockExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBlockExpression> for SyntaxElement {
  fn from(n: TogiBlockExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiBooleanLiteralExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BOOLEAN_LITERAL_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BOOLEAN_LITERAL_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBooleanLiteralExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBooleanLiteralExpression")
      .field("value", &support::DebugSyntaxResult(self.value()))
      .finish()
  }
}
impl From<TogiBooleanLiteralExpression> for SyntaxNode {
  fn from(n: TogiBooleanLiteralExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBooleanLiteralExpression> for SyntaxElement {
  fn from(n: TogiBooleanLiteralExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiBreakExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BREAK_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BREAK_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBreakExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBreakExpression")
      .field(
        "break_token",
        &support::DebugSyntaxResult(self.break_token()),
      )
      .finish()
  }
}
impl From<TogiBreakExpression> for SyntaxNode {
  fn from(n: TogiBreakExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBreakExpression> for SyntaxElement {
  fn from(n: TogiBreakExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiBreakStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BREAK_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BREAK_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBreakStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBreakStatement")
      .field(
        "break_token",
        &support::DebugSyntaxResult(self.break_token()),
      )
      .finish()
  }
}
impl From<TogiBreakStatement> for SyntaxNode {
  fn from(n: TogiBreakStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBreakStatement> for SyntaxElement {
  fn from(n: TogiBreakStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiCallArguments {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_CALL_ARGUMENTS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_CALL_ARGUMENTS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiCallArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiCallArguments")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("items", &self.items())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiCallArguments> for SyntaxNode {
  fn from(n: TogiCallArguments) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiCallArguments> for SyntaxElement {
  fn from(n: TogiCallArguments) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiCallExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_CALL_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_CALL_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiCallExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiCallExpression")
      .field("callee", &support::DebugSyntaxResult(self.callee()))
      .field("arguments", &support::DebugSyntaxResult(self.arguments()))
      .finish()
  }
}
impl From<TogiCallExpression> for SyntaxNode {
  fn from(n: TogiCallExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiCallExpression> for SyntaxElement {
  fn from(n: TogiCallExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiCastExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_CAST_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_CAST_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiCastExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiCastExpression")
      .field("argument", &support::DebugSyntaxResult(self.argument()))
      .field("as_token", &support::DebugSyntaxResult(self.as_token()))
      .field("ty", &support::DebugSyntaxResult(self.ty()))
      .finish()
  }
}
impl From<TogiCastExpression> for SyntaxNode {
  fn from(n: TogiCastExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiCastExpression> for SyntaxElement {
  fn from(n: TogiCastExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiClosureExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_CLOSURE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_CLOSURE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiClosureExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiClosureExpression")
      .field("parameters", &support::DebugSyntaxResult(self.parameters()))
      .field(
        "fat_arrow_token",
        &support::DebugSyntaxResult(self.fat_arrow_token()),
      )
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiClosureExpression> for SyntaxNode {
  fn from(n: TogiClosureExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiClosureExpression> for SyntaxElement {
  fn from(n: TogiClosureExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiComposeExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_COMPOSE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_COMPOSE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiComposeExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiComposeExpression")
      .field("left", &support::DebugSyntaxResult(self.left()))
      .field(
        "rangle2_token",
        &support::DebugSyntaxResult(self.rangle2_token()),
      )
      .field("right", &support::DebugSyntaxResult(self.right()))
      .finish()
  }
}
impl From<TogiComposeExpression> for SyntaxNode {
  fn from(n: TogiComposeExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiComposeExpression> for SyntaxElement {
  fn from(n: TogiComposeExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiContinueExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_CONTINUE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_CONTINUE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiContinueExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiContinueExpression")
      .field(
        "continue_token",
        &support::DebugSyntaxResult(self.continue_token()),
      )
      .finish()
  }
}
impl From<TogiContinueExpression> for SyntaxNode {
  fn from(n: TogiContinueExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiContinueExpression> for SyntaxElement {
  fn from(n: TogiContinueExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiContinueStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_CONTINUE_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_CONTINUE_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiContinueStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiContinueStatement")
      .field(
        "continue_token",
        &support::DebugSyntaxResult(self.continue_token()),
      )
      .finish()
  }
}
impl From<TogiContinueStatement> for SyntaxNode {
  fn from(n: TogiContinueStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiContinueStatement> for SyntaxElement {
  fn from(n: TogiContinueStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEffect {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EFFECT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EFFECT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEffect {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEffect")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "type_arguments",
        &support::DebugOptionalElement(self.type_arguments()),
      )
      .finish()
  }
}
impl From<TogiEffect> for SyntaxNode {
  fn from(n: TogiEffect) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEffect> for SyntaxElement {
  fn from(n: TogiEffect) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEffectAliasDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EFFECT_ALIAS_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EFFECT_ALIAS_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEffectAliasDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEffectAliasDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugOptionalElement(self.export_token()),
      )
      .field(
        "effect_token",
        &support::DebugSyntaxResult(self.effect_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "type_parameters",
        &support::DebugOptionalElement(self.type_parameters()),
      )
      .field("eq_token", &support::DebugSyntaxResult(self.eq_token()))
      .field("effects", &support::DebugSyntaxResult(self.effects()))
      .finish()
  }
}
impl From<TogiEffectAliasDeclaration> for SyntaxNode {
  fn from(n: TogiEffectAliasDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEffectAliasDeclaration> for SyntaxElement {
  fn from(n: TogiEffectAliasDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEffectCtlOperation {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EFFECT_CTL_OPERATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EFFECT_CTL_OPERATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEffectCtlOperation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEffectCtlOperation")
      .field("ctl_token", &support::DebugSyntaxResult(self.ctl_token()))
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("parameters", &support::DebugSyntaxResult(self.parameters()))
      .field(
        "return_type",
        &support::DebugOptionalElement(self.return_type()),
      )
      .field("effects", &support::DebugOptionalElement(self.effects()))
      .finish()
  }
}
impl From<TogiEffectCtlOperation> for SyntaxNode {
  fn from(n: TogiEffectCtlOperation) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEffectCtlOperation> for SyntaxElement {
  fn from(n: TogiEffectCtlOperation) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEffectDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EFFECT_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EFFECT_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEffectDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEffectDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugOptionalElement(self.export_token()),
      )
      .field(
        "effect_token",
        &support::DebugSyntaxResult(self.effect_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "type_parameters",
        &support::DebugOptionalElement(self.type_parameters()),
      )
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("operations", &self.operations())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiEffectDeclaration> for SyntaxNode {
  fn from(n: TogiEffectDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEffectDeclaration> for SyntaxElement {
  fn from(n: TogiEffectDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEffectFnOperation {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EFFECT_FN_OPERATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EFFECT_FN_OPERATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEffectFnOperation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEffectFnOperation")
      .field("fn_token", &support::DebugSyntaxResult(self.fn_token()))
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("parameters", &support::DebugSyntaxResult(self.parameters()))
      .field(
        "return_type",
        &support::DebugOptionalElement(self.return_type()),
      )
      .field("effects", &support::DebugOptionalElement(self.effects()))
      .finish()
  }
}
impl From<TogiEffectFnOperation> for SyntaxNode {
  fn from(n: TogiEffectFnOperation) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEffectFnOperation> for SyntaxElement {
  fn from(n: TogiEffectFnOperation) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEffectRow {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EFFECT_ROW as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EFFECT_ROW
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEffectRow {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEffectRow")
      .field("with_token", &support::DebugSyntaxResult(self.with_token()))
      .field("effects", &support::DebugSyntaxResult(self.effects()))
      .finish()
  }
}
impl From<TogiEffectRow> for SyntaxNode {
  fn from(n: TogiEffectRow) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEffectRow> for SyntaxElement {
  fn from(n: TogiEffectRow) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEffectSum {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EFFECT_SUM as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EFFECT_SUM
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEffectSum {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEffectSum")
      .field("left", &support::DebugSyntaxResult(self.left()))
      .field("plus_token", &support::DebugSyntaxResult(self.plus_token()))
      .field("right", &support::DebugSyntaxResult(self.right()))
      .finish()
  }
}
impl From<TogiEffectSum> for SyntaxNode {
  fn from(n: TogiEffectSum) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEffectSum> for SyntaxElement {
  fn from(n: TogiEffectSum) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiElseClause {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ELSE_CLAUSE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ELSE_CLAUSE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiElseClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiElseClause")
      .field("else_token", &support::DebugSyntaxResult(self.else_token()))
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiElseClause> for SyntaxNode {
  fn from(n: TogiElseClause) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiElseClause> for SyntaxElement {
  fn from(n: TogiElseClause) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEnumDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ENUM_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ENUM_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEnumDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEnumDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugOptionalElement(self.export_token()),
      )
      .field("enum_token", &support::DebugSyntaxResult(self.enum_token()))
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "type_parameters",
        &support::DebugOptionalElement(self.type_parameters()),
      )
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("variants", &self.variants())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiEnumDeclaration> for SyntaxNode {
  fn from(n: TogiEnumDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEnumDeclaration> for SyntaxElement {
  fn from(n: TogiEnumDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiEnumVariant {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ENUM_VARIANT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ENUM_VARIANT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiEnumVariant {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiEnumVariant")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("fields", &support::DebugOptionalElement(self.fields()))
      .finish()
  }
}
impl From<TogiEnumVariant> for SyntaxNode {
  fn from(n: TogiEnumVariant) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiEnumVariant> for SyntaxElement {
  fn from(n: TogiEnumVariant) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiExportAllDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EXPORT_ALL_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EXPORT_ALL_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiExportAllDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiExportAllDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugSyntaxResult(self.export_token()),
      )
      .field("star_token", &support::DebugSyntaxResult(self.star_token()))
      .field("as_token", &support::DebugOptionalElement(self.as_token()))
      .field("name", &support::DebugOptionalElement(self.name()))
      .field(
        "source_clause",
        &support::DebugOptionalElement(self.source_clause()),
      )
      .finish()
  }
}
impl From<TogiExportAllDeclaration> for SyntaxNode {
  fn from(n: TogiExportAllDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiExportAllDeclaration> for SyntaxElement {
  fn from(n: TogiExportAllDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiExportDefaultDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EXPORT_DEFAULT_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EXPORT_DEFAULT_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiExportDefaultDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiExportDefaultDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugSyntaxResult(self.export_token()),
      )
      .field(
        "default_token",
        &support::DebugSyntaxResult(self.default_token()),
      )
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .finish()
  }
}
impl From<TogiExportDefaultDeclaration> for SyntaxNode {
  fn from(n: TogiExportDefaultDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiExportDefaultDeclaration> for SyntaxElement {
  fn from(n: TogiExportDefaultDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiExportNamedDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EXPORT_NAMED_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EXPORT_NAMED_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiExportNamedDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiExportNamedDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugSyntaxResult(self.export_token()),
      )
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("specifiers", &self.specifiers())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .field(
        "source_clause",
        &support::DebugOptionalElement(self.source_clause()),
      )
      .finish()
  }
}
impl From<TogiExportNamedDeclaration> for SyntaxNode {
  fn from(n: TogiExportNamedDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiExportNamedDeclaration> for SyntaxElement {
  fn from(n: TogiExportNamedDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiExportSpecifier {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EXPORT_SPECIFIER as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EXPORT_SPECIFIER
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiExportSpecifier {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiExportSpecifier")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("as_token", &support::DebugOptionalElement(self.as_token()))
      .field("alias", &support::DebugOptionalElement(self.alias()))
      .finish()
  }
}
impl From<TogiExportSpecifier> for SyntaxNode {
  fn from(n: TogiExportSpecifier) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiExportSpecifier> for SyntaxElement {
  fn from(n: TogiExportSpecifier) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiExpressionBody {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EXPRESSION_BODY as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EXPRESSION_BODY
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiExpressionBody {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiExpressionBody")
      .field("eq_token", &support::DebugSyntaxResult(self.eq_token()))
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .finish()
  }
}
impl From<TogiExpressionBody> for SyntaxNode {
  fn from(n: TogiExpressionBody) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiExpressionBody> for SyntaxElement {
  fn from(n: TogiExpressionBody) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiExpressionCondition {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EXPRESSION_CONDITION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EXPRESSION_CONDITION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiExpressionCondition {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiExpressionCondition")
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .finish()
  }
}
impl From<TogiExpressionCondition> for SyntaxNode {
  fn from(n: TogiExpressionCondition) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiExpressionCondition> for SyntaxElement {
  fn from(n: TogiExpressionCondition) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiExpressionStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EXPRESSION_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EXPRESSION_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiExpressionStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiExpressionStatement")
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .finish()
  }
}
impl From<TogiExpressionStatement> for SyntaxNode {
  fn from(n: TogiExpressionStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiExpressionStatement> for SyntaxElement {
  fn from(n: TogiExpressionStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiField {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_FIELD as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_FIELD
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiField")
      .field("name", &support::DebugOptionalElement(self.name()))
      .field(
        "colon_token",
        &support::DebugOptionalElement(self.colon_token()),
      )
      .field("ty", &support::DebugSyntaxResult(self.ty()))
      .finish()
  }
}
impl From<TogiField> for SyntaxNode {
  fn from(n: TogiField) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiField> for SyntaxElement {
  fn from(n: TogiField) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiFnClosureExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_FN_CLOSURE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_FN_CLOSURE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiFnClosureExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiFnClosureExpression")
      .field("fn_token", &support::DebugSyntaxResult(self.fn_token()))
      .field("parameters", &support::DebugSyntaxResult(self.parameters()))
      .field(
        "return_type",
        &support::DebugOptionalElement(self.return_type()),
      )
      .field("effects", &support::DebugOptionalElement(self.effects()))
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiFnClosureExpression> for SyntaxNode {
  fn from(n: TogiFnClosureExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiFnClosureExpression> for SyntaxElement {
  fn from(n: TogiFnClosureExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiFnDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_FN_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_FN_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiFnDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiFnDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugOptionalElement(self.export_token()),
      )
      .field("fn_token", &support::DebugSyntaxResult(self.fn_token()))
      .field("receiver", &support::DebugOptionalElement(self.receiver()))
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "type_parameters",
        &support::DebugOptionalElement(self.type_parameters()),
      )
      .field("parameters", &support::DebugSyntaxResult(self.parameters()))
      .field(
        "return_type",
        &support::DebugOptionalElement(self.return_type()),
      )
      .field("effects", &support::DebugOptionalElement(self.effects()))
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiFnDeclaration> for SyntaxNode {
  fn from(n: TogiFnDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiFnDeclaration> for SyntaxElement {
  fn from(n: TogiFnDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiForStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_FOR_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_FOR_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiForStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiForStatement")
      .field("for_token", &support::DebugSyntaxResult(self.for_token()))
      .field("pattern", &support::DebugSyntaxResult(self.pattern()))
      .field("in_token", &support::DebugSyntaxResult(self.in_token()))
      .field("iterable", &support::DebugSyntaxResult(self.iterable()))
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiForStatement> for SyntaxNode {
  fn from(n: TogiForStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiForStatement> for SyntaxElement {
  fn from(n: TogiForStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiFunctionType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_FUNCTION_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_FUNCTION_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiFunctionType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiFunctionType")
      .field("fn_token", &support::DebugSyntaxResult(self.fn_token()))
      .field("parameters", &support::DebugSyntaxResult(self.parameters()))
      .field(
        "return_type",
        &support::DebugOptionalElement(self.return_type()),
      )
      .field("effects", &support::DebugOptionalElement(self.effects()))
      .finish()
  }
}
impl From<TogiFunctionType> for SyntaxNode {
  fn from(n: TogiFunctionType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiFunctionType> for SyntaxElement {
  fn from(n: TogiFunctionType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiFunctionTypeParameters {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_FUNCTION_TYPE_PARAMETERS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_FUNCTION_TYPE_PARAMETERS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiFunctionTypeParameters {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiFunctionTypeParameters")
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("items", &self.items())
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiFunctionTypeParameters> for SyntaxNode {
  fn from(n: TogiFunctionTypeParameters) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiFunctionTypeParameters> for SyntaxElement {
  fn from(n: TogiFunctionTypeParameters) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiGenericParameter {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_GENERIC_PARAMETER as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_GENERIC_PARAMETER
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiGenericParameter {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiGenericParameter")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("bounds", &support::DebugOptionalElement(self.bounds()))
      .finish()
  }
}
impl From<TogiGenericParameter> for SyntaxNode {
  fn from(n: TogiGenericParameter) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiGenericParameter> for SyntaxElement {
  fn from(n: TogiGenericParameter) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiHandleExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_HANDLE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_HANDLE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiHandleExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiHandleExpression")
      .field(
        "handle_token",
        &support::DebugSyntaxResult(self.handle_token()),
      )
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("clauses", &self.clauses())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiHandleExpression> for SyntaxNode {
  fn from(n: TogiHandleExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiHandleExpression> for SyntaxElement {
  fn from(n: TogiHandleExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiIdentifierPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_IDENTIFIER_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_IDENTIFIER_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiIdentifierPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiIdentifierPattern")
      .field(
        "mut_token",
        &support::DebugOptionalElement(self.mut_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .finish()
  }
}
impl From<TogiIdentifierPattern> for SyntaxNode {
  fn from(n: TogiIdentifierPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiIdentifierPattern> for SyntaxElement {
  fn from(n: TogiIdentifierPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiIfExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_IF_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_IF_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiIfExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiIfExpression")
      .field("if_token", &support::DebugSyntaxResult(self.if_token()))
      .field("condition", &support::DebugSyntaxResult(self.condition()))
      .field(
        "then_branch",
        &support::DebugSyntaxResult(self.then_branch()),
      )
      .field(
        "else_branch",
        &support::DebugOptionalElement(self.else_branch()),
      )
      .finish()
  }
}
impl From<TogiIfExpression> for SyntaxNode {
  fn from(n: TogiIfExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiIfExpression> for SyntaxElement {
  fn from(n: TogiIfExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiImportDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_IMPORT_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_IMPORT_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiImportDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiImportDeclaration")
      .field(
        "import_token",
        &support::DebugSyntaxResult(self.import_token()),
      )
      .field(
        "default_specifier",
        &support::DebugOptionalElement(self.default_specifier()),
      )
      .field(
        "comma_token",
        &support::DebugOptionalElement(self.comma_token()),
      )
      .field(
        "specifiers",
        &support::DebugOptionalElement(self.specifiers()),
      )
      .field(
        "source_clause",
        &support::DebugOptionalElement(self.source_clause()),
      )
      .finish()
  }
}
impl From<TogiImportDeclaration> for SyntaxNode {
  fn from(n: TogiImportDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiImportDeclaration> for SyntaxElement {
  fn from(n: TogiImportDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiImportDefaultSpecifier {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_IMPORT_DEFAULT_SPECIFIER as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_IMPORT_DEFAULT_SPECIFIER
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiImportDefaultSpecifier {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiImportDefaultSpecifier")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .finish()
  }
}
impl From<TogiImportDefaultSpecifier> for SyntaxNode {
  fn from(n: TogiImportDefaultSpecifier) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiImportDefaultSpecifier> for SyntaxElement {
  fn from(n: TogiImportDefaultSpecifier) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiImportMetaExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_IMPORT_META_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_IMPORT_META_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiImportMetaExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiImportMetaExpression")
      .field(
        "import_token",
        &support::DebugSyntaxResult(self.import_token()),
      )
      .field("dot_token", &support::DebugSyntaxResult(self.dot_token()))
      .field("meta", &support::DebugSyntaxResult(self.meta()))
      .finish()
  }
}
impl From<TogiImportMetaExpression> for SyntaxNode {
  fn from(n: TogiImportMetaExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiImportMetaExpression> for SyntaxElement {
  fn from(n: TogiImportMetaExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiImportSpecifier {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_IMPORT_SPECIFIER as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_IMPORT_SPECIFIER
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiImportSpecifier {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiImportSpecifier")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("as_token", &support::DebugOptionalElement(self.as_token()))
      .field("alias", &support::DebugOptionalElement(self.alias()))
      .finish()
  }
}
impl From<TogiImportSpecifier> for SyntaxNode {
  fn from(n: TogiImportSpecifier) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiImportSpecifier> for SyntaxElement {
  fn from(n: TogiImportSpecifier) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiIndexExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_INDEX_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_INDEX_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiIndexExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiIndexExpression")
      .field("object", &support::DebugSyntaxResult(self.object()))
      .field(
        "l_brack_token",
        &support::DebugSyntaxResult(self.l_brack_token()),
      )
      .field("index", &support::DebugSyntaxResult(self.index()))
      .field(
        "r_brack_token",
        &support::DebugSyntaxResult(self.r_brack_token()),
      )
      .finish()
  }
}
impl From<TogiIndexExpression> for SyntaxNode {
  fn from(n: TogiIndexExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiIndexExpression> for SyntaxElement {
  fn from(n: TogiIndexExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxAttribute {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_ATTRIBUTE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_ATTRIBUTE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxAttribute {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxAttribute")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "initializer",
        &support::DebugOptionalElement(self.initializer()),
      )
      .finish()
  }
}
impl From<TogiJsxAttribute> for SyntaxNode {
  fn from(n: TogiJsxAttribute) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxAttribute> for SyntaxElement {
  fn from(n: TogiJsxAttribute) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxAttributeInitializerClause {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxAttributeInitializerClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxAttributeInitializerClause")
      .field("eq_token", &support::DebugSyntaxResult(self.eq_token()))
      .field("value", &support::DebugSyntaxResult(self.value()))
      .finish()
  }
}
impl From<TogiJsxAttributeInitializerClause> for SyntaxNode {
  fn from(n: TogiJsxAttributeInitializerClause) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxAttributeInitializerClause> for SyntaxElement {
  fn from(n: TogiJsxAttributeInitializerClause) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxClosingElement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_CLOSING_ELEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_CLOSING_ELEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxClosingElement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxClosingElement")
      .field(
        "l_angle_token",
        &support::DebugSyntaxResult(self.l_angle_token()),
      )
      .field(
        "slash_token",
        &support::DebugSyntaxResult(self.slash_token()),
      )
      .field("name", &support::DebugOptionalElement(self.name()))
      .field(
        "r_angle_token",
        &support::DebugSyntaxResult(self.r_angle_token()),
      )
      .finish()
  }
}
impl From<TogiJsxClosingElement> for SyntaxNode {
  fn from(n: TogiJsxClosingElement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxClosingElement> for SyntaxElement {
  fn from(n: TogiJsxClosingElement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxClosingFragment {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_CLOSING_FRAGMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_CLOSING_FRAGMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxClosingFragment {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxClosingFragment")
      .field(
        "l_angle_token",
        &support::DebugSyntaxResult(self.l_angle_token()),
      )
      .field(
        "slash_token",
        &support::DebugSyntaxResult(self.slash_token()),
      )
      .field(
        "r_angle_token",
        &support::DebugSyntaxResult(self.r_angle_token()),
      )
      .finish()
  }
}
impl From<TogiJsxClosingFragment> for SyntaxNode {
  fn from(n: TogiJsxClosingFragment) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxClosingFragment> for SyntaxElement {
  fn from(n: TogiJsxClosingFragment) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxElementExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_ELEMENT_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_ELEMENT_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxElementExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxElementExpression")
      .field(
        "opening_tag",
        &support::DebugSyntaxResult(self.opening_tag()),
      )
      .field("children", &self.children())
      .field(
        "closing_tag",
        &support::DebugSyntaxResult(self.closing_tag()),
      )
      .finish()
  }
}
impl From<TogiJsxElementExpression> for SyntaxNode {
  fn from(n: TogiJsxElementExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxElementExpression> for SyntaxElement {
  fn from(n: TogiJsxElementExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxExpressionAttributeValue {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxExpressionAttributeValue {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxExpressionAttributeValue")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiJsxExpressionAttributeValue> for SyntaxNode {
  fn from(n: TogiJsxExpressionAttributeValue) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxExpressionAttributeValue> for SyntaxElement {
  fn from(n: TogiJsxExpressionAttributeValue) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxExpressionChild {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_EXPRESSION_CHILD as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_EXPRESSION_CHILD
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxExpressionChild {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxExpressionChild")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field(
        "expression",
        &support::DebugOptionalElement(self.expression()),
      )
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiJsxExpressionChild> for SyntaxNode {
  fn from(n: TogiJsxExpressionChild) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxExpressionChild> for SyntaxElement {
  fn from(n: TogiJsxExpressionChild) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxFragmentExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_FRAGMENT_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_FRAGMENT_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxFragmentExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxFragmentExpression")
      .field(
        "opening_tag",
        &support::DebugSyntaxResult(self.opening_tag()),
      )
      .field("children", &self.children())
      .field(
        "closing_tag",
        &support::DebugSyntaxResult(self.closing_tag()),
      )
      .finish()
  }
}
impl From<TogiJsxFragmentExpression> for SyntaxNode {
  fn from(n: TogiJsxFragmentExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxFragmentExpression> for SyntaxElement {
  fn from(n: TogiJsxFragmentExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxMemberName {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_MEMBER_NAME as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_MEMBER_NAME
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxMemberName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxMemberName")
      .field("object", &support::DebugSyntaxResult(self.object()))
      .field("dot_token", &support::DebugSyntaxResult(self.dot_token()))
      .field("member", &support::DebugSyntaxResult(self.member()))
      .finish()
  }
}
impl From<TogiJsxMemberName> for SyntaxNode {
  fn from(n: TogiJsxMemberName) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxMemberName> for SyntaxElement {
  fn from(n: TogiJsxMemberName) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxName {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_NAME as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_NAME
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxName")
      .field(
        "value_token",
        &support::DebugSyntaxResult(self.value_token()),
      )
      .finish()
  }
}
impl From<TogiJsxName> for SyntaxNode {
  fn from(n: TogiJsxName) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxName> for SyntaxElement {
  fn from(n: TogiJsxName) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxNamespaceName {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_NAMESPACE_NAME as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_NAMESPACE_NAME
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxNamespaceName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxNamespaceName")
      .field("namespace", &support::DebugSyntaxResult(self.namespace()))
      .field(
        "colon_token",
        &support::DebugSyntaxResult(self.colon_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .finish()
  }
}
impl From<TogiJsxNamespaceName> for SyntaxNode {
  fn from(n: TogiJsxNamespaceName) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxNamespaceName> for SyntaxElement {
  fn from(n: TogiJsxNamespaceName) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxOpeningElement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_OPENING_ELEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_OPENING_ELEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxOpeningElement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxOpeningElement")
      .field(
        "l_angle_token",
        &support::DebugSyntaxResult(self.l_angle_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("attributes", &self.attributes())
      .field(
        "r_angle_token",
        &support::DebugSyntaxResult(self.r_angle_token()),
      )
      .finish()
  }
}
impl From<TogiJsxOpeningElement> for SyntaxNode {
  fn from(n: TogiJsxOpeningElement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxOpeningElement> for SyntaxElement {
  fn from(n: TogiJsxOpeningElement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxOpeningFragment {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_OPENING_FRAGMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_OPENING_FRAGMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxOpeningFragment {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxOpeningFragment")
      .field(
        "l_angle_token",
        &support::DebugSyntaxResult(self.l_angle_token()),
      )
      .field(
        "r_angle_token",
        &support::DebugSyntaxResult(self.r_angle_token()),
      )
      .finish()
  }
}
impl From<TogiJsxOpeningFragment> for SyntaxNode {
  fn from(n: TogiJsxOpeningFragment) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxOpeningFragment> for SyntaxElement {
  fn from(n: TogiJsxOpeningFragment) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxSelfClosingElementExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = SyntaxKindSet::from_raw(RawSyntaxKind(
    TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION as u16,
  ));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxSelfClosingElementExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxSelfClosingElementExpression")
      .field(
        "l_angle_token",
        &support::DebugSyntaxResult(self.l_angle_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("attributes", &self.attributes())
      .field(
        "slash_token",
        &support::DebugSyntaxResult(self.slash_token()),
      )
      .field(
        "r_angle_token",
        &support::DebugSyntaxResult(self.r_angle_token()),
      )
      .finish()
  }
}
impl From<TogiJsxSelfClosingElementExpression> for SyntaxNode {
  fn from(n: TogiJsxSelfClosingElementExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxSelfClosingElementExpression> for SyntaxElement {
  fn from(n: TogiJsxSelfClosingElementExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxSpreadAttribute {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_SPREAD_ATTRIBUTE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_SPREAD_ATTRIBUTE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxSpreadAttribute {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxSpreadAttribute")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("dot3_token", &support::DebugSyntaxResult(self.dot3_token()))
      .field("argument", &support::DebugOptionalElement(self.argument()))
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiJsxSpreadAttribute> for SyntaxNode {
  fn from(n: TogiJsxSpreadAttribute) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxSpreadAttribute> for SyntaxElement {
  fn from(n: TogiJsxSpreadAttribute) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxString {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_STRING as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_STRING
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxString {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxString")
      .field(
        "value_token",
        &support::DebugSyntaxResult(self.value_token()),
      )
      .finish()
  }
}
impl From<TogiJsxString> for SyntaxNode {
  fn from(n: TogiJsxString) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxString> for SyntaxElement {
  fn from(n: TogiJsxString) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiJsxText {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_TEXT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_TEXT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiJsxText {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiJsxText")
      .field(
        "value_token",
        &support::DebugSyntaxResult(self.value_token()),
      )
      .finish()
  }
}
impl From<TogiJsxText> for SyntaxNode {
  fn from(n: TogiJsxText) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiJsxText> for SyntaxElement {
  fn from(n: TogiJsxText) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiLetCondition {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_LET_CONDITION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_LET_CONDITION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiLetCondition {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiLetCondition")
      .field("let_token", &support::DebugSyntaxResult(self.let_token()))
      .field("pattern", &support::DebugSyntaxResult(self.pattern()))
      .field("eq_token", &support::DebugSyntaxResult(self.eq_token()))
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .finish()
  }
}
impl From<TogiLetCondition> for SyntaxNode {
  fn from(n: TogiLetCondition) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiLetCondition> for SyntaxElement {
  fn from(n: TogiLetCondition) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiLetElseClause {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_LET_ELSE_CLAUSE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_LET_ELSE_CLAUSE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiLetElseClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiLetElseClause")
      .field("else_token", &support::DebugSyntaxResult(self.else_token()))
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiLetElseClause> for SyntaxNode {
  fn from(n: TogiLetElseClause) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiLetElseClause> for SyntaxElement {
  fn from(n: TogiLetElseClause) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiLetStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_LET_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_LET_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiLetStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiLetStatement")
      .field("let_token", &support::DebugSyntaxResult(self.let_token()))
      .field("pattern", &support::DebugSyntaxResult(self.pattern()))
      .field(
        "type_annotation",
        &support::DebugOptionalElement(self.type_annotation()),
      )
      .field("eq_token", &support::DebugSyntaxResult(self.eq_token()))
      .field(
        "initializer",
        &support::DebugSyntaxResult(self.initializer()),
      )
      .field(
        "else_clause",
        &support::DebugOptionalElement(self.else_clause()),
      )
      .finish()
  }
}
impl From<TogiLetStatement> for SyntaxNode {
  fn from(n: TogiLetStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiLetStatement> for SyntaxElement {
  fn from(n: TogiLetStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiLiteralPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_LITERAL_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_LITERAL_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiLiteralPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiLiteralPattern")
      .field(
        "minus_token",
        &support::DebugOptionalElement(self.minus_token()),
      )
      .field("value", &support::DebugSyntaxResult(self.value()))
      .finish()
  }
}
impl From<TogiLiteralPattern> for SyntaxNode {
  fn from(n: TogiLiteralPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiLiteralPattern> for SyntaxElement {
  fn from(n: TogiLiteralPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiLiteralType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_LITERAL_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_LITERAL_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiLiteralType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiLiteralType")
      .field("value", &support::DebugSyntaxResult(self.value()))
      .finish()
  }
}
impl From<TogiLiteralType> for SyntaxNode {
  fn from(n: TogiLiteralType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiLiteralType> for SyntaxElement {
  fn from(n: TogiLiteralType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiMatchArm {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_MATCH_ARM as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_MATCH_ARM
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiMatchArm {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiMatchArm")
      .field("pattern", &support::DebugSyntaxResult(self.pattern()))
      .field("guard", &support::DebugOptionalElement(self.guard()))
      .field(
        "fat_arrow_token",
        &support::DebugSyntaxResult(self.fat_arrow_token()),
      )
      .field("body", &support::DebugSyntaxResult(self.body()))
      .field(
        "comma_token",
        &support::DebugOptionalElement(self.comma_token()),
      )
      .finish()
  }
}
impl From<TogiMatchArm> for SyntaxNode {
  fn from(n: TogiMatchArm) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiMatchArm> for SyntaxElement {
  fn from(n: TogiMatchArm) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiMatchExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_MATCH_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_MATCH_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiMatchExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiMatchExpression")
      .field(
        "match_token",
        &support::DebugSyntaxResult(self.match_token()),
      )
      .field("subject", &support::DebugOptionalElement(self.subject()))
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("arms", &self.arms())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiMatchExpression> for SyntaxNode {
  fn from(n: TogiMatchExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiMatchExpression> for SyntaxElement {
  fn from(n: TogiMatchExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiMatchGuard {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_MATCH_GUARD as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_MATCH_GUARD
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiMatchGuard {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiMatchGuard")
      .field("if_token", &support::DebugSyntaxResult(self.if_token()))
      .field("condition", &support::DebugSyntaxResult(self.condition()))
      .finish()
  }
}
impl From<TogiMatchGuard> for SyntaxNode {
  fn from(n: TogiMatchGuard) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiMatchGuard> for SyntaxElement {
  fn from(n: TogiMatchGuard) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiMemberExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_MEMBER_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_MEMBER_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiMemberExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiMemberExpression")
      .field("object", &support::DebugSyntaxResult(self.object()))
      .field("dot_token", &support::DebugSyntaxResult(self.dot_token()))
      .field("member", &support::DebugSyntaxResult(self.member()))
      .field(
        "type_arguments",
        &support::DebugOptionalElement(self.type_arguments()),
      )
      .finish()
  }
}
impl From<TogiMemberExpression> for SyntaxNode {
  fn from(n: TogiMemberExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiMemberExpression> for SyntaxElement {
  fn from(n: TogiMemberExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiMethodReceiver {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_METHOD_RECEIVER as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_METHOD_RECEIVER
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiMethodReceiver {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiMethodReceiver")
      .field("ty", &support::DebugSyntaxResult(self.ty()))
      .field(
        "colon2_token",
        &support::DebugSyntaxResult(self.colon2_token()),
      )
      .finish()
  }
}
impl From<TogiMethodReceiver> for SyntaxNode {
  fn from(n: TogiMethodReceiver) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiMethodReceiver> for SyntaxElement {
  fn from(n: TogiMethodReceiver) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiMethodReceiverType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_METHOD_RECEIVER_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_METHOD_RECEIVER_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiMethodReceiverType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiMethodReceiverType")
      .field("names", &self.names())
      .field(
        "colon2_token",
        &support::DebugOptionalElement(self.colon2_token()),
      )
      .field(
        "type_arguments",
        &support::DebugOptionalElement(self.type_arguments()),
      )
      .finish()
  }
}
impl From<TogiMethodReceiverType> for SyntaxNode {
  fn from(n: TogiMethodReceiverType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiMethodReceiverType> for SyntaxElement {
  fn from(n: TogiMethodReceiverType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiMethodReceiverTypeArguments {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiMethodReceiverTypeArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiMethodReceiverTypeArguments")
      .field(
        "l_angle_token",
        &support::DebugSyntaxResult(self.l_angle_token()),
      )
      .field("items", &self.items())
      .field(
        "r_angle_token",
        &support::DebugSyntaxResult(self.r_angle_token()),
      )
      .finish()
  }
}
impl From<TogiMethodReceiverTypeArguments> for SyntaxNode {
  fn from(n: TogiMethodReceiverTypeArguments) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiMethodReceiverTypeArguments> for SyntaxElement {
  fn from(n: TogiMethodReceiverTypeArguments) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiModule {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_MODULE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_MODULE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiModule {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiModule")
      .field(
        "bom_token",
        &support::DebugOptionalElement(self.bom_token()),
      )
      .field("items", &self.items())
      .field("eof_token", &support::DebugSyntaxResult(self.eof_token()))
      .finish()
  }
}
impl From<TogiModule> for SyntaxNode {
  fn from(n: TogiModule) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiModule> for SyntaxElement {
  fn from(n: TogiModule) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiModuleSourceClause {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_MODULE_SOURCE_CLAUSE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_MODULE_SOURCE_CLAUSE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiModuleSourceClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiModuleSourceClause")
      .field(
        "from_token",
        &support::DebugOptionalElement(self.from_token()),
      )
      .field("source", &support::DebugSyntaxResult(self.source()))
      .finish()
  }
}
impl From<TogiModuleSourceClause> for SyntaxNode {
  fn from(n: TogiModuleSourceClause) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiModuleSourceClause> for SyntaxElement {
  fn from(n: TogiModuleSourceClause) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiName {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_NAME as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_NAME
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiName")
      .field(
        "value_token",
        &support::DebugSyntaxResult(self.value_token()),
      )
      .finish()
  }
}
impl From<TogiName> for SyntaxNode {
  fn from(n: TogiName) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiName> for SyntaxElement {
  fn from(n: TogiName) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiNamedArgument {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_NAMED_ARGUMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_NAMED_ARGUMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiNamedArgument {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiNamedArgument")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "colon_token",
        &support::DebugSyntaxResult(self.colon_token()),
      )
      .field("value", &support::DebugSyntaxResult(self.value()))
      .finish()
  }
}
impl From<TogiNamedArgument> for SyntaxNode {
  fn from(n: TogiNamedArgument) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiNamedArgument> for SyntaxElement {
  fn from(n: TogiNamedArgument) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiNamedImports {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_NAMED_IMPORTS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_NAMED_IMPORTS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiNamedImports {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiNamedImports")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("specifiers", &self.specifiers())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiNamedImports> for SyntaxNode {
  fn from(n: TogiNamedImports) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiNamedImports> for SyntaxElement {
  fn from(n: TogiNamedImports) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiNamespaceSpecifier {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_NAMESPACE_SPECIFIER as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_NAMESPACE_SPECIFIER
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiNamespaceSpecifier {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiNamespaceSpecifier")
      .field("star_token", &support::DebugSyntaxResult(self.star_token()))
      .field("as_token", &support::DebugSyntaxResult(self.as_token()))
      .field("name", &support::DebugSyntaxResult(self.name()))
      .finish()
  }
}
impl From<TogiNamespaceSpecifier> for SyntaxNode {
  fn from(n: TogiNamespaceSpecifier) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiNamespaceSpecifier> for SyntaxElement {
  fn from(n: TogiNamespaceSpecifier) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiNewExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_NEW_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_NEW_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiNewExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiNewExpression")
      .field("new_token", &support::DebugSyntaxResult(self.new_token()))
      .field("callee", &support::DebugSyntaxResult(self.callee()))
      .field("arguments", &support::DebugSyntaxResult(self.arguments()))
      .finish()
  }
}
impl From<TogiNewExpression> for SyntaxNode {
  fn from(n: TogiNewExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiNewExpression> for SyntaxElement {
  fn from(n: TogiNewExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiNumberLiteralExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_NUMBER_LITERAL_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_NUMBER_LITERAL_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiNumberLiteralExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiNumberLiteralExpression")
      .field(
        "value_token",
        &support::DebugSyntaxResult(self.value_token()),
      )
      .finish()
  }
}
impl From<TogiNumberLiteralExpression> for SyntaxNode {
  fn from(n: TogiNumberLiteralExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiNumberLiteralExpression> for SyntaxElement {
  fn from(n: TogiNumberLiteralExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiOperationClause {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_OPERATION_CLAUSE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_OPERATION_CLAUSE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiOperationClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiOperationClause")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field("parameters", &support::DebugSyntaxResult(self.parameters()))
      .field(
        "fat_arrow_token",
        &support::DebugSyntaxResult(self.fat_arrow_token()),
      )
      .field("body", &support::DebugSyntaxResult(self.body()))
      .field(
        "comma_token",
        &support::DebugOptionalElement(self.comma_token()),
      )
      .finish()
  }
}
impl From<TogiOperationClause> for SyntaxNode {
  fn from(n: TogiOperationClause) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiOperationClause> for SyntaxElement {
  fn from(n: TogiOperationClause) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiOrPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_OR_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_OR_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiOrPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiOrPattern")
      .field("left", &support::DebugSyntaxResult(self.left()))
      .field("pipe_token", &support::DebugSyntaxResult(self.pipe_token()))
      .field("right", &support::DebugSyntaxResult(self.right()))
      .finish()
  }
}
impl From<TogiOrPattern> for SyntaxNode {
  fn from(n: TogiOrPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiOrPattern> for SyntaxElement {
  fn from(n: TogiOrPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiParameter {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PARAMETER as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PARAMETER
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiParameter {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiParameter")
      .field("pattern", &support::DebugSyntaxResult(self.pattern()))
      .field(
        "type_annotation",
        &support::DebugOptionalElement(self.type_annotation()),
      )
      .finish()
  }
}
impl From<TogiParameter> for SyntaxNode {
  fn from(n: TogiParameter) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiParameter> for SyntaxElement {
  fn from(n: TogiParameter) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiParameters {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PARAMETERS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PARAMETERS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiParameters {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiParameters")
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("items", &self.items())
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiParameters> for SyntaxNode {
  fn from(n: TogiParameters) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiParameters> for SyntaxElement {
  fn from(n: TogiParameters) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiParenthesizedExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PARENTHESIZED_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PARENTHESIZED_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiParenthesizedExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiParenthesizedExpression")
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiParenthesizedExpression> for SyntaxNode {
  fn from(n: TogiParenthesizedExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiParenthesizedExpression> for SyntaxElement {
  fn from(n: TogiParenthesizedExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiParenthesizedType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PARENTHESIZED_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PARENTHESIZED_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiParenthesizedType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiParenthesizedType")
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("ty", &support::DebugSyntaxResult(self.ty()))
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiParenthesizedType> for SyntaxNode {
  fn from(n: TogiParenthesizedType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiParenthesizedType> for SyntaxElement {
  fn from(n: TogiParenthesizedType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiPathExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PATH_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PATH_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiPathExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiPathExpression")
      .field("segments", &self.segments())
      .field(
        "type_arguments",
        &support::DebugOptionalElement(self.type_arguments()),
      )
      .finish()
  }
}
impl From<TogiPathExpression> for SyntaxNode {
  fn from(n: TogiPathExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiPathExpression> for SyntaxElement {
  fn from(n: TogiPathExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiPipeClosureExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PIPE_CLOSURE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PIPE_CLOSURE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiPipeClosureExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiPipeClosureExpression")
      .field(
        "l_pipe_token",
        &support::DebugSyntaxResult(self.l_pipe_token()),
      )
      .field("parameters", &self.parameters())
      .field(
        "r_pipe_token",
        &support::DebugSyntaxResult(self.r_pipe_token()),
      )
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiPipeClosureExpression> for SyntaxNode {
  fn from(n: TogiPipeClosureExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiPipeClosureExpression> for SyntaxElement {
  fn from(n: TogiPipeClosureExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiPipeExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PIPE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PIPE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiPipeExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiPipeExpression")
      .field("left", &support::DebugSyntaxResult(self.left()))
      .field(
        "pipe_gt_token",
        &support::DebugSyntaxResult(self.pipe_gt_token()),
      )
      .field("right", &support::DebugSyntaxResult(self.right()))
      .finish()
  }
}
impl From<TogiPipeExpression> for SyntaxNode {
  fn from(n: TogiPipeExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiPipeExpression> for SyntaxElement {
  fn from(n: TogiPipeExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiPipeParameter {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PIPE_PARAMETER as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PIPE_PARAMETER
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiPipeParameter {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiPipeParameter")
      .field(
        "mut_token",
        &support::DebugOptionalElement(self.mut_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "type_annotation",
        &support::DebugOptionalElement(self.type_annotation()),
      )
      .finish()
  }
}
impl From<TogiPipeParameter> for SyntaxNode {
  fn from(n: TogiPipeParameter) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiPipeParameter> for SyntaxElement {
  fn from(n: TogiPipeParameter) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiPropagateExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PROPAGATE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PROPAGATE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiPropagateExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiPropagateExpression")
      .field("argument", &support::DebugSyntaxResult(self.argument()))
      .field(
        "question_token",
        &support::DebugSyntaxResult(self.question_token()),
      )
      .finish()
  }
}
impl From<TogiPropagateExpression> for SyntaxNode {
  fn from(n: TogiPropagateExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiPropagateExpression> for SyntaxElement {
  fn from(n: TogiPropagateExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRangeExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RANGE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RANGE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRangeExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRangeExpression")
      .field("start", &support::DebugSyntaxResult(self.start()))
      .field("operator", &support::DebugSyntaxResult(self.operator()))
      .field("end", &support::DebugSyntaxResult(self.end()))
      .finish()
  }
}
impl From<TogiRangeExpression> for SyntaxNode {
  fn from(n: TogiRangeExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRangeExpression> for SyntaxElement {
  fn from(n: TogiRangeExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRangePattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RANGE_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RANGE_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRangePattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRangePattern")
      .field("start", &support::DebugSyntaxResult(self.start()))
      .field("operator", &support::DebugSyntaxResult(self.operator()))
      .field("end", &support::DebugSyntaxResult(self.end()))
      .finish()
  }
}
impl From<TogiRangePattern> for SyntaxNode {
  fn from(n: TogiRangePattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRangePattern> for SyntaxElement {
  fn from(n: TogiRangePattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRecordExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RECORD_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RECORD_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRecordExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRecordExpression")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("members", &self.members())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiRecordExpression> for SyntaxNode {
  fn from(n: TogiRecordExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRecordExpression> for SyntaxElement {
  fn from(n: TogiRecordExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRecordField {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RECORD_FIELD as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RECORD_FIELD
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRecordField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRecordField")
      .field("key", &support::DebugSyntaxResult(self.key()))
      .field(
        "colon_token",
        &support::DebugSyntaxResult(self.colon_token()),
      )
      .field("value", &support::DebugSyntaxResult(self.value()))
      .finish()
  }
}
impl From<TogiRecordField> for SyntaxNode {
  fn from(n: TogiRecordField) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRecordField> for SyntaxElement {
  fn from(n: TogiRecordField) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRecordPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RECORD_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RECORD_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRecordPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRecordPattern")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("fields", &self.fields())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiRecordPattern> for SyntaxNode {
  fn from(n: TogiRecordPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRecordPattern> for SyntaxElement {
  fn from(n: TogiRecordPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRecordPatternField {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RECORD_PATTERN_FIELD as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RECORD_PATTERN_FIELD
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRecordPatternField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRecordPatternField")
      .field("key", &support::DebugSyntaxResult(self.key()))
      .field(
        "colon_token",
        &support::DebugSyntaxResult(self.colon_token()),
      )
      .field("pattern", &support::DebugSyntaxResult(self.pattern()))
      .finish()
  }
}
impl From<TogiRecordPatternField> for SyntaxNode {
  fn from(n: TogiRecordPatternField) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRecordPatternField> for SyntaxElement {
  fn from(n: TogiRecordPatternField) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRecordType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RECORD_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RECORD_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRecordType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRecordType")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field("fields", &self.fields())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .finish()
  }
}
impl From<TogiRecordType> for SyntaxNode {
  fn from(n: TogiRecordType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRecordType> for SyntaxElement {
  fn from(n: TogiRecordType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiReferenceType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_REFERENCE_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_REFERENCE_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiReferenceType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiReferenceType")
      .field("names", &self.names())
      .field(
        "type_arguments",
        &support::DebugOptionalElement(self.type_arguments()),
      )
      .finish()
  }
}
impl From<TogiReferenceType> for SyntaxNode {
  fn from(n: TogiReferenceType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiReferenceType> for SyntaxElement {
  fn from(n: TogiReferenceType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRefinementType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_REFINEMENT_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_REFINEMENT_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRefinementType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRefinementType")
      .field("ty", &support::DebugSyntaxResult(self.ty()))
      .field(
        "where_token",
        &support::DebugSyntaxResult(self.where_token()),
      )
      .field("predicate", &support::DebugSyntaxResult(self.predicate()))
      .finish()
  }
}
impl From<TogiRefinementType> for SyntaxNode {
  fn from(n: TogiRefinementType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRefinementType> for SyntaxElement {
  fn from(n: TogiRefinementType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiRestPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_REST_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_REST_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiRestPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiRestPattern")
      .field("dot2_token", &support::DebugSyntaxResult(self.dot2_token()))
      .finish()
  }
}
impl From<TogiRestPattern> for SyntaxNode {
  fn from(n: TogiRestPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiRestPattern> for SyntaxElement {
  fn from(n: TogiRestPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiReturnClause {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RETURN_CLAUSE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RETURN_CLAUSE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiReturnClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiReturnClause")
      .field(
        "return_token",
        &support::DebugSyntaxResult(self.return_token()),
      )
      .field("parameters", &support::DebugSyntaxResult(self.parameters()))
      .field(
        "fat_arrow_token",
        &support::DebugSyntaxResult(self.fat_arrow_token()),
      )
      .field("body", &support::DebugSyntaxResult(self.body()))
      .field(
        "comma_token",
        &support::DebugOptionalElement(self.comma_token()),
      )
      .finish()
  }
}
impl From<TogiReturnClause> for SyntaxNode {
  fn from(n: TogiReturnClause) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiReturnClause> for SyntaxElement {
  fn from(n: TogiReturnClause) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiReturnExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RETURN_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RETURN_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiReturnExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiReturnExpression")
      .field(
        "return_token",
        &support::DebugSyntaxResult(self.return_token()),
      )
      .field("value", &support::DebugOptionalElement(self.value()))
      .finish()
  }
}
impl From<TogiReturnExpression> for SyntaxNode {
  fn from(n: TogiReturnExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiReturnExpression> for SyntaxElement {
  fn from(n: TogiReturnExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiReturnStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RETURN_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RETURN_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiReturnStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiReturnStatement")
      .field(
        "return_token",
        &support::DebugSyntaxResult(self.return_token()),
      )
      .field("value", &support::DebugOptionalElement(self.value()))
      .finish()
  }
}
impl From<TogiReturnStatement> for SyntaxNode {
  fn from(n: TogiReturnStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiReturnStatement> for SyntaxElement {
  fn from(n: TogiReturnStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiReturnType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RETURN_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RETURN_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiReturnType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiReturnType")
      .field(
        "thin_arrow_token",
        &support::DebugSyntaxResult(self.thin_arrow_token()),
      )
      .field("ty", &support::DebugSyntaxResult(self.ty()))
      .finish()
  }
}
impl From<TogiReturnType> for SyntaxNode {
  fn from(n: TogiReturnType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiReturnType> for SyntaxElement {
  fn from(n: TogiReturnType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiSelf {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_SELF as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_SELF
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiSelf {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiSelf")
      .field("self_token", &support::DebugSyntaxResult(self.self_token()))
      .finish()
  }
}
impl From<TogiSelf> for SyntaxNode {
  fn from(n: TogiSelf) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiSelf> for SyntaxElement {
  fn from(n: TogiSelf) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiShorthandRecordField {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_SHORTHAND_RECORD_FIELD as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_SHORTHAND_RECORD_FIELD
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiShorthandRecordField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiShorthandRecordField")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .finish()
  }
}
impl From<TogiShorthandRecordField> for SyntaxNode {
  fn from(n: TogiShorthandRecordField) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiShorthandRecordField> for SyntaxElement {
  fn from(n: TogiShorthandRecordField) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiSpreadExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_SPREAD_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_SPREAD_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiSpreadExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiSpreadExpression")
      .field("dot3_token", &support::DebugSyntaxResult(self.dot3_token()))
      .field("argument", &support::DebugSyntaxResult(self.argument()))
      .finish()
  }
}
impl From<TogiSpreadExpression> for SyntaxNode {
  fn from(n: TogiSpreadExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiSpreadExpression> for SyntaxElement {
  fn from(n: TogiSpreadExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiStringLiteralExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_STRING_LITERAL_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_STRING_LITERAL_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiStringLiteralExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiStringLiteralExpression")
      .field(
        "value_token",
        &support::DebugSyntaxResult(self.value_token()),
      )
      .finish()
  }
}
impl From<TogiStringLiteralExpression> for SyntaxNode {
  fn from(n: TogiStringLiteralExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiStringLiteralExpression> for SyntaxElement {
  fn from(n: TogiStringLiteralExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiStructDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_STRUCT_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_STRUCT_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiStructDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiStructDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugOptionalElement(self.export_token()),
      )
      .field(
        "struct_token",
        &support::DebugSyntaxResult(self.struct_token()),
      )
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "type_parameters",
        &support::DebugOptionalElement(self.type_parameters()),
      )
      .field("fields", &support::DebugOptionalElement(self.fields()))
      .finish()
  }
}
impl From<TogiStructDeclaration> for SyntaxNode {
  fn from(n: TogiStructDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiStructDeclaration> for SyntaxElement {
  fn from(n: TogiStructDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiStructFields {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_STRUCT_FIELDS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_STRUCT_FIELDS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiStructFields {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiStructFields")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("fields", &self.fields())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiStructFields> for SyntaxNode {
  fn from(n: TogiStructFields) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiStructFields> for SyntaxElement {
  fn from(n: TogiStructFields) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTaggedTemplateExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TAGGED_TEMPLATE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TAGGED_TEMPLATE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTaggedTemplateExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTaggedTemplateExpression")
      .field("tag", &support::DebugSyntaxResult(self.tag()))
      .field("template", &support::DebugSyntaxResult(self.template()))
      .finish()
  }
}
impl From<TogiTaggedTemplateExpression> for SyntaxNode {
  fn from(n: TogiTaggedTemplateExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTaggedTemplateExpression> for SyntaxElement {
  fn from(n: TogiTaggedTemplateExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTemplateElement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TEMPLATE_ELEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TEMPLATE_ELEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTemplateElement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTemplateElement")
      .field("expression", &support::DebugSyntaxResult(self.expression()))
      .field("chunk", &support::DebugSyntaxResult(self.chunk()))
      .finish()
  }
}
impl From<TogiTemplateElement> for SyntaxNode {
  fn from(n: TogiTemplateElement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTemplateElement> for SyntaxElement {
  fn from(n: TogiTemplateElement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTemplateExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TEMPLATE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TEMPLATE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTemplateExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTemplateExpression")
      .field("head", &support::DebugSyntaxResult(self.head()))
      .field("elements", &self.elements())
      .finish()
  }
}
impl From<TogiTemplateExpression> for SyntaxNode {
  fn from(n: TogiTemplateExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTemplateExpression> for SyntaxElement {
  fn from(n: TogiTemplateExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTryExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TRY_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TRY_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTryExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTryExpression")
      .field("argument", &support::DebugSyntaxResult(self.argument()))
      .field("dot_token", &support::DebugSyntaxResult(self.dot_token()))
      .field("try_token", &support::DebugSyntaxResult(self.try_token()))
      .finish()
  }
}
impl From<TogiTryExpression> for SyntaxNode {
  fn from(n: TogiTryExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTryExpression> for SyntaxElement {
  fn from(n: TogiTryExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTupleExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TUPLE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TUPLE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTupleExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTupleExpression")
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("elements", &self.elements())
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiTupleExpression> for SyntaxNode {
  fn from(n: TogiTupleExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTupleExpression> for SyntaxElement {
  fn from(n: TogiTupleExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTuplePattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TUPLE_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TUPLE_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTuplePattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTuplePattern")
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("elements", &self.elements())
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiTuplePattern> for SyntaxNode {
  fn from(n: TogiTuplePattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTuplePattern> for SyntaxElement {
  fn from(n: TogiTuplePattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTupleType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TUPLE_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TUPLE_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTupleType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTupleType")
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("elements", &self.elements())
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiTupleType> for SyntaxNode {
  fn from(n: TogiTupleType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTupleType> for SyntaxElement {
  fn from(n: TogiTupleType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTurbofish {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TURBOFISH as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TURBOFISH
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTurbofish {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTurbofish")
      .field(
        "colon2_token",
        &support::DebugSyntaxResult(self.colon2_token()),
      )
      .field("arguments", &support::DebugSyntaxResult(self.arguments()))
      .finish()
  }
}
impl From<TogiTurbofish> for SyntaxNode {
  fn from(n: TogiTurbofish) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTurbofish> for SyntaxElement {
  fn from(n: TogiTurbofish) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTypeAliasDeclaration {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TYPE_ALIAS_DECLARATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TYPE_ALIAS_DECLARATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTypeAliasDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTypeAliasDeclaration")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "export_token",
        &support::DebugOptionalElement(self.export_token()),
      )
      .field("type_token", &support::DebugSyntaxResult(self.type_token()))
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "type_parameters",
        &support::DebugOptionalElement(self.type_parameters()),
      )
      .field("eq_token", &support::DebugSyntaxResult(self.eq_token()))
      .field("ty", &support::DebugSyntaxResult(self.ty()))
      .finish()
  }
}
impl From<TogiTypeAliasDeclaration> for SyntaxNode {
  fn from(n: TogiTypeAliasDeclaration) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTypeAliasDeclaration> for SyntaxElement {
  fn from(n: TogiTypeAliasDeclaration) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTypeAnnotation {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TYPE_ANNOTATION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TYPE_ANNOTATION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTypeAnnotation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTypeAnnotation")
      .field(
        "colon_token",
        &support::DebugSyntaxResult(self.colon_token()),
      )
      .field("ty", &support::DebugSyntaxResult(self.ty()))
      .finish()
  }
}
impl From<TogiTypeAnnotation> for SyntaxNode {
  fn from(n: TogiTypeAnnotation) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTypeAnnotation> for SyntaxElement {
  fn from(n: TogiTypeAnnotation) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTypeArguments {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TYPE_ARGUMENTS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TYPE_ARGUMENTS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTypeArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTypeArguments")
      .field(
        "l_angle_token",
        &support::DebugSyntaxResult(self.l_angle_token()),
      )
      .field("items", &self.items())
      .field(
        "r_angle_token",
        &support::DebugSyntaxResult(self.r_angle_token()),
      )
      .finish()
  }
}
impl From<TogiTypeArguments> for SyntaxNode {
  fn from(n: TogiTypeArguments) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTypeArguments> for SyntaxElement {
  fn from(n: TogiTypeArguments) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTypeBounds {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TYPE_BOUNDS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TYPE_BOUNDS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTypeBounds {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTypeBounds")
      .field(
        "colon_token",
        &support::DebugSyntaxResult(self.colon_token()),
      )
      .field("bounds", &self.bounds())
      .finish()
  }
}
impl From<TogiTypeBounds> for SyntaxNode {
  fn from(n: TogiTypeBounds) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTypeBounds> for SyntaxElement {
  fn from(n: TogiTypeBounds) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiTypeParameters {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TYPE_PARAMETERS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TYPE_PARAMETERS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiTypeParameters {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiTypeParameters")
      .field(
        "l_angle_token",
        &support::DebugSyntaxResult(self.l_angle_token()),
      )
      .field("parameters", &self.parameters())
      .field(
        "r_angle_token",
        &support::DebugSyntaxResult(self.r_angle_token()),
      )
      .finish()
  }
}
impl From<TogiTypeParameters> for SyntaxNode {
  fn from(n: TogiTypeParameters) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiTypeParameters> for SyntaxElement {
  fn from(n: TogiTypeParameters) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiUnaryExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_UNARY_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_UNARY_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiUnaryExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiUnaryExpression")
      .field("operator", &support::DebugSyntaxResult(self.operator()))
      .field("argument", &support::DebugSyntaxResult(self.argument()))
      .finish()
  }
}
impl From<TogiUnaryExpression> for SyntaxNode {
  fn from(n: TogiUnaryExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiUnaryExpression> for SyntaxElement {
  fn from(n: TogiUnaryExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiUnionType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_UNION_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_UNION_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiUnionType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiUnionType")
      .field("types", &self.types())
      .finish()
  }
}
impl From<TogiUnionType> for SyntaxNode {
  fn from(n: TogiUnionType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiUnionType> for SyntaxElement {
  fn from(n: TogiUnionType) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiUnsafeExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_UNSAFE_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_UNSAFE_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiUnsafeExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiUnsafeExpression")
      .field(
        "unsafe_token",
        &support::DebugSyntaxResult(self.unsafe_token()),
      )
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiUnsafeExpression> for SyntaxNode {
  fn from(n: TogiUnsafeExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiUnsafeExpression> for SyntaxElement {
  fn from(n: TogiUnsafeExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiVariantFields {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_VARIANT_FIELDS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_VARIANT_FIELDS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiVariantFields {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiVariantFields")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("fields", &self.fields())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiVariantFields> for SyntaxNode {
  fn from(n: TogiVariantFields) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiVariantFields> for SyntaxElement {
  fn from(n: TogiVariantFields) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiVariantPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_VARIANT_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_VARIANT_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiVariantPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiVariantPattern")
      .field("segments", &self.segments())
      .field(
        "arguments",
        &support::DebugOptionalElement(self.arguments()),
      )
      .finish()
  }
}
impl From<TogiVariantPattern> for SyntaxNode {
  fn from(n: TogiVariantPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiVariantPattern> for SyntaxElement {
  fn from(n: TogiVariantPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiVariantPatternArguments {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_VARIANT_PATTERN_ARGUMENTS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_VARIANT_PATTERN_ARGUMENTS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiVariantPatternArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiVariantPatternArguments")
      .field(
        "l_curly_token",
        &support::DebugSyntaxResult(self.l_curly_token()),
      )
      .field(
        "l_paren_token",
        &support::DebugSyntaxResult(self.l_paren_token()),
      )
      .field("fields", &self.fields())
      .field(
        "r_curly_token",
        &support::DebugSyntaxResult(self.r_curly_token()),
      )
      .field(
        "r_paren_token",
        &support::DebugSyntaxResult(self.r_paren_token()),
      )
      .finish()
  }
}
impl From<TogiVariantPatternArguments> for SyntaxNode {
  fn from(n: TogiVariantPatternArguments) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiVariantPatternArguments> for SyntaxElement {
  fn from(n: TogiVariantPatternArguments) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiVariantPatternField {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_VARIANT_PATTERN_FIELD as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_VARIANT_PATTERN_FIELD
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiVariantPatternField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiVariantPatternField")
      .field("name", &support::DebugSyntaxResult(self.name()))
      .field(
        "colon_token",
        &support::DebugSyntaxResult(self.colon_token()),
      )
      .field("pattern", &support::DebugSyntaxResult(self.pattern()))
      .finish()
  }
}
impl From<TogiVariantPatternField> for SyntaxNode {
  fn from(n: TogiVariantPatternField) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiVariantPatternField> for SyntaxElement {
  fn from(n: TogiVariantPatternField) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiWhileStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_WHILE_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_WHILE_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiWhileStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiWhileStatement")
      .field(
        "attributes",
        &support::DebugOptionalElement(self.attributes()),
      )
      .field(
        "while_token",
        &support::DebugSyntaxResult(self.while_token()),
      )
      .field("condition", &support::DebugSyntaxResult(self.condition()))
      .field("body", &support::DebugSyntaxResult(self.body()))
      .finish()
  }
}
impl From<TogiWhileStatement> for SyntaxNode {
  fn from(n: TogiWhileStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiWhileStatement> for SyntaxElement {
  fn from(n: TogiWhileStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
impl AstNode for TogiWildcardPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_WILDCARD_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_WILDCARD_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiWildcardPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiWildcardPattern")
      .field(
        "value_token",
        &support::DebugSyntaxResult(self.value_token()),
      )
      .finish()
  }
}
impl From<TogiWildcardPattern> for SyntaxNode {
  fn from(n: TogiWildcardPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiWildcardPattern> for SyntaxElement {
  fn from(n: TogiWildcardPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
impl From<TogiNamedArgument> for AnyTogiArgument {
  fn from(node: TogiNamedArgument) -> AnyTogiArgument {
    AnyTogiArgument::TogiNamedArgument(node)
  }
}
impl AstNode for AnyTogiArgument {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    AnyTogiExpression::KIND_SET.union(TogiNamedArgument::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    match kind {
      TOGI_NAMED_ARGUMENT => true,
      k if AnyTogiExpression::can_cast(k) => true,
      _ => false,
    }
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_NAMED_ARGUMENT => AnyTogiArgument::TogiNamedArgument(TogiNamedArgument { syntax }),
      _ => {
        if let Some(any_togi_expression) = AnyTogiExpression::cast(syntax) {
          return Some(AnyTogiArgument::AnyTogiExpression(any_togi_expression));
        }
        return None;
      },
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiArgument::TogiNamedArgument(it) => &it.syntax,
      AnyTogiArgument::AnyTogiExpression(it) => it.syntax(),
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiArgument::TogiNamedArgument(it) => it.syntax,
      AnyTogiArgument::AnyTogiExpression(it) => it.into_syntax(),
    }
  }
}
impl std::fmt::Debug for AnyTogiArgument {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiArgument::AnyTogiExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiArgument::TogiNamedArgument(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiArgument> for SyntaxNode {
  fn from(n: AnyTogiArgument) -> SyntaxNode {
    match n {
      AnyTogiArgument::AnyTogiExpression(it) => it.into(),
      AnyTogiArgument::TogiNamedArgument(it) => it.into(),
    }
  }
}
impl From<AnyTogiArgument> for SyntaxElement {
  fn from(n: AnyTogiArgument) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiBlockExpression> for AnyTogiArmBody {
  fn from(node: TogiBlockExpression) -> AnyTogiArmBody {
    AnyTogiArmBody::TogiBlockExpression(node)
  }
}
impl AstNode for AnyTogiArmBody {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    AnyTogiExpression::KIND_SET.union(TogiBlockExpression::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    match kind {
      TOGI_BLOCK_EXPRESSION => true,
      k if AnyTogiExpression::can_cast(k) => true,
      _ => false,
    }
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_BLOCK_EXPRESSION => AnyTogiArmBody::TogiBlockExpression(TogiBlockExpression { syntax }),
      _ => {
        if let Some(any_togi_expression) = AnyTogiExpression::cast(syntax) {
          return Some(AnyTogiArmBody::AnyTogiExpression(any_togi_expression));
        }
        return None;
      },
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiArmBody::TogiBlockExpression(it) => &it.syntax,
      AnyTogiArmBody::AnyTogiExpression(it) => it.syntax(),
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiArmBody::TogiBlockExpression(it) => it.syntax,
      AnyTogiArmBody::AnyTogiExpression(it) => it.into_syntax(),
    }
  }
}
impl std::fmt::Debug for AnyTogiArmBody {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiArmBody::AnyTogiExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiArmBody::TogiBlockExpression(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiArmBody> for SyntaxNode {
  fn from(n: AnyTogiArmBody) -> SyntaxNode {
    match n {
      AnyTogiArmBody::AnyTogiExpression(it) => it.into(),
      AnyTogiArmBody::TogiBlockExpression(it) => it.into(),
    }
  }
}
impl From<AnyTogiArmBody> for SyntaxElement {
  fn from(n: AnyTogiArmBody) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiArrayRestPattern> for AnyTogiArrayPatternElement {
  fn from(node: TogiArrayRestPattern) -> AnyTogiArrayPatternElement {
    AnyTogiArrayPatternElement::TogiArrayRestPattern(node)
  }
}
impl AstNode for AnyTogiArrayPatternElement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    AnyTogiPattern::KIND_SET.union(TogiArrayRestPattern::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    match kind {
      TOGI_ARRAY_REST_PATTERN => true,
      k if AnyTogiPattern::can_cast(k) => true,
      _ => false,
    }
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_ARRAY_REST_PATTERN =>
        AnyTogiArrayPatternElement::TogiArrayRestPattern(TogiArrayRestPattern { syntax }),
      _ => {
        if let Some(any_togi_pattern) = AnyTogiPattern::cast(syntax) {
          return Some(AnyTogiArrayPatternElement::AnyTogiPattern(any_togi_pattern));
        }
        return None;
      },
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiArrayPatternElement::TogiArrayRestPattern(it) => &it.syntax,
      AnyTogiArrayPatternElement::AnyTogiPattern(it) => it.syntax(),
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiArrayPatternElement::TogiArrayRestPattern(it) => it.syntax,
      AnyTogiArrayPatternElement::AnyTogiPattern(it) => it.into_syntax(),
    }
  }
}
impl std::fmt::Debug for AnyTogiArrayPatternElement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiArrayPatternElement::AnyTogiPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiArrayPatternElement::TogiArrayRestPattern(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiArrayPatternElement> for SyntaxNode {
  fn from(n: AnyTogiArrayPatternElement) -> SyntaxNode {
    match n {
      AnyTogiArrayPatternElement::AnyTogiPattern(it) => it.into(),
      AnyTogiArrayPatternElement::TogiArrayRestPattern(it) => it.into(),
    }
  }
}
impl From<AnyTogiArrayPatternElement> for SyntaxElement {
  fn from(n: AnyTogiArrayPatternElement) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiAttributeAssignment> for AnyTogiAttributeArgument {
  fn from(node: TogiAttributeAssignment) -> AnyTogiAttributeArgument {
    AnyTogiAttributeArgument::TogiAttributeAssignment(node)
  }
}
impl AstNode for AnyTogiAttributeArgument {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    AnyTogiExpression::KIND_SET.union(TogiAttributeAssignment::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    match kind {
      TOGI_ATTRIBUTE_ASSIGNMENT => true,
      k if AnyTogiExpression::can_cast(k) => true,
      _ => false,
    }
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_ATTRIBUTE_ASSIGNMENT =>
        AnyTogiAttributeArgument::TogiAttributeAssignment(TogiAttributeAssignment { syntax }),
      _ => {
        if let Some(any_togi_expression) = AnyTogiExpression::cast(syntax) {
          return Some(AnyTogiAttributeArgument::AnyTogiExpression(
            any_togi_expression,
          ));
        }
        return None;
      },
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiAttributeArgument::TogiAttributeAssignment(it) => &it.syntax,
      AnyTogiAttributeArgument::AnyTogiExpression(it) => it.syntax(),
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiAttributeArgument::TogiAttributeAssignment(it) => it.syntax,
      AnyTogiAttributeArgument::AnyTogiExpression(it) => it.into_syntax(),
    }
  }
}
impl std::fmt::Debug for AnyTogiAttributeArgument {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiAttributeArgument::AnyTogiExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiAttributeArgument::TogiAttributeAssignment(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiAttributeArgument> for SyntaxNode {
  fn from(n: AnyTogiAttributeArgument) -> SyntaxNode {
    match n {
      AnyTogiAttributeArgument::AnyTogiExpression(it) => it.into(),
      AnyTogiAttributeArgument::TogiAttributeAssignment(it) => it.into(),
    }
  }
}
impl From<AnyTogiAttributeArgument> for SyntaxElement {
  fn from(n: AnyTogiAttributeArgument) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiParameter> for AnyTogiClosureParameters {
  fn from(node: TogiParameter) -> AnyTogiClosureParameters {
    AnyTogiClosureParameters::TogiParameter(node)
  }
}
impl From<TogiParameters> for AnyTogiClosureParameters {
  fn from(node: TogiParameters) -> AnyTogiClosureParameters {
    AnyTogiClosureParameters::TogiParameters(node)
  }
}
impl AstNode for AnyTogiClosureParameters {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiParameter::KIND_SET.union(TogiParameters::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_PARAMETER | TOGI_PARAMETERS)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_PARAMETER => AnyTogiClosureParameters::TogiParameter(TogiParameter { syntax }),
      TOGI_PARAMETERS => AnyTogiClosureParameters::TogiParameters(TogiParameters { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiClosureParameters::TogiParameter(it) => &it.syntax,
      AnyTogiClosureParameters::TogiParameters(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiClosureParameters::TogiParameter(it) => it.syntax,
      AnyTogiClosureParameters::TogiParameters(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiClosureParameters {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiClosureParameters::TogiParameter(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiClosureParameters::TogiParameters(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiClosureParameters> for SyntaxNode {
  fn from(n: AnyTogiClosureParameters) -> SyntaxNode {
    match n {
      AnyTogiClosureParameters::TogiParameter(it) => it.into(),
      AnyTogiClosureParameters::TogiParameters(it) => it.into(),
    }
  }
}
impl From<AnyTogiClosureParameters> for SyntaxElement {
  fn from(n: AnyTogiClosureParameters) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiEffectCtlOperation> for AnyTogiEffectOperation {
  fn from(node: TogiEffectCtlOperation) -> AnyTogiEffectOperation {
    AnyTogiEffectOperation::TogiEffectCtlOperation(node)
  }
}
impl From<TogiEffectFnOperation> for AnyTogiEffectOperation {
  fn from(node: TogiEffectFnOperation) -> AnyTogiEffectOperation {
    AnyTogiEffectOperation::TogiEffectFnOperation(node)
  }
}
impl AstNode for AnyTogiEffectOperation {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiEffectCtlOperation::KIND_SET.union(TogiEffectFnOperation::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_EFFECT_CTL_OPERATION | TOGI_EFFECT_FN_OPERATION)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_EFFECT_CTL_OPERATION =>
        AnyTogiEffectOperation::TogiEffectCtlOperation(TogiEffectCtlOperation { syntax }),
      TOGI_EFFECT_FN_OPERATION =>
        AnyTogiEffectOperation::TogiEffectFnOperation(TogiEffectFnOperation { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiEffectOperation::TogiEffectCtlOperation(it) => &it.syntax,
      AnyTogiEffectOperation::TogiEffectFnOperation(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiEffectOperation::TogiEffectCtlOperation(it) => it.syntax,
      AnyTogiEffectOperation::TogiEffectFnOperation(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiEffectOperation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiEffectOperation::TogiEffectCtlOperation(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiEffectOperation::TogiEffectFnOperation(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiEffectOperation> for SyntaxNode {
  fn from(n: AnyTogiEffectOperation) -> SyntaxNode {
    match n {
      AnyTogiEffectOperation::TogiEffectCtlOperation(it) => it.into(),
      AnyTogiEffectOperation::TogiEffectFnOperation(it) => it.into(),
    }
  }
}
impl From<AnyTogiEffectOperation> for SyntaxElement {
  fn from(n: AnyTogiEffectOperation) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiEffect> for AnyTogiEffectTerm {
  fn from(node: TogiEffect) -> AnyTogiEffectTerm {
    AnyTogiEffectTerm::TogiEffect(node)
  }
}
impl From<TogiEffectSum> for AnyTogiEffectTerm {
  fn from(node: TogiEffectSum) -> AnyTogiEffectTerm {
    AnyTogiEffectTerm::TogiEffectSum(node)
  }
}
impl AstNode for AnyTogiEffectTerm {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiEffect::KIND_SET.union(TogiEffectSum::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_EFFECT | TOGI_EFFECT_SUM)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_EFFECT => AnyTogiEffectTerm::TogiEffect(TogiEffect { syntax }),
      TOGI_EFFECT_SUM => AnyTogiEffectTerm::TogiEffectSum(TogiEffectSum { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiEffectTerm::TogiEffect(it) => &it.syntax,
      AnyTogiEffectTerm::TogiEffectSum(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiEffectTerm::TogiEffect(it) => it.syntax,
      AnyTogiEffectTerm::TogiEffectSum(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiEffectTerm {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiEffectTerm::TogiEffect(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiEffectTerm::TogiEffectSum(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiEffectTerm> for SyntaxNode {
  fn from(n: AnyTogiEffectTerm) -> SyntaxNode {
    match n {
      AnyTogiEffectTerm::TogiEffect(it) => it.into(),
      AnyTogiEffectTerm::TogiEffectSum(it) => it.into(),
    }
  }
}
impl From<AnyTogiEffectTerm> for SyntaxElement {
  fn from(n: AnyTogiEffectTerm) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiBlockExpression> for AnyTogiElseBody {
  fn from(node: TogiBlockExpression) -> AnyTogiElseBody {
    AnyTogiElseBody::TogiBlockExpression(node)
  }
}
impl From<TogiIfExpression> for AnyTogiElseBody {
  fn from(node: TogiIfExpression) -> AnyTogiElseBody {
    AnyTogiElseBody::TogiIfExpression(node)
  }
}
impl AstNode for AnyTogiElseBody {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiBlockExpression::KIND_SET.union(TogiIfExpression::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_BLOCK_EXPRESSION | TOGI_IF_EXPRESSION)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_BLOCK_EXPRESSION => AnyTogiElseBody::TogiBlockExpression(TogiBlockExpression { syntax }),
      TOGI_IF_EXPRESSION => AnyTogiElseBody::TogiIfExpression(TogiIfExpression { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiElseBody::TogiBlockExpression(it) => &it.syntax,
      AnyTogiElseBody::TogiIfExpression(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiElseBody::TogiBlockExpression(it) => it.syntax,
      AnyTogiElseBody::TogiIfExpression(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiElseBody {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiElseBody::TogiBlockExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiElseBody::TogiIfExpression(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiElseBody> for SyntaxNode {
  fn from(n: AnyTogiElseBody) -> SyntaxNode {
    match n {
      AnyTogiElseBody::TogiBlockExpression(it) => it.into(),
      AnyTogiElseBody::TogiIfExpression(it) => it.into(),
    }
  }
}
impl From<AnyTogiElseBody> for SyntaxElement {
  fn from(n: AnyTogiElseBody) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiArrayExpression> for AnyTogiExpression {
  fn from(node: TogiArrayExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiArrayExpression(node)
  }
}
impl From<TogiAwaitExpression> for AnyTogiExpression {
  fn from(node: TogiAwaitExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiAwaitExpression(node)
  }
}
impl From<TogiBinaryExpression> for AnyTogiExpression {
  fn from(node: TogiBinaryExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiBinaryExpression(node)
  }
}
impl From<TogiBogusExpression> for AnyTogiExpression {
  fn from(node: TogiBogusExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiBogusExpression(node)
  }
}
impl From<TogiBooleanLiteralExpression> for AnyTogiExpression {
  fn from(node: TogiBooleanLiteralExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiBooleanLiteralExpression(node)
  }
}
impl From<TogiBreakExpression> for AnyTogiExpression {
  fn from(node: TogiBreakExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiBreakExpression(node)
  }
}
impl From<TogiCallExpression> for AnyTogiExpression {
  fn from(node: TogiCallExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiCallExpression(node)
  }
}
impl From<TogiCastExpression> for AnyTogiExpression {
  fn from(node: TogiCastExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiCastExpression(node)
  }
}
impl From<TogiClosureExpression> for AnyTogiExpression {
  fn from(node: TogiClosureExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiClosureExpression(node)
  }
}
impl From<TogiComposeExpression> for AnyTogiExpression {
  fn from(node: TogiComposeExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiComposeExpression(node)
  }
}
impl From<TogiContinueExpression> for AnyTogiExpression {
  fn from(node: TogiContinueExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiContinueExpression(node)
  }
}
impl From<TogiFnClosureExpression> for AnyTogiExpression {
  fn from(node: TogiFnClosureExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiFnClosureExpression(node)
  }
}
impl From<TogiHandleExpression> for AnyTogiExpression {
  fn from(node: TogiHandleExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiHandleExpression(node)
  }
}
impl From<TogiIfExpression> for AnyTogiExpression {
  fn from(node: TogiIfExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiIfExpression(node)
  }
}
impl From<TogiImportMetaExpression> for AnyTogiExpression {
  fn from(node: TogiImportMetaExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiImportMetaExpression(node)
  }
}
impl From<TogiIndexExpression> for AnyTogiExpression {
  fn from(node: TogiIndexExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiIndexExpression(node)
  }
}
impl From<TogiJsxElementExpression> for AnyTogiExpression {
  fn from(node: TogiJsxElementExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiJsxElementExpression(node)
  }
}
impl From<TogiJsxFragmentExpression> for AnyTogiExpression {
  fn from(node: TogiJsxFragmentExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiJsxFragmentExpression(node)
  }
}
impl From<TogiJsxSelfClosingElementExpression> for AnyTogiExpression {
  fn from(node: TogiJsxSelfClosingElementExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiJsxSelfClosingElementExpression(node)
  }
}
impl From<TogiMatchExpression> for AnyTogiExpression {
  fn from(node: TogiMatchExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiMatchExpression(node)
  }
}
impl From<TogiMemberExpression> for AnyTogiExpression {
  fn from(node: TogiMemberExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiMemberExpression(node)
  }
}
impl From<TogiNewExpression> for AnyTogiExpression {
  fn from(node: TogiNewExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiNewExpression(node)
  }
}
impl From<TogiNumberLiteralExpression> for AnyTogiExpression {
  fn from(node: TogiNumberLiteralExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiNumberLiteralExpression(node)
  }
}
impl From<TogiParenthesizedExpression> for AnyTogiExpression {
  fn from(node: TogiParenthesizedExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiParenthesizedExpression(node)
  }
}
impl From<TogiPathExpression> for AnyTogiExpression {
  fn from(node: TogiPathExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiPathExpression(node)
  }
}
impl From<TogiPipeClosureExpression> for AnyTogiExpression {
  fn from(node: TogiPipeClosureExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiPipeClosureExpression(node)
  }
}
impl From<TogiPipeExpression> for AnyTogiExpression {
  fn from(node: TogiPipeExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiPipeExpression(node)
  }
}
impl From<TogiPropagateExpression> for AnyTogiExpression {
  fn from(node: TogiPropagateExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiPropagateExpression(node)
  }
}
impl From<TogiRangeExpression> for AnyTogiExpression {
  fn from(node: TogiRangeExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiRangeExpression(node)
  }
}
impl From<TogiRecordExpression> for AnyTogiExpression {
  fn from(node: TogiRecordExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiRecordExpression(node)
  }
}
impl From<TogiReturnExpression> for AnyTogiExpression {
  fn from(node: TogiReturnExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiReturnExpression(node)
  }
}
impl From<TogiSpreadExpression> for AnyTogiExpression {
  fn from(node: TogiSpreadExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiSpreadExpression(node)
  }
}
impl From<TogiStringLiteralExpression> for AnyTogiExpression {
  fn from(node: TogiStringLiteralExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiStringLiteralExpression(node)
  }
}
impl From<TogiTaggedTemplateExpression> for AnyTogiExpression {
  fn from(node: TogiTaggedTemplateExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiTaggedTemplateExpression(node)
  }
}
impl From<TogiTemplateExpression> for AnyTogiExpression {
  fn from(node: TogiTemplateExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiTemplateExpression(node)
  }
}
impl From<TogiTryExpression> for AnyTogiExpression {
  fn from(node: TogiTryExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiTryExpression(node)
  }
}
impl From<TogiTupleExpression> for AnyTogiExpression {
  fn from(node: TogiTupleExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiTupleExpression(node)
  }
}
impl From<TogiUnaryExpression> for AnyTogiExpression {
  fn from(node: TogiUnaryExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiUnaryExpression(node)
  }
}
impl From<TogiUnsafeExpression> for AnyTogiExpression {
  fn from(node: TogiUnsafeExpression) -> AnyTogiExpression {
    AnyTogiExpression::TogiUnsafeExpression(node)
  }
}
impl AstNode for AnyTogiExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiArrayExpression::KIND_SET
    .union(TogiAwaitExpression::KIND_SET)
    .union(TogiBinaryExpression::KIND_SET)
    .union(TogiBogusExpression::KIND_SET)
    .union(TogiBooleanLiteralExpression::KIND_SET)
    .union(TogiBreakExpression::KIND_SET)
    .union(TogiCallExpression::KIND_SET)
    .union(TogiCastExpression::KIND_SET)
    .union(TogiClosureExpression::KIND_SET)
    .union(TogiComposeExpression::KIND_SET)
    .union(TogiContinueExpression::KIND_SET)
    .union(TogiFnClosureExpression::KIND_SET)
    .union(TogiHandleExpression::KIND_SET)
    .union(TogiIfExpression::KIND_SET)
    .union(TogiImportMetaExpression::KIND_SET)
    .union(TogiIndexExpression::KIND_SET)
    .union(TogiJsxElementExpression::KIND_SET)
    .union(TogiJsxFragmentExpression::KIND_SET)
    .union(TogiJsxSelfClosingElementExpression::KIND_SET)
    .union(TogiMatchExpression::KIND_SET)
    .union(TogiMemberExpression::KIND_SET)
    .union(TogiNewExpression::KIND_SET)
    .union(TogiNumberLiteralExpression::KIND_SET)
    .union(TogiParenthesizedExpression::KIND_SET)
    .union(TogiPathExpression::KIND_SET)
    .union(TogiPipeClosureExpression::KIND_SET)
    .union(TogiPipeExpression::KIND_SET)
    .union(TogiPropagateExpression::KIND_SET)
    .union(TogiRangeExpression::KIND_SET)
    .union(TogiRecordExpression::KIND_SET)
    .union(TogiReturnExpression::KIND_SET)
    .union(TogiSpreadExpression::KIND_SET)
    .union(TogiStringLiteralExpression::KIND_SET)
    .union(TogiTaggedTemplateExpression::KIND_SET)
    .union(TogiTemplateExpression::KIND_SET)
    .union(TogiTryExpression::KIND_SET)
    .union(TogiTupleExpression::KIND_SET)
    .union(TogiUnaryExpression::KIND_SET)
    .union(TogiUnsafeExpression::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_ARRAY_EXPRESSION
        | TOGI_AWAIT_EXPRESSION
        | TOGI_BINARY_EXPRESSION
        | TOGI_BOGUS_EXPRESSION
        | TOGI_BOOLEAN_LITERAL_EXPRESSION
        | TOGI_BREAK_EXPRESSION
        | TOGI_CALL_EXPRESSION
        | TOGI_CAST_EXPRESSION
        | TOGI_CLOSURE_EXPRESSION
        | TOGI_COMPOSE_EXPRESSION
        | TOGI_CONTINUE_EXPRESSION
        | TOGI_FN_CLOSURE_EXPRESSION
        | TOGI_HANDLE_EXPRESSION
        | TOGI_IF_EXPRESSION
        | TOGI_IMPORT_META_EXPRESSION
        | TOGI_INDEX_EXPRESSION
        | TOGI_JSX_ELEMENT_EXPRESSION
        | TOGI_JSX_FRAGMENT_EXPRESSION
        | TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION
        | TOGI_MATCH_EXPRESSION
        | TOGI_MEMBER_EXPRESSION
        | TOGI_NEW_EXPRESSION
        | TOGI_NUMBER_LITERAL_EXPRESSION
        | TOGI_PARENTHESIZED_EXPRESSION
        | TOGI_PATH_EXPRESSION
        | TOGI_PIPE_CLOSURE_EXPRESSION
        | TOGI_PIPE_EXPRESSION
        | TOGI_PROPAGATE_EXPRESSION
        | TOGI_RANGE_EXPRESSION
        | TOGI_RECORD_EXPRESSION
        | TOGI_RETURN_EXPRESSION
        | TOGI_SPREAD_EXPRESSION
        | TOGI_STRING_LITERAL_EXPRESSION
        | TOGI_TAGGED_TEMPLATE_EXPRESSION
        | TOGI_TEMPLATE_EXPRESSION
        | TOGI_TRY_EXPRESSION
        | TOGI_TUPLE_EXPRESSION
        | TOGI_UNARY_EXPRESSION
        | TOGI_UNSAFE_EXPRESSION
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_ARRAY_EXPRESSION =>
        AnyTogiExpression::TogiArrayExpression(TogiArrayExpression { syntax }),
      TOGI_AWAIT_EXPRESSION =>
        AnyTogiExpression::TogiAwaitExpression(TogiAwaitExpression { syntax }),
      TOGI_BINARY_EXPRESSION =>
        AnyTogiExpression::TogiBinaryExpression(TogiBinaryExpression { syntax }),
      TOGI_BOGUS_EXPRESSION =>
        AnyTogiExpression::TogiBogusExpression(TogiBogusExpression { syntax }),
      TOGI_BOOLEAN_LITERAL_EXPRESSION =>
        AnyTogiExpression::TogiBooleanLiteralExpression(TogiBooleanLiteralExpression { syntax }),
      TOGI_BREAK_EXPRESSION =>
        AnyTogiExpression::TogiBreakExpression(TogiBreakExpression { syntax }),
      TOGI_CALL_EXPRESSION => AnyTogiExpression::TogiCallExpression(TogiCallExpression { syntax }),
      TOGI_CAST_EXPRESSION => AnyTogiExpression::TogiCastExpression(TogiCastExpression { syntax }),
      TOGI_CLOSURE_EXPRESSION =>
        AnyTogiExpression::TogiClosureExpression(TogiClosureExpression { syntax }),
      TOGI_COMPOSE_EXPRESSION =>
        AnyTogiExpression::TogiComposeExpression(TogiComposeExpression { syntax }),
      TOGI_CONTINUE_EXPRESSION =>
        AnyTogiExpression::TogiContinueExpression(TogiContinueExpression { syntax }),
      TOGI_FN_CLOSURE_EXPRESSION =>
        AnyTogiExpression::TogiFnClosureExpression(TogiFnClosureExpression { syntax }),
      TOGI_HANDLE_EXPRESSION =>
        AnyTogiExpression::TogiHandleExpression(TogiHandleExpression { syntax }),
      TOGI_IF_EXPRESSION => AnyTogiExpression::TogiIfExpression(TogiIfExpression { syntax }),
      TOGI_IMPORT_META_EXPRESSION =>
        AnyTogiExpression::TogiImportMetaExpression(TogiImportMetaExpression { syntax }),
      TOGI_INDEX_EXPRESSION =>
        AnyTogiExpression::TogiIndexExpression(TogiIndexExpression { syntax }),
      TOGI_JSX_ELEMENT_EXPRESSION =>
        AnyTogiExpression::TogiJsxElementExpression(TogiJsxElementExpression { syntax }),
      TOGI_JSX_FRAGMENT_EXPRESSION =>
        AnyTogiExpression::TogiJsxFragmentExpression(TogiJsxFragmentExpression { syntax }),
      TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION =>
        AnyTogiExpression::TogiJsxSelfClosingElementExpression(
          TogiJsxSelfClosingElementExpression { syntax },
        ),
      TOGI_MATCH_EXPRESSION =>
        AnyTogiExpression::TogiMatchExpression(TogiMatchExpression { syntax }),
      TOGI_MEMBER_EXPRESSION =>
        AnyTogiExpression::TogiMemberExpression(TogiMemberExpression { syntax }),
      TOGI_NEW_EXPRESSION => AnyTogiExpression::TogiNewExpression(TogiNewExpression { syntax }),
      TOGI_NUMBER_LITERAL_EXPRESSION =>
        AnyTogiExpression::TogiNumberLiteralExpression(TogiNumberLiteralExpression { syntax }),
      TOGI_PARENTHESIZED_EXPRESSION =>
        AnyTogiExpression::TogiParenthesizedExpression(TogiParenthesizedExpression { syntax }),
      TOGI_PATH_EXPRESSION => AnyTogiExpression::TogiPathExpression(TogiPathExpression { syntax }),
      TOGI_PIPE_CLOSURE_EXPRESSION =>
        AnyTogiExpression::TogiPipeClosureExpression(TogiPipeClosureExpression { syntax }),
      TOGI_PIPE_EXPRESSION => AnyTogiExpression::TogiPipeExpression(TogiPipeExpression { syntax }),
      TOGI_PROPAGATE_EXPRESSION =>
        AnyTogiExpression::TogiPropagateExpression(TogiPropagateExpression { syntax }),
      TOGI_RANGE_EXPRESSION =>
        AnyTogiExpression::TogiRangeExpression(TogiRangeExpression { syntax }),
      TOGI_RECORD_EXPRESSION =>
        AnyTogiExpression::TogiRecordExpression(TogiRecordExpression { syntax }),
      TOGI_RETURN_EXPRESSION =>
        AnyTogiExpression::TogiReturnExpression(TogiReturnExpression { syntax }),
      TOGI_SPREAD_EXPRESSION =>
        AnyTogiExpression::TogiSpreadExpression(TogiSpreadExpression { syntax }),
      TOGI_STRING_LITERAL_EXPRESSION =>
        AnyTogiExpression::TogiStringLiteralExpression(TogiStringLiteralExpression { syntax }),
      TOGI_TAGGED_TEMPLATE_EXPRESSION =>
        AnyTogiExpression::TogiTaggedTemplateExpression(TogiTaggedTemplateExpression { syntax }),
      TOGI_TEMPLATE_EXPRESSION =>
        AnyTogiExpression::TogiTemplateExpression(TogiTemplateExpression { syntax }),
      TOGI_TRY_EXPRESSION => AnyTogiExpression::TogiTryExpression(TogiTryExpression { syntax }),
      TOGI_TUPLE_EXPRESSION =>
        AnyTogiExpression::TogiTupleExpression(TogiTupleExpression { syntax }),
      TOGI_UNARY_EXPRESSION =>
        AnyTogiExpression::TogiUnaryExpression(TogiUnaryExpression { syntax }),
      TOGI_UNSAFE_EXPRESSION =>
        AnyTogiExpression::TogiUnsafeExpression(TogiUnsafeExpression { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiExpression::TogiArrayExpression(it) => &it.syntax,
      AnyTogiExpression::TogiAwaitExpression(it) => &it.syntax,
      AnyTogiExpression::TogiBinaryExpression(it) => &it.syntax,
      AnyTogiExpression::TogiBogusExpression(it) => &it.syntax,
      AnyTogiExpression::TogiBooleanLiteralExpression(it) => &it.syntax,
      AnyTogiExpression::TogiBreakExpression(it) => &it.syntax,
      AnyTogiExpression::TogiCallExpression(it) => &it.syntax,
      AnyTogiExpression::TogiCastExpression(it) => &it.syntax,
      AnyTogiExpression::TogiClosureExpression(it) => &it.syntax,
      AnyTogiExpression::TogiComposeExpression(it) => &it.syntax,
      AnyTogiExpression::TogiContinueExpression(it) => &it.syntax,
      AnyTogiExpression::TogiFnClosureExpression(it) => &it.syntax,
      AnyTogiExpression::TogiHandleExpression(it) => &it.syntax,
      AnyTogiExpression::TogiIfExpression(it) => &it.syntax,
      AnyTogiExpression::TogiImportMetaExpression(it) => &it.syntax,
      AnyTogiExpression::TogiIndexExpression(it) => &it.syntax,
      AnyTogiExpression::TogiJsxElementExpression(it) => &it.syntax,
      AnyTogiExpression::TogiJsxFragmentExpression(it) => &it.syntax,
      AnyTogiExpression::TogiJsxSelfClosingElementExpression(it) => &it.syntax,
      AnyTogiExpression::TogiMatchExpression(it) => &it.syntax,
      AnyTogiExpression::TogiMemberExpression(it) => &it.syntax,
      AnyTogiExpression::TogiNewExpression(it) => &it.syntax,
      AnyTogiExpression::TogiNumberLiteralExpression(it) => &it.syntax,
      AnyTogiExpression::TogiParenthesizedExpression(it) => &it.syntax,
      AnyTogiExpression::TogiPathExpression(it) => &it.syntax,
      AnyTogiExpression::TogiPipeClosureExpression(it) => &it.syntax,
      AnyTogiExpression::TogiPipeExpression(it) => &it.syntax,
      AnyTogiExpression::TogiPropagateExpression(it) => &it.syntax,
      AnyTogiExpression::TogiRangeExpression(it) => &it.syntax,
      AnyTogiExpression::TogiRecordExpression(it) => &it.syntax,
      AnyTogiExpression::TogiReturnExpression(it) => &it.syntax,
      AnyTogiExpression::TogiSpreadExpression(it) => &it.syntax,
      AnyTogiExpression::TogiStringLiteralExpression(it) => &it.syntax,
      AnyTogiExpression::TogiTaggedTemplateExpression(it) => &it.syntax,
      AnyTogiExpression::TogiTemplateExpression(it) => &it.syntax,
      AnyTogiExpression::TogiTryExpression(it) => &it.syntax,
      AnyTogiExpression::TogiTupleExpression(it) => &it.syntax,
      AnyTogiExpression::TogiUnaryExpression(it) => &it.syntax,
      AnyTogiExpression::TogiUnsafeExpression(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiExpression::TogiArrayExpression(it) => it.syntax,
      AnyTogiExpression::TogiAwaitExpression(it) => it.syntax,
      AnyTogiExpression::TogiBinaryExpression(it) => it.syntax,
      AnyTogiExpression::TogiBogusExpression(it) => it.syntax,
      AnyTogiExpression::TogiBooleanLiteralExpression(it) => it.syntax,
      AnyTogiExpression::TogiBreakExpression(it) => it.syntax,
      AnyTogiExpression::TogiCallExpression(it) => it.syntax,
      AnyTogiExpression::TogiCastExpression(it) => it.syntax,
      AnyTogiExpression::TogiClosureExpression(it) => it.syntax,
      AnyTogiExpression::TogiComposeExpression(it) => it.syntax,
      AnyTogiExpression::TogiContinueExpression(it) => it.syntax,
      AnyTogiExpression::TogiFnClosureExpression(it) => it.syntax,
      AnyTogiExpression::TogiHandleExpression(it) => it.syntax,
      AnyTogiExpression::TogiIfExpression(it) => it.syntax,
      AnyTogiExpression::TogiImportMetaExpression(it) => it.syntax,
      AnyTogiExpression::TogiIndexExpression(it) => it.syntax,
      AnyTogiExpression::TogiJsxElementExpression(it) => it.syntax,
      AnyTogiExpression::TogiJsxFragmentExpression(it) => it.syntax,
      AnyTogiExpression::TogiJsxSelfClosingElementExpression(it) => it.syntax,
      AnyTogiExpression::TogiMatchExpression(it) => it.syntax,
      AnyTogiExpression::TogiMemberExpression(it) => it.syntax,
      AnyTogiExpression::TogiNewExpression(it) => it.syntax,
      AnyTogiExpression::TogiNumberLiteralExpression(it) => it.syntax,
      AnyTogiExpression::TogiParenthesizedExpression(it) => it.syntax,
      AnyTogiExpression::TogiPathExpression(it) => it.syntax,
      AnyTogiExpression::TogiPipeClosureExpression(it) => it.syntax,
      AnyTogiExpression::TogiPipeExpression(it) => it.syntax,
      AnyTogiExpression::TogiPropagateExpression(it) => it.syntax,
      AnyTogiExpression::TogiRangeExpression(it) => it.syntax,
      AnyTogiExpression::TogiRecordExpression(it) => it.syntax,
      AnyTogiExpression::TogiReturnExpression(it) => it.syntax,
      AnyTogiExpression::TogiSpreadExpression(it) => it.syntax,
      AnyTogiExpression::TogiStringLiteralExpression(it) => it.syntax,
      AnyTogiExpression::TogiTaggedTemplateExpression(it) => it.syntax,
      AnyTogiExpression::TogiTemplateExpression(it) => it.syntax,
      AnyTogiExpression::TogiTryExpression(it) => it.syntax,
      AnyTogiExpression::TogiTupleExpression(it) => it.syntax,
      AnyTogiExpression::TogiUnaryExpression(it) => it.syntax,
      AnyTogiExpression::TogiUnsafeExpression(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiExpression::TogiArrayExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiAwaitExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiBinaryExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiBogusExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiBooleanLiteralExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiBreakExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiCallExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiCastExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiClosureExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiComposeExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiContinueExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiFnClosureExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiHandleExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiIfExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiImportMetaExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiIndexExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiJsxElementExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiJsxFragmentExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiJsxSelfClosingElementExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiMatchExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiMemberExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiNewExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiNumberLiteralExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiParenthesizedExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiPathExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiPipeClosureExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiPipeExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiPropagateExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiRangeExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiRecordExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiReturnExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiSpreadExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiStringLiteralExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiTaggedTemplateExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiTemplateExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiTryExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiTupleExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiUnaryExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiExpression::TogiUnsafeExpression(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiExpression> for SyntaxNode {
  fn from(n: AnyTogiExpression) -> SyntaxNode {
    match n {
      AnyTogiExpression::TogiArrayExpression(it) => it.into(),
      AnyTogiExpression::TogiAwaitExpression(it) => it.into(),
      AnyTogiExpression::TogiBinaryExpression(it) => it.into(),
      AnyTogiExpression::TogiBogusExpression(it) => it.into(),
      AnyTogiExpression::TogiBooleanLiteralExpression(it) => it.into(),
      AnyTogiExpression::TogiBreakExpression(it) => it.into(),
      AnyTogiExpression::TogiCallExpression(it) => it.into(),
      AnyTogiExpression::TogiCastExpression(it) => it.into(),
      AnyTogiExpression::TogiClosureExpression(it) => it.into(),
      AnyTogiExpression::TogiComposeExpression(it) => it.into(),
      AnyTogiExpression::TogiContinueExpression(it) => it.into(),
      AnyTogiExpression::TogiFnClosureExpression(it) => it.into(),
      AnyTogiExpression::TogiHandleExpression(it) => it.into(),
      AnyTogiExpression::TogiIfExpression(it) => it.into(),
      AnyTogiExpression::TogiImportMetaExpression(it) => it.into(),
      AnyTogiExpression::TogiIndexExpression(it) => it.into(),
      AnyTogiExpression::TogiJsxElementExpression(it) => it.into(),
      AnyTogiExpression::TogiJsxFragmentExpression(it) => it.into(),
      AnyTogiExpression::TogiJsxSelfClosingElementExpression(it) => it.into(),
      AnyTogiExpression::TogiMatchExpression(it) => it.into(),
      AnyTogiExpression::TogiMemberExpression(it) => it.into(),
      AnyTogiExpression::TogiNewExpression(it) => it.into(),
      AnyTogiExpression::TogiNumberLiteralExpression(it) => it.into(),
      AnyTogiExpression::TogiParenthesizedExpression(it) => it.into(),
      AnyTogiExpression::TogiPathExpression(it) => it.into(),
      AnyTogiExpression::TogiPipeClosureExpression(it) => it.into(),
      AnyTogiExpression::TogiPipeExpression(it) => it.into(),
      AnyTogiExpression::TogiPropagateExpression(it) => it.into(),
      AnyTogiExpression::TogiRangeExpression(it) => it.into(),
      AnyTogiExpression::TogiRecordExpression(it) => it.into(),
      AnyTogiExpression::TogiReturnExpression(it) => it.into(),
      AnyTogiExpression::TogiSpreadExpression(it) => it.into(),
      AnyTogiExpression::TogiStringLiteralExpression(it) => it.into(),
      AnyTogiExpression::TogiTaggedTemplateExpression(it) => it.into(),
      AnyTogiExpression::TogiTemplateExpression(it) => it.into(),
      AnyTogiExpression::TogiTryExpression(it) => it.into(),
      AnyTogiExpression::TogiTupleExpression(it) => it.into(),
      AnyTogiExpression::TogiUnaryExpression(it) => it.into(),
      AnyTogiExpression::TogiUnsafeExpression(it) => it.into(),
    }
  }
}
impl From<AnyTogiExpression> for SyntaxElement {
  fn from(n: AnyTogiExpression) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiBlockExpression> for AnyTogiFunctionBody {
  fn from(node: TogiBlockExpression) -> AnyTogiFunctionBody {
    AnyTogiFunctionBody::TogiBlockExpression(node)
  }
}
impl From<TogiExpressionBody> for AnyTogiFunctionBody {
  fn from(node: TogiExpressionBody) -> AnyTogiFunctionBody {
    AnyTogiFunctionBody::TogiExpressionBody(node)
  }
}
impl AstNode for AnyTogiFunctionBody {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiBlockExpression::KIND_SET.union(TogiExpressionBody::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_BLOCK_EXPRESSION | TOGI_EXPRESSION_BODY)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_BLOCK_EXPRESSION =>
        AnyTogiFunctionBody::TogiBlockExpression(TogiBlockExpression { syntax }),
      TOGI_EXPRESSION_BODY =>
        AnyTogiFunctionBody::TogiExpressionBody(TogiExpressionBody { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiFunctionBody::TogiBlockExpression(it) => &it.syntax,
      AnyTogiFunctionBody::TogiExpressionBody(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiFunctionBody::TogiBlockExpression(it) => it.syntax,
      AnyTogiFunctionBody::TogiExpressionBody(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiFunctionBody {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiFunctionBody::TogiBlockExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiFunctionBody::TogiExpressionBody(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiFunctionBody> for SyntaxNode {
  fn from(n: AnyTogiFunctionBody) -> SyntaxNode {
    match n {
      AnyTogiFunctionBody::TogiBlockExpression(it) => it.into(),
      AnyTogiFunctionBody::TogiExpressionBody(it) => it.into(),
    }
  }
}
impl From<AnyTogiFunctionBody> for SyntaxElement {
  fn from(n: AnyTogiFunctionBody) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiBlockExpression> for AnyTogiHandleSubject {
  fn from(node: TogiBlockExpression) -> AnyTogiHandleSubject {
    AnyTogiHandleSubject::TogiBlockExpression(node)
  }
}
impl AstNode for AnyTogiHandleSubject {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    AnyTogiExpression::KIND_SET.union(TogiBlockExpression::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    match kind {
      TOGI_BLOCK_EXPRESSION => true,
      k if AnyTogiExpression::can_cast(k) => true,
      _ => false,
    }
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_BLOCK_EXPRESSION =>
        AnyTogiHandleSubject::TogiBlockExpression(TogiBlockExpression { syntax }),
      _ => {
        if let Some(any_togi_expression) = AnyTogiExpression::cast(syntax) {
          return Some(AnyTogiHandleSubject::AnyTogiExpression(any_togi_expression));
        }
        return None;
      },
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiHandleSubject::TogiBlockExpression(it) => &it.syntax,
      AnyTogiHandleSubject::AnyTogiExpression(it) => it.syntax(),
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiHandleSubject::TogiBlockExpression(it) => it.syntax,
      AnyTogiHandleSubject::AnyTogiExpression(it) => it.into_syntax(),
    }
  }
}
impl std::fmt::Debug for AnyTogiHandleSubject {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiHandleSubject::AnyTogiExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiHandleSubject::TogiBlockExpression(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiHandleSubject> for SyntaxNode {
  fn from(n: AnyTogiHandleSubject) -> SyntaxNode {
    match n {
      AnyTogiHandleSubject::AnyTogiExpression(it) => it.into(),
      AnyTogiHandleSubject::TogiBlockExpression(it) => it.into(),
    }
  }
}
impl From<AnyTogiHandleSubject> for SyntaxElement {
  fn from(n: AnyTogiHandleSubject) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiOperationClause> for AnyTogiHandlerClause {
  fn from(node: TogiOperationClause) -> AnyTogiHandlerClause {
    AnyTogiHandlerClause::TogiOperationClause(node)
  }
}
impl From<TogiReturnClause> for AnyTogiHandlerClause {
  fn from(node: TogiReturnClause) -> AnyTogiHandlerClause {
    AnyTogiHandlerClause::TogiReturnClause(node)
  }
}
impl AstNode for AnyTogiHandlerClause {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiOperationClause::KIND_SET.union(TogiReturnClause::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_OPERATION_CLAUSE | TOGI_RETURN_CLAUSE)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_OPERATION_CLAUSE =>
        AnyTogiHandlerClause::TogiOperationClause(TogiOperationClause { syntax }),
      TOGI_RETURN_CLAUSE => AnyTogiHandlerClause::TogiReturnClause(TogiReturnClause { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiHandlerClause::TogiOperationClause(it) => &it.syntax,
      AnyTogiHandlerClause::TogiReturnClause(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiHandlerClause::TogiOperationClause(it) => it.syntax,
      AnyTogiHandlerClause::TogiReturnClause(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiHandlerClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiHandlerClause::TogiOperationClause(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiHandlerClause::TogiReturnClause(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiHandlerClause> for SyntaxNode {
  fn from(n: AnyTogiHandlerClause) -> SyntaxNode {
    match n {
      AnyTogiHandlerClause::TogiOperationClause(it) => it.into(),
      AnyTogiHandlerClause::TogiReturnClause(it) => it.into(),
    }
  }
}
impl From<AnyTogiHandlerClause> for SyntaxElement {
  fn from(n: AnyTogiHandlerClause) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiExpressionCondition> for AnyTogiIfCondition {
  fn from(node: TogiExpressionCondition) -> AnyTogiIfCondition {
    AnyTogiIfCondition::TogiExpressionCondition(node)
  }
}
impl From<TogiLetCondition> for AnyTogiIfCondition {
  fn from(node: TogiLetCondition) -> AnyTogiIfCondition {
    AnyTogiIfCondition::TogiLetCondition(node)
  }
}
impl AstNode for AnyTogiIfCondition {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiExpressionCondition::KIND_SET.union(TogiLetCondition::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_EXPRESSION_CONDITION | TOGI_LET_CONDITION)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_EXPRESSION_CONDITION =>
        AnyTogiIfCondition::TogiExpressionCondition(TogiExpressionCondition { syntax }),
      TOGI_LET_CONDITION => AnyTogiIfCondition::TogiLetCondition(TogiLetCondition { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiIfCondition::TogiExpressionCondition(it) => &it.syntax,
      AnyTogiIfCondition::TogiLetCondition(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiIfCondition::TogiExpressionCondition(it) => it.syntax,
      AnyTogiIfCondition::TogiLetCondition(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiIfCondition {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiIfCondition::TogiExpressionCondition(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiIfCondition::TogiLetCondition(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiIfCondition> for SyntaxNode {
  fn from(n: AnyTogiIfCondition) -> SyntaxNode {
    match n {
      AnyTogiIfCondition::TogiExpressionCondition(it) => it.into(),
      AnyTogiIfCondition::TogiLetCondition(it) => it.into(),
    }
  }
}
impl From<AnyTogiIfCondition> for SyntaxElement {
  fn from(n: AnyTogiIfCondition) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiNamedImports> for AnyTogiImportSpecifiers {
  fn from(node: TogiNamedImports) -> AnyTogiImportSpecifiers {
    AnyTogiImportSpecifiers::TogiNamedImports(node)
  }
}
impl From<TogiNamespaceSpecifier> for AnyTogiImportSpecifiers {
  fn from(node: TogiNamespaceSpecifier) -> AnyTogiImportSpecifiers {
    AnyTogiImportSpecifiers::TogiNamespaceSpecifier(node)
  }
}
impl AstNode for AnyTogiImportSpecifiers {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiNamedImports::KIND_SET.union(TogiNamespaceSpecifier::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_NAMED_IMPORTS | TOGI_NAMESPACE_SPECIFIER)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_NAMED_IMPORTS => AnyTogiImportSpecifiers::TogiNamedImports(TogiNamedImports { syntax }),
      TOGI_NAMESPACE_SPECIFIER =>
        AnyTogiImportSpecifiers::TogiNamespaceSpecifier(TogiNamespaceSpecifier { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiImportSpecifiers::TogiNamedImports(it) => &it.syntax,
      AnyTogiImportSpecifiers::TogiNamespaceSpecifier(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiImportSpecifiers::TogiNamedImports(it) => it.syntax,
      AnyTogiImportSpecifiers::TogiNamespaceSpecifier(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiImportSpecifiers {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiImportSpecifiers::TogiNamedImports(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiImportSpecifiers::TogiNamespaceSpecifier(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiImportSpecifiers> for SyntaxNode {
  fn from(n: AnyTogiImportSpecifiers) -> SyntaxNode {
    match n {
      AnyTogiImportSpecifiers::TogiNamedImports(it) => it.into(),
      AnyTogiImportSpecifiers::TogiNamespaceSpecifier(it) => it.into(),
    }
  }
}
impl From<AnyTogiImportSpecifiers> for SyntaxElement {
  fn from(n: AnyTogiImportSpecifiers) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiAssignmentStatement> for AnyTogiItem {
  fn from(node: TogiAssignmentStatement) -> AnyTogiItem {
    AnyTogiItem::TogiAssignmentStatement(node)
  }
}
impl From<TogiBogusItem> for AnyTogiItem {
  fn from(node: TogiBogusItem) -> AnyTogiItem {
    AnyTogiItem::TogiBogusItem(node)
  }
}
impl From<TogiBreakStatement> for AnyTogiItem {
  fn from(node: TogiBreakStatement) -> AnyTogiItem {
    AnyTogiItem::TogiBreakStatement(node)
  }
}
impl From<TogiContinueStatement> for AnyTogiItem {
  fn from(node: TogiContinueStatement) -> AnyTogiItem {
    AnyTogiItem::TogiContinueStatement(node)
  }
}
impl From<TogiEffectAliasDeclaration> for AnyTogiItem {
  fn from(node: TogiEffectAliasDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiEffectAliasDeclaration(node)
  }
}
impl From<TogiEffectDeclaration> for AnyTogiItem {
  fn from(node: TogiEffectDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiEffectDeclaration(node)
  }
}
impl From<TogiEnumDeclaration> for AnyTogiItem {
  fn from(node: TogiEnumDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiEnumDeclaration(node)
  }
}
impl From<TogiExportAllDeclaration> for AnyTogiItem {
  fn from(node: TogiExportAllDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiExportAllDeclaration(node)
  }
}
impl From<TogiExportDefaultDeclaration> for AnyTogiItem {
  fn from(node: TogiExportDefaultDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiExportDefaultDeclaration(node)
  }
}
impl From<TogiExportNamedDeclaration> for AnyTogiItem {
  fn from(node: TogiExportNamedDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiExportNamedDeclaration(node)
  }
}
impl From<TogiExpressionStatement> for AnyTogiItem {
  fn from(node: TogiExpressionStatement) -> AnyTogiItem {
    AnyTogiItem::TogiExpressionStatement(node)
  }
}
impl From<TogiFnDeclaration> for AnyTogiItem {
  fn from(node: TogiFnDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiFnDeclaration(node)
  }
}
impl From<TogiForStatement> for AnyTogiItem {
  fn from(node: TogiForStatement) -> AnyTogiItem {
    AnyTogiItem::TogiForStatement(node)
  }
}
impl From<TogiImportDeclaration> for AnyTogiItem {
  fn from(node: TogiImportDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiImportDeclaration(node)
  }
}
impl From<TogiLetStatement> for AnyTogiItem {
  fn from(node: TogiLetStatement) -> AnyTogiItem {
    AnyTogiItem::TogiLetStatement(node)
  }
}
impl From<TogiReturnStatement> for AnyTogiItem {
  fn from(node: TogiReturnStatement) -> AnyTogiItem {
    AnyTogiItem::TogiReturnStatement(node)
  }
}
impl From<TogiStructDeclaration> for AnyTogiItem {
  fn from(node: TogiStructDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiStructDeclaration(node)
  }
}
impl From<TogiTypeAliasDeclaration> for AnyTogiItem {
  fn from(node: TogiTypeAliasDeclaration) -> AnyTogiItem {
    AnyTogiItem::TogiTypeAliasDeclaration(node)
  }
}
impl From<TogiWhileStatement> for AnyTogiItem {
  fn from(node: TogiWhileStatement) -> AnyTogiItem {
    AnyTogiItem::TogiWhileStatement(node)
  }
}
impl AstNode for AnyTogiItem {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiAssignmentStatement::KIND_SET
    .union(TogiBogusItem::KIND_SET)
    .union(TogiBreakStatement::KIND_SET)
    .union(TogiContinueStatement::KIND_SET)
    .union(TogiEffectAliasDeclaration::KIND_SET)
    .union(TogiEffectDeclaration::KIND_SET)
    .union(TogiEnumDeclaration::KIND_SET)
    .union(TogiExportAllDeclaration::KIND_SET)
    .union(TogiExportDefaultDeclaration::KIND_SET)
    .union(TogiExportNamedDeclaration::KIND_SET)
    .union(TogiExpressionStatement::KIND_SET)
    .union(TogiFnDeclaration::KIND_SET)
    .union(TogiForStatement::KIND_SET)
    .union(TogiImportDeclaration::KIND_SET)
    .union(TogiLetStatement::KIND_SET)
    .union(TogiReturnStatement::KIND_SET)
    .union(TogiStructDeclaration::KIND_SET)
    .union(TogiTypeAliasDeclaration::KIND_SET)
    .union(TogiWhileStatement::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_ASSIGNMENT_STATEMENT
        | TOGI_BOGUS_ITEM
        | TOGI_BREAK_STATEMENT
        | TOGI_CONTINUE_STATEMENT
        | TOGI_EFFECT_ALIAS_DECLARATION
        | TOGI_EFFECT_DECLARATION
        | TOGI_ENUM_DECLARATION
        | TOGI_EXPORT_ALL_DECLARATION
        | TOGI_EXPORT_DEFAULT_DECLARATION
        | TOGI_EXPORT_NAMED_DECLARATION
        | TOGI_EXPRESSION_STATEMENT
        | TOGI_FN_DECLARATION
        | TOGI_FOR_STATEMENT
        | TOGI_IMPORT_DECLARATION
        | TOGI_LET_STATEMENT
        | TOGI_RETURN_STATEMENT
        | TOGI_STRUCT_DECLARATION
        | TOGI_TYPE_ALIAS_DECLARATION
        | TOGI_WHILE_STATEMENT
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_ASSIGNMENT_STATEMENT =>
        AnyTogiItem::TogiAssignmentStatement(TogiAssignmentStatement { syntax }),
      TOGI_BOGUS_ITEM => AnyTogiItem::TogiBogusItem(TogiBogusItem { syntax }),
      TOGI_BREAK_STATEMENT => AnyTogiItem::TogiBreakStatement(TogiBreakStatement { syntax }),
      TOGI_CONTINUE_STATEMENT =>
        AnyTogiItem::TogiContinueStatement(TogiContinueStatement { syntax }),
      TOGI_EFFECT_ALIAS_DECLARATION =>
        AnyTogiItem::TogiEffectAliasDeclaration(TogiEffectAliasDeclaration { syntax }),
      TOGI_EFFECT_DECLARATION =>
        AnyTogiItem::TogiEffectDeclaration(TogiEffectDeclaration { syntax }),
      TOGI_ENUM_DECLARATION => AnyTogiItem::TogiEnumDeclaration(TogiEnumDeclaration { syntax }),
      TOGI_EXPORT_ALL_DECLARATION =>
        AnyTogiItem::TogiExportAllDeclaration(TogiExportAllDeclaration { syntax }),
      TOGI_EXPORT_DEFAULT_DECLARATION =>
        AnyTogiItem::TogiExportDefaultDeclaration(TogiExportDefaultDeclaration { syntax }),
      TOGI_EXPORT_NAMED_DECLARATION =>
        AnyTogiItem::TogiExportNamedDeclaration(TogiExportNamedDeclaration { syntax }),
      TOGI_EXPRESSION_STATEMENT =>
        AnyTogiItem::TogiExpressionStatement(TogiExpressionStatement { syntax }),
      TOGI_FN_DECLARATION => AnyTogiItem::TogiFnDeclaration(TogiFnDeclaration { syntax }),
      TOGI_FOR_STATEMENT => AnyTogiItem::TogiForStatement(TogiForStatement { syntax }),
      TOGI_IMPORT_DECLARATION =>
        AnyTogiItem::TogiImportDeclaration(TogiImportDeclaration { syntax }),
      TOGI_LET_STATEMENT => AnyTogiItem::TogiLetStatement(TogiLetStatement { syntax }),
      TOGI_RETURN_STATEMENT => AnyTogiItem::TogiReturnStatement(TogiReturnStatement { syntax }),
      TOGI_STRUCT_DECLARATION =>
        AnyTogiItem::TogiStructDeclaration(TogiStructDeclaration { syntax }),
      TOGI_TYPE_ALIAS_DECLARATION =>
        AnyTogiItem::TogiTypeAliasDeclaration(TogiTypeAliasDeclaration { syntax }),
      TOGI_WHILE_STATEMENT => AnyTogiItem::TogiWhileStatement(TogiWhileStatement { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiItem::TogiAssignmentStatement(it) => &it.syntax,
      AnyTogiItem::TogiBogusItem(it) => &it.syntax,
      AnyTogiItem::TogiBreakStatement(it) => &it.syntax,
      AnyTogiItem::TogiContinueStatement(it) => &it.syntax,
      AnyTogiItem::TogiEffectAliasDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiEffectDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiEnumDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiExportAllDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiExportDefaultDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiExportNamedDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiExpressionStatement(it) => &it.syntax,
      AnyTogiItem::TogiFnDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiForStatement(it) => &it.syntax,
      AnyTogiItem::TogiImportDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiLetStatement(it) => &it.syntax,
      AnyTogiItem::TogiReturnStatement(it) => &it.syntax,
      AnyTogiItem::TogiStructDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiTypeAliasDeclaration(it) => &it.syntax,
      AnyTogiItem::TogiWhileStatement(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiItem::TogiAssignmentStatement(it) => it.syntax,
      AnyTogiItem::TogiBogusItem(it) => it.syntax,
      AnyTogiItem::TogiBreakStatement(it) => it.syntax,
      AnyTogiItem::TogiContinueStatement(it) => it.syntax,
      AnyTogiItem::TogiEffectAliasDeclaration(it) => it.syntax,
      AnyTogiItem::TogiEffectDeclaration(it) => it.syntax,
      AnyTogiItem::TogiEnumDeclaration(it) => it.syntax,
      AnyTogiItem::TogiExportAllDeclaration(it) => it.syntax,
      AnyTogiItem::TogiExportDefaultDeclaration(it) => it.syntax,
      AnyTogiItem::TogiExportNamedDeclaration(it) => it.syntax,
      AnyTogiItem::TogiExpressionStatement(it) => it.syntax,
      AnyTogiItem::TogiFnDeclaration(it) => it.syntax,
      AnyTogiItem::TogiForStatement(it) => it.syntax,
      AnyTogiItem::TogiImportDeclaration(it) => it.syntax,
      AnyTogiItem::TogiLetStatement(it) => it.syntax,
      AnyTogiItem::TogiReturnStatement(it) => it.syntax,
      AnyTogiItem::TogiStructDeclaration(it) => it.syntax,
      AnyTogiItem::TogiTypeAliasDeclaration(it) => it.syntax,
      AnyTogiItem::TogiWhileStatement(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiItem {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiItem::TogiAssignmentStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiBogusItem(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiBreakStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiContinueStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiEffectAliasDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiEffectDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiEnumDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiExportAllDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiExportDefaultDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiExportNamedDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiExpressionStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiFnDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiForStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiImportDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiLetStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiReturnStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiStructDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiTypeAliasDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiItem::TogiWhileStatement(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiItem> for SyntaxNode {
  fn from(n: AnyTogiItem) -> SyntaxNode {
    match n {
      AnyTogiItem::TogiAssignmentStatement(it) => it.into(),
      AnyTogiItem::TogiBogusItem(it) => it.into(),
      AnyTogiItem::TogiBreakStatement(it) => it.into(),
      AnyTogiItem::TogiContinueStatement(it) => it.into(),
      AnyTogiItem::TogiEffectAliasDeclaration(it) => it.into(),
      AnyTogiItem::TogiEffectDeclaration(it) => it.into(),
      AnyTogiItem::TogiEnumDeclaration(it) => it.into(),
      AnyTogiItem::TogiExportAllDeclaration(it) => it.into(),
      AnyTogiItem::TogiExportDefaultDeclaration(it) => it.into(),
      AnyTogiItem::TogiExportNamedDeclaration(it) => it.into(),
      AnyTogiItem::TogiExpressionStatement(it) => it.into(),
      AnyTogiItem::TogiFnDeclaration(it) => it.into(),
      AnyTogiItem::TogiForStatement(it) => it.into(),
      AnyTogiItem::TogiImportDeclaration(it) => it.into(),
      AnyTogiItem::TogiLetStatement(it) => it.into(),
      AnyTogiItem::TogiReturnStatement(it) => it.into(),
      AnyTogiItem::TogiStructDeclaration(it) => it.into(),
      AnyTogiItem::TogiTypeAliasDeclaration(it) => it.into(),
      AnyTogiItem::TogiWhileStatement(it) => it.into(),
    }
  }
}
impl From<AnyTogiItem> for SyntaxElement {
  fn from(n: AnyTogiItem) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiJsxAttribute> for AnyTogiJsxAttribute {
  fn from(node: TogiJsxAttribute) -> AnyTogiJsxAttribute {
    AnyTogiJsxAttribute::TogiJsxAttribute(node)
  }
}
impl From<TogiJsxSpreadAttribute> for AnyTogiJsxAttribute {
  fn from(node: TogiJsxSpreadAttribute) -> AnyTogiJsxAttribute {
    AnyTogiJsxAttribute::TogiJsxSpreadAttribute(node)
  }
}
impl AstNode for AnyTogiJsxAttribute {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiJsxAttribute::KIND_SET.union(TogiJsxSpreadAttribute::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_JSX_ATTRIBUTE | TOGI_JSX_SPREAD_ATTRIBUTE)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_JSX_ATTRIBUTE => AnyTogiJsxAttribute::TogiJsxAttribute(TogiJsxAttribute { syntax }),
      TOGI_JSX_SPREAD_ATTRIBUTE =>
        AnyTogiJsxAttribute::TogiJsxSpreadAttribute(TogiJsxSpreadAttribute { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiJsxAttribute::TogiJsxAttribute(it) => &it.syntax,
      AnyTogiJsxAttribute::TogiJsxSpreadAttribute(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiJsxAttribute::TogiJsxAttribute(it) => it.syntax,
      AnyTogiJsxAttribute::TogiJsxSpreadAttribute(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiJsxAttribute {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiJsxAttribute::TogiJsxAttribute(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxAttribute::TogiJsxSpreadAttribute(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiJsxAttribute> for SyntaxNode {
  fn from(n: AnyTogiJsxAttribute) -> SyntaxNode {
    match n {
      AnyTogiJsxAttribute::TogiJsxAttribute(it) => it.into(),
      AnyTogiJsxAttribute::TogiJsxSpreadAttribute(it) => it.into(),
    }
  }
}
impl From<AnyTogiJsxAttribute> for SyntaxElement {
  fn from(n: AnyTogiJsxAttribute) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiJsxElementExpression> for AnyTogiJsxAttributeValue {
  fn from(node: TogiJsxElementExpression) -> AnyTogiJsxAttributeValue {
    AnyTogiJsxAttributeValue::TogiJsxElementExpression(node)
  }
}
impl From<TogiJsxExpressionAttributeValue> for AnyTogiJsxAttributeValue {
  fn from(node: TogiJsxExpressionAttributeValue) -> AnyTogiJsxAttributeValue {
    AnyTogiJsxAttributeValue::TogiJsxExpressionAttributeValue(node)
  }
}
impl From<TogiJsxFragmentExpression> for AnyTogiJsxAttributeValue {
  fn from(node: TogiJsxFragmentExpression) -> AnyTogiJsxAttributeValue {
    AnyTogiJsxAttributeValue::TogiJsxFragmentExpression(node)
  }
}
impl From<TogiJsxSelfClosingElementExpression> for AnyTogiJsxAttributeValue {
  fn from(node: TogiJsxSelfClosingElementExpression) -> AnyTogiJsxAttributeValue {
    AnyTogiJsxAttributeValue::TogiJsxSelfClosingElementExpression(node)
  }
}
impl From<TogiJsxString> for AnyTogiJsxAttributeValue {
  fn from(node: TogiJsxString) -> AnyTogiJsxAttributeValue {
    AnyTogiJsxAttributeValue::TogiJsxString(node)
  }
}
impl From<TogiStringLiteralExpression> for AnyTogiJsxAttributeValue {
  fn from(node: TogiStringLiteralExpression) -> AnyTogiJsxAttributeValue {
    AnyTogiJsxAttributeValue::TogiStringLiteralExpression(node)
  }
}
impl From<TogiTemplateExpression> for AnyTogiJsxAttributeValue {
  fn from(node: TogiTemplateExpression) -> AnyTogiJsxAttributeValue {
    AnyTogiJsxAttributeValue::TogiTemplateExpression(node)
  }
}
impl AstNode for AnyTogiJsxAttributeValue {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiJsxElementExpression::KIND_SET
    .union(TogiJsxExpressionAttributeValue::KIND_SET)
    .union(TogiJsxFragmentExpression::KIND_SET)
    .union(TogiJsxSelfClosingElementExpression::KIND_SET)
    .union(TogiJsxString::KIND_SET)
    .union(TogiStringLiteralExpression::KIND_SET)
    .union(TogiTemplateExpression::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_JSX_ELEMENT_EXPRESSION
        | TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE
        | TOGI_JSX_FRAGMENT_EXPRESSION
        | TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION
        | TOGI_JSX_STRING
        | TOGI_STRING_LITERAL_EXPRESSION
        | TOGI_TEMPLATE_EXPRESSION
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_JSX_ELEMENT_EXPRESSION =>
        AnyTogiJsxAttributeValue::TogiJsxElementExpression(TogiJsxElementExpression { syntax }),
      TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE =>
        AnyTogiJsxAttributeValue::TogiJsxExpressionAttributeValue(TogiJsxExpressionAttributeValue {
          syntax,
        }),
      TOGI_JSX_FRAGMENT_EXPRESSION =>
        AnyTogiJsxAttributeValue::TogiJsxFragmentExpression(TogiJsxFragmentExpression { syntax }),
      TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION =>
        AnyTogiJsxAttributeValue::TogiJsxSelfClosingElementExpression(
          TogiJsxSelfClosingElementExpression { syntax },
        ),
      TOGI_JSX_STRING => AnyTogiJsxAttributeValue::TogiJsxString(TogiJsxString { syntax }),
      TOGI_STRING_LITERAL_EXPRESSION =>
        AnyTogiJsxAttributeValue::TogiStringLiteralExpression(TogiStringLiteralExpression {
          syntax,
        }),
      TOGI_TEMPLATE_EXPRESSION =>
        AnyTogiJsxAttributeValue::TogiTemplateExpression(TogiTemplateExpression { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiJsxAttributeValue::TogiJsxElementExpression(it) => &it.syntax,
      AnyTogiJsxAttributeValue::TogiJsxExpressionAttributeValue(it) => &it.syntax,
      AnyTogiJsxAttributeValue::TogiJsxFragmentExpression(it) => &it.syntax,
      AnyTogiJsxAttributeValue::TogiJsxSelfClosingElementExpression(it) => &it.syntax,
      AnyTogiJsxAttributeValue::TogiJsxString(it) => &it.syntax,
      AnyTogiJsxAttributeValue::TogiStringLiteralExpression(it) => &it.syntax,
      AnyTogiJsxAttributeValue::TogiTemplateExpression(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiJsxAttributeValue::TogiJsxElementExpression(it) => it.syntax,
      AnyTogiJsxAttributeValue::TogiJsxExpressionAttributeValue(it) => it.syntax,
      AnyTogiJsxAttributeValue::TogiJsxFragmentExpression(it) => it.syntax,
      AnyTogiJsxAttributeValue::TogiJsxSelfClosingElementExpression(it) => it.syntax,
      AnyTogiJsxAttributeValue::TogiJsxString(it) => it.syntax,
      AnyTogiJsxAttributeValue::TogiStringLiteralExpression(it) => it.syntax,
      AnyTogiJsxAttributeValue::TogiTemplateExpression(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiJsxAttributeValue {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiJsxAttributeValue::TogiJsxElementExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxAttributeValue::TogiJsxExpressionAttributeValue(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxAttributeValue::TogiJsxFragmentExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxAttributeValue::TogiJsxSelfClosingElementExpression(it) =>
        std::fmt::Debug::fmt(it, f),
      AnyTogiJsxAttributeValue::TogiJsxString(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxAttributeValue::TogiStringLiteralExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxAttributeValue::TogiTemplateExpression(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiJsxAttributeValue> for SyntaxNode {
  fn from(n: AnyTogiJsxAttributeValue) -> SyntaxNode {
    match n {
      AnyTogiJsxAttributeValue::TogiJsxElementExpression(it) => it.into(),
      AnyTogiJsxAttributeValue::TogiJsxExpressionAttributeValue(it) => it.into(),
      AnyTogiJsxAttributeValue::TogiJsxFragmentExpression(it) => it.into(),
      AnyTogiJsxAttributeValue::TogiJsxSelfClosingElementExpression(it) => it.into(),
      AnyTogiJsxAttributeValue::TogiJsxString(it) => it.into(),
      AnyTogiJsxAttributeValue::TogiStringLiteralExpression(it) => it.into(),
      AnyTogiJsxAttributeValue::TogiTemplateExpression(it) => it.into(),
    }
  }
}
impl From<AnyTogiJsxAttributeValue> for SyntaxElement {
  fn from(n: AnyTogiJsxAttributeValue) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiJsxElementExpression> for AnyTogiJsxChild {
  fn from(node: TogiJsxElementExpression) -> AnyTogiJsxChild {
    AnyTogiJsxChild::TogiJsxElementExpression(node)
  }
}
impl From<TogiJsxExpressionChild> for AnyTogiJsxChild {
  fn from(node: TogiJsxExpressionChild) -> AnyTogiJsxChild {
    AnyTogiJsxChild::TogiJsxExpressionChild(node)
  }
}
impl From<TogiJsxFragmentExpression> for AnyTogiJsxChild {
  fn from(node: TogiJsxFragmentExpression) -> AnyTogiJsxChild {
    AnyTogiJsxChild::TogiJsxFragmentExpression(node)
  }
}
impl From<TogiJsxSelfClosingElementExpression> for AnyTogiJsxChild {
  fn from(node: TogiJsxSelfClosingElementExpression) -> AnyTogiJsxChild {
    AnyTogiJsxChild::TogiJsxSelfClosingElementExpression(node)
  }
}
impl From<TogiJsxText> for AnyTogiJsxChild {
  fn from(node: TogiJsxText) -> AnyTogiJsxChild {
    AnyTogiJsxChild::TogiJsxText(node)
  }
}
impl AstNode for AnyTogiJsxChild {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiJsxElementExpression::KIND_SET
    .union(TogiJsxExpressionChild::KIND_SET)
    .union(TogiJsxFragmentExpression::KIND_SET)
    .union(TogiJsxSelfClosingElementExpression::KIND_SET)
    .union(TogiJsxText::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_JSX_ELEMENT_EXPRESSION
        | TOGI_JSX_EXPRESSION_CHILD
        | TOGI_JSX_FRAGMENT_EXPRESSION
        | TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION
        | TOGI_JSX_TEXT
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_JSX_ELEMENT_EXPRESSION =>
        AnyTogiJsxChild::TogiJsxElementExpression(TogiJsxElementExpression { syntax }),
      TOGI_JSX_EXPRESSION_CHILD =>
        AnyTogiJsxChild::TogiJsxExpressionChild(TogiJsxExpressionChild { syntax }),
      TOGI_JSX_FRAGMENT_EXPRESSION =>
        AnyTogiJsxChild::TogiJsxFragmentExpression(TogiJsxFragmentExpression { syntax }),
      TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION =>
        AnyTogiJsxChild::TogiJsxSelfClosingElementExpression(TogiJsxSelfClosingElementExpression {
          syntax,
        }),
      TOGI_JSX_TEXT => AnyTogiJsxChild::TogiJsxText(TogiJsxText { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiJsxChild::TogiJsxElementExpression(it) => &it.syntax,
      AnyTogiJsxChild::TogiJsxExpressionChild(it) => &it.syntax,
      AnyTogiJsxChild::TogiJsxFragmentExpression(it) => &it.syntax,
      AnyTogiJsxChild::TogiJsxSelfClosingElementExpression(it) => &it.syntax,
      AnyTogiJsxChild::TogiJsxText(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiJsxChild::TogiJsxElementExpression(it) => it.syntax,
      AnyTogiJsxChild::TogiJsxExpressionChild(it) => it.syntax,
      AnyTogiJsxChild::TogiJsxFragmentExpression(it) => it.syntax,
      AnyTogiJsxChild::TogiJsxSelfClosingElementExpression(it) => it.syntax,
      AnyTogiJsxChild::TogiJsxText(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiJsxChild {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiJsxChild::TogiJsxElementExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxChild::TogiJsxExpressionChild(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxChild::TogiJsxFragmentExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxChild::TogiJsxSelfClosingElementExpression(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxChild::TogiJsxText(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiJsxChild> for SyntaxNode {
  fn from(n: AnyTogiJsxChild) -> SyntaxNode {
    match n {
      AnyTogiJsxChild::TogiJsxElementExpression(it) => it.into(),
      AnyTogiJsxChild::TogiJsxExpressionChild(it) => it.into(),
      AnyTogiJsxChild::TogiJsxFragmentExpression(it) => it.into(),
      AnyTogiJsxChild::TogiJsxSelfClosingElementExpression(it) => it.into(),
      AnyTogiJsxChild::TogiJsxText(it) => it.into(),
    }
  }
}
impl From<AnyTogiJsxChild> for SyntaxElement {
  fn from(n: AnyTogiJsxChild) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiJsxMemberName> for AnyTogiJsxTagName {
  fn from(node: TogiJsxMemberName) -> AnyTogiJsxTagName {
    AnyTogiJsxTagName::TogiJsxMemberName(node)
  }
}
impl From<TogiJsxName> for AnyTogiJsxTagName {
  fn from(node: TogiJsxName) -> AnyTogiJsxTagName {
    AnyTogiJsxTagName::TogiJsxName(node)
  }
}
impl From<TogiJsxNamespaceName> for AnyTogiJsxTagName {
  fn from(node: TogiJsxNamespaceName) -> AnyTogiJsxTagName {
    AnyTogiJsxTagName::TogiJsxNamespaceName(node)
  }
}
impl AstNode for AnyTogiJsxTagName {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiJsxMemberName::KIND_SET
    .union(TogiJsxName::KIND_SET)
    .union(TogiJsxNamespaceName::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_JSX_MEMBER_NAME | TOGI_JSX_NAME | TOGI_JSX_NAMESPACE_NAME
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_JSX_MEMBER_NAME => AnyTogiJsxTagName::TogiJsxMemberName(TogiJsxMemberName { syntax }),
      TOGI_JSX_NAME => AnyTogiJsxTagName::TogiJsxName(TogiJsxName { syntax }),
      TOGI_JSX_NAMESPACE_NAME =>
        AnyTogiJsxTagName::TogiJsxNamespaceName(TogiJsxNamespaceName { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiJsxTagName::TogiJsxMemberName(it) => &it.syntax,
      AnyTogiJsxTagName::TogiJsxName(it) => &it.syntax,
      AnyTogiJsxTagName::TogiJsxNamespaceName(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiJsxTagName::TogiJsxMemberName(it) => it.syntax,
      AnyTogiJsxTagName::TogiJsxName(it) => it.syntax,
      AnyTogiJsxTagName::TogiJsxNamespaceName(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiJsxTagName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiJsxTagName::TogiJsxMemberName(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxTagName::TogiJsxName(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiJsxTagName::TogiJsxNamespaceName(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiJsxTagName> for SyntaxNode {
  fn from(n: AnyTogiJsxTagName) -> SyntaxNode {
    match n {
      AnyTogiJsxTagName::TogiJsxMemberName(it) => it.into(),
      AnyTogiJsxTagName::TogiJsxName(it) => it.into(),
      AnyTogiJsxTagName::TogiJsxNamespaceName(it) => it.into(),
    }
  }
}
impl From<AnyTogiJsxTagName> for SyntaxElement {
  fn from(n: AnyTogiJsxTagName) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiBogusMatchArm> for AnyTogiMatchArm {
  fn from(node: TogiBogusMatchArm) -> AnyTogiMatchArm {
    AnyTogiMatchArm::TogiBogusMatchArm(node)
  }
}
impl From<TogiMatchArm> for AnyTogiMatchArm {
  fn from(node: TogiMatchArm) -> AnyTogiMatchArm {
    AnyTogiMatchArm::TogiMatchArm(node)
  }
}
impl AstNode for AnyTogiMatchArm {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiBogusMatchArm::KIND_SET.union(TogiMatchArm::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_BOGUS_MATCH_ARM | TOGI_MATCH_ARM)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_BOGUS_MATCH_ARM => AnyTogiMatchArm::TogiBogusMatchArm(TogiBogusMatchArm { syntax }),
      TOGI_MATCH_ARM => AnyTogiMatchArm::TogiMatchArm(TogiMatchArm { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiMatchArm::TogiBogusMatchArm(it) => &it.syntax,
      AnyTogiMatchArm::TogiMatchArm(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiMatchArm::TogiBogusMatchArm(it) => it.syntax,
      AnyTogiMatchArm::TogiMatchArm(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiMatchArm {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiMatchArm::TogiBogusMatchArm(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiMatchArm::TogiMatchArm(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiMatchArm> for SyntaxNode {
  fn from(n: AnyTogiMatchArm) -> SyntaxNode {
    match n {
      AnyTogiMatchArm::TogiBogusMatchArm(it) => it.into(),
      AnyTogiMatchArm::TogiMatchArm(it) => it.into(),
    }
  }
}
impl From<AnyTogiMatchArm> for SyntaxElement {
  fn from(n: AnyTogiMatchArm) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiGenericParameter> for AnyTogiMethodReceiverTypeArgument {
  fn from(node: TogiGenericParameter) -> AnyTogiMethodReceiverTypeArgument {
    AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(node)
  }
}
impl AstNode for AnyTogiMethodReceiverTypeArgument {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    AnyTogiType::KIND_SET.union(TogiGenericParameter::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    match kind {
      TOGI_GENERIC_PARAMETER => true,
      k if AnyTogiType::can_cast(k) => true,
      _ => false,
    }
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_GENERIC_PARAMETER =>
        AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(TogiGenericParameter { syntax }),
      _ => {
        if let Some(any_togi_type) = AnyTogiType::cast(syntax) {
          return Some(AnyTogiMethodReceiverTypeArgument::AnyTogiType(
            any_togi_type,
          ));
        }
        return None;
      },
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(it) => &it.syntax,
      AnyTogiMethodReceiverTypeArgument::AnyTogiType(it) => it.syntax(),
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(it) => it.syntax,
      AnyTogiMethodReceiverTypeArgument::AnyTogiType(it) => it.into_syntax(),
    }
  }
}
impl std::fmt::Debug for AnyTogiMethodReceiverTypeArgument {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiMethodReceiverTypeArgument::AnyTogiType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiMethodReceiverTypeArgument> for SyntaxNode {
  fn from(n: AnyTogiMethodReceiverTypeArgument) -> SyntaxNode {
    match n {
      AnyTogiMethodReceiverTypeArgument::AnyTogiType(it) => it.into(),
      AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(it) => it.into(),
    }
  }
}
impl From<AnyTogiMethodReceiverTypeArgument> for SyntaxElement {
  fn from(n: AnyTogiMethodReceiverTypeArgument) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiName> for AnyTogiPathSegment {
  fn from(node: TogiName) -> AnyTogiPathSegment {
    AnyTogiPathSegment::TogiName(node)
  }
}
impl From<TogiSelf> for AnyTogiPathSegment {
  fn from(node: TogiSelf) -> AnyTogiPathSegment {
    AnyTogiPathSegment::TogiSelf(node)
  }
}
impl AstNode for AnyTogiPathSegment {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiName::KIND_SET.union(TogiSelf::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_NAME | TOGI_SELF)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_NAME => AnyTogiPathSegment::TogiName(TogiName { syntax }),
      TOGI_SELF => AnyTogiPathSegment::TogiSelf(TogiSelf { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiPathSegment::TogiName(it) => &it.syntax,
      AnyTogiPathSegment::TogiSelf(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiPathSegment::TogiName(it) => it.syntax,
      AnyTogiPathSegment::TogiSelf(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiPathSegment {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiPathSegment::TogiName(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPathSegment::TogiSelf(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiPathSegment> for SyntaxNode {
  fn from(n: AnyTogiPathSegment) -> SyntaxNode {
    match n {
      AnyTogiPathSegment::TogiName(it) => it.into(),
      AnyTogiPathSegment::TogiSelf(it) => it.into(),
    }
  }
}
impl From<AnyTogiPathSegment> for SyntaxElement {
  fn from(n: AnyTogiPathSegment) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiArrayPattern> for AnyTogiPattern {
  fn from(node: TogiArrayPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiArrayPattern(node)
  }
}
impl From<TogiBogusPattern> for AnyTogiPattern {
  fn from(node: TogiBogusPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiBogusPattern(node)
  }
}
impl From<TogiIdentifierPattern> for AnyTogiPattern {
  fn from(node: TogiIdentifierPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiIdentifierPattern(node)
  }
}
impl From<TogiLiteralPattern> for AnyTogiPattern {
  fn from(node: TogiLiteralPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiLiteralPattern(node)
  }
}
impl From<TogiOrPattern> for AnyTogiPattern {
  fn from(node: TogiOrPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiOrPattern(node)
  }
}
impl From<TogiRangePattern> for AnyTogiPattern {
  fn from(node: TogiRangePattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiRangePattern(node)
  }
}
impl From<TogiRecordPattern> for AnyTogiPattern {
  fn from(node: TogiRecordPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiRecordPattern(node)
  }
}
impl From<TogiRestPattern> for AnyTogiPattern {
  fn from(node: TogiRestPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiRestPattern(node)
  }
}
impl From<TogiTuplePattern> for AnyTogiPattern {
  fn from(node: TogiTuplePattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiTuplePattern(node)
  }
}
impl From<TogiVariantPattern> for AnyTogiPattern {
  fn from(node: TogiVariantPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiVariantPattern(node)
  }
}
impl From<TogiWildcardPattern> for AnyTogiPattern {
  fn from(node: TogiWildcardPattern) -> AnyTogiPattern {
    AnyTogiPattern::TogiWildcardPattern(node)
  }
}
impl AstNode for AnyTogiPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiArrayPattern::KIND_SET
    .union(TogiBogusPattern::KIND_SET)
    .union(TogiIdentifierPattern::KIND_SET)
    .union(TogiLiteralPattern::KIND_SET)
    .union(TogiOrPattern::KIND_SET)
    .union(TogiRangePattern::KIND_SET)
    .union(TogiRecordPattern::KIND_SET)
    .union(TogiRestPattern::KIND_SET)
    .union(TogiTuplePattern::KIND_SET)
    .union(TogiVariantPattern::KIND_SET)
    .union(TogiWildcardPattern::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_ARRAY_PATTERN
        | TOGI_BOGUS_PATTERN
        | TOGI_IDENTIFIER_PATTERN
        | TOGI_LITERAL_PATTERN
        | TOGI_OR_PATTERN
        | TOGI_RANGE_PATTERN
        | TOGI_RECORD_PATTERN
        | TOGI_REST_PATTERN
        | TOGI_TUPLE_PATTERN
        | TOGI_VARIANT_PATTERN
        | TOGI_WILDCARD_PATTERN
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_ARRAY_PATTERN => AnyTogiPattern::TogiArrayPattern(TogiArrayPattern { syntax }),
      TOGI_BOGUS_PATTERN => AnyTogiPattern::TogiBogusPattern(TogiBogusPattern { syntax }),
      TOGI_IDENTIFIER_PATTERN =>
        AnyTogiPattern::TogiIdentifierPattern(TogiIdentifierPattern { syntax }),
      TOGI_LITERAL_PATTERN => AnyTogiPattern::TogiLiteralPattern(TogiLiteralPattern { syntax }),
      TOGI_OR_PATTERN => AnyTogiPattern::TogiOrPattern(TogiOrPattern { syntax }),
      TOGI_RANGE_PATTERN => AnyTogiPattern::TogiRangePattern(TogiRangePattern { syntax }),
      TOGI_RECORD_PATTERN => AnyTogiPattern::TogiRecordPattern(TogiRecordPattern { syntax }),
      TOGI_REST_PATTERN => AnyTogiPattern::TogiRestPattern(TogiRestPattern { syntax }),
      TOGI_TUPLE_PATTERN => AnyTogiPattern::TogiTuplePattern(TogiTuplePattern { syntax }),
      TOGI_VARIANT_PATTERN => AnyTogiPattern::TogiVariantPattern(TogiVariantPattern { syntax }),
      TOGI_WILDCARD_PATTERN => AnyTogiPattern::TogiWildcardPattern(TogiWildcardPattern { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiPattern::TogiArrayPattern(it) => &it.syntax,
      AnyTogiPattern::TogiBogusPattern(it) => &it.syntax,
      AnyTogiPattern::TogiIdentifierPattern(it) => &it.syntax,
      AnyTogiPattern::TogiLiteralPattern(it) => &it.syntax,
      AnyTogiPattern::TogiOrPattern(it) => &it.syntax,
      AnyTogiPattern::TogiRangePattern(it) => &it.syntax,
      AnyTogiPattern::TogiRecordPattern(it) => &it.syntax,
      AnyTogiPattern::TogiRestPattern(it) => &it.syntax,
      AnyTogiPattern::TogiTuplePattern(it) => &it.syntax,
      AnyTogiPattern::TogiVariantPattern(it) => &it.syntax,
      AnyTogiPattern::TogiWildcardPattern(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiPattern::TogiArrayPattern(it) => it.syntax,
      AnyTogiPattern::TogiBogusPattern(it) => it.syntax,
      AnyTogiPattern::TogiIdentifierPattern(it) => it.syntax,
      AnyTogiPattern::TogiLiteralPattern(it) => it.syntax,
      AnyTogiPattern::TogiOrPattern(it) => it.syntax,
      AnyTogiPattern::TogiRangePattern(it) => it.syntax,
      AnyTogiPattern::TogiRecordPattern(it) => it.syntax,
      AnyTogiPattern::TogiRestPattern(it) => it.syntax,
      AnyTogiPattern::TogiTuplePattern(it) => it.syntax,
      AnyTogiPattern::TogiVariantPattern(it) => it.syntax,
      AnyTogiPattern::TogiWildcardPattern(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiPattern::TogiArrayPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiBogusPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiIdentifierPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiLiteralPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiOrPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiRangePattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiRecordPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiRestPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiTuplePattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiVariantPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiPattern::TogiWildcardPattern(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiPattern> for SyntaxNode {
  fn from(n: AnyTogiPattern) -> SyntaxNode {
    match n {
      AnyTogiPattern::TogiArrayPattern(it) => it.into(),
      AnyTogiPattern::TogiBogusPattern(it) => it.into(),
      AnyTogiPattern::TogiIdentifierPattern(it) => it.into(),
      AnyTogiPattern::TogiLiteralPattern(it) => it.into(),
      AnyTogiPattern::TogiOrPattern(it) => it.into(),
      AnyTogiPattern::TogiRangePattern(it) => it.into(),
      AnyTogiPattern::TogiRecordPattern(it) => it.into(),
      AnyTogiPattern::TogiRestPattern(it) => it.into(),
      AnyTogiPattern::TogiTuplePattern(it) => it.into(),
      AnyTogiPattern::TogiVariantPattern(it) => it.into(),
      AnyTogiPattern::TogiWildcardPattern(it) => it.into(),
    }
  }
}
impl From<AnyTogiPattern> for SyntaxElement {
  fn from(n: AnyTogiPattern) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiName> for AnyTogiRecordKey {
  fn from(node: TogiName) -> AnyTogiRecordKey {
    AnyTogiRecordKey::TogiName(node)
  }
}
impl From<TogiStringLiteralExpression> for AnyTogiRecordKey {
  fn from(node: TogiStringLiteralExpression) -> AnyTogiRecordKey {
    AnyTogiRecordKey::TogiStringLiteralExpression(node)
  }
}
impl AstNode for AnyTogiRecordKey {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    TogiName::KIND_SET.union(TogiStringLiteralExpression::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(kind, TOGI_NAME | TOGI_STRING_LITERAL_EXPRESSION)
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_NAME => AnyTogiRecordKey::TogiName(TogiName { syntax }),
      TOGI_STRING_LITERAL_EXPRESSION =>
        AnyTogiRecordKey::TogiStringLiteralExpression(TogiStringLiteralExpression { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiRecordKey::TogiName(it) => &it.syntax,
      AnyTogiRecordKey::TogiStringLiteralExpression(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiRecordKey::TogiName(it) => it.syntax,
      AnyTogiRecordKey::TogiStringLiteralExpression(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiRecordKey {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiRecordKey::TogiName(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiRecordKey::TogiStringLiteralExpression(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiRecordKey> for SyntaxNode {
  fn from(n: AnyTogiRecordKey) -> SyntaxNode {
    match n {
      AnyTogiRecordKey::TogiName(it) => it.into(),
      AnyTogiRecordKey::TogiStringLiteralExpression(it) => it.into(),
    }
  }
}
impl From<AnyTogiRecordKey> for SyntaxElement {
  fn from(n: AnyTogiRecordKey) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiRecordField> for AnyTogiRecordMember {
  fn from(node: TogiRecordField) -> AnyTogiRecordMember {
    AnyTogiRecordMember::TogiRecordField(node)
  }
}
impl From<TogiShorthandRecordField> for AnyTogiRecordMember {
  fn from(node: TogiShorthandRecordField) -> AnyTogiRecordMember {
    AnyTogiRecordMember::TogiShorthandRecordField(node)
  }
}
impl From<TogiSpreadExpression> for AnyTogiRecordMember {
  fn from(node: TogiSpreadExpression) -> AnyTogiRecordMember {
    AnyTogiRecordMember::TogiSpreadExpression(node)
  }
}
impl AstNode for AnyTogiRecordMember {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiRecordField::KIND_SET
    .union(TogiShorthandRecordField::KIND_SET)
    .union(TogiSpreadExpression::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_RECORD_FIELD | TOGI_SHORTHAND_RECORD_FIELD | TOGI_SPREAD_EXPRESSION
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_RECORD_FIELD => AnyTogiRecordMember::TogiRecordField(TogiRecordField { syntax }),
      TOGI_SHORTHAND_RECORD_FIELD =>
        AnyTogiRecordMember::TogiShorthandRecordField(TogiShorthandRecordField { syntax }),
      TOGI_SPREAD_EXPRESSION =>
        AnyTogiRecordMember::TogiSpreadExpression(TogiSpreadExpression { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiRecordMember::TogiRecordField(it) => &it.syntax,
      AnyTogiRecordMember::TogiShorthandRecordField(it) => &it.syntax,
      AnyTogiRecordMember::TogiSpreadExpression(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiRecordMember::TogiRecordField(it) => it.syntax,
      AnyTogiRecordMember::TogiShorthandRecordField(it) => it.syntax,
      AnyTogiRecordMember::TogiSpreadExpression(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiRecordMember {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiRecordMember::TogiRecordField(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiRecordMember::TogiShorthandRecordField(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiRecordMember::TogiSpreadExpression(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiRecordMember> for SyntaxNode {
  fn from(n: AnyTogiRecordMember) -> SyntaxNode {
    match n {
      AnyTogiRecordMember::TogiRecordField(it) => it.into(),
      AnyTogiRecordMember::TogiShorthandRecordField(it) => it.into(),
      AnyTogiRecordMember::TogiSpreadExpression(it) => it.into(),
    }
  }
}
impl From<AnyTogiRecordMember> for SyntaxElement {
  fn from(n: AnyTogiRecordMember) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiBogusPattern> for AnyTogiRecordPatternField {
  fn from(node: TogiBogusPattern) -> AnyTogiRecordPatternField {
    AnyTogiRecordPatternField::TogiBogusPattern(node)
  }
}
impl From<TogiIdentifierPattern> for AnyTogiRecordPatternField {
  fn from(node: TogiIdentifierPattern) -> AnyTogiRecordPatternField {
    AnyTogiRecordPatternField::TogiIdentifierPattern(node)
  }
}
impl From<TogiRecordPatternField> for AnyTogiRecordPatternField {
  fn from(node: TogiRecordPatternField) -> AnyTogiRecordPatternField {
    AnyTogiRecordPatternField::TogiRecordPatternField(node)
  }
}
impl From<TogiRestPattern> for AnyTogiRecordPatternField {
  fn from(node: TogiRestPattern) -> AnyTogiRecordPatternField {
    AnyTogiRecordPatternField::TogiRestPattern(node)
  }
}
impl From<TogiWildcardPattern> for AnyTogiRecordPatternField {
  fn from(node: TogiWildcardPattern) -> AnyTogiRecordPatternField {
    AnyTogiRecordPatternField::TogiWildcardPattern(node)
  }
}
impl AstNode for AnyTogiRecordPatternField {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiBogusPattern::KIND_SET
    .union(TogiIdentifierPattern::KIND_SET)
    .union(TogiRecordPatternField::KIND_SET)
    .union(TogiRestPattern::KIND_SET)
    .union(TogiWildcardPattern::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_BOGUS_PATTERN
        | TOGI_IDENTIFIER_PATTERN
        | TOGI_RECORD_PATTERN_FIELD
        | TOGI_REST_PATTERN
        | TOGI_WILDCARD_PATTERN
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_BOGUS_PATTERN =>
        AnyTogiRecordPatternField::TogiBogusPattern(TogiBogusPattern { syntax }),
      TOGI_IDENTIFIER_PATTERN =>
        AnyTogiRecordPatternField::TogiIdentifierPattern(TogiIdentifierPattern { syntax }),
      TOGI_RECORD_PATTERN_FIELD =>
        AnyTogiRecordPatternField::TogiRecordPatternField(TogiRecordPatternField { syntax }),
      TOGI_REST_PATTERN => AnyTogiRecordPatternField::TogiRestPattern(TogiRestPattern { syntax }),
      TOGI_WILDCARD_PATTERN =>
        AnyTogiRecordPatternField::TogiWildcardPattern(TogiWildcardPattern { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiRecordPatternField::TogiBogusPattern(it) => &it.syntax,
      AnyTogiRecordPatternField::TogiIdentifierPattern(it) => &it.syntax,
      AnyTogiRecordPatternField::TogiRecordPatternField(it) => &it.syntax,
      AnyTogiRecordPatternField::TogiRestPattern(it) => &it.syntax,
      AnyTogiRecordPatternField::TogiWildcardPattern(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiRecordPatternField::TogiBogusPattern(it) => it.syntax,
      AnyTogiRecordPatternField::TogiIdentifierPattern(it) => it.syntax,
      AnyTogiRecordPatternField::TogiRecordPatternField(it) => it.syntax,
      AnyTogiRecordPatternField::TogiRestPattern(it) => it.syntax,
      AnyTogiRecordPatternField::TogiWildcardPattern(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiRecordPatternField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiRecordPatternField::TogiBogusPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiRecordPatternField::TogiIdentifierPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiRecordPatternField::TogiRecordPatternField(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiRecordPatternField::TogiRestPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiRecordPatternField::TogiWildcardPattern(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiRecordPatternField> for SyntaxNode {
  fn from(n: AnyTogiRecordPatternField) -> SyntaxNode {
    match n {
      AnyTogiRecordPatternField::TogiBogusPattern(it) => it.into(),
      AnyTogiRecordPatternField::TogiIdentifierPattern(it) => it.into(),
      AnyTogiRecordPatternField::TogiRecordPatternField(it) => it.into(),
      AnyTogiRecordPatternField::TogiRestPattern(it) => it.into(),
      AnyTogiRecordPatternField::TogiWildcardPattern(it) => it.into(),
    }
  }
}
impl From<AnyTogiRecordPatternField> for SyntaxElement {
  fn from(n: AnyTogiRecordPatternField) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiAssignmentStatement> for AnyTogiStatement {
  fn from(node: TogiAssignmentStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiAssignmentStatement(node)
  }
}
impl From<TogiBogusStatement> for AnyTogiStatement {
  fn from(node: TogiBogusStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiBogusStatement(node)
  }
}
impl From<TogiBreakStatement> for AnyTogiStatement {
  fn from(node: TogiBreakStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiBreakStatement(node)
  }
}
impl From<TogiContinueStatement> for AnyTogiStatement {
  fn from(node: TogiContinueStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiContinueStatement(node)
  }
}
impl From<TogiExpressionStatement> for AnyTogiStatement {
  fn from(node: TogiExpressionStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiExpressionStatement(node)
  }
}
impl From<TogiFnDeclaration> for AnyTogiStatement {
  fn from(node: TogiFnDeclaration) -> AnyTogiStatement {
    AnyTogiStatement::TogiFnDeclaration(node)
  }
}
impl From<TogiForStatement> for AnyTogiStatement {
  fn from(node: TogiForStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiForStatement(node)
  }
}
impl From<TogiLetStatement> for AnyTogiStatement {
  fn from(node: TogiLetStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiLetStatement(node)
  }
}
impl From<TogiReturnStatement> for AnyTogiStatement {
  fn from(node: TogiReturnStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiReturnStatement(node)
  }
}
impl From<TogiWhileStatement> for AnyTogiStatement {
  fn from(node: TogiWhileStatement) -> AnyTogiStatement {
    AnyTogiStatement::TogiWhileStatement(node)
  }
}
impl AstNode for AnyTogiStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiAssignmentStatement::KIND_SET
    .union(TogiBogusStatement::KIND_SET)
    .union(TogiBreakStatement::KIND_SET)
    .union(TogiContinueStatement::KIND_SET)
    .union(TogiExpressionStatement::KIND_SET)
    .union(TogiFnDeclaration::KIND_SET)
    .union(TogiForStatement::KIND_SET)
    .union(TogiLetStatement::KIND_SET)
    .union(TogiReturnStatement::KIND_SET)
    .union(TogiWhileStatement::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_ASSIGNMENT_STATEMENT
        | TOGI_BOGUS_STATEMENT
        | TOGI_BREAK_STATEMENT
        | TOGI_CONTINUE_STATEMENT
        | TOGI_EXPRESSION_STATEMENT
        | TOGI_FN_DECLARATION
        | TOGI_FOR_STATEMENT
        | TOGI_LET_STATEMENT
        | TOGI_RETURN_STATEMENT
        | TOGI_WHILE_STATEMENT
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_ASSIGNMENT_STATEMENT =>
        AnyTogiStatement::TogiAssignmentStatement(TogiAssignmentStatement { syntax }),
      TOGI_BOGUS_STATEMENT => AnyTogiStatement::TogiBogusStatement(TogiBogusStatement { syntax }),
      TOGI_BREAK_STATEMENT => AnyTogiStatement::TogiBreakStatement(TogiBreakStatement { syntax }),
      TOGI_CONTINUE_STATEMENT =>
        AnyTogiStatement::TogiContinueStatement(TogiContinueStatement { syntax }),
      TOGI_EXPRESSION_STATEMENT =>
        AnyTogiStatement::TogiExpressionStatement(TogiExpressionStatement { syntax }),
      TOGI_FN_DECLARATION => AnyTogiStatement::TogiFnDeclaration(TogiFnDeclaration { syntax }),
      TOGI_FOR_STATEMENT => AnyTogiStatement::TogiForStatement(TogiForStatement { syntax }),
      TOGI_LET_STATEMENT => AnyTogiStatement::TogiLetStatement(TogiLetStatement { syntax }),
      TOGI_RETURN_STATEMENT =>
        AnyTogiStatement::TogiReturnStatement(TogiReturnStatement { syntax }),
      TOGI_WHILE_STATEMENT => AnyTogiStatement::TogiWhileStatement(TogiWhileStatement { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiStatement::TogiAssignmentStatement(it) => &it.syntax,
      AnyTogiStatement::TogiBogusStatement(it) => &it.syntax,
      AnyTogiStatement::TogiBreakStatement(it) => &it.syntax,
      AnyTogiStatement::TogiContinueStatement(it) => &it.syntax,
      AnyTogiStatement::TogiExpressionStatement(it) => &it.syntax,
      AnyTogiStatement::TogiFnDeclaration(it) => &it.syntax,
      AnyTogiStatement::TogiForStatement(it) => &it.syntax,
      AnyTogiStatement::TogiLetStatement(it) => &it.syntax,
      AnyTogiStatement::TogiReturnStatement(it) => &it.syntax,
      AnyTogiStatement::TogiWhileStatement(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiStatement::TogiAssignmentStatement(it) => it.syntax,
      AnyTogiStatement::TogiBogusStatement(it) => it.syntax,
      AnyTogiStatement::TogiBreakStatement(it) => it.syntax,
      AnyTogiStatement::TogiContinueStatement(it) => it.syntax,
      AnyTogiStatement::TogiExpressionStatement(it) => it.syntax,
      AnyTogiStatement::TogiFnDeclaration(it) => it.syntax,
      AnyTogiStatement::TogiForStatement(it) => it.syntax,
      AnyTogiStatement::TogiLetStatement(it) => it.syntax,
      AnyTogiStatement::TogiReturnStatement(it) => it.syntax,
      AnyTogiStatement::TogiWhileStatement(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiStatement::TogiAssignmentStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiBogusStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiBreakStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiContinueStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiExpressionStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiFnDeclaration(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiForStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiLetStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiReturnStatement(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiStatement::TogiWhileStatement(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiStatement> for SyntaxNode {
  fn from(n: AnyTogiStatement) -> SyntaxNode {
    match n {
      AnyTogiStatement::TogiAssignmentStatement(it) => it.into(),
      AnyTogiStatement::TogiBogusStatement(it) => it.into(),
      AnyTogiStatement::TogiBreakStatement(it) => it.into(),
      AnyTogiStatement::TogiContinueStatement(it) => it.into(),
      AnyTogiStatement::TogiExpressionStatement(it) => it.into(),
      AnyTogiStatement::TogiFnDeclaration(it) => it.into(),
      AnyTogiStatement::TogiForStatement(it) => it.into(),
      AnyTogiStatement::TogiLetStatement(it) => it.into(),
      AnyTogiStatement::TogiReturnStatement(it) => it.into(),
      AnyTogiStatement::TogiWhileStatement(it) => it.into(),
    }
  }
}
impl From<AnyTogiStatement> for SyntaxElement {
  fn from(n: AnyTogiStatement) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiBogusType> for AnyTogiType {
  fn from(node: TogiBogusType) -> AnyTogiType {
    AnyTogiType::TogiBogusType(node)
  }
}
impl From<TogiFunctionType> for AnyTogiType {
  fn from(node: TogiFunctionType) -> AnyTogiType {
    AnyTogiType::TogiFunctionType(node)
  }
}
impl From<TogiLiteralType> for AnyTogiType {
  fn from(node: TogiLiteralType) -> AnyTogiType {
    AnyTogiType::TogiLiteralType(node)
  }
}
impl From<TogiParenthesizedType> for AnyTogiType {
  fn from(node: TogiParenthesizedType) -> AnyTogiType {
    AnyTogiType::TogiParenthesizedType(node)
  }
}
impl From<TogiRecordType> for AnyTogiType {
  fn from(node: TogiRecordType) -> AnyTogiType {
    AnyTogiType::TogiRecordType(node)
  }
}
impl From<TogiReferenceType> for AnyTogiType {
  fn from(node: TogiReferenceType) -> AnyTogiType {
    AnyTogiType::TogiReferenceType(node)
  }
}
impl From<TogiRefinementType> for AnyTogiType {
  fn from(node: TogiRefinementType) -> AnyTogiType {
    AnyTogiType::TogiRefinementType(node)
  }
}
impl From<TogiTupleType> for AnyTogiType {
  fn from(node: TogiTupleType) -> AnyTogiType {
    AnyTogiType::TogiTupleType(node)
  }
}
impl From<TogiUnionType> for AnyTogiType {
  fn from(node: TogiUnionType) -> AnyTogiType {
    AnyTogiType::TogiUnionType(node)
  }
}
impl AstNode for AnyTogiType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = TogiBogusType::KIND_SET
    .union(TogiFunctionType::KIND_SET)
    .union(TogiLiteralType::KIND_SET)
    .union(TogiParenthesizedType::KIND_SET)
    .union(TogiRecordType::KIND_SET)
    .union(TogiReferenceType::KIND_SET)
    .union(TogiRefinementType::KIND_SET)
    .union(TogiTupleType::KIND_SET)
    .union(TogiUnionType::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    matches!(
      kind,
      TOGI_BOGUS_TYPE
        | TOGI_FUNCTION_TYPE
        | TOGI_LITERAL_TYPE
        | TOGI_PARENTHESIZED_TYPE
        | TOGI_RECORD_TYPE
        | TOGI_REFERENCE_TYPE
        | TOGI_REFINEMENT_TYPE
        | TOGI_TUPLE_TYPE
        | TOGI_UNION_TYPE
    )
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_BOGUS_TYPE => AnyTogiType::TogiBogusType(TogiBogusType { syntax }),
      TOGI_FUNCTION_TYPE => AnyTogiType::TogiFunctionType(TogiFunctionType { syntax }),
      TOGI_LITERAL_TYPE => AnyTogiType::TogiLiteralType(TogiLiteralType { syntax }),
      TOGI_PARENTHESIZED_TYPE =>
        AnyTogiType::TogiParenthesizedType(TogiParenthesizedType { syntax }),
      TOGI_RECORD_TYPE => AnyTogiType::TogiRecordType(TogiRecordType { syntax }),
      TOGI_REFERENCE_TYPE => AnyTogiType::TogiReferenceType(TogiReferenceType { syntax }),
      TOGI_REFINEMENT_TYPE => AnyTogiType::TogiRefinementType(TogiRefinementType { syntax }),
      TOGI_TUPLE_TYPE => AnyTogiType::TogiTupleType(TogiTupleType { syntax }),
      TOGI_UNION_TYPE => AnyTogiType::TogiUnionType(TogiUnionType { syntax }),
      _ => return None,
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiType::TogiBogusType(it) => &it.syntax,
      AnyTogiType::TogiFunctionType(it) => &it.syntax,
      AnyTogiType::TogiLiteralType(it) => &it.syntax,
      AnyTogiType::TogiParenthesizedType(it) => &it.syntax,
      AnyTogiType::TogiRecordType(it) => &it.syntax,
      AnyTogiType::TogiReferenceType(it) => &it.syntax,
      AnyTogiType::TogiRefinementType(it) => &it.syntax,
      AnyTogiType::TogiTupleType(it) => &it.syntax,
      AnyTogiType::TogiUnionType(it) => &it.syntax,
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiType::TogiBogusType(it) => it.syntax,
      AnyTogiType::TogiFunctionType(it) => it.syntax,
      AnyTogiType::TogiLiteralType(it) => it.syntax,
      AnyTogiType::TogiParenthesizedType(it) => it.syntax,
      AnyTogiType::TogiRecordType(it) => it.syntax,
      AnyTogiType::TogiReferenceType(it) => it.syntax,
      AnyTogiType::TogiRefinementType(it) => it.syntax,
      AnyTogiType::TogiTupleType(it) => it.syntax,
      AnyTogiType::TogiUnionType(it) => it.syntax,
    }
  }
}
impl std::fmt::Debug for AnyTogiType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiType::TogiBogusType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiType::TogiFunctionType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiType::TogiLiteralType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiType::TogiParenthesizedType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiType::TogiRecordType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiType::TogiReferenceType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiType::TogiRefinementType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiType::TogiTupleType(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiType::TogiUnionType(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiType> for SyntaxNode {
  fn from(n: AnyTogiType) -> SyntaxNode {
    match n {
      AnyTogiType::TogiBogusType(it) => it.into(),
      AnyTogiType::TogiFunctionType(it) => it.into(),
      AnyTogiType::TogiLiteralType(it) => it.into(),
      AnyTogiType::TogiParenthesizedType(it) => it.into(),
      AnyTogiType::TogiRecordType(it) => it.into(),
      AnyTogiType::TogiReferenceType(it) => it.into(),
      AnyTogiType::TogiRefinementType(it) => it.into(),
      AnyTogiType::TogiTupleType(it) => it.into(),
      AnyTogiType::TogiUnionType(it) => it.into(),
    }
  }
}
impl From<AnyTogiType> for SyntaxElement {
  fn from(n: AnyTogiType) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl From<TogiVariantPatternField> for AnyTogiVariantPatternField {
  fn from(node: TogiVariantPatternField) -> AnyTogiVariantPatternField {
    AnyTogiVariantPatternField::TogiVariantPatternField(node)
  }
}
impl AstNode for AnyTogiVariantPatternField {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    AnyTogiPattern::KIND_SET.union(TogiVariantPatternField::KIND_SET);

  fn can_cast(kind: SyntaxKind) -> bool {
    match kind {
      TOGI_VARIANT_PATTERN_FIELD => true,
      k if AnyTogiPattern::can_cast(k) => true,
      _ => false,
    }
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    let res = match syntax.kind() {
      TOGI_VARIANT_PATTERN_FIELD =>
        AnyTogiVariantPatternField::TogiVariantPatternField(TogiVariantPatternField { syntax }),
      _ => {
        if let Some(any_togi_pattern) = AnyTogiPattern::cast(syntax) {
          return Some(AnyTogiVariantPatternField::AnyTogiPattern(any_togi_pattern));
        }
        return None;
      },
    };
    Some(res)
  }

  fn syntax(&self) -> &SyntaxNode {
    match self {
      AnyTogiVariantPatternField::TogiVariantPatternField(it) => &it.syntax,
      AnyTogiVariantPatternField::AnyTogiPattern(it) => it.syntax(),
    }
  }

  fn into_syntax(self) -> SyntaxNode {
    match self {
      AnyTogiVariantPatternField::TogiVariantPatternField(it) => it.syntax,
      AnyTogiVariantPatternField::AnyTogiPattern(it) => it.into_syntax(),
    }
  }
}
impl std::fmt::Debug for AnyTogiVariantPatternField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      AnyTogiVariantPatternField::AnyTogiPattern(it) => std::fmt::Debug::fmt(it, f),
      AnyTogiVariantPatternField::TogiVariantPatternField(it) => std::fmt::Debug::fmt(it, f),
    }
  }
}
impl From<AnyTogiVariantPatternField> for SyntaxNode {
  fn from(n: AnyTogiVariantPatternField) -> SyntaxNode {
    match n {
      AnyTogiVariantPatternField::AnyTogiPattern(it) => it.into(),
      AnyTogiVariantPatternField::TogiVariantPatternField(it) => it.into(),
    }
  }
}
impl From<AnyTogiVariantPatternField> for SyntaxElement {
  fn from(n: AnyTogiVariantPatternField) -> SyntaxElement {
    let node: SyntaxNode = n.into();
    node.into()
  }
}
impl std::fmt::Display for AnyTogiArgument {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiArmBody {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiArrayPatternElement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiAttributeArgument {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiClosureParameters {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiEffectOperation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiEffectTerm {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiElseBody {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiFunctionBody {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiHandleSubject {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiHandlerClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiIfCondition {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiImportSpecifiers {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiItem {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiJsxAttribute {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiJsxAttributeValue {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiJsxChild {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiJsxTagName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiMatchArm {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiMethodReceiverTypeArgument {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiPathSegment {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiRecordKey {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiRecordMember {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiRecordPatternField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for AnyTogiVariantPatternField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiArrayExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiArrayPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiArrayRestPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiAssignmentStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiAttribute {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiAttributeArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiAttributeAssignment {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiAttributes {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiAwaitExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiBinaryExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiBlockExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiBooleanLiteralExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiBreakExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiBreakStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiCallArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiCallExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiCastExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiClosureExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiComposeExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiContinueExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiContinueStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEffect {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEffectAliasDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEffectCtlOperation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEffectDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEffectFnOperation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEffectRow {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEffectSum {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiElseClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEnumDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiEnumVariant {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiExportAllDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiExportDefaultDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiExportNamedDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiExportSpecifier {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiExpressionBody {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiExpressionCondition {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiExpressionStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiFnClosureExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiFnDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiForStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiFunctionType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiFunctionTypeParameters {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiGenericParameter {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiHandleExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiIdentifierPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiIfExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiImportDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiImportDefaultSpecifier {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiImportMetaExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiImportSpecifier {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiIndexExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxAttribute {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxAttributeInitializerClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxClosingElement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxClosingFragment {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxElementExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxExpressionAttributeValue {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxExpressionChild {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxFragmentExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxMemberName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxNamespaceName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxOpeningElement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxOpeningFragment {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxSelfClosingElementExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxSpreadAttribute {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxString {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiJsxText {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiLetCondition {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiLetElseClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiLetStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiLiteralPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiLiteralType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiMatchArm {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiMatchExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiMatchGuard {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiMemberExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiMethodReceiver {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiMethodReceiverType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiMethodReceiverTypeArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiModule {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiModuleSourceClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiName {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiNamedArgument {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiNamedImports {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiNamespaceSpecifier {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiNewExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiNumberLiteralExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiOperationClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiOrPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiParameter {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiParameters {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiParenthesizedExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiParenthesizedType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiPathExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiPipeClosureExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiPipeExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiPipeParameter {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiPropagateExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRangeExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRangePattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRecordExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRecordField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRecordPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRecordPatternField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRecordType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiReferenceType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRefinementType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiRestPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiReturnClause {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiReturnExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiReturnStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiReturnType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiSelf {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiShorthandRecordField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiSpreadExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiStringLiteralExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiStructDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiStructFields {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTaggedTemplateExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTemplateElement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTemplateExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTryExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTupleExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTuplePattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTupleType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTurbofish {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTypeAliasDeclaration {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTypeAnnotation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTypeArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTypeBounds {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiTypeParameters {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiUnaryExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiUnionType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiUnsafeExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiVariantFields {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiVariantPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiVariantPatternArguments {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiVariantPatternField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiWhileStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
impl std::fmt::Display for TogiWildcardPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self.syntax(), f)
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct TogiBogus {
  syntax: SyntaxNode,
}
impl TogiBogus {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn items(&self) -> SyntaxElementChildren {
    support::elements(&self.syntax)
  }
}
impl AstNode for TogiBogus {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BOGUS as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BOGUS
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBogus {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBogus")
      .field("items", &DebugSyntaxElementChildren(self.items()))
      .finish()
  }
}
impl From<TogiBogus> for SyntaxNode {
  fn from(n: TogiBogus) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBogus> for SyntaxElement {
  fn from(n: TogiBogus) -> SyntaxElement {
    n.syntax.into()
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct TogiBogusExpression {
  syntax: SyntaxNode,
}
impl TogiBogusExpression {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn items(&self) -> SyntaxElementChildren {
    support::elements(&self.syntax)
  }
}
impl AstNode for TogiBogusExpression {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BOGUS_EXPRESSION as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BOGUS_EXPRESSION
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBogusExpression {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBogusExpression")
      .field("items", &DebugSyntaxElementChildren(self.items()))
      .finish()
  }
}
impl From<TogiBogusExpression> for SyntaxNode {
  fn from(n: TogiBogusExpression) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBogusExpression> for SyntaxElement {
  fn from(n: TogiBogusExpression) -> SyntaxElement {
    n.syntax.into()
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct TogiBogusItem {
  syntax: SyntaxNode,
}
impl TogiBogusItem {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn items(&self) -> SyntaxElementChildren {
    support::elements(&self.syntax)
  }
}
impl AstNode for TogiBogusItem {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BOGUS_ITEM as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BOGUS_ITEM
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBogusItem {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBogusItem")
      .field("items", &DebugSyntaxElementChildren(self.items()))
      .finish()
  }
}
impl From<TogiBogusItem> for SyntaxNode {
  fn from(n: TogiBogusItem) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBogusItem> for SyntaxElement {
  fn from(n: TogiBogusItem) -> SyntaxElement {
    n.syntax.into()
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct TogiBogusMatchArm {
  syntax: SyntaxNode,
}
impl TogiBogusMatchArm {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn items(&self) -> SyntaxElementChildren {
    support::elements(&self.syntax)
  }
}
impl AstNode for TogiBogusMatchArm {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BOGUS_MATCH_ARM as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BOGUS_MATCH_ARM
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBogusMatchArm {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBogusMatchArm")
      .field("items", &DebugSyntaxElementChildren(self.items()))
      .finish()
  }
}
impl From<TogiBogusMatchArm> for SyntaxNode {
  fn from(n: TogiBogusMatchArm) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBogusMatchArm> for SyntaxElement {
  fn from(n: TogiBogusMatchArm) -> SyntaxElement {
    n.syntax.into()
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct TogiBogusPattern {
  syntax: SyntaxNode,
}
impl TogiBogusPattern {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn items(&self) -> SyntaxElementChildren {
    support::elements(&self.syntax)
  }
}
impl AstNode for TogiBogusPattern {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BOGUS_PATTERN as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BOGUS_PATTERN
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBogusPattern {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBogusPattern")
      .field("items", &DebugSyntaxElementChildren(self.items()))
      .finish()
  }
}
impl From<TogiBogusPattern> for SyntaxNode {
  fn from(n: TogiBogusPattern) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBogusPattern> for SyntaxElement {
  fn from(n: TogiBogusPattern) -> SyntaxElement {
    n.syntax.into()
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct TogiBogusStatement {
  syntax: SyntaxNode,
}
impl TogiBogusStatement {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn items(&self) -> SyntaxElementChildren {
    support::elements(&self.syntax)
  }
}
impl AstNode for TogiBogusStatement {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BOGUS_STATEMENT as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BOGUS_STATEMENT
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBogusStatement {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBogusStatement")
      .field("items", &DebugSyntaxElementChildren(self.items()))
      .finish()
  }
}
impl From<TogiBogusStatement> for SyntaxNode {
  fn from(n: TogiBogusStatement) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBogusStatement> for SyntaxElement {
  fn from(n: TogiBogusStatement) -> SyntaxElement {
    n.syntax.into()
  }
}
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct TogiBogusType {
  syntax: SyntaxNode,
}
impl TogiBogusType {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub const fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self { syntax }
  }

  pub fn items(&self) -> SyntaxElementChildren {
    support::elements(&self.syntax)
  }
}
impl AstNode for TogiBogusType {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_BOGUS_TYPE as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_BOGUS_TYPE
  }

  fn cast(syntax: SyntaxNode) -> Option<Self> {
    if Self::can_cast(syntax.kind()) {
      Some(Self { syntax })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    &self.syntax
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax
  }
}
impl std::fmt::Debug for TogiBogusType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("TogiBogusType")
      .field("items", &DebugSyntaxElementChildren(self.items()))
      .finish()
  }
}
impl From<TogiBogusType> for SyntaxNode {
  fn from(n: TogiBogusType) -> SyntaxNode {
    n.syntax
  }
}
impl From<TogiBogusType> for SyntaxElement {
  fn from(n: TogiBogusType) -> SyntaxElement {
    n.syntax.into()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiArgumentList {
  syntax_list: SyntaxList,
}
impl TogiArgumentList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiArgumentList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ARGUMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ARGUMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiArgumentList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiArgumentList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiArgumentList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiArgumentList {
  type Language = Language;
  type Node = AnyTogiArgument;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiArgumentList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiArgumentList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiArgumentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiArgument>;
  type Item = SyntaxResult<AnyTogiArgument>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiArgumentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiArgument>;
  type Item = SyntaxResult<AnyTogiArgument>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiArrayElementList {
  syntax_list: SyntaxList,
}
impl TogiArrayElementList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiArrayElementList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ARRAY_ELEMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ARRAY_ELEMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiArrayElementList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiArrayElementList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiArrayElementList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiArrayElementList {
  type Language = Language;
  type Node = AnyTogiExpression;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiArrayElementList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiArrayElementList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiArrayElementList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiExpression>;
  type Item = SyntaxResult<AnyTogiExpression>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiArrayElementList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiExpression>;
  type Item = SyntaxResult<AnyTogiExpression>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiArrayPatternElementList {
  syntax_list: SyntaxList,
}
impl TogiArrayPatternElementList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiArrayPatternElementList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ARRAY_PATTERN_ELEMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ARRAY_PATTERN_ELEMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiArrayPatternElementList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiArrayPatternElementList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiArrayPatternElementList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiArrayPatternElementList {
  type Language = Language;
  type Node = AnyTogiArrayPatternElement;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiArrayPatternElementList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiArrayPatternElementList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiArrayPatternElementList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiArrayPatternElement>;
  type Item = SyntaxResult<AnyTogiArrayPatternElement>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiArrayPatternElementList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiArrayPatternElement>;
  type Item = SyntaxResult<AnyTogiArrayPatternElement>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiAttributeArgumentList {
  syntax_list: SyntaxList,
}
impl TogiAttributeArgumentList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiAttributeArgumentList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ATTRIBUTE_ARGUMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ATTRIBUTE_ARGUMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiAttributeArgumentList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiAttributeArgumentList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiAttributeArgumentList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiAttributeArgumentList {
  type Language = Language;
  type Node = AnyTogiAttributeArgument;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiAttributeArgumentList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiAttributeArgumentList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiAttributeArgumentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiAttributeArgument>;
  type Item = SyntaxResult<AnyTogiAttributeArgument>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiAttributeArgumentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiAttributeArgument>;
  type Item = SyntaxResult<AnyTogiAttributeArgument>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiAttributeList {
  syntax_list: SyntaxList,
}
impl TogiAttributeList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiAttributeList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ATTRIBUTE_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ATTRIBUTE_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiAttributeList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiAttributeList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiAttributeList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiAttributeList {
  type Language = Language;
  type Node = TogiAttribute;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiAttributeList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiAttributeList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiAttributeList {
  type IntoIter = AstNodeListIterator<Language, TogiAttribute>;
  type Item = TogiAttribute;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiAttributeList {
  type IntoIter = AstNodeListIterator<Language, TogiAttribute>;
  type Item = TogiAttribute;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiEffectOperationList {
  syntax_list: SyntaxList,
}
impl TogiEffectOperationList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiEffectOperationList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EFFECT_OPERATION_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EFFECT_OPERATION_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiEffectOperationList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiEffectOperationList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiEffectOperationList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiEffectOperationList {
  type Language = Language;
  type Node = AnyTogiEffectOperation;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiEffectOperationList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiEffectOperationList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiEffectOperationList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiEffectOperation>;
  type Item = AnyTogiEffectOperation;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiEffectOperationList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiEffectOperation>;
  type Item = AnyTogiEffectOperation;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiExportSpecifierList {
  syntax_list: SyntaxList,
}
impl TogiExportSpecifierList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiExportSpecifierList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_EXPORT_SPECIFIER_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_EXPORT_SPECIFIER_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiExportSpecifierList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiExportSpecifierList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiExportSpecifierList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiExportSpecifierList {
  type Language = Language;
  type Node = TogiExportSpecifier;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiExportSpecifierList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiExportSpecifierList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiExportSpecifierList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiExportSpecifier>;
  type Item = SyntaxResult<TogiExportSpecifier>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiExportSpecifierList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiExportSpecifier>;
  type Item = SyntaxResult<TogiExportSpecifier>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiFieldList {
  syntax_list: SyntaxList,
}
impl TogiFieldList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiFieldList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_FIELD_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_FIELD_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiFieldList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiFieldList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiFieldList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiFieldList {
  type Language = Language;
  type Node = TogiField;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiFieldList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiFieldList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiFieldList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiField>;
  type Item = SyntaxResult<TogiField>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiFieldList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiField>;
  type Item = SyntaxResult<TogiField>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiFunctionTypeParameterList {
  syntax_list: SyntaxList,
}
impl TogiFunctionTypeParameterList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiFunctionTypeParameterList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_FUNCTION_TYPE_PARAMETER_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_FUNCTION_TYPE_PARAMETER_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiFunctionTypeParameterList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiFunctionTypeParameterList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiFunctionTypeParameterList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiFunctionTypeParameterList {
  type Language = Language;
  type Node = AnyTogiType;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiFunctionTypeParameterList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiFunctionTypeParameterList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiFunctionTypeParameterList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiType>;
  type Item = SyntaxResult<AnyTogiType>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiFunctionTypeParameterList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiType>;
  type Item = SyntaxResult<AnyTogiType>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiGenericParameterList {
  syntax_list: SyntaxList,
}
impl TogiGenericParameterList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiGenericParameterList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_GENERIC_PARAMETER_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_GENERIC_PARAMETER_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiGenericParameterList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiGenericParameterList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiGenericParameterList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiGenericParameterList {
  type Language = Language;
  type Node = TogiGenericParameter;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiGenericParameterList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiGenericParameterList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiGenericParameterList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiGenericParameter>;
  type Item = SyntaxResult<TogiGenericParameter>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiGenericParameterList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiGenericParameter>;
  type Item = SyntaxResult<TogiGenericParameter>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiHandlerClauseList {
  syntax_list: SyntaxList,
}
impl TogiHandlerClauseList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiHandlerClauseList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_HANDLER_CLAUSE_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_HANDLER_CLAUSE_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiHandlerClauseList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiHandlerClauseList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiHandlerClauseList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiHandlerClauseList {
  type Language = Language;
  type Node = AnyTogiHandlerClause;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiHandlerClauseList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiHandlerClauseList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiHandlerClauseList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiHandlerClause>;
  type Item = AnyTogiHandlerClause;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiHandlerClauseList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiHandlerClause>;
  type Item = AnyTogiHandlerClause;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiImportSpecifierList {
  syntax_list: SyntaxList,
}
impl TogiImportSpecifierList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiImportSpecifierList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_IMPORT_SPECIFIER_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_IMPORT_SPECIFIER_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiImportSpecifierList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiImportSpecifierList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiImportSpecifierList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiImportSpecifierList {
  type Language = Language;
  type Node = TogiImportSpecifier;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiImportSpecifierList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiImportSpecifierList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiImportSpecifierList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiImportSpecifier>;
  type Item = SyntaxResult<TogiImportSpecifier>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiImportSpecifierList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiImportSpecifier>;
  type Item = SyntaxResult<TogiImportSpecifier>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiItemList {
  syntax_list: SyntaxList,
}
impl TogiItemList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiItemList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_ITEM_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_ITEM_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiItemList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiItemList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiItemList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiItemList {
  type Language = Language;
  type Node = AnyTogiItem;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiItemList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiItemList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiItemList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiItem>;
  type Item = AnyTogiItem;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiItemList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiItem>;
  type Item = AnyTogiItem;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiJsxAttributeList {
  syntax_list: SyntaxList,
}
impl TogiJsxAttributeList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiJsxAttributeList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_ATTRIBUTE_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_ATTRIBUTE_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiJsxAttributeList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiJsxAttributeList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiJsxAttributeList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiJsxAttributeList {
  type Language = Language;
  type Node = AnyTogiJsxAttribute;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiJsxAttributeList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiJsxAttributeList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiJsxAttributeList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiJsxAttribute>;
  type Item = AnyTogiJsxAttribute;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiJsxAttributeList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiJsxAttribute>;
  type Item = AnyTogiJsxAttribute;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiJsxChildList {
  syntax_list: SyntaxList,
}
impl TogiJsxChildList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiJsxChildList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_JSX_CHILD_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_JSX_CHILD_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiJsxChildList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiJsxChildList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiJsxChildList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiJsxChildList {
  type Language = Language;
  type Node = AnyTogiJsxChild;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiJsxChildList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiJsxChildList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiJsxChildList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiJsxChild>;
  type Item = AnyTogiJsxChild;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiJsxChildList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiJsxChild>;
  type Item = AnyTogiJsxChild;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiMatchArmList {
  syntax_list: SyntaxList,
}
impl TogiMatchArmList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiMatchArmList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_MATCH_ARM_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_MATCH_ARM_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiMatchArmList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiMatchArmList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiMatchArmList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiMatchArmList {
  type Language = Language;
  type Node = AnyTogiMatchArm;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiMatchArmList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiMatchArmList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiMatchArmList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiMatchArm>;
  type Item = AnyTogiMatchArm;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiMatchArmList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiMatchArm>;
  type Item = AnyTogiMatchArm;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiMethodReceiverTypeArgumentList {
  syntax_list: SyntaxList,
}
impl TogiMethodReceiverTypeArgumentList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiMethodReceiverTypeArgumentList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> = SyntaxKindSet::from_raw(RawSyntaxKind(
    TOGI_METHOD_RECEIVER_TYPE_ARGUMENT_LIST as u16,
  ));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_METHOD_RECEIVER_TYPE_ARGUMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiMethodReceiverTypeArgumentList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiMethodReceiverTypeArgumentList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiMethodReceiverTypeArgumentList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiMethodReceiverTypeArgumentList {
  type Language = Language;
  type Node = AnyTogiMethodReceiverTypeArgument;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiMethodReceiverTypeArgumentList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiMethodReceiverTypeArgumentList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiMethodReceiverTypeArgumentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiMethodReceiverTypeArgument>;
  type Item = SyntaxResult<AnyTogiMethodReceiverTypeArgument>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiMethodReceiverTypeArgumentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiMethodReceiverTypeArgument>;
  type Item = SyntaxResult<AnyTogiMethodReceiverTypeArgument>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiParameterList {
  syntax_list: SyntaxList,
}
impl TogiParameterList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiParameterList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PARAMETER_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PARAMETER_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiParameterList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiParameterList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiParameterList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiParameterList {
  type Language = Language;
  type Node = TogiParameter;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiParameterList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiParameterList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiParameterList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiParameter>;
  type Item = SyntaxResult<TogiParameter>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiParameterList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiParameter>;
  type Item = SyntaxResult<TogiParameter>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiPathSegmentList {
  syntax_list: SyntaxList,
}
impl TogiPathSegmentList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiPathSegmentList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PATH_SEGMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PATH_SEGMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiPathSegmentList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiPathSegmentList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiPathSegmentList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiPathSegmentList {
  type Language = Language;
  type Node = AnyTogiPathSegment;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiPathSegmentList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiPathSegmentList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiPathSegmentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiPathSegment>;
  type Item = SyntaxResult<AnyTogiPathSegment>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiPathSegmentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiPathSegment>;
  type Item = SyntaxResult<AnyTogiPathSegment>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiPatternList {
  syntax_list: SyntaxList,
}
impl TogiPatternList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiPatternList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PATTERN_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PATTERN_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiPatternList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiPatternList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiPatternList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiPatternList {
  type Language = Language;
  type Node = AnyTogiPattern;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiPatternList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiPatternList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiPatternList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiPattern>;
  type Item = SyntaxResult<AnyTogiPattern>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiPatternList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiPattern>;
  type Item = SyntaxResult<AnyTogiPattern>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiPipeParameterList {
  syntax_list: SyntaxList,
}
impl TogiPipeParameterList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiPipeParameterList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_PIPE_PARAMETER_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_PIPE_PARAMETER_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiPipeParameterList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiPipeParameterList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiPipeParameterList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiPipeParameterList {
  type Language = Language;
  type Node = TogiPipeParameter;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiPipeParameterList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiPipeParameterList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiPipeParameterList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiPipeParameter>;
  type Item = SyntaxResult<TogiPipeParameter>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiPipeParameterList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiPipeParameter>;
  type Item = SyntaxResult<TogiPipeParameter>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiRecordMemberList {
  syntax_list: SyntaxList,
}
impl TogiRecordMemberList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiRecordMemberList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RECORD_MEMBER_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RECORD_MEMBER_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiRecordMemberList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiRecordMemberList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiRecordMemberList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiRecordMemberList {
  type Language = Language;
  type Node = AnyTogiRecordMember;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiRecordMemberList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiRecordMemberList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiRecordMemberList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiRecordMember>;
  type Item = SyntaxResult<AnyTogiRecordMember>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiRecordMemberList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiRecordMember>;
  type Item = SyntaxResult<AnyTogiRecordMember>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiRecordPatternFieldList {
  syntax_list: SyntaxList,
}
impl TogiRecordPatternFieldList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiRecordPatternFieldList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_RECORD_PATTERN_FIELD_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_RECORD_PATTERN_FIELD_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiRecordPatternFieldList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiRecordPatternFieldList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiRecordPatternFieldList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiRecordPatternFieldList {
  type Language = Language;
  type Node = AnyTogiRecordPatternField;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiRecordPatternFieldList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiRecordPatternFieldList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiRecordPatternFieldList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiRecordPatternField>;
  type Item = SyntaxResult<AnyTogiRecordPatternField>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiRecordPatternFieldList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiRecordPatternField>;
  type Item = SyntaxResult<AnyTogiRecordPatternField>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiStatementList {
  syntax_list: SyntaxList,
}
impl TogiStatementList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiStatementList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_STATEMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_STATEMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiStatementList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiStatementList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiStatementList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiStatementList {
  type Language = Language;
  type Node = AnyTogiStatement;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiStatementList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiStatementList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiStatementList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiStatement>;
  type Item = AnyTogiStatement;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiStatementList {
  type IntoIter = AstNodeListIterator<Language, AnyTogiStatement>;
  type Item = AnyTogiStatement;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiTemplateElementList {
  syntax_list: SyntaxList,
}
impl TogiTemplateElementList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiTemplateElementList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TEMPLATE_ELEMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TEMPLATE_ELEMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiTemplateElementList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiTemplateElementList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiTemplateElementList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstNodeList for TogiTemplateElementList {
  type Language = Language;
  type Node = TogiTemplateElement;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiTemplateElementList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiTemplateElementList ")?;
    f.debug_list().entries(self.iter()).finish()
  }
}
impl IntoIterator for &TogiTemplateElementList {
  type IntoIter = AstNodeListIterator<Language, TogiTemplateElement>;
  type Item = TogiTemplateElement;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for TogiTemplateElementList {
  type IntoIter = AstNodeListIterator<Language, TogiTemplateElement>;
  type Item = TogiTemplateElement;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiTupleElementList {
  syntax_list: SyntaxList,
}
impl TogiTupleElementList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiTupleElementList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TUPLE_ELEMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TUPLE_ELEMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiTupleElementList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiTupleElementList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiTupleElementList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiTupleElementList {
  type Language = Language;
  type Node = AnyTogiExpression;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiTupleElementList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiTupleElementList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiTupleElementList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiExpression>;
  type Item = SyntaxResult<AnyTogiExpression>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiTupleElementList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiExpression>;
  type Item = SyntaxResult<AnyTogiExpression>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiTupleTypeElementList {
  syntax_list: SyntaxList,
}
impl TogiTupleTypeElementList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiTupleTypeElementList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TUPLE_TYPE_ELEMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TUPLE_TYPE_ELEMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiTupleTypeElementList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiTupleTypeElementList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiTupleTypeElementList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiTupleTypeElementList {
  type Language = Language;
  type Node = AnyTogiType;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiTupleTypeElementList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiTupleTypeElementList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiTupleTypeElementList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiType>;
  type Item = SyntaxResult<AnyTogiType>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiTupleTypeElementList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiType>;
  type Item = SyntaxResult<AnyTogiType>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiTypeArgumentList {
  syntax_list: SyntaxList,
}
impl TogiTypeArgumentList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiTypeArgumentList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TYPE_ARGUMENT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TYPE_ARGUMENT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiTypeArgumentList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiTypeArgumentList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiTypeArgumentList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiTypeArgumentList {
  type Language = Language;
  type Node = AnyTogiType;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiTypeArgumentList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiTypeArgumentList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiTypeArgumentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiType>;
  type Item = SyntaxResult<AnyTogiType>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiTypeArgumentList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiType>;
  type Item = SyntaxResult<AnyTogiType>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiTypeBoundList {
  syntax_list: SyntaxList,
}
impl TogiTypeBoundList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiTypeBoundList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TYPE_BOUND_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TYPE_BOUND_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiTypeBoundList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiTypeBoundList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiTypeBoundList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiTypeBoundList {
  type Language = Language;
  type Node = TogiName;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiTypeBoundList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiTypeBoundList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiTypeBoundList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiName>;
  type Item = SyntaxResult<TogiName>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiTypeBoundList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiName>;
  type Item = SyntaxResult<TogiName>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiTypeNameList {
  syntax_list: SyntaxList,
}
impl TogiTypeNameList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiTypeNameList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_TYPE_NAME_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_TYPE_NAME_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiTypeNameList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiTypeNameList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiTypeNameList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiTypeNameList {
  type Language = Language;
  type Node = TogiName;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiTypeNameList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiTypeNameList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiTypeNameList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiName>;
  type Item = SyntaxResult<TogiName>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiTypeNameList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiName>;
  type Item = SyntaxResult<TogiName>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiUnionTypeList {
  syntax_list: SyntaxList,
}
impl TogiUnionTypeList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiUnionTypeList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_UNION_TYPE_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_UNION_TYPE_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiUnionTypeList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiUnionTypeList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiUnionTypeList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiUnionTypeList {
  type Language = Language;
  type Node = AnyTogiType;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiUnionTypeList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiUnionTypeList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiUnionTypeList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiType>;
  type Item = SyntaxResult<AnyTogiType>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiUnionTypeList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiType>;
  type Item = SyntaxResult<AnyTogiType>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiVariantList {
  syntax_list: SyntaxList,
}
impl TogiVariantList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiVariantList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_VARIANT_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_VARIANT_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiVariantList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiVariantList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiVariantList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiVariantList {
  type Language = Language;
  type Node = TogiEnumVariant;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiVariantList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiVariantList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiVariantList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiEnumVariant>;
  type Item = SyntaxResult<TogiEnumVariant>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiVariantList {
  type IntoIter = AstSeparatedListNodesIterator<Language, TogiEnumVariant>;
  type Item = SyntaxResult<TogiEnumVariant>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TogiVariantPatternFieldList {
  syntax_list: SyntaxList,
}
impl TogiVariantPatternFieldList {
  /// Create an AstNode from a SyntaxNode without checking its kind
  ///
  /// # Safety
  /// This function must be guarded with a call to [AstNode::can_cast]
  /// or a match on [SyntaxNode::kind]
  #[inline]
  pub fn new_unchecked(syntax: SyntaxNode) -> Self {
    Self {
      syntax_list: syntax.into_list(),
    }
  }
}
impl AstNode for TogiVariantPatternFieldList {
  type Language = Language;

  const KIND_SET: SyntaxKindSet<Language> =
    SyntaxKindSet::from_raw(RawSyntaxKind(TOGI_VARIANT_PATTERN_FIELD_LIST as u16));

  fn can_cast(kind: SyntaxKind) -> bool {
    kind == TOGI_VARIANT_PATTERN_FIELD_LIST
  }

  fn cast(syntax: SyntaxNode) -> Option<TogiVariantPatternFieldList> {
    if Self::can_cast(syntax.kind()) {
      Some(TogiVariantPatternFieldList {
        syntax_list: syntax.into_list(),
      })
    } else {
      None
    }
  }

  fn syntax(&self) -> &SyntaxNode {
    self.syntax_list.node()
  }

  fn into_syntax(self) -> SyntaxNode {
    self.syntax_list.into_node()
  }
}
impl Serialize for TogiVariantPatternFieldList {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.len()))?;
    for e in self.iter() {
      seq.serialize_element(&e)?;
    }
    seq.end()
  }
}
impl AstSeparatedList for TogiVariantPatternFieldList {
  type Language = Language;
  type Node = AnyTogiVariantPatternField;

  fn syntax_list(&self) -> &SyntaxList {
    &self.syntax_list
  }

  fn into_syntax_list(self) -> SyntaxList {
    self.syntax_list
  }
}
impl Debug for TogiVariantPatternFieldList {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TogiVariantPatternFieldList ")?;
    f.debug_list().entries(self.elements()).finish()
  }
}
impl IntoIterator for TogiVariantPatternFieldList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiVariantPatternField>;
  type Item = SyntaxResult<AnyTogiVariantPatternField>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
impl IntoIterator for &TogiVariantPatternFieldList {
  type IntoIter = AstSeparatedListNodesIterator<Language, AnyTogiVariantPatternField>;
  type Item = SyntaxResult<AnyTogiVariantPatternField>;

  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}
#[derive(Clone)]
pub struct DebugSyntaxElementChildren(pub SyntaxElementChildren);
impl Debug for DebugSyntaxElementChildren {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.debug_list()
      .entries(self.clone().0.map(DebugSyntaxElement))
      .finish()
  }
}
struct DebugSyntaxElement(SyntaxElement);
impl Debug for DebugSyntaxElement {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match &self.0 {
      SyntaxElement::Node(node) => {
        map_syntax_node ! (node . clone () , node => std :: fmt :: Debug :: fmt (& node , f))
      },
      SyntaxElement::Token(token) => Debug::fmt(token, f),
    }
  }
}
