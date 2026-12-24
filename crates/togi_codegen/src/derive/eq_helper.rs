use std::{collections::BTreeMap, fmt::Write as _};

use togi_db::{Db, Package};

use crate::{
  derive::{HelperImports, derived_js_name, eq::EqShape, eq_shape_of, js_prop, js_sq},
  emitter::Emitter,
};

/// String-based structural equality mirroring the AST `eq_expr`
/// semantics (`derive/eq_expr.rs`), used to emit the recursive
/// `Type$eq` helpers: nominal `Eq` fields compare through their own
/// helper, generic parameters through the comparator parameter
/// (`$eq_T`) the caller passes for the concrete type argument.
struct EqStr<'x> {
  db: &'x dyn Db,
  package: Package,
  current: &'x str,
  imports: &'x mut HelperImports,
  comparators: BTreeMap<String, String>,
  counter: usize,
}

impl<'x> EqStr<'x> {
  fn new(
    db: &'x dyn Db,
    package: Package,
    current: &'x str,
    imports: &'x mut HelperImports,
    generic_params: &[String],
  ) -> Self {
    Self {
      db,
      package,
      current,
      imports,
      comparators: generic_params
        .iter()
        .map(|param| (param.clone(), format!("$eq_{param}")))
        .collect(),
      counter: 0,
    }
  }

  fn fresh(&mut self, prefix: &str) -> String {
    self.counter += 1;
    format!("{prefix}{}", self.counter)
  }

  /// The decoded payload of an encoded `Option` operand (ADR-0015
  /// mirror of `Emitter::decode_option_expr`): a marker shifts down
  /// one level (marker 1 is the empty payload, `undefined`).
  fn decoded_option(ty: &togi_types::Type, expr: &str) -> String {
    if !ty.may_be_empty() {
      return expr.to_owned();
    }
    ty.none_marker_max().map_or_else(
      || {
        format!(
          "(typeof {expr} === 'symbol' && Symbol.keyFor({expr}) !== undefined && \
           Symbol.keyFor({expr}).startsWith('togi.none:') ? \
           (parseInt(Symbol.keyFor({expr}).slice(10), 10) === 1 ? undefined : \
           Symbol.for('togi.none:' + (parseInt(Symbol.keyFor({expr}).slice(10), 10) - 1))) : {expr})"
        )
      },
      |max| {
        let mut alternate = expr.to_owned();
        for level in (1 ..= max + 1).rev() {
          let shifted = if level == 1 {
            "undefined".to_owned()
          } else {
            format!("Symbol.for('togi.none:{}')", level - 1)
          };
          alternate =
            format!("({expr} === Symbol.for('togi.none:{level}') ? {shifted} : {alternate})");
        }
        alternate
      },
    )
  }

  fn comparator_arrow(&mut self, ty: &togi_types::Type, depth: usize) -> String {
    let x = self.fresh("_x");
    let y = self.fresh("_y");
    let body = self.expr(ty, &x, &y, depth + 1);
    format!("({x}, {y}) => {body}")
  }

