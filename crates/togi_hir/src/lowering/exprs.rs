use std::collections::BTreeMap;

use super::{
  AnyTogiAttributeArgument,
  AnyTogiExpression,
  AnyTogiFunctionBody,
  AnyTogiIfCondition,
  AnyTogiItem,
  AnyTogiStatement,
  AnyTogiType,
  AstNode,
  Body,
  BodySourceMap,
  BodyWithSourceMap,
  Db,
  Diagnostic,
  Expr,
  ExprId,
  ForIterable,
  IfCondition,
  Item,
  ItemId,
  Pattern,
  RefinementGuard,
  RefinementTarget,
  Signature,
  SourceFile,
  Statement,
  TextRange,
  TogiBlockExpression,
  TypeBuilder,
  collect_items,
  cst_item_at,
  lower_signature_parts,
  module_item_tree,
  name_text,
  syntax_parameters,
  type_alias_indices,
};

/// Lowers a standalone expression snippet without touching salsa
/// (used for `#[invariant(...)]` predicate codegen inside tracked
/// queries).
#[must_use]
pub fn lower_expr_snippet(expr_text: &str) -> Option<BodyWithSourceMap> {
  let snippet = format!("fn __inv(self: Unknown) -> Bool = {expr_text}\n");
  let parsed = togi_syntax::parse(&snippet, togi_syntax::FileKind::Tg);
  if parsed.has_errors() {
    return None;
  }
  let module = togi_syntax::TogiModule::cast(parsed.syntax())?;
  let cst_items = collect_items(&module);
  let AnyTogiItem::TogiFnDeclaration(decl) = cst_items.first()? else {
    return None;
  };
  let mut builder = BodyBuilder {
    fn_depth: 1,
    ..BodyBuilder::default()
  };
  let signature = builder.lower_fn_signature(decl);
  let (statements, tail, is_block) = lower_fn_body(&mut builder, decl);
  Some(builder.finish(signature, statements, tail, is_block))
}

/// Lowers one item's body with its source map: a function body for `fn`
/// items, a single statement for top-level items, and an empty body for
/// unsupported items.
#[salsa::tracked(returns(ref))]
pub fn function_body_with_source_map(
  db: &dyn Db,
  file: SourceFile,
  item: ItemId,
) -> BodyWithSourceMap {
  let tree = module_item_tree(db, file);
  let Some(item) = item.get(tree) else {
    return BodyWithSourceMap {
      body: Body::empty(Vec::new()),
      source_map: BodySourceMap::default(),
    };
  };
  let parsed = togi_db::parse(db, file);
  let root = parsed.syntax();
  let Some(cst_item) = cst_item_at(&root, item.id().index()) else {
    return BodyWithSourceMap {
      body: Body::empty(Vec::new()),
      source_map: BodySourceMap::default(),
    };
  };
  let mut builder = BodyBuilder::default();
  match (item, &cst_item) {
    (Item::Function(_), AnyTogiItem::TogiFnDeclaration(decl)) => {
      builder.fn_depth = 1;
      builder.lower_contracts(decl);
      builder.lower_refinements(decl, &type_alias_indices(db, file), &root);
      let mut signature = builder.lower_fn_signature(decl);
      let parameters = syntax_parameters(decl.parameters().ok());
      let param_lets = builder.param_pattern_lets(&parameters, &mut signature.params);
      let (mut statements, tail, is_block) = lower_fn_body(&mut builder, decl);
      statements.splice(0 .. 0, param_lets);
      builder.finish(signature, statements, tail, is_block)
    },
    (Item::TopLevel(_), AnyTogiItem::TogiLetStatement(stmt)) => {
      let statement = builder.lower_let(stmt);
      builder.finish(Signature::default(), vec![statement], None, true)
    },
    (Item::TopLevel(_), AnyTogiItem::TogiAssignmentStatement(stmt)) => {
      let statement =
        builder.lower_statement(&AnyTogiStatement::TogiAssignmentStatement(stmt.clone()));
      builder.finish(Signature::default(), vec![statement], None, true)
    },
    (Item::TopLevel(_), AnyTogiItem::TogiExpressionStatement(stmt)) => {
      let statement =
        builder.lower_statement(&AnyTogiStatement::TogiExpressionStatement(stmt.clone()));
      builder.finish(Signature::default(), vec![statement], None, true)
    },
    (Item::TopLevel(_), AnyTogiItem::TogiForStatement(stmt)) => {
      let statement = builder.lower_statement(&AnyTogiStatement::TogiForStatement(stmt.clone()));
      builder.finish(Signature::default(), vec![statement], None, true)
    },
    (Item::TopLevel(_), AnyTogiItem::TogiWhileStatement(stmt)) => {
      let statement = builder.lower_statement(&AnyTogiStatement::TogiWhileStatement(stmt.clone()));
      builder.finish(Signature::default(), vec![statement], None, true)
    },
    (Item::TopLevel(_), AnyTogiItem::TogiReturnStatement(stmt)) => {
      let statement = builder.lower_statement(&AnyTogiStatement::TogiReturnStatement(stmt.clone()));
      builder.finish(Signature::default(), vec![statement], None, true)
    },
    (Item::TopLevel(_), AnyTogiItem::TogiBreakStatement(stmt)) => {
      let statement = builder.lower_statement(&AnyTogiStatement::TogiBreakStatement(stmt.clone()));
      builder.finish(Signature::default(), vec![statement], None, true)
    },
    (Item::TopLevel(_), AnyTogiItem::TogiContinueStatement(stmt)) => {
      let statement =
        builder.lower_statement(&AnyTogiStatement::TogiContinueStatement(stmt.clone()));
      builder.finish(Signature::default(), vec![statement], None, true)
    },
    (Item::ExportDefault(_), AnyTogiItem::TogiExportDefaultDeclaration(decl)) => {
      let tail = decl.expression().ok().map(|expr| builder.lower_expr(&expr));
      builder.finish(Signature::default(), Vec::new(), tail, true)
    },
    _ => BodyWithSourceMap {
      body: Body::empty(Vec::new()),
      source_map: BodySourceMap::default(),
    },
  }
}

