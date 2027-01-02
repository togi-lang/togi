//! Built-in bound evidence (ADR-0007 style, bounds proposal
//! Decision 1): a generic function/method with `generic_bounds`
//! takes one trailing plain-function parameter per `(parameter,
//! bound)` pair before `$h` — `$eq_T: (a, b) => bool`,
//! `$ord_T: (a, b) => -1 | 0 | 1`, `$hash_T: (a) => number`,
//! `$inspect_T: (a) => string`. Call sites pass the evidence for
//! the instantiated type: a scalar comparison, the derived
//! `Type$eq`/`Type$cmp`/`Type$hash`/`Type$inspect` helper, a
//! structural arrow for collections, or the enclosing function's
//! own forwarded evidence parameter. The specs each call site
//! needs are computed in [`Emitter::compute_bound_specs`] while
//! the body's resolution tables load (the one place a `Db` is in
//! hand), keyed by call-expression arena index.

use std::collections::{BTreeMap, BTreeSet};

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  ArrayExpressionElement,
  ArrowFunctionBody,
  BinaryOperator,
  Expression,
  ForStatementInit,
  IdentifierReference,
  SimpleAssignmentTarget,
  Statement,
  UpdateOperator,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_db::{Db, Package, SourceFile};
use togi_hir::{self, Body, BodySourceMap, BuiltinBound, CallArg, Expr, ExprId, Item};
use togi_types::TypeData;

use crate::{
  derive::eq::{EqOperand, EqShape},
  emitter::{Emitter, span_of},
};

/// The seed of every FNV-1a hash expression here (`2166136261`).
const HASH_SEED: &str = "2166136261";
/// The FNV prime every mix step multiplies by.
const HASH_PRIME: &str = "16777619";

impl<'a> Emitter<'a> {
  /// The bound-evidence parameter name for `(param, bound)` in
  /// scope, if this function declares that bound on that parameter.
  pub fn bound_param_name(&self, param: &str, bound: BuiltinBound) -> Option<String> {
    self
      .bound_param_names
      .get(&(param.to_owned(), bound.as_str()))
      .cloned()
  }

  /// The evidence parameter name `ty` forwards to when `ty` is a
  /// generic parameter carrying `bound` in this function.
  pub fn param_bound_name(&self, ty: &togi_types::Type, bound: BuiltinBound) -> Option<String> {
    match ty.data() {
      TypeData::Param { name, .. } => self.bound_param_name(name, bound),
      _ => None,
    }
  }

  /// Appends the bound-evidence arguments recorded for the call at
  /// `call_id` (before any `$h` handlers argument the caller
  /// appends next).
  pub fn append_bound_evidence(
    &mut self,
    span: Span,
    call_id: ExprId,
    arguments: &mut ArenaVec<'a, Argument<'a>>,
  ) {
    let Some(specs) = self.bound_calls.get(&call_id.0).cloned() else {
      return;
    };
    for (bound, ty) in &specs {
      let evidence = self.bound_evidence_expr(span, *bound, ty);
      arguments.push(Argument::from(evidence));
    }
  }

