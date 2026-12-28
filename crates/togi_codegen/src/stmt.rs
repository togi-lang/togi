use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  ArrayExpressionElement,
  ArrowFunctionBody,
  AssignmentOperator,
  AssignmentTarget,
  BindingPattern,
  Expression,
  ForStatementLeft,
  FunctionBody,
  IdentifierReference,
  ObjectPropertyKind,
  SimpleAssignmentTarget,
  SpreadElement,
  Statement,
  UnaryOperator,
  VariableDeclarationKind,
};
use oxc_span::{SPAN, Span};
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  Expr,
  ExprId,
  Pattern,
  PatternId,
  Statement as HirStatement,
};

use crate::{
  effects::handle::HandleParts,
  emitter::{Emitter, assignment_operator, binary_operator, span_of},
  expr::{
    intrinsic::IntrinsicParts,
    match_expr::MatchParts,
    value::{IfParts, ValueTarget},
  },
  nested_writes::plain_option_payload,
};

/// The shallow-copy shape emitted when a collection or record value
/// is bound or plain-assigned from an existing binding/member
/// (ADR-0006).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionClone {
  Array,
  Map,
  Set,
  /// A plain-object record (`{...r}`): an anonymous record type or a
  /// struct (never a one-field newtype, whose value is its payload).
  Record,
}

/// One struct declaration's field shape for type-directed deep
/// value-semantics copies: `(runtime key, type)` pairs in declaration
/// order, with an empty key for a one-field newtype's payload. Generic
/// parameters are substituted with a use's type arguments when read.
#[derive(Debug, Clone)]
pub struct CopyShape {
  pub generic_params: Vec<String>,
  pub fields: Vec<(String, togi_types::Type)>,
}

/// The outcome of resolving a written type reference: its copy shape
/// (`None` for a non-copying or unresolvable type) and, when it traced
/// to a declaration, that declaration's identity for
/// `plain_object_nominals` queueing.
type WrittenOutcome = (Option<CollectionClone>, Option<togi_types::DeclKey>);

/// Resolves the written name path `segments` used in `file` to its
/// declaration outcome: imports, namespace-qualified paths and
/// re-exports trace to their origin via `resolve_type_path` (origin
/// tracking), a type alias recurses into its right-hand side in the
/// alias's own module, and the terminal declaration decides — a
/// plain-object struct (not a one-field newtype) or an anonymous
/// record copies, everything else does not.
fn written_type_outcome(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  segments: &[String],
  visited: &mut std::collections::BTreeSet<(String, String)>,
) -> WrittenOutcome {
  if segments.len() > 2 {
    let tree = togi_hir::module_item_tree(db, file);
    let Some(module) =
      togi_types::signatures::namespace_module(db, package, &tree, file, &segments[0])
    else {
      return (None, None);
    };
    return written_type_outcome(db, package, module, &segments[1 ..], visited);
  }
  let tree = togi_hir::module_item_tree(db, file);
  let Some(origin) = togi_types::signatures::resolve_type_path(db, package, &tree, file, segments)
  else {
    // A core collection name no declaration shadowed.
    return match segments {
      [name] if name == "Array" => (
        Some(CollectionClone::Array),
        Some(togi_types::DeclKey::core("Array")),
      ),
      [name] if name == "Map" => (
        Some(CollectionClone::Map),
        Some(togi_types::DeclKey::core("Map")),
      ),
      [name] if name == "Set" => (
        Some(CollectionClone::Set),
        Some(togi_types::DeclKey::core("Set")),
      ),
      _ => (None, None),
    };
  };
  let decl = togi_types::signatures::decl_key_of(db, origin);
  let origin_tree = togi_hir::module_item_tree(db, origin.file);
  match origin.item.get(&origin_tree) {
    Some(togi_hir::Item::Struct(item)) => {
      let plain = !(item.fields.len() == 1 && item.fields[0].name.is_none());
      (plain.then_some(CollectionClone::Record), Some(decl))
    },
    Some(togi_hir::Item::TypeAlias(item)) => {
      if !visited.insert((decl.module.clone(), decl.name)) {
        return (None, None);
      }
      let ty = item.ty;
      written_type_id_outcome(db, package, origin.file, &origin_tree, ty, visited)
    },
    Some(_) => (None, Some(decl)),
    None => (None, None),
  }
}

/// Resolves an alias right-hand side (a type in `file`'s item-tree
/// arena) to its copy outcome; see [`written_type_outcome`].
fn written_type_id_outcome(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  tree: &togi_hir::ModuleItemTree,
  ty: togi_hir::TypeId,
  visited: &mut std::collections::BTreeSet<(String, String)>,
) -> WrittenOutcome {
  match tree.ty(ty).clone() {
    togi_hir::Type::Reference { names, .. } =>
      written_type_outcome(db, package, file, &names, visited),
    togi_hir::Type::Record(_) => (Some(CollectionClone::Record), None),
    togi_hir::Type::Refined(inner) =>
      written_type_id_outcome(db, package, file, tree, inner, visited),
    _ => (None, None),
  }
}

/// The type names `file` exports, following unnamed `export *` chains.
fn collect_exported_type_names(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  visited_files: &mut std::collections::BTreeSet<String>,
  out: &mut std::collections::BTreeSet<String>,
) {
  if !visited_files.insert(file.path(db).to_owned()) {
    return;
  }
  let tree = togi_hir::module_item_tree(db, file);
  for item in &tree.items {
    match item {
      togi_hir::Item::Struct(item) if item.exported => {
        out.insert(item.name.clone());
      },
      togi_hir::Item::Enum(item) if item.exported => {
        out.insert(item.name.clone());
      },
      togi_hir::Item::TypeAlias(item) if item.exported => {
        out.insert(item.name.clone());
      },
      togi_hir::Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          out.insert(specifier.exported().to_owned());
        },
      togi_hir::Item::ExportAll(item) =>
        if let Some(name) = &item.name {
          out.insert(name.clone());
        } else if let Some(source) = &item.source
          && let Some(target) =
            togi_types::signatures::target_module(db, package, file.path(db), source)
        {
          collect_exported_type_names(db, package, target, visited_files, out);
        },
      _ => {},
    }
  }
}

