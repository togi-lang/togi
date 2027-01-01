//! The `sumu/unused-binding`, `sumu/unnecessary-mut` and
//! `sumu/unused-import` rules, plus usage collection.

use togi_syntax::{
  AnyTogiPattern,
  AstNode as _,
  TextRange,
  TextSize,
  TogiEffect,
  TogiIdentifierPattern,
  TogiImportDeclaration,
  TogiLetStatement,
  TogiName,
  TogiSyntaxKind,
  TogiSyntaxNode,
};
// `binding.<method>(...)` on a mutating collection method
// (`togi_types::MUTATING_COLLECTION_METHODS`, ADR-0006/0024) is a
// legitimate use of `mut` and suppresses `sumu/unnecessary-mut`.
use togi_types::MUTATING_COLLECTION_METHODS;

use super::{helpers::name_info, naming::ignored_name};
use crate::{
  LintDiagnostic,
  Severity,
  UNNECESSARY_MUT_CODE,
  UNUSED_BINDING_CODE,
  UNUSED_IMPORT_CODE,
  allow::{ImportBinding, State},
};

pub fn collect_usages(root: &TogiSyntaxNode, state: &mut State) {
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_PATH_EXPRESSION => {
        if let Some(path) = togi_syntax::TogiPathExpression::cast(node.clone())
          && let Some(first) = first_path_segment(&path)
          && let Some(name_node) = first.as_togi_name()
        {
          state.references.push(name_info(name_node));
        }
      },
      TogiSyntaxKind::TOGI_REFERENCE_TYPE | TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE =>
        if let Some(Ok(name_node)) = first_type_or_receiver_name(&node) {
          state.references.push(name_info(&name_node));
        },
      TogiSyntaxKind::TOGI_SHORTHAND_RECORD_FIELD => {
        if let Some(field) = togi_syntax::TogiShorthandRecordField::cast(node.clone())
          && let Ok(name_node) = field.name()
        {
          state.references.push(name_info(&name_node));
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_SPECIFIER => {
        if let Some(spec) = togi_syntax::TogiExportSpecifier::cast(node.clone())
          && let Ok(name_node) = spec.name()
        {
          state.references.push(name_info(&name_node));
        }
      },
      TogiSyntaxKind::TOGI_EFFECT => {
        if let Some(effect) = TogiEffect::cast(node.clone())
          && let Ok(name_node) = effect.name()
        {
          let info = name_info(&name_node);
          state.effects.push(info.clone());
          state.references.push(info);
        }
      },
      TogiSyntaxKind::TOGI_ASSIGNMENT_STATEMENT => {
        if let Some(assign) = togi_syntax::TogiAssignmentStatement::cast(node.clone())
          && let Ok(target) = assign.target()
          && let Some(root_name) = assignment_root_name(&target.syntax().clone())
        {
          state.assignments.push(root_name);
        }
      },
      TogiSyntaxKind::TOGI_CALL_EXPRESSION => {
        if let Some(call) = togi_syntax::TogiCallExpression::cast(node.clone())
          && let Ok(callee) = call.callee()
          && callee.syntax().kind() == TogiSyntaxKind::TOGI_MEMBER_EXPRESSION
          && let Some(member) = togi_syntax::TogiMemberExpression::cast(callee.syntax().clone())
          && let Ok(member_name) = member.member()
          && MUTATING_COLLECTION_METHODS.contains(&name_info(&member_name).0.as_str())
          && let Ok(object) = member.object()
          && let Some(root_name) = assignment_root_name(&object.syntax().clone())
        {
          state.mutating_calls.push(root_name);
        }
      },
      TogiSyntaxKind::TOGI_IMPORT_DECLARATION => {
        collect_import(&node, state);
      },
      TogiSyntaxKind::TOGI_JSX_NAME => {
        if is_jsx_tag_name(&node)
          && let Some(jsx) = togi_syntax::TogiJsxName::cast(node.clone())
          && let Ok(token) = jsx.value_token()
        {
          state
            .references
            .push((token.text_trimmed().to_owned(), token.text_trimmed_range()));
        }
      },
      TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN => {
        // A bare PascalCase pattern name in a match arm refers to a
        // variant/constant rather than binding (ADR-0008), so it
        // counts as a use. In a binding position (`let`, parameter,
        // `for`, …) it binds a name instead and is not a use — see
        // `is_binding_pattern`.
        if !is_binding_pattern(&node)
          && let Some(pattern) = TogiIdentifierPattern::cast(node.clone())
          && let Ok(name_node) = pattern.name()
        {
          let (text, range) = name_info(&name_node);
          if text.chars().next().is_some_and(char::is_uppercase) {
            state.references.push((text, range));
          }
        }
      },
      TogiSyntaxKind::TOGI_VARIANT_PATTERN => {
        // `StoreError::InvalidInput(msg)` in a pattern refers to the enum
        // via its first path segment. Nested bindings are visited separately
        // as identifier patterns above, so a snake_case binding named like
        // an import still does not count as a use.
        if let Some(pattern) = togi_syntax::TogiVariantPattern::cast(node.clone()) {
          let segments = pattern.segments();
          if let Some(first) = (&segments).into_iter().next().and_then(Result::ok)
            && let Some(name_node) = first.as_togi_name()
          {
            state.references.push(name_info(name_node));
          }
        }
      },
      _ => {},
    }
  }
}

