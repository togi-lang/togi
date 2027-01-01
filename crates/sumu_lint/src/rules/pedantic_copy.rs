//! The `sumu/pedantic-copy` rule (ADR-0006/0024): a warning at each
//! place the compiler actually copies along a written path —
//! entering a `mut` binding that is later written through
//! (`let mut ys = xs` followed by `ys.push(..)`), or leaving a
//! `mut` source that is later written through (`let ys = xs`
//! followed by `xs.push(..)`). Copies the plan leaves out —
//! `let` to `let`, immutable parameters, a `mut` binding nothing
//! writes through, a source no later write can reach — do not
//! warn. Qualified references through a namespace import
//! (`vals.Point`) resolve to the actual declaration in the target
//! file: only that declaration's shape counts, never a same-name
//! declaration in this file. No warning for primitives or
//! reference types (`JsArray` goes through the same code path
//! with no clone). A one-field newtype struct
//! (`struct UserId(Int)`) is not a copyable record shape: its
//! runtime value is its payload, not an object, so a binding of a
//! newtype type is no more copyable than a binding of the payload
//! type.
//!
//! Like the other rules here this is syntax-layer analysis (see the
//! crate docs): a binding counts as copyable when its own
//! declaration proves it — an `Array`/`Map`/`Set`/record type
//! annotation (through a local alias or non-newtype struct name,
//! declared in this file or imported into this file from the file
//! declaring that exact struct — an imported plain struct is
//! cloned by codegen just the same, but a same-name struct in an
//! unrelated package file proves nothing),
//! an array or record literal, a `Map::new()`/`Set::new()`
//! construction, or a copy of an already-copyable binding. Later
//! use reuses the reference collection the unused-binding rules
//! already gather, scoped to the source declaration and stopped
//! at a shadowing redeclaration of the same name — including a
//! name bound by a destructuring pattern (`let [xs] = ys` shadows
//! an earlier `xs`), a match-arm pattern (`Some(xs) => xs` reads
//! the arm's binding), or an `if let`/`while let` pattern. A copy
//! inside a loop body whose source is referenced anywhere in
//! that body (before the copy included) or in the loop's
//! condition/iterable is still used: on the next iteration the
//! source is live again when the copy re-executes.

use std::collections::{BTreeMap, BTreeSet};

use togi_syntax::{
  AstNode as _,
  TextRange,
  TogiExportAllDeclaration,
  TogiExportNamedDeclaration,
  TogiIdentifierPattern,
  TogiImportDeclaration,
  TogiLetCondition,
  TogiLetStatement,
  TogiMatchArm,
  TogiModuleSourceClause,
  TogiParameter,
  TogiPathExpression,
  TogiPipeParameter,
  TogiStructDeclaration,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiTypeAliasDeclaration,
  TogiTypeAnnotation,
};

use super::{
  helpers::{compact_text, name_info, unwrap_parenthesized},
  unused::enclosing_scope_range,
};
use crate::{LintDiagnostic, PEDANTIC_COPY_CODE, Severity, allow::State, decode_string_token};

/// One whole-pattern binding whose copyability the rule could
/// decide from its declaration.
struct Decl {
  name: String,
  name_range: TextRange,
  scope: TextRange,
  copyable: bool,
  mutable: bool,
}

/// Type knowledge for the file types are being judged in:
/// plain-struct names and aliases visible there, plus the
/// namespace-alias → target-file map for qualified references.
/// `file_path` scopes alias-cycle detection (empty for the linted
/// root file, whose path need not be known here).
struct TypeContext<'a> {
  db: &'a togi_db::Database,
  package: togi_db::Package,
  structs: BTreeSet<String>,
  aliases: BTreeMap<String, TogiSyntaxNode>,
  namespaces: BTreeMap<String, togi_db::SourceFile>,
  file_path: String,
}

impl<'a> TypeContext<'a> {
  /// The knowledge for the file `root` was parsed from: its local
  /// plain structs plus the plain structs it imports, its aliases,
  /// and its namespace aliases.
  fn for_syntax(
    db: &'a togi_db::Database,
    package: togi_db::Package,
    root: &TogiSyntaxNode,
    file_path: String,
  ) -> Self {
    let (mut structs, aliases) = collect_type_names(root);
    extend_with_imported_plain_structs(db, package, root, &mut structs);
    let namespaces = collect_namespace_imports(db, package, root);
    Self {
      db,
      package,
      structs,
      aliases,
      namespaces,
      file_path,
    }
  }

