//! What a TypeScript value brings into a togi type that TypeScript
//! itself does not reject.
//!
//! `any` is assignable to every TypeScript type, but it is `Unknown`
//! in togi (ADR-0004). TypeScript has one `number`, but not every
//! `number` is an `Int` (ADR-0017). Both are found by walking the
//! TypeScript type beside the togi type it flows into.
//!
//! Integrality is judged in two passes. The first pass (the
//! ordinary shadow) reports a plain `number` (not an integer
//! literal type) where togi has an `Int`. Only boundaries that
//! fail that way are rechecked in a second, branded shadow where
//! togi's `Int` is a branded alias and every untainted `Int`
//! sub-expression is cast to it: there the checker itself tracks
//! which numbers are integers through generics, callbacks and
//! collections, so a boundary passes when each part that must be
//! `Int` carries the brand. The one thing the brand cannot show
//! (built-ins declared `number` that always, or conditionally,
//! return integers) stays a small table, checked on the syntax
//! beside the branded type.

use togi_types::{Type, TypeData};
use tsrs_ast::{Node, SourceFile};
use tsrs_checker::{Checker, LiteralValue, SignatureKind, Type as TsType, TypeFlags};
use tsrs_compiler::Program;
use tsrs_core::P;

use super::project::type_symbol_name;

/// The branded alias's property: its presence on a `number` type
/// is what marks a togi `Int` in the branded shadow.
const BRAND_PROPERTY: &str = "__togi_int_brand";
/// The branded alias's name.
const BRAND_ALIAS: &str = "__TogiInt";

/// Property reads compared per inflow, against deep or recursive types.
const FUEL: usize = 4096;
const MAX_DEPTH: usize = 32;

/// A TypeScript value that flows into the togi type `into`.
#[derive(Clone)]
pub struct Inflow {
  pub at: InflowAt,
  pub into: Type,
}

/// Where the value is in the shadow file.
#[derive(Clone)]
pub enum InflowAt {
  /// The initializer of the variable with this name.
  Probe(String),
  /// The expression that has exactly one of these byte ranges. It
  /// has the type control flow gives it there.
  Expression(Vec<(usize, usize)>),
}

/// A mismatch TypeScript does not report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InflowFault {
  /// The value is `any`, or contains one where togi has a known type.
  Any,
  /// The value is a `number` where togi has an `Int`.
  NotInt,
}

/// One property of a togi declaration's values.
pub struct Member {
  /// The `(discriminant key, variant name)` that the property needs.
  pub variant: Option<(String, String)>,
  pub key: String,
  pub ty: Type,
}

/// The properties of a `struct`'s or `enum`'s values, for the types
/// whose declaration can be read. Empty otherwise.
pub type Members<'a> = dyn Fn(&Type) -> Vec<Member> + 'a;

pub(super) struct Walk<'a> {
  pub checker: &'a mut Checker,
  pub program: &'static Program,
  pub members: &'a Members<'a>,
  /// Branded second pass: `Int` leaves must carry the brand
  /// (or be table integers) instead of being integer literals.
  pub branded: bool,
  pub fuel: usize,
}

impl<'a> Walk<'a> {
  pub(super) fn new(
    checker: &'a mut Checker,
    program: &'static Program,
    members: &'a Members<'a>,
    branded: bool,
  ) -> Self {
    Self {
      checker,
      program,
      members,
      branded,
      fuel: FUEL,
    }
  }

  /// The fault of the value `node` is or, for a variable name, is
  /// initialized with, and the part of `into` it has it in.
  pub(super) fn node_fault(&mut self, node: P<Node>, into: &Type) -> Option<(InflowFault, Type)> {
    let ty = self.checker.get_type_at_location(node);
    if self.branded {
      self.fuel = FUEL;
      // A probe variable's type is its initializer's, but the
      // spelling-level table checks need the initializer itself.
      let value = initializer(node).unwrap_or(node);
      return (!self.branded_holds(value, ty, into, 0))
        .then(|| (InflowFault::NotInt, into.clone()));
    }
    self.fault(ty, into, 0)
  }