  fn nominal_call(
    &mut self,
    decl: &togi_types::DeclKey,
    args: &[togi_types::Type],
    a: &str,
    b: &str,
    depth: usize,
  ) -> String {
    let Some(shape) = eq_shape_of(self.db, self.package, decl) else {
      return format!("{a} === {b}");
    };
    let generic_params = match &shape {
      EqShape::Struct { generic_params, .. } | EqShape::Enum { generic_params, .. } =>
        generic_params.clone(),
    };
    let js_name = derived_js_name(decl, "eq", self.current, self.imports);
    let mut out = format!("{js_name}({a}, {b}");
    for (index, _) in generic_params.iter().enumerate() {
      let arg_ty = args
        .get(index)
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      let arrow = self.comparator_arrow(&arg_ty, depth);
      out.push_str(", ");
      out.push_str(&arrow);
    }
    out.push(')');
    out
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per type shape, like eq_expr"
  )]
  #[allow(
    clippy::match_same_arms,
    reason = "the Int arm documents ADR-0025's plain-=== rule for Int"
  )]
  fn expr(&mut self, ty: &togi_types::Type, a: &str, b: &str, depth: usize) -> String {
    use togi_types::TypeData;
    if depth > 64 {
      // No compile-time diagnostic channel reaches these string
      // generators, so degrade loudly instead of silently with `===`
      // (which would report distinct heap values as unequal and
      // identical references as equal regardless of structure).
      return "(() => { throw new Error('togi: #[derive(Eq)] equality exceeded \
              the maximum nesting depth (64)'); })()"
        .to_owned();
    }
    match ty.data() {
      // ADR-0025: an `Int` excludes `NaN`, so both-`Int` equality
      // is plain `===`; a general `Number` keeps SameValueZero.
      TypeData::Int => format!("{a} === {b}"),
      TypeData::Number => format!("({a} === {b} || ({a} !== {a} && {b} !== {b}))"),
      TypeData::Param { name, .. } => self.comparators.get(name).map_or_else(
        || format!("{a} === {b}"),
        |comparator| format!("{comparator}({a}, {b})"),
      ),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Option" => {
        let inner = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        // ADR-0015: a possibly-empty payload is stored shifted (an
        // inner `None` is a `togi.none:n` marker), so compare the
        // decoded payloads, bound through an immediately-invoked
        // arrow, never the encoded `Some` operands.
        let inner_eq = if inner.may_be_empty() {
          let l_name = self.fresh("_dl");
          let r_name = self.fresh("_dr");
          let body = self.expr(&inner, &l_name, &r_name, depth + 1);
          let decoded_l = Self::decoded_option(&inner, a);
          let decoded_r = Self::decoded_option(&inner, b);
          format!("(({l_name}, {r_name}) => {body})({decoded_l}, {decoded_r})")
        } else {
          self.expr(&inner, a, b, depth + 1)
        };
        format!(
          "(({a} === undefined && {b} === undefined) || ({a} !== undefined && {b} !== undefined && {inner_eq}))"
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
        let value_eq = self.expr(
          &ok_ty,
          &format!("{a}.value"),
          &format!("{b}.value"),
          depth + 1,
        );
        let error_eq = self.expr(
          &err_ty,
          &format!("{a}.error"),
          &format!("{b}.error"),
          depth + 1,
        );
        format!("({a}.ok === {b}.ok && ({a}.ok ? {value_eq} : {error_eq}))")
      },
      TypeData::Nominal { decl, args, .. } => self.nominal_call(decl, args, a, b, depth),
      TypeData::Array(elem) => {
        let elem = (**elem).clone();
        let elem_name = self.fresh("_v");
        let index_name = self.fresh("_i");
        let body = self.expr(&elem, &elem_name, &format!("{b}[{index_name}]"), depth + 1);
        format!("({a}.length === {b}.length && {a}.every(({elem_name}, {index_name}) => {body}))")
      },
      TypeData::Tuple(elems) => {
        if elems.is_empty() {
          return "true".to_owned();
        }
        let mut parts = Vec::new();
        for (index, elem_ty) in elems.iter().enumerate() {
          parts.push(self.expr(
            elem_ty,
            &format!("{a}[{index}]"),
            &format!("{b}[{index}]"),
            depth + 1,
          ));
        }
        format!("({})", parts.join(" && "))
      },
      TypeData::Record { fields, .. } => {
        if fields.is_empty() {
          return "true".to_owned();
        }
        let mut parts = Vec::new();
        for (name, field_ty) in fields {
          parts.push(self.expr(field_ty, &js_prop(a, name), &js_prop(b, name), depth + 1));
        }
        format!("({})", parts.join(" && "))
      },
      TypeData::Set(elem) => {
        let elem = (**elem).clone();
        let elem_name = self.fresh("_v");
        let body = if Emitter::eq_primitive_ty(&elem) {
          format!("{b}.has({elem_name})")
        } else {
          // Multiset equality (see `eq_expr`): equal matching
          // counts per element class, symmetric under many-to-one
          // structural duplicates in a JS `Set`.
          let left_other = self.fresh("_o");
          let left_inner = self.expr(&elem, &elem_name, &left_other, depth + 1);
          let right_other = self.fresh("_o");
          let right_inner = self.expr(&elem, &elem_name, &right_other, depth + 1);
          format!(
            "[...{a}].filter(({left_other}) => {left_inner}).length === \
             [...{b}].filter(({right_other}) => {right_inner}).length"
          )
        };
        format!("({a}.size === {b}.size && [...{a}].every(({elem_name}) => {body}))")
      },
      TypeData::Map(key_ty, value_ty) => {
        let key_ty = (**key_ty).clone();
        let value_ty = (**value_ty).clone();
        let entry_name = self.fresh("_e");
        let key_a = format!("{entry_name}[0]");
        let value_a = format!("{entry_name}[1]");
        let body = if Emitter::eq_primitive_ty(&key_ty) {
          let value_eq = self.expr(&value_ty, &value_a, &format!("{b}.get({key_a})"), depth + 1);
          format!("({b}.has({key_a}) && {value_eq})")
        } else {
          // Multiset equality over entries (see `eq_expr`).
          let entry_match = |ctx: &mut Self, other_name: &str| {
            let key_eq = ctx.expr(&key_ty, &key_a, &format!("{other_name}[0]"), depth + 1);
            let value_eq = ctx.expr(&value_ty, &value_a, &format!("{other_name}[1]"), depth + 1);
            format!("({key_eq} && {value_eq})")
          };
          let left_other = self.fresh("_o");
          let left_match = entry_match(self, &left_other);
          let right_other = self.fresh("_o");
          let right_match = entry_match(self, &right_other);
          format!(
            "[...{a}].filter(({left_other}) => {left_match}).length === \
             [...{b}].filter(({right_other}) => {right_match}).length"
          )
        };
        format!("({a}.size === {b}.size && [...{a}].every(({entry_name}) => {body}))")
      },
      _ => format!("{a} === {b}"),
    }
  }
}

