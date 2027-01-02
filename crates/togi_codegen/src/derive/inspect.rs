use std::fmt::Write as _;

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  ArrowFunctionBody,
  BinaryOperator,
  Expression,
  LogicalOperator,
  Statement,
  UnaryOperator,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_db::{Db, Package};
use togi_hir::{self, Body, BodySourceMap, CallArg, ExprId, ResolvedExpr};

use crate::{
  derive::{HelperImports, decl_derives_kind, derived_js_name, js_prop, js_sq},
  emitter::Emitter,
};

/// The JS expression rendering a value of type `ty` held in `expr`
/// for `Type$inspect` (ADR-0009).
pub fn inspect_expr(
  db: &dyn Db,
  package: Package,
  ty: &togi_types::Type,
  expr: &str,
  current: &str,
  imports: &mut HelperImports,
) -> String {
  let fallback = format!(
    "(typeof {expr} === 'object' && {expr} !== null ? JSON.stringify({expr}) : String({expr}))"
  );
  match ty.data() {
    togi_types::TypeData::Str => expr.to_owned(),
    togi_types::TypeData::Int
    | togi_types::TypeData::Number
    | togi_types::TypeData::Bool
    | togi_types::TypeData::BigInt => format!("String({expr})"),
    togi_types::TypeData::Unit => "'()'".to_owned(),
    togi_types::TypeData::Array(elem) => {
      let inner = inspect_expr(db, package, elem, "_v", current, imports);
      format!("('[' + {expr}.map((_v) => {inner}).join(', ') + ']')")
    },
    togi_types::TypeData::Tuple(elems) => {
      let mut out = "('['".to_owned();
      for (index, elem) in elems.iter().enumerate() {
        if index > 0 {
          out.push_str(" + ', '");
        }
        let _ = write!(
          out,
          " + {}",
          inspect_expr(
            db,
            package,
            elem,
            &format!("{expr}[{index}]"),
            current,
            imports
          )
        );
      }
      out.push_str(" + ']')");
      out
    },
    togi_types::TypeData::Record { fields, .. } => {
      if fields.is_empty() {
        return fallback;
      }
      let mut out = "('{ '".to_owned();
      for (index, (name, field_ty)) in fields.iter().enumerate() {
        if index > 0 {
          out.push_str(" + ', '");
        }
        let _ = write!(
          out,
          " + {} + ': ' + {}",
          js_sq(name),
          inspect_expr(
            db,
            package,
            field_ty,
            &js_prop(expr, name),
            current,
            imports
          )
        );
      }
      out.push_str(" + ' }')");
      out
    },
    togi_types::TypeData::Nominal { decl, args, .. }
      if decl.module == "core" && decl.name == "Option" =>
    {
      let inner_ty = args
        .first()
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      let decoded = super::ord_helper::decoded_option(&inner_ty, expr);
      format!(
        "({expr} === undefined ? 'None' : {})",
        inspect_expr(db, package, &inner_ty, &decoded, current, imports)
      )
    },
    togi_types::TypeData::Nominal { decl, .. } if decl.module != "core" => {
      if decl_derives_kind(db, package, decl, "inspect") {
        let js_name = derived_js_name(decl, "inspect", current, imports);
        format!("{js_name}({expr})")
      } else {
        fallback
      }
    },
    _ => fallback,
  }
}

