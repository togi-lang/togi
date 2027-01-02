use std::{collections::BTreeMap, fmt::Write as _};

use togi_db::{Db, Package};

use crate::derive::{HelperImports, derived_js_name, eq::EqShape, js_prop, js_sq, ord_shape_of};

/// String-based three-way comparison mirroring the AST `cmp_expr`
/// semantics (`derive/bounds.rs`), used to emit the recursive
/// `Type$cmp` helpers: nominal `Ord` fields compare through their own
/// helper, generic parameters through the comparator parameter
/// (`$ord_T`) the caller passes for the concrete type argument.
/// Every result is `-1`, `0` or `1`; struct fields and enum variants
/// compare in declaration order.
struct OrdStr<'x> {
  db: &'x dyn Db,
  package: Package,
  current: &'x str,
  imports: &'x mut HelperImports,
  comparators: BTreeMap<String, String>,
  counter: usize,
}

impl<'x> OrdStr<'x> {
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
        .map(|param| (param.clone(), format!("$ord_{param}")))
        .collect(),
      counter: 0,
    }
  }

  fn fresh(&mut self, prefix: &str) -> String {
    self.counter += 1;
    format!("{prefix}{}", self.counter)
  }

  fn scalar(a: &str, b: &str) -> String {
    format!("({a} < {b} ? -1 : {a} > {b} ? 1 : 0)")
  }

  /// Total-order `Number` comparison: `NaN` sorts last (both `NaN`
  /// are equal), so the comparator is a strict weak ordering for
  /// V8 `TimSort` even when either operand is `NaN`.
  fn number_scalar(a: &str, b: &str) -> String {
    format!(
      "(Number.isNaN({a}) ? (Number.isNaN({b}) ? 0 : 1) : Number.isNaN({b}) ? -1 : \
       ({a} < {b} ? -1 : {a} > {b} ? 1 : 0))"
    )
  }

  /// `((da, db) => { stmts })(a, b)` with fresh parameter names.
  fn iife(
    &mut self,
    a: &str,
    b: &str,
    body: impl FnOnce(&mut Self, &str, &str) -> String,
  ) -> String {
    let da = self.fresh("_oa");
    let db_name = self.fresh("_ob");
    let inner = body(self, &da, &db_name);
    format!("(({da}, {db_name}) => {{ {inner} }})({a}, {b})")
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
    let Some(shape) = ord_shape_of(self.db, self.package, decl) else {
      return Self::scalar(a, b);
    };
    let generic_params = match &shape {
      EqShape::Struct { generic_params, .. } | EqShape::Enum { generic_params, .. } =>
        generic_params.clone(),
    };
    let js_name = derived_js_name(decl, "cmp", self.current, self.imports);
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
    clippy::many_single_char_names,
    reason = "l, r, c are the scratch names of the generated JS"
  )]
  fn sequential(
    &mut self,
    parts: Vec<(togi_types::Type, String, String)>,
    a: &str,
    b: &str,
    depth: usize,
  ) -> String {
    if parts.is_empty() {
      return "0".to_owned();
    }
    self.iife(a, b, |ctx, da, db_name| {
      let mut stmts = String::new();
      for (ty, l, r) in parts {
        let l = l.replace("@DA@", da).replace("@DB@", db_name);
        let r = r.replace("@DA@", da).replace("@DB@", db_name);
        let c = ctx.fresh("_c");
        let _ = write!(
          stmts,
          "const {c} = {}; if ({c} !== 0) return {c}; ",
          ctx.expr(&ty, &l, &r, depth + 1)
        );
      }
      stmts.push_str("return 0;");
      stmts
    })
  }

  #[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "one arm per type shape, like eq_helper; a, b are the comparator operands"
  )]
  fn expr(&mut self, ty: &togi_types::Type, a: &str, b: &str, depth: usize) -> String {
    use togi_types::TypeData;
    if depth > 64 {
      return "(() => { throw new Error('togi: #[derive(Ord)] comparison exceeded \
              the maximum nesting depth (64)'); })()"
        .to_owned();
    }
    match ty.data() {
      TypeData::Param { name, .. } => self.comparators.get(name).map_or_else(
        || Self::scalar(a, b),
        |comparator| format!("{comparator}({a}, {b})"),
      ),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Option" => {
        let inner = args
          .first()
          .cloned()
          .unwrap_or_else(togi_types::Type::unknown);
        // `None` orders before `Some` (ADR-0015 decoding like the
        // `Eq` helper: a possibly-empty payload compares decoded).
        let (decoded_a, decoded_b) = if inner.may_be_empty() {
          (decoded_option(&inner, a), decoded_option(&inner, b))
        } else {
          (a.to_owned(), b.to_owned())
        };
        self.iife(&decoded_a, &decoded_b, |ctx, da, db_name| {
          let inner_cmp = ctx.expr(&inner, da, db_name, depth + 1);
          format!(
            "if ({da} === undefined) return {db_name} === undefined ? 0 : -1; \
             if ({db_name} === undefined) return 1; return {inner_cmp};"
          )
        })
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
        let value_cmp = self.expr(
          &ok_ty,
          &format!("{a}.value"),
          &format!("{b}.value"),
          depth + 1,
        );
        let error_cmp = self.expr(
          &err_ty,
          &format!("{a}.error"),
          &format!("{b}.error"),
          depth + 1,
        );
        // `Ok` orders before `Err` (Rust derived `Ord` order).
        format!("({a}.ok !== {b}.ok ? ({a}.ok ? -1 : 1) : ({a}.ok ? {value_cmp} : {error_cmp}))")
      },
      TypeData::Nominal { decl, args, .. } => self.nominal_call(decl, args, a, b, depth),
      TypeData::Array(elem) => {
        let elem = (**elem).clone();
        self.iife(a, b, |ctx, da, db_name| {
          let n = ctx.fresh("_n");
          let i = ctx.fresh("_i");
          let c = ctx.fresh("_c");
          let elem_cmp = ctx.expr(
            &elem,
            &format!("{da}[{i}]"),
            &format!("{db_name}[{i}]"),
            depth + 1,
          );
          format!(
            "const {n} = Math.min({da}.length, {db_name}.length); \
             for (let {i} = 0; {i} < {n}; {i}++) {{ const {c} = {elem_cmp}; \
             if ({c} !== 0) return {c}; }} \
             return {da}.length < {db_name}.length ? -1 : {da}.length > {db_name}.length ? 1 : 0;"
          )
        })
      },
      TypeData::Tuple(elems) => {
        let parts = elems
          .iter()
          .enumerate()
          .map(|(index, ty)| {
            (
              ty.clone(),
              format!("@DA@[{index}]"),
              format!("@DB@[{index}]"),
            )
          })
          .collect();
        self.sequential(parts, a, b, depth)
      },
      TypeData::Record { fields, .. } => self.sequential(
        fields
          .iter()
          .map(|(name, ty)| (ty.clone(), js_prop("@DA@", name), js_prop("@DB@", name)))
          .collect(),
        a,
        b,
        depth,
      ),
      TypeData::Set(elem) => {
        let elem = (**elem).clone();
        self.expr(
          &togi_types::Type::array(elem),
          &format!("[...{a}]"),
          &format!("[...{b}]"),
          depth + 1,
        )
      },
      TypeData::Map(key_ty, value_ty) => {
        let pair = togi_types::Type::tuple(vec![(**key_ty).clone(), (**value_ty).clone()]);
        self.expr(
          &togi_types::Type::array(pair),
          &format!("[...{a}]"),
          &format!("[...{b}]"),
          depth + 1,
        )
      },
      TypeData::Number => Self::number_scalar(a, b),
      TypeData::Union(members) if union_contains_number(members) => Self::number_scalar(a, b),
      _ => Self::scalar(a, b),
    }
  }
}

