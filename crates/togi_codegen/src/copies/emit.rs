//! Emission of the copies module's plan: the one copy helper
//! ([`Emitter::copy_along_shape`]), the transfer sites that consult
//! the plan (entering / leaving a `mut` root), and the newness and
//! leaving-shape analyses that prune copies step by step.

use std::collections::BTreeSet;

use oxc_allocator::{ArenaVec, CloneIn, GetAllocator};
use oxc_ast::ast::{
  Argument,
  ArrayExpressionElement,
  ArrowFunctionBody,
  AssignmentOperator,
  BinaryOperator,
  Expression,
  LogicalOperator,
  ObjectPropertyKind,
  SpreadElement,
  Statement,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_hir::{Body, CallArg, Expr, ExprId};
use togi_types::{Type, TypeData};

use super::{Hint, Step, WrittenShape, access_path_filtered, expr_children};
use crate::{emitter::Emitter, stmt::CopyShape};

/// The shallow copy kinds of the explicit JavaScript conversions
/// (`Array::fromJs`, `toJs`, …), whose copy is the conversion itself
/// rather than a value-semantics copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyKind {
  Array,
  Map,
  Set,
  Record,
}

impl Emitter<'_> {
  /// The access path of `id` from a binding root, with `.0` on a
  /// one-field newtype skipped as a transparent (zero-step) access:
  /// the newtype is its payload at runtime (ADR-0021), so a path
  /// through it records the steps below it against the root.
  pub fn access_path_for(&self, body: &Body, id: ExprId) -> Option<(String, Vec<Step>)> {
    access_path_filtered(body, id, &|_, object, name| {
      self.is_newtype_zero(object, name)
    })
  }

  /// Whether a value of type `ty` carries mutable nested containers
  /// a path copy must not share with its source: a native collection,
  /// a record, a tuple (a JavaScript array at runtime), a plain
  /// `Option` payload, or a nominal whose shape is a plain struct /
  /// collection-wrapping newtype. `JsArray`/`JsMap` extern
  /// references, enums and primitives are never copyable.
  pub(crate) fn is_copyable_type(&self, ty: &Type, depth: usize) -> bool {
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
        if decl.module == "core" {
          if decl.name == "Option"
            && let Some(payload) = ty
              .option_inner()
              .filter(|inner| inner.option_inner().is_none())
          {
            return self.is_copyable_type(&payload, depth + 1);
          }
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
            let payload = substitute(&shape.fields[0].1, shape, args);
            self.is_copyable_type(&payload, depth + 1)
          },
          Some(_) => true,
          None => false,
        }
      },
      _ => false,
    }
  }

  /// The written shape of the binding `name` in the current plan.
  #[must_use]
  pub fn shape_of_name(&self, name: &str) -> WrittenShape {
    self
      .copies
      .plan
      .as_ref()
      .and_then(|plan| plan.shapes.get(name).cloned())
      .or_else(|| {
        self
          .copies
          .module
          .as_ref()
          .and_then(|module| module.shapes.get(name).cloned())
      })
      .unwrap_or_default()
  }

  /// The shape below `path` of the binding `name`.
  #[must_use]
  pub fn shape_below_name(&self, name: &str, path: &[Step]) -> WrittenShape {
    self.shape_of_name(name).below(path)
  }

  fn plan_pos(&self, id: ExprId) -> usize {
    self
      .copies
      .plan
      .as_ref()
      .and_then(|plan| plan.order.get(&id.0).copied())
      .unwrap_or(usize::MAX)
  }

  /// Whether a write through `root` that mutates a container at or
  /// below `path` can still happen after `id` (counting a later loop
  /// iteration as later, and a closure body's position by where the
  /// closure textually sits).
  pub(crate) fn later_write(&self, id: ExprId, root: &str, path: &[Step]) -> bool {
    let Some(plan) = &self.copies.plan else {
      return true;
    };
    let pos = self.plan_pos(id);
    let loops = plan.loops_of.get(&id.0).cloned().unwrap_or_default();
    let affects = |write: &crate::copies::WriteRec| {
      write.root == root
        && write.container.len() >= path.len()
        && write.container[.. path.len()] == *path
    };
    if plan.writes.iter().any(|write| {
      affects(write)
        && (write.pos > pos
          || pos == usize::MAX
          || write.loops.iter().any(|loop_id| loops.contains(loop_id)))
    }) {
      return true;
    }
    // Writes in other module bodies: later top-level items are
    // later; inside a function, any module write may still happen
    // after this point when the function is called.
    plan.item_index.map_or_else(
      || plan.module.writes.iter().any(|(_, write)| affects(write)),
      |mine| {
        plan
          .module
          .writes
          .iter()
          .any(|(index, write)| *index > mine && affects(write))
      },
    )
  }

  /// Every binding root read by `id`'s subtree (for liveness),
  /// descending blocks (statements and tail) and closure bodies.
  fn roots_read(&self, body: &Body, id: ExprId, depth: usize) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut seen = BTreeSet::new();
    self.roots_read_into(body, id, depth, &mut seen, &mut out);
    out
  }

  fn roots_read_into(
    &self,
    body: &Body,
    id: ExprId,
    depth: usize,
    seen: &mut BTreeSet<u32>,
    out: &mut BTreeSet<String>,
  ) {
    if depth > 512 || !seen.insert(id.0) {
      return;
    }
    if let Some((root, _)) = self.access_path_for(body, id) {
      out.insert(root);
      return;
    }
    match body.exprs.get(id.index()).cloned() {
      Some(Expr::Block { statements, tail }) => {
        for stmt in &statements {
          self.roots_read_stmt(body, stmt, depth + 1, seen, out);
        }
        if let Some(tail) = tail {
          self.roots_read_into(body, tail, depth + 1, seen, out);
        }
      },
      _ =>
        for child in expr_children(body, id) {
          self.roots_read_into(body, child, depth + 1, seen, out);
        },
    }
  }

  fn roots_read_stmt(
    &self,
    body: &Body,
    stmt: &togi_hir::Statement,
    depth: usize,
    seen: &mut BTreeSet<u32>,
    out: &mut BTreeSet<String>,
  ) {
    use togi_hir::Statement as St;
    match stmt {
      St::Let {
        init, else_block, ..
      } => {
        self.roots_read_into(body, *init, depth, seen, out);
        if let Some(else_id) = else_block {
          self.roots_read_into(body, *else_id, depth, seen, out);
        }
      },
      St::Assign { target, value, .. } => {
        self.roots_read_into(body, *target, depth, seen, out);
        self.roots_read_into(body, *value, depth, seen, out);
      },
      St::Expr(expr) | St::Return(Some(expr)) => {
        self.roots_read_into(body, *expr, depth, seen, out);
      },
      St::LocalFn { definition, .. } => {
        self.roots_read_into(body, *definition, depth, seen, out);
      },
      St::For {
        iterable,
        body: loop_body,
        ..
      } => {
        match iterable {
          togi_hir::ForIterable::Expr(expr) => {
            self.roots_read_into(body, *expr, depth, seen, out);
          },
          togi_hir::ForIterable::Range { start, end, .. } => {
            self.roots_read_into(body, *start, depth, seen, out);
            self.roots_read_into(body, *end, depth, seen, out);
          },
        }
        self.roots_read_into(body, *loop_body, depth, seen, out);
      },
      St::While {
        condition,
        body: loop_body,
      } => {
        match condition {
          togi_hir::IfCondition::Expr(expr) | togi_hir::IfCondition::Let { value: expr, .. } => {
            self.roots_read_into(body, *expr, depth, seen, out);
          },
        }
        self.roots_read_into(body, *loop_body, depth, seen, out);
      },
      St::Return(None) | St::Break | St::Continue | St::Unsupported { .. } => {},
    }
  }

  /// Whether any root `id` reads is written after `id`.
  pub(crate) fn any_later_write(&self, body: &Body, id: ExprId) -> bool {
    self
      .roots_read(body, id, 0)
      .iter()
      .any(|root| self.later_write(id, root, &[]))
  }
}

