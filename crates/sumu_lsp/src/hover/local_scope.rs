use std::collections::{BTreeMap, BTreeSet};

use togi_hir::{
  ArrayPatternElement,
  Body,
  CallArg,
  Expr,
  ExprId,
  ForIterable,
  HandlerClause,
  IfCondition,
  Item,
  JsxTag,
  Param,
  Pattern,
  PatternId,
  RecordField,
  Statement,
};
use togi_syntax::TextRange;

use crate::{
  server::{Document, Server},
  util::{LocalDef, SymbolLocation},
};

impl Server {
  /// Whether a local binder named `new_name` is in scope at
  /// `offset` in `doc` (the binder stack of the scope walk of the
  /// containing item at the name expression covering `offset`).
  /// Renaming an import use at such a site to `new_name` would
  /// be captured by that binder.
  pub(super) fn local_binder_in_scope_at(
    &self,
    doc: &Document,
    new_name: &str,
    offset: usize,
  ) -> bool {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    let Some((item_id, item_range)) = with
      .source_map
      .items
      .iter()
      .zip(&with.tree.items)
      .filter(|(item_map, _)| {
        (u32::from(item_map.range.start()) as usize) <= offset
          && offset <= u32::from(item_map.range.end()) as usize
      })
      .map(|(item_map, item)| (item.id(), item_map.range))
      .next()
    else {
      return false;
    };
    let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
    let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
    let tokens = self.identifier_tokens(doc);
    let bound_patterns: BTreeSet<PatternId> = inferred
      .bindings
      .iter()
      .map(|binding| binding.pattern)
      .collect();
    let walk = run_local_walk(
      body_with,
      inferred,
      &bound_patterns,
      &tokens,
      "",
      offset,
      item_range,
      None,
      None,
    );
    walk.cursor_stack.iter().any(|binder| binder == new_name)
  }

  /// The scope-aware local definition `word` at `offset` resolves
  /// to, if it has a declaration range and a hover. A use after a
  /// sibling `let`'s scope has ended, or before it began, does not
  /// resolve to that `let`.
  pub fn local_at(&self, doc: &Document, word: &str, offset: usize) -> Option<LocalDef> {
    match self.local_resolution(doc, word, offset, None) {
      LocalOutcome::Resolved(info) => Some(LocalDef {
        range: info.decl_range?,
        hover: info.hover?,
      }),
      LocalOutcome::NotLocal | LocalOutcome::Ambiguous(_) => None,
    }
  }

  /// Locations for a local `word` at `offset`, resolved through the
  /// HIR scope walk of the containing item: `Ok(None)` when the
  /// occurrence is not a local binding (callers fall through to the
  /// top-level/JS-import handling), `Err(reason)` when it is a
  /// local occurrence the scope data cannot resolve confidently —
  /// a handler-clause parameter or block-local `fn` without a
  /// declaration range, an unsupported construct in the body, or
  /// (when `new_name` is given) a rename that an enclosing local
  /// binding would capture. Callers must refuse on `Err` rather
  /// than guess by name text.
  pub fn scoped_symbol_locations(
    &self,
    doc: &Document,
    word: &str,
    offset: usize,
    include_declaration: bool,
    new_name: Option<&str>,
  ) -> Result<Option<Vec<SymbolLocation>>, String> {
    match self.local_resolution(doc, word, offset, new_name) {
      LocalOutcome::NotLocal => Ok(None),
      LocalOutcome::Ambiguous(reason) => Err(reason),
      LocalOutcome::Resolved(info) => {
        let Some(decl) = info.decl_range else {
          return Err(format!(
            "local binding `{word}` has no declaration range in the scope data; refusing to guess by name match"
          ));
        };
        if info.collision {
          return Err(format!(
            "renaming `{word}` to `{}` would be captured by another local binding in scope",
            new_name.unwrap_or_default()
          ));
        }
        let mut ranges: Vec<TextRange> = Vec::new();
        if include_declaration {
          ranges.push(decl);
        }
        ranges.extend(info.uses.iter().copied().filter(|range| *range != decl));
        ranges.sort_by_key(|range| (u32::from(range.start()), u32::from(range.end())));
        ranges.dedup();
        Ok(Some(
          ranges
            .into_iter()
            .map(|range| SymbolLocation {
              uri: doc.uri.clone(),
              text: doc.text.clone(),
              range,
            })
            .collect(),
        ))
      },
    }
  }