fn collect_import(node: &TogiSyntaxNode, state: &mut State) {
  let Some(import) = TogiImportDeclaration::cast(node.clone()) else {
    return;
  };
  if let Some(default) = import.default_specifier()
    && let Ok(name_node) = default.name()
  {
    state.imports.push(ImportBinding {
      local_name: name_info(&name_node).0,
      range: name_info(&name_node).1,
    });
  }
  if let Some(any) = import.specifiers() {
    match any {
      togi_syntax::AnyTogiImportSpecifiers::TogiNamedImports(named) => {
        for spec in &named.specifiers() {
          let Ok(spec) = spec else {
            continue;
          };
          let local = spec.alias().or_else(|| spec.name().ok());
          if let Some(name_node) = local {
            let (local_name, range) = name_info(&name_node);
            state.imports.push(ImportBinding { local_name, range });
          }
        }
      },
      togi_syntax::AnyTogiImportSpecifiers::TogiNamespaceSpecifier(ns) => {
        if let Ok(name_node) = ns.name() {
          let (local_name, range) = name_info(&name_node);
          state.imports.push(ImportBinding { local_name, range });
        }
      },
    }
  }
}

pub fn first_path_segment(
  path: &togi_syntax::TogiPathExpression,
) -> Option<togi_syntax::AnyTogiPathSegment> {
  let segments = path.segments();
  (&segments).into_iter().next().and_then(Result::ok)
}

fn first_type_name(
  ty: &togi_syntax::TogiReferenceType,
) -> Option<togi_syntax::SyntaxResult<TogiName>> {
  let names = ty.names();
  (&names).into_iter().next()
}

fn first_receiver_type_name(
  ty: &togi_syntax::TogiMethodReceiverType,
) -> Option<togi_syntax::SyntaxResult<TogiName>> {
  let names = ty.names();
  (&names).into_iter().next()
}

fn first_type_or_receiver_name(
  node: &TogiSyntaxNode,
) -> Option<togi_syntax::SyntaxResult<TogiName>> {
  if node.kind() == TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE {
    togi_syntax::TogiMethodReceiverType::cast(node.clone())
      .and_then(|ty| first_receiver_type_name(&ty))
  } else {
    togi_syntax::TogiReferenceType::cast(node.clone()).and_then(|ty| first_type_name(&ty))
  }
}