impl<'a> Emitter<'a> {
  /// A collision-free temporary for copy arrows / IIFEs (`_togi_cp`,
  /// `_togi_cp$`, …).
  fn copy_temp_name(&self) -> String {
    let mut attempt = 0_u32;
    loop {
      let candidate = format!("_togi_cp{}", "$".repeat(attempt as usize));
      if !self.all_user_names.contains(&candidate) {
        return candidate;
      }
      attempt += 1;
    }
  }

  /// The explicit shallow copy of a conversion (`xs.slice()`,
  /// `new Map(xs)`, `{ ...x }`).
  pub fn shallow_copy(&self, span: Span, kind: CopyKind, value: Expression<'a>) -> Expression<'a> {
    match kind {
      CopyKind::Record => {
        let mut properties = ArenaVec::new_in(&self.builder);
        properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
          span,
          value,
          &self.builder,
        )));
        Expression::new_object_expression(span, properties, &self.builder)
      },
      CopyKind::Array => self.call_expr(span, self.member_expr(span, value, "slice"), Vec::new()),
      CopyKind::Map | CopyKind::Set => {
        let mut arguments = ArenaVec::new_in(&self.builder);
        arguments.push(Argument::from(value));
        Expression::new_new_expression(
          span,
          self.ident_expr(span, if kind == CopyKind::Map { "Map" } else { "Set" }),
          None,
          arguments,
          &self.builder,
        )
      },
    }
  }

  /// Copies `value` along `shape` (the plan-carrying copy): a new
  /// container at every written node, sharing everything else.
  /// `src` is the source expression `value` was lowered from, when
  /// known, for the newness pruning: a part of the value that is
  /// already new along the shape is not copied again.
  pub fn copy_along_shape(
    &self,
    body: Option<&Body>,
    src: Option<ExprId>,
    span: Span,
    ty: Option<&Type>,
    shape: &WrittenShape,
    value: Expression<'a>,
  ) -> Expression<'a> {
    if shape.is_empty() {
      return value;
    }
    if let (Some(body), Some(src)) = (body, src)
      && self.new_along(body, src, ty.cloned(), shape, 0)
    {
      return value;
    }
    if is_pure_value(&value) {
      let allocator = self.builder.allocator();
      return self.copy_along_rec(span, &|| value.clone_in(allocator), ty, shape, 0);
    }
    let param = self.copy_temp_name();
    let body_expr = self.copy_along_rec(span, &|| self.ident_expr(span, &param), ty, shape, 0);
    let arrow = self.copy_arrow(span, &param, body_expr);
    self.call_expr(span, arrow, vec![value])
  }

  fn copy_arrow(&self, span: Span, param: &str, body: Expression<'a>) -> Expression<'a> {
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

  /// The full written shape of a type (every container written), for
  /// a [`WrittenShape::deep`] node.
  fn all_shape(&self, ty: Option<&Type>, depth: usize) -> WrittenShape {
    let mut shape = WrittenShape::default();
    if depth > 16 {
      return shape;
    }
    let Some(ty) = ty else { return shape };
    let elem_all = |this: &Self, inner: &Type| -> WrittenShape {
      let mut child = this.all_shape(Some(inner), depth + 1);
      child.self_written = true;
      child
    };
    match ty.data() {
      TypeData::Array(elem) | TypeData::Set(elem) => {
        shape.self_written = true;
        shape.place(&[Step::Elem], &elem_all(self, elem));
        shape
      },
      TypeData::Map(_, value) => {
        shape.self_written = true;
        shape.place(&[Step::Elem], &elem_all(self, value));
        shape
      },
      TypeData::Tuple(elems) => {
        shape.self_written = true;
        for elem in elems {
          shape.place(&[Step::Elem], &elem_all(self, elem));
        }
        shape
      },
      TypeData::Record { fields, .. } => {
        shape.self_written = true;
        for (name, field_ty) in fields {
          shape.place(&[Step::Field(name.clone())], &elem_all(self, field_ty));
        }
        shape
      },
      TypeData::Nominal { decl, args, .. } => {
        if decl.module == "core" {
          return match decl.name.as_str() {
            "Array" | "Set" if let Some(elem) = args.first() => {
              let mut s = WrittenShape {
                self_written: true,
                ..WrittenShape::default()
              };
              s.place(&[Step::Elem], &elem_all(self, elem));
              s
            },
            "Map" if args.len() > 1 => {
              let mut s = WrittenShape {
                self_written: true,
                ..WrittenShape::default()
              };
              s.place(&[Step::Elem], &elem_all(self, &args[1]));
              s
            },
            "Option" if let Some(payload) = args.first() =>
              self.all_shape(Some(payload), depth + 1),
            "Result" if args.len() > 1 => {
              let mut s = WrittenShape::default();
              s.place(
                &[Step::Field("value".to_owned())],
                &elem_all(self, &args[0]),
              );
              s.place(
                &[Step::Field("error".to_owned())],
                &elem_all(self, &args[1]),
              );
              s
            },
            _ => WrittenShape::default(),
          };
        }
        match self
          .copy_shapes
          .get(&(decl.module.clone(), decl.name.clone()))
        {
          Some(shape_decl) if shape_decl.fields.len() == 1 && shape_decl.fields[0].0.is_empty() => {
            let payload = substitute(&shape_decl.fields[0].1, shape_decl, args);
            self.all_shape(Some(&payload), depth + 1)
          },
          Some(shape_decl) => {
            shape.self_written = true;
            for (name, field_ty) in &shape_decl.fields {
              if name.is_empty() {
                continue;
              }
              let field_ty = substitute(field_ty, shape_decl, args);
              shape.place(&[Step::Field(name.clone())], &elem_all(self, &field_ty));
            }
            shape
          },
          None => WrittenShape::default(),
        }
      },
      _ => WrittenShape::default(),
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per container kind, like the other lowering helpers"
  )]
  fn copy_along_rec(
    &self,
    span: Span,
    base: &dyn Fn() -> Expression<'a>,
    ty: Option<&Type>,
    shape: &WrittenShape,
    depth: usize,
  ) -> Expression<'a> {
    if shape.is_empty() || depth > 32 {
      return base();
    }
    let owned;
    let shape_ref: &WrittenShape = if shape.deep {
      owned = self.all_shape(ty, 0);
      &owned
    } else {
      shape
    };
    if shape_ref.is_empty() {
      return base();
    }
    let elem_child = shape_ref.children.get(&Step::Elem);
    let field_children: Vec<(&String, &WrittenShape)> = shape_ref
      .children
      .iter()
      .filter_map(|(step, child)| match step {
        Step::Field(name) => Some((name, child)),
        Step::Elem => None,
      })
      .collect();
    match ty.map(Type::data) {
      Some(TypeData::Array(elem)) => {
        return self.copy_array_like(span, base, Some(elem), elem_child);
      },
      Some(TypeData::Tuple(elems)) => {
        if let Some(child) = elem_child {
          let mut elements = ArenaVec::new_in(&self.builder);
          for (index, elem_ty) in elems.iter().enumerate() {
            let value = self.copy_along_rec(
              span,
              &|| self.index_expr(span, base(), index),
              Some(elem_ty),
              child,
              depth + 1,
            );
            elements.push(value.into());
          }
          return Expression::new_array_expression(span, elements, &self.builder);
        }
        return self.slice_expr(span, base);
      },
      Some(TypeData::Set(elem)) => {
        if let Some(child) = elem_child.filter(|child| !child.is_empty()) {
          let child = child.clone();
          let elem = (**elem).clone();
          let param = self.copy_temp_name();
          let body = self.copy_along_rec(
            span,
            &|| self.ident_expr(span, &param),
            Some(&elem),
            &child,
            depth + 1,
          );
          let arrow = self.copy_arrow(span, &param, body);
          let mut elements = ArenaVec::new_in(&self.builder);
          elements.push(ArrayExpressionElement::new_spread_element(
            span,
            base(),
            &self.builder,
          ));
          let array = Expression::new_array_expression(span, elements, &self.builder);
          let mapped = self.call_expr(span, self.member_expr(span, array, "map"), vec![arrow]);
          return self.new_collection_expr(span, "Set", mapped);
        }
        return self.new_collection_expr(span, "Set", base());
      },
      Some(TypeData::Map(_, value)) => {
        if let Some(child) = elem_child.filter(|child| !child.is_empty()) {
          return self.copy_map_values(span, base, value, child, depth);
        }
        return self.new_collection_expr(span, "Map", base());
      },
      Some(TypeData::Record { fields, .. }) => {
        let overrides: Vec<(String, Expression<'a>)> = field_children
          .iter()
          .filter(|(_, child)| !child.is_empty())
          .filter_map(|(name, child)| {
            // A shape from a same-named binding elsewhere may name
            // fields this type does not have; never read them.
            let field_ty = Some(fields.iter().find(|(n, _)| n == *name).map(|(_, ty)| ty)?);

            Some((
              (*name).clone(),
              self.copy_along_rec(
                span,
                &|| self.field_expr(span, base(), name),
                field_ty,
                child,
                depth + 1,
              ),
            ))
          })
          .collect();
        return self.spread_object(span, base, overrides);
      },
      Some(TypeData::Nominal { decl, args, .. }) => {
        return self.copy_nominal(span, base, decl, args, shape_ref, depth);
      },
      _ => {},
    }
    // A known non-container type (a primitive, `Ref`, a function, an
    // extern reference) is never copied into, whatever the shape
    // says — the shape merged every index's writes, so a scalar
    // element of a tuple can carry a container sibling's shape.
    if let Some(ty) = ty
      && !matches!(
        ty.data(),
        TypeData::Var(_)
          | TypeData::Param { .. }
          | TypeData::Unknown
          | TypeData::Union(_)
          | TypeData::Extern
          | TypeData::Literal(_)
      )
    {
      return base();
    }
    // Uninformed type: guess from the shape (field steps read as a
    // record, an element step / hint as the collection it implies).
    if !field_children.is_empty() {
      let overrides: Vec<(String, Expression<'a>)> = field_children
        .iter()
        .map(|(name, child)| {
          (
            (*name).clone(),
            self.copy_along_rec(
              span,
              &|| self.field_expr(span, base(), name),
              None,
              child,
              depth + 1,
            ),
          )
        })
        .collect();
      return self.spread_object(span, base, overrides);
    }
    match shape_ref.hint {
      Some(Hint::Map) => self.new_collection_expr(span, "Map", base()),
      Some(Hint::Set) => self.new_collection_expr(span, "Set", base()),
      Some(Hint::Array) => self.copy_array_like(span, base, None, elem_child),
      None if elem_child.is_some() => self.copy_array_like(span, base, None, elem_child),
      Some(Hint::Record) => self.spread_object(span, base, Vec::new()),
      _ => base(),
    }
  }

  fn copy_array_like(
    &self,
    span: Span,
    base: &dyn Fn() -> Expression<'a>,
    elem_ty: Option<&Type>,
    elem_child: Option<&WrittenShape>,
  ) -> Expression<'a> {
    elem_child.filter(|child| !child.is_empty()).map_or_else(
      || self.slice_expr(span, base),
      |child| {
        let param = self.copy_temp_name();
        let body = self.copy_along_rec(span, &|| self.ident_expr(span, &param), elem_ty, child, 0);
        let arrow = self.copy_arrow(span, &param, body);
        self.call_expr(span, self.member_expr(span, base(), "map"), vec![arrow])
      },
    )
  }

  fn slice_expr(&self, span: Span, base: &dyn Fn() -> Expression<'a>) -> Expression<'a> {
    self.call_expr(span, self.member_expr(span, base(), "slice"), Vec::new())
  }

  fn new_collection_expr(&self, span: Span, ctor: &str, value: Expression<'a>) -> Expression<'a> {
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(value));
    Expression::new_new_expression(
      span,
      self.ident_expr(span, ctor),
      None,
      arguments,
      &self.builder,
    )
  }

  /// `new Map(base().map(...))` cannot rebuild entries without
  /// destructuring; the loop form rebuilds one entry at a time:
  /// `((src) => { const out = new Map(); for (const e of src)
  /// out.set(e[0], copy(e[1])); return out; })(v)`.
  fn copy_map_values(
    &self,
    span: Span,
    base: &dyn Fn() -> Expression<'a>,
    value_ty: &Type,
    child: &WrittenShape,
    depth: usize,
  ) -> Expression<'a> {
    let src = format!("{}_src", self.copy_temp_name());
    let out = format!("{}_out", self.copy_temp_name());
    let elem = format!("{}_elem", self.copy_temp_name());
    let deep_value = self.copy_along_rec(
      span,
      &|| self.index_expr(span, self.ident_expr(span, &elem), 1),
      Some(value_ty),
      child,
      depth + 1,
    );
    let key = self.index_expr(span, self.ident_expr(span, &elem), 0);
    let insert = self.call_expr(
      span,
      self.member_expr(span, self.ident_expr(span, &out), "set"),
      vec![key, deep_value],
    );
    let empty = Expression::new_new_expression(
      span,
      self.ident_expr(span, "Map"),
      None,
      ArenaVec::new_in(&self.builder),
      &self.builder,
    );
    let left = oxc_ast::ast::ForStatementLeft::VariableDeclaration(
      self.variable_declaration_boxed(span, VariableDeclarationKind::Const, &elem, None),
    );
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

  fn spread_object(
    &self,
    span: Span,
    base: &dyn Fn() -> Expression<'a>,
    overrides: Vec<(String, Expression<'a>)>,
  ) -> Expression<'a> {
    let mut properties = ArenaVec::new_in(&self.builder);
    properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
      span,
      base(),
      &self.builder,
    )));
    for (name, value) in overrides {
      properties.push(self.field_property(span, &name, value));
    }
    Expression::new_object_expression(span, properties, &self.builder)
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

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per nominal kind, like the other lowering helpers"
  )]
  fn copy_nominal(
    &self,
    span: Span,
    base: &dyn Fn() -> Expression<'a>,
    decl: &togi_types::DeclKey,
    args: &[Type],
    shape: &WrittenShape,
    depth: usize,
  ) -> Expression<'a> {
    if decl.module == "core" {
      return match decl.name.as_str() {
        "Array" if let Some(elem) = args.first() => self.copy_along_rec(
          span,
          base,
          Some(&Type::array(elem.clone())),
          shape,
          depth + 1,
        ),
        "Set" if let Some(elem) = args.first() =>
          self.copy_along_rec(span, base, Some(&Type::set(elem.clone())), shape, depth + 1),
        "Map" if args.len() > 1 => self.copy_along_rec(
          span,
          base,
          Some(&Type::map(args[0].clone(), args[1].clone())),
          shape,
          depth + 1,
        ),
        "Option" => {
          let Some(payload) = args.first() else {
            return base();
          };
          // A nested `Option`'s `None` is a marker object: copying
          // it as its payload would break the marker, and the
          // payload write paths a shape can name do not reach
          // through the encoding honestly; leave it shared.
          if payload.option_inner().is_some() {
            return base();
          }
          if !is_copyable_kind(self, payload) {
            return base();
          }
          let copied = self.copy_along_rec(span, base, Some(payload), shape, depth + 1);
          self.none_guarded(span, base(), copied, base())
        },
        "Result" if args.len() > 1 => {
          let overrides: Vec<(String, Expression<'a>)> = shape
            .children
            .iter()
            .filter_map(|(step, child)| match step {
              Step::Field(name) if name == "value" => Some((
                name.clone(),
                self.copy_along_rec(
                  span,
                  &|| self.field_expr(span, base(), "value"),
                  Some(&args[0]),
                  child,
                  depth + 1,
                ),
              )),
              Step::Field(name) if name == "error" => Some((
                name.clone(),
                self.copy_along_rec(
                  span,
                  &|| self.field_expr(span, base(), "error"),
                  Some(&args[1]),
                  child,
                  depth + 1,
                ),
              )),
              _ => None,
            })
            .collect();
          self.spread_object(span, base, overrides)
        },
        // `Ref` and every other core nominal are never entered.
        _ => base(),
      };
    }
    match self
      .copy_shapes
      .get(&(decl.module.clone(), decl.name.clone()))
    {
      Some(shape_decl) if shape_decl.fields.len() == 1 && shape_decl.fields[0].0.is_empty() => {
        let payload = substitute(&shape_decl.fields[0].1, shape_decl, args);
        self.copy_along_rec(span, base, Some(&payload), shape, depth + 1)
      },
      Some(shape_decl) => {
        let overrides: Vec<(String, Expression<'a>)> = shape
          .children
          .iter()
          .filter(|(_, child)| !child.is_empty())
          .filter_map(|(step, child)| match step {
            Step::Field(name) => {
              // Skip fields this declaration does not have (a shape
              // unioned from a same-named binding elsewhere).
              let field_ty = shape_decl
                .fields
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, ty)| substitute(ty, shape_decl, args))?;
              Some((
                name.clone(),
                self.copy_along_rec(
                  span,
                  &|| self.field_expr(span, base(), name),
                  Some(&field_ty),
                  child,
                  depth + 1,
                ),
              ))
            },
            Step::Elem => None,
          })
          .collect();
        self.spread_object(span, base, overrides)
      },
      None => {
        // An enum (or a struct this body did not load): spread and
        // override the written fields, whatever variant holds them.
        // A unit variant is a string and a field may belong to
        // another variant, so each override spreads only when the
        // field is present, under an object guard.
        let mut properties = ArenaVec::new_in(&self.builder);
        properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
          span,
          base(),
          &self.builder,
        )));
        let mut any = false;
        for (step, child) in &shape.children {
          let Step::Field(name) = step else { continue };
          if child.is_empty() {
            continue;
          }
          any = true;
          let copied = self.copy_along_rec(
            span,
            &|| self.field_expr(span, base(), name),
            None,
            child,
            depth + 1,
          );
          let present = Expression::new_binary_expression(
            span,
            Expression::new_string_literal(span, self.alloc(name), None, &self.builder),
            BinaryOperator::In,
            base(),
            &self.builder,
          );
          let mut inner = ArenaVec::new_in(&self.builder);
          inner.push(self.field_property(span, name, copied));
          let object = Expression::new_object_expression(span, inner, &self.builder);
          let empty =
            Expression::new_object_expression(span, ArenaVec::new_in(&self.builder), &self.builder);
          let conditional =
            Expression::new_conditional_expression(span, present, object, empty, &self.builder);
          properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
            span,
            conditional,
            &self.builder,
          )));
        }
        if any {
          let copied = Expression::new_object_expression(span, properties, &self.builder);
          let is_object = Expression::new_logical_expression(
            span,
            Expression::new_binary_expression(
              span,
              base(),
              BinaryOperator::Inequality,
              Expression::new_null_literal(span, &self.builder),
              &self.builder,
            ),
            LogicalOperator::And,
            Expression::new_binary_expression(
              span,
              Expression::new_unary_expression(
                span,
                oxc_ast::ast::UnaryOperator::Typeof,
                base(),
                &self.builder,
              ),
              BinaryOperator::StrictEquality,
              Expression::new_string_literal(span, self.alloc("object"), None, &self.builder),
              &self.builder,
            ),
            &self.builder,
          );
          Expression::new_conditional_expression(span, is_object, copied, base(), &self.builder)
        } else {
          base()
        }
      },
    }
  }
}