  /// Resolve `word` at `offset` against the local binders of the
  /// item containing it, walking the lowered body with a scope
  /// stack (parameters, pattern bindings, closure and handler
  /// parameters, hoisted block-local `fn`s, synthetic contract
  /// binders) mirroring `togi_types` binder semantics. `new_name`
  /// additionally reports whether renaming the resolved binding to
  /// it would be captured by (or capture) another local binding.
  #[allow(
    clippy::too_many_lines,
    reason = "one step per resolution stage (item, declaration token, use, region)"
  )]
  pub(super) fn local_resolution(
    &self,
    doc: &Document,
    word: &str,
    offset: usize,
    new_name: Option<&str>,
  ) -> LocalOutcome {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    let Some((item_id, item_range)) = with
      .source_map
      .items
      .iter()
      .zip(&with.tree.items)
      .filter(|(item_map, _)| {
        (u32::from(item_map.range.start()) as usize) <= offset
          && offset <= u32::from(item_map.range.end()) as usize
      })
      .map(|(item_map, item)| (item.id(), item_map.range))
      .next()
    else {
      return LocalOutcome::NotLocal;
    };
    let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
    let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
    let tokens = self.identifier_tokens(doc);
    let bound_patterns: BTreeSet<PatternId> = inferred
      .bindings
      .iter()
      .map(|binding| binding.pattern)
      .collect();
    let walk = run_local_walk(
      body_with,
      inferred,
      &bound_patterns,
      &tokens,
      word,
      offset,
      item_range,
      None,
      None,
    );
    // The declaration token itself: a registered binding of this
    // name whose range contains the cursor (most specific wins;
    // a tie between distinct bindings is ambiguous).
    let mut decl_hits: Vec<(BindingKey, TextRange)> = walk
      .decls
      .iter()
      .filter(|(_, decl)| {
        decl.name == word
          && decl.range.is_some_and(|range| {
            (u32::from(range.start()) as usize) <= offset
              && offset <= u32::from(range.end()) as usize
          })
      })
      .filter_map(|(key, decl)| decl.range.map(|range| (*key, range)))
      .collect();
    decl_hits.sort_by_key(|(_, range)| {
      (
        u32::from(range.end()) - u32::from(range.start()),
        std::cmp::Reverse(u32::from(range.start())),
      )
    });
    let target = if let Some((key, range)) = decl_hits.first().copied() {
      if decl_hits
        .iter()
        .any(|(other, other_range)| *other != key && *other_range == range)
      {
        return LocalOutcome::Ambiguous(format!(
          "multiple local bindings of `{word}` cover the cursor"
        ));
      }
      Some(key)
    } else {
      walk.cursor_binding
    };
    let Some(key) = target else {
      // Not a recorded use or declaration of a local: refuse only
      // when the token sits inside the region of a binder the
      // scope data cannot range (a handler-clause parameter or a
      // block-local `fn` declaration token).
      let on_token = tokens.iter().any(|(text, range)| {
        text == word
          && (u32::from(range.start()) as usize) <= offset
          && offset <= u32::from(range.end()) as usize
          && walk.regions.iter().any(|region| {
            u32::from(region.start()) <= u32::from(range.start())
              && u32::from(range.end()) <= u32::from(region.end())
          })
      });
      return if on_token {
        LocalOutcome::Ambiguous(format!(
          "local binding `{word}` at the cursor has no declaration range in the scope data"
        ))
      } else {
        LocalOutcome::NotLocal
      };
    };
    if walk.incomplete {
      return LocalOutcome::Ambiguous(format!(
        "the body containing `{word}` has unsupported constructs; its scope cannot be resolved confidently"
      ));
    }
    let decl = walk.decls.get(&key);
    let name = decl.map_or_else(|| word.to_owned(), |decl| decl.name.clone());
    let mut seen: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut uses: Vec<TextRange> = Vec::new();
    for (use_key, range) in &walk.uses {
      if *use_key == key && seen.insert((u32::from(range.start()), u32::from(range.end()))) {
        uses.push(*range);
      }
    }
    uses.sort_by_key(|range| (u32::from(range.start()), u32::from(range.end())));
    let collision = new_name.is_some_and(|rename_to| {
      rename_to != word
        && run_local_walk(
          body_with,
          inferred,
          &bound_patterns,
          &tokens,
          word,
          offset,
          item_range,
          Some(key),
          Some(rename_to),
        )
        .collision
    });
    let hover = local_hover(key, &name, inferred, walk.cursor_use_ty.as_deref());
    LocalOutcome::Resolved(ResolvedLocal {
      decl_range: decl.and_then(|decl| decl.range),
      uses,
      hover,
      collision,
    })
  }

  pub fn expr_hover(&self, doc: &Document, word: &str, offset: usize) -> Option<String> {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      let item_id = item.id();
      let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
      let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
      for (expr_id, ty) in &inferred.expr_types {
        let range = body_with.source_map.expr_range(*expr_id);
        if (u32::from(range.start()) as usize) <= offset
          && offset <= u32::from(range.end()) as usize
          && matches!(body_with.body.expr(*expr_id), Expr::Name(name) if name == word)
        {
          return Some(format!("{word}: {ty}"));
        }
      }
    }
    None
  }

  /// Whether the name expression for `word` at `offset` actually
  /// resolves to the import binding of the same name: a name
  /// expression sits at the cursor (as in `expr_hover`) and no
  /// enclosing binder — a function or closure parameter, a
  /// `let`/`for`/match/if-let pattern binding, a handler-clause
  /// parameter, a hoisted block-local `fn`, a visible module-level
  /// `let`, or the synthetic `result` binder of an `ensures` clause
  /// — shadows `word` there. Merely having a name expression at
  /// the cursor is not proof of resolving to the import.
  pub fn name_expr_resolves_to_import(&self, doc: &Document, word: &str, offset: usize) -> bool {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    let has_import = with.tree.items.iter().any(|item| {
      matches!(item, Item::Import(import) if import.bindings.iter().any(|binding| binding.local == word))
    });
    if !has_import {
      return false;
    }
    for item in &with.tree.items {
      let item_id = item.id();
      let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
      let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
      let targets: BTreeSet<ExprId> = inferred
        .expr_types
        .iter()
        .filter_map(|(expr_id, _ty)| {
          let range = body_with.source_map.expr_range(*expr_id);
          ((u32::from(range.start()) as usize) <= offset
            && offset <= u32::from(range.end()) as usize
            && matches!(body_with.body.expr(*expr_id), Expr::Name(name) if name == word))
          .then_some(*expr_id)
        })
        .collect();
      if targets.is_empty() {
        continue;
      }
      let bound_patterns: BTreeSet<PatternId> = inferred
        .bindings
        .iter()
        .filter(|binding| binding.name == word)
        .map(|binding| binding.pattern)
        .collect();
      let module_shadowed = self.module_let_binds_word(doc, &with.tree.items, item, word);
      let mut search = ShadowSearch {
        word,
        targets: &targets,
        bound_patterns: &bound_patterns,
        module_shadowed,
        found_unshadowed: false,
      };
      search.search_body(&body_with.body);
      if search.found_unshadowed {
        return true;
      }
    }
    false
  }

  /// Whether a module-level `let` binding visible from `item`
  /// binds `word` (and so shadows a same-named import there),
  /// mirroring `togi_hir` resolution: a `fn` body sees every
  /// top-level `let` in the module, while a top-level statement
  /// body sees only the `let`s of earlier top-level items.
  fn module_let_binds_word(&self, doc: &Document, items: &[Item], item: &Item, word: &str) -> bool {
    let top_level = matches!(item, Item::TopLevel(_));
    for candidate in items {
      if top_level && candidate.id().index() >= item.id().index() {
        break;
      }
      if !matches!(candidate, Item::TopLevel(_)) {
        continue;
      }
      let top_with = togi_hir::function_body_with_source_map(&self.db, doc.file, candidate.id());
      let top_inferred = togi_types::infer_body(&self.db, self.package, doc.file, candidate.id());
      let bound_patterns: BTreeSet<PatternId> = top_inferred
        .bindings
        .iter()
        .filter(|binding| binding.name == word)
        .map(|binding| binding.pattern)
        .collect();
      for statement in &top_with.body.statements {
        if let Statement::Let { pattern, .. } = statement
          && pattern_binds_word(&top_with.body, &bound_patterns, word, *pattern, 0)
        {
          return true;
        }
      }
    }
    false
  }
}