  fn for_file(
    db: &'a togi_db::Database,
    package: togi_db::Package,
    file: togi_db::SourceFile,
  ) -> Self {
    let root = togi_db::parse(db, file).syntax();
    Self::for_syntax(db, package, &root, file.path(db).to_owned())
  }
}

#[allow(
  clippy::too_many_lines,
  reason = "one pass over let statements with the plan-copy gate inline"
)]
pub fn check_pedantic_copies(
  db: &togi_db::Database,
  package: togi_db::Package,
  root: &TogiSyntaxNode,
  state: &mut State,
) {
  // Copyable-struct knowledge is scoped to this file (see
  // `extend_with_imported_plain_structs`).
  let ctx = TypeContext::for_syntax(db, package, root, String::new());
  let mut decls = collect_decls(root, &ctx);
  decls.sort_by_key(|decl| decl.name_range.start());
  // A copy of an already-copyable binding is itself copyable; the
  // declarations are now in source order, so one pass propagates
  // that through chains (`let ys = xs` after an array literal).
  let mut resolved: Vec<Decl> = Vec::with_capacity(decls.len());
  for raw in decls {
    let copyable = raw
      .init_name
      .as_ref()
      .is_some_and(|(name, range)| nearest_copyable(&resolved, name, range.start(), None));
    resolved.push(Decl {
      name: raw.name,
      name_range: raw.name_range,
      scope: raw.scope,
      copyable: raw.copyable || copyable,
      mutable: raw.mutable,
    });
  }
  let decls = resolved;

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
    if pattern.syntax().kind() != TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN {
      continue;
    }
    let Some(target) = TogiIdentifierPattern::cast(pattern.syntax().clone())
      .and_then(|id| id.name().ok())
      .map(|name| name_info(&name))
    else {
      continue;
    };
    if target.0 == "_" || target.0.starts_with('_') {
      continue;
    }
    let Ok(initializer) = let_stmt.initializer() else {
      continue;
    };
    let Some((source, source_range)) = bare_name_read(&unwrap_parenthesized(initializer.syntax()))
    else {
      continue;
    };
    if source == target.0 {
      continue;
    }
    let Some(source_decl) = nearest_decl(&decls, &source, source_range.start(), Some(target.1))
    else {
      continue;
    };
    if !source_decl.copyable {
      continue;
    }
    let copy_end = node.text_range_with_trivia().end();
    // The plan copies here only when a written path is involved:
    // entering a `mut` target that is later written through, or
    // leaving a `mut` source that is later written through. A
    // later loop iteration counts as later (its writes textually
    // follow or precede within the same loop body).
    let target_mutable = pattern_is_mut(pattern.syntax());
    let entering = target_mutable
      && written_after(
        &state.assignments,
        &state.mutating_calls,
        &decls,
        &target.0,
        None,
        copy_end,
      );
    let leaving = source_decl.mutable
      && written_after(
        &state.assignments,
        &state.mutating_calls,
        &decls,
        &source,
        Some(source_decl),
        copy_end,
      );
    if !entering && !leaving {
      continue;
    }
    let (what, why) = if entering {
      (
        format!("copying `{source}` into `{}`", target.0),
        format!(
          "`{}` is written through after this copy, so the compiler copies the written \
           paths of `{source}` into it here; restructure to avoid the copy (build \
           `{source}` fresh for `{}` or copy after its last write)",
          target.0, target.0
        ),
      )
    } else {
      (
        format!("copying `{source}` into `{}`", target.0),
        format!(
          "`{source}` is written through after this copy, so the compiler copies the \
           written paths of `{source}` here; restructure to avoid the copy \
           (copy after the last write to `{source}`)"
        ),
      )
    };
    state.push(
      LintDiagnostic::new(PEDANTIC_COPY_CODE, Severity::Warning, what, source_range).with_hint(why),
    );
  }
}