/// Whether a value of this type is a container a copy can enter
/// (mirrors the kinds [`Emitter::copy_along_rec`] copies).
fn is_copyable_kind(emitter: &Emitter<'_>, ty: &Type) -> bool {
  match ty.data() {
    TypeData::Array(_)
    | TypeData::Map(..)
    | TypeData::Set(_)
    | TypeData::Record { .. }
    | TypeData::Tuple(_) => true,
    TypeData::Nominal { decl, .. } =>
      decl.module == "core"
        && matches!(
          decl.name.as_str(),
          "Array" | "Map" | "Set" | "Option" | "Result"
        )
        || emitter
          .plain_object_nominals
          .contains(&(decl.module.clone(), decl.name.clone()))
        || emitter
          .copy_shapes
          .contains_key(&(decl.module.clone(), decl.name.clone())),
    _ => false,
  }
}

/// Whether `value` is a pure access path (an identifier, or a
/// member/index chain over pure parts) that a copy may read several
/// times without re-evaluating a call.
fn is_pure_value(value: &Expression<'_>) -> bool {
  match value {
    Expression::Identifier(_) => true,
    Expression::StaticMemberExpression(member) => is_pure_value(&member.object),
    Expression::ComputedMemberExpression(member) =>
      is_pure_value(&member.object) && is_pure_value(&member.expression),
    Expression::PrivateFieldExpression(member) => is_pure_value(&member.object),
    _ => false,
  }
}