/// Whether pattern `id` in `body` binds `word`: `bound` holds the
/// leaf patterns inference recorded as binding `word` (a bare
/// identifier pattern may be a variant instead of a binding), and
/// a mutable identifier pattern always binds.
fn pattern_binds_word(
  body: &Body,
  bound: &BTreeSet<PatternId>,
  word: &str,
  id: PatternId,
  depth: usize,
) -> bool {
  if depth > 256 {
    return false;
  }
  let Some(pattern) = body.patterns.get(id.index()) else {
    return false;
  };
  match pattern {
    Pattern::Bind { name, .. } => name == word,
    Pattern::Identifier { name, mutable } => name == word && (*mutable || bound.contains(&id)),
    Pattern::Tuple(subs) | Pattern::Or(subs) => subs
      .iter()
      .any(|sub| pattern_binds_word(body, bound, word, *sub, depth + 1)),
    Pattern::Array(elems) => elems.iter().any(|elem| match elem {
      ArrayPatternElement::Pattern(sub) | ArrayPatternElement::Rest(Some(sub)) =>
        pattern_binds_word(body, bound, word, *sub, depth + 1),
      ArrayPatternElement::Rest(None) => false,
    }),
    Pattern::Record { fields, .. } => fields
      .iter()
      .any(|field| pattern_binds_word(body, bound, word, field.pattern, depth + 1)),
    Pattern::PathVariant { fields, .. } => fields
      .iter()
      .any(|field| pattern_binds_word(body, bound, word, field.pattern, depth + 1)),
    Pattern::Range { start, end, .. } =>
      pattern_binds_word(body, bound, word, *start, depth + 1)
        || pattern_binds_word(body, bound, word, *end, depth + 1),
    Pattern::Wildcard | Pattern::Rest | Pattern::Literal(_) | Pattern::Unsupported { .. } => false,
  }
}

/// A scope-aware walk of one body (mirroring the binder semantics of
/// `togi_types`' reference walk) recording whether any target name
/// expression is reached unshadowed by `word`. Only `word` shadowing
/// matters here, so the scope state is a single boolean.
struct ShadowSearch<'a> {
  word: &'a str,
  targets: &'a BTreeSet<ExprId>,
  /// Leaf patterns inference recorded as binding `word` (a bare
  /// identifier pattern may be a variant instead of a binding).
  bound_patterns: &'a BTreeSet<PatternId>,
  /// A visible module-level `let` binds `word` underneath this
  /// body, shadowing the import in the whole body (contracts
  /// included) before any body-local binder is considered.
  module_shadowed: bool,
  found_unshadowed: bool,
}