impl<'a> Emitter<'a> {
  /// The `inspect` built-in used as a value (`let f = inspect`):
  /// a real callable arrow with the same formatting/throw as a
  /// direct `inspect(value, expected)` call, never `undefined`.
  #[allow(
    clippy::too_many_lines,
    reason = "formatting plus the conditional throw, in one place"
  )]
  pub fn inspect_value_expr(&self, span: Span) -> Expression<'a> {
    let formal = self.formal_params(&["value".to_owned(), "expected".to_owned()], &[], span);
    let is_object = Expression::new_binary_expression(
      span,
      Expression::new_unary_expression(
        span,
        UnaryOperator::Typeof,
        self.ident_expr(span, "value"),
        &self.builder,
      ),
      BinaryOperator::StrictEquality,
      Expression::new_string_literal(span, self.alloc("object"), None, &self.builder),
      &self.builder,
    );
    let not_null = Expression::new_binary_expression(
      span,
      self.ident_expr(span, "value"),
      BinaryOperator::StrictInequality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    );
    let formatted = self.conditional_expr(
      span,
      Expression::new_logical_expression(
        span,
        is_object,
        LogicalOperator::And,
        not_null,
        &self.builder,
      ),
      self.call_expr(
        span,
        self.member_expr(span, self.ident_expr(span, "JSON"), "stringify"),
        vec![self.ident_expr(span, "value")],
      ),
      self.call_expr(span, self.ident_expr(span, "String"), vec![
        self.ident_expr(span, "value"),
      ]),
    );
    let differs = Expression::new_binary_expression(
      span,
      self.ident_expr(span, "_actual"),
      BinaryOperator::StrictInequality,
      self.ident_expr(span, "expected"),
      &self.builder,
    );
    let message = Expression::new_binary_expression(
      span,
      Expression::new_binary_expression(
        span,
        Expression::new_string_literal(
          span,
          self.alloc("inspect failed: expected "),
          None,
          &self.builder,
        ),
        BinaryOperator::Addition,
        self.ident_expr(span, "expected"),
        &self.builder,
      ),
      BinaryOperator::Addition,
      Expression::new_binary_expression(
        span,
        Expression::new_string_literal(span, self.alloc(", got "), None, &self.builder),
        BinaryOperator::Addition,
        self.ident_expr(span, "_actual"),
        &self.builder,
      ),
      &self.builder,
    );
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(message));
    let error = Expression::new_new_expression(
      span,
      self.ident_expr(span, "Error"),
      None,
      arguments,
      &self.builder,
    );
    let body = self.function_body_boxed(span, vec![
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        "_actual",
        Some(formatted),
      ),
      Statement::new_if_statement(
        span,
        differs,
        self.block_statement(span, vec![Statement::new_throw_statement(
          span,
          error,
          &self.builder,
        )]),
        None,
        &self.builder,
      ),
    ]);
    Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::FunctionBody(body),
      &self.builder,
    )
  }

  /// Emits an `inspect(value, expected)` call (ADR-0032) into
  /// `sink` as a conditional throw; returns whether `callee` was
  /// the built-in.
  #[allow(
    clippy::too_many_lines,
    reason = "formatting plus the conditional throw, in one place"
  )]
  pub fn emit_inspect_call(
    &mut self,
    span: Span,
    callee: ExprId,
    args: &[CallArg],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> bool {
    if !matches!(
      self.expr_resolved.get(&callee.0),
      Some(ResolvedExpr::InspectBuiltin)
    ) {
      return false;
    }
    let mut positional = args.iter().filter_map(|arg| match arg {
      CallArg::Positional(value) => Some(*value),
      _ => None,
    });
    let value_id = positional.next();
    let expected_id = positional.next();
    if let (Some(value_id), Some(expected_id)) = (value_id, expected_id) {
      let value_temp = self.fresh_temp();
      let value_expr = self.lower_expr(body, map, value_id, sink);
      sink.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &value_temp,
        Some(value_expr),
      ));
      let expected_temp = self.fresh_temp();
      let expected_expr = self.lower_expr(body, map, expected_id, sink);
      sink.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &expected_temp,
        Some(expected_expr),
      ));
      let typeof_value = Expression::new_unary_expression(
        span,
        UnaryOperator::Typeof,
        self.ident_expr(span, &value_temp),
        &self.builder,
      );
      let is_object = Expression::new_binary_expression(
        span,
        typeof_value,
        BinaryOperator::StrictEquality,
        Expression::new_string_literal(span, self.alloc("object"), None, &self.builder),
        &self.builder,
      );
      let not_null = Expression::new_binary_expression(
        span,
        self.ident_expr(span, &value_temp),
        BinaryOperator::StrictInequality,
        Expression::new_null_literal(span, &self.builder),
        &self.builder,
      );
      let formatted = self.conditional_expr(
        span,
        Expression::new_logical_expression(
          span,
          is_object,
          LogicalOperator::And,
          not_null,
          &self.builder,
        ),
        self.call_expr(
          span,
          self.member_expr(span, self.ident_expr(span, "JSON"), "stringify"),
          vec![self.ident_expr(span, &value_temp)],
        ),
        self.call_expr(span, self.ident_expr(span, "String"), vec![
          self.ident_expr(span, &value_temp),
        ]),
      );
      let actual_temp = self.fresh_temp();
      sink.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &actual_temp,
        Some(formatted),
      ));
      let differs = Expression::new_binary_expression(
        span,
        self.ident_expr(span, &actual_temp),
        BinaryOperator::StrictInequality,
        self.ident_expr(span, &expected_temp),
        &self.builder,
      );
      let message = Expression::new_binary_expression(
        span,
        Expression::new_binary_expression(
          span,
          Expression::new_string_literal(
            span,
            self.alloc("inspect failed: expected "),
            None,
            &self.builder,
          ),
          BinaryOperator::Addition,
          self.ident_expr(span, &expected_temp),
          &self.builder,
        ),
        BinaryOperator::Addition,
        Expression::new_binary_expression(
          span,
          Expression::new_string_literal(span, self.alloc(", got "), None, &self.builder),
          BinaryOperator::Addition,
          self.ident_expr(span, &actual_temp),
          &self.builder,
        ),
        &self.builder,
      );
      let mut arguments = ArenaVec::new_in(&self.builder);
      arguments.push(Argument::from(message));
      let error = Expression::new_new_expression(
        span,
        self.ident_expr(span, "Error"),
        None,
        arguments,
        &self.builder,
      );
      sink.push(Statement::new_if_statement(
        span,
        differs,
        self.block_statement(span, vec![Statement::new_throw_statement(
          span,
          error,
          &self.builder,
        )]),
        None,
        &self.builder,
      ));
    }
    true
  }
}