/// Whether `name` is written through (assigned along a path, or a
/// mutating collection method on it) at or after `copy_end`,
/// counting only writes belonging to `decl` when one is given (or
/// any same-name declaration otherwise, for the copy's target,
/// whose own declaration starts at the copy).
fn written_after(
  assignments: &[(String, TextRange)],
  mutating_calls: &[(String, TextRange)],
  decls: &[Decl],
  name: &str,
  decl: Option<&Decl>,
  copy_end: togi_syntax::TextSize,
) -> bool {
  let belongs = |range: &TextRange| {
    decl.is_none_or(|decl| {
      nearest_decl(decls, name, range.start(), None)
        .is_some_and(|nearest| nearest.name_range == decl.name_range)
    })
  };
  assignments
    .iter()
    .chain(mutating_calls)
    .any(|(written, range)| written == name && range.start() >= copy_end && belongs(range))
}

/// A declaration before its copyability is resolved: the annotation
/// and literal evidence directly, plus a bare-name initializer whose
/// copyability a later pass propagates.
struct RawDecl {
  name: String,
  name_range: TextRange,
  scope: TextRange,
  copyable: bool,
  mutable: bool,
  init_name: Option<(String, TextRange)>,
}

fn collect_decls(root: &TogiSyntaxNode, ctx: &TypeContext<'_>) -> Vec<RawDecl> {
  let mut decls = Vec::new();
  for node in root.descendants() {
    if push_scoped_pattern_bindings(&node, &mut decls) {
      continue;
    }
    match node.kind() {
      TogiSyntaxKind::TOGI_LET_STATEMENT => {
        let Some(let_stmt) = TogiLetStatement::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = let_stmt.pattern() else {
          continue;
        };
        let scope = enclosing_scope_range(&node);
        let Some((name, range)) = simple_pattern_name(&pattern.syntax().clone()) else {
          // A destructuring pattern binds each nested name; those
          // redeclarations shadow an earlier same-name binding (and
          // are not themselves provably copyable).
          push_pattern_bindings(&mut decls, pattern.syntax(), scope);
          continue;
        };
        let mut copyable = annotation_is_copyable(let_stmt.type_annotation(), ctx);
        let mut init_name = None;
        if !copyable && let Ok(initializer) = let_stmt.initializer() {
          let init = unwrap_parenthesized(initializer.syntax());
          copyable = initializer_is_copyable(&init);
          if !copyable {
            init_name = bare_name_read(&init);
          }
        }
        decls.push(RawDecl {
          name,
          name_range: range,
          scope,
          copyable,
          mutable: pattern_is_mut(pattern.syntax()),
          init_name,
        });
      },
      TogiSyntaxKind::TOGI_PARAMETER => {
        let Some(param) = TogiParameter::cast(node.clone()) else {
          continue;
        };
        let Ok(pattern) = param.pattern() else {
          continue;
        };
        let scope = enclosing_scope_range(&node);
        let Some((name, range)) = simple_pattern_name(&pattern.syntax().clone()) else {
          push_pattern_bindings(&mut decls, pattern.syntax(), scope);
          continue;
        };
        let copyable = annotation_is_copyable(param.type_annotation(), ctx);
        decls.push(RawDecl {
          name,
          name_range: range,
          scope,
          copyable,
          mutable: pattern_is_mut(pattern.syntax()),
          init_name: None,
        });
      },
      TogiSyntaxKind::TOGI_FOR_STATEMENT => {
        let Some(for_stmt) = togi_syntax::TogiForStatement::cast(node) else {
          continue;
        };
        let Ok(pattern) = for_stmt.pattern() else {
          continue;
        };
        let Ok(body) = for_stmt.body() else {
          continue;
        };
        // A `for` binding is in scope only in the loop body, which
        // is the range a later reference must fall in to count (or
        // be shadowed) as belonging to it.
        let scope = body.syntax().text_range_with_trivia();
        push_pattern_bindings(&mut decls, pattern.syntax(), scope);
      },
      TogiSyntaxKind::TOGI_PIPE_PARAMETER => {
        let Some(param) = TogiPipeParameter::cast(node.clone()) else {
          continue;
        };
        let Ok(name_node) = param.name() else {
          continue;
        };
        let (name, range) = name_info(&name_node);
        let copyable = annotation_is_copyable(param.type_annotation(), ctx);
        decls.push(RawDecl {
          name,
          name_range: range,
          scope: enclosing_scope_range(&node),
          copyable,
          mutable: param.mut_token().is_some(),
          init_name: None,
        });
      },
      _ => {},
    }
  }
  decls
}