impl ShadowSearch<'_> {
  fn search_body(&mut self, body: &Body) {
    let param_shadowed = body
      .params
      .iter()
      .any(|param| self.param_binds_word(body, param));
    // The module scope sits underneath the parameter scope.
    let contract_shadowed = param_shadowed || self.module_shadowed;
    let mut shadowed = contract_shadowed;
    self.walk_statements(body, &body.statements, &mut shadowed, 0);
    if let Some(tail) = body.tail {
      self.walk_expr(body, tail, shadowed, 0);
    }
    // Contracts and refinements resolve in the parameter scope.
    for clause in &body.requires {
      self.walk_expr(body, clause.expr, contract_shadowed, 0);
    }
    // `ensures` clauses additionally bind the synthetic return
    // value `result`, shadowing any same-named import (or
    // parameter) there — but nowhere else in the body.
    let ensures_shadowed = contract_shadowed || self.word == "result";
    for clause in &body.ensures {
      self.walk_expr(body, clause.expr, ensures_shadowed, 0);
    }
    for refinement in &body.refinements {
      self.walk_expr(body, refinement.expr, contract_shadowed, 0);
    }
    for invariant in &body.loop_invariants {
      match invariant.condition {
        IfCondition::Expr(id) => self.walk_expr(body, id, contract_shadowed, 0),
        IfCondition::Let { value, .. } => self.walk_expr(body, value, contract_shadowed, 0),
      }
      self.walk_expr(body, invariant.expr, contract_shadowed, 0);
      self.walk_expr(body, invariant.body, contract_shadowed, 0);
    }
  }

  fn param_binds_word(&self, body: &Body, param: &Param) -> bool {
    (param.name == self.word && !param.name.starts_with('$'))
      || param
        .pattern
        .is_some_and(|pattern| self.pattern_binds_word(body, pattern, 0))
  }

  fn pattern_binds_word(&self, body: &Body, id: PatternId, depth: usize) -> bool {
    pattern_binds_word(body, self.bound_patterns, self.word, id, depth)
  }

  fn walk_statements(
    &mut self,
    body: &Body,
    statements: &[Statement],
    shadowed: &mut bool,
    depth: usize,
  ) {
    if depth > 256 {
      return;
    }
    // Local `fn` names are hoisted over the whole statement list.
    for statement in statements {
      if let Statement::LocalFn { name, .. } = statement
        && name == self.word
      {
        *shadowed = true;
      }
    }
    for statement in statements {
      match statement {
        Statement::LocalFn { definition, .. } => {
          self.walk_expr(body, *definition, *shadowed, depth + 1);
        },
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.walk_expr(body, *init, *shadowed, depth + 1);
          if let Some(else_id) = else_block {
            // The `else` block does not see the pattern's bindings.
            self.walk_expr(body, *else_id, *shadowed, depth + 1);
          }
          if self.pattern_binds_word(body, *pattern, 0) {
            *shadowed = true;
          }
        },
        Statement::Assign { target, value, .. } => {
          self.walk_expr(body, *target, *shadowed, depth + 1);
          self.walk_expr(body, *value, *shadowed, depth + 1);
        },
        Statement::Expr(id) => self.walk_expr(body, *id, *shadowed, depth + 1),
        Statement::Return(value) =>
          if let Some(id) = value {
            self.walk_expr(body, *id, *shadowed, depth + 1);
          },
        Statement::For {
          pattern,
          iterable,
          body: loop_body,
        } => {
          match iterable {
            ForIterable::Range { start, end, .. } => {
              self.walk_expr(body, *start, *shadowed, depth + 1);
              self.walk_expr(body, *end, *shadowed, depth + 1);
            },
            ForIterable::Expr(id) => self.walk_expr(body, *id, *shadowed, depth + 1),
          }
          let inner = *shadowed || self.pattern_binds_word(body, *pattern, 0);
          self.walk_expr(body, *loop_body, inner, depth + 1);
        },
        Statement::While {
          condition,
          body: loop_body,
        } => {
          let inner = match condition {
            IfCondition::Expr(id) => {
              self.walk_expr(body, *id, *shadowed, depth + 1);
              *shadowed
            },
            IfCondition::Let { pattern, value } => {
              self.walk_expr(body, *value, *shadowed, depth + 1);
              *shadowed || self.pattern_binds_word(body, *pattern, 0)
            },
          };
          self.walk_expr(body, *loop_body, inner, depth + 1);
        },
        Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
      }
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the shadow walk"
  )]
  fn walk_expr(&mut self, body: &Body, id: ExprId, shadowed: bool, depth: usize) {
    if depth > 256 {
      return;
    }
    if self.targets.contains(&id) {
      if !shadowed {
        self.found_unshadowed = true;
      }
      return;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return;
    };
    match expr {
      Expr::Closure {
        params,
        body: inner,
        ..
      } => {
        let inner_shadowed = shadowed
          || params
            .iter()
            .any(|param| self.param_binds_word(body, param));
        self.walk_expr(body, *inner, inner_shadowed, depth + 1);
      },
      Expr::Block { statements, tail } => {
        let mut inner_shadowed = shadowed;
        self.walk_statements(body, statements, &mut inner_shadowed, depth + 1);
        if let Some(tail_id) = tail {
          self.walk_expr(body, *tail_id, inner_shadowed, depth + 1);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let then_shadowed = match condition {
          IfCondition::Expr(cond) => {
            self.walk_expr(body, *cond, shadowed, depth + 1);
            shadowed
          },
          IfCondition::Let { pattern, value } => {
            self.walk_expr(body, *value, shadowed, depth + 1);
            shadowed || self.pattern_binds_word(body, *pattern, 0)
          },
        };
        self.walk_expr(body, *then_branch, then_shadowed, depth + 1);
        if let Some(else_id) = else_branch {
          self.walk_expr(body, *else_id, shadowed, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.walk_expr(body, *subject, shadowed, depth + 1);
        for arm in arms {
          let arm_shadowed = shadowed || self.pattern_binds_word(body, arm.pattern, 0);
          if let Some(guard) = arm.guard {
            self.walk_expr(body, guard, arm_shadowed, depth + 1);
          }
          self.walk_expr(body, arm.body, arm_shadowed, depth + 1);
        }
      },
      Expr::Handle { expr, clauses } => {
        self.walk_expr(body, *expr, shadowed, depth + 1);
        for clause in clauses {
          let (params, clause_body) = match clause {
            HandlerClause::Operation { params, body, .. }
            | HandlerClause::Return { params, body } => (params, *body),
          };
          let inner_shadowed = shadowed
            || params
              .iter()
              .any(|param| self.param_binds_word(body, param));
          self.walk_expr(body, clause_body, inner_shadowed, depth + 1);
        }
      },
      Expr::Member { object, .. } => self.walk_expr(body, *object, shadowed, depth + 1),
      Expr::Call { callee, args, .. } => {
        self.walk_expr(body, *callee, shadowed, depth + 1);
        for arg in args {
          match arg {
            CallArg::Positional(arg_id)
            | CallArg::Spread(arg_id)
            | CallArg::Named { value: arg_id, .. } => {
              self.walk_expr(body, *arg_id, shadowed, depth + 1);
            },
          }
        }
      },
      Expr::Record { fields } =>
        for field in fields {
          match field {
            RecordField::Field { value, .. } => {
              self.walk_expr(body, *value, shadowed, depth + 1);
            },
            RecordField::Spread(spread) => {
              self.walk_expr(body, *spread, shadowed, depth + 1);
            },
          }
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let JsxTag::Component(tag_expr) = tag {
          self.walk_expr(body, *tag_expr, shadowed, depth + 1);
        }
        for attribute in attributes {
          self.walk_expr(body, attribute.value(), shadowed, depth + 1);
        }
        for child in children {
          self.walk_expr(body, *child, shadowed, depth + 1);
        }
      },
      Expr::Array(elems) | Expr::Tuple(elems) =>
        for elem in elems {
          self.walk_expr(body, *elem, shadowed, depth + 1);
        },
      Expr::Template { exprs, tag, .. } =>
        for elem in tag.iter().chain(exprs.iter()) {
          self.walk_expr(body, *elem, shadowed, depth + 1);
        },
      Expr::Unary { arg, .. } => self.walk_expr(body, *arg, shadowed, depth + 1),
      Expr::Binary {
        left: a, right: b, ..
      }
      | Expr::Range {
        start: a, end: b, ..
      }
      | Expr::Index {
        object: a,
        index: b,
      }
      | Expr::Pipe { left: a, right: b } => {
        self.walk_expr(body, *a, shadowed, depth + 1);
        self.walk_expr(body, *b, shadowed, depth + 1);
      },
      Expr::New { callee, args } => {
        self.walk_expr(body, *callee, shadowed, depth + 1);
        for arg in args {
          self.walk_expr(body, *arg, shadowed, depth + 1);
        }
      },
      Expr::Propagate(inner)
      | Expr::Try(inner)
      | Expr::Await(inner)
      | Expr::Unsafe(inner)
      | Expr::Spread(inner) => self.walk_expr(body, *inner, shadowed, depth + 1),
      Expr::Return(value) =>
        if let Some(inner) = value {
          self.walk_expr(body, *inner, shadowed, depth + 1);
        },
      Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. } => {},
    }
  }
}

/// Identity of one local binder in a body, for the scope walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BindingKey {
  FnParam(usize),
  Pattern(PatternId),
  ClosureParam(ExprId, usize),
  HandlerParam(usize),
  LocalFn(ExprId),
  Synthetic,
}