  fn fault(&mut self, ty: P<TsType>, into: &Type, depth: usize) -> Option<(InflowFault, Type)> {
    if depth > MAX_DEPTH || self.fuel == 0 {
      return None;
    }
    self.fuel -= 1;
    if matches!(
      into.data(),
      TypeData::Unknown | TypeData::Extern | TypeData::Var(_) | TypeData::Param { .. }
    ) {
      return None;
    }
    let flags = ty.flags();
    if flags.intersects(TypeFlags::Any) {
      // `any` is assignable everywhere, but it only crosses where
      // togi has no concrete part to hold it (`Unknown`, an
      // `Extern`, or a type built only of those): look at the
      // parts of the target before reporting.
      return self.any_part(into, 0).map(|part| (InflowFault::Any, part));
    }
    if flags.intersects(TypeFlags::Union) {
      return ty
        .types()
        .to_vec()
        .into_iter()
        .find_map(|member| self.fault(member, into, depth + 1));
    }
    if flags.intersects(TypeFlags::Undefined | TypeFlags::Null | TypeFlags::Void) {
      return None;
    }
    match into.data() {
      TypeData::Int => (flags.intersects(TypeFlags::NumberLike) && !is_integer_literal(ty))
        .then(|| (InflowFault::NotInt, into.clone())),
      TypeData::Array(elem) => self.argument_fault(ty, &["Array", "ReadonlyArray"], &[elem], depth),
      TypeData::Set(elem) => self.argument_fault(ty, &["Set", "ReadonlySet"], &[elem], depth),
      TypeData::Promise(elem) =>
        self.argument_fault(ty, &["Promise", "PromiseLike"], &[elem], depth),
      TypeData::Map(key, value) =>
        self.argument_fault(ty, &["Map", "ReadonlyMap"], &[key, value], depth),
      TypeData::Tuple(elems) => {
        if !flags.intersects(TypeFlags::Object) || type_symbol_name(ty).is_some() {
          return None;
        }
        let arguments = self.checker.get_type_arguments(ty);
        arguments
          .iter()
          .zip(elems)
          .find_map(|(&argument, elem)| self.fault(argument, elem, depth + 1))
      },
      TypeData::Record { fields, .. } => fields
        .iter()
        .find_map(|(key, field)| self.property_fault(ty, key, field, depth)),
      TypeData::Function { ret, .. } => {
        let signature = *self
          .checker
          .get_signatures_of_type(ty, SignatureKind::Call)
          .first()?;
        let actual = self.checker.get_return_type_of_signature(signature);
        self.fault(actual, ret, depth + 1)
      },
      TypeData::Nominal { decl, args, .. } if decl.module == "core" =>
        match (decl.name.as_str(), args.as_slice()) {
          ("Option", [inner]) => self.fault(ty, inner, depth + 1),
          ("Ref", [inner]) => self.property_fault(ty, "value", inner, depth),
          ("Result", [ok, error]) => self
            .property_fault(ty, "value", ok, depth)
            .or_else(|| self.property_fault(ty, "error", error, depth)),
          ("JsArray", [elem]) =>
            self.argument_fault(ty, &["Array", "ReadonlyArray"], &[elem], depth),
          ("JsMap", [key, value]) =>
            self.argument_fault(ty, &["Map", "ReadonlyMap"], &[key, value], depth),
          _ => None,
        },
      TypeData::Nominal { .. } => (self.members)(into).iter().find_map(|member| {
        if let Some((tag, variant)) = &member.variant
          && !self.has_variant(ty, tag, variant)
        {
          return None;
        }
        self.property_fault(ty, &member.key, &member.ty, depth)
      }),
      // TypeScript has already checked that the value is a member of
      // the union. Which one it is, is not known here.
      _ => None,
    }
  }

  /// Compares the type arguments of a library type.
  fn argument_fault(
    &mut self,
    ty: P<TsType>,
    names: &[&str],
    into: &[&Type],
    depth: usize,
  ) -> Option<(InflowFault, Type)> {
    if !type_symbol_name(ty).is_some_and(|name| names.contains(&name.as_str())) {
      return None;
    }
    let arguments = self.checker.get_type_arguments(ty);
    arguments
      .iter()
      .zip(into)
      .find_map(|(&argument, into)| self.fault(argument, into, depth + 1))
  }

