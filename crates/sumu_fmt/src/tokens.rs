//! Token collection for the formatter.

use rustc_hash::FxHashMap;
use togi_syntax::{
  TogiSyntaxElement,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiSyntaxToken,
  TriviaPieceKind,
};

use super::kinds::{
  BINARY_OP_KINDS,
  BOUNDARY_KINDS,
  BREAK_LIST_KINDS,
  COMMA_LIST_KINDS,
  JSX_KINDS,
  STRUCTURAL_KINDS,
  TYPE_KINDS,
};

#[derive(Debug, Clone)]
pub struct Comment {
  pub text: String,
  pub line: bool,
  pub newlines_before: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairCategory {
  Block,
  OpList,
  Arms,
  CommaList,
  TupleList,
  Single,
}

#[derive(Debug, Clone)]
#[expect(clippy::struct_excessive_bools)]
pub struct Pair {
  pub open: usize,
  pub close: usize,
  pub category: PairCategory,
  pub multiline: bool,
  pub empty: bool,
  pub top_commas: Vec<usize>,
  pub insert_trailing_comma: bool,
  pub drop_commas: Vec<usize>,
  /// Width fitting delegated to dprint at print time (call arguments
  /// not forced multiline by layout or comments).
  pub width_decided: bool,
  /// Width fitting measured at build time by a trial flat replay
  /// (parameter lists and other comma-list families): the flat layout
  /// is only used when it fits by the actual column where the opener
  /// is emitted, so following same-line content can never pull the
  /// pair open the way the printer's save-point rollback does.
  pub measured: bool,
}

#[derive(Debug, Clone)]
#[expect(clippy::struct_excessive_bools)]
pub struct Tok {
  pub kind: TogiSyntaxKind,
  pub text: String,
  pub effective_text: String,
  pub parent: Option<TogiSyntaxKind>,
  pub leading_newlines: usize,
  pub leading_tail_newlines: usize,
  pub leading_comments: Vec<Comment>,
  pub trailing_comments: Vec<Comment>,
  pub trailing_line_comment: bool,
  pub boundary_start: usize,
  pub depth_before: usize,
  pub is_unary_op: bool,
  pub is_binary_op: bool,
  pub is_pipe_closer: bool,
  pub element_list: Option<TogiSyntaxKind>,
  pub structural: bool,
  pub in_type: bool,
  pub in_jsx: bool,
  pub in_jsx_attr_init: bool,
  /// The head/literal token opening a tagged template's template part:
  /// glued to its tag with no intervening space.
  pub tagged_template_head: bool,
  pub in_jsx_namespace: bool,
  pub in_template: bool,
  pub in_template_element: bool,
  pub in_single_line_template: bool,
  pub in_pipe_closure: bool,
  pub enclosing_pair: Option<usize>,
}

impl Tok {
  pub const fn has_comment(&self) -> bool {
    !self.leading_comments.is_empty() || !self.trailing_comments.is_empty()
  }