fn assignment_root_name(target: &TogiSyntaxNode) -> Option<(String, TextRange)> {
  match target.kind() {
    TogiSyntaxKind::TOGI_PATH_EXPRESSION => {
      let path = togi_syntax::TogiPathExpression::cast(target.clone())?;
      let first = first_path_segment(&path)?;
      let name_node = first.as_togi_name()?;
      Some(name_info(name_node))
    },
    TogiSyntaxKind::TOGI_MEMBER_EXPRESSION => {
      let member = togi_syntax::TogiMemberExpression::cast(target.clone())?;
      assignment_root_name(&member.object().ok()?.syntax().clone())
    },
    TogiSyntaxKind::TOGI_INDEX_EXPRESSION => {
      let index = togi_syntax::TogiIndexExpression::cast(target.clone())?;
      assignment_root_name(&index.object().ok()?.syntax().clone())
    },
    TogiSyntaxKind::TOGI_PARENTHESIZED_EXPRESSION => {
      let paren = togi_syntax::TogiParenthesizedExpression::cast(target.clone())?;
      assignment_root_name(&paren.expression().ok()?.syntax().clone())
    },
    _ => None,
  }
}

pub fn is_jsx_tag_name(node: &TogiSyntaxNode) -> bool {
  let mut in_tag = false;
  for ancestor in node.ancestors() {
    match ancestor.kind() {
      TogiSyntaxKind::TOGI_JSX_ATTRIBUTE
      | TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_LIST
      | TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE => return false,
      TogiSyntaxKind::TOGI_JSX_OPENING_ELEMENT
      | TogiSyntaxKind::TOGI_JSX_CLOSING_ELEMENT
      | TogiSyntaxKind::TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION => in_tag = true,
      TogiSyntaxKind::TOGI_JSX_MEMBER_NAME | TogiSyntaxKind::TOGI_JSX_NAME => {},
      _ =>
        if in_tag {
          return true;
        },
    }
  }
  in_tag
}

struct Binding {
  name: String,
  range: TextRange,
  is_mut: bool,
}

fn pattern_bindings(pattern: &AnyTogiPattern) -> Vec<Binding> {
  let mut bindings = Vec::new();
  for node in pattern.syntax().descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN {
      continue;
    }
    let Some(id) = TogiIdentifierPattern::cast(node) else {
      continue;
    };
    let Ok(name_node) = id.name() else {
      continue;
    };
    let (name, range) = name_info(&name_node);
    bindings.push(Binding {
      name,
      range,
      is_mut: id.mut_token().is_some(),
    });
  }
  bindings
}

/// Whether `node` (an identifier pattern) sits in a binding
/// position — a `let`, parameter, `for`, or `if let`/`while let`
/// pattern — as opposed to a match-arm pattern, where a bare
/// `PascalCase` name is a variant/constant reference (ADR-0008).
/// The first decisive ancestor wins, mirroring the naming rule's
/// match-arm context check.
fn is_binding_pattern(node: &TogiSyntaxNode) -> bool {
  for ancestor in node.ancestors() {
    match ancestor.kind() {
      TogiSyntaxKind::TOGI_MATCH_ARM => return false,
      TogiSyntaxKind::TOGI_LET_STATEMENT
      | TogiSyntaxKind::TOGI_PARAMETER
      | TogiSyntaxKind::TOGI_FOR_STATEMENT
      | TogiSyntaxKind::TOGI_LET_CONDITION
      | TogiSyntaxKind::TOGI_FN_DECLARATION
      | TogiSyntaxKind::TOGI_CLOSURE_EXPRESSION => return true,
      _ => {},
    }
  }
  false
}

/// One name bound by a scope-introducing construct — a `let`,
/// parameter, `for`, match-arm, or `if let`/`while let` pattern —
/// collected textually so a reference can be attributed to its
/// nearest enclosing binding (this crate is syntax-layer; see the
/// crate docs on its HIR exception). `effective` is the first
/// position from which the binding can be referenced: the end of
/// the `let` statement (so its own initializer still reads an
/// outer same-name binding), the name itself for parameters, and
/// the pattern end for match/`for` bindings.
struct ShadowBinding {
  name: String,
  range: TextRange,
  scope: TextRange,
  effective: TextSize,
}