  fn property_fault(
    &mut self,
    ty: P<TsType>,
    key: &str,
    into: &Type,
    depth: usize,
  ) -> Option<(InflowFault, Type)> {
    let property = self.checker.get_property_of_type(ty, key)?;
    let property_ty = self.checker.get_type_of_symbol(property);
    self.fault(property_ty, into, depth + 1)
  }

  /// The first concrete part of `into` an `any` would land in, if
  /// it has one: `None` when every part is `Unknown`-like.
  fn any_part(&self, into: &Type, depth: usize) -> Option<Type> {
    if depth > MAX_DEPTH {
      return Some(into.clone());
    }
    match into.data() {
      TypeData::Unknown | TypeData::Extern | TypeData::Var(_) | TypeData::Param { .. } => None,
      TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
        self.any_part(elem, depth + 1),
      TypeData::Map(key, value) => self
        .any_part(key, depth + 1)
        .or_else(|| self.any_part(value, depth + 1)),
      TypeData::Tuple(elems) | TypeData::Union(elems) =>
        elems.iter().find_map(|elem| self.any_part(elem, depth + 1)),
      TypeData::Record { fields, .. } => fields
        .iter()
        .find_map(|(_, field)| self.any_part(field, depth + 1)),
      TypeData::Function { params, ret, .. } => self.any_part(ret, depth + 1).or_else(|| {
        params
          .iter()
          .find_map(|param| self.any_part(param, depth + 1))
      }),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" =>
        match (decl.name.as_str(), args.as_slice()) {
          ("Option" | "Ref" | "JsArray", [inner]) => self.any_part(inner, depth + 1),
          ("Result", [ok, error]) => self
            .any_part(ok, depth + 1)
            .or_else(|| self.any_part(error, depth + 1)),
          ("JsMap", [key, value]) => self
            .any_part(key, depth + 1)
            .or_else(|| self.any_part(value, depth + 1)),
          _ => Some(into.clone()),
        },
      TypeData::Nominal { .. } => {
        let members = (self.members)(into);
        if members.is_empty() {
          return Some(into.clone());
        }
        members
          .iter()
          .find_map(|member| self.any_part(&member.ty, depth + 1))
      },
      _ => Some(into.clone()),
    }
  }

  /// The type of property `key` of `ty`, when it has one.
  fn property_ty(&mut self, ty: P<TsType>, key: &str) -> Option<P<TsType>> {
    let property = self.checker.get_property_of_type(ty, key)?;
    Some(self.checker.get_type_of_symbol(property))
  }

  /// The type arguments of `ty` when it is a type reference;
  /// `get_type_arguments` panics on other shapes (a bare
  /// `number`, an anonymous object type), which have none here.
  fn safe_type_arguments(&mut self, ty: P<TsType>) -> Vec<P<TsType>> {
    if ty.try_as_type_reference().is_some() {
      self.checker.get_type_arguments(ty).to_vec()
    } else {
      Vec::new()
    }
  }

  /// Whether `ty`'s discriminant is the literal `variant`.
  fn has_variant(&mut self, ty: P<TsType>, tag: &str, variant: &str) -> bool {
    let Some(property) = self.checker.get_property_of_type(ty, tag) else {
      return false;
    };
    let property_ty = self.checker.get_type_of_symbol(property);
    property_ty.flags().intersects(TypeFlags::StringLiteral)
      && matches!(property_ty.as_literal_type().value(), Some(LiteralValue::String(text)) if text == variant)
  }

  // ----- the branded second pass -----

  /// Whether the value `node` (TypeScript type `ty`) satisfies
  /// every `Int` inside `into` in the branded shadow: by its
  /// branded type where the checker inferred one, else by the
  /// spelling of the value itself (table integers, literals
  /// inside composite literals).
  fn branded_holds(&mut self, node: P<Node>, ty: P<TsType>, into: &Type, depth: usize) -> bool {
    if depth > MAX_DEPTH || self.fuel == 0 {
      return false;
    }
    self.fuel -= 1;
    self.type_holds(ty, into, depth) || self.syntax_holds(node, into, depth)
  }