/// The position-free projection of [`function_body_with_source_map`].
#[salsa::tracked(returns(ref))]
pub fn function_body(db: &dyn Db, file: SourceFile, item: ItemId) -> Body {
  function_body_with_source_map(db, file, item).body.clone()
}

pub(super) fn lower_fn_body(
  builder: &mut BodyBuilder,
  decl: &togi_syntax::TogiFnDeclaration,
) -> (Vec<Statement>, Option<ExprId>, bool) {
  let Some(body) = decl.body().ok() else {
    return (Vec::new(), None, false);
  };
  match body {
    AnyTogiFunctionBody::TogiExpressionBody(expr_body) => {
      let tail = expr_body
        .expression()
        .ok()
        .map(|expr| builder.lower_expr(&expr));
      (Vec::new(), tail, false)
    },
    AnyTogiFunctionBody::TogiBlockExpression(block) => {
      let (statements, tail) = builder.lower_block(&block);
      (statements, tail, true)
    },
  }
}

#[derive(Default)]
pub(super) struct BodyBuilder {
  /// `fn`/closure nesting depth: `?` and `return` are only valid inside
  /// a function body.
  pub(super) fn_depth: usize,
  /// Loop nesting depth within the innermost closure: `break` and
  /// `continue` are only valid inside a loop in the same closure.
  pub(super) loop_depth: usize,
  pub(super) exprs: Vec<Expr>,
  pub(super) expr_ranges: Vec<TextRange>,
  pub(super) closure_param_ranges: Vec<Vec<TextRange>>,
  pub(super) patterns: Vec<Pattern>,
  pub(super) pattern_ranges: Vec<TextRange>,
  pub(super) types: TypeBuilder,
  pub(super) diagnostics: Vec<Diagnostic>,
  /// Stack of in-progress `_` placeholder captures (ADR-0008): one frame
  /// per lift site (a call argument, a pipe segment, a composition),
  /// innermost last. Lowering a `_` path while a frame is open substitutes
  /// `$capture` and records the hole in the innermost frame; the lift
  /// site then wraps the result in a one-parameter closure. Boundaries
  /// (blocks, closures, `match`, containers) clear the stack so a
  /// placeholder never binds across them.
  pub(super) capture_frames: Vec<Vec<TextRange>>,
  pub(super) requires: Vec<crate::ContractClause>,
  pub(super) requires_ranges: Vec<TextRange>,
  pub(super) ensures: Vec<crate::ContractClause>,
  pub(super) ensures_ranges: Vec<TextRange>,
  pub(super) refinements: Vec<RefinementGuard>,
  pub(super) refinement_ranges: Vec<TextRange>,
  pub(super) loop_invariants: Vec<crate::LoopInvariant>,
  pub(super) loop_invariant_ranges: Vec<TextRange>,
  pub(super) casts: Vec<crate::CastSite>,
}