/// Record the pattern bindings of a match arm (in scope over the
/// whole arm, so `Some(xs) => xs` reads the arm's `xs`) or of an
/// `if let`/`while let` condition (in scope over the then-branch/
/// body only). Returns whether `node` was such a construct.
fn push_scoped_pattern_bindings(node: &TogiSyntaxNode, decls: &mut Vec<RawDecl>) -> bool {
  match node.kind() {
    TogiSyntaxKind::TOGI_MATCH_ARM => {
      let Some(arm) = TogiMatchArm::cast(node.clone()) else {
        return false;
      };
      let Ok(pattern) = arm.pattern() else {
        return false;
      };
      push_pattern_bindings(decls, pattern.syntax(), node.text_range_with_trivia());
      true
    },
    TogiSyntaxKind::TOGI_LET_CONDITION => {
      let Some(condition) = TogiLetCondition::cast(node.clone()) else {
        return false;
      };
      let Ok(pattern) = condition.pattern() else {
        return false;
      };
      push_pattern_bindings(decls, pattern.syntax(), let_condition_scope(node));
      true
    },
    _ => false,
  }
}

/// The range an `if let`/`while let` pattern binding is visible
/// over: the `then` branch of the `if`, or the body of the
/// `while`.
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

/// Local struct names (plain-object records) and type aliases by
/// name. One-field newtype structs are excluded, matching codegen:
/// their runtime value is the payload, so binding one emits no
/// copy (`stmt.rs`'s plain-object nominals require the field list
/// to not be a single unnamed field).
fn collect_type_names(
  root: &TogiSyntaxNode,
) -> (BTreeSet<String>, BTreeMap<String, TogiSyntaxNode>) {
  let mut structs = BTreeSet::new();
  let mut aliases = BTreeMap::new();
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_STRUCT_DECLARATION => {
        if let Some(decl) = TogiStructDeclaration::cast(node)
          && !is_one_field_newtype(&decl)
          && let Ok(name) = decl.name()
        {
          structs.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION => {
        if let Some(decl) = TogiTypeAliasDeclaration::cast(node)
          && let Ok(name) = decl.name()
          && let Ok(ty) = decl.ty()
        {
          aliases.insert(name_info(&name).0, ty.syntax().clone());
        }
      },
      _ => {},
    }
  }
  (structs, aliases)
}

/// Names this file declares as one-field newtypes. A local newtype
/// declaration shadows any imported plain struct of the same local
/// name, so such names never count as copyable here.
fn local_newtype_names(root: &TogiSyntaxNode) -> BTreeSet<String> {
  let mut names = BTreeSet::new();
  for node in root.descendants() {
    if node.kind() == TogiSyntaxKind::TOGI_STRUCT_DECLARATION
      && let Some(decl) = TogiStructDeclaration::cast(node)
      && is_one_field_newtype(&decl)
      && let Ok(name) = decl.name()
    {
      names.insert(name_info(&name).0);
    }
  }
  names
}

/// Add this file's imported plain structs to its local plain
/// `structs`: a name counts only when this file declares it plain
/// or imports that exact plain declaration, same-name structs in
/// other files must not leak in, and a local newtype declaration
/// wins over an imported plain name of the same local name.
fn extend_with_imported_plain_structs(
  db: &togi_db::Database,
  package: togi_db::Package,
  root: &TogiSyntaxNode,
  structs: &mut BTreeSet<String>,
) {
  let local_newtypes = local_newtype_names(root);
  structs.extend(
    imported_plain_struct_names(db, package, root)
      .into_iter()
      .filter(|name| !local_newtypes.contains(name)),
  );
}

/// Local names under which this file imports a plain-object struct:
/// the imported name must be declared (directly, or through a
/// re-export) as a plain struct in the exact package file the
/// import specifier names. Imports from other packages, namespace
/// and default imports (which bind no bare struct name), and
/// same-name declarations in files this file does not import from
/// contribute nothing.
fn imported_plain_struct_names(
  db: &togi_db::Database,
  package: togi_db::Package,
  root: &TogiSyntaxNode,
) -> BTreeSet<String> {
  let mut names = BTreeSet::new();
  let from_path = current_file_path(db, package, root);
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_IMPORT_DECLARATION {
      continue;
    }
    let Some(import) = TogiImportDeclaration::cast(node) else {
      continue;
    };
    let Some(specifier) = module_specifier(import.source_clause()) else {
      continue;
    };
    let Some(target) = target_package_file(db, package, from_path.as_deref(), &specifier) else {
      continue;
    };
    if let Some(togi_syntax::AnyTogiImportSpecifiers::TogiNamedImports(named)) = import.specifiers()
    {
      for spec in &named.specifiers() {
        let Ok(spec) = spec else {
          continue;
        };
        let Ok(imported_node) = spec.name() else {
          continue;
        };
        let imported = name_info(&imported_node).0;
        let local = spec
          .alias()
          .map_or_else(|| imported.clone(), |alias| name_info(&alias).0);
        if plain_struct_declared_in(db, package, target, &imported, &mut BTreeSet::new()) {
          names.insert(local);
        }
      }
    }
  }
  names
}

