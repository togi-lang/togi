use std::{collections::BTreeSet, fmt::Write as _, path::PathBuf};

use oxc_allocator::ArenaVec;
use oxc_ast::{
  ast::{
    AssignmentOperator,
    AssignmentTarget,
    AssignmentTargetMaybeDefault,
    AssignmentTargetProperty,
    AssignmentTargetPropertyIdentifier,
    AssignmentTargetPropertyProperty,
    AssignmentTargetRest,
    BinaryOperator,
    BindingPattern,
    Declaration,
    Directive,
    ExportSpecifier,
    Expression,
    FormalParameter,
    FormalParameterKind,
    FormalParameters,
    FunctionType,
    ImportDeclarationSpecifier,
    ImportOrExportKind,
    LogicalOperator,
    ModuleDeclaration,
    ModuleExportName,
    ObjectAssignmentTarget,
    PropertyKey,
    Statement,
    StringLiteral,
  },
  builder::AstBuilder,
};
use oxc_codegen::{Codegen, CodegenOptions, IndentChar};
use oxc_span::{SourceType, Span};
use togi_db::Db;
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  CallArg,
  Expr,
  ExprId,
  ForIterable,
  HandlerClause,
  IfCondition,
  Item,
  ModuleItemTreeSourceMap,
  Statement as HirStatement,
};
use togi_syntax::TextRange;

use crate::{
  EmitOutput,
  analysis::body_contains_await,
  contracts::return_refinements,
  emitter::{Emitter, is_valid_ident, span_of},
  exports::relative_method_specifier,
  tco::TcoCtx,
};

/// Prints the lowered statements as a module: oxc codegen with a source
/// map naming the package-relative `.tg` path, plus the
/// `sourceMappingURL` comment for the `<stem>.js.map` written beside the
/// JavaScript (so Node's `--enable-source-maps` finds it anywhere).
pub fn print_program<'a>(
  builder: &AstBuilder<'a>,
  directives: Vec<Directive<'a>>,
  statements: Vec<Statement<'a>>,
  source_text: &'a str,
  source_len: usize,
  source_path: &str,
  jsx_preserved: bool,
) -> EmitOutput {
  let mut directive_vec = ArenaVec::new_in(builder);
  for directive in directives {
    directive_vec.push(directive);
  }
  let mut body = ArenaVec::new_in(builder);
  for statement in statements {
    body.push(statement);
  }
  let program = oxc_ast::ast::Program::new(
    Span::new(0, u32::try_from(source_len).unwrap_or(u32::MAX)),
    SourceType::mjs(),
    source_text,
    ArenaVec::new_in(builder),
    None,
    directive_vec,
    body,
    builder,
  );
  let options = CodegenOptions {
    single_quote: true,
    indent_char: IndentChar::Space,
    indent_width: 2,
    source_map_path: Some(PathBuf::from(source_path)),
    ..CodegenOptions::default()
  };
  let output = Codegen::new().with_options(options).build(&program);
  let stem = PathBuf::from(source_path)
    .file_stem()
    .and_then(|stem| stem.to_str())
    .unwrap_or("main")
    .to_owned();
  let mut code = output.code;
  if !code.ends_with('\n') {
    code.push('\n');
  }
  code.push_str("//# sourceMappingURL=");
  code.push_str(&stem);
  code.push_str(if jsx_preserved {
    ".jsx.map\n"
  } else {
    ".js.map\n"
  });
  EmitOutput {
    code: Some(code),
    source_map: output.map.map(|map| map.to_json_string()),
    jsx_preserved,
  }
}

/// The string literal of a bare (`'…';`) or parenthesized
/// (`(…)`-wrapped) string-literal expression statement, unwrapping
/// any parentheses: a directive-prologue candidate under JavaScript
/// semantics.
fn string_literal_of<'s, 'a>(statement: &'s Statement<'a>) -> Option<&'s StringLiteral<'a>> {
  let Statement::ExpressionStatement(stmt) = statement else {
    return None;
  };
  unwrap_string_literal(&stmt.expression)
}

/// [`string_literal_of`]'s expression recursion, through any
/// parentheses layers.
fn unwrap_string_literal<'s, 'a>(expr: &'s Expression<'a>) -> Option<&'s StringLiteral<'a>> {
  match expr {
    Expression::StringLiteral(literal) => Some(literal),
    Expression::ParenthesizedExpression(paren) => unwrap_string_literal(&paren.expression),
    _ => None,
  }
}

/// The raw directive text for `value`: oxc prints a directive's raw
/// field verbatim between quotes, so the decoded value is escaped
/// for a single-quoted JavaScript string (`\`, `'`, line breaks and
/// other controls). Escapes are skipped by oxc's quote choice, and
/// a bare `"` inside single quotes is valid, so the printed form is
/// always a well-formed single-quoted directive.
fn escape_directive_raw(value: &str) -> String {
  let mut raw = String::with_capacity(value.len());
  for ch in value.chars() {
    match ch {
      '\\' => raw.push_str("\\\\"),
      '\'' => raw.push_str("\\'"),
      '\n' => raw.push_str("\\n"),
      '\r' => raw.push_str("\\r"),
      c if c.is_control() => {
        let _ = write!(raw, "\\u{:04x}", u32::from(c));
      },
      c => raw.push(c),
    }
  }
  raw
}