/// The module `file`'s namespace export `member` stands for, traced
/// through named namespace exports and re-exports (the codegen-local
/// counterpart of the types crate's unexported-trace helper).
fn namespace_member_target(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  member: &str,
  visited: &mut std::collections::BTreeSet<(String, String)>,
) -> Option<togi_db::SourceFile> {
  let path = file.path(db).to_owned();
  if !visited.insert((path.clone(), member.to_owned())) {
    return None;
  }
  let tree = togi_hir::module_item_tree(db, file);
  for item in &tree.items {
    match item {
      togi_hir::Item::ExportAll(item) if item.name.as_deref() == Some(member) => {
        return item
          .source
          .as_deref()
          .and_then(|source| togi_types::signatures::target_module(db, package, &path, source));
      },
      togi_hir::Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          if specifier.exported() != member {
            continue;
          }
          return match &item.source {
            None => {
              let import = tree.items.iter().find_map(|item| {
                if let togi_hir::Item::Import(item) = item
                  && let Some(binding) = item
                    .bindings
                    .iter()
                    .find(|binding| binding.local == specifier.name)
                {
                  Some((item, binding))
                } else {
                  None
                }
              })?;
              let source = import.0.source.as_deref()?;
              let target = togi_types::signatures::target_module(db, package, &path, source)?;
              if import.1.kind == togi_hir::ImportBindingKind::Namespace {
                Some(target)
              } else {
                namespace_member_target(db, package, target, &import.1.imported, visited)
              }
            },
            Some(source) => {
              let target = togi_types::signatures::target_module(db, package, &path, source)?;
              namespace_member_target(db, package, target, &specifier.name, visited)
            },
          };
        },
      _ => {},
    }
  }
  for item in &tree.items {
    if let togi_hir::Item::ExportAll(item) = item
      && item.name.is_none()
      && let Some(source) = &item.source
      && let Some(target) = togi_types::signatures::target_module(db, package, &path, source)
      && togi_hir::module_exports(db, package, target).exports(member)
      && let Some(found) = namespace_member_target(db, package, target, member, visited)
    {
      return Some(found);
    }
  }
  None
}

/// Every written candidate under the namespace prefix `prefix` of the
/// module `target` stands for (`shapes.Point`, nested namespace
/// exports recursively), for `written_ref_kinds` population.
fn collect_namespace_candidates(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  target: togi_db::SourceFile,
  prefix: &[String],
  out: &mut Vec<Vec<String>>,
  visited: &mut std::collections::BTreeSet<String>,
  depth: usize,
) {
  if depth > 4 || !visited.insert(format!("{}\0{}", target.path(db), prefix.join("."))) {
    return;
  }
  let mut names = std::collections::BTreeSet::new();
  collect_exported_type_names(
    db,
    package,
    target,
    &mut std::collections::BTreeSet::new(),
    &mut names,
  );
  for name in names {
    let mut segments = prefix.to_owned();
    segments.push(name.clone());
    out.push(segments.clone());
    if let Some(module) = namespace_member_target(
      db,
      package,
      target,
      &name,
      &mut std::collections::BTreeSet::new(),
    ) {
      collect_namespace_candidates(db, package, module, &segments, out, visited, depth + 1);
    }
  }
}

/// The written candidates one import binding stands for: a namespace
/// import expands its target module's exported types under the local
/// name; a named import is a single candidate — unless it imports a
/// namespace re-export (`import { shapes as sp } from './barrel.tg'`
/// where the barrel has `export * as shapes from './shapes.tg'`),
/// which expands the target module's types under the local name
/// exactly like a direct namespace import, so `sp.Point` resolves in
/// `written_ref_kinds` like `shapes.Point`.
fn expand_import_binding_candidates(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  from_path: &str,
  item: &togi_hir::ImportItem,
  binding: &togi_hir::ImportBinding,
  candidates: &mut Vec<Vec<String>>,
) {
  use std::collections::BTreeSet;

  let Some(source) = &item.source else {
    if binding.kind != togi_hir::ImportBindingKind::Namespace {
      candidates.push(vec![binding.local.clone()]);
    }
    return;
  };
  let Some(target) = togi_types::signatures::target_module(db, package, from_path, source) else {
    if binding.kind != togi_hir::ImportBindingKind::Namespace {
      candidates.push(vec![binding.local.clone()]);
    }
    return;
  };
  if binding.kind == togi_hir::ImportBindingKind::Namespace {
    collect_namespace_candidates(
      db,
      package,
      target,
      std::slice::from_ref(&binding.local),
      candidates,
      &mut BTreeSet::new(),
      0,
    );
    return;
  }
  candidates.push(vec![binding.local.clone()]);
  if let Some(ns_target) =
    namespace_member_target(db, package, target, &binding.imported, &mut BTreeSet::new())
  {
    collect_namespace_candidates(
      db,
      package,
      ns_target,
      std::slice::from_ref(&binding.local),
      candidates,
      &mut BTreeSet::new(),
      0,
    );
  }
}

