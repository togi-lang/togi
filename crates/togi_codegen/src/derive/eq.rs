use std::collections::{BTreeMap, BTreeSet};

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  ArrayExpressionElement,
  ArrowFunctionBody,
  BinaryOperator,
  Expression,
  LogicalOperator,
};
use oxc_span::Span;
use togi_db::Db;

use crate::{
  derive::{
    collect_nominals,
    decl_derives_kind,
    eq_shape_of,
    ord_shape_of,
    substitute_type_params,
  },
  emitter::Emitter,
};

/// A rebuildable operand path for structural equality: a temporary
/// name with field/index steps applied (each use rebuilds fresh AST).
#[derive(Clone)]
pub enum EqOperand {
  Name(String),
  Field(Box<Self>, String),
  Index(Box<Self>, usize),
  IndexName(Box<Self>, String),
  /// `<base>.<method>(<arg>)` (a `Map.get(key)` lookup).
  Call(Box<Self>, String, Box<Self>),
}

/// One `#[derive(Eq)]` type's runtime shape for structural equality.
#[derive(Clone)]
pub enum EqShape {
  /// A struct: fields as `(runtime key, type)`; an empty key is a
  /// one-field newtype whose value is the operand itself.
  /// `generic_params` are the declaration's type parameter names, in
  /// order, for substituting a use's type arguments into the fields.
  Struct {
    generic_params: Vec<String>,
    fields: Vec<(String, togi_types::Type)>,
  },
  /// An enum: the tag key plus variants as `(name, fields)`.
  Enum {
    generic_params: Vec<String>,
    tag: String,
    variants: Vec<(String, Vec<(String, togi_types::Type)>)>,
  },
}

impl<'a> Emitter<'a> {
  /// Loads the `#[derive(Eq)]` shapes for the nominal types in the
  /// current body, transitively through their field types
  /// (ADR-0009).
  pub fn load_eq_shapes(&mut self, db: &dyn Db) {
    self.eq_shapes = self.load_shapes(db, false);
  }

  /// Loads the `#[derive(Ord)]` shapes of the nominal types in the
  /// current body, transitively, like [`Self::load_eq_shapes`].
  pub fn load_ord_shapes(&mut self, db: &dyn Db) {
    self.ord_shapes = self.load_shapes(db, true);
  }

  /// Nominals among the current body's types deriving `Inspect`
  /// (interpolation wraps their values in `Type$inspect`) or
  /// `Hash` (hash evidence forwards to `Type$hash`).
  pub fn load_inspect_nominals(&mut self, db: &dyn Db) {
    self.inspect_nominals.clear();
    self.hash_nominals.clear();
    let mut queue: Vec<togi_types::DeclKey> = Vec::new();
    for ty in self.expr_types.values() {
      collect_nominals(ty, &mut queue, 0);
    }
    for decl in queue {
      if decl.module == "core" {
        continue;
      }
      if decl_derives_kind(db, self.package, &decl, "inspect") {
        self
          .inspect_nominals
          .insert((decl.module.clone(), decl.name.clone()));
      }
      if decl_derives_kind(db, self.package, &decl, "hash") {
        self.hash_nominals.insert((decl.module, decl.name));
      }
    }
  }

  fn load_shapes(&self, db: &dyn Db, ord: bool) -> BTreeMap<(String, String), EqShape> {
    let mut shapes = BTreeMap::new();
    let mut queue: Vec<togi_types::DeclKey> = Vec::new();
    for ty in self.expr_types.values() {
      collect_nominals(ty, &mut queue, 0);
    }
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    while let Some(decl) = queue.pop() {
      if decl.module == "core" || !seen.insert((decl.module.clone(), decl.name.clone())) {
        continue;
      }
      let found = if ord {
        ord_shape_of(db, self.package, &decl)
      } else {
        eq_shape_of(db, self.package, &decl)
      };
      if let Some(shape) = found {
        let mut nested: Vec<togi_types::DeclKey> = Vec::new();
        match &shape {
          EqShape::Struct { fields, .. } =>
            for (_, ty) in fields {
              collect_nominals(ty, &mut nested, 0);
            },
          EqShape::Enum { variants, .. } =>
            for (_, fields) in variants {
              for (_, ty) in fields {
                collect_nominals(ty, &mut nested, 0);
              }
            },
        }
        queue.extend(nested);
        shapes.insert((decl.module, decl.name), shape);
      }
    }
    shapes
  }

  /// The `#[derive(Eq)]` shape of `ty`'s nominal declaration, if any,
  /// with the use's type arguments substituted for the declaration's
  /// generic parameters (so `Box<Array<Int>>` compares its field
  /// structurally, not by reference).
  pub fn eq_shape_for(&self, ty: &togi_types::Type) -> Option<EqShape> {
    substituted_shape(&self.eq_shapes, ty)
  }

  /// The `#[derive(Ord)]` shape of `ty`'s nominal declaration, if
  /// any, with type arguments substituted like [`Self::eq_shape_for`].
  pub fn ord_shape_for(&self, ty: &togi_types::Type) -> Option<EqShape> {
    substituted_shape(&self.ord_shapes, ty)
  }

  /// Whether `ty` compares structurally under `==`: a core
  /// composite (`Option`/`Result`/`Array`/tuple/record) or a
  /// nominal deriving `Eq`. Everything else keeps `SameValueZero`.
  pub fn needs_structural_eq(&self, ty: &togi_types::Type) -> bool {
    use togi_types::TypeData;
    match ty.data() {
      TypeData::Array(_)
      | TypeData::Tuple(_)
      | TypeData::Record { .. }
      | TypeData::Set(_)
      | TypeData::Map(..) => true,
      TypeData::Nominal { decl, .. } if decl.module == "core" => {
        matches!(decl.name.as_str(), "Option" | "Result")
      },
      TypeData::Nominal { .. } => self.eq_shape_for(ty).is_some(),
      _ => false,
    }
  }