/// One registered local declaration.
struct DeclInfo {
  name: String,
  range: Option<TextRange>,
}

/// A resolved local occurrence: its declaration range (when the
/// scope data has one), the use ranges resolving to it, a hover,
/// and whether a rename to the requested new name would collide.
pub(super) struct ResolvedLocal {
  decl_range: Option<TextRange>,
  uses: Vec<TextRange>,
  hover: Option<String>,
  collision: bool,
}

/// How `word` at an offset resolves against the item's local
/// binders.
pub(super) enum LocalOutcome {
  /// Not a local occurrence: fall through to top-level handling.
  NotLocal,
  /// A local occurrence the scope data cannot resolve confidently.
  Ambiguous(String),
  /// Resolves to one specific local binding.
  Resolved(ResolvedLocal),
}

impl LocalOutcome {
  pub(super) const fn is_local(&self) -> bool {
    !matches!(self, Self::NotLocal)
  }
}

/// The hover for a resolved binding, mirroring the historical
/// `local_at` formats (`name: T` for parameters, `let name: T`
/// for pattern bindings).
fn local_hover(
  key: BindingKey,
  name: &str,
  inferred: &togi_types::BodyTypes,
  cursor_use_ty: Option<&str>,
) -> Option<String> {
  match key {
    BindingKey::FnParam(index) => Some(format!(
      "{name}: {}",
      inferred
        .param_types
        .get(index)
        .map_or_else(|| "Unknown".to_owned(), ToString::to_string)
    )),
    BindingKey::Pattern(pattern) => {
      let ty = inferred
        .bindings
        .iter()
        .find(|binding| binding.pattern == pattern && binding.name == name)
        .map(|binding| binding.ty.to_string())
        .or_else(|| inferred.pattern_type(pattern).map(ToString::to_string))
        .unwrap_or_else(|| "Unknown".to_owned());
      Some(format!("let {name}: {ty}"))
    },
    BindingKey::ClosureParam(..) => Some(format!("{name}: {}", cursor_use_ty.unwrap_or("Unknown"))),
    BindingKey::HandlerParam(_) => cursor_use_ty.map(|ty| format!("{name}: {ty}")),
    BindingKey::LocalFn(_) | BindingKey::Synthetic => None,
  }
}

/// The identifier token for `name` inside `range` (smallest such
/// token), or `range` itself when none is inside it. Pattern and
/// name-expression ranges are usually the token already; this
/// keeps a wider recorded range from editing neighbouring text.
fn refine_range(tokens: &[(String, TextRange)], range: TextRange, name: &str) -> TextRange {
  tokens
    .iter()
    .filter(|(text, token)| {
      text == name
        && u32::from(range.start()) <= u32::from(token.start())
        && u32::from(token.end()) <= u32::from(range.end())
    })
    .min_by_key(|(_, token)| {
      (
        u32::from(token.end()) - u32::from(token.start()),
        u32::from(token.start()),
      )
    })
    .map_or(range, |(_, token)| *token)
}

/// Which parameter list a binder comes from.
#[derive(Clone, Copy)]
enum ParamKind {
  Fn,
  Closure(ExprId),
  Handler,
}

/// Run one scope walk over a body and return what it recorded.
#[allow(
  clippy::too_many_arguments,
  reason = "the walk borrows the body's maps, tokens and rename context"
)]
fn run_local_walk<'a>(
  body_with: &'a togi_hir::BodyWithSourceMap,
  inferred: &'a togi_types::BodyTypes,
  bound_patterns: &'a BTreeSet<PatternId>,
  tokens: &'a [(String, TextRange)],
  word: &'a str,
  offset: usize,
  item_range: TextRange,
  target: Option<BindingKey>,
  new_name: Option<&'a str>,
) -> LocalWalk<'a> {
  let mut walk = LocalWalk {
    source_map: &body_with.source_map,
    inferred,
    bound_patterns,
    tokens,
    word,
    offset,
    target,
    new_name,
    stack: Vec::new(),
    decls: BTreeMap::new(),
    uses: Vec::new(),
    cursor_binding: None,
    cursor_name: false,
    cursor_stack: Vec::new(),
    cursor_use_ty: None,
    incomplete: false,
    collision: false,
    regions: Vec::new(),
    handler_counter: 0,
  };
  walk.walk_body(&body_with.body, item_range);
  walk
}