  /// The type-level branded walk: every `Int` leaf of `into` must
  /// land on a branded (or integer-literal) TypeScript type.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per togi type shape, mirroring `fault`"
  )]
  fn type_holds(&mut self, ty: P<TsType>, into: &Type, depth: usize) -> bool {
    if depth > MAX_DEPTH || self.fuel == 0 {
      return false;
    }
    self.fuel -= 1;
    if matches!(
      into.data(),
      TypeData::Unknown | TypeData::Extern | TypeData::Var(_) | TypeData::Param { .. }
    ) {
      return true;
    }
    let flags = ty.flags();
    if flags.intersects(TypeFlags::Any) {
      return false;
    }
    if flags.intersects(TypeFlags::Union) {
      return ty
        .types()
        .iter()
        .all(|&member| self.type_holds(member, into, depth + 1));
    }
    if flags.intersects(TypeFlags::Undefined | TypeFlags::Null | TypeFlags::Void) {
      return true;
    }
    if flags.intersects(TypeFlags::Intersection) {
      // A branded `Int` is itself an intersection; for other
      // targets any constituent that holds is enough (the brand
      // object alone holds trivially).
      if matches!(into.data(), TypeData::Int) {
        return self.carries_brand(ty);
      }
      return ty
        .types()
        .iter()
        .any(|&member| self.type_holds(member, into, depth + 1));
    }
    match into.data() {
      TypeData::Int => self.carries_brand(ty) || is_integer_literal(ty),
      TypeData::Array(elem) => self.arguments_hold(ty, &["Array", "ReadonlyArray"], &[elem], depth),
      TypeData::Set(elem) => self.arguments_hold(ty, &["Set", "ReadonlySet"], &[elem], depth),
      TypeData::Promise(elem) =>
        self.arguments_hold(ty, &["Promise", "PromiseLike"], &[elem], depth),
      TypeData::Map(key, value) =>
        self.arguments_hold(ty, &["Map", "ReadonlyMap"], &[key, value], depth),
      TypeData::Tuple(elems) => {
        let arguments = self.safe_type_arguments(ty);
        let arguments = if arguments.is_empty()
          && flags.intersects(TypeFlags::Object)
          && type_symbol_name(ty).is_none()
        {
          self.checker.get_type_arguments(ty).to_vec()
        } else {
          arguments
        };
        arguments.len() >= elems.len()
          && arguments
            .iter()
            .zip(elems.iter())
            .all(|(&argument, elem)| self.type_holds(argument, elem, depth + 1))
      },
      TypeData::Record { fields, .. } => fields.iter().all(|(key, field)| {
        self
          .property_ty(ty, key)
          .is_some_and(|property_ty| self.type_holds(property_ty, field, depth + 1))
      }),
      TypeData::Function { ret, .. } => self
        .checker
        .get_signatures_of_type(ty, SignatureKind::Call)
        .first()
        .is_some_and(|&signature| {
          let actual = self.checker.get_return_type_of_signature(signature);
          self.type_holds(actual, ret, depth + 1)
        }),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" =>
        match (decl.name.as_str(), args.as_slice()) {
          ("Option", [inner]) => self.type_holds(ty, inner, depth + 1),
          ("Ref", [inner]) => self
            .property_ty(ty, "value")
            .is_some_and(|property_ty| self.type_holds(property_ty, inner, depth + 1)),
          ("Result", [ok, error]) => {
            // Each arm of the shadow union carries only its own
            // property; a missing property on an arm is fine, a
            // present one must hold.
            let constituents: Vec<P<TsType>> = if ty.flags().intersects(TypeFlags::Union) {
              ty.types().to_vec()
            } else {
              vec![ty]
            };
            constituents.iter().all(|&member| {
              let value_ok = self
                .property_ty(member, "value")
                .is_none_or(|property_ty| self.type_holds(property_ty, ok, depth + 1));
              let error_ok = self
                .property_ty(member, "error")
                .is_none_or(|property_ty| self.type_holds(property_ty, error, depth + 1));
              value_ok && error_ok
            })
          },
          ("JsArray", [elem]) =>
            self.arguments_hold(ty, &["Array", "ReadonlyArray"], &[elem], depth),
          ("JsMap", [key, value]) =>
            self.arguments_hold(ty, &["Map", "ReadonlyMap"], &[key, value], depth),
          _ => true,
        },
      TypeData::Nominal { .. } => {
        let members = (self.members)(into);
        members.iter().all(|member| {
          if let Some((tag, variant)) = &member.variant
            && !self.has_variant(ty, tag, variant)
          {
            return true;
          }
          self
            .property_ty(ty, &member.key)
            .is_some_and(|property_ty| self.type_holds(property_ty, &member.ty, depth + 1))
        })
      },
      // No `Int` inside: TypeScript already checked the shape.
      _ => true,
    }
  }

  /// Whether `ty`'s named type arguments all hold against `into`.
  fn arguments_hold(
    &mut self,
    ty: P<TsType>,
    names: &[&str],
    into: &[&Type],
    depth: usize,
  ) -> bool {
    if !type_symbol_name(ty).is_some_and(|name| names.contains(&name.as_str())) {
      return false;
    }
    let arguments = self.safe_type_arguments(ty);
    arguments.len() >= into.len()
      && arguments
        .iter()
        .zip(into.iter())
        .all(|(&argument, into)| self.type_holds(argument, into, depth + 1))
  }

  /// Whether `ty` is (or is aliased as) the branded `Int`:
  /// `number & { readonly __togi_int_brand: true }`.
  fn carries_brand(&mut self, ty: P<TsType>) -> bool {
    // The alias itself (unexpanded) and its expansion both
    // carry the brand; a plain `number` has neither the alias
    // nor the brand property (the name is ours alone).
    let aliased = ty.alias().and_then(|alias| alias.symbol());
    if aliased.is_some_and(|symbol| symbol.name() == BRAND_ALIAS) {
      return true;
    }
    if ty.flags().intersects(TypeFlags::Intersection) {
      return ty.types().iter().any(|&member| self.carries_brand(member));
    }
    self
      .checker
      .get_property_of_type(ty, BRAND_PROPERTY)
      .is_some()
  }

  /// The spelling-level branded walk, for parts the inferred
  /// type does not carry the brand on (a table integer inside a
  /// larger expression, an element of a composite literal).
  fn syntax_holds(&mut self, node: P<Node>, into: &Type, depth: usize) -> bool {
    if depth > MAX_DEPTH || self.fuel == 0 {
      return false;
    }
    self.fuel -= 1;
    let node = unwrap_node(node);
    match into.data() {
      TypeData::Int => self.is_integerish(node, depth + 1),
      TypeData::Array(elem) => self.iterable_holds(node, elem, depth + 1),
      TypeData::Set(elem) => {
        // `new Set(iterable)`.
        let args = call_arguments(node);
        args
          .first()
          .is_some_and(|&arg| self.syntax_holds(arg, &Type::array((**elem).clone()), depth + 1))
      },
      TypeData::Promise(elem) => {
        // `Promise.resolve(value)` (an `.await` was unwrapped).
        let args = call_arguments(node);
        args
          .first()
          .is_some_and(|&arg| self.syntax_holds(arg, elem, depth + 1))
      },
      TypeData::Map(key, value) => {
        let args = call_arguments(node);
        args.first().is_some_and(|&arg| {
          self.syntax_holds(
            arg,
            &Type::array(Type::tuple(vec![(**key).clone(), (**value).clone()])),
            depth + 1,
          )
        })
      },
      TypeData::Tuple(elems) =>
        if node.kind() == tsrs_ast::Kind::ArrayLiteralExpression {
          let elements = node
            .as_array_literal_expression()
            .elements()
            .nodes()
            .to_vec();
          elements.len() == elems.len()
            && elements.iter().zip(elems.iter()).all(|(&element, elem)| {
              if element.kind() == tsrs_ast::Kind::SpreadElement {
                self.iterable_holds(element.as_spread_element().expression(), elem, depth + 1)
              } else {
                self.syntax_holds(element, elem, depth + 1)
              }
            })
        } else {
          false
        },
      TypeData::Record { .. } | TypeData::Nominal { .. } =>
        self.object_holds(node, into, depth + 1),
      _ => true,
    }
  }

  /// Whether `node` spells an iterable of `elem`: an array
  /// literal (spread elements recursed), a spread operand, or
  /// a value whose iterated type is branded.
  fn iterable_holds(&mut self, node: P<Node>, elem: &Type, depth: usize) -> bool {
    if depth > MAX_DEPTH || self.fuel == 0 {
      return false;
    }
    let node = unwrap_node(node);
    match node.kind() {
      tsrs_ast::Kind::ArrayLiteralExpression => node
        .as_array_literal_expression()
        .elements()
        .nodes()
        .iter()
        .all(|&element| {
          if element.kind() == tsrs_ast::Kind::SpreadElement {
            self.iterable_holds(element.as_spread_element().expression(), elem, depth + 1)
          } else {
            self.syntax_holds(element, elem, depth + 1)
          }
        }),
      tsrs_ast::Kind::SpreadElement =>
        self.iterable_holds(node.as_spread_element().expression(), elem, depth + 1),
      _ => {
        let ty = self.checker.get_type_at_location(node);
        let arguments = self.safe_type_arguments(ty);
        arguments
          .first()
          .is_some_and(|&argument| self.type_holds(argument, elem, depth + 1))
      },
    }
  }

  /// Whether the object literal `node` satisfies `into`'s fields
  /// (a record, a nominal struct/enum, a `Ref` cell, a `Result`).
  fn object_holds(&mut self, node: P<Node>, into: &Type, depth: usize) -> bool {
    if node.kind() != tsrs_ast::Kind::ObjectLiteralExpression {
      if let TypeData::Nominal { decl, args, .. } = into.data()
        && decl.module == "core"
        && decl.name == "Option"
        && let Some(inner) = args.first()
      {
        return self.syntax_holds(node, inner, depth + 1);
      }
      return false;
    }
    let expected: Vec<(String, Type)> = match into.data() {
      TypeData::Record { fields, .. } => fields
        .iter()
        .map(|(key, ty)| (key.clone(), ty.clone()))
        .collect(),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Ref" => args
        .first()
        .map_or_default(|inner| vec![("value".to_owned(), inner.clone())]),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Result" => {
        let mut fields = Vec::new();
        if let Some(ok) = args.first() {
          fields.push(("value".to_owned(), ok.clone()));
        }
        if let Some(error) = args.get(1) {
          fields.push(("error".to_owned(), error.clone()));
        }
        fields
      },
      TypeData::Nominal { .. } => (self.members)(into)
        .into_iter()
        .map(|member| (member.key, member.ty))
        .collect(),
      _ => Vec::new(),
    };
    let properties = node
      .as_object_literal_expression()
      .properties()
      .nodes()
      .to_vec();
    // A spread base can supply the fields the literal does not
    // spell; check those against the base expression.
    let mut spread: Option<P<Node>> = None;
    for property in &properties {
      if property.kind() == tsrs_ast::Kind::SpreadAssignment {
        spread = Some(property.as_spread_assignment().expression());
      }
    }
    expected.iter().all(|(key, field_ty)| {
      for property in &properties {
        match property.kind() {
          tsrs_ast::Kind::PropertyAssignment => {
            let assignment = property.as_property_assignment();
            if tsrs_ast::get_text_of_property_name(assignment.name()) == *key {
              return self.syntax_holds(assignment.initializer(), field_ty, depth + 1);
            }
          },
          tsrs_ast::Kind::ShorthandPropertyAssignment => {
            let shorthand = property.as_shorthand_property_assignment();
            if tsrs_ast::get_text_of_property_name(shorthand.name()) == *key {
              return self.syntax_holds(shorthand.name(), field_ty, depth + 1);
            }
          },
          _ => {},
        }
      }
      spread.is_some_and(|base| self.syntax_holds(base, field_ty, depth + 1))
    })
  }

  /// Whether the `number` `node` spells is always an integer in
  /// the branded pass: its type carries the brand, it is an
  /// integer literal, arithmetic over such values, or one of
  /// the built-ins in the table below.
  fn is_integerish(&mut self, node: P<Node>, depth: usize) -> bool {
    if depth > MAX_DEPTH {
      return false;
    }
    let ty = self.checker.get_type_at_location(node);
    if self.carries_brand(ty) || is_integer_literal(ty) {
      return true;
    }
    let node = unwrap_node(node);
    match node.kind() {
      tsrs_ast::Kind::PrefixUnaryExpression =>
        self.is_integerish(node.as_prefix_unary_expression().operand(), depth + 1),
      tsrs_ast::Kind::ConditionalExpression => {
        let conditional = node.as_conditional_expression();
        self.is_integerish(conditional.when_true, depth + 1)
          && self.is_integerish(conditional.when_false, depth + 1)
      },
      tsrs_ast::Kind::BinaryExpression => {
        let binary = node.as_binary_expression();
        matches!(
          binary.operator_token.kind(),
          tsrs_ast::Kind::PlusToken
            | tsrs_ast::Kind::MinusToken
            | tsrs_ast::Kind::AsteriskToken
            | tsrs_ast::Kind::PercentToken
        ) && self.is_integerish(binary.left(), depth + 1)
          && self.is_integerish(binary.right(), depth + 1)
      },
      tsrs_ast::Kind::PropertyAccessExpression =>
        self.is_library_integer(node, &INTEGER_PROPERTIES),
      tsrs_ast::Kind::CallExpression => {
        let call = node.as_call_expression();
        let callee = call.expression;
        if callee.kind() != tsrs_ast::Kind::PropertyAccessExpression {
          return false;
        }
        if self.is_library_integer(callee, &INTEGER_METHODS) {
          return true;
        }
        if self.is_library_integer(callee, &INTEGER_PRESERVING_METHODS) {
          let args = call.arguments().nodes().to_vec();
          return !args.is_empty() && args.iter().all(|&arg| self.arg_integerish(arg, depth + 1));
        }
        false
      },
      tsrs_ast::Kind::SpreadElement => self.arg_integerish(node, depth + 1),
      _ => false,
    }
  }

  /// One argument of a preserving call (`Math.max(...xs)`): a
  /// spread argument holds when its operand iterates integers.
  fn arg_integerish(&mut self, arg: P<Node>, depth: usize) -> bool {
    if arg.kind() == tsrs_ast::Kind::SpreadElement {
      let operand = arg.as_spread_element().expression();
      let ty = self.checker.get_type_at_location(operand);
      let arguments = self.safe_type_arguments(ty);
      if arguments
        .first()
        .is_some_and(|&argument| self.carries_brand(argument) || is_integer_literal(argument))
      {
        return true;
      }
      return self.iterable_holds(operand, &Type::int(), depth + 1);
    }
    self.is_integerish(arg, depth + 1)
  }

  /// Whether `access` reads one of `names` from a library declaration.
  /// A property of the same name in a package may hold any number.
  fn is_library_integer(&mut self, access: P<Node>, names: &[&str]) -> bool {
    let name = access.as_property_access_expression().name;
    let Some(symbol) = self.checker.get_symbol_at_location_exported(name) else {
      return false;
    };
    // `performance.now()` has a fraction, `Date.now()` has none.
    let is_date = || {
      symbol
        .parent()
        .is_some_and(|parent| parent.name() == "DateConstructor")
    };
    names.contains(&symbol.name())
      && (symbol.name() != "now" || is_date())
      && !symbol.declarations().is_empty()
      && symbol.declarations().iter().all(|&declaration| {
        tsrs_ast::get_source_file_of_node(declaration)
          .is_some_and(|file| self.program.is_source_file_default_library(file.path()))
      })
  }
}