  /// Wraps a plain bounded function value in a forwarding closure
  /// `(a, b) => callee(a, b, <evidence>…)`, like a bound method
  /// value, so the evidence for its instantiated types (recorded
  /// in [`Self::bound_values`] from its function type) is supplied
  /// where the value is formed rather than at each later call
  /// through a variable or callback slot. Method values already
  /// wrap themselves and pass through unchanged, as do values
  /// with no recorded specs (direct callees never reach here with
  /// specs: their call site appends the evidence).
  pub fn wrap_bound_value(
    &mut self,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    if self.method_values.contains_key(&id.0) {
      return value;
    }
    let Some(specs) = self.bound_values.get(&id.0).cloned() else {
      return value;
    };
    let Some(param_count) = self.expr_types.get(&id.0).and_then(|ty| match ty.data() {
      TypeData::Function { params, .. } => Some(params.len()),
      _ => None,
    }) else {
      return value;
    };
    let needs_evidence = self.expr_needs_evidence(id);
    let mut names: Vec<String> = (0 .. param_count).map(|_| self.fresh_temp()).collect();
    if needs_evidence {
      names.push(self.evidence_name_after(None));
    }
    let formal = self.formal_params(&names, &[], span);
    let mut arguments = ArenaVec::new_in(&self.builder);
    for name in &names[.. param_count] {
      arguments.push(Argument::from(self.ident_expr(span, name)));
    }
    for (bound, ty) in &specs {
      let evidence = self.bound_evidence_expr(span, *bound, ty);
      arguments.push(Argument::from(evidence));
    }
    if needs_evidence {
      arguments.push(Argument::from(self.ident_expr(span, &names[param_count])));
    }
    let call = Expression::new_call_expression(span, value, None, arguments, false, &self.builder);
    Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::from(call),
      &self.builder,
    )
  }

  /// The two-parameter arrow `(x, y) => body`.
  fn two_param_arrow(&self, span: Span, x: &str, y: &str, body: Expression<'a>) -> Expression<'a> {
    let formal = self.formal_params(&[x.to_owned(), y.to_owned()], &[], span);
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

  /// The one-parameter arrow `(x) => body`.
  fn one_param_arrow_expr(&self, span: Span, x: &str, body: Expression<'a>) -> Expression<'a> {
    let formal = self.formal_params(&[x.to_owned()], &[], span);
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

  /// `(x) => { statements }` applied to `args`: an immediately
  /// invoked block arrow (the statement form of a comparator or
  /// hash over composite shapes).
  fn block_iife(
    &self,
    span: Span,
    params: &[String],
    args: Vec<Expression<'a>>,
    statements: Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let formal = self.formal_params(params, &[], span);
    let arrow = Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::FunctionBody(self.function_body_boxed(span, statements)),
      &self.builder,
    );
    self.call_expr(span, arrow, args)
  }

  fn return_stmt(&self, span: Span, expr: Expression<'a>) -> Statement<'a> {
    Statement::new_return_statement(span, Some(expr), &self.builder)
  }

  fn neg_one(&self, span: Span) -> Expression<'a> {
    self.lower_number(span, "-1")
  }

  fn zero(&self, span: Span) -> Expression<'a> {
    self.lower_number(span, "0")
  }

  fn one(&self, span: Span) -> Expression<'a> {
    self.lower_number(span, "1")
  }

  /// `(a < b ? -1 : a > b ? 1 : 0)` for rebuilt operands: the
  /// scalar three-way comparison JavaScript's `<` already orders.
  fn scalar_cmp(&self, span: Span, l: &EqOperand, r: &EqOperand) -> Expression<'a> {
    let less = Expression::new_binary_expression(
      span,
      self.eq_operand_expr(span, l),
      BinaryOperator::LessThan,
      self.eq_operand_expr(span, r),
      &self.builder,
    );
    let greater = Expression::new_binary_expression(
      span,
      self.eq_operand_expr(span, l),
      BinaryOperator::GreaterThan,
      self.eq_operand_expr(span, r),
      &self.builder,
    );
    self.conditional_expr(
      span,
      less,
      self.neg_one(span),
      self.conditional_expr(span, greater, self.one(span), self.zero(span)),
    )
  }

  /// Total-order `Number` comparison: `NaN` sorts last (both `NaN`
  /// are equal), so the comparator is a strict weak ordering for
  /// V8 `TimSort` even when either operand is `NaN`. Mirror of
  /// `OrdStr::number_scalar` in `ord_helper.rs`.
  fn number_cmp(&self, span: Span, l: &EqOperand, r: &EqOperand) -> Expression<'a> {
    let is_nan_l = || {
      self.call_expr(
        span,
        self.member_expr(span, self.ident_expr(span, "Number"), "isNaN"),
        vec![self.eq_operand_expr(span, l)],
      )
    };
    let is_nan_r = || {
      self.call_expr(
        span,
        self.member_expr(span, self.ident_expr(span, "Number"), "isNaN"),
        vec![self.eq_operand_expr(span, r)],
      )
    };
    self.conditional_expr(
      span,
      is_nan_l(),
      self.conditional_expr(span, is_nan_r(), self.zero(span), self.one(span)),
      self.conditional_expr(
        span,
        is_nan_r(),
        self.neg_one(span),
        self.scalar_cmp(span, l, r),
      ),
    )
  }

  /// The evidence expression for `bound` on `ty`: the forwarded
  /// parameter for a bounded generic parameter, the derived
  /// helper for a deriving nominal (bare, or wrapped with
  /// comparator arrows for its generic arguments), `String` for
  /// inspectable scalars, or a structural arrow.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per bound and shape, like eq_expr"
  )]
  pub fn bound_evidence_expr(
    &mut self,
    span: Span,
    bound: BuiltinBound,
    ty: &togi_types::Type,
  ) -> Expression<'a> {
    if let Some(name) = self.param_bound_name(ty, bound) {
      return self.ident_expr(span, &name);
    }
    match bound {
      BuiltinBound::Eq => {
        if let TypeData::Nominal { decl, .. } = ty.data()
          && let Some(shape) = self.eq_shape_for(ty)
        {
          let generic_params = match &shape {
            EqShape::Struct { generic_params, .. } | EqShape::Enum { generic_params, .. } =>
              generic_params.clone(),
          };
          if generic_params.is_empty() {
            return self.method_fn_expr(span, &format!("{}$eq", decl.name), &decl.module);
          }
        }
        let x = self.fresh_temp();
        let y = self.fresh_temp();
        let body = self.eq_expr(
          span,
          ty,
          &EqOperand::Name(x.clone()),
          &EqOperand::Name(y.clone()),
          0,
        );
        self.two_param_arrow(span, &x, &y, body)
      },
      BuiltinBound::Ord => {
        if let TypeData::Nominal { decl, args, .. } = ty.data()
          && args.is_empty()
          && self.ord_shape_for(ty).is_some()
        {
          return self.method_fn_expr(span, &format!("{}$cmp", decl.name), &decl.module);
        }
        let x = self.fresh_temp();
        let y = self.fresh_temp();
        let body = self.cmp_expr(
          span,
          ty,
          &EqOperand::Name(x.clone()),
          &EqOperand::Name(y.clone()),
          0,
        );
        self.two_param_arrow(span, &x, &y, body)
      },
      BuiltinBound::Hash => {
        if let TypeData::Nominal { decl, .. } = ty.data()
          && self
            .hash_nominals
            .contains(&(decl.module.clone(), decl.name.clone()))
        {
          return self.method_fn_expr(span, &format!("{}$hash", decl.name), &decl.module);
        }
        let x = self.fresh_temp();
        let body = self.hash_expr(span, ty, &EqOperand::Name(x.clone()), 0);
        self.one_param_arrow_expr(span, &x, body)
      },
      BuiltinBound::Inspect => match ty.data() {
        TypeData::Str
        | TypeData::Int
        | TypeData::Number
        | TypeData::BigInt
        | TypeData::Bool
        | TypeData::Literal(_) => self.ident_expr(span, "String"),
        TypeData::Unit => {
          let x = self.fresh_temp();
          let body = Expression::new_string_literal(span, self.alloc("()"), None, &self.builder);
          self.one_param_arrow_expr(span, &x, body)
        },
        TypeData::Nominal { decl, .. }
          if decl.module != "core"
            && self
              .inspect_nominals
              .contains(&(decl.module.clone(), decl.name.clone())) =>
          self.method_fn_expr(span, &format!("{}$inspect", decl.name), &decl.module),
        _ => {
          let x = self.fresh_temp();
          let body = self.inspect_evidence_body(span, ty, &x);
          self.one_param_arrow_expr(span, &x, body)
        },
      },
    }
  }

  /// The string expression an `Inspect` evidence arrow returns
  /// for a composite `ty` held in the name `x` (the AST mirror of
  /// the string `inspect_expr`).
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per composite shape, like inspect_expr"
  )]
  fn inspect_evidence_body(
    &mut self,
    span: Span,
    ty: &togi_types::Type,
    x: &str,
  ) -> Expression<'a> {
    let fallback = |emitter: &Self| {
      let is_object = Expression::new_binary_expression(
        span,
        Expression::new_unary_expression(
          span,
          oxc_ast::ast::UnaryOperator::Typeof,
          emitter.ident_expr(span, x),
          &emitter.builder,
        ),
        BinaryOperator::StrictEquality,
        Expression::new_string_literal(span, emitter.alloc("object"), None, &emitter.builder),
        &emitter.builder,
      );
      let not_null = Expression::new_binary_expression(
        span,
        emitter.ident_expr(span, x),
        BinaryOperator::StrictInequality,
        Expression::new_null_literal(span, &emitter.builder),
        &emitter.builder,
      );
      emitter.conditional_expr(
        span,
        Expression::new_logical_expression(
          span,
          is_object,
          oxc_ast::ast::LogicalOperator::And,
          not_null,
          &emitter.builder,
        ),
        emitter.call_expr(
          span,
          emitter.member_expr(span, emitter.ident_expr(span, "JSON"), "stringify"),
          vec![emitter.ident_expr(span, x)],
        ),
        emitter.call_expr(span, emitter.ident_expr(span, "String"), vec![
          emitter.ident_expr(span, x),
        ]),
      )
    };
    match ty.data() {
      TypeData::Array(elem) => {
        let elem = (**elem).clone();
        let v = self.fresh_temp();
        let inner_evidence = self.bound_evidence_expr(span, BuiltinBound::Inspect, &elem);
        let mapped = self.call_expr(
          span,
          self.member_expr(span, self.ident_expr(span, x), "map"),
          vec![self.one_param_arrow_expr(
            span,
            &v,
            self.call_expr(span, inner_evidence, vec![self.ident_expr(span, &v)]),
          )],
        );
        let joined = self.call_expr(span, self.member_expr(span, mapped, "join"), vec![
          Expression::new_string_literal(span, self.alloc(", "), None, &self.builder),
        ]);
        Expression::new_binary_expression(
          span,
          Expression::new_binary_expression(
            span,
            Expression::new_string_literal(span, self.alloc("["), None, &self.builder),
            BinaryOperator::Addition,
            joined,
            &self.builder,
          ),
          BinaryOperator::Addition,
          Expression::new_string_literal(span, self.alloc("]"), None, &self.builder),
          &self.builder,
        )
      },
      TypeData::Tuple(elems) => {
        let mut out = Expression::new_string_literal(span, self.alloc("["), None, &self.builder);
        for (index, elem) in elems.iter().enumerate() {
          if index > 0 {
            out = Expression::new_binary_expression(
              span,
              out,
              BinaryOperator::Addition,
              Expression::new_string_literal(span, self.alloc(", "), None, &self.builder),
              &self.builder,
            );
          }
          let evidence = self.bound_evidence_expr(span, BuiltinBound::Inspect, elem);
          let operand = Expression::new_computed_member_expression(
            span,
            self.ident_expr(span, x),
            self.lower_number(span, &index.to_string()),
            false,
            &self.builder,
          );
          out = Expression::new_binary_expression(
            span,
            out,
            BinaryOperator::Addition,
            self.call_expr(span, evidence, vec![operand]),
            &self.builder,
          );
        }
        Expression::new_binary_expression(
          span,
          out,
          BinaryOperator::Addition,
          Expression::new_string_literal(span, self.alloc("]"), None, &self.builder),
          &self.builder,
        )
      },
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Option" => {
        let inner = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let evidence = self.bound_evidence_expr(span, BuiltinBound::Inspect, &inner);
        let decoded = self.decode_option_expr(span, &inner, || self.ident_expr(span, x));
        let rendered = self.call_expr(span, evidence, vec![decoded]);
        self.conditional_expr(
          span,
          Expression::new_binary_expression(
            span,
            self.ident_expr(span, x),
            BinaryOperator::StrictEquality,
            self.undefined_expr(span),
            &self.builder,
          ),
          Expression::new_string_literal(span, self.alloc("None"), None, &self.builder),
          rendered,
        )
      },
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Result" => {
        let ok_ty = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let err_ty = args
          .get(1)
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let ok_evidence = self.bound_evidence_expr(span, BuiltinBound::Inspect, &ok_ty);
        let err_evidence = self.bound_evidence_expr(span, BuiltinBound::Inspect, &err_ty);
        let ok_rendered = self.call_expr(span, ok_evidence, vec![self.member_expr(
          span,
          self.ident_expr(span, x),
          "value",
        )]);
        let err_rendered = self.call_expr(span, err_evidence, vec![self.member_expr(
          span,
          self.ident_expr(span, x),
          "error",
        )]);
        self.conditional_expr(
          span,
          self.member_expr(span, self.ident_expr(span, x), "ok"),
          ok_rendered,
          err_rendered,
        )
      },
      _ => fallback(self),
    }
  }

  /// Whether `<`/`<=`/`>`/`>=` on `ty` orders through `Ord`
  /// evidence rather than JavaScript's `<`: a bounded generic
  /// parameter, or a nominal deriving `Ord` (mirrors the type
  /// checker's `ordering_via_ord`).
  pub fn ordering_via_cmp(&self, ty: &togi_types::Type) -> bool {
    match ty.data() {
      TypeData::Param { name, .. } => self.bound_param_name(name, BuiltinBound::Ord).is_some(),
      TypeData::Nominal { decl, .. } if decl.module != "core" => self
        .ord_shapes
        .contains_key(&(decl.module.clone(), decl.name.clone())),
      _ => false,
    }
  }

  /// Calls the `Inspect` evidence for `ty` on an already-lowered
  /// `value` (string interpolation of a non-scalar).
  pub fn inspect_call(
    &mut self,
    span: Span,
    ty: &togi_types::Type,
    value: Expression<'a>,
  ) -> Expression<'a> {
    let evidence = self.bound_evidence_expr(span, BuiltinBound::Inspect, ty);
    self.call_expr(span, evidence, vec![value])
  }

  /// Whether interpolating a value of `ty` must route through
  /// `Inspect` evidence: scalars print directly; everything the
  /// type checker admits for interpolation beyond them (a bounded
  /// parameter, a deriving nominal, a collection of inspectable
  /// parts) would otherwise print `[object Object]`.
  pub fn template_needs_inspect(&self, ty: &togi_types::Type) -> bool {
    match ty.data() {
      TypeData::Int
      | TypeData::Number
      | TypeData::Str
      | TypeData::Bool
      | TypeData::BigInt
      | TypeData::Literal(_)
      | TypeData::Var(_)
      | TypeData::Extern
      | TypeData::Unknown
      | TypeData::Function { .. }
      | TypeData::Never
      | TypeData::Promise(_)
      | TypeData::Set(_)
      | TypeData::Map(..)
      | TypeData::Record { .. }
      | TypeData::Union(_) => false,
      TypeData::Unit | TypeData::Param { .. } | TypeData::Array(_) | TypeData::Tuple(_) => true,
      TypeData::Nominal { decl, .. } if decl.module == "core" => {
        matches!(decl.name.as_str(), "Option" | "Result")
      },
      TypeData::Nominal { decl, .. } => self
        .inspect_nominals
        .contains(&(decl.module.clone(), decl.name.clone())),
    }
  }

  /// The three-way comparison (`-1`, `0` or `1`) of two rebuilt
  /// operands of type `ty`: the AST mirror of the string
  /// `OrdStr::expr` in `ord_helper.rs`.
  #[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "one arm per type shape, like eq_expr; l, r are the compared operands"
  )]
  pub fn cmp_expr(
    &mut self,
    span: Span,
    ty: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    if depth > 64 {
      let arrow = Expression::new_arrow_function_expression(
        span,
        false,
        None,
        self.formal_params(&[], &[], span),
        None,
        ArrowFunctionBody::FunctionBody(self.function_body_boxed(span, vec![
          self.throw_statement(
            span,
            togi_hir::NeverKind::Panic,
            Some(Expression::new_string_literal(
              span,
              self.alloc("togi: #[derive(Ord)] comparison exceeded the maximum nesting depth (64)"),
              None,
              &self.builder,
            )),
          ),
        ])),
        &self.builder,
      );
      return self.call_expr(span, arrow, Vec::new());
    }
    match ty.data() {
      TypeData::Param { name, .. } => self.bound_param_name(name, BuiltinBound::Ord).map_or_else(
        || self.scalar_cmp(span, l, r),
        |evidence| {
          self.call_expr(span, self.ident_expr(span, &evidence), vec![
            self.eq_operand_expr(span, l),
            self.eq_operand_expr(span, r),
          ])
        },
      ),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Option" => {
        let inner = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let da = self.fresh_temp();
        let db = self.fresh_temp();
        let decoded_l = if inner.may_be_empty() {
          self.decode_option_expr(span, &inner, || self.eq_operand_expr(span, l))
        } else {
          self.eq_operand_expr(span, l)
        };
        let decoded_r = if inner.may_be_empty() {
          self.decode_option_expr(span, &inner, || self.eq_operand_expr(span, r))
        } else {
          self.eq_operand_expr(span, r)
        };
        let inner_cmp = self.cmp_expr(
          span,
          &inner,
          &EqOperand::Name(da.clone()),
          &EqOperand::Name(db.clone()),
          depth + 1,
        );
        let left_none = Expression::new_binary_expression(
          span,
          self.ident_expr(span, &da),
          BinaryOperator::StrictEquality,
          self.undefined_expr(span),
          &self.builder,
        );
        let right_none = Expression::new_binary_expression(
          span,
          self.ident_expr(span, &db),
          BinaryOperator::StrictEquality,
          self.undefined_expr(span),
          &self.builder,
        );
        let none_rank =
          self.conditional_expr(span, right_none, self.zero(span), self.neg_one(span));
        let statements = vec![
          Statement::new_if_statement(
            span,
            left_none,
            self.block_statement(span, vec![self.return_stmt(span, none_rank)]),
            None,
            &self.builder,
          ),
          Statement::new_if_statement(
            span,
            Expression::new_binary_expression(
              span,
              self.ident_expr(span, &db),
              BinaryOperator::StrictEquality,
              self.undefined_expr(span),
              &self.builder,
            ),
            self.block_statement(span, vec![self.return_stmt(span, self.one(span))]),
            None,
            &self.builder,
          ),
          self.return_stmt(span, inner_cmp),
        ];
        self.block_iife(span, &[da, db], vec![decoded_l, decoded_r], statements)
      },
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Result" => {
        let ok_ty = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let err_ty = args
          .get(1)
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let l_ok =
          |emitter: &Self| emitter.member_expr(span, emitter.eq_operand_expr(span, l), "ok");
        let differs = Expression::new_binary_expression(
          span,
          l_ok(self),
          BinaryOperator::StrictInequality,
          self.member_expr(span, self.eq_operand_expr(span, r), "ok"),
          &self.builder,
        );
        let rank = self.conditional_expr(span, l_ok(self), self.neg_one(span), self.one(span));
        let value_cmp = self.cmp_expr(
          span,
          &ok_ty,
          &EqOperand::Field(Box::new(l.clone()), "value".to_owned()),
          &EqOperand::Field(Box::new(r.clone()), "value".to_owned()),
          depth + 1,
        );
        let error_cmp = self.cmp_expr(
          span,
          &err_ty,
          &EqOperand::Field(Box::new(l.clone()), "error".to_owned()),
          &EqOperand::Field(Box::new(r.clone()), "error".to_owned()),
          depth + 1,
        );
        let same_rank = self.conditional_expr(span, l_ok(self), value_cmp, error_cmp);
        self.conditional_expr(span, differs, rank, same_rank)
      },
      TypeData::Nominal { decl, args, .. } => {
        let Some(shape) = self.ord_shape_for(ty) else {
          return self.scalar_cmp(span, l, r);
        };
        let generic_params = match &shape {
          EqShape::Struct { generic_params, .. } | EqShape::Enum { generic_params, .. } =>
            generic_params.clone(),
        };
        let callee = self.method_fn_expr(span, &format!("{}$cmp", decl.name), &decl.module);
        let mut call_args = vec![self.eq_operand_expr(span, l), self.eq_operand_expr(span, r)];
        for (index, _) in generic_params.iter().enumerate() {
          let arg_ty = args
            .get(index)
            .cloned()
            .unwrap_or_else(togi_types::Type::unknown);
          let x = self.fresh_temp();
          let y = self.fresh_temp();
          let body = self.cmp_expr(
            span,
            &arg_ty,
            &EqOperand::Name(x.clone()),
            &EqOperand::Name(y.clone()),
            depth + 1,
          );
          call_args.push(self.two_param_arrow(span, &x, &y, body));
        }
        self.call_expr(span, callee, call_args)
      },
      TypeData::Array(elem) => {
        let elem = (**elem).clone();
        let da = self.fresh_temp();
        let db = self.fresh_temp();
        let n = self.fresh_temp();
        let i = self.fresh_temp();
        let c = self.fresh_temp();
        let elem_cmp = self.cmp_expr(
          span,
          &elem,
          &EqOperand::IndexName(Box::new(EqOperand::Name(da.clone())), i.clone()),
          &EqOperand::IndexName(Box::new(EqOperand::Name(db.clone())), i.clone()),
          depth + 1,
        );
        let init = ForStatementInit::VariableDeclaration(self.variable_declaration_boxed(
          span,
          VariableDeclarationKind::Let,
          &i,
          Some(self.zero(span)),
        ));
        let test = Expression::new_binary_expression(
          span,
          self.ident_expr(span, &i),
          BinaryOperator::LessThan,
          self.ident_expr(span, &n),
          &self.builder,
        );
        let update_target = SimpleAssignmentTarget::AssignmentTargetIdentifier(
          IdentifierReference::boxed(span, self.ident(&i), &self.builder),
        );
        let update = Expression::new_update_expression(
          span,
          UpdateOperator::Increment,
          false,
          update_target,
          &self.builder,
        );
        let length = |emitter: &Self, name: &str| {
          emitter.member_expr(span, emitter.ident_expr(span, name), "length")
        };
        let statements = vec![
          self.variable_statement(
            span,
            VariableDeclarationKind::Const,
            &n,
            Some(self.call_expr(
              span,
              self.member_expr(span, self.ident_expr(span, "Math"), "min"),
              vec![length(self, &da), length(self, &db)],
            )),
          ),
          Statement::new_for_statement(
            span,
            Some(init),
            Some(test),
            Some(update),
            self.block_statement(span, vec![
              self.variable_statement(span, VariableDeclarationKind::Const, &c, Some(elem_cmp)),
              Statement::new_if_statement(
                span,
                Expression::new_binary_expression(
                  span,
                  self.ident_expr(span, &c),
                  BinaryOperator::StrictInequality,
                  self.zero(span),
                  &self.builder,
                ),
                self.block_statement(span, vec![
                  self.return_stmt(span, self.ident_expr(span, &c)),
                ]),
                None,
                &self.builder,
              ),
            ]),
            &self.builder,
          ),
          self.return_stmt(
            span,
            self.conditional_expr(
              span,
              Expression::new_binary_expression(
                span,
                length(self, &da),
                BinaryOperator::LessThan,
                length(self, &db),
                &self.builder,
              ),
              self.neg_one(span),
              self.conditional_expr(
                span,
                Expression::new_binary_expression(
                  span,
                  length(self, &da),
                  BinaryOperator::GreaterThan,
                  length(self, &db),
                  &self.builder,
                ),
                self.one(span),
                self.zero(span),
              ),
            ),
          ),
        ];
        self.block_iife(
          span,
          &[da, db],
          vec![self.eq_operand_expr(span, l), self.eq_operand_expr(span, r)],
          statements,
        )
      },
      TypeData::Tuple(elems) => {
        let parts: Vec<(togi_types::Type, EqOperand, EqOperand)> = elems
          .iter()
          .enumerate()
          .map(|(index, ty)| {
            (
              ty.clone(),
              EqOperand::Index(Box::new(l.clone()), index),
              EqOperand::Index(Box::new(r.clone()), index),
            )
          })
          .collect();
        self.cmp_sequential(span, &parts, l, r, depth)
      },
      TypeData::Record { fields, .. } => {
        let parts: Vec<(togi_types::Type, EqOperand, EqOperand)> = fields
          .iter()
          .map(|(name, ty)| {
            (
              ty.clone(),
              EqOperand::Field(Box::new(l.clone()), name.clone()),
              EqOperand::Field(Box::new(r.clone()), name.clone()),
            )
          })
          .collect();
        self.cmp_sequential(span, &parts, l, r, depth)
      },
      TypeData::Set(elem) => {
        let elem = (**elem).clone();
        self.cmp_spread_array(span, &togi_types::Type::array(elem), l, r, depth)
      },
      TypeData::Map(key_ty, value_ty) => {
        let pair = togi_types::Type::tuple(vec![(**key_ty).clone(), (**value_ty).clone()]);
        self.cmp_spread_array(span, &togi_types::Type::array(pair), l, r, depth)
      },
      TypeData::Number => self.number_cmp(span, l, r),
      TypeData::Union(members) if super::ord_helper::union_contains_number(members) =>
        self.number_cmp(span, l, r),
      _ => self.scalar_cmp(span, l, r),
    }
  }

  /// Lexicographic comparison over `[...l]` / `[...r]` (the
  /// iteration order of a `Set`/`Map`): binds both spreads to
  /// fresh names, then compares them as arrays.
  fn cmp_spread_array(
    &mut self,
    span: Span,
    array_ty: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    let da = self.fresh_temp();
    let db = self.fresh_temp();
    let body = self.cmp_expr(
      span,
      array_ty,
      &EqOperand::Name(da.clone()),
      &EqOperand::Name(db.clone()),
      depth + 1,
    );
    self.block_iife(
      span,
      &[da, db],
      vec![
        self.spread_array_expr(span, self.eq_operand_expr(span, l)),
        self.spread_array_expr(span, self.eq_operand_expr(span, r)),
      ],
      vec![self.return_stmt(span, body)],
    )
  }

  /// `[...value]`: an iterable expression as an array.
  fn spread_array_expr(&self, span: Span, value: Expression<'a>) -> Expression<'a> {
    let mut elements = ArenaVec::new_in(&self.builder);
    elements.push(ArrayExpressionElement::new_spread_element(
      span,
      value,
      &self.builder,
    ));
    Expression::new_array_expression(span, elements, &self.builder)
  }

  /// First-nonzero-wins comparison over `(type, left, right)`
  /// parts, inside one immediately-invoked block arrow.
  fn cmp_sequential(
    &mut self,
    span: Span,
    parts: &[(togi_types::Type, EqOperand, EqOperand)],
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    if parts.is_empty() {
      return self.zero(span);
    }
    let da = self.fresh_temp();
    let db = self.fresh_temp();
    let mut statements = Vec::new();
    for (ty, part_l, part_r) in parts {
      let c = self.fresh_temp();
      let part_cmp = self.cmp_expr(
        span,
        ty,
        &reroot_operand(part_l, &da),
        &reroot_operand(part_r, &db),
        depth + 1,
      );
      statements.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &c,
        Some(part_cmp),
      ));
      statements.push(Statement::new_if_statement(
        span,
        Expression::new_binary_expression(
          span,
          self.ident_expr(span, &c),
          BinaryOperator::StrictInequality,
          self.zero(span),
          &self.builder,
        ),
        self.block_statement(span, vec![
          self.return_stmt(span, self.ident_expr(span, &c)),
        ]),
        None,
        &self.builder,
      ));
    }
    statements.push(self.return_stmt(span, self.zero(span)));
    self.block_iife(
      span,
      &[da, db],
      vec![self.eq_operand_expr(span, l), self.eq_operand_expr(span, r)],
      statements,
    )
  }

  /// `Math.imul(h ^ n >>> 0, 16777619)`: one FNV-1a mix step.
  fn mix_step(&self, span: Span, h: Expression<'a>, n: Expression<'a>) -> Expression<'a> {
    let shifted = Expression::new_binary_expression(
      span,
      n,
      BinaryOperator::ShiftRightZeroFill,
      self.zero(span),
      &self.builder,
    );
    let mixed = Expression::new_binary_expression(
      span,
      h,
      BinaryOperator::BitwiseXOR,
      shifted,
      &self.builder,
    );
    self.call_expr(
      span,
      self.member_expr(span, self.ident_expr(span, "Math"), "imul"),
      vec![mixed, self.lower_number(span, HASH_PRIME)],
    )
  }

  /// The hash (`number`) of a rebuilt operand of type `ty`.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per type shape, like hash_stmts"
  )]
  pub fn hash_expr(
    &mut self,
    span: Span,
    ty: &togi_types::Type,
    op: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    if depth > 64 {
      return self.zero(span);
    }
    match ty.data() {
      TypeData::Param { name, .. } => match self.bound_param_name(name, BuiltinBound::Hash) {
        Some(evidence) => self.call_expr(span, self.ident_expr(span, &evidence), vec![
          self.eq_operand_expr(span, op),
        ]),
        None => self.hash_string(span, op),
      },
      TypeData::Nominal { decl, .. } if decl.module != "core" => {
        if self
          .hash_nominals
          .contains(&(decl.module.clone(), decl.name.clone()))
        {
          let callee = self.method_fn_expr(span, &format!("{}$hash", decl.name), &decl.module);
          self.call_expr(span, callee, vec![self.eq_operand_expr(span, op)])
        } else {
          self.hash_string(span, op)
        }
      },
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Option" => {
        let inner = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let inner_hash = self.hash_expr(span, &inner, op, depth + 1);
        let present = self.mix_step(span, self.lower_number(span, HASH_SEED), inner_hash);
        let absent = self.mix_step(
          span,
          self.lower_number(span, HASH_SEED),
          self.lower_number(span, "2654435761"),
        );
        self.conditional_expr(
          span,
          Expression::new_binary_expression(
            span,
            self.eq_operand_expr(span, op),
            BinaryOperator::StrictEquality,
            self.undefined_expr(span),
            &self.builder,
          ),
          absent,
          present,
        )
      },
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Result" => {
        let ok_ty = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let err_ty = args
          .get(1)
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let ok_hash = self.hash_expr(
          span,
          &ok_ty,
          &EqOperand::Field(Box::new(op.clone()), "value".to_owned()),
          depth + 1,
        );
        let err_hash = self.hash_expr(
          span,
          &err_ty,
          &EqOperand::Field(Box::new(op.clone()), "error".to_owned()),
          depth + 1,
        );
        let ok_part = self.mix_step(
          span,
          self.mix_step(span, self.lower_number(span, HASH_SEED), self.one(span)),
          ok_hash,
        );
        let err_part = self.mix_step(
          span,
          self.mix_step(span, self.lower_number(span, HASH_SEED), self.zero(span)),
          err_hash,
        );
        self.conditional_expr(
          span,
          self.member_expr(span, self.eq_operand_expr(span, op), "ok"),
          ok_part,
          err_part,
        )
      },
      TypeData::Array(elem) => {
        let elem = (**elem).clone();
        let h = self.fresh_temp();
        let v = self.fresh_temp();
        let elem_hash = self.hash_expr(span, &elem, &EqOperand::Name(v.clone()), depth + 1);
        let step = self.mix_step(span, self.ident_expr(span, &h), elem_hash);
        let formal = self.formal_params(&[h, v], &[], span);
        let arrow = Expression::new_arrow_function_expression(
          span,
          false,
          None,
          formal,
          None,
          ArrowFunctionBody::from(step),
          &self.builder,
        );
        let length_mix = self.mix_step(
          span,
          self.lower_number(span, HASH_SEED),
          self.member_expr(span, self.eq_operand_expr(span, op), "length"),
        );
        self.call_expr(
          span,
          self.member_expr(span, self.eq_operand_expr(span, op), "reduce"),
          vec![arrow, length_mix],
        )
      },
      TypeData::Tuple(elems) => {
        let mut acc = self.lower_number(span, HASH_SEED);
        for (index, elem_ty) in elems.iter().enumerate() {
          let part = self.hash_expr(
            span,
            elem_ty,
            &EqOperand::Index(Box::new(op.clone()), index),
            depth + 1,
          );
          acc = self.mix_step(span, acc, part);
        }
        acc
      },
      TypeData::Record { fields, .. } => {
        let mut acc = self.lower_number(span, HASH_SEED);
        for (name, field_ty) in fields {
          let part = self.hash_expr(
            span,
            field_ty,
            &EqOperand::Field(Box::new(op.clone()), name.clone()),
            depth + 1,
          );
          acc = self.mix_step(span, acc, part);
        }
        acc
      },
      TypeData::Set(elem) => {
        let elem = (**elem).clone();
        let h = self.fresh_temp();
        let v = self.fresh_temp();
        let elem_hash = self.hash_expr(span, &elem, &EqOperand::Name(v.clone()), depth + 1);
        let sum = Expression::new_binary_expression(
          span,
          self.ident_expr(span, &h),
          BinaryOperator::Addition,
          elem_hash,
          &self.builder,
        );
        let formal = self.formal_params(&[h, v], &[], span);
        let arrow = Expression::new_arrow_function_expression(
          span,
          false,
          None,
          formal,
          None,
          ArrowFunctionBody::from(sum),
          &self.builder,
        );
        let reduced = self.call_expr(
          span,
          self.member_expr(
            span,
            self.spread_array_expr(span, self.eq_operand_expr(span, op)),
            "reduce",
          ),
          vec![arrow, self.zero(span)],
        );
        Expression::new_binary_expression(
          span,
          reduced,
          BinaryOperator::BitwiseOR,
          self.zero(span),
          &self.builder,
        )
      },
      TypeData::Map(key_ty, value_ty) => {
        let key_ty = (**key_ty).clone();
        let value_ty = (**value_ty).clone();
        let h = self.fresh_temp();
        let e = self.fresh_temp();
        let key_hash = self.hash_expr(
          span,
          &key_ty,
          &EqOperand::Index(Box::new(EqOperand::Name(e.clone())), 0),
          depth + 1,
        );
        let value_hash = self.hash_expr(
          span,
          &value_ty,
          &EqOperand::Index(Box::new(EqOperand::Name(e.clone())), 1),
          depth + 1,
        );
        let entry = self.mix_step(span, key_hash, value_hash);
        let sum = Expression::new_binary_expression(
          span,
          self.ident_expr(span, &h),
          BinaryOperator::Addition,
          entry,
          &self.builder,
        );
        let formal = self.formal_params(&[h, e], &[], span);
        let arrow = Expression::new_arrow_function_expression(
          span,
          false,
          None,
          formal,
          None,
          ArrowFunctionBody::from(sum),
          &self.builder,
        );
        let reduced = self.call_expr(
          span,
          self.member_expr(
            span,
            self.spread_array_expr(span, self.eq_operand_expr(span, op)),
            "reduce",
          ),
          vec![arrow, self.zero(span)],
        );
        Expression::new_binary_expression(
          span,
          reduced,
          BinaryOperator::BitwiseOR,
          self.zero(span),
          &self.builder,
        )
      },
      _ => self.hash_string(span, op),
    }
  }

  /// `[...String(op)].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0),
  /// 16777619), 2166136261) | 0`.
  fn hash_string(&mut self, span: Span, op: &EqOperand) -> Expression<'a> {
    let h = self.fresh_temp();
    let c = self.fresh_temp();
    let step = self.mix_step(
      span,
      self.ident_expr(span, &h),
      self.call_expr(
        span,
        self.member_expr(span, self.ident_expr(span, &c), "charCodeAt"),
        vec![self.zero(span)],
      ),
    );
    let formal = self.formal_params(&[h, c], &[], span);
    let arrow = Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::from(step),
      &self.builder,
    );
    let text = self.call_expr(span, self.ident_expr(span, "String"), vec![
      self.eq_operand_expr(span, op),
    ]);
    let reduced = self.call_expr(
      span,
      self.member_expr(span, self.spread_array_expr(span, text), "reduce"),
      vec![arrow, self.lower_number(span, HASH_SEED)],
    );
    Expression::new_binary_expression(
      span,
      reduced,
      BinaryOperator::BitwiseOR,
      self.zero(span),
      &self.builder,
    )
  }

  /// `<`/`<=`/`>`/`>=` on a `T: Ord` parameter or a
  /// `#[derive(Ord)]` nominal: `cmp(a, b) < 0` and so on, with
  /// `cmp` the `Ord` evidence for the operand type. `None` (no
  /// operands lowered) for the scalar ordering classes, which
  /// keep JavaScript's native `<`.
  #[allow(
    clippy::too_many_arguments,
    reason = "the call context bundled like the other call lowerings"
  )]
  pub fn try_lower_ordering(
    &mut self,
    span: Span,
    op: togi_hir::BinaryOp,
    left: ExprId,
    right: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let ty = self
      .expr_types
      .get(&left.0)
      .cloned()
      .or_else(|| self.expr_types.get(&right.0).cloned())
      .filter(|ty| self.ordering_via_cmp(ty))?;
    let mut lowered = self
      .lower_exprs_seq(&[left, right], body, map, sink)
      .into_iter();
    let l = lowered.next().expect("two operands lowered");
    let r = lowered.next().expect("two operands lowered");
    let evidence = self.bound_evidence_expr(span, BuiltinBound::Ord, &ty);
    let cmp = self.call_expr(span, evidence, vec![l, r]);
    let operator = match op {
      togi_hir::BinaryOp::LessThan => BinaryOperator::LessThan,
      togi_hir::BinaryOp::LessOrEqual => BinaryOperator::LessEqualThan,
      togi_hir::BinaryOp::GreaterThan => BinaryOperator::GreaterThan,
      _ => BinaryOperator::GreaterEqualThan,
    };
    Some(Expression::new_binary_expression(
      span,
      cmp,
      operator,
      self.lower_number(span, "0"),
      &self.builder,
    ))
  }

  /// Comparator-free `xs.sort()` / `xs.toSorted()`: pass the
  /// element type's `Ord` evidence as the JavaScript comparator
  /// (a bare `sort()` would stringify elements). `None` for any
  /// other call (a user `sort` method, a comparator argument, a
  /// non-array receiver).
  #[allow(
    clippy::too_many_lines,
    reason = "the Option partition IIFE is built in one place for sort and toSorted"
  )]
  pub fn try_lower_sort_no_cmp(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    if !args.is_empty() || self.method_calls.contains_key(&id.0) {
      return None;
    }
    let span = span_of(map.expr_range(id));
    let Expr::Member { object, name } = body.exprs.get(callee.index())?.clone() else {
      return None;
    };
    if !matches!(name.as_str(), "sort" | "toSorted") {
      return None;
    }
    let receiver_ty = self.expr_types.get(&object.0)?.clone();
    let elem = match receiver_ty.data() {
      TypeData::Array(elem) => (**elem).clone(),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "JsArray" =>
        args.first().cloned()?,
      _ => return None,
    };
    let receiver = self.lower_expr(body, map, object, sink);
    let comparator = self.bound_evidence_expr(span, BuiltinBound::Ord, &elem);
    let is_option = matches!(elem.data(), TypeData::Nominal { decl, .. } if decl.module == "core" && decl.name == "Option");
    if !is_option {
      return Some(
        self.call_expr(span, self.member_expr(span, receiver, &name), vec![
          comparator,
        ]),
      );
    }
    // JavaScript's `sort` never calls the comparator with
    // `undefined` and moves `undefined` (`None`) to the end,
    // contradicting `None < Some`. Partition `undefined`s to the
    // front and sort only the non-`undefined` elements, inside an
    // IIFE binding the receiver once: `toSorted` returns
    // `[...nones, ...somes.sort(cmp)]`; `sort` writes that back
    // into the receiver in place and returns it.
    let arr = self.fresh_temp();
    let nones = self.fresh_temp();
    let somes = self.fresh_temp();
    let partition = |emitter: &mut Self, want_none: bool| {
      let x = emitter.fresh_temp();
      let predicate = emitter.one_param_arrow_expr(
        span,
        &x,
        Expression::new_binary_expression(
          span,
          emitter.ident_expr(span, &x),
          if want_none {
            BinaryOperator::StrictEquality
          } else {
            BinaryOperator::StrictInequality
          },
          emitter.undefined_expr(span),
          &emitter.builder,
        ),
      );
      emitter.call_expr(
        span,
        emitter.member_expr(span, emitter.ident_expr(span, &arr), "filter"),
        vec![predicate],
      )
    };
    let none_part = partition(self, true);
    let some_part = partition(self, false);
    let sorted_somes = self.call_expr(span, self.member_expr(span, some_part, "sort"), vec![
      comparator,
    ]);
    let mut statements = vec![
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &nones,
        Some(none_part),
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &somes,
        Some(sorted_somes),
      ),
    ];
    let spread_array = |emitter: &Self, parts: Vec<Expression<'a>>| {
      let mut elements = ArenaVec::new_in(&emitter.builder);
      for part in parts {
        elements.push(ArrayExpressionElement::new_spread_element(
          span,
          part,
          &emitter.builder,
        ));
      }
      Expression::new_array_expression(span, elements, &emitter.builder)
    };
    if name == "toSorted" {
      let joined = spread_array(self, vec![
        self.ident_expr(span, &nones),
        self.ident_expr(span, &somes),
      ]);
      statements.push(self.return_stmt(span, joined));
    } else {
      let joined_name = self.fresh_temp();
      let index = self.fresh_temp();
      let joined = spread_array(self, vec![
        self.ident_expr(span, &nones),
        self.ident_expr(span, &somes),
      ]);
      statements.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &joined_name,
        Some(joined),
      ));
      let init = ForStatementInit::VariableDeclaration(self.variable_declaration_boxed(
        span,
        VariableDeclarationKind::Let,
        &index,
        Some(self.zero(span)),
      ));
      let test = Expression::new_binary_expression(
        span,
        self.ident_expr(span, &index),
        BinaryOperator::LessThan,
        self.member_expr(span, self.ident_expr(span, &joined_name), "length"),
        &self.builder,
      );
      let update_target = SimpleAssignmentTarget::AssignmentTargetIdentifier(
        IdentifierReference::boxed(span, self.ident(&index), &self.builder),
      );
      let update = Expression::new_update_expression(
        span,
        UpdateOperator::Increment,
        false,
        update_target,
        &self.builder,
      );
      let slot = Expression::new_computed_member_expression(
        span,
        self.ident_expr(span, &arr),
        self.ident_expr(span, &index),
        false,
        &self.builder,
      );
      let source = Expression::new_computed_member_expression(
        span,
        self.ident_expr(span, &joined_name),
        self.ident_expr(span, &index),
        false,
        &self.builder,
      );
      let assign = Expression::new_assignment_expression(
        span,
        oxc_ast::ast::AssignmentOperator::Assign,
        self.assignment_target(span, slot),
        source,
        &self.builder,
      );
      statements.push(Statement::new_for_statement(
        span,
        Some(init),
        Some(test),
        Some(update),
        self.block_statement(span, vec![Statement::new_expression_statement(
          span,
          assign,
          &self.builder,
        )]),
        &self.builder,
      ));
      statements.push(self.return_stmt(span, self.ident_expr(span, &arr)));
    }
    Some(self.block_iife(span, &[arr], vec![receiver], statements))
  }

  /// Computes [`Self::bound_calls`] and [`Self::bound_values`] for
  /// the body of `item` (called from `set_resolved`, where the
  /// `Db` and the inferred types are both in hand).
  #[allow(
    clippy::too_many_lines,
    reason = "one pass per call shape (direct, pipe, bare pipe, function values), like the other bound passes"
  )]
  pub fn compute_bound_specs(
    &mut self,
    db: &dyn Db,
    file: SourceFile,
    item: togi_hir::ItemId,
    types: &togi_types::BodyTypes,
  ) {
    self.bound_calls.clear();
    self.bound_values.clear();
    let body = togi_hir::function_body(db, file, item);
    let shadow_by_expr = shadow_scopes(body, &self.pattern_resolved);
    let empty_shadow: BTreeSet<String> = BTreeSet::new();
    // A pipe-with-call (`x |> f(args)`, `x |> obj.m(args)`) records
    // its call under the right-hand call's id, but the written
    // `args` omit the piped value: prepend `left` as the first
    // explicit argument so signature parameters are not zipped one
    // position off when recovering the instantiation.
    let mut pipe_call_left: BTreeMap<u32, ExprId> = BTreeMap::new();
    for expr in &body.exprs {
      if let Expr::Pipe { left, right } = expr
        && matches!(body.exprs.get(right.index()), Some(Expr::Call { .. }))
      {
        pipe_call_left.insert(right.0, *left);
      }
    }
    for (index, expr) in body.exprs.iter().enumerate() {
      let Expr::Call { callee, args, .. } = expr else {
        continue;
      };
      let call_id = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
      let shadowed = shadow_by_expr.get(&call_id.0).unwrap_or(&empty_shadow);
      let effective_args: Vec<CallArg> = pipe_call_left.get(&call_id.0).map_or_else(
        || args.clone(),
        |left| {
          let mut all_args = vec![CallArg::Positional(*left)];
          all_args.extend(args.iter().cloned());
          all_args
        },
      );
      // `Type::cmp(a, b)` on a generic `#[derive(Ord)]` type: the
      // helper takes one `$ord_<param>` comparator per generic
      // parameter, for the nominal's concrete arguments.
      if let Some(togi_hir::ResolvedExpr::Derived(target)) = self.expr_resolved.get(&callee.0)
        && target.kind == togi_hir::DerivedKind::Ord
        && let Some(specs) = ord_derived_specs(db, self.package, target, &effective_args, self)
      {
        self.bound_calls.insert(call_id.0, specs);
        continue;
      }
      let Some(signature) = self.call_signature(db, file, *callee, call_id, body, shadowed) else {
        continue;
      };
      let mut instantiated: BTreeMap<(String, u32), togi_types::Type> = BTreeMap::new();
      let receiver = self
        .method_calls
        .get(&call_id.0)
        .and_then(|call| call.receiver);
      self.match_call_instantiation(
        &signature,
        *callee,
        Some(call_id),
        receiver,
        &effective_args,
        &mut instantiated,
      );
      let specs = signature_bound_specs(&signature, &instantiated);
      if !specs.is_empty() {
        self.bound_calls.insert(call_id.0, specs);
      }
    }
    // Bare pipes (`x |> f`): the piped call's evidence is keyed by
    // the receiving expression `right` (its sole occurrence), with
    // `left`'s type matched against `f`'s first parameter. A bound
    // method value already forwards its own evidence inside its
    // wrapping arrow, so it is skipped here.
    for (index, expr) in body.exprs.iter().enumerate() {
      let Expr::Pipe { left, right } = expr else {
        continue;
      };
      if matches!(body.exprs.get(right.index()), Some(Expr::Call { .. })) {
        continue;
      }
      if types.method_values.iter().any(|(id, _)| id == right) {
        continue;
      }
      let pipe_id = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
      let shadowed = shadow_by_expr.get(&right.0).unwrap_or(&empty_shadow);
      let Some(signature) = self.call_signature(db, file, *right, pipe_id, body, shadowed) else {
        continue;
      };
      let mut instantiated: BTreeMap<(String, u32), togi_types::Type> = BTreeMap::new();
      self.match_call_instantiation(
        &signature,
        *right,
        Some(pipe_id),
        None,
        &[CallArg::Positional(*left)],
        &mut instantiated,
      );
      let specs = signature_bound_specs(&signature, &instantiated);
      if !specs.is_empty() {
        self.bound_calls.insert(right.0, specs);
      }
    }
    // Plain bounded function values (`let g: fn(Int, Int) -> Int =
    // maxOf`, `[1, 2].map(show)`, a generic `Type::cmp` value):
    // record the evidence their instantiated function type needs,
    // so lowering wraps the value in a forwarding closure (see
    // `wrap_bound_value`). Direct callees and bare-pipe receivers
    // are excluded: their call sites append the evidence instead.
    {
      let method_value_ids: BTreeSet<u32> =
        types.method_values.iter().map(|(id, _)| id.0).collect();
      let mut callee_ids: BTreeSet<u32> = BTreeSet::new();
      for expr in &body.exprs {
        match expr {
          Expr::Call { callee, .. } => {
            callee_ids.insert(callee.0);
          },
          Expr::Pipe { right, .. } => {
            callee_ids.insert(right.0);
          },
          _ => {},
        }
      }
      for (index, expr) in body.exprs.iter().enumerate() {
        let id = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
        if method_value_ids.contains(&id.0) || callee_ids.contains(&id.0) {
          let _ = expr;
          continue;
        }
        let Some(fn_ty) = self.expr_types.get(&id.0).cloned() else {
          continue;
        };
        let TypeData::Function { params, ret, .. } = fn_ty.data().clone() else {
          continue;
        };
        if let Some(togi_hir::ResolvedExpr::Derived(target)) =
          self.expr_resolved.get(&id.0).cloned()
        {
          if target.kind == togi_hir::DerivedKind::Ord
            && let Some(specs) = derived_value_specs(db, self.package, &target, &params)
            && !specs.is_empty()
          {
            self.bound_values.insert(id.0, specs);
          }
          continue;
        }
        let shadowed = shadow_by_expr.get(&id.0).unwrap_or(&empty_shadow);
        let Some(signature) = self.call_signature(db, file, id, id, body, shadowed) else {
          continue;
        };
        let mut instantiated: BTreeMap<(String, u32), togi_types::Type> = BTreeMap::new();
        let owners = &[signature.owner.clone(), signature.type_owner.clone()];
        for (param, actual) in signature.params.iter().zip(params.iter()) {
          if let Some(pattern) = &param.ty {
            match_type_params(pattern, actual, owners, &mut instantiated, 0);
          }
        }
        if let Some(pattern) = &signature.return_type {
          match_type_params(pattern, &ret, owners, &mut instantiated, 0);
        }
        let specs = signature_bound_specs(&signature, &instantiated);
        if !specs.is_empty() {
          self.bound_values.insert(id.0, specs);
        }
      }
    }
    for (id, value) in &types.method_values.clone() {
      let Some(signature) =
        fn_signature_by_js_name(db, self.package, &value.module, &value.js_name)
      else {
        continue;
      };
      let mut instantiated: BTreeMap<(String, u32), togi_types::Type> = BTreeMap::new();
      let fn_ty = self.expr_types.get(&id.0).cloned();
      match (&fn_ty, value.receiver) {
        (Some(ty), Some(receiver)) => {
          if let TypeData::Function { params, .. } = ty.data()
            && let Some(self_pat) = signature.params.first().and_then(|p| p.ty.as_ref())
            && let Some(recv_ty) = self.expr_types.get(&receiver.0)
          {
            match_type_params(
              self_pat,
              recv_ty,
              &[signature.owner.clone(), signature.type_owner.clone()],
              &mut instantiated,
              0,
            );
            for (param, actual) in signature.params.iter().skip(1).zip(params.iter()) {
              if let Some(pat) = &param.ty {
                match_type_params(
                  pat,
                  actual,
                  &[signature.owner.clone(), signature.type_owner.clone()],
                  &mut instantiated,
                  0,
                );
              }
            }
          }
        },
        (Some(ty), None) =>
          if let TypeData::Function { params, .. } = ty.data() {
            let offset = usize::from(params.len() + 1 == signature.params.len());
            for (param, actual) in signature.params.iter().skip(offset).zip(params.iter()) {
              if let Some(pat) = &param.ty {
                match_type_params(
                  pat,
                  actual,
                  &[signature.owner.clone(), signature.type_owner.clone()],
                  &mut instantiated,
                  0,
                );
              }
            }
          },
        _ => {},
      }
      let specs = signature_bound_specs(&signature, &instantiated);
      if !specs.is_empty() {
        self.bound_values.insert(id.0, specs);
      }
    }
  }

  /// The signature a call at `call_id` to `callee` resolves to:
  /// a recorded method call, or a plain named function (same
  /// module, imported, or through a namespace import) that no
  /// local binding shadows.
  fn call_signature(
    &self,
    db: &dyn Db,
    file: SourceFile,
    callee: ExprId,
    call_id: ExprId,
    body: &Body,
    shadowed: &BTreeSet<String>,
  ) -> Option<togi_types::FnSignature> {
    if let Some(call) = self.method_calls.get(&call_id.0) {
      return fn_signature_by_js_name(db, self.package, &call.module, &call.js_name);
    }
    let tree = togi_hir::module_item_tree(db, file);
    let segments: Vec<String> = match body.exprs.get(callee.index())? {
      Expr::Name(name) => vec![name.clone()],
      Expr::Path(segments) => segments.clone(),
      Expr::Member { .. } => member_segments(body, callee)?,
      _ => return None,
    };
    match segments.as_slice() {
      [name] => {
        if shadowed.contains(name) {
          return None;
        }
        // Same-module declaration first (bindings win over
        // imports in resolution, but a shadowed name returned
        // above, so either order reaches the same declaration).
        if let Some(signature) = same_module_fn(db, self.package, file, tree, name) {
          return Some(signature);
        }
        imported_fn(db, self.package, file, tree, name)
      },
      [ns, member] => {
        if shadowed.contains(ns) {
          return None;
        }
        namespace_fn(db, self.package, file, tree, ns, member)
      },
      _ => None,
    }
  }

  /// Recovers each generic parameter's instantiated type at a
  /// call: matching the signature's parameter and return types
  /// (which mention the declaration's rigid parameters) against
  /// the callee expression's instantiated function type and the
  /// call's result type.
  fn match_call_instantiation(
    &self,
    signature: &togi_types::FnSignature,
    callee: ExprId,
    call_id: Option<ExprId>,
    receiver: Option<ExprId>,
    args: &[CallArg],
    instantiated: &mut BTreeMap<(String, u32), togi_types::Type>,
  ) {
    let owners = &[signature.owner.clone(), signature.type_owner.clone()];
    // Written receiver and argument types first: the callee
    // expression's instantiated type can still carry the rigid
    // receiver type parameters (a dot call's `self` type is the
    // receiver pattern), which would bind `T := T` and shadow the
    // concrete receiver type.
    if let Some(receiver) = receiver
      && let Some(pattern) = signature.params.first().and_then(|param| param.ty.as_ref())
      && let Some(actual) = self.expr_types.get(&receiver.0)
    {
      match_type_params(pattern, actual, owners, instantiated, 0);
    }
    let skip = usize::from(receiver.is_some());
    for (param, arg) in signature.params.iter().skip(skip).zip(args.iter()) {
      let arg_id = match arg {
        CallArg::Positional(id) | CallArg::Named { value: id, .. } => *id,
        CallArg::Spread(_) => continue,
      };
      if let (Some(pattern), Some(actual)) = (&param.ty, self.expr_types.get(&arg_id.0)) {
        match_type_params(pattern, actual, owners, instantiated, 0);
      }
    }
    if let Some(TypeData::Function { params, .. }) =
      self.expr_types.get(&callee.0).map(togi_types::Type::data)
    {
      for (param, actual) in signature.params.iter().zip(params.iter()) {
        if let Some(pattern) = &param.ty {
          match_type_params(pattern, actual, owners, instantiated, 0);
        }
      }
    }
    if let Some(call_id) = call_id
      && let Some(pattern) = &signature.return_type
      && let Some(actual) = self.expr_types.get(&call_id.0)
    {
      match_type_params(pattern, actual, owners, instantiated, 0);
    }
  }
}