impl<'a> Emitter<'a> {
  /// Lifts the maximal leading run of string-literal expression
  /// statements out of `statements` (the lowered user statements, in
  /// source order) as oxc directives, preserving each literal's
  /// span so the source map still points at the source string.
  ///
  /// Printed as `Program.directives`, they precede every synthesized
  /// import and helper, as `'use client'`/`'use server'` require,
  /// and always emit bare: a leading string *statement* in the body
  /// is parenthesized by oxc precisely to keep it from being read
  /// as a directive. The run stops at the first statement that is
  /// not a string literal (an import or function included), so
  /// stray later strings keep their current emission.
  pub fn take_directive_prologue(&self, statements: &mut Vec<Statement<'a>>) -> Vec<Directive<'a>> {
    let count = statements
      .iter()
      .take_while(|statement| string_literal_of(statement).is_some())
      .count();
    let directives = statements[.. count]
      .iter()
      .map(|statement| {
        let literal = string_literal_of(statement)
          .expect("take_directive_prologue measured this prefix as string literals");
        // Codegen alloc'd the value from a Rust `String`, so it is
        // always valid `str` (never the wtf-8 `None` case).
        let value = literal
          .value
          .as_str()
          .expect("codegen-built string values are valid str");
        let raw = escape_directive_raw(value);
        Directive::new(
          literal.span,
          StringLiteral::new(literal.span, value, None, &self.builder),
          self.alloc(&raw),
          &self.builder,
        )
      })
      .collect();
    statements.drain(.. count);
    directives
  }

  pub fn formal_params(
    &self,
    js_names: &[String],
    ranges: &[TextRange],
    fallback: Span,
  ) -> oxc_allocator::ArenaBox<'a, FormalParameters<'a>> {
    let mut formal = ArenaVec::new_in(&self.builder);
    for (index, js_name) in js_names.iter().enumerate() {
      let param_span = ranges.get(index).copied().map_or(fallback, span_of);
      let pattern =
        BindingPattern::new_binding_identifier(param_span, self.ident(js_name), &self.builder);
      formal.push(FormalParameter::new_plain(fallback, pattern, &self.builder));
    }
    FormalParameters::boxed(
      fallback,
      FormalParameterKind::UniqueFormalParameters,
      formal,
      None,
      &self.builder,
    )
  }

  /// Whether `param` is props-shaped: a record destructuring pattern,
  /// an inline record annotation, or a nominal (struct) annotation.
  pub fn param_is_props_shaped(body: &Body, param: &togi_hir::Param) -> bool {
    if let Some(pattern) = param.pattern {
      return matches!(body.pattern(pattern), togi_hir::Pattern::Record { .. });
    }
    let Some(ty) = param.ty else { return false };
    match body.ty(ty) {
      togi_hir::Type::Record(_) => true,
      togi_hir::Type::Refined(inner) => match body.ty(*inner) {
        togi_hir::Type::Record(_) => true,
        togi_hir::Type::Reference { names, .. } => !matches!(
          names.last().map(String::as_str),
          Some(
            "String"
              | "Int"
              | "Bool"
              | "Boolean"
              | "Number"
              | "Float"
              | "BigInt"
              | "Char"
              | "Array"
              | "JsArray"
              | "Map"
              | "JsMap"
              | "Set"
              | "Promise"
              | "Option"
              | "Result"
              | "Jsx"
          )
        ),
        _ => false,
      },
      togi_hir::Type::Reference { names, .. } => !matches!(
        names.last().map(String::as_str),
        Some(
          "String"
            | "Int"
            | "Bool"
            | "Boolean"
            | "Number"
            | "Float"
            | "BigInt"
            | "Char"
            | "Array"
            | "JsArray"
            | "Map"
            | "JsMap"
            | "Set"
            | "Promise"
            | "Option"
            | "Result"
            | "Jsx"
        )
      ),
      _ => false,
    }
  }

  /// The collection shape of `param`'s type for the copy on entry
  /// (ADR-0006 value semantics): a native `Array`/`Map`/`Set`, an
  /// anonymous record type, or a plain-object struct nominal.
  ///
  /// Identity comes from `resolved_ty` — the lowered type inference
  /// assigned the parameter (top-level `param_types`, or a closure's
  /// `Function` parameter types) — never from the bare written name:
  /// a local one-field newtype or enum sharing its name with an
  /// imported struct must not copy, while a written alias
  /// (`type P = Point`) or qualified name (`shapes.Point`) resolves
  /// to the same declaration identity as the bare name. A nominal
  /// copies only when its exact `(module, name)` declaration is a
  /// plain-object struct in [`Self::plain_object_nominals`];
  /// one-field newtypes, enums and `Ref` are not in that set.
  ///
  /// When no resolved type is available at this seam (handler-clause
  /// parameters, whose types live on the operation signature), the
  /// written annotation is resolved through this module's imports,
  /// aliases and qualified paths to its declaration identity
  /// ([`Self::written_ref_kinds`], populated with origin tracking by
  /// `load_plain_object_nominals`): an imported, qualified
  /// (`shapes.Point`) or aliased (`type P = shapes.Point`) plain-object
  /// struct copies, a newtype/enum declaration does not, and an
  /// unresolvable written type conservatively does not copy.
  pub fn param_collection_kind(
    &self,
    body: &Body,
    param: &togi_hir::Param,
    resolved_ty: Option<&togi_types::Type>,
  ) -> Option<crate::stmt::CollectionClone> {
    use togi_types::TypeData;

    use crate::stmt::CollectionClone;

    fn reference_kind(
      emitter: &Emitter<'_>,
      names: &[String],
    ) -> Option<crate::stmt::CollectionClone> {
      match names {
        [name] if name == "Array" => return Some(crate::stmt::CollectionClone::Array),
        [name] if name == "Map" => return Some(crate::stmt::CollectionClone::Map),
        [name] if name == "Set" => return Some(crate::stmt::CollectionClone::Set),
        _ => {},
      }
      if let Some(kind) = emitter.written_ref_kinds.get(&names.join(".")) {
        return Some(*kind);
      }
      match names {
        [name]
          if emitter
            .plain_object_nominals
            .contains(&(emitter.from_path.clone(), name.clone())) =>
          Some(crate::stmt::CollectionClone::Record),
        _ => None,
      }
    }

    if let Some(ty) = resolved_ty {
      return match ty.data() {
        TypeData::Array(_) => Some(CollectionClone::Array),
        TypeData::Map(..) => Some(CollectionClone::Map),
        TypeData::Set(_) => Some(CollectionClone::Set),
        TypeData::Record { .. } => Some(CollectionClone::Record),
        TypeData::Nominal { decl, .. } =>
          if decl.module == "core" {
            match decl.name.as_str() {
              "Array" => Some(CollectionClone::Array),
              "Map" => Some(CollectionClone::Map),
              "Set" => Some(CollectionClone::Set),
              _ => None,
            }
          } else if self
            .plain_object_nominals
            .contains(&(decl.module.clone(), decl.name.clone()))
          {
            Some(CollectionClone::Record)
          } else {
            self.clone_kind_of_type(ty)
          },
        _ => self.clone_kind_of_type(ty),
      };
    }

    let ty_id = param.ty?;
    match body.ty(ty_id) {
      togi_hir::Type::Record(_) => Some(CollectionClone::Record),
      togi_hir::Type::Refined(inner) => match body.ty(*inner) {
        togi_hir::Type::Record(_) => Some(CollectionClone::Record),
        togi_hir::Type::Reference { names, .. } => reference_kind(self, names),
        _ => None,
      },
      togi_hir::Type::Reference { names, .. } => reference_kind(self, names),
      _ => None,
    }
  }

  /// The copy-on-entry statements for `params` (ADR-0006): a
  /// record/struct parameter is shallow-copied on entry
  /// unconditionally, while a collection parameter copies only when
  /// `mut`. The checker rejects every write through a plain parameter,
  /// so the copy of a plain record is no longer needed for soundness.
  /// Pattern parameters are skipped: their synthetic prologue
  /// destructures or binds the value itself. `resolved_tys`, when
  /// given, are the parameters' lowered types in declaration order
  /// (see [`Self::param_collection_kind`]). Call after the
  /// parameters are bound, so `lookup` finds their JS names.
  ///
  /// The copy shape for one parameter (see [`Self::param_entry_copies`]),
  /// before the `mut` gate: the typed shape if known, else — for an
  /// unannotated parameter whose lowered type carries no information
  /// (`Unknown`/`Var`/`Extern`, or no resolved type at all, as for
  /// handler-clause parameters) — the shape its body uses imply.
  pub fn param_entry_kind(
    &self,
    body: &Body,
    param: &togi_hir::Param,
    resolved_ty: Option<&togi_types::Type>,
    closure_body: Option<ExprId>,
  ) -> Option<crate::stmt::CollectionClone> {
    use togi_types::TypeData;

    let mut kind = self.param_collection_kind(body, param, resolved_ty);
    let uninformed = resolved_ty.is_none_or(|ty| {
      matches!(
        ty.data(),
        TypeData::Var(_) | TypeData::Unknown | TypeData::Extern
      )
    });
    if kind.is_none()
      && uninformed
      && param.ty.is_none()
      && let Some(root) = closure_body
    {
      kind = self.param_use_kind(body, root, &param.name);
    }
    kind
  }

  /// A null-guarded copy-on-entry assignment for the binding `js`:
  /// a nullish argument (from JavaScript, where the annotation is
  /// not enforced) passes through untouched — `{...undefined}` would
  /// silently turn it into `{}`, defeating the null checks such
  /// parameters are written against.
  pub fn entry_copy_statement(
    &self,
    span: Span,
    js: &str,
    ty: Option<&togi_types::Type>,
    kind: crate::stmt::CollectionClone,
  ) -> Statement<'a> {
    let cloned = self.clone_value_typed(span, ty, kind, self.ident_expr(span, js));
    let value = self.none_guarded(
      span,
      self.ident_expr(span, js),
      cloned,
      self.ident_expr(span, js),
    );
    self.assign_to(span, js, value)
  }