pub(super) fn union_contains_number(members: &[togi_types::Type]) -> bool {
  members.iter().any(|member| match member.data() {
    togi_types::TypeData::Number => true,
    togi_types::TypeData::Union(nested) => union_contains_number(nested),
    _ => false,
  })
}

fn cmp_header(name: &str, prefix: &str, generic_params: &[String]) -> String {
  let mut params = String::from("a, b");
  for param in generic_params {
    let _ = write!(params, ", $ord_{param}");
  }
  format!("{prefix}function {name}$cmp({params}) {{")
}

/// Emits `Type$cmp(a, b, …)` for a struct: fields in declaration
/// order, first nonzero comparison wins. Generic type parameters
/// add trailing comparator parameters, like `Type$eq`.
#[allow(clippy::too_many_arguments, reason = "one shared generation context")]
pub fn emit_struct_ord(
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
  let _ = writeln!(out, "{}", cmp_header(name, prefix, generic_params));
  if fields.is_empty() {
    out.push_str("  return 0;\n");
  } else {
    let mut ctx = OrdStr::new(db, package, current, imports, generic_params);
    if fields.len() == 1 && fields[0].name.is_none() {
      let code = ctx.expr(&fields[0].ty, "a", "b", 0);
      let _ = writeln!(out, "  return {code};");
    } else {
      for (index, field) in fields.iter().enumerate() {
        let key = field.name.clone().unwrap_or_default();
        let code = ctx.expr(&field.ty, &js_prop("a", &key), &js_prop("b", &key), 0);
        let _ = writeln!(out, "  const _c{index} = {code};");
        let _ = writeln!(out, "  if (_c{index} !== 0) {{");
        let _ = writeln!(out, "    return _c{index};");
        out.push_str("  }\n");
      }
      out.push_str("  return 0;\n");
    }
  }
  out.push_str("}\n");
}

