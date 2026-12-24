//! Shadow-binding collection shared by migrate and lint.
//!
//! The `deprecated-replacements` migration (this crate) and
//! `sumu_lint`'s tsdoc rule must agree on binding resolution, so
//! both consume this one cluster.

use std::collections::BTreeMap;

use togi_syntax::{
  AstNode as _,
  TextRange,
  TogiFnDeclaration,
  TogiForStatement,
  TogiIdentifierPattern,
  TogiIfExpression,
  TogiLetCondition,
  TogiLetStatement,
  TogiMatchArm,
  TogiName,
  TogiParameter,
  TogiPipeParameter,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiWhileStatement,
};

/// Caller policies for [`collect_shadow_bindings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowBindingOptions {
  /// Treat a bogus statement as a parameter owner.
  ///
  /// A bogus statement is a declaration that failed to parse as a
  /// `fn`; its parameters then shadow over the whole attempted
  /// range. The migrate rewrite opts in (stricter suppression in
  /// malformed code); the lint rule does not.
  pub include_bogus_owner: bool,
  /// Skip variant refs in match/`let`-condition patterns.
  ///
  /// Bare PascalCase-no-underscore names there are
  /// variant/constant references, not bindings (ADR-0008, matching
  /// `sumu_lint`'s unused-binding rule). `let`, parameter, and
  /// `for` patterns always bind.
  pub skip_variant_refs: bool,
}

/// Whether `name` reads as a variant reference (ADR-0008).
#[must_use]
pub fn is_variant_ref_name(name: &str) -> bool {
  name.chars().next().is_some_and(char::is_uppercase) && !name.contains('_')
}

/// Names bound by parameters and locals, scoped to where each binding
/// is visible.
///
/// Parameters scope to their function/closure/handler clause, `let`
/// bindings to the rest of their enclosing scope (never their own
/// initializer), `for` bindings to the loop body, match-arm bindings
/// to the arm, `if let`/`while let` bindings to the then branch/body,
/// and nested (block-local) `fn` declarations to their whole
/// enclosing scope (local `fn`s are hoisted within their block).
/// Shared by `deprecated` (migrate) and `sumu_lint`'s tsdoc rule via
/// the options below.
#[must_use]
pub fn collect_shadow_bindings(
  root: &TogiSyntaxNode,
  options: ShadowBindingOptions,
) -> BTreeMap<String, Vec<TextRange>> {
  let mut bindings: BTreeMap<String, Vec<TextRange>> = BTreeMap::new();
  let insert = |name: String, scope: TextRange, bindings: &mut BTreeMap<String, Vec<TextRange>>| {
    bindings.entry(name).or_default().push(scope);
  };
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_PARAMETER => {
        let Some(parameter) = TogiParameter::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = parameter.pattern() else {
          continue;
        };
        let scope = parameter_owner_range(&node, options.include_bogus_owner)
          .unwrap_or_else(|| node.text_range_with_trivia());
        for name in pattern_binding_names(pattern.syntax(), false) {
          insert(name, scope, &mut bindings);
        }
      },
      TogiSyntaxKind::TOGI_LET_STATEMENT => {
        let Some(let_statement) = TogiLetStatement::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = let_statement.pattern() else {
          continue;
        };
        let start = node.text_range_with_trivia().end();
        let end = enclosing_scope_range(&node).end();
        if start > end {
          continue;
        }
        let scope = TextRange::new(start, end);
        for name in pattern_binding_names(pattern.syntax(), false) {
          insert(name, scope, &mut bindings);
        }
      },
      TogiSyntaxKind::TOGI_FOR_STATEMENT => {
        let Some(for_statement) = TogiForStatement::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = for_statement.pattern() else {
          continue;
        };
        let scope = for_statement.body().map_or_else(
          |_| node.text_range_with_trivia(),
          |body| body.syntax().text_range_with_trivia(),
        );
        for name in pattern_binding_names(pattern.syntax(), false) {
          insert(name, scope, &mut bindings);
        }
      },
      TogiSyntaxKind::TOGI_MATCH_ARM => {
        let Some(arm) = TogiMatchArm::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = arm.pattern() else {
          continue;
        };
        let scope = node.text_range_with_trivia();
        for name in pattern_binding_names(pattern.syntax(), options.skip_variant_refs) {
          insert(name, scope, &mut bindings);
        }
      },
      TogiSyntaxKind::TOGI_LET_CONDITION =>
        for (name, scope) in let_condition_bindings(&node, options.skip_variant_refs) {
          insert(name, scope, &mut bindings);
        },
      TogiSyntaxKind::TOGI_FN_DECLARATION =>
        if let Some((name, scope)) = nested_fn_binding(&node) {
          insert(name, scope, &mut bindings);
        },
      TogiSyntaxKind::TOGI_PIPE_PARAMETER => {
        let Some(parameter) = TogiPipeParameter::cast(node.clone()) else {
          continue;
        };
        let Ok(name) = parameter.name() else {
          continue;
        };
        let scope = node
          .ancestors()
          .find(|ancestor| ancestor.kind() == TogiSyntaxKind::TOGI_PIPE_CLOSURE_EXPRESSION)
          .map_or_else(
            || node.text_range_with_trivia(),
            |owner| owner.text_range_with_trivia(),
          );
        insert(name_info(&name).0, scope, &mut bindings);
      },
      _ => {},
    }
  }
  bindings
}