/// The specs for a `Type::cmp` call: one `Ord` comparator per
/// generic parameter of the derived declaration, for the concrete
/// type arguments of the first argument's nominal type.
fn ord_derived_specs(
  db: &dyn Db,
  package: Package,
  target: &togi_hir::DerivedTarget,
  args: &[CallArg],
  emitter: &Emitter<'_>,
) -> Option<Vec<(BuiltinBound, togi_types::Type)>> {
  let file = togi_db::package_file(db, package, target.module.clone())?;
  let tree = togi_hir::module_item_tree(db, file);
  let item = togi_hir::ItemId(target.item).get(tree)?;
  let generic_params = match item {
    Item::Struct(item) => item.generic_params.clone(),
    Item::Enum(item) => item.generic_params.clone(),
    _ => return None,
  };
  if generic_params.is_empty() {
    return None;
  }
  let first = match args.first()? {
    CallArg::Positional(id) | CallArg::Named { value: id, .. } | CallArg::Spread(id) => *id,
  };
  let first_ty = emitter.expr_types.get(&first.0)?;
  let TypeData::Nominal {
    args: type_args, ..
  } = first_ty.data()
  else {
    return None;
  };
  let specs = generic_params
    .iter()
    .enumerate()
    .map(|(index, _)| {
      (
        BuiltinBound::Ord,
        type_args
          .get(index)
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown),
      )
    })
    .collect();
  Some(specs)
}