/// Local namespace aliases of this file mapped to the package file
/// each names: `import * as vals from './vals.tg'` (also in the
/// `import def, * as vals from …` combined form), and a named import
/// of a namespace another file re-exports (`import { shapes } from
/// './barrel.tg'` where the barrel has `export * as shapes from
/// './shape.tg'`), under its local alias when renamed.
fn collect_namespace_imports(
  db: &togi_db::Database,
  package: togi_db::Package,
  root: &TogiSyntaxNode,
) -> BTreeMap<String, togi_db::SourceFile> {
  let mut namespaces = BTreeMap::new();
  let from_path = current_file_path(db, package, root);
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_IMPORT_DECLARATION {
      continue;
    }
    let Some(import) = TogiImportDeclaration::cast(node) else {
      continue;
    };
    let Some(specifier) = module_specifier(import.source_clause()) else {
      continue;
    };
    let Some(target) = target_package_file(db, package, from_path.as_deref(), &specifier) else {
      continue;
    };
    match import.specifiers() {
      Some(togi_syntax::AnyTogiImportSpecifiers::TogiNamespaceSpecifier(namespace)) => {
        if let Ok(name_node) = namespace.name() {
          namespaces.insert(name_info(&name_node).0, target);
        }
      },
      Some(togi_syntax::AnyTogiImportSpecifiers::TogiNamedImports(named)) => {
        for spec in &named.specifiers() {
          let Ok(spec) = spec else {
            continue;
          };
          let Ok(imported_node) = spec.name() else {
            continue;
          };
          let imported = name_info(&imported_node).0;
          let local = spec
            .alias()
            .map_or_else(|| imported.clone(), |alias| name_info(&alias).0);
          if let Some(ns_target) =
            exported_namespace_target(db, package, target, &imported, &mut BTreeSet::new())
          {
            namespaces.insert(local, ns_target);
          }
        }
      },
      None => {},
    }
  }
  namespaces
}

/// The package file `file` exports under `exported` as a namespace
/// (an `export * as exported from '…'` declaration), following
/// named re-exports of such a namespace back to the declaring file.
fn exported_namespace_target(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  exported: &str,
  visited: &mut BTreeSet<(String, String)>,
) -> Option<togi_db::SourceFile> {
  let path = file.path(db).to_owned();
  if !visited.insert((path.clone(), exported.to_owned())) {
    return None;
  }
  let root = togi_db::parse(db, file).syntax();
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION => {
        let Some(decl) = TogiExportAllDeclaration::cast(node) else {
          continue;
        };
        let Some(name_node) = decl.name() else {
          continue;
        };
        if name_info(&name_node).0 != exported {
          continue;
        }
        let Some(specifier) = module_specifier(decl.source_clause()) else {
          continue;
        };
        if let Some(target) = target_package_file(db, package, Some(&path), &specifier) {
          return Some(target);
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION => {
        let Some(decl) = TogiExportNamedDeclaration::cast(node) else {
          continue;
        };
        let Some(specifier) = module_specifier(decl.source_clause()) else {
          continue;
        };
        for spec in &decl.specifiers() {
          let Ok(spec) = spec else {
            continue;
          };
          let Ok(name_node) = spec.name() else {
            continue;
          };
          let exported_here = spec
            .alias()
            .map_or_else(|| name_info(&name_node).0, |alias| name_info(&alias).0);
          if exported_here != exported {
            continue;
          }
          let imported = name_info(&name_node).0;
          if let Some(target) = target_package_file(db, package, Some(&path), &specifier)
            && let Some(found) = exported_namespace_target(db, package, target, &imported, visited)
          {
            return Some(found);
          }
        }
      },
      _ => {},
    }
  }
  None
}