/// A scope-aware walk of one body (mirroring `ShadowSearch`'s
/// binder semantics) recording every local binding, every name
/// expression and the binding it resolves to, and — for a rename
/// target — whether the new name would be captured.
struct LocalWalk<'a> {
  source_map: &'a togi_hir::BodySourceMap,
  inferred: &'a togi_types::BodyTypes,
  bound_patterns: &'a BTreeSet<PatternId>,
  tokens: &'a [(String, TextRange)],
  word: &'a str,
  offset: usize,
  target: Option<BindingKey>,
  new_name: Option<&'a str>,
  stack: Vec<(String, BindingKey)>,
  decls: BTreeMap<BindingKey, DeclInfo>,
  uses: Vec<(BindingKey, TextRange)>,
  cursor_binding: Option<BindingKey>,
  cursor_name: bool,
  /// Binder names in scope at the cursor name expression (the
  /// stack when the walk reaches it), for capture checks against
  /// a name other than the walked word.
  cursor_stack: Vec<String>,
  cursor_use_ty: Option<String>,
  /// An unsupported construct was met: recorded uses may be
  /// incomplete, so a resolved local must be refused.
  incomplete: bool,
  collision: bool,
  /// Ranges of binders without declaration ranges (handler-clause
  /// parameters, block-local `fn` names) for the declaration-token
  /// fallback in `local_resolution`.
  regions: Vec<TextRange>,
  handler_counter: usize,
}