fn collect_shadow_bindings(root: &TogiSyntaxNode) -> Vec<ShadowBinding> {
  let mut shadows = Vec::new();
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_LET_STATEMENT => {
        let Some(let_stmt) = TogiLetStatement::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = let_stmt.pattern() else {
          continue;
        };
        let scope = enclosing_scope_range(&node);
        let effective = node.text_range_with_trivia().end();
        for binding in pattern_bindings(&pattern) {
          shadows.push(ShadowBinding {
            name: binding.name,
            range: binding.range,
            scope,
            effective,
          });
        }
      },
      TogiSyntaxKind::TOGI_PARAMETER => {
        let Some(param) = togi_syntax::TogiParameter::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = param.pattern() else {
          continue;
        };
        let scope = enclosing_scope_range(&node);
        for binding in pattern_bindings(&pattern) {
          shadows.push(ShadowBinding {
            effective: binding.range.end(),
            name: binding.name,
            range: binding.range,
            scope,
          });
        }
      },
      TogiSyntaxKind::TOGI_PIPE_PARAMETER => {
        let Some(param) = togi_syntax::TogiPipeParameter::cast(node.clone()) else {
          continue;
        };
        let Ok(name_node) = param.name() else {
          continue;
        };
        let (name, range) = name_info(&name_node);
        shadows.push(ShadowBinding {
          effective: range.end(),
          name,
          range,
          scope: enclosing_scope_range(&node),
        });
      },
      TogiSyntaxKind::TOGI_FOR_STATEMENT => {
        let Some(stmt) = togi_syntax::TogiForStatement::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = stmt.pattern() else {
          continue;
        };
        let scope = stmt.body().ok().map_or_else(
          || enclosing_scope_range(&node),
          |body| body.syntax().text_range_with_trivia(),
        );
        let effective = pattern.syntax().text_range_with_trivia().end();
        for binding in pattern_bindings(&pattern) {
          shadows.push(ShadowBinding {
            name: binding.name,
            range: binding.range,
            scope,
            effective,
          });
        }
      },
      TogiSyntaxKind::TOGI_MATCH_ARM => {
        let Some(arm) = togi_syntax::TogiMatchArm::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = arm.pattern() else {
          continue;
        };
        let effective = pattern.syntax().text_range_with_trivia().end();
        let scope = node.text_range_with_trivia();
        push_pattern_shadows(&pattern, scope, effective, true, &mut shadows);
      },
      TogiSyntaxKind::TOGI_LET_CONDITION => {
        let Some(condition) = togi_syntax::TogiLetCondition::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = condition.pattern() else {
          continue;
        };
        let effective = node.text_range_with_trivia().end();
        let scope = let_condition_scope(&node);
        push_pattern_shadows(&pattern, scope, effective, true, &mut shadows);
      },
      _ => {},
    }
  }
  shadows
}

fn push_pattern_shadows(
  pattern: &AnyTogiPattern,
  scope: TextRange,
  effective: TextSize,
  skip_variant_refs: bool,
  shadows: &mut Vec<ShadowBinding>,
) {
  for binding in pattern_bindings(pattern) {
    // A bare PascalCase name in a match/`let`-condition pattern is
    // a variant/constant reference, not a binding (ADR-0008).
    if skip_variant_refs
      && binding.name.chars().next().is_some_and(char::is_uppercase)
      && !binding.name.contains('_')
    {
      continue;
    }
    shadows.push(ShadowBinding {
      name: binding.name,
      range: binding.range,
      scope,
      effective,
    });
  }
}