fn eq_header(name: &str, prefix: &str, generic_params: &[String]) -> String {
  let mut params = String::from("a, b");
  for param in generic_params {
    let _ = write!(params, ", $eq_{param}");
  }
  format!("{prefix}function {name}$eq({params}) {{")
}

/// Emits `Type$eq(a, b, …)` for a struct (ADR-0009). Generic type
/// parameters add trailing comparator parameters, so `Box<Array<Int>>`
/// compares its field structurally through the caller's comparator.
#[allow(clippy::too_many_arguments, reason = "one shared generation context")]
pub fn emit_struct_eq(
  db: &dyn Db,
  package: Package,
  name: &str,
  prefix: &str,
  fields: &[togi_types::FieldSig],
  generic_params: &[String],
  current: &str,
  imports: &mut HelperImports,
  out: &mut String,
) {
  let _ = writeln!(out, "{}", eq_header(name, prefix, generic_params));
  if fields.is_empty() {
    out.push_str("  return true;\n");
  } else {
    let mut ctx = EqStr::new(db, package, current, imports, generic_params);
    let body = if fields.len() == 1 && fields[0].name.is_none() {
      ctx.expr(&fields[0].ty, "a", "b", 0)
    } else {
      let mut parts = Vec::new();
      for field in fields {
        let key = field.name.clone().unwrap_or_default();
        parts.push(ctx.expr(&field.ty, &js_prop("a", &key), &js_prop("b", &key), 0));
      }
      parts.join(" && ")
    };
    let _ = writeln!(out, "  return {body};");
  }
  out.push_str("}\n");
}

/// Emits `Type$eq(a, b, …)` for an enum (ADR-0009), with the same
/// discriminant-plus-fields semantics the inline expansion had.
#[allow(clippy::too_many_arguments, reason = "one shared generation context")]
#[allow(
  clippy::too_many_lines,
  reason = "one arm per enum shape, like derived.rs"
)]
pub fn emit_enum_eq(
  db: &dyn Db,
  package: Package,
  name: &str,
  prefix: &str,
  tag: &str,
  variants: &[togi_types::VariantSig],
  generic_params: &[String],
  current: &str,
  imports: &mut HelperImports,
  out: &mut String,
) {
  let _ = writeln!(out, "{}", eq_header(name, prefix, generic_params));
  if variants.iter().all(|variant| variant.fields.is_empty()) {
    out.push_str("  return a === b;\n");
  } else {
    let mut ctx = EqStr::new(db, package, current, imports, generic_params);
    let disc = |operand: &str| {
      format!(
        "(typeof {operand} === 'string' ? {operand} : {})",
        js_prop(operand, tag)
      )
    };
    let mut alternate = "false".to_owned();
    for variant in variants.iter().rev() {
      let condition = format!(
        "({} === {} && {} === {})",
        disc("a"),
        js_sq(&variant.name),
        disc("b"),
        js_sq(&variant.name)
      );
      let consequent = if variant.fields.is_empty() {
        "true".to_owned()
      } else {
        let mut parts = Vec::new();
        for field in &variant.fields {
          let key = field.name.clone().unwrap_or_else(|| "value".to_owned());
          parts.push(ctx.expr(&field.ty, &js_prop("a", &key), &js_prop("b", &key), 0));
        }
        parts.join(" && ")
      };
      alternate = format!("({condition} ? {consequent} : {alternate})");
    }
    let _ = writeln!(out, "  return {alternate};");
  }
  out.push_str("}\n");
}