impl LocalWalk<'_> {
  fn expr_range(&self, id: ExprId) -> Option<TextRange> {
    self.source_map.expr_ranges.get(id.index()).copied()
  }

  fn register(&mut self, key: BindingKey, name: &str, range: Option<TextRange>) {
    self.decls.entry(key).or_insert_with(|| DeclInfo {
      name: name.to_owned(),
      range,
    });
  }

  /// Push `(name, key, range)` binders and register their
  /// declarations; returns how many were pushed.
  fn push_bindings(&mut self, bindings: Vec<(String, BindingKey, Option<TextRange>)>) -> usize {
    let count = bindings.len();
    for (name, key, range) in bindings {
      self.register(key, &name, range);
      self.stack.push((name, key));
    }
    count
  }

  /// Every leaf of pattern `id` that actually binds, as
  /// `(name, key, declaration range)`.
  fn collect_pattern_bindings(
    &mut self,
    body: &Body,
    id: PatternId,
    out: &mut Vec<(String, BindingKey, Option<TextRange>)>,
    depth: usize,
  ) {
    if depth > 256 {
      return;
    }
    let Some(pattern) = body.patterns.get(id.index()) else {
      return;
    };
    match pattern {
      Pattern::Bind { name, .. } => out.push((
        name.clone(),
        BindingKey::Pattern(id),
        self.pattern_decl_range(id, name),
      )),
      Pattern::Identifier { name, mutable } =>
        if *mutable || self.bound_patterns.contains(&id) {
          out.push((
            name.clone(),
            BindingKey::Pattern(id),
            self.pattern_decl_range(id, name),
          ));
        },
      Pattern::Tuple(subs) | Pattern::Or(subs) => {
        let subs = subs.clone();
        for sub in subs {
          self.collect_pattern_bindings(body, sub, out, depth + 1);
        }
      },
      Pattern::Array(elems) => {
        let elems = elems.clone();
        for elem in elems {
          match elem {
            ArrayPatternElement::Pattern(sub) | ArrayPatternElement::Rest(Some(sub)) => {
              self.collect_pattern_bindings(body, sub, out, depth + 1);
            },
            ArrayPatternElement::Rest(None) => {},
          }
        }
      },
      Pattern::Record { fields, .. } => {
        let fields = fields.clone();
        for field in fields {
          self.collect_pattern_bindings(body, field.pattern, out, depth + 1);
        }
      },
      Pattern::PathVariant { fields, .. } => {
        let fields = fields.clone();
        for field in fields {
          self.collect_pattern_bindings(body, field.pattern, out, depth + 1);
        }
      },
      Pattern::Range { start, end, .. } => {
        let (start, end) = (*start, *end);
        self.collect_pattern_bindings(body, start, out, depth + 1);
        self.collect_pattern_bindings(body, end, out, depth + 1);
      },
      Pattern::Unsupported { .. } => {
        self.incomplete = true;
      },
      Pattern::Wildcard | Pattern::Rest | Pattern::Literal(_) => {},
    }
  }

  fn pattern_decl_range(&self, id: PatternId, name: &str) -> Option<TextRange> {
    let range = self.source_map.pattern_ranges.get(id.index()).copied()?;
    Some(refine_range(self.tokens, range, name))
  }

  fn push_pattern_bindings(&mut self, body: &Body, id: PatternId) -> usize {
    let mut bindings = Vec::new();
    self.collect_pattern_bindings(body, id, &mut bindings, 0);
    self.push_bindings(bindings)
  }

  /// Push the binders of one parameter list; returns how many
  /// were pushed.
  fn push_param_bindings(
    &mut self,
    body: &Body,
    params: &[Param],
    kind: ParamKind,
    region: Option<TextRange>,
  ) -> usize {
    let mut bindings: Vec<(String, BindingKey, Option<TextRange>)> = Vec::new();
    for (index, param) in params.iter().enumerate() {
      if let Some(pattern) = param.pattern {
        self.collect_pattern_bindings(body, pattern, &mut bindings, 0);
        continue;
      }
      if param.name.starts_with('$') || param.name.is_empty() {
        continue;
      }
      let (key, range) = match kind {
        ParamKind::Fn => (
          BindingKey::FnParam(index),
          self.source_map.param_ranges.get(index).copied(),
        ),
        ParamKind::Closure(expr) => {
          let range = self
            .source_map
            .closure_param_ranges
            .get(expr.index())
            .and_then(|ranges| ranges.get(index))
            .copied();
          (BindingKey::ClosureParam(expr, index), range)
        },
        ParamKind::Handler => {
          self.handler_counter += 1;
          (BindingKey::HandlerParam(self.handler_counter), None)
        },
      };
      if range.is_none()
        && param.name == self.word
        && let Some(region) = region
      {
        self.regions.push(region);
      }
      bindings.push((param.name.clone(), key, range));
    }
    self.push_bindings(bindings)
  }

  fn note_collision(&mut self, name: &str, resolved: Option<BindingKey>) {
    let (Some(target), Some(new_name)) = (self.target, self.new_name) else {
      return;
    };
    let Some(target_pos) = self.stack.iter().rposition(|(_, key)| *key == target) else {
      return;
    };
    // A target use captured by a `new_name` binder declared inside
    // the target's scope (stack entries after the target).
    if resolved == Some(target)
      && self.stack[target_pos + 1 ..]
        .iter()
        .any(|(binder, _)| binder == new_name)
    {
      self.collision = true;
    }
    // A `new_name` use that currently resolves outside the target
    // (outer binder or none) would resolve to the renamed target.
    if name == new_name {
      let resolved_pos =
        resolved.and_then(|key| self.stack.iter().rposition(|(_, binder)| *binder == key));
      if resolved_pos.is_none_or(|pos| target_pos > pos) {
        self.collision = true;
      }
    }
  }

  fn walk_body(&mut self, body: &Body, item_range: TextRange) {
    let params = body.params.clone();
    self.push_param_bindings(body, &params, ParamKind::Fn, None);
    let param_len = self.stack.len();
    let statements = body.statements.clone();
    self.walk_statements(body, &statements, Some(item_range), 0);
    if let Some(tail) = body.tail {
      self.walk_expr(body, tail, 0);
    }
    // Contracts and refinements resolve in the parameter scope.
    self.stack.truncate(param_len);
    for clause in &body.requires {
      self.walk_expr(body, clause.expr, 0);
    }
    self
      .stack
      .push(("result".to_owned(), BindingKey::Synthetic));
    for clause in &body.ensures {
      self.walk_expr(body, clause.expr, 0);
    }
    self.stack.pop();
    self.stack.push(("self".to_owned(), BindingKey::Synthetic));
    for refinement in &body.refinements {
      self.walk_expr(body, refinement.expr, 0);
    }
    self.stack.pop();
    for invariant in &body.loop_invariants {
      match invariant.condition {
        IfCondition::Expr(id) => self.walk_expr(body, id, 0),
        IfCondition::Let { value, .. } => self.walk_expr(body, value, 0),
      }
      self.walk_expr(body, invariant.expr, 0);
      self.walk_expr(body, invariant.body, 0);
    }
  }

  fn walk_statements(
    &mut self,
    body: &Body,
    statements: &[Statement],
    block_range: Option<TextRange>,
    depth: usize,
  ) {
    if depth > 256 {
      return;
    }
    // Local `fn` names are hoisted over the whole statement list.
    let mut hoisted: Vec<(String, BindingKey, Option<TextRange>)> = Vec::new();
    for statement in statements {
      if let Statement::LocalFn { name, definition } = statement {
        hoisted.push((name.clone(), BindingKey::LocalFn(*definition), None));
      }
    }
    if let Some(range) = block_range
      && hoisted.iter().any(|(name, _, _)| name == self.word)
    {
      self.regions.push(range);
    }
    self.push_bindings(hoisted);
    for statement in statements {
      match statement {
        Statement::LocalFn { definition, .. } => {
          self.walk_expr(body, *definition, depth + 1);
        },
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.walk_expr(body, *init, depth + 1);
          if let Some(else_id) = else_block {
            // The `else` block does not see the pattern's bindings.
            self.walk_expr(body, *else_id, depth + 1);
          }
          self.push_pattern_bindings(body, *pattern);
        },
        Statement::Assign { target, value, .. } => {
          self.walk_expr(body, *target, depth + 1);
          self.walk_expr(body, *value, depth + 1);
        },
        Statement::Expr(id) => self.walk_expr(body, *id, depth + 1),
        Statement::Return(value) =>
          if let Some(id) = value {
            self.walk_expr(body, *id, depth + 1);
          },
        Statement::For {
          pattern,
          iterable,
          body: loop_body,
        } => {
          match iterable {
            ForIterable::Range { start, end, .. } => {
              self.walk_expr(body, *start, depth + 1);
              self.walk_expr(body, *end, depth + 1);
            },
            ForIterable::Expr(id) => self.walk_expr(body, *id, depth + 1),
          }
          let saved = self.stack.len();
          self.push_pattern_bindings(body, *pattern);
          self.walk_expr(body, *loop_body, depth + 1);
          self.stack.truncate(saved);
        },
        Statement::While {
          condition,
          body: loop_body,
        } => {
          let saved = self.stack.len();
          match condition {
            IfCondition::Expr(id) => self.walk_expr(body, *id, depth + 1),
            IfCondition::Let { pattern, value } => {
              self.walk_expr(body, *value, depth + 1);
              self.push_pattern_bindings(body, *pattern);
            },
          }
          self.walk_expr(body, *loop_body, depth + 1);
          self.stack.truncate(saved);
        },
        Statement::Break | Statement::Continue => {},
        Statement::Unsupported { .. } => {
          self.incomplete = true;
        },
      }
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the local scope walk"
  )]
  fn walk_expr(&mut self, body: &Body, id: ExprId, depth: usize) {
    if depth > 256 {
      return;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return;
    };
    match expr {
      Expr::Name(name) => {
        let Some(range) = self.expr_range(id) else {
          self.incomplete = true;
          return;
        };
        let resolved = self
          .stack
          .iter()
          .rev()
          .find(|(binder, _)| binder == name)
          .map(|(_, key)| *key);
        if (u32::from(range.start()) as usize) <= self.offset
          && self.offset <= u32::from(range.end()) as usize
        {
          self.cursor_stack = self
            .stack
            .iter()
            .map(|(binder, _)| binder.clone())
            .collect();
        }
        if name == self.word
          && (u32::from(range.start()) as usize) <= self.offset
          && self.offset <= u32::from(range.end()) as usize
        {
          self.cursor_name = true;
          self.cursor_binding = resolved;
          if resolved.is_some() {
            self.cursor_use_ty = self.inferred.expr_type(id).map(ToString::to_string);
          }
        }
        if let Some(key) = resolved {
          self
            .uses
            .push((key, refine_range(self.tokens, range, name)));
        }
        self.note_collision(name, resolved);
      },
      Expr::Closure {
        params,
        body: inner,
        ..
      } => {
        let saved = self.stack.len();
        let params = params.clone();
        self.push_param_bindings(body, &params, ParamKind::Closure(id), self.expr_range(id));
        self.walk_expr(body, *inner, depth + 1);
        self.stack.truncate(saved);
      },
      Expr::Block { statements, tail } => {
        let saved = self.stack.len();
        let statements = statements.clone();
        self.walk_statements(body, &statements, self.expr_range(id), depth + 1);
        if let Some(tail_id) = tail {
          self.walk_expr(body, *tail_id, depth + 1);
        }
        self.stack.truncate(saved);
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let saved = self.stack.len();
        match condition {
          IfCondition::Expr(cond) => self.walk_expr(body, *cond, depth + 1),
          IfCondition::Let { pattern, value } => {
            self.walk_expr(body, *value, depth + 1);
            self.push_pattern_bindings(body, *pattern);
          },
        }
        self.walk_expr(body, *then_branch, depth + 1);
        self.stack.truncate(saved);
        if let Some(else_id) = else_branch {
          self.walk_expr(body, *else_id, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.walk_expr(body, *subject, depth + 1);
        let arms = arms.clone();
        for arm in arms {
          let saved = self.stack.len();
          self.push_pattern_bindings(body, arm.pattern);
          if let Some(guard) = arm.guard {
            self.walk_expr(body, guard, depth + 1);
          }
          self.walk_expr(body, arm.body, depth + 1);
          self.stack.truncate(saved);
        }
      },
      Expr::Handle { expr, clauses } => {
        self.walk_expr(body, *expr, depth + 1);
        let clauses = clauses.clone();
        let region = self.expr_range(id);
        for clause in clauses {
          let (params, clause_body) = match &clause {
            HandlerClause::Operation { params, body, .. }
            | HandlerClause::Return { params, body } => (params.clone(), *body),
          };
          let saved = self.stack.len();
          self.push_param_bindings(body, &params, ParamKind::Handler, region);
          self.walk_expr(body, clause_body, depth + 1);
          self.stack.truncate(saved);
        }
      },
      Expr::Member { object, .. } => self.walk_expr(body, *object, depth + 1),
      Expr::Call { callee, args, .. } => {
        self.walk_expr(body, *callee, depth + 1);
        for arg in args {
          match arg {
            CallArg::Positional(arg_id)
            | CallArg::Spread(arg_id)
            | CallArg::Named { value: arg_id, .. } => {
              self.walk_expr(body, *arg_id, depth + 1);
            },
          }
        }
      },
      Expr::Record { fields } =>
        for field in fields {
          match field {
            RecordField::Field { value, .. } => {
              self.walk_expr(body, *value, depth + 1);
            },
            RecordField::Spread(spread) => {
              self.walk_expr(body, *spread, depth + 1);
            },
          }
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let JsxTag::Component(tag_expr) = tag {
          self.walk_expr(body, *tag_expr, depth + 1);
        }
        for attribute in attributes {
          self.walk_expr(body, attribute.value(), depth + 1);
        }
        for child in children {
          self.walk_expr(body, *child, depth + 1);
        }
      },
      Expr::Array(elems) | Expr::Tuple(elems) => {
        let elems = elems.clone();
        for elem in elems {
          self.walk_expr(body, elem, depth + 1);
        }
      },
      Expr::Template { exprs, tag, .. } =>
        for elem in tag.iter().chain(exprs.iter()).copied() {
          self.walk_expr(body, elem, depth + 1);
        },
      Expr::Unary { arg, .. } => self.walk_expr(body, *arg, depth + 1),
      Expr::Binary {
        left: a, right: b, ..
      }
      | Expr::Range {
        start: a, end: b, ..
      }
      | Expr::Index {
        object: a,
        index: b,
      }
      | Expr::Pipe { left: a, right: b } => {
        self.walk_expr(body, *a, depth + 1);
        self.walk_expr(body, *b, depth + 1);
      },
      Expr::New { callee, args } => {
        self.walk_expr(body, *callee, depth + 1);
        for arg in args {
          self.walk_expr(body, *arg, depth + 1);
        }
      },
      Expr::Propagate(inner)
      | Expr::Try(inner)
      | Expr::Await(inner)
      | Expr::Unsafe(inner)
      | Expr::Spread(inner) => self.walk_expr(body, *inner, depth + 1),
      Expr::Return(value) =>
        if let Some(inner) = value {
          self.walk_expr(body, *inner, depth + 1);
        },
      Expr::Unsupported { .. } => {
        self.incomplete = true;
      },
      Expr::ImportMeta
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue => {},
    }
  }
}