/// The range an `if let`/`while let` binding is visible over.
///
/// That is the `then` branch of the `if`, or the body of the
/// `while` (never the condition's own initializer or an `else`
/// branch).
#[must_use]
pub fn let_condition_scope(node: &TogiSyntaxNode) -> TextRange {
  if let Some(parent) = node.parent() {
    match parent.kind() {
      TogiSyntaxKind::TOGI_IF_EXPRESSION => {
        if let Some(if_expression) = TogiIfExpression::cast(parent)
          && let Ok(branch) = if_expression.then_branch()
        {
          return branch.syntax().text_range_with_trivia();
        }
      },
      TogiSyntaxKind::TOGI_WHILE_STATEMENT => {
        if let Some(while_statement) = TogiWhileStatement::cast(parent)
          && let Ok(body) = while_statement.body()
        {
          return body.syntax().text_range_with_trivia();
        }
      },
      _ => {},
    }
  }
  node.text_range_with_trivia()
}

/// The `(name, scope)` bindings of an `if let`/`while let` pattern.
#[must_use]
pub fn let_condition_bindings(
  node: &TogiSyntaxNode,
  skip_variant_refs: bool,
) -> Vec<(String, TextRange)> {
  let Some(condition) = TogiLetCondition::cast(node.clone()) else {
    return Vec::new();
  };
  let Ok(pattern) = condition.pattern() else {
    return Vec::new();
  };
  let scope = let_condition_scope(node);
  pattern_binding_names(pattern.syntax(), skip_variant_refs)
    .into_iter()
    .map(|name| (name, scope))
    .collect()
}

/// The `(name, scope)` binding of a block-local `fn` declaration.
///
/// Only a nested `fn` shadows a same-named top-level declaration;
/// top-level (and method) declarations are the names the registries
/// themselves hold, never shadows.
#[must_use]
pub fn nested_fn_binding(node: &TogiSyntaxNode) -> Option<(String, TextRange)> {
  let decl = TogiFnDeclaration::cast(node.clone())?;
  if decl.receiver().is_some() || !is_nested_fn(node) {
    return None;
  }
  let name = name_info(&decl.name().ok()?).0;
  (!name.is_empty()).then(|| (name, parent_scope_range(node)))
}

/// Whether `node` is a nested `fn` declaration.
#[must_use]
pub fn is_nested_fn(node: &TogiSyntaxNode) -> bool {
  parent_ancestors(node).any(|ancestor| {
    matches!(
      ancestor.kind(),
      TogiSyntaxKind::TOGI_BLOCK_EXPRESSION
        | TogiSyntaxKind::TOGI_FN_DECLARATION
        | TogiSyntaxKind::TOGI_CLOSURE_EXPRESSION
        | TogiSyntaxKind::TOGI_FN_CLOSURE_EXPRESSION
    )
  })
}

