use std::collections::{BTreeMap, BTreeSet};

use togi_db::{Db, Package, SourceFile};
use togi_hir::{
  self,
  Expr,
  Item,
  Pattern,
  PatternId,
  ResolvedExpr,
  ResolvedPattern,
  Statement as HirStatement,
};

use crate::patterns::pattern_binds;

/// One codegen scope: source name → JavaScript name, plus every JavaScript
/// name declared in this scope (renaming must not collide within a scope).
/// `js_block` marks the scope that owns a JavaScript block (a function
/// body, a branch or loop body wrapped in braces, the module): renaming
/// stops at it. Logical togi blocks flattened into an enclosing sink
/// push a non-`js_block` scope instead — their declarations land in the
/// enclosing JavaScript block, so a later binding there must not reuse
/// their names (see `bind_here`).
#[derive(Debug, Clone, Default)]
pub struct Scope {
  pub map: BTreeMap<String, String>,
  pub js_names: BTreeSet<String>,
  pub js_block: bool,
}

impl Scope {
  /// Binds `name` in this scope and returns its JavaScript name: the name
  /// itself, unless it is reserved in a JavaScript module (`name_`) or
  /// this scope already declared it (same-scope shadowing), in which
  /// case the first free suffixed name that no user binding uses (see
  /// `togi_hir::js_binding_candidate`).
  pub fn bind(&mut self, name: &str, all_user_names: &BTreeSet<String>) -> String {
    let js = togi_hir::js_binding_candidate(name, &self.js_names, all_user_names, false);
    self.js_names.insert(js.clone());
    self.map.insert(name.to_owned(), js.clone());
    js
  }
}

/// The module scope seeded with `fn` names (function declarations occupy
/// their names JavaScript-side; a later top-level `let` of the same name
/// renames instead of colliding).
pub fn seed_module_scope(
  tree: &togi_hir::ModuleItemTree,
  all_user_names: &BTreeSet<String>,
) -> Scope {
  let mut scope = Scope {
    js_block: true,
    ..Scope::default()
  };
  for item in &tree.items {
    match item {
      Item::Function(item) => {
        scope.bind(&item.js_name(), all_user_names);
      },
      Item::Import(item) =>
        for binding in &item.bindings {
          scope.bind(&binding.local, all_user_names);
        },
      _ => {},
    }
  }
  scope
}

/// Names used as values in this module: every plain `Expr::Name` in
/// every body, plus the local names a local `export { … }` re-exports
/// (those name a binding without an expression mentioning it). The
/// object of a member resolution classified as a constructor
/// (`shapes.Item`) is not a value use: the namespace import is erased
/// when it is used only for construction.
pub fn collect_used_names(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
) -> BTreeSet<String> {
  let mut names = BTreeSet::new();
  for item in &tree.items {
    if let Item::ExportNamed(item) = item
      && item.source.is_none()
    {
      for specifier in &item.specifiers {
        names.insert(specifier.name.clone());
      }
    }
    let with = togi_hir::function_body_with_source_map(db, file, item.id());
    let resolved = togi_hir::resolve_body(db, package, file, item.id());
    let ctor_exprs: BTreeSet<u32> = resolved
      .exprs
      .iter()
      .filter(|(_, resolved)| matches!(resolved, ResolvedExpr::Constructor(_)))
      .map(|(id, _)| id.0)
      .collect();
    let mut skip: BTreeSet<u32> = BTreeSet::new();
    for (index, expr) in with.body.exprs.iter().enumerate() {
      let id = u32::try_from(index).unwrap_or(u32::MAX);
      if ctor_exprs.contains(&id)
        && let Expr::Member { object, .. } = expr
      {
        skip.insert(object.0);
      }
    }
    for (index, expr) in with.body.exprs.iter().enumerate() {
      let id = u32::try_from(index).unwrap_or(u32::MAX);
      if skip.contains(&id) {
        continue;
      }
      if let Expr::Name(name) = expr {
        names.insert(name.clone());
      }
    }
  }
  names
}

/// Every name the user wrote anywhere in the module (bindings, references,
/// parameters, pattern leaves, `fn` names). Temporaries and rename
/// suffixes must avoid all of these.
pub fn collect_user_names(
  db: &dyn Db,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
) -> BTreeSet<String> {
  let mut names = BTreeSet::new();
  for item in &tree.items {
    match item {
      Item::Function(item) => {
        names.insert(item.name.clone());
        names.insert(item.js_name());
      },
      Item::Import(item) =>
        for binding in &item.bindings {
          names.insert(binding.local.clone());
        },
      Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          names.insert(specifier.name.clone());
          names.insert(specifier.exported().to_owned());
        },
      Item::ExportAll(item) =>
        if let Some(name) = &item.name {
          names.insert(name.clone());
        },
      _ => {},
    }
    let with = togi_hir::function_body_with_source_map(db, file, item.id());
    for param in &with.body.params {
      names.insert(param.name.clone());
    }
    for expr in &with.body.exprs {
      match expr {
        Expr::Name(name) => {
          names.insert(name.clone());
        },
        Expr::Closure { params, .. } =>
          for param in params {
            names.insert(param.name.clone());
          },
        _ => {},
      }
    }
    for pattern in &with.body.patterns {
      match pattern {
        Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } => {
          names.insert(name.clone());
        },
        Pattern::PathVariant { segments, .. } => {
          names.extend(segments.iter().cloned());
        },
        _ => {},
      }
    }
  }
  names
}

/// The module scope a `fn` body resolves against: `fn` names, then every
/// top-level `let` binding in order (later ones shadow earlier ones),
/// renamed against the module scope as a whole. This mirrors resolution,
/// where a function body sees all top-level `let`s.
pub fn final_module_scope(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
  all_user_names: &BTreeSet<String>,
) -> Scope {
  let mut scope = seed_module_scope(tree, all_user_names);
  for item in &tree.items {
    if !matches!(item, Item::TopLevel(_)) {
      continue;
    }
    let body = togi_hir::function_body(db, file, item.id());
    let resolved = togi_hir::resolve_body(db, package, file, item.id());
    let classified: BTreeMap<PatternId, ResolvedPattern> =
      resolved.patterns.iter().cloned().collect();
    for statement in &body.statements {
      if let HirStatement::Let { pattern, .. } = statement {
        let mut binds = Vec::new();
        pattern_binds(body, *pattern, &classified, &mut binds, 0);
        for (name, _) in binds {
          scope.bind(&name, all_user_names);
        }
      }
    }
  }
  scope
}