impl<'a> Emitter<'a> {
  pub fn variable_statement(
    &self,
    span: Span,
    kind: VariableDeclarationKind,
    js_name: &str,
    init: Option<Expression<'a>>,
  ) -> Statement<'a> {
    let binding = BindingPattern::new_binding_identifier(span, self.ident(js_name), &self.builder);
    let mut declarations = ArenaVec::new_in(&self.builder);
    declarations.push(oxc_ast::ast::VariableDeclarator::new(
      span,
      binding,
      None,
      init,
      false,
      &self.builder,
    ));
    Statement::new_variable_declaration(span, kind, declarations, false, &self.builder)
  }

  pub fn declare_temp(&self, span: Span, js_name: &str) -> Statement<'a> {
    self.variable_statement(span, VariableDeclarationKind::Let, js_name, None)
  }

  /// The pre-binding temporary for a `let` named `name`: the name
  /// itself, unless it is reserved in a JavaScript module, in which
  /// case a fresh temporary stands in and the binding reads it back.
  pub fn let_temp_name(&mut self, name: &str) -> String {
    if togi_hir::is_js_reserved_word(name) {
      self.fresh_temp()
    } else {
      name.to_owned()
    }
  }

  pub fn expr_statement(&self, span: Span, expr: Expression<'a>) -> Statement<'a> {
    Statement::new_expression_statement(span, expr, &self.builder)
  }

  pub fn assign_to(&self, span: Span, js_name: &str, value: Expression<'a>) -> Statement<'a> {
    let target = AssignmentTarget::from(SimpleAssignmentTarget::AssignmentTargetIdentifier(
      IdentifierReference::boxed(span, self.ident(js_name), &self.builder),
    ));
    self.expr_statement(
      span,
      Expression::new_assignment_expression(
        span,
        AssignmentOperator::Assign,
        target,
        value,
        &self.builder,
      ),
    )
  }

  /// A boxed block statement body (a `try` block or `catch` clause
  /// body, which take the block directly rather than as a statement).
  pub fn block_boxed(
    &self,
    span: Span,
    statements: Vec<Statement<'a>>,
  ) -> oxc_allocator::ArenaBox<'a, oxc_ast::ast::BlockStatement<'a>> {
    let mut body = ArenaVec::new_in(&self.builder);
    for statement in statements {
      body.push(statement);
    }
    oxc_ast::ast::BlockStatement::boxed(span, body, &self.builder)
  }

  pub fn block_statement(&self, span: Span, statements: Vec<Statement<'a>>) -> Statement<'a> {
    let mut body = ArenaVec::new_in(&self.builder);
    for statement in statements {
      body.push(statement);
    }
    Statement::new_block_statement(span, body, &self.builder)
  }

  /// The `else` counterpart of a branch's statements: a branch that is
  /// a single `if` stays an `if`, so chains print as `else if` rather
  /// than `else { if … }`; anything else keeps its block. A single
  /// statement carries no hoisted declarations (those would precede
  /// the `if` in the branch sink), so unwrapping cannot change which
  /// scope a declaration lands in.
  pub fn else_statement(&self, span: Span, mut statements: Vec<Statement<'a>>) -> Statement<'a> {
    if let [Statement::IfStatement(_)] = statements.as_slice() {
      return statements
        .pop()
        .expect("else_statement unwraps a verified single statement");
    }
    self.block_statement(span, statements)
  }

  pub fn function_body_boxed(
    &self,
    span: Span,
    statements: Vec<Statement<'a>>,
  ) -> oxc_allocator::ArenaBox<'a, FunctionBody<'a>> {
    let mut body = ArenaVec::new_in(&self.builder);
    for statement in statements {
      body.push(statement);
    }
    FunctionBody::boxed(span, ArenaVec::new_in(&self.builder), body, &self.builder)
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per statement kind, the assignment arm included"
  )]
  pub fn lower_statement_into(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    stmt: &HirStatement,
    sink: &mut Vec<Statement<'a>>,
  ) {
    match stmt {
      HirStatement::LocalFn { name, definition } => {
        let (name, definition) = (name.clone(), *definition);
        self.emit_local_fn(&name, definition, body, map, sink);
      },
      HirStatement::Let {
        pattern,
        init,
        else_block,
        ..
      } => {
        let (pattern, init, else_block) = (*pattern, *init, *else_block);
        self.lower_let_into(pattern, init, else_block, body, map, sink);
      },
      HirStatement::Assign {
        target,
        operator,
        value,
      } => {
        let (target, operator, value) = (*target, *operator, *value);
        let span = span_of(map.expr_range(target));
        // The right-hand side lowers into a private sink. When it
        // emitted statements (a `match`, an `if`, a block), those
        // statements must run after the target reference — and, for
        // a compound or indexed assignment, after the target's
        // object/index/old value are captured — otherwise the
        // right-hand side's mutations leak into the target the
        // final statement reads (`xs[i] = match … { i = 2; … }`
        // wrote through the new `i`). Statement-free right-hand
        // sides keep the existing single-statement emission.
        let mut value_sink: Vec<Statement<'a>> = Vec::new();
        let rhs = self.lower_expr(body, map, value, &mut value_sink);
        // Value semantics (ADR-0006): a plain `b = a` of a
        // collection read from an existing binding/member copies.
        let rhs = if operator.is_none() {
          self.maybe_clone_collection(body, span, value, rhs)
        } else {
          rhs
        };
        let temp_name = |expr: &Expression<'a>| match expr {
          Expression::Identifier(reference) => reference.name.as_str().to_owned(),
          _ => unreachable!("capture_expr_temp returns an identifier"),
        };
        let force_temp = |emitter: &mut Self, id: ExprId, sink: &mut Vec<Statement<'a>>| {
          let mut private: Vec<Statement<'a>> = Vec::new();
          let expr = emitter.lower_expr(body, map, id, &mut private);
          sink.append(&mut private);
          let id_span = span_of(map.expr_range(id));
          emitter.capture_expr_temp(id_span, expr, sink)
        };
        let finish = |emitter: &Self,
                      sink: &mut Vec<Statement<'a>>,
                      target_expr: AssignmentTarget<'a>,
                      old: Option<Expression<'a>>,
                      rhs: Expression<'a>| {
          // With a captured old value the stored value is
          // `old <op> rhs` under a plain assignment; using the
          // compound operator too would add the current target
          // value a second time.
          let (value, assign_op) = match (operator, old) {
            (Some(op), Some(old)) => (
              Expression::new_binary_expression(
                span,
                old,
                binary_operator(op),
                rhs,
                &emitter.builder,
              ),
              AssignmentOperator::Assign,
            ),
            _ => (rhs, assignment_operator(operator)),
          };
          sink.push(emitter.expr_statement(
            span,
            Expression::new_assignment_expression(
              span,
              assign_op,
              target_expr,
              value,
              &emitter.builder,
            ),
          ));
        };
        // A store through `r.get().field` / `r.get()[i]` is not a
        // pure read: suppress the `Ref.get()` peephole while the
        // target lowers, keeping the cloning `get()` lowering.
        let _ref_get_peephole_suppression = crate::expr::RefGetPeepholeSuppression::new();
        match body.expr(target).clone() {
          Expr::Index { object, index } if !value_sink.is_empty() => {
            let object_temp = force_temp(self, object, sink);
            let object_name = temp_name(&object_temp);
            let index_temp = force_temp(self, index, sink);
            let index_name = temp_name(&index_temp);
            let target_expr = self.assignment_target(
              span,
              Expression::new_computed_member_expression(
                span,
                self.ident_expr(span, &object_name),
                self.ident_expr(span, &index_name),
                false,
                &self.builder,
              ),
            );
            let old = operator.map(|_| {
              let current = Expression::new_computed_member_expression(
                span,
                self.ident_expr(span, &object_name),
                self.ident_expr(span, &index_name),
                false,
                &self.builder,
              );
              self.capture_expr_temp(span, current, sink)
            });
            sink.append(&mut value_sink);
            finish(self, sink, target_expr, old, rhs);
          },
          Expr::Member { object, name } if !value_sink.is_empty() => {
            let object_temp = force_temp(self, object, sink);
            let object_name = temp_name(&object_temp);
            let target_expr = self.assignment_target(
              span,
              self.member_expr(span, self.ident_expr(span, &object_name), &name),
            );
            let old = operator.map(|_| {
              let current = self.member_expr(span, self.ident_expr(span, &object_name), &name);
              self.capture_expr_temp(span, current, sink)
            });
            sink.append(&mut value_sink);
            finish(self, sink, target_expr, old, rhs);
          },
          Expr::Name(name) if !value_sink.is_empty() && operator.is_some() => {
            let js = self.lookup(&name);
            let old = self.capture_expr_temp(span, self.ident_expr(span, &js), sink);
            sink.append(&mut value_sink);
            finish(
              self,
              sink,
              self.assignment_target(span, self.ident_expr(span, &js)),
              Some(old),
              rhs,
            );
          },
          _ => {
            let lowered_target = self.lower_assignment_target(span, target, body, map, sink);
            sink.append(&mut value_sink);
            finish(self, sink, lowered_target, None, rhs);
          },
        }
      },
      HirStatement::Expr(expr) => {
        let expr = *expr;
        self.lower_expr_statement_into(expr, body, map, sink);
      },
      HirStatement::Return(value) => {
        if self.tco.is_some()
          && let Some(value) = value
          && matches!(
            body.expr(*value),
            Expr::Call { .. }
              | Expr::Return(_)
              | Expr::If { .. }
              | Expr::Match { .. }
              | Expr::Block { .. }
              | Expr::Unsafe(_)
          )
        {
          self.emit_value_to(*value, ValueTarget::Return, body, map, sink);
        } else {
          let argument = value.map(|value| {
            let lowered = self.lower_expr(body, map, value, sink);
            self.maybe_clone_collection(body, span_of(map.expr_range(value)), value, lowered)
          });
          if value.is_some_and(|value| self.value_is_tail_resume(body, value)) {
            // `return resume(…)`: a tail resume, leaving the
            // clause with the marker the driver loop feeds back.
            self.emit_return_into(SPAN, argument, body, map, sink);
          } else {
            self.emit_exit_return_into(SPAN, argument, body, map, sink);
          }
        }
      },
      HirStatement::Break => {
        self.emit_exit_loop(SPAN, "break", sink);
      },
      HirStatement::Continue => {
        self.emit_exit_loop(SPAN, "continue", sink);
      },
      HirStatement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        let (pattern, iterable, loop_body) = (*pattern, iterable.clone(), *loop_body);
        self.lower_for_into(pattern, &iterable, loop_body, body, map, sink);
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let (condition, loop_body) = (*condition, *loop_body);
        self.lower_while_into(condition, loop_body, body, map, sink);
      },
      HirStatement::Unsupported { .. } => {
        sink.push(Statement::new_empty_statement(SPAN, &self.builder));
      },
    }
  }

  pub fn lower_expr_statement_into(
    &mut self,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    if self.emit_throw_for_never(body, map, id, sink) {
      return;
    }
    if self.is_never_statement_expr(body, id) {
      self.lower_expr(body, map, id, sink);
      return;
    }
    let span = span_of(map.expr_range(id));
    match body.expr(id).clone() {
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        self.lower_if_statement(
          IfParts {
            condition,
            then_branch,
            else_branch,
            span,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Match { subject, arms } => {
        self.lower_match_into(
          MatchParts {
            id,
            subject,
            arms: &arms,
            target: ValueTarget::Discard,
            span,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Unsafe(block) => {
        self.push_inline_scope();
        self.emit_block_contents(body, map, block, sink, ValueTarget::Discard);
        self.pop_scope();
      },
      Expr::Block { .. } => {
        self.push_inline_scope();
        self.emit_block_contents(body, map, id, sink, ValueTarget::Discard);
        self.pop_scope();
      },
      Expr::Handle { expr, clauses } => {
        self.lower_handle_to(
          HandleParts {
            id,
            expr,
            clauses: &clauses,
            target: &ValueTarget::Discard,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Try(argument) => {
        self.lower_try(argument, span, body, map, sink);
      },
      Expr::Propagate(argument) => {
        self.lower_propagate(id, argument, span, body, map, sink);
      },
      Expr::Call { callee, args, .. } if self.intrinsic_calls.contains_key(&id.0) => {
        if let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()).cloned() {
          let _ = self.lower_intrinsic(
            IntrinsicParts {
              id,
              object,
              name: &name,
              args: &args,
              span,
            },
            body,
            map,
            sink,
          );
        }
      },
      _ => {
        let value = self.lower_expr(body, map, id, sink);
        sink.push(self.expr_statement(span, value));
      },
    }
  }

  /// The shallow-copy shape a collection value read at `id` needs
  /// on binding or plain assignment (value semantics, ADR-0006):
  /// only a name/member/index read (an existing value another
  /// binding may alias), never a fresh literal, `new`, or call —
  /// those are already unaliased. `None` for primitives and every
  /// other shape, keeping those paths zero-overhead.
  pub fn collection_clone_kind(&self, body: &Body, id: ExprId) -> Option<CollectionClone> {
    if self.nested_writes {
      return self.nested_write_clone_kind(body, id);
    }
    // `opt.unwrapOr(default)` / `res.unwrapOr(default)` returns the
    // payload itself, which may alias a caller's collection; a
    // binding of that result copies it like any other collection
    // read (ADR-0006). Only a call inference recorded as the
    // `unwrapOr` intrinsic counts: an unrecorded `.unwrapOr(…)`
    // member call (an ordinary/user method, or an error-rejected
    // receiver) does not return an intrinsic payload by this rule.
    // A nullable `Extern` receiver's `unwrapOr` is recorded as the
    // intrinsic (ADR-0024's guard), so it keeps this treatment.
    let is_unwrap_or = self
      .intrinsic_calls
      .get(&id.0)
      .is_some_and(|call| call.kind == togi_types::IntrinsicCallKind::UnwrapOr);
    // A plain user-function call (`let b = id(a)`) may return its
    // argument (or a value aliasing it); binding the result copies
    // it so later mutation of the source cannot leak into `b`
    // (ADR-0006). Member calls (`JSON.stringify(x)`, methods) are
    // interop/fresh results and are left alone.
    let is_plain_call = matches!(
      body.expr(id),
      Expr::Call { callee, .. } if matches!(
        body.exprs.get(callee.index()),
        Some(Expr::Name(_))
      ) || matches!(
        body.exprs.get(callee.index()),
        // `Map::new()` / `Set::new()` are fresh built-ins, already
        // unaliased; every other path callee is a user function.
        Some(Expr::Path(segments))
          if !(segments.len() == 2
            && (segments[0] == "Map" || segments[0] == "Set")
            && segments[1] == "new")
      )
    );
    if !is_unwrap_or
      && !is_plain_call
      && !matches!(
        body.expr(id),
        Expr::Name(_) | Expr::Member { .. } | Expr::Index { .. }
      )
    {
      return None;
    }
    // A constructor call builds a fresh record/struct value, so it
    // is already unaliased (like a fresh literal); only a plain
    // function call may return an existing record.
    let is_ctor_call = matches!(
      body.expr(id),
      Expr::Call { callee, .. } if self.ctor_of_expr(*callee).is_some()
    );
    match self.expr_types.get(&id.0)?.data() {
      togi_types::TypeData::Array(_) => Some(CollectionClone::Array),
      togi_types::TypeData::Map(..) => Some(CollectionClone::Map),
      togi_types::TypeData::Set(_) => Some(CollectionClone::Set),
      _ if !is_ctor_call && self.type_is_plain_object_record(self.expr_types.get(&id.0)?) =>
        Some(CollectionClone::Record),
      _ => None,
    }
  }

  /// Whether `ty` is a plain-object record value at runtime: an
  /// anonymous record type, or a struct declaration in
  /// [`Self::plain_object_nominals`] (every struct except a one-field
  /// newtype, whose runtime value is its payload, not an object).
  /// Enums (unit variants are strings), core nominals (`Option`,
  /// `Result`, `Ref`), and extern values are not record-copied.
  pub fn type_is_plain_object_record(&self, ty: &togi_types::Type) -> bool {
    match ty.data() {
      togi_types::TypeData::Record { .. } => true,
      togi_types::TypeData::Nominal { decl, .. } => self
        .plain_object_nominals
        .contains(&(decl.module.clone(), decl.name.clone())),
      _ => false,
    }
  }

  /// Loads the plain-object struct declarations among the nominal
  /// types in the current body (the `load_eq_shapes` walk, without
  /// the `Eq` restriction): a `struct` whose runtime value is an
  /// object, i.e. not a one-field newtype. Also resolves this
  /// module's written type references to their declaration outcomes
  /// ([`Self::written_ref_kinds`]); unresolvable names stay absent,
  /// conservatively not copied at the written-type fallback.
  pub fn load_plain_object_nominals(&mut self, db: &dyn togi_db::Db) {
    use std::collections::{BTreeMap, BTreeSet};

    self.plain_object_nominals = BTreeSet::new();
    self.copy_shapes = BTreeMap::new();
    self.written_ref_kinds = BTreeMap::new();
    let mut queue: Vec<togi_types::DeclKey> = Vec::new();
    for ty in self.expr_types.values() {
      crate::derive::collect_nominals(ty, &mut queue, 0);
    }
    for ty in &self.body_param_types {
      crate::derive::collect_nominals(ty, &mut queue, 0);
    }
    // This module's own plain-object structs are classified too, so
    // a written same-module name resolves by identity even when the
    // nominal never appears in an expression type (handler-clause
    // parameters carry no resolved type at their seam). Every written
    // reference form this module can name — local declarations,
    // import locals, and namespace members — is likewise resolved
    // through imports/aliases/qualified paths to its declaration
    // identity (`written_ref_kinds`, with the traced declaration also
    // queued here): an imported or aliased plain-object struct copies
    // at the written-type fallback, a newtype/enum or an unresolvable
    // name does not.
    if let Some(file) = togi_db::package_file(db, self.package, self.from_path.clone()) {
      let tree = togi_hir::module_item_tree(db, file);
      let mut candidates: Vec<Vec<String>> = Vec::new();
      for item in &tree.items {
        match item {
          togi_hir::Item::Struct(item) => {
            if !(item.fields.len() == 1 && item.fields[0].name.is_none()) {
              queue.push(togi_types::DeclKey::new(
                self.from_path.clone(),
                item.name.clone(),
              ));
            }
            candidates.push(vec![item.name.clone()]);
          },
          togi_hir::Item::Enum(item) => candidates.push(vec![item.name.clone()]),
          togi_hir::Item::TypeAlias(item) => candidates.push(vec![item.name.clone()]),
          togi_hir::Item::Import(item) =>
            for binding in &item.bindings {
              expand_import_binding_candidates(
                db,
                self.package,
                &self.from_path,
                item,
                binding,
                &mut candidates,
              );
            },
          _ => {},
        }
      }
      for segments in candidates {
        let (kind, decl) =
          written_type_outcome(db, self.package, file, &segments, &mut BTreeSet::new());
        if let Some(decl) = decl {
          queue.push(decl);
        }
        if let Some(kind) = kind {
          self.written_ref_kinds.insert(segments.join("."), kind);
        }
      }
    }
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    while let Some(decl) = queue.pop() {
      if decl.module == "core" || !seen.insert((decl.module.clone(), decl.name.clone())) {
        continue;
      }
      let Some(file) = togi_db::package_file(db, self.package, decl.module.clone()) else {
        continue;
      };
      let tree = togi_hir::module_item_tree(db, file);
      let struct_item = tree.items.iter().find_map(|item| match item {
        togi_hir::Item::Struct(item) if item.name == decl.name => Some(item.clone()),
        _ => None,
      });
      let Some(item) = struct_item else {
        continue;
      };
      let is_plain_struct = !(item.fields.len() == 1 && item.fields[0].name.is_none());
      if is_plain_struct {
        self
          .plain_object_nominals
          .insert((decl.module.clone(), decl.name.clone()));
      }
      // Deep value-semantics copies (issue #1) read nested field
      // types from the declaration, transitively: queue every
      // nominal the fields mention so nested shapes load too.
      let fields = togi_types::struct_fields(db, self.package, file, item.id);
      let mut nested: Vec<togi_types::DeclKey> = Vec::new();
      for field in &fields.fields {
        crate::derive::collect_nominals(&field.ty, &mut nested, 0);
      }
      queue.extend(nested);
      self
        .copy_shapes
        .insert((decl.module.clone(), decl.name), CopyShape {
          generic_params: item.generic_params,
          fields: fields
            .fields
            .iter()
            .map(|field| (field.name.clone().unwrap_or_default(), field.ty.clone()))
            .collect(),
        });
    }
  }

  /// Emits the shallow copy for [`CollectionClone`]: `[...xs]` for
  /// an `Array`, `new Map(xs)` / `new Set(xs)` for `Map`/`Set`, and
  /// `{...r}` for a record.
  pub fn clone_collection(
    &self,
    span: Span,
    kind: CollectionClone,
    value: Expression<'a>,
  ) -> Expression<'a> {
    match kind {
      CollectionClone::Record => {
        let mut properties = ArenaVec::new_in(&self.builder);
        properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
          span,
          value,
          &self.builder,
        )));
        Expression::new_object_expression(span, properties, &self.builder)
      },
      CollectionClone::Array => {
        let mut elements = ArenaVec::new_in(&self.builder);
        elements.push(ArrayExpressionElement::new_spread_element(
          span,
          value,
          &self.builder,
        ));
        Expression::new_array_expression(span, elements, &self.builder)
      },
      CollectionClone::Map | CollectionClone::Set => {
        let ctor = match kind {
          CollectionClone::Map => "Map",
          CollectionClone::Set => "Set",
          CollectionClone::Array | CollectionClone::Record => {
            unreachable!("array and record handled above")
          },
        };
        let mut arguments = ArenaVec::new_in(&self.builder);
        arguments.push(Argument::from(value));
        Expression::new_new_expression(
          span,
          self.ident_expr(span, ctor),
          None,
          arguments,
          &self.builder,
        )
      },
    }
  }

  /// A collision-free temporary name for deep-clone arrow
  /// parameters (`_togi_dc`, `_togi_dc$`, …): reusing one name at
  /// every nesting level is sound because each nested arrow's
  /// parameter shadows the outer one exactly where its own base
  /// value is in scope.
  fn deep_clone_temp_name(&self) -> String {
    let mut attempt = 0_u32;
    loop {
      let candidate = format!("_togi_dc{}", "$".repeat(attempt as usize));
      if !self.all_user_names.contains(&candidate) {
        return candidate;
      }
      attempt += 1;
    }
  }

  /// A collision-free deep-clone temporary with a role suffix
  /// (`_togi_dc_src`, `_togi_dc_out`, `_togi_dc_elem`, …), distinct
  /// within one IIFE; nested IIFEs reuse the same names and shadow
  /// the outer ones only inside their own body.
  fn deep_clone_temp_name_with(&self, suffix: &str) -> String {
    let mut attempt = 0_u32;
    loop {
      let candidate = format!("_togi_dc{suffix}{}", "$".repeat(attempt as usize));
      if !self.all_user_names.contains(&candidate) {
        return candidate;
      }
      attempt += 1;
    }
  }

  /// Single-pass IIFE-loop deep clone for a nested `Map`/`Set`:
  /// `((src) => { const out = new Map(); for (const elem of src)
  /// out.set(elem[0], deep(elem[1])); return out; })(base())`.
  /// One iteration, no spread array and no `[key, value]` pair
  /// arrays; map keys stay verbatim (`elem[0]` untouched). The base
  /// access path is passed through the IIFE argument, so a
  /// non-identifier base evaluates exactly once.
  fn deep_map_set_clone(
    &self,
    span: Span,
    base: &dyn Fn() -> Expression<'a>,
    kind: CollectionClone,
    make_insert: &dyn Fn(&str, &str) -> Expression<'a>,
  ) -> Expression<'a> {
    let ctor = match kind {
      CollectionClone::Map => "Map",
      CollectionClone::Set => "Set",
      CollectionClone::Array | CollectionClone::Record => {
        unreachable!("deep_map_set_clone is only for Map/Set")
      },
    };
    let src = self.deep_clone_temp_name_with("_src");
    let out = self.deep_clone_temp_name_with("_out");
    let elem = self.deep_clone_temp_name_with("_elem");
    let insert = make_insert(&elem, &out);
    let empty = Expression::new_new_expression(
      span,
      self.ident_expr(span, ctor),
      None,
      ArenaVec::new_in(&self.builder),
      &self.builder,
    );
    let left = ForStatementLeft::VariableDeclaration(self.variable_declaration_boxed(
      span,
      VariableDeclarationKind::Const,
      &elem,
      None,
    ));
    let for_of = Statement::new_for_of_statement(
      span,
      false,
      left,
      self.ident_expr(span, &src),
      self.block_statement(span, vec![self.expr_statement(span, insert)]),
      &self.builder,
    );
    let body = self.function_body_boxed(span, vec![
      self.variable_statement(span, VariableDeclarationKind::Const, &out, Some(empty)),
      for_of,
      Statement::new_return_statement(span, Some(self.ident_expr(span, &out)), &self.builder),
    ]);
    let formal = self.formal_params(&[src], &[], span);
    let arrow = Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::FunctionBody(body),
      &self.builder,
    );
    self.call_expr(span, arrow, vec![base()])
  }

  fn deep_arrow(&self, span: Span, param: &str, body: Expression<'a>) -> Expression<'a> {
    let formal = self.formal_params(&[param.to_owned()], &[], span);
    Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::from(body),
      &self.builder,
    )
  }

  fn index_expr(&self, span: Span, base: Expression<'a>, index: usize) -> Expression<'a> {
    Expression::new_computed_member_expression(
      span,
      base,
      self.lower_number(span, &index.to_string()),
      false,
      &self.builder,
    )
  }

  /// Whether a value of type `ty` carries mutable nested containers
  /// a value-semantics copy must not share with its source: a native
  /// collection, a record, a tuple (a JavaScript array at runtime),
  /// or a nominal whose shape is a plain struct / collection-wrapping
  /// newtype. `JsArray`/`JsMap` extern references, `Option`/`Result`
  /// payloads (their extraction sites copy instead), enums and
  /// primitives are never nested-copyable.
  pub(crate) fn is_copyable_type(&self, ty: &togi_types::Type, depth: usize) -> bool {
    use togi_types::TypeData;

    if depth > 32 {
      return false;
    }
    match ty.data() {
      TypeData::Array(_)
      | TypeData::Map(..)
      | TypeData::Set(_)
      | TypeData::Record { .. }
      | TypeData::Tuple(_) => true,
      TypeData::Nominal { decl, args, .. } => {
        if self.nested_writes
          && let Some(payload) = plain_option_payload(ty)
        {
          return self.is_copyable_type(&payload, depth + 1);
        }
        if decl.module == "core" {
          return matches!(decl.name.as_str(), "Array" | "Map" | "Set");
        }
        if self
          .plain_object_nominals
          .contains(&(decl.module.clone(), decl.name.clone()))
        {
          return true;
        }
        match self
          .copy_shapes
          .get(&(decl.module.clone(), decl.name.clone()))
        {
          Some(shape) if shape.fields.len() == 1 && shape.fields[0].0.is_empty() => {
            let payload = crate::derive::substitute_type_params(
              &shape.fields[0].1,
              &shape.generic_params,
              args,
              0,
            );
            self.is_copyable_type(&payload, depth + 1)
          },
          Some(_) => true,
          None => false,
        }
      },
      _ => false,
    }
  }

  /// Whether `ty` has a copyable container nested below its top
  /// level, i.e. a shallow copy would still share a mutable nested
  /// value with the source.
  fn has_nested_copyable(&self, ty: &togi_types::Type, depth: usize) -> bool {
    use togi_types::TypeData;

    if depth > 32 {
      return false;
    }
    match ty.data() {
      TypeData::Array(elem) | TypeData::Set(elem) => self.is_copyable_type(elem, depth + 1),
      TypeData::Map(_, value) => self.is_copyable_type(value, depth + 1),
      TypeData::Record { fields, .. } => fields
        .iter()
        .any(|(_, field_ty)| self.is_copyable_type(field_ty, depth + 1)),
      TypeData::Tuple(elems) => elems
        .iter()
        .any(|elem| self.is_copyable_type(elem, depth + 1)),
      TypeData::Nominal { decl, args, .. } => {
        if self.nested_writes
          && let Some(payload) = plain_option_payload(ty)
        {
          return self.is_copyable_type(&payload, depth + 1);
        }
        if decl.module == "core" {
          return match decl.name.as_str() {
            "Array" | "Set" => args
              .first()
              .is_some_and(|arg| self.is_copyable_type(arg, depth + 1)),
            "Map" => args
              .get(1)
              .is_some_and(|arg| self.is_copyable_type(arg, depth + 1)),
            _ => false,
          };
        }
        self
          .copy_shapes
          .get(&(decl.module.clone(), decl.name.clone()))
          .is_some_and(|shape| {
            shape.fields.iter().any(|(_, field_ty)| {
              let field_ty =
                crate::derive::substitute_type_params(field_ty, &shape.generic_params, args, 0);
              self.is_copyable_type(&field_ty, depth + 1)
            })
          })
      },
      _ => false,
    }
  }

  /// The deep-copy expression for a value of type `ty` reachable
  /// through `base` (a factory rebuilding the pure access path to
  /// the value): nested arrays map, sets/maps rebuild with deepened
  /// values, records/structs spread with deepened fields, tuples
  /// rebuild elementwise, and a newtype forwards to its payload.
  /// Anything not deep-copyable passes through `base()` untouched.
  #[allow(clippy::too_many_lines, reason = "one arm per nested container shape")]
  fn deep_clone_expr(
    &self,
    span: Span,
    ty: &togi_types::Type,
    base: &dyn Fn() -> Expression<'a>,
    depth: usize,
  ) -> Expression<'a> {
    use togi_types::TypeData;

    if depth > 32 {
      return self
        .clone_kind_of_type(ty)
        .map_or_else(base, |kind| self.clone_collection(span, kind, base()));
    }
    match ty.data() {
      TypeData::Array(elem) =>
        if self.is_copyable_type(elem, depth + 1) {
          let param = self.deep_clone_temp_name();
          let body = self.deep_clone_expr(span, elem, &|| self.ident_expr(span, &param), depth + 1);
          let arrow = self.deep_arrow(span, &param, body);
          self.call_expr(span, self.member_expr(span, base(), "map"), vec![arrow])
        } else {
          self.clone_collection(span, CollectionClone::Array, base())
        },
      TypeData::Set(elem) =>
        if self.is_copyable_type(elem, depth + 1) {
          let elem_ty = (**elem).clone();
          self.deep_map_set_clone(span, base, CollectionClone::Set, &|elem_name, out_name| {
            let body = self.deep_clone_expr(
              span,
              &elem_ty,
              &|| self.ident_expr(span, elem_name),
              depth + 1,
            );
            self.call_expr(
              span,
              self.member_expr(span, self.ident_expr(span, out_name), "add"),
              vec![body],
            )
          })
        } else {
          self.clone_collection(span, CollectionClone::Set, base())
        },
      TypeData::Map(_, value) =>
        if self.is_copyable_type(value, depth + 1) {
          let value_ty = (**value).clone();
          self.deep_map_set_clone(span, base, CollectionClone::Map, &|elem_name, out_name| {
            let deep_value = self.deep_clone_expr(
              span,
              &value_ty,
              &|| self.index_expr(span, self.ident_expr(span, elem_name), 1),
              depth + 1,
            );
            let key = self.index_expr(span, self.ident_expr(span, elem_name), 0);
            self.call_expr(
              span,
              self.member_expr(span, self.ident_expr(span, out_name), "set"),
              vec![key, deep_value],
            )
          })
        } else {
          self.clone_collection(span, CollectionClone::Map, base())
        },
      TypeData::Record { fields, .. } => {
        let fields: Vec<(String, togi_types::Type)> = fields.clone();
        self.deep_record_object(span, &fields, base, depth)
      },
      TypeData::Tuple(elems) => {
        if elems
          .iter()
          .any(|elem| self.is_copyable_type(elem, depth + 1))
        {
          let mut elements = ArenaVec::new_in(&self.builder);
          for (index, elem) in elems.iter().enumerate() {
            let value = self.deep_clone_expr(
              span,
              elem,
              &|| self.index_expr(span, base(), index),
              depth + 1,
            );
            elements.push(value.into());
          }
          Expression::new_array_expression(span, elements, &self.builder)
        } else {
          self.clone_collection(span, CollectionClone::Array, base())
        }
      },
      TypeData::Nominal { decl, args, .. } => {
        if self.nested_writes
          && let Some(payload) = plain_option_payload(ty)
          && self.is_copyable_type(&payload, depth + 1)
        {
          return self.none_guarded(
            span,
            base(),
            self.deep_clone_expr(span, &payload, base, depth + 1),
            base(),
          );
        }
        if decl.module == "core" {
          return match decl.name.as_str() {
            "Array" if let Some(elem) = args.first() => self.deep_clone_expr(
              span,
              &togi_types::Type::array(elem.clone()),
              base,
              depth + 1,
            ),
            "Set" if let Some(elem) = args.first() =>
              self.deep_clone_expr(span, &togi_types::Type::set(elem.clone()), base, depth + 1),
            "Map" if args.len() > 1 => self.deep_clone_expr(
              span,
              &togi_types::Type::map(args[0].clone(), args[1].clone()),
              base,
              depth + 1,
            ),
            _ => base(),
          };
        }
        match self
          .copy_shapes
          .get(&(decl.module.clone(), decl.name.clone()))
          .cloned()
        {
          Some(shape) if shape.fields.len() == 1 && shape.fields[0].0.is_empty() => {
            let payload = crate::derive::substitute_type_params(
              &shape.fields[0].1,
              &shape.generic_params,
              args,
              0,
            );
            if self.is_copyable_type(&payload, depth + 1) {
              self.deep_clone_expr(span, &payload, base, depth + 1)
            } else {
              base()
            }
          },
          Some(shape) => {
            let fields: Vec<(String, togi_types::Type)> = shape
              .fields
              .iter()
              .filter(|(name, _)| !name.is_empty())
              .map(|(name, field_ty)| {
                (
                  name.clone(),
                  crate::derive::substitute_type_params(field_ty, &shape.generic_params, args, 0),
                )
              })
              .collect();
            self.deep_record_object(span, &fields, base, depth)
          },
          None => base(),
        }
      },
      _ => base(),
    }
  }

  /// `{...base, field: deep(base.field), …}` for the copyable fields
  /// of a record/struct value reachable through `base`; a plain
  /// spread when no field needs deepening.
  fn deep_record_object(
    &self,
    span: Span,
    fields: &[(String, togi_types::Type)],
    base: &dyn Fn() -> Expression<'a>,
    depth: usize,
  ) -> Expression<'a> {
    let deepened: Vec<&(String, togi_types::Type)> = fields
      .iter()
      .filter(|(_, field_ty)| self.is_copyable_type(field_ty, depth + 1))
      .collect();
    if deepened.is_empty() {
      return self.clone_collection(span, CollectionClone::Record, base());
    }
    let mut properties = ArenaVec::new_in(&self.builder);
    properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
      span,
      base(),
      &self.builder,
    )));
    for (name, field_ty) in deepened {
      let value = self.deep_clone_expr(
        span,
        field_ty,
        &|| self.field_expr(span, base(), name),
        depth + 1,
      );
      properties.push(self.field_property(span, name, value));
    }
    Expression::new_object_expression(span, properties, &self.builder)
  }

  /// The type-directed deep copy for a value already decided to copy
  /// at the shallow level (`kind`): nested mutable containers are
  /// rebuilt so the copy shares none with its source. `ty` is the
  /// value's type when known; an absent or unrecognized type falls
  /// back to the shallow [`Self::clone_collection`]. A non-identifier
  /// `value` is evaluated exactly once, as the argument of an
  /// immediately-invoked arrow the deep expression reads fields,
  /// indices and elements from.
  pub fn clone_value_typed(
    &self,
    span: Span,
    ty: Option<&togi_types::Type>,
    kind: CollectionClone,
    value: Expression<'a>,
  ) -> Expression<'a> {
    let Some(ty) = ty.filter(|ty| self.is_copyable_type(ty, 0)) else {
      return self.clone_collection(span, kind, value);
    };
    if !self.has_nested_copyable(ty, 0) {
      return self.clone_collection(span, kind, value);
    }
    if let Expression::Identifier(reference) = &value {
      let name = reference.name.as_str().to_owned();
      return self.deep_clone_expr(span, ty, &|| self.ident_expr(span, &name), 0);
    }
    let param = self.deep_clone_temp_name();
    let body = self.deep_clone_expr(span, ty, &|| self.ident_expr(span, &param), 0);
    let arrow = self.deep_arrow(span, &param, body);
    self.call_expr(span, arrow, vec![value])
  }

  /// Applies [`Self::collection_clone_kind`] to an already-lowered
  /// value: clones when `id` reads an existing collection value,
  /// passes through otherwise.
  pub fn maybe_clone_collection(
    &self,
    body: &Body,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    match self.collection_clone_kind(body, id) {
      Some(kind) => {
        let ty = self.expr_types.get(&id.0);
        self.clone_value_typed(span, ty, kind, value)
      },
      None => value,
    }
  }

  pub fn lower_let_into(
    &mut self,
    pattern: PatternId,
    init: ExprId,
    else_block: Option<ExprId>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let pattern_span = span_of(map.pattern_range(pattern));
    let init_span = span_of(map.expr_range(init));
    match body.pattern(pattern).clone() {
      Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable }
        if name != "_" && !self.pattern_is_ctor(pattern) =>
      {
        let kind = if mutable {
          VariableDeclarationKind::Let
        } else {
          VariableDeclarationKind::Const
        };
        if self.is_pure(body, init, 0) {
          // Value semantics (ADR-0006): `let b = a` of a collection
          // read from an existing binding/member copies, so later
          // mutation of `a` cannot leak into `b`. Fresh literals
          // and primitives pass through untouched.
          let value = self.lower_expr(body, map, init, sink);
          let value = self.maybe_clone_collection(body, init_span, init, value);
          let js = self.bind_let_here(&name);
          sink.push(self.variable_statement(pattern_span, kind, &js, Some(value)));
        } else if self.direct_match_let_target(body, init, &name) {
          // A reserved name needs a fresh pre-binding temporary.
          let temp = self.let_temp_name(&name);
          sink.push(self.declare_temp(init_span, &temp));
          self.assign_expr_to(init, &temp, body, map, sink);
          let js = self.bind_let_here(&name);
          if js != temp {
            let value = self.ident_expr(init_span, &temp);
            let value = self.maybe_clone_collection(body, init_span, init, value);
            sink.push(self.variable_statement(pattern_span, kind, &js, Some(value)));
          } else if let Some(clone_kind) = self.collection_clone_kind(body, init) {
            // The temp already carries the binding's name: copy the
            // (possibly aliasing) result in place.
            let ty = self.expr_types.get(&init.0);
            let cloned =
              self.clone_value_typed(init_span, ty, clone_kind, self.ident_expr(init_span, &temp));
            sink.push(self.assign_to(init_span, &temp, cloned));
          }
        } else {
          let temp = self.fresh_temp();
          sink.push(self.declare_temp(init_span, &temp));
          self.assign_expr_to(init, &temp, body, map, sink);
          let js = self.bind_let_here(&name);
          let value = self.ident_expr(init_span, &temp);
          let value = self.maybe_clone_collection(body, init_span, init, value);
          sink.push(self.variable_statement(pattern_span, kind, &js, Some(value)));
        }
      },
      Pattern::Bind { .. } | Pattern::Identifier { .. } | Pattern::Wildcard => {
        let value = self.lower_expr(body, map, init, sink);
        sink.push(self.expr_statement(init_span, value));
      },
      _ => {
        let subject = if self.is_simple_name(body, init)
          && let Some(Expr::Name(init_name)) = body.exprs.get(init.index())
        {
          self.lookup(init_name)
        } else {
          let subject = self.fresh_temp();
          if self.is_pure(body, init, 0) {
            let value = self.lower_expr(body, map, init, sink);
            sink.push(self.variable_statement(
              init_span,
              VariableDeclarationKind::Const,
              &subject,
              Some(value),
            ));
          } else {
            sink.push(self.declare_temp(init_span, &subject));
            self.assign_expr_to(init, &subject, body, map, sink);
          }
          subject
        };
        let saved_decode_temps = std::mem::take(&mut self.decode_temps);
        {
          let mut path = Vec::new();
          self.declare_decode_temps(body, map, pattern, &subject, &mut path, sink);
        }
        if let Some(else_id) = else_block
          && let Some(test) = self.pattern_test(body, map, pattern, &subject, &mut Vec::new(), 0)
        {
          let negated = Expression::new_unary_expression(
            pattern_span,
            UnaryOperator::LogicalNot,
            test,
            &self.builder,
          );
          let mut else_sink = Vec::new();
          self.push_scope();
          self.emit_block_contents(body, map, else_id, &mut else_sink, ValueTarget::Discard);
          self.pop_scope();
          sink.push(Statement::new_if_statement(
            pattern_span,
            negated,
            self.block_statement(pattern_span, else_sink),
            None,
            &self.builder,
          ));
        }
        let mut path = Vec::new();
        self.emit_pattern_bindings(body, map, pattern, &subject, &mut path, sink);
        self.decode_temps = saved_decode_temps;
      },
    }
  }
}