  pub fn has_line_comment(&self) -> bool {
    self.leading_comments.iter().any(|c| c.line) || self.trailing_line_comment
  }
}

macro_rules! extract_comments {
  ($pieces:expr) => {{
    let mut comments: Vec<Comment> = Vec::new();
    let mut newlines = 0usize;
    let mut pending = 0usize;
    for piece in $pieces {
      match piece.kind() {
        TriviaPieceKind::Newline => {
          newlines += 1;
          pending += 1;
        },
        kind if kind.is_comment() => {
          comments.push(Comment {
            text: piece.text().to_owned(),
            line: !piece.text().starts_with("/*"),
            newlines_before: pending,
          });
          pending = 0;
        },
        _ => {},
      }
    }
    (comments, newlines, pending)
  }};
}

pub fn collect_raw_tokens(node: &TogiSyntaxNode, out: &mut Vec<TogiSyntaxToken>) {
  for element in node.children_with_tokens() {
    match element {
      TogiSyntaxElement::Token(token) => out.push(token),
      TogiSyntaxElement::Node(child) => collect_raw_tokens(&child, out),
    }
  }
}

pub fn first_index_of(
  node: &TogiSyntaxNode,
  offset_to_index: &FxHashMap<u32, usize>,
) -> Option<usize> {
  let first = node.first_token()?;
  offset_to_index
    .get(&u32::from(first.text_range().start()))
    .copied()
}

pub fn mark_tokens(
  root: &TogiSyntaxNode,
  raw_len: usize,
  offset_to_index: &FxHashMap<u32, usize>,
) -> (
  Vec<bool>,
  Vec<Option<TogiSyntaxKind>>,
  FxHashMap<usize, usize>,
) {
  let mut structural = vec![false; raw_len];
  let mut element_list: Vec<Option<TogiSyntaxKind>> = vec![None; raw_len];
  let mut block_stmt_counts: FxHashMap<usize, usize> = FxHashMap::default();
  for node in root.descendants() {
    let node_kind = node.kind();
    if STRUCTURAL_KINDS.contains(&node_kind)
      && let Some(index) = first_index_of(&node, offset_to_index)
    {
      structural[index] = true;
    }
    if node_kind.is_list()
      && (BREAK_LIST_KINDS.contains(&node_kind) || COMMA_LIST_KINDS.contains(&node_kind))
    {
      for child in node.children() {
        if let Some(index) = first_index_of(&child, offset_to_index) {
          element_list[index] = Some(node_kind);
        }
      }
    }
    if node_kind == TogiSyntaxKind::TOGI_BLOCK_EXPRESSION
      && let Some(index) = first_index_of(&node, offset_to_index)
    {
      let count = node
        .children()
        .find(|child| child.kind() == TogiSyntaxKind::TOGI_STATEMENT_LIST)
        .map_or(0, |list| list.children().count());
      block_stmt_counts.insert(index, count);
    }
  }

  (structural, element_list, block_stmt_counts)
}

pub fn bracket_depths(raw: &[TogiSyntaxToken]) -> Vec<usize> {
  let mut depths = Vec::with_capacity(raw.len());
  let mut depth = 0usize;
  for token in raw {
    depths.push(depth);
    match token.kind() {
      TogiSyntaxKind::L_PAREN | TogiSyntaxKind::L_CURLY | TogiSyntaxKind::L_BRACK => depth += 1,
      TogiSyntaxKind::R_PAREN | TogiSyntaxKind::R_CURLY | TogiSyntaxKind::R_BRACK => {
        depth = depth.saturating_sub(1);
      },
      _ => {},
    }
  }

  depths
}

/// Template membership of a token, per enclosing template (nearest
/// first): a token is inside a template *element* when a
/// `TogiTemplateElement` ancestor is consumed by the
/// `TogiTemplateExpression` above it. The head token itself belongs to
/// no element. The second result records whether any such enclosing
/// template is single-line (its text holds no line break): no break may
/// ever be generated inside a single-line template's elements.
pub fn template_membership(token: &TogiSyntaxToken) -> (bool, bool) {
  let mut in_element = false;
  let mut in_single = false;
  let mut seen_element = false;
  for node in token.ancestors() {
    match node.kind() {
      TogiSyntaxKind::TOGI_TEMPLATE_ELEMENT => seen_element = true,
      TogiSyntaxKind::TOGI_TEMPLATE_EXPRESSION if seen_element => {
        in_element = true;
        seen_element = false;
        if !node_has_newline_token(&node) {
          in_single = true;
        }
      },
      _ => {},
    }
  }
  (in_element, in_single)
}

/// Whether this token opens a tagged template's template part: a head
/// chunk or plain backtick literal directly inside a
/// `TogiTemplateExpression` under a `TogiTaggedTemplateExpression`.
fn is_tagged_template_head(
  kind: TogiSyntaxKind,
  parent: Option<TogiSyntaxKind>,
  parent_node: Option<&TogiSyntaxNode>,
) -> bool {
  parent == Some(TogiSyntaxKind::TOGI_TEMPLATE_EXPRESSION)
    && matches!(
      kind,
      TogiSyntaxKind::TOGI_STRING_HEAD | TogiSyntaxKind::TOGI_STRING_LITERAL
    )
    && parent_node
      .and_then(TogiSyntaxNode::parent)
      .is_some_and(|grand| grand.kind() == TogiSyntaxKind::TOGI_TAGGED_TEMPLATE_EXPRESSION)
}

/// Whether any token inside `node` has a line break in its own text:
/// a multi-line template's head or chunk tokens span lines.
fn node_has_newline_token(node: &TogiSyntaxNode) -> bool {
  node.children_with_tokens().any(|element| match element {
    TogiSyntaxElement::Token(token) => token.text_trimmed().contains('\n'),
    TogiSyntaxElement::Node(child) => node_has_newline_token(&child),
  })
}

pub fn collect_tokens(root: &TogiSyntaxNode) -> (Vec<Tok>, Vec<Comment>, FxHashMap<usize, usize>) {
  let mut raw: Vec<TogiSyntaxToken> = Vec::new();
  collect_raw_tokens(root, &mut raw);
  raw.retain(|token| token.kind() != TogiSyntaxKind::EOF);
  let (eof_comments, eof_newlines, _) = match root.last_token() {
    Some(last) if last.kind() == TogiSyntaxKind::EOF => {
      extract_comments!(last.leading_trivia().pieces())
    },
    _ => (Vec::new(), 0, 0),
  };

  let offset_to_index: FxHashMap<u32, usize> = raw
    .iter()
    .enumerate()
    .map(|(index, token)| (u32::from(token.text_range().start()), index))
    .collect();
  let index_of = |node: &TogiSyntaxNode| -> Option<usize> {
    let first = node.first_token()?;
    offset_to_index
      .get(&u32::from(first.text_range().start()))
      .copied()
  };

  let (structural, element_list, block_stmt_counts) =
    mark_tokens(root, raw.len(), &offset_to_index);
  let depths = bracket_depths(&raw);

  let mut toks: Vec<Tok> = Vec::with_capacity(raw.len());
  for (index, token) in raw.iter().enumerate() {
    let parent_node = token.parent();
    let parent = parent_node.as_ref().map(TogiSyntaxNode::kind);
    let ancestors: Vec<TogiSyntaxKind> = token.ancestors().map(|node| node.kind()).collect();
    let (in_template_element, in_single_line_template) = template_membership(token);
    let (leading_comments, leading_newlines, leading_tail_newlines) =
      extract_comments!(token.leading_trivia().pieces());
    let (trailing_comments, _, _) = extract_comments!(token.trailing_trivia().pieces());
    let trailing_line_comment = trailing_comments.iter().any(|c| c.line);
    let skipped: String = token
      .trailing_trivia()
      .pieces()
      .filter(|piece| piece.kind() == TriviaPieceKind::Skipped)
      .map(|piece| piece.text().to_owned())
      .collect();
    let range_start = token.text_range().start();
    let is_unary_op = matches!(
      token.kind(),
      TogiSyntaxKind::MINUS | TogiSyntaxKind::PLUS | TogiSyntaxKind::BANG
    ) && parent.is_some_and(|kind| {
      (kind == TogiSyntaxKind::TOGI_UNARY_EXPRESSION
        || kind == TogiSyntaxKind::TOGI_LITERAL_PATTERN)
        && parent_node.as_ref().is_some_and(|node| {
          node
            .first_token()
            .is_some_and(|first| first.text_range().start() == range_start)
        })
    });
    let is_binary_op = parent == Some(TogiSyntaxKind::TOGI_BINARY_EXPRESSION)
      && BINARY_OP_KINDS.contains(&token.kind());
    let is_pipe_closer = parent == Some(TogiSyntaxKind::TOGI_PIPE_CLOSURE_EXPRESSION)
      && token.kind() == TogiSyntaxKind::PIPE
      && parent_node
        .as_ref()
        .and_then(TogiSyntaxNode::first_token)
        .is_some_and(|first| first.text_range().start() != range_start);
    let tagged_template_head = is_tagged_template_head(token.kind(), parent, parent_node.as_ref());
    let boundary_start = token
      .ancestors()
      .find(|node| BOUNDARY_KINDS.contains(&node.kind()))
      .and_then(|node| index_of(&node))
      .unwrap_or(0);
    let contains = |set: &[TogiSyntaxKind]| ancestors.iter().any(|kind| set.contains(kind));
    toks.push(Tok {
      kind: token.kind(),
      text: token.text_trimmed().to_owned(),
      effective_text: format!("{}{skipped}", token.text_trimmed()),
      parent,
      leading_newlines,
      leading_tail_newlines,
      leading_comments,
      trailing_comments,
      trailing_line_comment,
      boundary_start,
      depth_before: depths[index],
      is_unary_op,
      is_binary_op,
      is_pipe_closer,
      element_list: element_list[index],
      structural: structural[index],
      in_type: contains(TYPE_KINDS),
      in_jsx: contains(JSX_KINDS),
      in_jsx_attr_init: contains(&[TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE]),
      tagged_template_head,
      in_jsx_namespace: contains(&[TogiSyntaxKind::TOGI_JSX_NAMESPACE_NAME]),
      in_template: contains(&[TogiSyntaxKind::TOGI_TEMPLATE_EXPRESSION]),
      in_template_element,
      in_single_line_template,
      in_pipe_closure: contains(&[TogiSyntaxKind::TOGI_PIPE_CLOSURE_EXPRESSION]),
      enclosing_pair: None,
    });
  }
  let _ = eof_newlines;
  (toks, eof_comments, block_stmt_counts)
}

/// Every comment's text, in source order (leading and trailing trivia of
/// every token, EOF included). The round-trip guard compares this
/// sequence so a comment can never vanish silently; commas are allowed
/// to differ (arm/trailing comma rules), comment text is not.
pub fn comment_texts(root: &TogiSyntaxNode) -> Vec<String> {
  let mut all_tokens: Vec<TogiSyntaxToken> = Vec::new();
  collect_raw_tokens(root, &mut all_tokens);
  let mut texts = Vec::new();
  for token in &all_tokens {
    for piece in token
      .leading_trivia()
      .pieces()
      .chain(token.trailing_trivia().pieces())
    {
      if piece.kind().is_comment() {
        texts.push(piece.text().to_owned());
      }
    }
  }
  texts
}

pub fn significant_texts(root: &TogiSyntaxNode) -> Vec<String> {
  let mut all_tokens: Vec<TogiSyntaxToken> = Vec::new();
  collect_raw_tokens(root, &mut all_tokens);
  let mut texts = Vec::new();
  for token in &all_tokens {
    if token.kind() == TogiSyntaxKind::EOF || token.kind() == TogiSyntaxKind::COMMA {
      continue;
    }
    let skipped: String = token
      .trailing_trivia()
      .pieces()
      .filter(|piece| piece.kind() == TriviaPieceKind::Skipped)
      .map(|piece| piece.text().to_owned())
      .collect();
    texts.push(format!("{}{skipped}", token.text_trimmed()));
  }
  texts
}