/// Standard library properties that are always integers.
const INTEGER_PROPERTIES: [&str; 7] = [
  "length",
  "size",
  "byteLength",
  "byteOffset",
  "lastIndex",
  "childElementCount",
  "status",
];

/// Standard library functions that always return integers. The `Date`
/// getters return `NaN` for an invalid date, like every `Date` read.
const INTEGER_METHODS: [&str; 42] = [
  "ceil",
  "charCodeAt",
  "clz32",
  "codePointAt",
  "findIndex",
  "findLastIndex",
  "floor",
  "getDate",
  "getDay",
  "getFullYear",
  "getHours",
  "getMilliseconds",
  "getMinutes",
  "getMonth",
  "getSeconds",
  "getTime",
  "getTimezoneOffset",
  "getUTCDate",
  "getUTCDay",
  "getUTCFullYear",
  "getUTCHours",
  "getUTCMilliseconds",
  "getUTCMinutes",
  "getUTCMonth",
  "getUTCSeconds",
  "imul",
  "indexOf",
  "lastIndexOf",
  "localeCompare",
  "now",
  "push",
  "round",
  "search",
  "setDate",
  "setFullYear",
  "setHours",
  "setMinutes",
  "setMonth",
  "setSeconds",
  "sign",
  "trunc",
  "unshift",
];