/// Whether the member named by `rest` (the segments after a
/// namespace alias) of `file` is a copyable type there: a plain
/// struct declared (or re-exported) in `file`, or a type alias in
/// `file` of a copyable type judged in `file`'s own context.
/// Deeper paths go through namespaces `file` itself re-exports.
fn qualified_member_is_copyable(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  rest: &[String],
  visited: &mut BTreeSet<String>,
) -> bool {
  if rest.len() == 1 {
    if plain_struct_declared_in(db, package, file, &rest[0], &mut BTreeSet::new()) {
      return true;
    }
    let ctx = TypeContext::for_file(db, package, file);
    let Some(alias_ty) = ctx.aliases.get(&rest[0]).cloned() else {
      return false;
    };
    let key = format!("{}:{}", ctx.file_path, rest[0]);
    if !visited.insert(key) {
      return false;
    }
    type_is_copyable(&alias_ty, &ctx, visited)
  } else if let Some(next) =
    exported_namespace_target(db, package, file, &rest[0], &mut BTreeSet::new())
  {
    qualified_member_is_copyable(db, package, next, &rest[1 ..], visited)
  } else {
    false
  }
}

/// Whether `file` declares `name` as a plain-object struct,
/// following named re-exports (`export { … } from '…'`) and star
/// re-exports in `file` back to the declaring file.
fn plain_struct_declared_in(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  name: &str,
  visited: &mut BTreeSet<(String, String)>,
) -> bool {
  let path = file.path(db).to_owned();
  if !visited.insert((path.clone(), name.to_owned())) {
    return false;
  }
  let root = togi_db::parse(db, file).syntax();
  let (structs, _) = collect_type_names(&root);
  if structs.contains(name) {
    return true;
  }
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION => {
        let Some(decl) = TogiExportNamedDeclaration::cast(node) else {
          continue;
        };
        let Some(specifier) = module_specifier(decl.source_clause()) else {
          continue;
        };
        for spec in &decl.specifiers() {
          let Ok(spec) = spec else {
            continue;
          };
          let Ok(name_node) = spec.name() else {
            continue;
          };
          let exported = spec
            .alias()
            .map_or_else(|| name_info(&name_node).0, |alias| name_info(&alias).0);
          if exported != name {
            continue;
          }
          let imported = name_info(&name_node).0;
          if let Some(target) = target_package_file(db, package, Some(&path), &specifier)
            && plain_struct_declared_in(db, package, target, &imported, visited)
          {
            return true;
          }
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION => {
        let Some(decl) = TogiExportAllDeclaration::cast(node) else {
          continue;
        };
        if decl.name().is_some() {
          continue;
        }
        let Some(specifier) = module_specifier(decl.source_clause()) else {
          continue;
        };
        if let Some(target) = target_package_file(db, package, Some(&path), &specifier)
          && plain_struct_declared_in(db, package, target, name, visited)
        {
          return true;
        }
      },
      _ => {},
    }
  }
  false
}

/// The package-relative path of the package file `root` was parsed
/// from, matched first by tree identity, then by whole-file text.
fn current_file_path(
  db: &togi_db::Database,
  package: togi_db::Package,
  root: &TogiSyntaxNode,
) -> Option<String> {
  let files = package.files(db);
  for file in files.iter().copied() {
    if togi_db::parse(db, file).syntax() == *root {
      return Some(file.path(db).to_owned());
    }
  }
  let text = root.to_string();
  files
    .iter()
    .find(|file| file.text(db) == text.as_str())
    .map(|file| file.path(db).to_owned())
}

/// The decoded module specifier of a `from '…'` clause, if any.
fn module_specifier(clause: Option<TogiModuleSourceClause>) -> Option<String> {
  let token = clause?.source().ok()?.value_token().ok()?;
  Some(decode_string_token(token.text_trimmed()))
}

/// The package file a relative togi `specifier` written in the file
/// at `from_path` names. Without a known `from_path` (the current
/// file could not be identified in the package), fall back to the
/// specifier's trailing path segments.
fn target_package_file(
  db: &togi_db::Database,
  package: togi_db::Package,
  from_path: Option<&str>,
  specifier: &str,
) -> Option<togi_db::SourceFile> {
  if let Some(from_path) = from_path {
    let target_path = resolve_togi_specifier(from_path, specifier)?;
    return togi_db::package_file(db, package, target_path);
  }
  if !is_togi_specifier(specifier) {
    return None;
  }
  let suffix: Vec<&str> = specifier
    .split('/')
    .filter(|segment| !matches!(*segment, "" | "." | ".."))
    .collect();
  if suffix.is_empty() {
    return None;
  }
  package
    .files(db)
    .iter()
    .find(|file| {
      let segments: Vec<&str> = file.path(db).split('/').collect();
      segments.len() >= suffix.len() && segments[segments.len() - suffix.len() ..] == suffix[..]
    })
    .copied()
}