/// The specs for a generic `Type::cmp` used as a value: one `Ord`
/// comparator per generic parameter of the derived declaration,
/// read off the nominal type of the value's first function
/// parameter (its instantiated type).
fn derived_value_specs(
  db: &dyn Db,
  package: Package,
  target: &togi_hir::DerivedTarget,
  fn_params: &[togi_types::Type],
) -> Option<Vec<(BuiltinBound, togi_types::Type)>> {
  let file = togi_db::package_file(db, package, target.module.clone())?;
  let tree = togi_hir::module_item_tree(db, file);
  let item = togi_hir::ItemId(target.item).get(tree)?;
  let generic_params = match item {
    Item::Struct(item) => item.generic_params.clone(),
    Item::Enum(item) => item.generic_params.clone(),
    _ => return None,
  };
  if generic_params.is_empty() {
    return None;
  }
  let first_ty = fn_params.first()?;
  let TypeData::Nominal {
    args: type_args, ..
  } = first_ty.data()
  else {
    return None;
  };
  let specs = generic_params
    .iter()
    .enumerate()
    .map(|(index, _)| {
      (
        BuiltinBound::Ord,
        type_args
          .get(index)
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown),
      )
    })
    .collect();
  Some(specs)
}

/// The dotted segments of a member chain (`lib.maxOf` ->
/// `["lib", "maxOf"]`), for namespace-call resolution.
fn member_segments(body: &Body, id: ExprId) -> Option<Vec<String>> {
  match body.exprs.get(id.index())? {
    Expr::Name(name) => Some(vec![name.clone()]),
    Expr::Member { object, name } => {
      let mut segments = member_segments(body, *object)?;
      segments.push(name.clone());
      Some(segments)
    },
    _ => None,
  }
}

