//! The language definition that ties togi's generated kinds and nodes to
//! `biome_rowan`.

use biome_rowan::{AstNode, Language, RawSyntaxKind, SyntaxKind, TreeBuilder, TriviaPieceKind};

use crate::{
  AnyTogiExpression,
  AnyTogiItem,
  AnyTogiStatement,
  AnyTogiType,
  TogiModule,
  TogiSyntaxFactory,
  TogiSyntaxKind,
  generated::kind_table::KINDS,
};

/// togi as a `biome_rowan` language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TogiLanguage;

impl Language for TogiLanguage {
  type Kind = TogiSyntaxKind;
  type Root = TogiModule;
}

/// A node of togi's lossless syntax tree.
pub type TogiSyntaxNode = biome_rowan::SyntaxNode<TogiLanguage>;
/// A token of togi's lossless syntax tree, with its leading and trailing trivia.
pub type TogiSyntaxToken = biome_rowan::SyntaxToken<TogiLanguage>;
/// A node or a token.
pub type TogiSyntaxElement = biome_rowan::SyntaxElement<TogiLanguage>;
/// The child nodes of a node.
pub type TogiSyntaxNodeChildren = biome_rowan::SyntaxNodeChildren<TogiLanguage>;
/// The child nodes and tokens of a node.
pub type TogiSyntaxElementChildren = biome_rowan::SyntaxElementChildren<TogiLanguage>;
/// A list node.
pub type TogiSyntaxList = biome_rowan::SyntaxList<TogiLanguage>;
/// Builds togi trees from parser events.
pub type TogiSyntaxTreeBuilder = TreeBuilder<'static, TogiLanguage, TogiSyntaxFactory>;

impl From<u16> for TogiSyntaxKind {
  fn from(raw: u16) -> Self {
    KINDS[usize::from(raw)]
  }
}

impl From<TogiSyntaxKind> for u16 {
  fn from(kind: TogiSyntaxKind) -> Self {
    kind as Self
  }
}

impl TogiSyntaxKind {
  /// Whether this kind is a comment.
  #[must_use]
  pub const fn is_comment(self) -> bool {
    matches!(
      self,
      Self::COMMENT | Self::MULTILINE_COMMENT | Self::DOC_COMMENT
    )
  }

  /// Whether this kind is a plain (interpolation-free) string token: `'…'`
  /// or a backtick literal with no interpolations.
  #[must_use]
  pub const fn is_plain_string_literal(self) -> bool {
    matches!(self, Self::TOGI_STRING_LITERAL)
  }

  /// Whether this kind is a reserved word (the codegen keyword table).
  #[must_use]
  pub const fn is_keyword(self) -> bool {
    matches!(
      self,
      Self::FN_KW
        | Self::LET_KW
        | Self::MUT_KW
        | Self::IF_KW
        | Self::ELSE_KW
        | Self::MATCH_KW
        | Self::FOR_KW
        | Self::WHILE_KW
        | Self::BREAK_KW
        | Self::CONTINUE_KW
        | Self::IN_KW
        | Self::RETURN_KW
        | Self::STRUCT_KW
        | Self::ENUM_KW
        | Self::TYPE_KW
        | Self::EFFECT_KW
        | Self::CTL_KW
        | Self::HANDLE_KW
        | Self::WITH_KW
        | Self::IMPORT_KW
        | Self::FROM_KW
        | Self::EXPORT_KW
        | Self::DEFAULT_KW
        | Self::NEW_KW
        | Self::UNSAFE_KW
        | Self::SELF_KW
        | Self::TRUE_KW
        | Self::FALSE_KW
        | Self::AWAIT_KW
        | Self::TRY_KW
        | Self::WHERE_KW
        | Self::PUB_KW
        | Self::CLASS_KW
        | Self::IMPL_KW
        | Self::AS_KW
    )
  }
}

impl SyntaxKind for TogiSyntaxKind {
  const EOF: Self = Self::EOF;
  const TOMBSTONE: Self = Self::TOMBSTONE;