/// Standard library functions that return integers exactly when
/// every argument is one.
const INTEGER_PRESERVING_METHODS: [&str; 3] = ["abs", "max", "min"];

fn call_arguments(node: P<Node>) -> Vec<P<Node>> {
  match node.kind() {
    tsrs_ast::Kind::CallExpression => node.as_call_expression().arguments().nodes().to_vec(),
    tsrs_ast::Kind::NewExpression => node
      .as_new_expression()
      .arguments()
      .map_or_else(Vec::new, |args| args.nodes().to_vec()),
    _ => Vec::new(),
  }
}

/// `node` with wrappers that do not change its value removed.
fn unwrap_node(mut node: P<Node>) -> P<Node> {
  loop {
    node = match node.kind() {
      tsrs_ast::Kind::ParenthesizedExpression => node.as_parenthesized_expression().expression(),
      tsrs_ast::Kind::AwaitExpression => node.as_await_expression().expression(),
      tsrs_ast::Kind::AsExpression => node.as_as_expression().expression(),
      tsrs_ast::Kind::SatisfiesExpression => node.as_satisfies_expression().expression(),
      tsrs_ast::Kind::NonNullExpression => node.as_non_null_expression().expression(),
      tsrs_ast::Kind::TypeAssertionExpression => node.as_type_assertion().expression(),
      _ => return node,
    };
  }
}