fn substitute(ty: &Type, shape_decl: &CopyShape, args: &[Type]) -> Type {
  crate::derive::substitute_type_params(ty, &shape_decl.generic_params, args, 0)
}

impl<'a> Emitter<'a> {
  /// The leaving copy for a value read at `id` being transferred to a
  /// new home (bound, stored, passed, returned): copied along the
  /// written shape below where it was read, when a later write can
  /// still follow. Replaces the old `transfer_copy` /
  /// `transfer_copy` sites.
  pub fn transfer_copy(
    &self,
    body: &Body,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    // A raw generator call (delegation suppressed so an inline
    // `ctl` loop can drive it, or a `ctl` callee called outside a
    // generator) evaluates to the generator object, not the
    // declared result: copying along the result type would call
    // `.map`/`.slice` on it. The inline loop applies this copy to
    // the driven result (`step.value`) instead.
    let raw_generator_call = matches!(value, Expression::CallExpression(_))
      && (self.suppress_delegate_call == Some(id)
        || matches!(
          body.exprs.get(id.index()),
          Some(Expr::Call { callee, .. }) if self.callee_is_gen(*callee)
        ));
    if raw_generator_call {
      return value;
    }
    let shape = self.leaving_shape(body, id, 0);
    if shape.is_empty() {
      return value;
    }
    if !self.any_later_write(body, id) {
      return value;
    }
    let ty = self.expr_types.get(&id.0);
    self.entry_copy_value(Some(body), Some(id), span, ty, &shape, value)
  }