  fn is_bogus(&self) -> bool {
    matches!(
      self,
      Self::TOGI_BOGUS
        | Self::TOGI_BOGUS_ITEM
        | Self::TOGI_BOGUS_STATEMENT
        | Self::TOGI_BOGUS_EXPRESSION
        | Self::TOGI_BOGUS_TYPE
    )
  }

  /// A node whose children do not fit its slots becomes the bogus node of the
  /// union it belongs to, so that its parent can still hold it.
  fn to_bogus(&self) -> Self {
    let kind = *self;
    if AnyTogiExpression::can_cast(kind) {
      Self::TOGI_BOGUS_EXPRESSION
    } else if AnyTogiStatement::can_cast(kind) {
      Self::TOGI_BOGUS_STATEMENT
    } else if AnyTogiItem::can_cast(kind) {
      Self::TOGI_BOGUS_ITEM
    } else if AnyTogiType::can_cast(kind) {
      Self::TOGI_BOGUS_TYPE
    } else {
      Self::TOGI_BOGUS
    }
  }

  fn to_raw(&self) -> RawSyntaxKind {
    RawSyntaxKind(*self as u16)
  }

  fn from_raw(raw: RawSyntaxKind) -> Self {
    Self::from(raw.0)
  }

  fn is_root(&self) -> bool {
    *self == Self::TOGI_MODULE
  }

  fn is_list(&self) -> bool {
    Self::is_list(*self)
  }

  fn is_trivia(self) -> bool {
    matches!(
      self,
      Self::NEWLINE
        | Self::WHITESPACE
        | Self::COMMENT
        | Self::MULTILINE_COMMENT
        | Self::DOC_COMMENT
    )
  }

  fn is_allowed_before_suppressions(&self) -> bool {
    *self == Self::UNICODE_BOM
  }

  fn to_string(&self) -> Option<&'static str> {
    Self::to_string(self)
  }
}

/// The well-formed top-level items under a bogus root, in source order.
///
/// A file whose root became [`TogiSyntaxKind::TOGI_BOGUS`] (an item the
/// item-list slot cannot hold bogus-parses the list, then the module)
/// still holds its well-formed items as direct children of generic bogus
/// wrappers. Only generic [`TogiSyntaxKind::TOGI_BOGUS`] wrappers (and an
/// item list, should one survive) are transparent: a typed bogus child
/// (`TOGI_BOGUS_ITEM`, `TOGI_BOGUS_STATEMENT`, …) is itself broken, so its
/// subtree stays skipped — recovering from a wholly bogus file yields no
/// items, only the root diagnostic, with no cascades from its interior.
#[must_use]
pub fn bogus_root_items(root: &TogiSyntaxNode) -> Vec<AnyTogiItem> {
  fn collect(node: &TogiSyntaxNode, items: &mut Vec<AnyTogiItem>) {
    for child in node.children() {
      let kind = child.kind();
      if kind == TogiSyntaxKind::TOGI_BOGUS || kind == TogiSyntaxKind::TOGI_ITEM_LIST {
        collect(&child, items);
      } else if let Some(item) = AnyTogiItem::cast(child)
        && kind != TogiSyntaxKind::TOGI_BOGUS_ITEM
      {
        items.push(item);
      }
    }
  }
  let mut items = Vec::new();
  collect(root, &mut items);
  items
}

impl TryFrom<TogiSyntaxKind> for TriviaPieceKind {
  type Error = ();

  fn try_from(kind: TogiSyntaxKind) -> Result<Self, Self::Error> {
    match kind {
      TogiSyntaxKind::NEWLINE => Ok(Self::Newline),
      TogiSyntaxKind::WHITESPACE => Ok(Self::Whitespace),
      TogiSyntaxKind::COMMENT => Ok(Self::SingleLineComment),
      // Doc comments are trivia again (like Biome's JSDoc), so they share the
      // multi-line comment classification; the `doc_comments` accessors tell
      // them apart from plain `/* ... */` by their `/**` prefix.
      TogiSyntaxKind::MULTILINE_COMMENT | TogiSyntaxKind::DOC_COMMENT => Ok(Self::MultiLineComment),
      _ => Err(()),
    }
  }
}