/// An operand path re-rooted at a fresh name (the root becomes
/// `fresh`; deeper steps are preserved).
fn reroot_operand(operand: &EqOperand, fresh: &str) -> EqOperand {
  match operand {
    EqOperand::Name(_) => EqOperand::Name(fresh.to_owned()),
    EqOperand::Field(base, key) =>
      EqOperand::Field(Box::new(reroot_operand(base, fresh)), key.clone()),
    EqOperand::Index(base, index) =>
      EqOperand::Index(Box::new(reroot_operand(base, fresh)), *index),
    EqOperand::IndexName(base, index) =>
      EqOperand::IndexName(Box::new(reroot_operand(base, fresh)), index.clone()),
    EqOperand::Call(base, method, arg) => EqOperand::Call(
      Box::new(reroot_operand(base, fresh)),
      method.clone(),
      Box::new(reroot_operand(arg, fresh)),
    ),
  }
}

/// Whether `ty_pattern`'s rigid parameters (owned by `owners`)
/// take concrete types in `actual`: structural matching, first
/// binding wins.
fn match_type_params(
  pattern: &togi_types::Type,
  actual: &togi_types::Type,
  owners: &[String],
  out: &mut BTreeMap<(String, u32), togi_types::Type>,
  depth: usize,
) {
  if depth > 64 {
    return;
  }
  match (pattern.data(), actual.data()) {
    (TypeData::Param { owner, index, .. }, _) if owners.contains(owner) => {
      out
        .entry((owner.clone(), *index))
        .or_insert_with(|| actual.clone());
    },
    (
      TypeData::Array(p) | TypeData::Set(p) | TypeData::Promise(p),
      TypeData::Array(a) | TypeData::Set(a) | TypeData::Promise(a),
    ) => {
      match_type_params(p, a, owners, out, depth + 1);
    },
    (TypeData::Map(pk, pv), TypeData::Map(ak, av)) => {
      match_type_params(pk, ak, owners, out, depth + 1);
      match_type_params(pv, av, owners, out, depth + 1);
    },
    (TypeData::Tuple(ps) | TypeData::Union(ps), TypeData::Tuple(as_) | TypeData::Union(as_)) =>
      for (p, a) in ps.iter().zip(as_.iter()) {
        match_type_params(p, a, owners, out, depth + 1);
      },
    (TypeData::Record { fields: pf, .. }, TypeData::Record { fields: af, .. }) => {
      for ((_, p), (_, a)) in pf.iter().zip(af.iter()) {
        match_type_params(p, a, owners, out, depth + 1);
      }
    },
    (TypeData::Nominal { args: pa, .. }, TypeData::Nominal { args: aa, .. }) => {
      for (p, a) in pa.iter().zip(aa.iter()) {
        match_type_params(p, a, owners, out, depth + 1);
      }
    },
    (
      TypeData::Function {
        params: pp,
        ret: pr,
        ..
      },
      TypeData::Function {
        params: ap,
        ret: ar,
        ..
      },
    ) => {
      for (p, a) in pp.iter().zip(ap.iter()) {
        match_type_params(p, a, owners, out, depth + 1);
      }
      match_type_params(pr, ar, owners, out, depth + 1);
    },
    _ => {},
  }
}