  /// The leaving copy of a value a function, closure or `handle`
  /// returns (see [`crate::copies::result_leaves`]).
  pub fn result_copy(
    &self,
    body: &Body,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    let is_result = self
      .copies
      .plan
      .as_ref()
      .is_some_and(|plan| plan.results.contains(&id.0));
    let is_constructor = matches!(
      body.exprs.get(id.index()),
      Some(Expr::Call { callee, .. }) if self.ctor_of_expr(*callee).is_some()
    );
    if !is_result || is_constructor {
      return value;
    }
    self.transfer_copy(body, span, id, value)
  }

  /// An entering copy: like [`Self::copy_along_shape`], but when
  /// the source container is already new (a fresh literal, a
  /// `slice`/`filter`/`map` result, …) its elements are copied in
  /// place instead of into a second container.
  pub fn entry_copy_value(
    &self,
    body: Option<&Body>,
    src: Option<ExprId>,
    span: Span,
    ty: Option<&Type>,
    shape: &WrittenShape,
    value: Expression<'a>,
  ) -> Expression<'a> {
    if shape.is_empty() {
      return value;
    }
    if let (Some(body), Some(src)) = (body, src) {
      if self.new_along(body, src, ty.cloned(), shape, 0) {
        return value;
      }
      let fresh_root = WrittenShape {
        self_written: true,
        ..WrittenShape::default()
      };
      if self.new_along(body, src, ty.cloned(), &fresh_root, 0)
        && let Some(TypeData::Array(elem)) = ty.map(Type::data)
        && let Some(elem_child) = shape.children.get(&Step::Elem).filter(|c| !c.is_empty())
      {
        let elem = (**elem).clone();
        let child = elem_child.clone();
        return self.copy_array_in_place(span, value, &elem, &child);
      }
    }
    self.copy_along_shape(body, src, span, ty, shape, value)
  }

  /// `((a) => { for (let i = 0; i < a.length; i++) a[i] = copy(a[i]);
  /// return a; })(value)` for an already-owned array container.
  pub fn copy_array_in_place(
    &self,
    span: Span,
    value: Expression<'a>,
    elem_ty: &Type,
    elem_child: &WrittenShape,
  ) -> Expression<'a> {
    let a = self.copy_temp_name();
    let i = format!("{}_i", self.copy_temp_name());
    let index = Expression::new_computed_member_expression(
      span,
      self.ident_expr(span, &a),
      self.ident_expr(span, &i),
      false,
      &self.builder,
    );
    let copied = self.copy_along_shape(
      None,
      None,
      span,
      Some(elem_ty),
      elem_child,
      index.clone_in(self.builder.allocator()),
    );
    let assign = Expression::new_assignment_expression(
      span,
      AssignmentOperator::Assign,
      self.assignment_target(span, index),
      copied,
      &self.builder,
    );
    let init =
      oxc_ast::ast::ForStatementInit::VariableDeclaration(self.variable_declaration_boxed(
        span,
        VariableDeclarationKind::Let,
        &i,
        Some(self.lower_number(span, "0")),
      ));
    let test = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &i),
      BinaryOperator::LessThan,
      self.member_expr(span, self.ident_expr(span, &a), "length"),
      &self.builder,
    );
    let update_target = oxc_ast::ast::SimpleAssignmentTarget::AssignmentTargetIdentifier(
      oxc_ast::ast::IdentifierReference::boxed(span, self.ident(&i), &self.builder),
    );
    let update = Expression::new_update_expression(
      span,
      oxc_ast::ast::UpdateOperator::Increment,
      false,
      update_target,
      &self.builder,
    );
    let loop_stmt = Statement::new_for_statement(
      span,
      Some(init),
      Some(test),
      Some(update),
      self.block_statement(span, vec![self.expr_statement(span, assign)]),
      &self.builder,
    );
    let body = self.function_body_boxed(span, vec![
      loop_stmt,
      Statement::new_return_statement(span, Some(self.ident_expr(span, &a)), &self.builder),
    ]);
    let formal = self.formal_params(&[a], &[], span);
    let arrow = Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::FunctionBody(body),
      &self.builder,
    );
    self.call_expr(span, arrow, vec![value])
  }

  /// A piped value's leaving copy, pruned when the receiving call's
  /// retention summary says its first parameter is not kept.
  pub fn pipe_transfer(
    &self,
    body: &Body,
    span: Span,
    call_id: ExprId,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    if self
      .copies
      .retentions
      .get(&call_id.0)
      .is_some_and(|summary| !summary.is_kept(0))
    {
      return value;
    }
    self.transfer_copy(body, span, id, value)
  }

  /// The entering copy for a value read at `id` stored at `dest_path`
  /// of the `mut` root `dest_root`: copied along the part of that
  /// root's written shape below the destination, unless the value is
  /// already new along it.
  pub fn entry_copy(
    &self,
    body: &Body,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
    dest_root: &str,
    dest_path: &[Step],
  ) -> Expression<'a> {
    let shape = self.shape_below_name(dest_root, dest_path);
    if shape.is_empty() {
      return value;
    }
    if !self.later_write(id, dest_root, dest_path) {
      return value;
    }
    let ty = self.expr_types.get(&id.0);
    self.entry_copy_value(Some(body), Some(id), span, ty, &shape, value)
  }

  /// Whether transferring the value at `id` (leaving, and entering
  /// `entry_root` when given) needs any copy at all.
  pub fn copy_needed(&self, body: &Body, id: ExprId, entry_root: Option<&str>) -> bool {
    let leaving = !self.leaving_shape(body, id, 0).is_empty() && self.any_later_write(body, id);
    let entering = entry_root.is_some_and(|root| {
      !self.shape_below_name(root, &[]).is_empty() && self.later_write(id, root, &[])
    });
    leaving || entering
  }

  /// `js = copy(js)` for a `mut` parameter (null-guarded, as a
  /// JavaScript `null` argument must pass through untouched).
  pub fn entry_copy_statement(
    &self,
    span: Span,
    js: &str,
    ty: Option<&Type>,
    shape: &WrittenShape,
  ) -> Statement<'a> {
    if shape.is_empty() {
      return self.expr_statement(span, self.ident_expr(span, js));
    }
    let cloned = self.copy_along_shape(None, None, span, ty, shape, self.ident_expr(span, js));
    let value = self.none_guarded(
      span,
      self.ident_expr(span, js),
      cloned,
      self.ident_expr(span, js),
    );
    self.assign_to(span, js, value)
  }

  /// The pattern subject `id` reads: its access path when it is
  /// one, else its leaving shape (a call result such as `ys.at(0)`).
  pub fn pattern_subject_of(&self, body: &Body, id: ExprId) -> crate::copies::PatternSubject {
    match self.access_path_for(body, id) {
      Some((root, steps)) => crate::copies::PatternSubject::Root(root, steps),
      None => crate::copies::PatternSubject::Shape(self.leaving_shape(body, id, 0)),
    }
  }

  /// [`Self::pattern_subject_of`] for one element of `id` (a `for`
  /// loop variable).
  pub fn pattern_subject_of_elem(&self, body: &Body, id: ExprId) -> crate::copies::PatternSubject {
    match self.access_path_for(body, id) {
      Some((root, mut steps)) => {
        steps.push(Step::Elem);
        crate::copies::PatternSubject::Root(root, steps)
      },
      None =>
        crate::copies::PatternSubject::Shape(self.leaving_shape(body, id, 0).below(&[Step::Elem])),
    }
  }

  /// The copy that sits at the top of a `for` body: a `mut` loop
  /// variable enters along its own written shape; an immutable one
  /// leaves the iterable along the shape below its elements, so a
  /// write through the iterable in the body cannot show in it.
  pub fn loop_entry_copy(
    &self,
    span: Span,
    name: &str,
    mutable: bool,
    js: &str,
    ty: Option<&Type>,
    leaving: Option<WrittenShape>,
  ) -> Option<Statement<'a>> {
    let mut shape = if mutable {
      self.shape_of_name(name)
    } else {
      WrittenShape::default()
    };
    if let Some(leaving) = leaving {
      shape.union(&leaving);
    }
    if shape.is_empty() {
      return None;
    }
    Some(self.entry_copy_statement(span, js, ty, &shape))
  }

  /// `fill` / `copyWithin`: each slot gets its own copy of the
  /// element along the receiver's written shape, so a write to one
  /// slot does not show in another.
  pub fn separate_slots(
    &self,
    body: &Body,
    callee: ExprId,
    span: Span,
    call: Expression<'a>,
  ) -> Expression<'a> {
    let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()).cloned() else {
      return call;
    };
    if !matches!(name.as_str(), "fill" | "copyWithin") {
      return call;
    }
    let Some((root, path)) = self.access_path_for(body, object) else {
      return call;
    };
    let mut elem_path = path;
    elem_path.push(Step::Elem);
    let elem_shape = self.shape_below_name(&root, &elem_path);
    if elem_shape.is_empty() {
      return call;
    }
    let Some(elem_ty) = self
      .expr_types
      .get(&object.0)
      .and_then(|ty| match ty.data() {
        TypeData::Array(elem) => Some((**elem).clone()),
        _ => None,
      })
    else {
      return call;
    };
    // The call already mutated the receiver in place; each slot's
    // element is replaced by its own copy in place.
    self.copy_array_in_place(span, call, &elem_ty, &elem_shape)
  }

  /// The entering-copy context for a mutating built-in call
  /// (`push`/`unshift`/`splice` items, `Map.set`'s value,
  /// `Set.add`'s element): the receiver root's shape below the
  /// element slot, with the argument indices that enter it.
  /// `fill` is handled by [`Self::separate_slots`] instead.
  pub fn mutating_entry_context(
    &self,
    body: &Body,
    callee: ExprId,
    args: &[CallArg],
  ) -> Option<(WrittenShape, BTreeSet<usize>)> {
    let Expr::Member { object, name } = body.exprs.get(callee.index())? else {
      return None;
    };
    let indices: BTreeSet<usize> = match name.as_str() {
      "push" | "unshift" | "add" => std::iter::once(0).collect(),
      "splice" => (2 .. args.len()).collect(),
      "set" => std::iter::once(1).collect(),
      _ => return None,
    };
    if indices.is_empty() {
      return None;
    }
    let (root, mut elem_path) = self.access_path_for(body, *object)?;
    let receiver_ty = self.expr_types.get(&object.0)?;
    if receiver_ty.is_js_array() || receiver_ty.is_js_map() {
      return None;
    }
    elem_path.push(Step::Elem);
    let shape = self.shape_below_name(&root, &elem_path);
    (!shape.is_empty()).then_some((shape, indices))
  }
}
