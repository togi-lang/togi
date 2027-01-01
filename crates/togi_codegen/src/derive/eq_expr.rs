use oxc_ast::ast::{
  ArrowFunctionBody,
  BinaryOperator,
  Expression,
  LogicalOperator,
  Statement,
  UnaryOperator,
};
use oxc_span::Span;
use togi_hir::{self, BinaryOp, Body, BodySourceMap, CallArg, Expr, ExprId, NeverKind};

use crate::{
  derive::eq::{EqOperand, EqShape},
  emitter::{Emitter, span_of},
};

impl<'a> Emitter<'a> {
  /// Structural equality for `#[derive(Eq)]` values (ADR-0009):
  /// discriminant tag plus each field recursively, `SameValueZero` on
  /// numbers. Types without a derived shape fall back to `===`.
  #[allow(
    clippy::match_same_arms,
    reason = "the Int arm documents ADR-0025's plain-=== rule for Int"
  )]
  pub fn eq_expr(
    &mut self,
    span: Span,
    ty: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    use togi_types::TypeData;
    if depth > 64 {
      // Degrade loudly (see `eq_helper`): a silent `===` here would
      // give structurally wrong answers at depth with no signal.
      let arrow = Expression::new_arrow_function_expression(
        span,
        false,
        None,
        self.formal_params(&[], &[], span),
        None,
        ArrowFunctionBody::FunctionBody(self.function_body_boxed(span, vec![
          self.throw_statement(
            span,
            NeverKind::Panic,
            Some(Expression::new_string_literal(
              span,
              self.alloc("togi: #[derive(Eq)] equality exceeded the maximum nesting depth (64)"),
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
      // ADR-0025: an `Int` excludes `NaN`, so both-`Int` equality
      // is plain `===`; a general `Number` keeps SameValueZero.
      TypeData::Int => self.strict_eq_expr(span, l, r),
      TypeData::Number => self.same_value_zero_expr(span, l, r),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Option" => {
        let inner = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        self.eq_option_expr(span, &inner, l, r, depth)
      },
      // A bounded generic parameter compares through the
      // evidence parameter in scope (`$eq_T`); anything else
      // (an unbounded parameter in an ill-typed program) keeps
      // the reference fallback.
      TypeData::Param { name, .. } => self
        .bound_param_name(name, togi_hir::BuiltinBound::Eq)
        .map_or_else(
          || self.strict_eq_expr(span, l, r),
          |evidence| {
            self.call_expr(span, self.ident_expr(span, &evidence), vec![
              self.eq_operand_expr(span, l),
              self.eq_operand_expr(span, r),
            ])
          },
        ),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Result" => {
        let ok_ty = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        let err_ty = args
          .get(1)
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        self.eq_result_expr(span, &ok_ty, &err_ty, l, r, depth)
      },
      TypeData::Nominal { .. } => self.eq_nominal_expr(span, ty, l, r, depth),
      TypeData::Array(elem) => {
        let elem = (**elem).clone();
        self.eq_array_expr(span, &elem, l, r, depth)
      },
      TypeData::Tuple(elems) => self.eq_tuple_expr(span, elems, l, r, depth),
      TypeData::Record { fields, .. } => self.eq_record_expr(span, fields, l, r, depth),
      TypeData::Set(elem) => {
        let elem = (**elem).clone();
        self.eq_set_expr(span, &elem, l, r, depth)
      },
      TypeData::Map(key_ty, value_ty) => {
        let key_ty = (**key_ty).clone();
        let value_ty = (**value_ty).clone();
        self.eq_map_expr(span, &key_ty, &value_ty, l, r, depth)
      },
      _ => self.strict_eq_expr(span, l, r),
    }
  }

  fn eq_option_expr(
    &mut self,
    span: Span,
    inner: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    let both_none = self.and_all(span, vec![
      Expression::new_binary_expression(
        span,
        self.eq_operand_expr(span, l),
        BinaryOperator::StrictEquality,
        self.undefined_expr(span),
        &self.builder,
      ),
      Expression::new_binary_expression(
        span,
        self.eq_operand_expr(span, r),
        BinaryOperator::StrictEquality,
        self.undefined_expr(span),
        &self.builder,
      ),
    ]);
    let both_some = self.and_all(span, vec![
      Expression::new_binary_expression(
        span,
        self.eq_operand_expr(span, l),
        BinaryOperator::StrictInequality,
        self.undefined_expr(span),
        &self.builder,
      ),
      Expression::new_binary_expression(
        span,
        self.eq_operand_expr(span, r),
        BinaryOperator::StrictInequality,
        self.undefined_expr(span),
        &self.builder,
      ),
    ]);
    // ADR-0015: a possibly-empty payload is stored shifted (an
    // inner `None` is a `togi.none:n` marker, not `undefined`), so
    // the payload comparison must run on the decoded values, never
    // on the encoded `Some` operands themselves.
    let inner_eq = if inner.may_be_empty() {
      let l_name = self.fresh_temp();
      let r_name = self.fresh_temp();
      let decoded_l = self.decode_option_expr(span, inner, || self.eq_operand_expr(span, l));
      let decoded_r = self.decode_option_expr(span, inner, || self.eq_operand_expr(span, r));
      let body = self.eq_expr(
        span,
        inner,
        &EqOperand::Name(l_name.clone()),
        &EqOperand::Name(r_name.clone()),
        depth + 1,
      );
      let formal = self.formal_params(&[l_name, r_name], &[], span);
      let arrow = Expression::new_arrow_function_expression(
        span,
        false,
        None,
        formal,
        None,
        ArrowFunctionBody::from(body),
        &self.builder,
      );
      self.call_expr(span, arrow, vec![decoded_l, decoded_r])
    } else {
      self.eq_expr(span, inner, l, r, depth + 1)
    };
    let both_some_eq = Expression::new_logical_expression(
      span,
      both_some,
      LogicalOperator::And,
      inner_eq,
      &self.builder,
    );
    Expression::new_logical_expression(
      span,
      both_none,
      LogicalOperator::Or,
      both_some_eq,
      &self.builder,
    )
  }

  /// `extern == option` with match-pattern semantics: the
  /// `Option` side is `None` exactly when it encodes `undefined`,
  /// and absence on the extern side is JS `null` (`== null`); a
  /// `Some` payload must additionally be non-null on the extern
  /// side and equal the decoded payload.
  fn eq_extern_option_expr(
    &mut self,
    span: Span,
    inner: &togi_types::Type,
    ext: &str,
    opt: &str,
  ) -> Expression<'a> {
    let opt_is_none = Expression::new_binary_expression(
      span,
      self.ident_expr(span, opt),
      BinaryOperator::StrictEquality,
      self.undefined_expr(span),
      &self.builder,
    );
    let ext_is_null = Expression::new_binary_expression(
      span,
      self.ident_expr(span, ext),
      BinaryOperator::Equality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    );
    let inner_eq = if inner.may_be_empty() {
      let ext_name = self.fresh_temp();
      let payload_name = self.fresh_temp();
      let decoded = self.decode_option_expr(span, inner, || self.ident_expr(span, opt));
      let body = self.eq_expr(
        span,
        inner,
        &EqOperand::Name(ext_name.clone()),
        &EqOperand::Name(payload_name.clone()),
        1,
      );
      let formal = self.formal_params(&[ext_name, payload_name], &[], span);
      let arrow = Expression::new_arrow_function_expression(
        span,
        false,
        None,
        formal,
        None,
        ArrowFunctionBody::from(body),
        &self.builder,
      );
      self.call_expr(span, arrow, vec![self.ident_expr(span, ext), decoded])
    } else {
      self.eq_expr(
        span,
        inner,
        &EqOperand::Name(ext.to_owned()),
        &EqOperand::Name(opt.to_owned()),
        1,
      )
    };
    let ext_not_null = Expression::new_binary_expression(
      span,
      self.ident_expr(span, ext),
      BinaryOperator::Inequality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    );
    let some_case = self.and_all(span, vec![ext_not_null, inner_eq]);
    self.conditional_expr(span, opt_is_none, ext_is_null, some_case)
  }

  fn eq_result_expr(
    &mut self,
    span: Span,
    ok_ty: &togi_types::Type,
    err_ty: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    let ok_eq = Expression::new_binary_expression(
      span,
      self.member_expr(span, self.eq_operand_expr(span, l), "ok"),
      BinaryOperator::StrictEquality,
      self.member_expr(span, self.eq_operand_expr(span, r), "ok"),
      &self.builder,
    );
    let value_eq = self.eq_expr(
      span,
      ok_ty,
      &EqOperand::Field(Box::new(l.clone()), "value".to_owned()),
      &EqOperand::Field(Box::new(r.clone()), "value".to_owned()),
      depth + 1,
    );
    let error_eq = self.eq_expr(
      span,
      err_ty,
      &EqOperand::Field(Box::new(l.clone()), "error".to_owned()),
      &EqOperand::Field(Box::new(r.clone()), "error".to_owned()),
      depth + 1,
    );
    let branch = self.conditional_expr(
      span,
      self.member_expr(span, self.eq_operand_expr(span, l), "ok"),
      value_eq,
      error_eq,
    );
    self.and_all(span, vec![ok_eq, branch])
  }

  fn eq_nominal_expr(
    &mut self,
    span: Span,
    ty: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    let Some(shape) = self.eq_shape_for(ty) else {
      return self.strict_eq_expr(span, l, r);
    };
    let generic_params = match &shape {
      EqShape::Struct { generic_params, .. } | EqShape::Enum { generic_params, .. } =>
        generic_params.clone(),
    };
    let togi_types::TypeData::Nominal { decl, args, .. } = ty.data() else {
      return self.strict_eq_expr(span, l, r);
    };
    let decl = decl.clone();
    let args = args.clone();
    // Compare through the recursive `Type$eq` helper emitted in the
    // declaring module (`derive/eq_helper.rs`), never by inlining the
    // shape here: inlining a recursive shape expands without bound.
    // A generic declaration's helper takes one trailing comparator
    // per type parameter; the comparator for the concrete argument
    // is an arrow over this same structural equality, so e.g.
    // `Box<Array<Int>>` still compares its field element-wise.
    let js_name = format!("{}${}", decl.name, "eq");
    let callee = self.method_fn_expr(span, &js_name, &decl.module);
    let mut call_args = vec![self.eq_operand_expr(span, l), self.eq_operand_expr(span, r)];
    for (index, _) in generic_params.iter().enumerate() {
      let arg_ty = args
        .get(index)
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      let x = self.fresh_temp();
      let y = self.fresh_temp();
      let body = self.eq_expr(
        span,
        &arg_ty,
        &EqOperand::Name(x.clone()),
        &EqOperand::Name(y.clone()),
        depth + 1,
      );
      let formal = self.formal_params(&[x, y], &[], span);
      call_args.push(Expression::new_arrow_function_expression(
        span,
        false,
        None,
        formal,
        None,
        ArrowFunctionBody::from(body),
        &self.builder,
      ));
    }
    self.call_expr(span, callee, call_args)
  }

  fn eq_array_expr(
    &mut self,
    span: Span,
    elem: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    let length_eq = Expression::new_binary_expression(
      span,
      self.member_expr(span, self.eq_operand_expr(span, l), "length"),
      BinaryOperator::StrictEquality,
      self.member_expr(span, self.eq_operand_expr(span, r), "length"),
      &self.builder,
    );
    let elem_name = self.fresh_temp();
    let index_name = self.fresh_temp();
    let body = self.eq_expr(
      span,
      elem,
      &EqOperand::Name(elem_name.clone()),
      &EqOperand::IndexName(Box::new(r.clone()), index_name.clone()),
      depth + 1,
    );
    let formal = self.formal_params(&[elem_name, index_name], &[], span);
    let arrow = Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::from(body),
      &self.builder,
    );
    let every = self.call_expr(
      span,
      self.member_expr(span, self.eq_operand_expr(span, l), "every"),
      vec![arrow],
    );
    self.and_all(span, vec![length_eq, every])
  }

  fn eq_tuple_expr(
    &mut self,
    span: Span,
    elems: &[togi_types::Type],
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    if elems.is_empty() {
      return Expression::new_boolean_literal(span, true, &self.builder);
    }
    let mut parts = Vec::new();
    for (index, elem_ty) in elems.iter().enumerate() {
      parts.push(self.eq_expr(
        span,
        elem_ty,
        &EqOperand::Index(Box::new(l.clone()), index),
        &EqOperand::Index(Box::new(r.clone()), index),
        depth + 1,
      ));
    }
    self.and_all(span, parts)
  }

  fn eq_record_expr(
    &mut self,
    span: Span,
    fields: &[(String, togi_types::Type)],
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    if fields.is_empty() {
      return Expression::new_boolean_literal(span, true, &self.builder);
    }
    let mut parts = Vec::new();
    for (name, field_ty) in fields {
      parts.push(self.eq_expr(
        span,
        field_ty,
        &EqOperand::Field(Box::new(l.clone()), name.clone()),
        &EqOperand::Field(Box::new(r.clone()), name.clone()),
        depth + 1,
      ));
    }
    self.and_all(span, parts)
  }

  /// `[...<haystack>].filter(<arrow>).length`: occurrences matching
  /// an equality predicate, for multiset (count-per-element-class)
  /// Set/Map equality.
  fn eq_filter_count_expr(
    &self,
    span: Span,
    haystack: &EqOperand,
    arrow: Expression<'a>,
  ) -> Expression<'a> {
    let filtered = self.call_expr(
      span,
      self.member_expr(span, self.spread_operand_expr(span, haystack), "filter"),
      vec![arrow],
    );
    self.member_expr(span, filtered, "length")
  }

  fn eq_set_expr(
    &mut self,
    span: Span,
    elem: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    let size_eq = Expression::new_binary_expression(
      span,
      self.member_expr(span, self.eq_operand_expr(span, l), "size"),
      BinaryOperator::StrictEquality,
      self.member_expr(span, self.eq_operand_expr(span, r), "size"),
      &self.builder,
    );
    let elem_name = self.fresh_temp();
    let body = if Self::eq_primitive_ty(elem) {
      self.call_expr(
        span,
        self.member_expr(span, self.eq_operand_expr(span, r), "has"),
        vec![self.ident_expr(span, &elem_name)],
      )
    } else {
      // Multiset equality: a one-way `every … some` containment is
      // asymmetric when a JS `Set` holds structurally-equal but
      // distinct elements (many-to-one matches). Equal sizes plus
      // equal matching counts per element class is symmetric and
      // injective, so element-class multiplicities must agree.
      let count_in = |emitter: &mut Self, haystack: &EqOperand| {
        let other_name = emitter.fresh_temp();
        let inner = emitter.eq_expr(
          span,
          elem,
          &EqOperand::Name(elem_name.clone()),
          &EqOperand::Name(other_name.clone()),
          depth + 1,
        );
        let arrow = emitter.one_param_arrow(span, &other_name, inner);
        emitter.eq_filter_count_expr(span, haystack, arrow)
      };
      let left_count = count_in(self, l);
      let right_count = count_in(self, r);
      Expression::new_binary_expression(
        span,
        left_count,
        BinaryOperator::StrictEquality,
        right_count,
        &self.builder,
      )
    };
    let every_arrow = self.one_param_arrow(span, &elem_name, body);
    let every = self.call_expr(
      span,
      self.member_expr(span, self.spread_operand_expr(span, l), "every"),
      vec![every_arrow],
    );
    self.and_all(span, vec![size_eq, every])
  }

  fn eq_map_expr(
    &mut self,
    span: Span,
    key_ty: &togi_types::Type,
    value_ty: &togi_types::Type,
    l: &EqOperand,
    r: &EqOperand,
    depth: usize,
  ) -> Expression<'a> {
    let size_eq = Expression::new_binary_expression(
      span,
      self.member_expr(span, self.eq_operand_expr(span, l), "size"),
      BinaryOperator::StrictEquality,
      self.member_expr(span, self.eq_operand_expr(span, r), "size"),
      &self.builder,
    );
    let entry_name = self.fresh_temp();
    let key_op = EqOperand::Index(Box::new(EqOperand::Name(entry_name.clone())), 0);
    let value_op = EqOperand::Index(Box::new(EqOperand::Name(entry_name.clone())), 1);
    let body = if Self::eq_primitive_ty(key_ty) {
      let has = self.call_expr(
        span,
        self.member_expr(span, self.eq_operand_expr(span, r), "has"),
        vec![self.eq_operand_expr(span, &key_op)],
      );
      let value_eq = self.eq_expr(
        span,
        value_ty,
        &value_op,
        &EqOperand::Call(
          Box::new(r.clone()),
          "get".to_owned(),
          Box::new(key_op.clone()),
        ),
        depth + 1,
      );
      self.and_all(span, vec![has, value_eq])
    } else {
      // Multiset equality over entries, as for `Set`: equal sizes
      // plus equal matching counts per entry class, so duplicate
      // structurally-equal keys cannot match many-to-one.
      let count_in = |emitter: &mut Self, haystack: &EqOperand| {
        let other_name = emitter.fresh_temp();
        let other_key = EqOperand::Index(Box::new(EqOperand::Name(other_name.clone())), 0);
        let other_value = EqOperand::Index(Box::new(EqOperand::Name(other_name.clone())), 1);
        let key_eq = emitter.eq_expr(span, key_ty, &key_op, &other_key, depth + 1);
        let value_eq = emitter.eq_expr(span, value_ty, &value_op, &other_value, depth + 1);
        let arrow = emitter.one_param_arrow(
          span,
          &other_name,
          emitter.and_all(span, vec![key_eq, value_eq]),
        );
        emitter.eq_filter_count_expr(span, haystack, arrow)
      };
      let left_count = count_in(self, l);
      let right_count = count_in(self, r);
      Expression::new_binary_expression(
        span,
        left_count,
        BinaryOperator::StrictEquality,
        right_count,
        &self.builder,
      )
    };
    let every_arrow = self.one_param_arrow(span, &entry_name, body);
    let every = self.call_expr(
      span,
      self.member_expr(span, self.spread_operand_expr(span, l), "every"),
      vec![every_arrow],
    );
    self.and_all(span, vec![size_eq, every])
  }

  /// Whether lowering `id` as an equality operand can run user
  /// statements that mutate bindings (a flattening `match`/`if`/
  /// block arm, a `Ref.set`/`update`): the shape whose statements
  /// the shared sink would run before a simple-name left operand
  /// is read. Constructor encoding and plain calls do not count.
  #[allow(
    clippy::match_same_arms,
    reason = "binary and pipe operands recurse identically"
  )]
  pub fn operand_may_mutate(body: &Body, id: ExprId, depth: usize) -> bool {
    if depth > 512 {
      return true;
    }
    match body.exprs.get(id.index()) {
      Some(Expr::Call { callee, args, .. }) => {
        let is_ref_write = matches!(
          body.exprs.get(callee.index()),
          Some(Expr::Member { name, .. }) if matches!(name.as_str(), "set" | "update")
        );
        is_ref_write
          || args.iter().any(|arg| {
            let value = match arg {
              CallArg::Positional(value)
              | CallArg::Spread(value)
              | CallArg::Named { value, .. } => *value,
            };
            Self::operand_may_mutate(body, value, depth + 1)
          })
          || (!matches!(body.exprs.get(callee.index()), Some(Expr::Path(_)))
            && Self::operand_may_mutate(body, *callee, depth + 1))
      },
      Some(Expr::Match { .. } | Expr::Block { .. } | Expr::Unsafe(_) | Expr::Handle { .. }) => true,
      Some(Expr::If {
        condition,
        then_branch,
        else_branch,
      }) =>
        Self::operand_may_mutate(body, *then_branch, depth + 1)
          || else_branch.is_some_and(|else_id| Self::operand_may_mutate(body, else_id, depth + 1))
          || matches!(condition, togi_hir::IfCondition::Expr(cond)
            if Self::operand_may_mutate(body, *cond, depth + 1)),
      Some(Expr::Binary { left, right, .. }) =>
        Self::operand_may_mutate(body, *left, depth + 1)
          || Self::operand_may_mutate(body, *right, depth + 1),
      Some(Expr::Unary { arg, .. } | Expr::Spread(arg) | Expr::Await(arg)) =>
        Self::operand_may_mutate(body, *arg, depth + 1),
      Some(Expr::Member { object, .. }) => Self::operand_may_mutate(body, *object, depth + 1),
      Some(Expr::Index { object, index }) =>
        Self::operand_may_mutate(body, *object, depth + 1)
          || Self::operand_may_mutate(body, *index, depth + 1),
      Some(Expr::Array(elements) | Expr::Tuple(elements)) => elements
        .iter()
        .any(|e| Self::operand_may_mutate(body, *e, depth + 1)),
      Some(Expr::Record { fields }) => fields
        .iter()
        .any(|f| Self::operand_may_mutate(body, f.value(), depth + 1)),
      Some(Expr::Pipe { left, right }) =>
        Self::operand_may_mutate(body, *left, depth + 1)
          || Self::operand_may_mutate(body, *right, depth + 1),
      Some(Expr::New { callee, args }) =>
        Self::operand_may_mutate(body, *callee, depth + 1)
          || args
            .iter()
            .any(|a| Self::operand_may_mutate(body, *a, depth + 1)),
      Some(Expr::Template { exprs, .. }) => exprs
        .iter()
        .any(|e| Self::operand_may_mutate(body, *e, depth + 1)),
      _ => false,
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "operand preparation and the three equality shapes stay together"
  )]
  pub fn lower_equality(
    &mut self,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let span = span_of(map.expr_range(id));
    let Expr::Binary { op, left, right } = body.expr(id).clone() else {
      return Expression::new_null_literal(span, &self.builder);
    };
    let negated = op == BinaryOp::NotEqual;
    // A bounded generic parameter compares through its `$eq`
    // evidence even against a literal (the instantiated type is
    // not necessarily the literal's), so the literal shortcut
    // below does not apply to it.
    let param_eq = [&left.0, &right.0].iter().any(|id| {
      self.expr_types.get(*id).is_some_and(|ty| {
        self
          .param_bound_name(ty, togi_hir::BuiltinBound::Eq)
          .is_some()
      })
    });
    if !param_eq && (Self::is_non_nan_literal(body, left) || Self::is_non_nan_literal(body, right))
    {
      let mut lowered = self
        .lower_exprs_seq(&[left, right], body, map, sink)
        .into_iter();
      let l = lowered.next().expect("two operands lowered");
      let r = lowered.next().expect("two operands lowered");
      let operator = if negated {
        BinaryOperator::StrictInequality
      } else {
        BinaryOperator::StrictEquality
      };
      return Expression::new_binary_expression(span, l, operator, r, &self.builder);
    }
    // The right operand prepares into a private sink: when it
    // emitted statements, a simple-name left operand is captured
    // into a temporary first, so the right operand's mutations
    // cannot change the value compared (`a == match … { a = 99; … }`).
    let prepare =
      |emitter: &mut Self, id: ExprId, target_sink: &mut Vec<Statement<'a>>| -> String {
        if emitter.is_simple_name(body, id) {
          match body.exprs.get(id.index()) {
            Some(Expr::Name(name)) => emitter.lookup(name),
            _ => String::new(),
          }
        } else {
          let temp = emitter.fresh_temp();
          let temp_span = span_of(map.expr_range(id));
          target_sink.push(emitter.declare_temp(temp_span, &temp));
          emitter.assign_expr_to(id, &temp, body, map, target_sink);
          temp
        }
      };
    let l_simple = self.is_simple_name(body, left);
    let mut l = prepare(self, left, sink);
    let mut r_sink: Vec<Statement<'a>> = Vec::new();
    let r = prepare(self, right, &mut r_sink);
    if !r_sink.is_empty() && l_simple && Self::operand_may_mutate(body, right, 0) {
      let capture = self.fresh_temp();
      let left_span = span_of(map.expr_range(left));
      sink.push(self.variable_statement(
        left_span,
        oxc_ast::ast::VariableDeclarationKind::Const,
        &capture,
        Some(self.ident_expr(left_span, &l)),
      ));
      l = capture;
    }
    sink.append(&mut r_sink);
    // Type-directed extern-vs-Option equality (G3e), mirroring the
    // `match_paths.rs` split: a JS `null` extern is absence under
    // the loose `== null` test a `match` pattern uses, never the
    // strict `=== undefined` of the `Option` encoding.
    let extern_option = match (
      self.expr_types.get(&left.0).cloned(),
      self.expr_types.get(&right.0).cloned(),
    ) {
      (Some(lt), Some(rt)) if lt.is_extern() =>
        rt.option_inner().map(|inner| (l.clone(), r.clone(), inner)),
      (Some(lt), Some(rt)) if rt.is_extern() =>
        lt.option_inner().map(|inner| (r.clone(), l.clone(), inner)),
      _ => None,
    };
    if let Some((ext, opt, inner)) = extern_option {
      let equality = self.eq_extern_option_expr(span, &inner, &ext, &opt);
      return if negated {
        Expression::new_unary_expression(span, UnaryOperator::LogicalNot, equality, &self.builder)
      } else {
        equality
      };
    }
    // A bounded generic parameter compares through its `$eq_T`
    // evidence parameter (the instantiated type may be a struct
    // the evidence compares structurally).
    let param_evidence = [&left.0, &right.0].iter().find_map(|id| {
      self
        .expr_types
        .get(*id)
        .and_then(|ty| self.param_bound_name(ty, togi_hir::BuiltinBound::Eq))
    });
    if let Some(evidence) = param_evidence {
      let equality = self.call_expr(span, self.ident_expr(span, &evidence), vec![
        self.ident_expr(span, &l),
        self.ident_expr(span, &r),
      ]);
      return if negated {
        Expression::new_unary_expression(span, UnaryOperator::LogicalNot, equality, &self.builder)
      } else {
        equality
      };
    }
    let structural_ty = [
      self.expr_types.get(&left.0).cloned(),
      self.expr_types.get(&right.0).cloned(),
    ]
    .into_iter()
    .flatten()
    .find(|ty| self.needs_structural_eq(ty));
    if let Some(ty) = structural_ty {
      let equality = self.eq_expr(span, &ty, &EqOperand::Name(l), &EqOperand::Name(r), 0);
      return if negated {
        Expression::new_unary_expression(span, UnaryOperator::LogicalNot, equality, &self.builder)
      } else {
        equality
      };
    }
    // ADR-0025: when both sides are `Int` (which excludes `NaN`),
    // plain `===`/`!==` suffices — no SameValueZero fallback.
    let both_int = self
      .expr_types
      .get(&left.0)
      .is_some_and(togi_types::Type::is_int)
      && self
        .expr_types
        .get(&right.0)
        .is_some_and(togi_types::Type::is_int);
    if both_int {
      let operator = if negated {
        BinaryOperator::StrictInequality
      } else {
        BinaryOperator::StrictEquality
      };
      return Expression::new_binary_expression(
        span,
        self.ident_expr(span, &l),
        operator,
        self.ident_expr(span, &r),
        &self.builder,
      );
    }
    let eq = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &l),
      BinaryOperator::StrictEquality,
      self.ident_expr(span, &r),
      &self.builder,
    );
    let l_nan = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &l),
      BinaryOperator::StrictInequality,
      self.ident_expr(span, &l),
      &self.builder,
    );
    let r_nan = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &r),
      BinaryOperator::StrictInequality,
      self.ident_expr(span, &r),
      &self.builder,
    );
    let both_nan =
      Expression::new_logical_expression(span, l_nan, LogicalOperator::And, r_nan, &self.builder);
    let either =
      Expression::new_logical_expression(span, eq, LogicalOperator::Or, both_nan, &self.builder);
    if negated {
      Expression::new_unary_expression(span, UnaryOperator::LogicalNot, either, &self.builder)
    } else {
      either
    }
  }
}