/// One `(bound, instantiated type)` per declared bound, in
/// emission order: the receiver type's parameters first, then the
/// function's own (deduplicated by parameter name and bound —
/// an own parameter shadows a same-named type parameter).
fn signature_bound_specs(
  signature: &togi_types::FnSignature,
  instantiated: &BTreeMap<(String, u32), togi_types::Type>,
) -> Vec<(BuiltinBound, togi_types::Type)> {
  let mut specs: Vec<(BuiltinBound, togi_types::Type)> = Vec::new();
  let mut seen: BTreeSet<(String, &'static str)> = BTreeSet::new();
  for (names, all_bounds, owner) in [
    (
      &signature.type_generic_params,
      &signature.type_generic_bounds,
      &signature.type_owner,
    ),
    (
      &signature.generic_params,
      &signature.generic_bounds,
      &signature.owner,
    ),
  ] {
    for (index, name) in names.iter().enumerate() {
      let Some(bounds) = all_bounds.get(index) else {
        continue;
      };
      for bound in bounds {
        if !seen.insert((name.clone(), bound.as_str())) {
          continue;
        }
        let index_u32 = u32::try_from(index).unwrap_or(u32::MAX);
        let ty = instantiated
          .get(&(owner.clone(), index_u32))
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        specs.push((*bound, ty));
      }
    }
  }
  specs
}

/// The signature of the function item whose JavaScript name is
/// `js_name` in the module at `module` (a method call's target).
fn fn_signature_by_js_name(
  db: &dyn Db,
  package: Package,
  module: &str,
  js_name: &str,
) -> Option<togi_types::FnSignature> {
  // A cross-package method/helper: its module is the bare specifier
  // (or the `node_modules/<pkg>` key), and its signature rides on
  // the package's `@togi` tag.
  let bare_specifier = module.strip_prefix("node_modules/").unwrap_or(module);
  let is_togi_module = std::path::Path::new(module)
    .extension()
    .is_some_and(|ext| ext == "tg" || ext == "tgx");
  if !is_togi_module
    && let Some(signature) =
      togi_types::bare_pkg_signature_by_js_name(db, package, bare_specifier, js_name)
  {
    return Some(signature);
  }
  let file = togi_db::package_file(db, package, module.to_owned())?;
  let tree = togi_hir::module_item_tree(db, file);
  let item = tree.items.iter().find_map(|item| match item {
    Item::Function(item) if item.js_name() == js_name => Some(item.id),
    _ => None,
  })?;
  Some(togi_types::item_signature(db, package, file, item).clone())
}

/// A same-module plain function's signature by written name.
fn same_module_fn(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
  name: &str,
) -> Option<togi_types::FnSignature> {
  let item = tree.items.iter().find_map(|item| match item {
    Item::Function(item) if !item.is_method() && (item.name == name || item.js_name() == name) =>
      Some(item.id),
    _ => None,
  })?;
  Some(togi_types::item_signature(db, package, file, item).clone())
}

/// An imported plain function's signature, following re-exports
/// to its declaring module.
fn imported_fn(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
  local: &str,
) -> Option<togi_types::FnSignature> {
  let import = tree.items.iter().find_map(|item| match item {
    Item::Import(item) => item.bindings.iter().find_map(|binding| {
      if binding.local == local && binding.kind == togi_hir::ImportBindingKind::Named {
        item
          .source
          .as_ref()
          .map(|source| (source.clone(), binding.imported.clone()))
      } else {
        None
      }
    }),
    _ => None,
  })?;
  exported_fn(db, package, file, &import.0, &import.1)
}

/// A namespace import's member function's signature.
fn namespace_fn(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
  ns: &str,
  member: &str,
) -> Option<togi_types::FnSignature> {
  let source = tree.items.iter().find_map(|item| match item {
    Item::Import(item) => item
      .bindings
      .iter()
      .find(|b| b.local == ns && b.kind == togi_hir::ImportBindingKind::Namespace)
      .and_then(|_| item.source.clone()),
    _ => None,
  })?;
  exported_fn(db, package, file, &source, member)
}

/// The signature of `exported` from the module `source` names
/// (relative to `file`), following re-exports.
fn exported_fn(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  source: &str,
  exported: &str,
) -> Option<togi_types::FnSignature> {
  // A bare-package import: the signature rides on its `@togi` tag.
  if let Some(signature) = togi_types::bare_pkg_signature_by_js_name(db, package, source, exported)
  {
    return Some(signature);
  }
  let target_path = togi_hir::resolve_togi_specifier(file.path(db), source)?;
  let target = togi_db::package_file(db, package, target_path)?;
  let (origin_file, origin_name) =
    togi_types::signatures::export_origin(db, package, target, exported, &mut BTreeSet::new())?;
  let tree = togi_hir::module_item_tree(db, origin_file);
  let item = tree.items.iter().find_map(|item| match item {
    Item::Function(item) if !item.is_method() && item.name == origin_name => Some(item.id),
    _ => None,
  })?;
  Some(togi_types::item_signature(db, package, origin_file, item).clone())
}

/// The names bound lexically in scope at each expression of a
/// body: a conservative shadow test for plain-name callee
/// resolution (a missed shadow would append evidence to a
/// closure call; a false one only drops evidence for a call the
/// type checker rejected anyway), computed by a lexical walk
/// that carries the active shadowed-names stack into blocks,
/// closures, match arms, handler clauses, local `fn`s and `for`
/// loops — so a binding inside one closure never shadows a call
/// elsewhere in the same body.
fn shadow_scopes(
  body: &Body,
  pattern_resolved: &BTreeMap<u32, togi_hir::ResolvedPattern>,
) -> BTreeMap<u32, BTreeSet<String>> {
  let classified: BTreeMap<togi_hir::PatternId, togi_hir::ResolvedPattern> = pattern_resolved
    .iter()
    .map(|(index, resolved)| (togi_hir::PatternId(*index), resolved.clone()))
    .collect();
  let mut walk = ScopeWalk {
    body,
    pattern_resolved: &classified,
    out: BTreeMap::new(),
    scopes: Vec::new(),
  };
  let mut initial: BTreeSet<String> = BTreeSet::new();
  for param in &body.params {
    initial.insert(param.name.clone());
    if let Some(pattern) = param.pattern {
      initial.extend(walk.pattern_names(pattern));
    }
  }
  walk.scopes.push(initial);
  walk.walk_statements(&body.statements, body.tail, 0);
  for clause in &body.requires {
    walk.walk_expr(clause.expr, 0);
  }
  for clause in &body.ensures {
    walk.scopes.push(BTreeSet::from(["result".to_owned()]));
    walk.walk_expr(clause.expr, 0);
    walk.scopes.pop();
  }
  for guard in &body.refinements {
    walk.scopes.push(BTreeSet::from(["self".to_owned()]));
    walk.walk_expr(guard.expr, 0);
    walk.scopes.pop();
  }
  for invariant in &body.loop_invariants {
    walk.walk_expr(invariant.expr, 0);
  }
  for cast in &body.casts {
    walk.walk_expr(cast.argument, 0);
  }
  walk.out
}

/// Lexical scope walk backing [`shadow_scopes`].
struct ScopeWalk<'b> {
  body: &'b Body,
  pattern_resolved: &'b BTreeMap<togi_hir::PatternId, togi_hir::ResolvedPattern>,
  out: BTreeMap<u32, BTreeSet<String>>,
  scopes: Vec<BTreeSet<String>>,
}