/// Emits `Type$cmp(a, b, …)` for an enum: variants in declaration
/// order, then their fields in order.
#[allow(clippy::too_many_arguments, reason = "one shared generation context")]
pub fn emit_enum_ord(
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
  let _ = writeln!(out, "{}", cmp_header(name, prefix, generic_params));
  {
    let mut ctx = OrdStr::new(db, package, current, imports, generic_params);
    let disc = |operand: &str| {
      format!(
        "(typeof {operand} === 'string' ? {operand} : {})",
        js_prop(operand, tag)
      )
    };
    let names: Vec<String> = variants.iter().map(|v| js_sq(&v.name)).collect();
    let _ = writeln!(out, "  const _ordA = {};", disc("a"));
    let _ = writeln!(out, "  const _ordB = {};", disc("b"));
    let _ = writeln!(
      out,
      "  if (_ordA !== _ordB) {{ return [{names}].indexOf(_ordA) < [{names}].indexOf(_ordB) ? -1 : 1; }}",
      names = names.join(", ")
    );
    let _ = writeln!(out, "  switch (_ordA) {{");
    for variant in variants {
      if variant.fields.is_empty() {
        continue;
      }
      let _ = writeln!(out, "    case {}: {{", js_sq(&variant.name));
      for (index, field) in variant.fields.iter().enumerate() {
        let key = field.name.clone().unwrap_or_else(|| "value".to_owned());
        let code = ctx.expr(&field.ty, &js_prop("a", &key), &js_prop("b", &key), 0);
        let _ = writeln!(out, "      const _c{index} = {code};");
        let _ = writeln!(out, "      if (_c{index} !== 0) {{");
        let _ = writeln!(out, "        return _c{index};");
        out.push_str("      }\n");
      }
      out.push_str("      return 0;\n    }\n");
    }
    out.push_str("    default:\n      return 0;\n  }\n");
  }
  out.push_str("}\n");
}

/// The decoded payload of an encoded `Option` operand (ADR-0015
/// mirror of `EqStr::decoded_option` in `eq_helper.rs`): a marker
/// shifts down one level (marker 1 is the empty payload,
/// `undefined`).
pub(super) fn decoded_option(ty: &togi_types::Type, expr: &str) -> String {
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
