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
use tsrs_ast::{Node, NodeFlags, SourceFile};
use tsrs_checker::{Checker, LiteralValue, ObjectFlags, SignatureKind, Type as TsType, TypeFlags};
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

/// One argument of a call in the shadow file, judged outflow: does
/// the resolved signature's parameter at `position` stem from a
/// branded `Int` (only the branded shadow knows), and does the
/// argument at `arg_at` nevertheless may have a fraction?
#[derive(Clone)]
pub struct Outflow {
  /// The call expression.
  pub call_at: InflowAt,
  /// The argument expression.
  pub arg_at: InflowAt,
  /// Positional index of the argument.
  pub position: usize,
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
      TypeData::Nominal { decl, args, .. } if decl.module == "core" => {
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
        }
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
      TypeData::Nominal { decl, args, .. } if decl.module == "core" => {
        match (decl.name.as_str(), args.as_slice()) {
          ("Option" | "Ref" | "JsArray", [inner]) => self.any_part(inner, depth + 1),
          ("Result", [ok, error]) => self
            .any_part(ok, depth + 1)
            .or_else(|| self.any_part(error, depth + 1)),
          ("JsMap", [key, value]) => self
            .any_part(key, depth + 1)
            .or_else(|| self.any_part(value, depth + 1)),
          _ => Some(into.clone()),
        }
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
    // `get_type_arguments` unwraps the reference target, which an
    // anonymous object type has none of (it panics); named,
    // aliased and tuple references always carry one.
    let has_target = ty.object_flags().intersects(ObjectFlags::Reference) && ty.target().is_some();
    if has_target && ty.try_as_type_reference().is_some() {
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
      TypeData::Nominal { decl, args, .. } if decl.module == "core" => {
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
        }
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
    // `any` fabricates every property in TypeScript, the brand
    // included; it never actually carries it.
    if ty.flags().intersects(TypeFlags::Any) {
      return false;
    }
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

  /// Whether `ty` is a numeric type (a plain or literal
  /// `number`, possibly behind a union or intersection).
  fn is_numeric_type(ty: P<TsType>, depth: usize) -> bool {
    if depth > MAX_DEPTH {
      return false;
    }
    let flags = ty.flags();
    if flags.intersects(TypeFlags::NumberLike) {
      return true;
    }
    if flags.intersects(TypeFlags::Union) {
      return ty
        .types()
        .iter()
        .all(|&member| Self::is_numeric_type(member, depth + 1));
    }
    if flags.intersects(TypeFlags::Intersection) {
      return ty
        .types()
        .iter()
        .any(|&member| Self::is_numeric_type(member, depth + 1));
    }
    false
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
      tsrs_ast::Kind::Identifier => {
        // A variable spelled by an integerish initializer
        // (`let m = useMemo(() => n * 2, …)`): judge the
        // initializer, whose inferred type may have widened the
        // brand away through arithmetic. Only a `const`
        // declaration may be followed (the shadow spells
        // immutable bindings `const`): a mutable `let` may have
        // been reassigned a fraction since its initializer. As
        // a backstop, a variable assigned anywhere in the shadow
        // file is not followed either.
        let Some(symbol) = self.checker.get_symbol_at_location_exported(node) else {
          return false;
        };
        let Some(&declaration) = symbol.declarations().first() else {
          return false;
        };
        if !tsrs_ast::generated::is_variable_declaration(declaration) {
          return false;
        }
        let is_const = declaration
          .parent()
          .is_some_and(|list| list.flags().contains(NodeFlags::Const));
        if !is_const || self.symbol_is_reassigned(symbol, node) {
          return false;
        }
        let Some(init) = declaration.as_variable_declaration().initializer() else {
          return false;
        };
        self.is_integerish(init, depth + 1)
      },
      tsrs_ast::Kind::CallExpression => {
        let call = node.as_call_expression();
        let callee = call.expression;
        if callee.kind() != tsrs_ast::Kind::PropertyAccessExpression {
          return self.is_generic_call_integerish(node, depth);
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

  /// Whether a non-method generic call's numeric result is inferred
  /// from an integerish closure argument (`useMemo(() => n * 2, …)`).
  fn is_generic_call_integerish(&mut self, node: P<Node>, depth: usize) -> bool {
    let call = node.as_call_expression();
    let signature = self.checker.get_resolved_signature_exported(node);
    // The resolved signature is instantiated: its generic
    // original is the target.
    let generic = !signature.type_parameters().is_empty()
      || signature
        .target()
        .is_some_and(|target| !target.type_parameters().is_empty());
    if !generic {
      return false;
    }
    // The closure must be the one the generic return type is
    // inferred from, and the call must actually return a number:
    // `useCallback(() => n * 2, …)` returns the closure itself,
    // `pick<T, U>(…): U` returns whatever the *other* closure
    // produced, and `measure<T>(…): number` never forwards the
    // closure's result at all.
    let generic_signature = signature.target().unwrap_or(signature);
    let generic_return = self.checker.get_return_type_of_signature(generic_signature);
    if !generic_return.flags().intersects(TypeFlags::TypeParameter) {
      return false;
    }
    let resolved_return = self.checker.get_return_type_of_signature(signature);
    if !Self::is_numeric_type(resolved_return, 0) {
      return false;
    }
    let parameters = generic_signature.parameters().to_vec();
    call
      .arguments()
      .nodes()
      .iter()
      .enumerate()
      .any(|(index, &arg)| {
        if !matches!(
          unwrap_node(arg).kind(),
          tsrs_ast::Kind::ArrowFunction | tsrs_ast::Kind::FunctionExpression
        ) {
          return false;
        }
        let Some(&parameter) = parameters.get(index) else {
          return false;
        };
        let parameter_ty = self.checker.get_type_of_symbol(parameter);
        let Some(&parameter_signature) = self
          .checker
          .get_signatures_of_type(parameter_ty, SignatureKind::Call)
          .first()
        else {
          return false;
        };
        let parameter_return = self
          .checker
          .get_return_type_of_signature(parameter_signature);
        same_type_parameter(parameter_return, generic_return)
          && closure_tail(arg).is_some_and(|tail| self.is_integerish(tail, depth + 1))
      })
  }

  /// Whether `symbol` is assigned anywhere in the shadow file
  /// of `node` (a plain or compound assignment, or `++`/`--`):
  /// its initializer then says nothing about its current value.
  fn symbol_is_reassigned(&mut self, symbol: P<tsrs_ast::Symbol>, node: P<Node>) -> bool {
    let mut root = node;
    while let Some(parent) = root.parent() {
      root = parent;
    }
    let mut stack = vec![root];
    while let Some(current) = stack.pop() {
      let assigned = match current.kind() {
        tsrs_ast::Kind::BinaryExpression => {
          let binary = current.as_binary_expression();
          is_assignment_operator(binary.operator_token.kind())
            && self.identifier_is_symbol(binary.left(), symbol)
        },
        tsrs_ast::Kind::PrefixUnaryExpression => {
          let unary = current.as_prefix_unary_expression();
          matches!(
            unary.operator(),
            tsrs_ast::Kind::PlusPlusToken | tsrs_ast::Kind::MinusMinusToken
          ) && self.identifier_is_symbol(unary.operand(), symbol)
        },
        tsrs_ast::Kind::PostfixUnaryExpression => {
          let unary = current.as_postfix_unary_expression();
          matches!(
            unary.operator(),
            tsrs_ast::Kind::PlusPlusToken | tsrs_ast::Kind::MinusMinusToken
          ) && self.identifier_is_symbol(unary.operand(), symbol)
        },
        _ => false,
      };
      if assigned {
        return true;
      }
      current.for_each_child(&mut |child| {
        stack.push(child);
        false
      });
    }
    false
  }

  /// Whether `node` is a use of `symbol`.
  fn identifier_is_symbol(&mut self, node: P<Node>, symbol: P<tsrs_ast::Symbol>) -> bool {
    let node = unwrap_node(node);
    node.kind() == tsrs_ast::Kind::Identifier
      && self
        .checker
        .get_symbol_at_location_exported(node)
        .is_some_and(|found| found == symbol)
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

  // ----- the outflow direction (branded pass only) -----

  /// Whether the argument of the call `call_node` at `position`
  /// may have a fraction although the resolved signature's
  /// parameter stems from a branded `Int`. A parameter with no
  /// brand anywhere (declared `number`, `unknown`, `any`, ...)
  /// accepts everything, as does anything the walk cannot decide.
  pub(super) fn outflow_fault(
    &mut self,
    call_node: P<Node>,
    arg_node: P<Node>,
    position: usize,
  ) -> bool {
    self.fuel = FUEL;
    let call_node = unwrap_node(call_node);
    if !matches!(
      call_node.kind(),
      tsrs_ast::Kind::CallExpression | tsrs_ast::Kind::NewExpression
    ) {
      return false;
    }
    let signature = self.checker.get_resolved_signature_exported(call_node);
    let parameters = signature.parameters().to_vec();
    let parameter = if let Some(parameter) = parameters.get(position) {
      *parameter
    } else if signature.has_rest_parameter()
      && let Some(parameter) = parameters.last()
    {
      *parameter
    } else {
      return false;
    };
    let param_ty = self.checker.get_type_of_symbol(parameter);
    if param_ty.flags().intersects(TypeFlags::Any) {
      return false;
    }
    if !self.contains_brand(param_ty, 0) {
      return false;
    }
    !self.arg_holds(param_ty, arg_node, 0)
  }

  /// Whether `ty` mentions the brand anywhere inside it: as a
  /// branded scalar, in a union/intersection member, in type
  /// arguments, in a signature, or in an anonymous record's
  /// properties.
  fn contains_brand(&mut self, ty: P<TsType>, depth: usize) -> bool {
    if depth > MAX_DEPTH || self.fuel == 0 {
      return false;
    }
    self.fuel -= 1;
    if self.carries_brand(ty) {
      return true;
    }
    let flags = ty.flags();
    if flags.intersects(TypeFlags::Union | TypeFlags::Intersection) {
      return ty
        .types()
        .to_vec()
        .into_iter()
        .any(|member| self.contains_brand(member, depth + 1));
    }
    if flags.intersects(TypeFlags::Any) {
      return false;
    }
    let arguments = self.safe_type_arguments(ty);
    if arguments
      .iter()
      .any(|&argument| self.contains_brand(argument, depth + 1))
    {
      return true;
    }
    let signatures = self
      .checker
      .get_signatures_of_type(ty, SignatureKind::Call)
      .to_vec();
    for signature in &signatures {
      let params = signature.parameters().to_vec();
      for param in &params {
        let param_ty = self.checker.get_type_of_symbol(*param);
        if self.contains_brand(param_ty, depth + 1) {
          return true;
        }
      }
      let ret = self.checker.get_return_type_of_signature(*signature);
      if self.contains_brand(ret, depth + 1) {
        return true;
      }
    }
    // A named type's brand can only arrive through its type
    // arguments (checked above), unless it is an alias: an
    // aliased record (a shadow struct type) carries its brand
    // in its properties. TypeScript's generated name for an
    // anonymous object type (`\x7ftype`) is not a declaration
    // name either. Both are judged by their properties, below.
    let named =
      ty.alias().is_none() && type_symbol_name(ty).is_some_and(|name| !name.starts_with('\u{7f}'));
    if !signatures.is_empty() || !arguments.is_empty() || named {
      return false;
    }
    // An anonymous record: look at its properties. Only object
    // types have record properties worth judging; a primitive's
    // interface members would drain the fuel budget.
    if !flags.intersects(TypeFlags::Object) {
      return false;
    }
    self
      .checker
      .get_properties_of_type(ty)
      .to_vec()
      .into_iter()
      .any(|property| {
        let property_ty = self.checker.get_type_of_symbol(property);
        self.contains_brand(property_ty, depth + 1)
      })
  }

  /// Whether `ty` has any call signature.
  fn has_call_signature(&mut self, ty: P<TsType>) -> bool {
    !self
      .checker
      .get_signatures_of_type(ty, SignatureKind::Call)
      .is_empty()
  }

  /// Whether `node` denotes a function value: a closure literal,
  /// or an expression whose type has call signatures (a named
  /// function variable passed as an updater).
  fn node_is_function(&mut self, node: P<Node>) -> bool {
    let node = unwrap_node(node);
    if matches!(
      node.kind(),
      tsrs_ast::Kind::ArrowFunction | tsrs_ast::Kind::FunctionExpression
    ) {
      return true;
    }
    let ty = self.checker.get_type_at_location(node);
    self.has_call_signature(ty)
  }

  /// Whether a value of type `actual` may discharge the brand
  /// through the non-branded union member `member`: only when it
  /// is actually assignable to that member. A `number` does not
  /// fit `undefined` (nor `null`, nor `string`), so a non-branded
  /// member of `Option<Int>` cannot launder a fractional
  /// `number`. `any` fits everything in TypeScript, so it never
  /// discharges here.
  fn actual_fits_member(&mut self, actual: P<TsType>, member: P<TsType>) -> bool {
    !actual.flags().intersects(TypeFlags::Any)
      && self.checker.is_type_assignable_to_exported(actual, member)
  }

  /// Whether the value `node` satisfies every branded `Int` part
  /// of `param_ty`. Anything undecidable holds.
  fn arg_holds(&mut self, param_ty: P<TsType>, node: P<Node>, depth: usize) -> bool {
    if depth > MAX_DEPTH || self.fuel == 0 {
      return true;
    }
    self.fuel -= 1;
    if !self.contains_brand(param_ty, depth + 1) {
      return true;
    }
    let flags = param_ty.flags();
    if flags.intersects(TypeFlags::Any) {
      return true;
    }
    if self.carries_brand(param_ty) {
      return self.is_integerish(node, depth + 1);
    }
    if flags.intersects(TypeFlags::Union) {
      // Only members matching the argument's shape can discharge
      // the brand: a non-function argument passes vacuously
      // against a `(prev: S) => S` updater member (its signature
      // check holds any non-closure), and a closure passes
      // vacuously against a branded scalar in the other direction.
      // `SetStateAction<S>` is exactly such a union behind the
      // `Dispatch` alias, so judge the argument against the
      // members of its own shape; none matching means undecided.
      let members = param_ty.types().to_vec();
      let fn_arg = self.node_is_function(node);
      let relevant: Vec<P<TsType>> = members
        .into_iter()
        .filter(|&member| self.has_call_signature(member) == fn_arg)
        .collect();
      if relevant.is_empty() {
        return true;
      }
      let node = unwrap_node(node);
      let named_fn = fn_arg
        && !matches!(
          node.kind(),
          tsrs_ast::Kind::ArrowFunction | tsrs_ast::Kind::FunctionExpression
        );
      let actual = self.checker.get_type_at_location(node);
      return relevant.iter().any(|&member| {
        if !self.contains_brand(member, depth + 1) {
          return self.actual_fits_member(actual, member);
        }
        if named_fn {
          self.type_pair_holds(member, actual, depth + 1)
        } else {
          self.arg_holds(member, node, depth + 1)
        }
      });
    }
    if flags.intersects(TypeFlags::Intersection) {
      for member in param_ty.types().to_vec() {
        if self.contains_brand(member, depth + 1) && !self.arg_holds(member, node, depth + 1) {
          return false;
        }
      }
      return true;
    }
    let node = unwrap_node(node);
    if matches!(
      node.kind(),
      tsrs_ast::Kind::ArrowFunction | tsrs_ast::Kind::FunctionExpression
    ) {
      return self.closure_holds(param_ty, node, depth + 1);
    }
    // A function-typed parameter with a non-closure argument:
    // TypeScript already checked the shape; the brand in its
    // signature is not judged here.
    let signatures = self
      .checker
      .get_signatures_of_type(param_ty, SignatureKind::Call);
    if !signatures.is_empty() {
      return true;
    }
    if node.kind() == tsrs_ast::Kind::ArrayLiteralExpression {
      return self.array_holds(param_ty, node, depth + 1);
    }
    if node.kind() == tsrs_ast::Kind::ObjectLiteralExpression {
      return self.object_arg_holds(param_ty, node, depth + 1);
    }
    let actual = self.checker.get_type_at_location(node);
    self.type_pair_holds(param_ty, actual, depth + 1)
  }

  /// Whether a closure's returned value satisfies the `Int`
  /// parts of the expected function's return type.
  fn closure_holds(&mut self, param_ty: P<TsType>, node: P<Node>, depth: usize) -> bool {
    let Some(signature) = self
      .checker
      .get_signatures_of_type(param_ty, SignatureKind::Call)
      .first()
      .copied()
    else {
      return true;
    };
    let ret = self.checker.get_return_type_of_signature(signature);
    if !self.contains_brand(ret, depth + 1) {
      return true;
    }
    let Some(body) = closure_tail(node) else {
      return true;
    };
    self.arg_holds(ret, body, depth + 1)
  }

  /// Whether each element of the array literal `node` satisfies
  /// the element (or tuple position) type of `param_ty`.
  fn array_holds(&mut self, param_ty: P<TsType>, node: P<Node>, depth: usize) -> bool {
    let arguments = self.safe_type_arguments(param_ty);
    if arguments.is_empty() {
      return true;
    }
    let elements = node
      .as_array_literal_expression()
      .elements()
      .nodes()
      .to_vec();
    elements.iter().enumerate().all(|(index, &element)| {
      let elem_ty = if arguments.len() == 1 {
        arguments[0]
      } else if let Some(elem_ty) = arguments.get(index) {
        *elem_ty
      } else {
        return true;
      };
      if element.kind() == tsrs_ast::Kind::SpreadElement {
        let operand = element.as_spread_element().expression();
        let operand_ty = self.checker.get_type_at_location(operand);
        return self
          .safe_type_arguments(operand_ty)
          .first()
          .is_none_or(|&inner| self.type_pair_holds(elem_ty, inner, depth + 1));
      }
      self.arg_holds(elem_ty, element, depth + 1)
    })
  }

  /// Whether each branded property of the object literal `node`
  /// satisfies the corresponding property type of `param_ty`.
  /// Unspelled properties fall back to a spread base, else hold.
  fn object_arg_holds(&mut self, param_ty: P<TsType>, node: P<Node>, depth: usize) -> bool {
    let properties = node
      .as_object_literal_expression()
      .properties()
      .nodes()
      .to_vec();
    let expected: Vec<(String, P<TsType>)> = self
      .checker
      .get_properties_of_type(param_ty)
      .to_vec()
      .into_iter()
      .filter_map(|property| {
        let property_ty = self.checker.get_type_of_symbol(property);
        self
          .contains_brand(property_ty, depth + 1)
          .then(|| (property.name().to_owned(), property_ty))
      })
      .collect();
    expected.iter().all(|(key, field_ty)| {
      // Later properties win, as in JavaScript: walk backwards
      // and take the first decisive entry. An explicit property
      // is judged on its initializer; a spread is judged on the
      // base's property of that name, not the base object itself
      // (`{ ...it, w: … }` against `{ id: __TogiInt, … }` needs
      // `it.id`, not `it`). A spread whose base may carry the
      // property but proves nothing (`any`/`unknown`, or a type
      // with no such property) does not hold: the brand cannot
      // be laundered through an untyped spread. A spread of a
      // typed base that simply lacks the property overrides
      // nothing, so earlier entries still count.
      let mut saw_spread = false;
      for property in properties.iter().rev() {
        match property.kind() {
          tsrs_ast::Kind::PropertyAssignment => {
            let assignment = property.as_property_assignment();
            if tsrs_ast::get_text_of_property_name(assignment.name()) == *key {
              return self.arg_holds(*field_ty, assignment.initializer(), depth + 1);
            }
          },
          tsrs_ast::Kind::ShorthandPropertyAssignment => {
            let shorthand = property.as_shorthand_property_assignment();
            if tsrs_ast::get_text_of_property_name(shorthand.name()) == *key {
              return self.arg_holds(*field_ty, shorthand.name(), depth + 1);
            }
          },
          tsrs_ast::Kind::SpreadAssignment => {
            saw_spread = true;
            let base = property.as_spread_assignment().expression();
            let base_ty = self.checker.get_type_at_location(base);
            if base_ty
              .flags()
              .intersects(TypeFlags::Any | TypeFlags::Unknown)
            {
              return false;
            }
            if let Some(property_ty) = self.property_ty(base_ty, key) {
              return self.type_pair_holds(*field_ty, property_ty, depth + 1);
            }
          },
          _ => {},
        }
      }
      // No decisive entry: a spread was present but none of its
      // bases supplied (or could be judged on) this field, so it
      // does not hold. With no spread at all, TypeScript has
      // already reported the missing property.
      !saw_spread
    })
  }

  /// Type-only counterpart of [`Self::arg_holds`]: does `actual`
  /// satisfy every branded part of `param_ty`? Anything
  /// undecidable holds.
  fn type_pair_holds(&mut self, param_ty: P<TsType>, actual: P<TsType>, depth: usize) -> bool {
    if depth > MAX_DEPTH || self.fuel == 0 {
      return true;
    }
    self.fuel -= 1;
    if actual.flags().intersects(TypeFlags::Any) || !self.contains_brand(param_ty, depth + 1) {
      return true;
    }
    if self.carries_brand(param_ty) {
      return self.carries_brand(actual) || is_integer_literal(actual);
    }
    let flags = param_ty.flags();
    if flags.intersects(TypeFlags::Union) {
      // As in `arg_holds`: only members of the actual value's
      // shape (function or not) can discharge the brand.
      let actual_fn = self.has_call_signature(actual);
      let relevant: Vec<P<TsType>> = param_ty
        .types()
        .to_vec()
        .into_iter()
        .filter(|&member| self.has_call_signature(member) == actual_fn)
        .collect();
      if relevant.is_empty() {
        return true;
      }
      return relevant.iter().any(|&member| {
        if !self.contains_brand(member, depth + 1) {
          return self.actual_fits_member(actual, member);
        }
        self.type_pair_holds(member, actual, depth + 1)
      });
    }
    if flags.intersects(TypeFlags::Intersection) {
      for member in param_ty.types().to_vec() {
        if self.contains_brand(member, depth + 1)
          && !self.type_pair_holds(member, actual, depth + 1)
        {
          return false;
        }
      }
      return true;
    }
    let param_arguments = self.safe_type_arguments(param_ty);
    let actual_arguments = self.safe_type_arguments(actual);
    if !param_arguments.is_empty() {
      if actual_arguments.len() < param_arguments.len() {
        return true;
      }
      return param_arguments.iter().zip(actual_arguments.iter()).all(
        |(&param_argument, &actual_argument)| {
          self.type_pair_holds(param_argument, actual_argument, depth + 1)
        },
      );
    }
    let param_signatures = self
      .checker
      .get_signatures_of_type(param_ty, SignatureKind::Call)
      .to_vec();
    if param_signatures.is_empty() {
      return true;
    }
    let actual_signatures = self
      .checker
      .get_signatures_of_type(actual, SignatureKind::Call)
      .to_vec();
    let Some((param_signature, actual_signature)) =
      param_signatures.first().zip(actual_signatures.first())
    else {
      return true;
    };
    let param_ret = self.checker.get_return_type_of_signature(*param_signature);
    let actual_ret = self.checker.get_return_type_of_signature(*actual_signature);
    self.type_pair_holds(param_ret, actual_ret, depth + 1)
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

/// The expression a closure body evaluates last: its expression
/// body, or the tail of a block body.
fn closure_tail(node: P<Node>) -> Option<P<Node>> {
  let node = unwrap_node(node);
  let body = match node.kind() {
    tsrs_ast::Kind::ArrowFunction => node.as_arrow_function().body()?,
    tsrs_ast::Kind::FunctionExpression => node.as_function_expression().body()?,
    _ => return None,
  };
  if body.kind() != tsrs_ast::Kind::Block {
    return Some(body);
  }
  let last = body.as_block().statements().nodes().last().copied()?;
  Some(match last.kind() {
    tsrs_ast::Kind::ReturnStatement => last.as_return_statement().expression().unwrap_or(last),
    tsrs_ast::Kind::ExpressionStatement => last.as_expression_statement().expression(),
    _ => last,
  })
}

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

/// Whether two type-parameter types denote the same parameter.
fn same_type_parameter(left: P<TsType>, right: P<TsType>) -> bool {
  left == right
    || left
      .symbol()
      .zip(right.symbol())
      .is_some_and(|(left, right)| left == right)
}

/// Whether `kind` is an assignment operator (`=`, `+=`, …).
const fn is_assignment_operator(kind: tsrs_ast::Kind) -> bool {
  use tsrs_ast::Kind;
  matches!(
    kind,
    Kind::EqualsToken
      | Kind::PlusEqualsToken
      | Kind::MinusEqualsToken
      | Kind::AsteriskEqualsToken
      | Kind::SlashEqualsToken
      | Kind::PercentEqualsToken
      | Kind::AsteriskAsteriskEqualsToken
      | Kind::LessThanLessThanEqualsToken
      | Kind::GreaterThanGreaterThanEqualsToken
      | Kind::GreaterThanGreaterThanGreaterThanEqualsToken
      | Kind::AmpersandEqualsToken
      | Kind::BarEqualsToken
      | Kind::CaretEqualsToken
      | Kind::AmpersandAmpersandEqualsToken
      | Kind::BarBarEqualsToken
      | Kind::QuestionQuestionEqualsToken
  )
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