/// The range an `if let`/`while let` pattern binding is visible
/// over: the `then` branch of the `if`, or the body of the `while`.
fn let_condition_scope(node: &TogiSyntaxNode) -> TextRange {
  if let Some(parent) = node.parent() {
    match parent.kind() {
      TogiSyntaxKind::TOGI_IF_EXPRESSION => {
        if let Some(if_expression) = togi_syntax::TogiIfExpression::cast(parent)
          && let Ok(branch) = if_expression.then_branch()
        {
          return branch.syntax().text_range_with_trivia();
        }
      },
      TogiSyntaxKind::TOGI_WHILE_STATEMENT => {
        if let Some(while_statement) = togi_syntax::TogiWhileStatement::cast(parent)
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

/// The name range of the binding a reference at `pos` belongs to:
/// the nearest preceding same-name shadow binding whose scope
/// contains `pos`, or `None` when no local binding shadows the
/// name there (the reference then reads an import or a module
/// item).
fn nearest_shadow_range(shadows: &[ShadowBinding], name: &str, pos: TextSize) -> Option<TextRange> {
  shadows
    .iter()
    .filter(|shadow| {
      shadow.name == name
        && shadow.range.start() < pos
        && shadow.effective <= pos
        && shadow.scope.start() <= pos
        && pos <= shadow.scope.end()
    })
    .max_by_key(|shadow| (shadow.effective, shadow.range.start()))
    .map(|shadow| shadow.range)
}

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

pub fn check_unused_bindings(root: &TogiSyntaxNode, state: &mut State) {
  let shadows = collect_shadow_bindings(root);
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_LET_STATEMENT {
      continue;
    }
    let Some(let_stmt) = TogiLetStatement::cast(node.clone()) else {
      continue;
    };
    let Ok(pattern) = let_stmt.pattern() else {
      continue;
    };
    let let_range = node.text_range_with_trivia();
    let scope = enclosing_scope_range(&node);
    for binding in pattern_bindings(&pattern) {
      if ignored_name(&binding.name) {
        continue;
      }
      // A PascalCase `let` name is a local binding like any other
      // (the variant-reference reading applies to match arms, not
      // `let`); the naming rule separately asks for camelCase.
      let after_let = let_range.end();
      let (scope_start, scope_end) = (scope.start(), scope.end());
      // A reference counts for this binding only when it is the
      // nearest same-name binding there: a later `let`, parameter,
      // or pattern binding of the same name claims references
      // after it instead of this one.
      let used = state.references.iter().any(|(name, range)| {
        *name == binding.name
          && range.start() >= after_let
          && range.start() >= scope_start
          && range.end() <= scope_end
          && nearest_shadow_range(&shadows, &binding.name, range.start()) == Some(binding.range)
      });
      if !used {
        state.push(
          LintDiagnostic::new(
            UNUSED_BINDING_CODE,
            Severity::Warning,
            format!("unused binding `{}`", binding.name),
            binding.range,
          )
          .with_hint(format!(
            "remove it, or prefix it with `_` (`_{}`) if it is intentional",
            binding.name
          )),
        );
      }
      if binding.is_mut {
        // Every write along a path from the binding needs `mut`
        // (ADR-0006): rebinding, a field or index write, and a mutating
        // collection method.
        let in_scope = |range: &TextRange| {
          range.start() >= after_let && range.start() >= scope_start && range.end() <= scope_end
        };
        let mutated = state
          .assignments
          .iter()
          .chain(state.mutating_calls.iter())
          .any(|(name, range)| {
            *name == binding.name
              && in_scope(range)
              && nearest_shadow_range(&shadows, &binding.name, range.start()) == Some(binding.range)
          });
        if !mutated {
          state.push(
            LintDiagnostic::new(
              UNNECESSARY_MUT_CODE,
              Severity::Warning,
              format!(
                "binding `{}` is declared `mut` but never reassigned or mutated",
                binding.name
              ),
              binding.range,
            )
            .with_hint(
              "remove `mut`: it is only needed when the binding is reassigned or \
               mutated in place (e.g. `p.x = 1`, `arr.push(...)`)",
            ),
          );
        }
      }
    }
  }
}

pub fn check_unused_imports(root: &TogiSyntaxNode, state: &mut State) {
  let shadows = collect_shadow_bindings(root);
  let imports = state.imports.clone();
  for import in &imports {
    if ignored_name(&import.local_name) {
      continue;
    }
    // A reference shadowed by a parameter or local
    // binding of the same name reads that binding, not the
    // import, so it does not count as an import use.
    let used = state.references.iter().any(|(name, range)| {
      *name == import.local_name
        && nearest_shadow_range(&shadows, &import.local_name, range.start()).is_none()
    });
    if !used {
      state.push(
        LintDiagnostic::new(
          UNUSED_IMPORT_CODE,
          Severity::Warning,
          format!("unused import `{}`", import.local_name),
          import.range,
        )
        .with_hint("remove the import"),
      );
    }
  }
}