impl BodyBuilder {
  pub(super) fn finish(
    mut self,
    signature: Signature,
    statements: Vec<Statement>,
    tail: Option<ExprId>,
    is_block: bool,
  ) -> BodyWithSourceMap {
    let mut diagnostics = std::mem::take(&mut self.diagnostics);
    diagnostics.extend(std::mem::take(&mut self.types.diagnostics));
    BodyWithSourceMap {
      body: Body {
        params: signature.params,
        generic_params: signature.generic_params,
        generic_bounds: signature.generic_bounds,
        return_type: signature.return_type,
        is_block,
        effects: signature.effects,
        requires: self.requires,
        ensures: self.ensures,
        refinements: self.refinements,
        loop_invariants: self.loop_invariants,
        casts: self.casts,
        statements,
        tail,
        exprs: self.exprs,
        patterns: self.patterns,
        types: self.types.types,
      },
      source_map: BodySourceMap {
        diagnostics,
        expr_ranges: self.expr_ranges,
        pattern_ranges: self.pattern_ranges,
        type_ranges: self.types.ranges,
        param_ranges: signature.param_ranges,
        generic_param_ranges: signature.generic_ranges,
        closure_param_ranges: self.closure_param_ranges,
        requires_ranges: self.requires_ranges,
        ensures_ranges: self.ensures_ranges,
        refinement_ranges: self.refinement_ranges,
        loop_invariant_ranges: self.loop_invariant_ranges,
      },
    }
  }

  /// Lowers a `fn` signature into this body's arena, quietly: the item
  /// tree already reported any diagnostics for the same CST types, and
  /// module resolution checks them there, so re-reporting here would
  /// duplicate every diagnostic.
  pub(super) fn lower_fn_signature(&mut self, decl: &togi_syntax::TogiFnDeclaration) -> Signature {
    let diagnostic_count = self.types.diagnostics.len();
    let signature = lower_signature_parts(
      decl.parameters().ok(),
      decl.return_type(),
      decl.effects(),
      decl.type_parameters(),
      &mut self.types,
    );
    self.types.diagnostics.truncate(diagnostic_count);
    signature
  }

  /// Lowers a `fn`'s `#[requires(...)]` / `#[ensures(...)]` clauses
  /// (ADR-0029) into this body's arena, in source order. An attribute
  /// with no arguments or more than one is a `togi/invalid-contract`
  /// diagnostic, never a panic; the clause is then dropped.
  pub(super) fn lower_contracts(&mut self, decl: &togi_syntax::TogiFnDeclaration) {
    let Some(attributes) = decl.attributes() else {
      return;
    };
    let list = attributes.items();
    for attribute in &list {
      let name = attribute
        .name()
        .map_or_else(|_| String::new(), |name| name_text(&name));
      if name != "requires" && name != "ensures" {
        continue;
      }
      let invalid = |diagnostics: &mut Vec<Diagnostic>, message: String, range: TextRange| {
        diagnostics.push(Diagnostic::new("togi/invalid-contract", message, range));
      };
      let Some(arguments) = attribute.arguments() else {
        invalid(
          &mut self.diagnostics,
          format!("`#[{name}]` needs exactly one contract argument"),
          attribute.range(),
        );
        continue;
      };
      let items_list = arguments.items();
      let items: Vec<_> = (&items_list).into_iter().flatten().collect();
      if items.len() != 1 {
        invalid(
          &mut self.diagnostics,
          format!("`#[{name}(...)]` takes exactly one contract argument"),
          arguments.range(),
        );
        continue;
      }
      let (clause_name, expr_node) = match &items[0] {
        AnyTogiAttributeArgument::TogiAttributeAssignment(assignment) => (
          assignment.name().ok().map(|n| name_text(&n)),
          assignment.value().ok(),
        ),
        AnyTogiAttributeArgument::AnyTogiExpression(expr) => (None, Some(expr.clone())),
      };
      let Some(expr_node) = expr_node else {
        continue;
      };
      let range = expr_node.range();
      let expr = self.lower_expr(&expr_node);
      let clause = crate::ContractClause {
        name: clause_name,
        expr,
      };
      if name == "requires" {
        self.requires.push(clause);
        self.requires_ranges.push(range);
      } else {
        self.ensures.push(clause);
        self.ensures_ranges.push(range);
      }
    }
  }

  /// Lowers the refinement predicates (ADR-0029) of a `fn`'s parameter
  /// and return annotations into this body's arena, in source order:
  /// `Int where 0 <= self` written directly, nested/chained, or through
  /// a `type` alias declared in this module (`type Count = Int where
  /// 0 <= self`). The predicate keeps its `self` references; resolution
  /// binds `self` to the guarded value.
  pub(super) fn lower_refinements(
    &mut self,
    decl: &togi_syntax::TogiFnDeclaration,
    aliases: &BTreeMap<String, usize>,
    root: &togi_syntax::TogiSyntaxNode,
  ) {
    let parameters = syntax_parameters(decl.parameters().ok());
    for (index, parameter) in parameters.iter().enumerate() {
      if let Some(annotation) = parameter.type_annotation()
        && let Ok(ty) = annotation.ty()
      {
        self.collect_refinements(&ty, RefinementTarget::Param(index), aliases, root, 0);
      }
    }
    if let Some(return_type) = decl.return_type()
      && let Ok(ty) = return_type.ty()
    {
      self.collect_refinements(&ty, RefinementTarget::Return, aliases, root, 0);
    }
  }