/// The initializer of the variable whose name node is `name`.
fn initializer(name: P<Node>) -> Option<P<Node>> {
  let declaration = name
    .parent()
    .filter(|parent| tsrs_ast::generated::is_variable_declaration(*parent))?
    .as_variable_declaration();
  (declaration.name == name)
    .then(|| declaration.initializer())
    .flatten()
}

fn is_integer_literal(ty: P<TsType>) -> bool {
  ty.flags().intersects(TypeFlags::NumberLiteral)
    && matches!(ty.as_literal_type().value(), Some(LiteralValue::Number(number)) if number.0.fract() == 0.0)
}

/// The expression inside `node` that spans exactly `start .. end`.
pub(super) fn expression_at(
  file: P<SourceFile>,
  node: P<Node>,
  start: usize,
  end: usize,
) -> Option<P<Node>> {
  let node_start = tsrs_scanner::get_token_pos_of_node(node, file, false) as usize;
  let tsrs_core::TextPos::Source(node_end) = node.end() else {
    return None;
  };
  let node_end = node_end.get() as usize;
  if node_start == start && node_end == end && tsrs_ast::is_expression(node) {
    return Some(node);
  }
  if node_start > start || node_end < end {
    return None;
  }
  let mut found = None;
  node.for_each_child(&mut |child| {
    found = expression_at(file, child, start, end);
    found.is_some()
  });
  found
}