  /// `probe != null ? present : absent`.
  pub fn none_guarded(
    &self,
    span: Span,
    probe: Expression<'a>,
    present: Expression<'a>,
    absent: Expression<'a>,
  ) -> Expression<'a> {
    let not_null = Expression::new_binary_expression(
      span,
      probe,
      BinaryOperator::Inequality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    );
    Expression::new_conditional_expression(span, not_null, present, absent, &self.builder)
  }

  /// The leaf bindings of a parameter pattern, in source order, as
  /// `(pattern, name, mutable)` — the leaves a formal destructuring
  /// pattern binds directly (see [`Self::param_entry_copies`]).
  pub fn param_pattern_leaves(
    &self,
    body: &Body,
    pattern: togi_hir::PatternId,
    out: &mut Vec<(togi_hir::PatternId, String, bool)>,
    depth: usize,
  ) {
    if depth > 512 {
      return;
    }
    match body.pattern(pattern).clone() {
      togi_hir::Pattern::Bind { name, mutable }
      | togi_hir::Pattern::Identifier { name, mutable }
        if name != "_" && !self.pattern_is_ctor(pattern) =>
      {
        out.push((pattern, name, mutable));
      },
      togi_hir::Pattern::Tuple(elements) =>
        for element in elements {
          self.param_pattern_leaves(body, element, out, depth + 1);
        },
      togi_hir::Pattern::Array(elements) =>
        for element in elements {
          match element {
            togi_hir::ArrayPatternElement::Pattern(sub)
            | togi_hir::ArrayPatternElement::Rest(Some(sub)) =>
              self.param_pattern_leaves(body, sub, out, depth + 1),
            togi_hir::ArrayPatternElement::Rest(None) => {},
          }
        },
      togi_hir::Pattern::Or(alternatives) =>
        if let Some(first) = alternatives.first().copied() {
          self.param_pattern_leaves(body, first, out, depth + 1);
        },
      togi_hir::Pattern::Record { fields, .. } =>
        for field in fields {
          self.param_pattern_leaves(body, field.pattern, out, depth + 1);
        },
      togi_hir::Pattern::PathVariant { fields, .. } =>
        for field in fields {
          self.param_pattern_leaves(body, field.pattern, out, depth + 1);
        },
      _ => {},
    }
  }

  /// An unannotated closure/local-`fn`/handler-clause parameter
  /// whose lowered type carries no information (`Unknown`/`Var`/
  /// `Extern` — inference recorded nothing, e.g. the closure is
  /// defined in one top-level statement body and called from
  /// another; handler-clause parameters carry no resolved type at
  /// this seam at all) falls back to how the body uses it
  /// (`closure_body`, when given): a field assignment on the
  /// parameter reads as a record/struct, an unambiguous
  /// mutating-method call as the collection it mutates. The usual
  /// `mut` gate still applies to collections, and a concrete
  /// lowered type (or a written annotation) never falls back.
  ///
  /// A pattern parameter emitted as a formal destructuring pattern
  /// (`destructured_params`) copies each record/struct leaf on
  /// entry the same way, so mutating a destructured binding never
  /// clobbers the caller's nested value; a pattern parameter kept
  /// as a plain formal is copied by its synthetic prologue's
  /// destructuring bindings instead (see `emit_pattern_bindings`).
  #[allow(
    clippy::too_many_arguments,
    reason = "the entry-copy parts bundled like the other lowering helpers"
  )]
  pub fn param_entry_copies(
    &self,
    span: Span,
    body: &Body,
    params: &[togi_hir::Param],
    resolved_tys: Option<&[togi_types::Type]>,
    closure_body: Option<ExprId>,
    destructured_params: &BTreeSet<usize>,
  ) -> Vec<Statement<'a>> {
    use crate::stmt::CollectionClone;

    let mut statements = Vec::new();
    for (index, param) in params.iter().enumerate() {
      if let Some(pattern) = param.pattern {
        if !destructured_params.contains(&index) {
          continue;
        }
        let mut leaves = Vec::new();
        self.param_pattern_leaves(body, pattern, &mut leaves, 0);
        for (leaf_pattern, name, mutable) in leaves {
          let leaf_ty = self.pattern_types.get(&leaf_pattern.0);
          let mut kind = leaf_ty.and_then(|ty| self.clone_kind_of_type(ty));
          let uninformed = leaf_ty.is_none_or(|ty| {
            matches!(
              ty.data(),
              togi_types::TypeData::Var(_)
                | togi_types::TypeData::Unknown
                | togi_types::TypeData::Extern
            )
          });
          if kind.is_none()
            && uninformed
            && let Some(root) = closure_body
          {
            kind = self.param_use_kind(body, root, &name);
          }
          let Some(kind) = kind else {
            continue;
          };
          if kind != CollectionClone::Record && !mutable {
            continue;
          }
          let js = self.lookup(&name);
          statements.push(self.entry_copy_statement(span, &js, leaf_ty, kind));
        }
        continue;
      }
      let resolved_ty = resolved_tys.and_then(|tys| tys.get(index));
      let Some(kind) = self.param_entry_kind(body, param, resolved_ty, closure_body) else {
        continue;
      };
      if kind != CollectionClone::Record && !param.mutable {
        continue;
      }
      let js = self.lookup(&param.name);
      statements.push(self.entry_copy_statement(span, &js, resolved_ty, kind));
    }
    statements
  }

  /// The collection shape an unannotated, uninformed closure
  /// parameter's uses imply (see [`Self::param_entry_copies`]): a
  /// field assignment on the parameter is a record/struct use; a
  /// call to an unambiguous mutating method (`push`/`pop`/…,
  /// `set`, `add`) is that collection. Methods shared by kinds
  /// (`delete`, `clear`) are skipped — they do not decide the shape.
  /// Uses under a same-named rebinding (a `let`, pattern, nested
  /// closure or handler-clause parameter) do not count; captures by
  /// nested closures do.
  pub fn param_use_kind(
    &self,
    body: &Body,
    root: ExprId,
    name: &str,
  ) -> Option<crate::stmt::CollectionClone> {
    use crate::stmt::CollectionClone;

    // (field assignment seen, collection kind from a mutating call)
    let mut found: (bool, Option<CollectionClone>) = (false, None);
    self.scan_param_uses(body, root, name, &BTreeSet::new(), 0, &mut found);
    if found.0 {
      Some(CollectionClone::Record)
    } else {
      found.1
    }
  }

  /// [`Self::param_use_kind`] over the statements following a `let`
  /// in its enclosing block, plus the block's tail, continued over
  /// `bodies` (each scanned in its own arena): a top-level `let`'s
  /// following statements are later top-level items, each its own
  /// body. The scan is sequential, so a later rebinding of `name`
  /// shadows the earlier binding's uses exactly as in a block scan.
  /// (field assignment seen, collection kind from a mutating call)
  pub fn param_use_kind_following_bodies(
    &self,
    body: &Body,
    statements: &[HirStatement],
    tail: Option<ExprId>,
    bodies: &[Body],
    name: &str,
  ) -> Option<crate::stmt::CollectionClone> {
    use crate::stmt::CollectionClone;

    let mut found: (bool, Option<CollectionClone>) = (false, None);
    let mut shadowed = BTreeSet::new();
    for statement in statements {
      self.scan_stmt_param_uses(body, statement, name, &mut shadowed, 0, &mut found);
    }
    if let Some(tail) = tail {
      self.scan_param_uses(body, tail, name, &shadowed, 0, &mut found);
    }
    for following in bodies {
      for statement in &following.statements {
        self.scan_stmt_param_uses(following, statement, name, &mut shadowed, 0, &mut found);
      }
      if let Some(following_tail) = following.tail {
        self.scan_param_uses(following, following_tail, name, &shadowed, 0, &mut found);
      }
    }
    if found.0 {
      Some(CollectionClone::Record)
    } else {
      found.1
    }
  }

  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the use scan walks like the other body analyses"
  )]
  fn scan_param_uses(
    &self,
    body: &Body,
    id: ExprId,
    name: &str,
    shadowed: &BTreeSet<String>,
    depth: usize,
    found: &mut (bool, Option<crate::stmt::CollectionClone>),
  ) {
    use crate::stmt::CollectionClone;

    if depth > 512 {
      return;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return;
    };
    let shadowed_with = |pattern: togi_hir::PatternId| {
      let mut next = shadowed.clone();
      if self.pattern_binds_name(body, pattern, name) {
        next.insert(name.to_owned());
      }
      next
    };
    match expr {
      Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => {},
      Expr::Block { statements, tail } => {
        let mut block_shadowed = shadowed.clone();
        for statement in statements {
          self.scan_stmt_param_uses(body, statement, name, &mut block_shadowed, depth + 1, found);
        }
        if let Some(tail) = tail {
          self.scan_param_uses(body, *tail, name, &block_shadowed, depth + 1, found);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let then_shadowed = match condition {
          IfCondition::Expr(condition) => {
            self.scan_param_uses(body, *condition, name, shadowed, depth + 1, found);
            shadowed.clone()
          },
          IfCondition::Let { pattern, value } => {
            self.scan_param_uses(body, *value, name, shadowed, depth + 1, found);
            shadowed_with(*pattern)
          },
        };
        self.scan_param_uses(body, *then_branch, name, &then_shadowed, depth + 1, found);
        if let Some(else_branch) = else_branch {
          self.scan_param_uses(body, *else_branch, name, shadowed, depth + 1, found);
        }
      },
      Expr::Match { subject, arms } => {
        self.scan_param_uses(body, *subject, name, shadowed, depth + 1, found);
        for arm in arms {
          let arm_shadowed = shadowed_with(arm.pattern);
          if let Some(guard) = arm.guard {
            self.scan_param_uses(body, guard, name, &arm_shadowed, depth + 1, found);
          }
          self.scan_param_uses(body, arm.body, name, &arm_shadowed, depth + 1, found);
        }
      },
      Expr::Closure {
        params,
        body: inner,
        ..
      } => {
        let binds = params.iter().any(|param| {
          param.name == name
            || param
              .pattern
              .is_some_and(|pattern| self.pattern_binds_name(body, pattern, name))
        });
        if !binds {
          self.scan_param_uses(body, *inner, name, shadowed, depth + 1, found);
        }
      },
      Expr::Unsafe(inner) => self.scan_param_uses(body, *inner, name, shadowed, depth + 1, found),
      Expr::Handle { expr, clauses } => {
        self.scan_param_uses(body, *expr, name, shadowed, depth + 1, found);
        for clause in clauses {
          let (params, clause_body) = match clause {
            HandlerClause::Operation { params, body, .. }
            | HandlerClause::Return { params, body } => (params, *body),
          };
          let binds = params.iter().any(|param| {
            param.name == name
              || param
                .pattern
                .is_some_and(|pattern| self.pattern_binds_name(body, pattern, name))
          });
          if !binds {
            self.scan_param_uses(body, clause_body, name, shadowed, depth + 1, found);
          }
        }
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.scan_param_uses(body, *left, name, shadowed, depth + 1, found);
        self.scan_param_uses(body, *right, name, shadowed, depth + 1, found);
      },
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => self.scan_param_uses(body, *arg, name, shadowed, depth + 1, found),
      Expr::Return(value) =>
        if let Some(value) = value {
          self.scan_param_uses(body, *value, name, shadowed, depth + 1, found);
        },
      Expr::Array(elements) | Expr::Tuple(elements) =>
        for element in elements {
          self.scan_param_uses(body, *element, name, shadowed, depth + 1, found);
        },
      Expr::Record { fields } =>
        for field in fields {
          self.scan_param_uses(body, field.value(), name, shadowed, depth + 1, found);
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(component) = tag {
          self.scan_param_uses(body, *component, name, shadowed, depth + 1, found);
        }
        for attribute in attributes {
          self.scan_param_uses(body, attribute.value(), name, shadowed, depth + 1, found);
        }
        for child in children {
          self.scan_param_uses(body, *child, name, shadowed, depth + 1, found);
        }
      },
      Expr::Template { exprs, .. } =>
        for part in exprs {
          self.scan_param_uses(body, *part, name, shadowed, depth + 1, found);
        },
      Expr::Range { start, end, .. } => {
        self.scan_param_uses(body, *start, name, shadowed, depth + 1, found);
        self.scan_param_uses(body, *end, name, shadowed, depth + 1, found);
      },
      Expr::New { callee, args } => {
        self.scan_param_uses(body, *callee, name, shadowed, depth + 1, found);
        for arg in args {
          self.scan_param_uses(body, *arg, name, shadowed, depth + 1, found);
        }
      },
      Expr::Call { callee, args, .. } => {
        if !shadowed.contains(name)
          && let Some(Expr::Member {
            object,
            name: method,
          }) = body.exprs.get(callee.index())
          && matches!(body.exprs.get(object.index()), Some(Expr::Name(object_name)) if object_name == name)
        {
          let kind = match method.as_str() {
            "push" | "pop" | "shift" | "unshift" | "splice" | "fill" | "sort" | "reverse"
            | "copyWithin" => Some(CollectionClone::Array),
            "set" => Some(CollectionClone::Map),
            "add" => Some(CollectionClone::Set),
            _ => None,
          };
          if kind.is_some() && found.1.is_none() {
            found.1 = kind;
          }
        }
        self.scan_param_uses(body, *callee, name, shadowed, depth + 1, found);
        for arg in args {
          let value = match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              *value,
          };
          self.scan_param_uses(body, value, name, shadowed, depth + 1, found);
        }
      },
      Expr::Index { object, index } => {
        self.scan_param_uses(body, *object, name, shadowed, depth + 1, found);
        self.scan_param_uses(body, *index, name, shadowed, depth + 1, found);
      },
      Expr::Member { object, .. } => {
        self.scan_param_uses(body, *object, name, shadowed, depth + 1, found);
      },
    }
  }

  #[allow(
    clippy::too_many_arguments,
    reason = "the use scan walks like the other body analyses"
  )]
  fn scan_stmt_param_uses(
    &self,
    body: &Body,
    statement: &HirStatement,
    name: &str,
    shadowed: &mut BTreeSet<String>,
    depth: usize,
    found: &mut (bool, Option<crate::stmt::CollectionClone>),
  ) {
    match statement {
      HirStatement::Let {
        pattern,
        init,
        else_block,
        ..
      } => {
        self.scan_param_uses(body, *init, name, shadowed, depth + 1, found);
        if let Some(else_block) = else_block {
          self.scan_param_uses(body, *else_block, name, shadowed, depth + 1, found);
        }
        if self.pattern_binds_name(body, *pattern, name) {
          shadowed.insert(name.to_owned());
        }
      },
      HirStatement::Assign { target, value, .. } => {
        if !shadowed.contains(name)
          && let Some(Expr::Member { object, .. }) = body.exprs.get(target.index())
          && matches!(body.exprs.get(object.index()), Some(Expr::Name(object_name)) if object_name == name)
        {
          found.0 = true;
        }
        self.scan_param_uses(body, *target, name, shadowed, depth + 1, found);
        self.scan_param_uses(body, *value, name, shadowed, depth + 1, found);
      },
      HirStatement::Expr(expr) => {
        self.scan_param_uses(body, *expr, name, shadowed, depth + 1, found);
      },
      HirStatement::Return(value) =>
        if let Some(value) = value {
          self.scan_param_uses(body, *value, name, shadowed, depth + 1, found);
        },
      HirStatement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        match iterable {
          ForIterable::Expr(iterable) => {
            self.scan_param_uses(body, *iterable, name, shadowed, depth + 1, found);
          },
          ForIterable::Range { start, end, .. } => {
            self.scan_param_uses(body, *start, name, shadowed, depth + 1, found);
            self.scan_param_uses(body, *end, name, shadowed, depth + 1, found);
          },
        }
        let mut loop_shadowed = shadowed.clone();
        if self.pattern_binds_name(body, *pattern, name) {
          loop_shadowed.insert(name.to_owned());
        }
        self.scan_param_uses(body, *loop_body, name, &loop_shadowed, depth + 1, found);
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let mut loop_shadowed = shadowed.clone();
        match condition {
          IfCondition::Expr(condition) => {
            self.scan_param_uses(body, *condition, name, shadowed, depth + 1, found);
          },
          IfCondition::Let { pattern, value } => {
            self.scan_param_uses(body, *value, name, shadowed, depth + 1, found);
            if self.pattern_binds_name(body, *pattern, name) {
              loop_shadowed.insert(name.to_owned());
            }
          },
        }
        self.scan_param_uses(body, *loop_body, name, &loop_shadowed, depth + 1, found);
      },
      HirStatement::LocalFn {
        name: fn_name,
        definition,
      } => {
        self.scan_param_uses(body, *definition, name, shadowed, depth + 1, found);
        if fn_name == name {
          shadowed.insert(name.to_owned());
        }
      },
      HirStatement::Break | HirStatement::Continue | HirStatement::Unsupported { .. } => {},
    }
  }

  /// Whether the function defined by `params` returning `ret` needs
  /// the JSX evidence unpack: one props parameter, a `Jsx` return,
  /// and a trailing evidence parameter of its own.
  pub fn jsx_component_eligible(
    &self,
    body: &Body,
    params: &[togi_hir::Param],
    ret: Option<togi_hir::ExprId>,
    has_evidence_param: bool,
  ) -> bool {
    has_evidence_param
      && params.len() == 1
      && ret.is_some_and(|id| {
        self
          .expr_types
          .get(&id.0)
          .is_some_and(togi_types::Type::is_jsx)
      })
      && Self::param_is_props_shaped(body, &params[0])
  }

  /// `if ($h === undefined && props != null && "$h" in props) {
  ///   ({ $h, ...props } = props);
  /// }` — recovers evidence passed through a JSX runtime props
  /// object (stable component reference, no wrapper arrow), and
  /// strips `$h` so spreads never leak it onto DOM elements. A
  /// direct call `Tag(props, $h)` takes the fast path unchanged.
  pub fn jsx_evidence_unpack_statement(
    &self,
    span: Span,
    evidence: &str,
    props_js: &str,
  ) -> Statement<'a> {
    let is_undefined = Expression::new_binary_expression(
      span,
      self.ident_expr(span, evidence),
      BinaryOperator::StrictEquality,
      self.undefined_expr(span),
      &self.builder,
    );
    let not_null = Expression::new_binary_expression(
      span,
      self.ident_expr(span, props_js),
      BinaryOperator::Inequality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    );
    let in_props = Expression::new_binary_expression(
      span,
      Expression::new_string_literal(span, self.alloc("$h"), None, &self.builder),
      BinaryOperator::In,
      self.ident_expr(span, props_js),
      &self.builder,
    );
    let test = Expression::new_logical_expression(
      span,
      Expression::new_logical_expression(
        span,
        is_undefined,
        LogicalOperator::And,
        not_null,
        &self.builder,
      ),
      LogicalOperator::And,
      in_props,
      &self.builder,
    );
    let mut properties = ArenaVec::new_in(&self.builder);
    if evidence == "$h" {
      properties.push(
        AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(
          AssignmentTargetPropertyIdentifier::boxed(
            span,
            oxc_ast::ast::IdentifierReference::new(span, self.ident("$h"), &self.builder),
            None,
            &self.builder,
          ),
        ),
      );
    } else {
      let binding = AssignmentTargetMaybeDefault::from(AssignmentTarget::from(
        oxc_ast::ast::SimpleAssignmentTarget::AssignmentTargetIdentifier(
          oxc_ast::ast::IdentifierReference::boxed(span, self.ident(evidence), &self.builder),
        ),
      ));
      properties.push(AssignmentTargetProperty::AssignmentTargetPropertyProperty(
        AssignmentTargetPropertyProperty::boxed(
          span,
          PropertyKey::new_static_identifier(span, self.ident("$h"), &self.builder),
          binding,
          &self.builder,
        ),
      ));
    }
    let rest_target = AssignmentTarget::from(
      oxc_ast::ast::SimpleAssignmentTarget::AssignmentTargetIdentifier(
        oxc_ast::ast::IdentifierReference::boxed(span, self.ident(props_js), &self.builder),
      ),
    );
    let target_pattern = ObjectAssignmentTarget::boxed(
      span,
      properties,
      Some(AssignmentTargetRest::boxed(
        span,
        rest_target,
        &self.builder,
      )),
      &self.builder,
    );
    let target = AssignmentTarget::ObjectAssignmentTarget(target_pattern);
    let assign = Expression::new_assignment_expression(
      span,
      AssignmentOperator::Assign,
      target,
      self.ident_expr(span, props_js),
      &self.builder,
    );
    let statement = Statement::new_expression_statement(span, assign, &self.builder);
    Statement::new_if_statement(
      span,
      test,
      self.block_statement(span, vec![statement]),
      None,
      &self.builder,
    )
  }

  /// Pre-binds a statement list's local `fn` names in the innermost
  /// scope (ticket 04 hoisting): references before the declaration
  /// line — and recursive or sibling references inside the bodies —
  /// resolve to the nested `function` declaration's JavaScript name.
  pub fn pre_bind_local_fns(&mut self, statements: &[HirStatement]) {
    for statement in statements {
      if let HirStatement::LocalFn { name, .. } = statement {
        self.bind_here(name);
      }
    }
  }

  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::fn_params_excessive_bools,
    reason = "the function parts bundled like the other lowering helpers"
  )]
  pub fn lower_function(
    &mut self,
    item: &togi_hir::FnItem,
    tree: &togi_hir::ModuleItemTree,
    body: &Body,
    map: &BodySourceMap,
    tree_map: &ModuleItemTreeSourceMap,
    needs_evidence: bool,
    mode: togi_types::ConcreteMode,
    concrete: togi_types::ConcreteMode,
    is_poly: bool,
    export_decl: bool,
    pure_export: bool,
  ) -> Vec<Statement<'a>> {
    let is_gen = mode.is_ctl();
    let item_map = tree_map.item(item.id);
    let span = span_of(item_map.range);
    let evidence_param = needs_evidence.then(|| self.evidence_name_after(None));
    let jsx_eligible =
      self.jsx_component_eligible(body, &body.params, body.tail, evidence_param.is_some());
    // The declaration's JavaScript name is this function's seed
    // binding (a reserved name is renamed there, and the export
    // below aliases back to the public name): replay the seed binds
    // in item order rather than looking the name up, which a
    // parameter or a shadowing top-level `let` bound in another
    // scope could hijack.
    let is_test_fn = self.test_mode && item.is_test;
    let fn_js_name = if is_test_fn {
      format!("$test_{}", item.name)
    } else {
      let mut taken: BTreeSet<String> = BTreeSet::new();
      let mut resolved = item.js_name();
      for decl in &tree.items {
        let names: Vec<String> = match decl {
          Item::Function(decl) => vec![decl.js_name()],
          Item::Import(decl) => decl
            .bindings
            .iter()
            .map(|binding| binding.local.clone())
            .collect(),
          _ => Vec::new(),
        };
        for name in names {
          let js = togi_hir::js_binding_candidate(&name, &taken, &self.all_user_names, false);
          if decl.id() == item.id {
            resolved.clone_from(&js);
          }
          taken.insert(js);
        }
      }
      crate::emitter::variant_name(&resolved, mode, concrete)
    };
    let public_name = crate::emitter::variant_name(&item.js_name(), mode, concrete);
    self.push_scope();
    let (params, skip, destructured_params) = self.bind_and_formal_params(
      &body.params,
      &map.param_ranges,
      span,
      body,
      &body.statements,
      evidence_param.as_deref(),
      jsx_eligible,
    );
    let jsx_props_js = if jsx_eligible {
      self.lookup(&body.params[0].name)
    } else {
      String::new()
    };
    let jsx_evidence = evidence_param.clone().unwrap_or_default();
    let saved_evidence = self.evidence.clone();
    self.evidence = evidence_param;
    let has_contracts =
      !body.requires.is_empty() || !body.ensures.is_empty() || !body.refinements.is_empty();
    let tco_ctx = if body_contains_await(body)
      || has_contracts
      || is_gen
      || (is_poly && mode != togi_types::ConcreteMode::Direct)
    {
      None
    } else {
      let param_js: Vec<String> = body
        .params
        .iter()
        .map(|param| self.lookup(&param.name))
        .collect();
      let candidate = TcoCtx {
        source_name: (!item.is_method()).then(|| item.name.clone()),
        js_name: fn_js_name.clone(),
        param_js,
      };
      self.plan_tail_call(&candidate, body, &body.params, &body.statements, body.tail)
    };
    let saved_tco = self.tco.clone();
    self.tco.clone_from(&tco_ctx);
    let saved_ensures = std::mem::replace(&mut self.ensures, body.ensures.clone());
    let returns = return_refinements(body);
    let saved_refinements = std::mem::replace(&mut self.refinement_returns, returns);
    let saved_fn_name = std::mem::replace(&mut self.contract_fn_name, item.name.clone());
    let saved_gen = self.in_gen;
    let saved_variant = self.variant;
    let saved_async_gen = self.in_async_gen;
    let saved_exit = self.push_real_exit_region();
    let saved_gen_resume = self.gen_resume.take();
    let saved_tail_resume = std::mem::take(&mut self.tail_resume_calls);
    self.in_gen = is_gen;
    self.in_async_gen = mode == togi_types::ConcreteMode::AsyncGen;
    self.variant = mode;
    let mut statements = Vec::new();
    if jsx_eligible {
      statements.push(self.jsx_evidence_unpack_statement(span, &jsx_evidence, &jsx_props_js));
    }
    // Value semantics (ADR-0006): parameters copy on entry (see
    // `param_entry_copies`), so mutating one never leaks into the
    // caller's value (`fn clobber(mut xs: Array<Int>) { xs.push(9) }`).
    let entry_copies = self.param_entry_copies(
      span,
      body,
      &body.params,
      Some(&self.body_param_types),
      None,
      &destructured_params,
    );
    statements.extend(entry_copies);
    self.emit_requires(body, map, &mut statements);
    self.emit_refinement_params(body, map, &mut statements);
    self.emit_body_contents(
      body,
      map,
      &body.statements,
      body.tail,
      &skip,
      &mut statements,
    );
    self.in_gen = saved_gen;
    self.variant = saved_variant;
    self.in_async_gen = saved_async_gen;
    self.evidence = saved_evidence;
    self.tco = saved_tco;
    self.ensures = saved_ensures;
    self.refinement_returns = saved_refinements;
    self.contract_fn_name = saved_fn_name;
    self.gen_resume = saved_gen_resume;
    self.tail_resume_calls = saved_tail_resume;
    self.restore_exit_region(saved_exit);
    self.pop_scope();
    let statements = if tco_ctx.is_some() {
      vec![self.wrap_tco_loop(span, statements)]
    } else {
      statements
    };
    let function_body = self.function_body_boxed(span, statements);
    let id = oxc_ast::ast::BindingIdentifier::new(
      item_map.name.map_or(span, span_of),
      self.ident(&fn_js_name),
      &self.builder,
    );
    let mut declaration = Declaration::new_function_declaration(
      span,
      FunctionType::FunctionDeclaration,
      Some(id),
      is_gen,
      (is_poly && mode.is_async()) || body_contains_await(body),
      false,
      None,
      None,
      params,
      None,
      Some(function_body),
      &self.builder,
    );
    // oxc codegen prints `/* @__NO_SIDE_EFFECTS__ */` before a pure
    // function declaration (ADR-0016): set for exported functions
    // whose effect row is empty.
    if pure_export && let Declaration::FunctionDeclaration(function) = &mut declaration {
      function.pure = true;
    }
    if export_decl && !is_test_fn && fn_js_name != public_name {
      let declaration = Statement::from(declaration);
      // A renamed (reserved-word) export: declare under the internal
      // name and alias the public name back (`export { delete_ as
      // delete }`), which keeps the exported name unchanged.
      let mut specifiers = ArenaVec::new_in(&self.builder);
      specifiers.push(ExportSpecifier::new(
        span,
        self.module_export_name(span, &fn_js_name),
        self.module_export_name(span, &public_name),
        ImportOrExportKind::Value,
        &self.builder,
      ));
      vec![
        declaration,
        Statement::from(ModuleDeclaration::new_export_named_declaration(
          span,
          specifiers,
          ImportOrExportKind::Value,
          &self.builder,
        )),
      ]
    } else if export_decl || is_test_fn {
      let export = ModuleDeclaration::new_export_declaration(span, declaration, &self.builder);
      vec![Statement::from(export)]
    } else {
      vec![Statement::from(declaration)]
    }
  }

  /// The expansion table of the `.tg` module `source` names from this
  /// module, or `None` when it is not a relative togi specifier (or the
  /// file is not in the package, which module resolution has already
  /// diagnosed, so emission never runs).
  pub fn target_exports(&self, db: &dyn Db, source: &str) -> Option<togi_hir::ModuleExports> {
    let target_path = togi_hir::resolve_togi_specifier(&self.from_path, source)?;
    let target = togi_db::package_file(db, self.package, target_path)?;
    Some(togi_hir::module_exports(db, self.package, target))
  }

  pub fn module_export_name(&self, span: Span, name: &str) -> ModuleExportName<'a> {
    if is_valid_ident(name) {
      ModuleExportName::new_identifier_name(span, self.ident(name), &self.builder)
    } else {
      ModuleExportName::new_string_literal(span, self.alloc(name), None, &self.builder)
    }
  }

  pub fn binding_identifier(&self, span: Span, name: &str) -> oxc_ast::ast::BindingIdentifier<'a> {
    oxc_ast::ast::BindingIdentifier::new(span, self.ident(name), &self.builder)
  }

  pub fn source_literal(&self, span: Span, source: &str) -> oxc_ast::ast::StringLiteral<'a> {
    let rewritten = if self.jsx_preserve {
      source.strip_suffix(".tgx").map_or_else(
        || togi_hir::rewrite_specifier(source),
        |stem| format!("{stem}.jsx"),
      )
    } else {
      togi_hir::rewrite_specifier(source)
    };
    oxc_ast::ast::StringLiteral::new(span, self.alloc(&rewritten), None, &self.builder)
  }

  /// `import { jsx as _jsx, … } from 'react/jsx-runtime'`: the
  /// automatic JSX runtime import (ADR-0018), naming only the helpers
  /// this module's JSX actually used, or `None` when it used none.
  pub fn jsx_import_statement(&self) -> Option<Statement<'a>> {
    if self.jsx_preserve {
      return None;
    }
    if !self.jsx_used && !self.jsxs_used && !self.fragment_used {
      return None;
    }
    let span = Span::new(0, 0);
    let mut specifiers = ArenaVec::new_in(&self.builder);
    for (exported, local, used) in [
      ("jsx", &self.jsx_helper, self.jsx_used),
      ("jsxs", &self.jsxs_helper, self.jsxs_used),
      ("Fragment", &self.fragment_helper, self.fragment_used),
    ] {
      if !used {
        continue;
      }
      specifiers.push(ImportDeclarationSpecifier::new_import_specifier(
        span,
        self.module_export_name(span, exported),
        self.binding_identifier(span, local),
        ImportOrExportKind::Value,
        &self.builder,
      ));
    }
    let runtime = format!("{}/jsx-runtime", self.jsx_import_source);
    let declaration = ModuleDeclaration::new_import_declaration(
      span,
      Some(specifiers),
      self.source_literal(span, &runtime),
      None,
      None,
      ImportOrExportKind::Value,
      &self.builder,
    );
    Some(Statement::from(declaration))
  }

  /// `import { Type$name, … } from '<declaring module>'` for the
  /// cross-module methods/helpers this module references. `names`
  /// are `(exported, local)` pairs: the local differs (aliased)
  /// when another module's same-named helper was imported first.
  pub fn method_import_statement(&self, module: &str, names: &[(String, String)]) -> Statement<'a> {
    let span = Span::new(0, 0);
    let mut specifiers = ArenaVec::new_in(&self.builder);
    for (exported, local) in names {
      let specifier = ImportDeclarationSpecifier::new_import_specifier(
        span,
        self.module_export_name(span, exported),
        self.binding_identifier(span, local),
        ImportOrExportKind::Value,
        &self.builder,
      );
      specifiers.push(specifier);
    }
    let specifier = relative_method_specifier(&self.from_path, module);
    let declaration = ModuleDeclaration::new_import_declaration(
      span,
      Some(specifiers),
      self.source_literal(span, &specifier),
      None,
      None,
      ImportOrExportKind::Value,
      &self.builder,
    );
    Statement::from(declaration)
  }

  /// `export { f$async, f$gen };` for the suffixed variants of a
  /// function exported only through a local `export { … }`.
  pub fn export_names_statement(&self, span: Span, names: &[&str]) -> Statement<'a> {
    let mut specifiers = ArenaVec::new_in(&self.builder);
    for name in names {
      let exported = self.module_export_name(span, name);
      specifiers.push(ExportSpecifier::new(
        span,
        self.module_export_name(span, name),
        exported,
        ImportOrExportKind::Value,
        &self.builder,
      ));
    }
    let declaration = ModuleDeclaration::new_export_named_declaration(
      span,
      specifiers,
      ImportOrExportKind::Value,
      &self.builder,
    );
    Statement::from(declaration)
  }

  /// `import { f$async as local } from '<source>'` for one
  /// registered polymorphic-function variant.
  pub fn variant_import_statement(
    &self,
    span: Span,
    source: &str,
    exported: &str,
    local: &str,
  ) -> Statement<'a> {
    let mut specifiers = ArenaVec::new_in(&self.builder);
    specifiers.push(ImportDeclarationSpecifier::new_import_specifier(
      span,
      self.module_export_name(span, exported),
      self.binding_identifier(span, local),
      ImportOrExportKind::Value,
      &self.builder,
    ));
    let declaration = ModuleDeclaration::new_import_declaration(
      span,
      Some(specifiers),
      self.source_literal(span, source),
      None,
      None,
      ImportOrExportKind::Value,
      &self.builder,
    );
    Statement::from(declaration)
  }

  /// The function expression for a method's JavaScript name,
  /// registering a cross-module import when the method lives in
  /// another module.
  pub fn method_fn_expr(&mut self, span: Span, js_name: &str, module: &str) -> Expression<'a> {
    let local = if module == self.from_path {
      js_name.to_owned()
    } else {
      self.helper_imports.import_name(module, js_name)
    };
    self.ident_expr(span, &local)
  }

  /// Whether `imported` from the `.tg` module `source` names an
  /// effect operation (following re-exports to its declaring effect):
  /// operations are togi-level values with no JavaScript export —
  /// performing one is `$h.Effect.op(…)`, never a call of an imported
  /// binding — so import and re-export specifiers naming them are
  /// erased like type-only names.
  pub fn export_is_operation(&self, db: &dyn Db, source: &str, imported: &str) -> bool {
    let Some(target_path) = togi_hir::resolve_togi_specifier(&self.from_path, source) else {
      return false;
    };
    let Some(target) = togi_db::package_file(db, self.package, target_path) else {
      return false;
    };
    let Some((origin_file, origin_name)) = togi_types::signatures::export_origin(
      db,
      self.package,
      target,
      imported,
      &mut BTreeSet::new(),
    ) else {
      return false;
    };
    let tree = togi_hir::module_item_tree(db, origin_file);
    tree.items.iter().any(|item| {
      matches!(item, Item::Effect(effect) if effect.operations.iter().any(|operation| operation.name == origin_name))
    })
  }

  /// Whether `imported` from the bare specifier `source` names a struct
  /// or enum in the package's `@togi` interface: its constructors lower
  /// to object literals and it has no JavaScript export, so import and
  /// re-export specifiers naming it are erased like type-only names
  /// from a relative `.tg` module (whose `ModuleExports` already
  /// excludes them). A plain JavaScript package carries no `@togi`
  /// tags, so its names are never erased here.
  pub fn bare_export_is_erased_type(&self, db: &dyn Db, source: &str, imported: &str) -> bool {
    togi_types::bare_pkg_type_decl(db, self.package, source, imported).is_some()
  }

  /// `import … from '…'`: relative `.tg` specifiers rewritten to `.js`,
  /// everything else passed through (ADR-0031). A binding of a `.tg`
  /// module is kept only when it names a JavaScript value there and is
  /// used as a value here; type-only imports are erased.
  pub fn lower_import(
    &self,
    db: &dyn Db,
    item: &togi_hir::ImportItem,
    tree_map: &ModuleItemTreeSourceMap,
  ) -> Option<Statement<'a>> {
    let item_map = tree_map.item(item.id);
    let span = span_of(item_map.range);
    let source = item.source.as_ref()?;
    let source_span = item_map.source.map_or(span, span_of);
    let target_exports = self.target_exports(db, source);
    let side_effect_only = item.bindings.is_empty();
    let mut specifiers = ArenaVec::new_in(&self.builder);
    for (binding, range) in item.bindings.iter().zip(&item_map.imports) {
      let binding_span = span_of(*range);
      let keep = match (&target_exports, binding.kind) {
        (None, togi_hir::ImportBindingKind::Named) =>
          !self.bare_export_is_erased_type(db, source, &binding.imported),
        (None, _) => true,
        (Some(_), togi_hir::ImportBindingKind::Namespace) =>
          self.used_names.contains(&binding.local),
        (Some(exports), togi_hir::ImportBindingKind::Default) =>
          exports.exports_value("default") && self.used_names.contains(&binding.local),
        (Some(exports), togi_hir::ImportBindingKind::Named) =>
          exports.exports_value(&binding.imported)
            && self.used_names.contains(&binding.local)
            && !self.export_is_operation(db, source, &binding.imported),
      };
      if !keep {
        continue;
      }
      let local_js = self.lookup(&binding.local);
      let specifier = match binding.kind {
        togi_hir::ImportBindingKind::Default =>
          ImportDeclarationSpecifier::new_import_default_specifier(
            binding_span,
            self.binding_identifier(binding_span, &local_js),
            &self.builder,
          ),
        togi_hir::ImportBindingKind::Namespace =>
          ImportDeclarationSpecifier::new_import_namespace_specifier(
            binding_span,
            self.binding_identifier(binding_span, &local_js),
            &self.builder,
          ),
        togi_hir::ImportBindingKind::Named => ImportDeclarationSpecifier::new_import_specifier(
          binding_span,
          self.module_export_name(binding_span, &binding.imported),
          self.binding_identifier(binding_span, &local_js),
          ImportOrExportKind::Value,
          &self.builder,
        ),
      };
      specifiers.push(specifier);
    }
    if !side_effect_only && specifiers.is_empty() {
      return None;
    }
    let declaration = ModuleDeclaration::new_import_declaration(
      span,
      if side_effect_only {
        None
      } else {
        Some(specifiers)
      },
      self.source_literal(source_span, source),
      None,
      None,
      ImportOrExportKind::Value,
      &self.builder,
    );
    Some(Statement::from(declaration))
  }

  /// Whether the local name `name` of this module carries a JavaScript
  /// value (see `lower_import`'s elision rule), for local `export { … }`.
  pub fn local_is_value(&self, db: &dyn Db, tree: &togi_hir::ModuleItemTree, name: &str) -> bool {
    for item in &tree.items {
      match item {
        Item::Struct(item) if item.name == name => return false,
        Item::Enum(item) if item.name == name => return false,
        Item::TypeAlias(item) if item.name == name => return false,
        Item::Effect(item)
          if item.name == name
            || item
              .operations
              .iter()
              .any(|operation| operation.name == name) =>
        {
          return false;
        },
        Item::Function(item) if item.name == name || item.js_name() == name => return true,
        Item::Import(item) =>
          for binding in &item.bindings {
            if binding.local == name {
              let Some(source) = &item.source else {
                return true;
              };
              if binding.kind == togi_hir::ImportBindingKind::Named
                && self.bare_export_is_erased_type(db, source, &binding.imported)
              {
                return false;
              }
              return self
                .target_exports(db, source)
                .is_none_or(|exports| match binding.kind {
                  togi_hir::ImportBindingKind::Namespace => true,
                  togi_hir::ImportBindingKind::Default => exports.exports_value("default"),
                  togi_hir::ImportBindingKind::Named =>
                    exports.exports_value(&binding.imported)
                      && !self.export_is_operation(db, source, &binding.imported),
                });
            }
          },
        _ => {},
      }
    }
    true
  }
}