  pub(super) fn collect_refinements(
    &mut self,
    ty: &AnyTogiType,
    target: RefinementTarget,
    aliases: &BTreeMap<String, usize>,
    root: &togi_syntax::TogiSyntaxNode,
    depth: usize,
  ) {
    if depth > 16 {
      return;
    }
    match ty {
      AnyTogiType::TogiRefinementType(refinement) => {
        if let Ok(predicate) = refinement.predicate() {
          let range = predicate.range();
          let expr = self.lower_expr(&predicate);
          self.refinements.push(RefinementGuard { target, expr });
          self.refinement_ranges.push(range);
        }
        if let Ok(inner) = refinement.ty() {
          self.collect_refinements(&inner, target, aliases, root, depth + 1);
        }
      },
      AnyTogiType::TogiParenthesizedType(parenthesized) =>
        if let Ok(inner) = parenthesized.ty() {
          self.collect_refinements(&inner, target, aliases, root, depth + 1);
        },
      AnyTogiType::TogiReferenceType(reference) => {
        let list = reference.names();
        let segments: Vec<_> = (&list).into_iter().flatten().collect();
        if segments.len() == 1 {
          let alias_name = name_text(&segments[0]);
          if let Some(&index) = aliases.get(&alias_name)
            && let Some(AnyTogiItem::TogiTypeAliasDeclaration(alias)) = cst_item_at(root, index)
            && let Ok(alias_ty) = alias.ty()
          {
            self.collect_refinements(&alias_ty, target, aliases, root, depth + 1);
          }
        }
      },
      _ => {},
    }
  }
}

impl BodyBuilder {
  pub(super) fn lower_block_expr(&mut self, block: &TogiBlockExpression) -> ExprId {
    let (statements, tail) = self.lower_block(block);
    let range = block.range();
    self.push_expr(Expr::Block { statements, tail }, range)
  }

  pub(super) fn lower_condition(&mut self, condition: &AnyTogiIfCondition) -> IfCondition {
    match condition {
      AnyTogiIfCondition::TogiExpressionCondition(expr_condition) =>
        match expr_condition.expression().ok() {
          Some(expr) => IfCondition::Expr(self.lower_expr(&expr)),
          None => IfCondition::Expr(self.unsupported_expr(
            "bogus expressions".to_owned(),
            expr_condition.range(),
            true,
          )),
        },
      AnyTogiIfCondition::TogiLetCondition(let_condition) => {
        let range = let_condition.range();
        let pattern = match let_condition.pattern().ok() {
          Some(pattern) => self.lower_pattern(&pattern),
          None => self.push_pattern(
            Pattern::Unsupported {
              message: "bogus patterns".to_owned(),
            },
            range,
          ),
        };
        let value = match let_condition.expression().ok() {
          Some(expr) => self.lower_expr(&expr),
          None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
        };
        IfCondition::Let { pattern, value }
      },
    }
  }

  /// A `for` iterable: a range (through parentheses) becomes a counting
  /// loop; anything else is a plain expression.
  pub(super) fn lower_for_iterable(&mut self, iterable: &AnyTogiExpression) -> ForIterable {
    fn range_bounds(
      expr: &AnyTogiExpression,
    ) -> Option<(AnyTogiExpression, AnyTogiExpression, bool)> {
      match expr {
        AnyTogiExpression::TogiRangeExpression(range) => range
          .start()
          .ok()
          .zip(range.end().ok())
          .map(|(start, end)| {
            let inclusive = range
              .operator()
              .is_ok_and(|token| token.text_trimmed() == "..=");
            (start, end, inclusive)
          }),
        AnyTogiExpression::TogiParenthesizedExpression(paren) => paren
          .expression()
          .ok()
          .and_then(|inner| range_bounds(&inner)),
        _ => None,
      }
    }
    if let Some((start, end, inclusive)) = range_bounds(iterable) {
      let start = self.lower_expr(&start);
      let end = self.lower_expr(&end);
      ForIterable::Range {
        start,
        end,
        inclusive,
      }
    } else {
      ForIterable::Expr(self.lower_expr(iterable))
    }
  }
}