/// Whether `specifier` is a relative `.tg`/`.tgx` path.
fn is_togi_specifier(specifier: &str) -> bool {
  (specifier.starts_with("./") || specifier.starts_with("../"))
    && std::path::Path::new(specifier)
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case("tg") || ext.eq_ignore_ascii_case("tgx"))
}

/// The package-relative path a relative togi `specifier` written in
/// `from_path` names (`.`/`..` folded lexically), mirroring the
/// compiler's module resolution.
fn resolve_togi_specifier(from_path: &str, specifier: &str) -> Option<String> {
  if !is_togi_specifier(specifier) {
    return None;
  }
  let mut segments: Vec<&str> = from_path
    .rsplit_once('/')
    .map_or_else(Vec::new, |(dir, _)| dir.split('/').collect());
  for segment in specifier.split('/') {
    match segment {
      "" | "." => {},
      ".." =>
        if matches!(segments.last().copied(), Some("..") | None) {
          segments.push("..");
        } else {
          segments.pop();
        },
      segment => segments.push(segment),
    }
  }
  Some(segments.join("/"))
}

/// Whether an identifier pattern node was written `mut`.
fn pattern_is_mut(pattern: &TogiSyntaxNode) -> bool {
  TogiIdentifierPattern::cast(pattern.clone()).is_some_and(|id| id.mut_token().is_some())
}

fn simple_pattern_name(pattern: &TogiSyntaxNode) -> Option<(String, TextRange)> {
  if pattern.kind() != TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN {
    return None;
  }
  let id = TogiIdentifierPattern::cast(pattern.clone())?;
  let name = id.name().ok()?;
  Some(name_info(&name))
}

/// Whether a struct declaration is a one-field newtype: exactly
/// one field and it is unnamed (`struct UserId(Int)`), as opposed
/// to a named record field (`struct Point { x: Int }`).
fn is_one_field_newtype(decl: &TogiStructDeclaration) -> bool {
  let Some(fields) = decl.fields() else {
    return false;
  };
  let list = fields.fields();
  let mut iter = (&list).into_iter();
  matches!(
    (iter.next(), iter.next()),
    (Some(Ok(field)), None) if field.name().is_none()
  )
}

/// Every name bound by a (possibly destructuring) pattern: the
/// identifier patterns nested anywhere inside it. `_`-prefixed
/// names bind nothing referable, and a bare `PascalCase` name is a
/// variant/constant reference rather than a binding (both as in
/// the unused-binding rule's own pattern walk).
fn pattern_binding_names(pattern: &TogiSyntaxNode) -> Vec<(String, TextRange, bool)> {
  let mut bindings = Vec::new();
  for node in pattern.descendants() {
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
    if name == "_" || name.starts_with('_') {
      continue;
    }
    if name.chars().next().is_some_and(char::is_uppercase) && !name.contains('_') {
      continue;
    }
    bindings.push((name, range, id.mut_token().is_some()));
  }
  bindings
}

/// Record every name a destructuring pattern binds as a
/// declaration in `scope` with no copyability evidence of its
/// own: it shadows an earlier same-name binding, and a copy of
/// the element it binds is not provably a collection copy.
fn push_pattern_bindings(decls: &mut Vec<RawDecl>, pattern: &TogiSyntaxNode, scope: TextRange) {
  for (name, range, mutable) in pattern_binding_names(pattern) {
    decls.push(RawDecl {
      name,
      name_range: range,
      scope,
      copyable: false,
      mutable,
      init_name: None,
    });
  }
}

/// Whether an optional type annotation proves a copyable type.
fn annotation_is_copyable(annotation: Option<TogiTypeAnnotation>, ctx: &TypeContext<'_>) -> bool {
  annotation.is_some_and(|annotation| {
    annotation
      .ty()
      .is_ok_and(|ty| type_is_copyable(ty.syntax(), ctx, &mut BTreeSet::new()))
  })
}