impl ScopeWalk<'_> {
  fn pattern_names(&self, pattern: togi_hir::PatternId) -> Vec<String> {
    let mut binds = Vec::new();
    crate::patterns::pattern_binds(self.body, pattern, self.pattern_resolved, &mut binds, 0);
    binds.into_iter().map(|(name, _)| name).collect()
  }

  fn record(&mut self, id: ExprId) {
    if self.out.contains_key(&id.0) {
      return;
    }
    let mut flattened: BTreeSet<String> = BTreeSet::new();
    for scope in &self.scopes {
      flattened.extend(scope.iter().cloned());
    }
    self.out.insert(id.0, flattened);
  }

  fn push_params(&mut self, params: &[togi_hir::Param]) {
    let mut scope: BTreeSet<String> = BTreeSet::new();
    for param in params {
      scope.insert(param.name.clone());
      if let Some(pattern) = param.pattern {
        scope.extend(self.pattern_names(pattern));
      }
    }
    self.scopes.push(scope);
  }

  fn walk_statements(
    &mut self,
    statements: &[togi_hir::Statement],
    tail: Option<ExprId>,
    depth: usize,
  ) {
    // Local `fn`s are hoisted within their block.
    let mut hoisted: BTreeSet<String> = BTreeSet::new();
    for statement in statements {
      if let togi_hir::Statement::LocalFn { name, .. } = statement {
        hoisted.insert(name.clone());
      }
    }
    self.scopes.push(hoisted);
    for statement in statements {
      self.walk_statement(statement, depth);
    }
    if let Some(tail) = tail {
      self.walk_expr(tail, depth);
    }
    self.scopes.pop();
  }

  fn walk_statement(&mut self, statement: &togi_hir::Statement, depth: usize) {
    match statement {
      togi_hir::Statement::Let {
        pattern,
        init,
        else_block,
        ..
      } => {
        let names = self.pattern_names(*pattern);
        self.walk_expr(*init, depth);
        if let Some(else_block) = else_block {
          self.walk_expr(*else_block, depth);
        }
        if let Some(scope) = self.scopes.last_mut() {
          scope.extend(names);
        }
      },
      togi_hir::Statement::Assign { target, value, .. } => {
        self.walk_expr(*target, depth);
        self.walk_expr(*value, depth);
      },
      togi_hir::Statement::Expr(expr) => self.walk_expr(*expr, depth),
      togi_hir::Statement::Return(value) =>
        if let Some(value) = value {
          self.walk_expr(*value, depth);
        },
      togi_hir::Statement::LocalFn { definition, .. } => {
        self.walk_expr(*definition, depth);
      },
      togi_hir::Statement::For {
        pattern,
        iterable,
        body,
      } => {
        match iterable {
          togi_hir::ForIterable::Expr(expr) => self.walk_expr(*expr, depth),
          togi_hir::ForIterable::Range { start, end, .. } => {
            self.walk_expr(*start, depth);
            self.walk_expr(*end, depth);
          },
        }
        let names: BTreeSet<String> = self.pattern_names(*pattern).into_iter().collect();
        self.scopes.push(names);
        self.walk_expr(*body, depth);
        self.scopes.pop();
      },
      togi_hir::Statement::While { condition, body } => {
        let mut names: BTreeSet<String> = BTreeSet::new();
        match condition {
          togi_hir::IfCondition::Expr(expr) => self.walk_expr(*expr, depth),
          togi_hir::IfCondition::Let { pattern, value } => {
            self.walk_expr(*value, depth);
            names.extend(self.pattern_names(*pattern));
          },
        }
        self.scopes.push(names);
        self.walk_expr(*body, depth);
        self.scopes.pop();
      },
      togi_hir::Statement::Break
      | togi_hir::Statement::Continue
      | togi_hir::Statement::Unsupported { .. } => {},
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, like the other arena walks"
  )]
  fn walk_expr(&mut self, id: ExprId, depth: usize) {
    self.record(id);
    if depth > 512 {
      return;
    }
    let Some(expr) = self.body.exprs.get(id.index()).cloned() else {
      return;
    };
    match expr {
      Expr::Block { statements, tail } => self.walk_statements(&statements, tail, depth + 1),
      Expr::Closure { params, body, .. } => {
        self.push_params(&params);
        self.walk_expr(body, depth + 1);
        self.scopes.pop();
      },
      Expr::Handle { expr, clauses } => {
        self.walk_expr(expr, depth + 1);
        for clause in &clauses {
          let params = match clause {
            togi_hir::HandlerClause::Operation { params, .. }
            | togi_hir::HandlerClause::Return { params, .. } => params,
          };
          self.push_params(params);
          let clause_body = match clause {
            togi_hir::HandlerClause::Operation { body, .. }
            | togi_hir::HandlerClause::Return { body, .. } => *body,
          };
          self.walk_expr(clause_body, depth + 1);
          self.scopes.pop();
        }
      },
      Expr::Match { subject, arms } => {
        self.walk_expr(subject, depth + 1);
        for arm in &arms {
          let names: BTreeSet<String> = self.pattern_names(arm.pattern).into_iter().collect();
          self.scopes.push(names);
          if let Some(guard) = arm.guard {
            self.walk_expr(guard, depth + 1);
          }
          self.walk_expr(arm.body, depth + 1);
          self.scopes.pop();
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let mut names: BTreeSet<String> = BTreeSet::new();
        match condition {
          togi_hir::IfCondition::Expr(cond) => self.walk_expr(cond, depth + 1),
          togi_hir::IfCondition::Let { pattern, value } => {
            self.walk_expr(value, depth + 1);
            names.extend(self.pattern_names(pattern));
          },
        }
        self.scopes.push(names);
        self.walk_expr(then_branch, depth + 1);
        self.scopes.pop();
        if let Some(else_branch) = else_branch {
          self.walk_expr(else_branch, depth + 1);
        }
      },
      Expr::Call { callee, args, .. } => {
        self.walk_expr(callee, depth + 1);
        for arg in &args {
          let value = match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              *value,
          };
          self.walk_expr(value, depth + 1);
        }
      },
      Expr::Member { object, .. } => self.walk_expr(object, depth + 1),
      Expr::Index { object, index } => {
        self.walk_expr(object, depth + 1);
        self.walk_expr(index, depth + 1);
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.walk_expr(left, depth + 1);
        self.walk_expr(right, depth + 1);
      },
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg)
      | Expr::Unsafe(arg) => self.walk_expr(arg, depth + 1),
      Expr::Return(value) =>
        if let Some(value) = value {
          self.walk_expr(value, depth + 1);
        },
      Expr::Array(elements) | Expr::Tuple(elements) =>
        for element in elements {
          self.walk_expr(element, depth + 1);
        },
      Expr::Record { fields } =>
        for field in &fields {
          self.walk_expr(field.value(), depth + 1);
        },
      Expr::Template { exprs, tag, .. } => {
        for expr in tag.iter().copied().chain(exprs.iter().copied()) {
          self.walk_expr(expr, depth + 1);
        }
      },
      Expr::Range { start, end, .. } => {
        self.walk_expr(start, depth + 1);
        self.walk_expr(end, depth + 1);
      },
      Expr::New { callee, args } => {
        self.walk_expr(callee, depth + 1);
        for arg in args {
          self.walk_expr(arg, depth + 1);
        }
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(component) = tag {
          self.walk_expr(component, depth + 1);
        }
        for attribute in &attributes {
          self.walk_expr(attribute.value(), depth + 1);
        }
        for child in children {
          self.walk_expr(child, depth + 1);
        }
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