  /// Rebuilds an [`EqOperand`] path as a fresh JS expression.
  pub fn eq_operand_expr(&self, span: Span, operand: &EqOperand) -> Expression<'a> {
    match operand {
      EqOperand::Name(name) => self.ident_expr(span, name),
      EqOperand::Field(base, key) => self.field_expr(span, self.eq_operand_expr(span, base), key),
      EqOperand::Index(base, index) => Expression::new_computed_member_expression(
        span,
        self.eq_operand_expr(span, base),
        self.lower_number(span, &index.to_string()),
        false,
        &self.builder,
      ),
      EqOperand::IndexName(base, index) => Expression::new_computed_member_expression(
        span,
        self.eq_operand_expr(span, base),
        self.ident_expr(span, index),
        false,
        &self.builder,
      ),
      EqOperand::Call(base, method, arg) => self.call_expr(
        span,
        self.member_expr(span, self.eq_operand_expr(span, base), method),
        vec![self.eq_operand_expr(span, arg)],
      ),
    }
  }

  /// `a === b` for rebuilt operands.
  pub fn strict_eq_expr(&self, span: Span, l: &EqOperand, r: &EqOperand) -> Expression<'a> {
    Expression::new_binary_expression(
      span,
      self.eq_operand_expr(span, l),
      BinaryOperator::StrictEquality,
      self.eq_operand_expr(span, r),
      &self.builder,
    )
  }

  /// `SameValueZero` equality (`a === b || (a !== a && b !== b)`),
  /// inline (ADR-0025).
  pub fn same_value_zero_expr(&self, span: Span, l: &EqOperand, r: &EqOperand) -> Expression<'a> {
    let eq = self.strict_eq_expr(span, l, r);
    let l_nan = Expression::new_binary_expression(
      span,
      self.eq_operand_expr(span, l),
      BinaryOperator::StrictInequality,
      self.eq_operand_expr(span, l),
      &self.builder,
    );
    let r_nan = Expression::new_binary_expression(
      span,
      self.eq_operand_expr(span, r),
      BinaryOperator::StrictInequality,
      self.eq_operand_expr(span, r),
      &self.builder,
    );
    let both_nan =
      Expression::new_logical_expression(span, l_nan, LogicalOperator::And, r_nan, &self.builder);
    Expression::new_logical_expression(span, eq, LogicalOperator::Or, both_nan, &self.builder)
  }

  /// Whether values of `ty` compare soundly with `===`/`Set.has`
  /// (SameValueZero): the scalar shapes. Anything heap-shaped (and
  /// anything opaque) takes the element-wise structural search.
  pub fn eq_primitive_ty(ty: &togi_types::Type) -> bool {
    use togi_types::TypeData;
    matches!(
      ty.data(),
      TypeData::Int
        | TypeData::Number
        | TypeData::Str
        | TypeData::Bool
        | TypeData::BigInt
        | TypeData::Unit
        | TypeData::Literal(_)
    )
  }

  /// `[...<operand>]`: the iterable operand (a `Set`/`Map`) as an
  /// array, for `every`/`some` searches.
  pub fn spread_operand_expr(&self, span: Span, operand: &EqOperand) -> Expression<'a> {
    let mut elements = ArenaVec::new_in(&self.builder);
    elements.push(ArrayExpressionElement::new_spread_element(
      span,
      self.eq_operand_expr(span, operand),
      &self.builder,
    ));
    Expression::new_array_expression(span, elements, &self.builder)
  }

  /// `(param) => body`: a one-parameter arrow for an equality search.
  pub fn one_param_arrow(&self, span: Span, param: &str, body: Expression<'a>) -> Expression<'a> {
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
}

/// `shape` with the use's type arguments substituted for the
/// declaration's generic parameters (see [`Emitter::eq_shape_for`]).
fn substituted_shape(
  shapes: &BTreeMap<(String, String), EqShape>,
  ty: &togi_types::Type,
) -> Option<EqShape> {
  let togi_types::TypeData::Nominal { decl, args, .. } = ty.data() else {
    return None;
  };
  let shape = shapes
    .get(&(decl.module.clone(), decl.name.clone()))?
    .clone();
  let generic_params = match &shape {
    EqShape::Struct { generic_params, .. } | EqShape::Enum { generic_params, .. } =>
      generic_params.clone(),
  };
  if generic_params.is_empty() || args.is_empty() {
    return Some(shape);
  }
  let subst_params = generic_params.clone();
  let substitute =
    |field_ty: &togi_types::Type| substitute_type_params(field_ty, &subst_params, args, 0);
  Some(match shape {
    EqShape::Struct { fields, .. } => EqShape::Struct {
      generic_params,
      fields: fields
        .iter()
        .map(|(key, field_ty)| (key.clone(), substitute(field_ty)))
        .collect(),
    },
    EqShape::Enum { tag, variants, .. } => EqShape::Enum {
      generic_params,
      tag,
      variants: variants
        .iter()
        .map(|(variant, fields)| {
          (
            variant.clone(),
            fields
              .iter()
              .map(|(key, field_ty)| (key.clone(), substitute(field_ty)))
              .collect(),
          )
        })
        .collect(),
    },
  })
}