/// The name read by a bare `name` expression (one path segment),
/// with its range.
fn bare_name_read(expr: &TogiSyntaxNode) -> Option<(String, TextRange)> {
  if expr.kind() != TogiSyntaxKind::TOGI_PATH_EXPRESSION {
    return None;
  }
  let path = TogiPathExpression::cast(expr.clone())?;
  let segments = path.segments();
  let mut segments = (&segments).into_iter();
  let first = segments.next()?.ok()?;
  if segments.next().is_some() {
    return None;
  }
  let name_node = first.as_togi_name()?;
  Some(name_info(name_node))
}

/// Fresh literals and constructors whose value is already a
/// copyable collection/record shape: an array or record literal,
/// or a `Map::new()` / `Set::new()` / `new Map()` / `new Set()`.
fn initializer_is_copyable(init: &TogiSyntaxNode) -> bool {
  match init.kind() {
    TogiSyntaxKind::TOGI_ARRAY_EXPRESSION | TogiSyntaxKind::TOGI_RECORD_EXPRESSION => true,
    TogiSyntaxKind::TOGI_CALL_EXPRESSION => {
      let text = compact_text(init);
      text.starts_with("Map::new")
        || text.starts_with("Set::new")
        || text.starts_with("newMap(")
        || text.starts_with("newSet(")
    },
    _ => false,
  }
}

/// Whether a type is one whose values codegen clones on binding:
/// `Array`/`Map`/`Set`, a record type, a plain struct name visible
/// in this file, or an alias of one of those. A qualified
/// reference (`vals.Point`) is judged by the declaration it names
/// in the namespace target file alone — never by a same-name
/// declaration in this file. Reference types (`JsArray` and
/// friends) and primitives are not.
fn type_is_copyable(
  ty: &TogiSyntaxNode,
  ctx: &TypeContext<'_>,
  visited: &mut BTreeSet<String>,
) -> bool {
  match ty.kind() {
    TogiSyntaxKind::TOGI_RECORD_TYPE => true,
    TogiSyntaxKind::TOGI_PARENTHESIZED_TYPE => {
      let Some(paren) = togi_syntax::TogiParenthesizedType::cast(ty.clone()) else {
        return false;
      };
      paren
        .ty()
        .is_ok_and(|inner| type_is_copyable(inner.syntax(), ctx, visited))
    },
    TogiSyntaxKind::TOGI_REFERENCE_TYPE | TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE => {
      let mut segments = Vec::new();
      if ty.kind() == TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE {
        let Some(receiver) = togi_syntax::TogiMethodReceiverType::cast(ty.clone()) else {
          return false;
        };
        for name in &receiver.names() {
          let Ok(name) = name else {
            return false;
          };
          segments.push(name_info(&name).0);
        }
      } else {
        let Some(reference) = togi_syntax::TogiReferenceType::cast(ty.clone()) else {
          return false;
        };
        for name in &reference.names() {
          let Ok(name) = name else {
            return false;
          };
          segments.push(name_info(&name).0);
        }
      }
      if segments.len() == 1 {
        let head = &segments[0];
        if matches!(head.as_str(), "Array" | "Map" | "Set") || ctx.structs.contains(head) {
          return true;
        }
        let key = format!("{}:{head}", ctx.file_path);
        if visited.insert(key)
          && let Some(target) = ctx.aliases.get(head)
        {
          return type_is_copyable(target, ctx, visited);
        }
        false
      } else if let Some(target) = ctx.namespaces.get(&segments[0]) {
        let target = *target;
        qualified_member_is_copyable(ctx.db, ctx.package, target, &segments[1 ..], visited)
      } else {
        false
      }
    },
    _ => false,
  }
}

fn nearest_decl<'a>(
  decls: &'a [Decl],
  name: &str,
  pos: togi_syntax::TextSize,
  exclude: Option<TextRange>,
) -> Option<&'a Decl> {
  decls
    .iter()
    .filter(|decl| {
      decl.name == name
        && decl.name_range.start() < pos
        && decl.scope.start() <= pos
        && pos <= decl.scope.end()
        && Some(decl.name_range) != exclude
    })
    .max_by_key(|decl| decl.name_range.start())
}

fn nearest_copyable(
  decls: &[Decl],
  name: &str,
  pos: togi_syntax::TextSize,
  exclude: Option<TextRange>,
) -> bool {
  nearest_decl(decls, name, pos, exclude).is_some_and(|decl| decl.copyable)
}