/// Ancestors of `node`, excluding `node` itself.
///
/// (`ancestors()` yields the node first, which would match a `fn`
/// against itself.)
pub fn parent_ancestors(node: &TogiSyntaxNode) -> impl Iterator<Item = TogiSyntaxNode> {
  std::iter::successors(node.parent(), TogiSyntaxNode::parent)
}

/// Nearest enclosing scope among `node`'s parents.
#[must_use]
pub fn parent_scope_range(node: &TogiSyntaxNode) -> TextRange {
  for ancestor in parent_ancestors(node) {
    if matches!(
      ancestor.kind(),
      TogiSyntaxKind::TOGI_BLOCK_EXPRESSION
        | TogiSyntaxKind::TOGI_FN_DECLARATION
        | TogiSyntaxKind::TOGI_MODULE
        | TogiSyntaxKind::TOGI_CLOSURE_EXPRESSION
        | TogiSyntaxKind::TOGI_MATCH_ARM
    ) {
      return ancestor.text_range_with_trivia();
    }
  }
  node.text_range_with_trivia()
}

/// The range a parameter binding is visible over: its enclosing
/// function, closure, or handler clause.
///
/// A declaration that failed
/// to parse as a `fn` (a bogus statement) still scopes its
/// parameters over the whole attempted declaration, so a rewrite
/// inside malformed code stays suppressed rather than rebinding.
#[must_use]
pub fn parameter_owner_range(
  node: &TogiSyntaxNode,
  include_bogus_owner: bool,
) -> Option<TextRange> {
  node.ancestors().find_map(|ancestor| {
    (matches!(
      ancestor.kind(),
      TogiSyntaxKind::TOGI_FN_DECLARATION
        | TogiSyntaxKind::TOGI_CLOSURE_EXPRESSION
        | TogiSyntaxKind::TOGI_FN_CLOSURE_EXPRESSION
        | TogiSyntaxKind::TOGI_OPERATION_CLAUSE
        | TogiSyntaxKind::TOGI_RETURN_CLAUSE
    ) || (include_bogus_owner && ancestor.kind() == TogiSyntaxKind::TOGI_BOGUS_STATEMENT))
      .then(|| ancestor.text_range_with_trivia())
  })
}

/// Nearest enclosing scope of `node`.
#[must_use]
pub fn enclosing_scope_range(node: &TogiSyntaxNode) -> TextRange {
  for ancestor in node.ancestors() {
    if matches!(
      ancestor.kind(),
      TogiSyntaxKind::TOGI_BLOCK_EXPRESSION
        | TogiSyntaxKind::TOGI_FN_DECLARATION
        | TogiSyntaxKind::TOGI_MODULE
        | TogiSyntaxKind::TOGI_CLOSURE_EXPRESSION
        | TogiSyntaxKind::TOGI_MATCH_ARM
    ) {
      return ancestor.text_range_with_trivia();
    }
  }
  node.text_range_with_trivia()
}

/// Every identifier name bound by a pattern (destructuring included).
#[must_use]
pub fn pattern_binding_names(pattern: &TogiSyntaxNode, skip_variant_refs: bool) -> Vec<String> {
  let mut names = Vec::new();
  for descendant in pattern.descendants() {
    if descendant.kind() != TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN {
      continue;
    }
    if let Some(identifier) = TogiIdentifierPattern::cast(descendant)
      && let Ok(name) = identifier.name()
    {
      let name = name_info(&name).0;
      if skip_variant_refs && is_variant_ref_name(&name) {
        continue;
      }
      names.push(name);
    }
  }
  names
}

/// Whether `name` at `range` is shadowed by a local binding.
#[must_use]
pub fn is_shadowed(
  name: &str,
  range: TextRange,
  bindings: &BTreeMap<String, Vec<TextRange>>,
) -> bool {
  bindings.get(name).is_some_and(|scopes| {
    scopes
      .iter()
      .any(|scope| range.start() >= scope.start() && range.end() <= scope.end())
  })
}

/// The trimmed identifier text and range of a `TogiName`.
#[must_use]
pub fn name_info(name: &TogiName) -> (String, TextRange) {
  name.value_token().map_or_else(
    |_| (name.syntax().to_string(), name.range()),
    |token| (token.text_trimmed().to_owned(), token.text_trimmed_range()),
  )
}
