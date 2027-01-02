use std::fmt::Write as _;

use togi_db::{Db, Package};

use crate::derive::{
  HelperImports,
  decl_derives_kind,
  decode::{InvariantCtx, invariant_temp_name, lower_invariant_test},
  derived_js_name,
  js_key,
  js_prop,
  js_sq,
};

/// The JS expression for the default value of type `ty` (ADR-0009).
pub fn default_expr(
  db: &dyn Db,
  package: Package,
  ty: &togi_types::Type,
  current: &str,
  imports: &mut HelperImports,
) -> String {
  match ty.data() {
    togi_types::TypeData::Int | togi_types::TypeData::Number => "0".to_owned(),
    togi_types::TypeData::BigInt => "0n".to_owned(),
    togi_types::TypeData::Str => "''".to_owned(),
    togi_types::TypeData::Bool => "false".to_owned(),
    togi_types::TypeData::Array(_) => "[]".to_owned(),
    togi_types::TypeData::Set(_) => "new Set()".to_owned(),
    togi_types::TypeData::Map(..) => "new Map()".to_owned(),
    togi_types::TypeData::Tuple(elems) => {
      let entries: Vec<String> = elems
        .iter()
        .map(|elem| default_expr(db, package, elem, current, imports))
        .collect();
      format!("[{}]", entries.join(", "))
    },
    togi_types::TypeData::Record { fields, .. } =>
      if fields.is_empty() {
        "{}".to_owned()
      } else {
        let entries: Vec<String> = fields
          .iter()
          .map(|(name, field_ty)| {
            format!(
              "{}: {}",
              js_key(name),
              default_expr(db, package, field_ty, current, imports)
            )
          })
          .collect();
        format!("{{ {} }}", entries.join(", "))
      },
    togi_types::TypeData::Nominal { decl, args, .. } if decl.module == "core" => {
      // `Option<T>` defaults to `None` (`undefined`); anything else
      // core (`Result`, …) has no scalar default here.
      let _ = args;
      "undefined".to_owned()
    },
    togi_types::TypeData::Nominal { decl, .. } => {
      if decl_derives_kind(db, package, decl, "default") {
        let js_name = derived_js_name(decl, "default", current, imports);
        format!("{js_name}()")
      } else {
        "undefined".to_owned()
      }
    },
    togi_types::TypeData::Union(members) => members.first().map_or_else(
      || "undefined".to_owned(),
      |member| default_expr(db, package, member, current, imports),
    ),
    togi_types::TypeData::Literal(text) => text.trim().to_owned(),
    _ => "undefined".to_owned(),
  }
}

/// Appends statements mixing the value of `ty` in `expr` into the
/// 32-bit FNV-1a accumulator `h` (via the `mix`/`mixStr` helpers the
/// generated function declares).
#[allow(
  clippy::too_many_arguments,
  clippy::too_many_lines,
  reason = "one shared generation context, one arm per type shape"
)]
pub fn hash_stmts(
  db: &dyn Db,
  package: Package,
  ty: &togi_types::Type,
  expr: &str,
  current: &str,
  imports: &mut HelperImports,
  out: &mut String,
  indent: &str,
  counter: &mut usize,
) {
  let line = |out: &mut String, text: String| {
    let _ = writeln!(out, "{indent}{text}");
  };
  match ty.data() {
    togi_types::TypeData::Bool => line(out, format!("mix({expr} ? 1 : 0);")),
    togi_types::TypeData::Array(elem) => {
      *counter += 1;
      let var = format!("_v{}", *counter);
      line(out, format!("mix({expr}.length);"));
      let _ = writeln!(out, "{indent}for (const {var} of {expr}) {{");
      hash_stmts(
        db,
        package,
        elem,
        &var,
        current,
        imports,
        out,
        &format!("{indent}  "),
        counter,
      );
      let _ = writeln!(out, "{indent}}}");
    },
    togi_types::TypeData::Set(elem) => {
      // Order-independent: `#[derive(Eq)]` compares sets ignoring
      // insertion order, so equal sets must hash equally. Each
      // element gets a fresh per-item hash; the commutative sum/xor
      // accumulator makes the result insertion-order independent.
      *counter += 1;
      let n = *counter;
      let var = format!("_v{n}");
      let (sum, xor, saved, item_h) = (
        format!("_sum{n}"),
        format!("_xor{n}"),
        format!("_saved{n}"),
        format!("_item{n}"),
      );
      line(out, format!("let {sum} = 0;"));
      line(out, format!("let {xor} = 0;"));
      let _ = writeln!(out, "{indent}for (const {var} of {expr}) {{");
      let inner = format!("{indent}  ");
      let _ = writeln!(out, "{inner}const {saved} = h;");
      let _ = writeln!(out, "{inner}h = 2166136261;");
      hash_stmts(
        db, package, elem, &var, current, imports, out, &inner, counter,
      );
      let _ = writeln!(out, "{inner}const {item_h} = h | 0;");
      let _ = writeln!(out, "{inner}h = {saved};");
      let _ = writeln!(out, "{inner}{sum} = ({sum} + {item_h}) | 0;");
      let _ = writeln!(out, "{inner}{xor} = ({xor} ^ {item_h}) | 0;");
      let _ = writeln!(out, "{indent}}}");
      line(out, format!("mix({expr}.size);"));
      line(out, format!("mix({sum});"));
      line(out, format!("mix({xor});"));
    },
    togi_types::TypeData::Tuple(elems) =>
      for (index, elem) in elems.iter().enumerate() {
        hash_stmts(
          db,
          package,
          elem,
          &format!("{expr}[{index}]"),
          current,
          imports,
          out,
          indent,
          counter,
        );
      },
    togi_types::TypeData::Record { fields, .. } =>
      for (name, field_ty) in fields {
        hash_stmts(
          db,
          package,
          field_ty,
          &js_prop(expr, name),
          current,
          imports,
          out,
          indent,
          counter,
        );
      },
    togi_types::TypeData::Map(key_ty, value_ty) => {
      // Order-independent, like `Set` above: each `(key, value)`
      // pair gets a fresh per-item hash combined commutatively.
      *counter += 1;
      let n = *counter;
      let key_var = format!("_k{n}");
      let val_var = format!("_mv{n}");
      let (sum, xor, saved, item_h) = (
        format!("_sum{n}"),
        format!("_xor{n}"),
        format!("_saved{n}"),
        format!("_item{n}"),
      );
      line(out, format!("let {sum} = 0;"));
      line(out, format!("let {xor} = 0;"));
      let _ = writeln!(
        out,
        "{indent}for (const [{key_var}, {val_var}] of {expr}) {{"
      );
      let inner = format!("{indent}  ");
      let _ = writeln!(out, "{inner}const {saved} = h;");
      let _ = writeln!(out, "{inner}h = 2166136261;");
      hash_stmts(
        db, package, key_ty, &key_var, current, imports, out, &inner, counter,
      );
      hash_stmts(
        db, package, value_ty, &val_var, current, imports, out, &inner, counter,
      );
      let _ = writeln!(out, "{inner}const {item_h} = h | 0;");
      let _ = writeln!(out, "{inner}h = {saved};");
      let _ = writeln!(out, "{inner}{sum} = ({sum} + {item_h}) | 0;");
      let _ = writeln!(out, "{inner}{xor} = ({xor} ^ {item_h}) | 0;");
      let _ = writeln!(out, "{indent}}}");
      line(out, format!("mix({expr}.size);"));
      line(out, format!("mix({sum});"));
      line(out, format!("mix({xor});"));
    },
    togi_types::TypeData::Nominal { decl, args, .. }
      if decl.module == "core" && decl.name == "Option" =>
    {
      let inner_ty = args
        .first()
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      let _ = writeln!(out, "{indent}if ({expr} === undefined) {{");
      let _ = writeln!(out, "{indent}  mix(2654435761);");
      let _ = writeln!(out, "{indent}}} else {{");
      hash_stmts(
        db,
        package,
        &inner_ty,
        expr,
        current,
        imports,
        out,
        &format!("{indent}  "),
        counter,
      );
      let _ = writeln!(out, "{indent}}}");
    },
    togi_types::TypeData::Nominal { decl, args, .. }
      if decl.module == "core" && decl.name == "Result" =>
    {
      let ok_ty = args
        .first()
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      let err_ty = args
        .get(1)
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      let _ = writeln!(out, "{indent}if ({expr}.ok) {{");
      let _ = writeln!(out, "{indent}  mix(1);");
      hash_stmts(
        db,
        package,
        &ok_ty,
        &format!("{expr}.value"),
        current,
        imports,
        out,
        &format!("{indent}  "),
        counter,
      );
      let _ = writeln!(out, "{indent}}} else {{");
      let _ = writeln!(out, "{indent}  mix(0);");
      hash_stmts(
        db,
        package,
        &err_ty,
        &format!("{expr}.error"),
        current,
        imports,
        out,
        &format!("{indent}  "),
        counter,
      );
      let _ = writeln!(out, "{indent}}}");
    },
    togi_types::TypeData::Nominal { decl, .. } if decl.module != "core" => {
      if decl_derives_kind(db, package, decl, "hash") {
        let js_name = derived_js_name(decl, "hash", current, imports);
        line(out, format!("mix({js_name}({expr}));"));
      } else {
        // No compile-time diagnostic channel reaches these string
        // generators, so degrade loudly instead of silently hashing
        // `JSON.stringify` output (key order/cycles would break the
        // equal-values-hash-equally contract without any signal).
        let message = js_sq(&format!(
          "togi: #[derive(Hash)] cannot hash field of type `{}` because it does not derive Hash",
          decl.name
        ));
        line(out, format!("throw new Error({message});"));
      }
    },
    // Scalars, unions (literals in practice) and everything else:
    // hash the runtime string form.
    _ => line(out, format!("mixStr(String({expr}));")),
  }
}

fn hash_prologue(out: &mut String, name: &str, prefix: &str) {
  let _ = writeln!(out, "{prefix}function {name}$hash(value) {{");
  out.push_str("  let h = 2166136261;\n");
  out.push_str("  const mix = (n) => { h ^= n >>> 0; h = Math.imul(h, 16777619); };\n");
  out.push_str(
    "  const mixStr = (s) => { for (let i = 0; i < s.length; i++) { mix(s.charCodeAt(i)); } };\n",
  );
  let _ = writeln!(out, "  mixStr({});", js_sq(name));
}

/// Emits `Type$default` for a struct (ADR-0009). A struct with
/// `#[invariant(...)]` clauses (ADR-0029) binds the built default
/// to a temporary and runs each clause (throwing a contract
/// violation on failure) before returning it, so a default that
/// breaks its own invariant is never handed out.
#[allow(clippy::too_many_arguments, reason = "one shared generation context")]
pub fn emit_struct_default(
  db: &dyn Db,
  package: Package,
  name: &str,
  prefix: &str,
  fields: &[togi_types::FieldSig],
  current: &str,
  imports: &mut HelperImports,
  out: &mut String,
  invariants: &[String],
  inv_ctx: &InvariantCtx,
) {
  let _ = writeln!(out, "{prefix}function {name}$default() {{");
  let built = if fields.len() == 1 && fields[0].name.is_none() {
    default_expr(db, package, &fields[0].ty, current, imports)
  } else if fields.is_empty() {
    "{}".to_owned()
  } else {
    let entries: Vec<String> = fields
      .iter()
      .map(|field| {
        let key = field.name.clone().unwrap_or_default();
        format!(
          "{}: {}",
          js_key(&key),
          default_expr(db, package, &field.ty, current, imports)
        )
      })
      .collect();
    format!("{{ {} }}", entries.join(", "))
  };
  if invariants.is_empty() {
    let _ = writeln!(out, "  return {built};");
  } else {
    let temp = invariant_temp_name(invariants);
    let _ = writeln!(out, "  const {temp} = {built};");
    for inv_text in invariants {
      let Some(test) = lower_invariant_test(
        inv_text,
        &temp,
        inv_ctx,
        fields.len() == 1 && fields[0].name.is_none(),
      ) else {
        continue;
      };
      let message = js_sq(&format!(
        "contract violation: invariant in {name} ({inv_text})"
      ));
      let _ = writeln!(out, "  if (!({test})) {{");
      let _ = writeln!(out, "    throw new Error({message});");
      out.push_str("  }\n");
    }
    let _ = writeln!(out, "  return {temp};");
  }
  out.push_str("}\n");
}

/// Emits `Type$default` for an enum: the first variant (ADR-0009).
#[allow(clippy::too_many_arguments, reason = "one shared generation context")]
pub fn emit_enum_default(
  db: &dyn Db,
  package: Package,
  name: &str,
  prefix: &str,
  tag: &str,
  variants: &[togi_types::VariantSig],
  current: &str,
  imports: &mut HelperImports,
  out: &mut String,
) {
  let _ = writeln!(out, "{prefix}function {name}$default() {{");
  if let Some(variant) = variants.first() {
    if variant.fields.is_empty() {
      let _ = writeln!(out, "  return {};", js_sq(&variant.name));
    } else {
      let mut entries = vec![format!("{}: {}", js_key(tag), js_sq(&variant.name))];
      for field in &variant.fields {
        let key = field.name.clone().unwrap_or_else(|| "value".to_owned());
        entries.push(format!(
          "{}: {}",
          js_key(&key),
          default_expr(db, package, &field.ty, current, imports)
        ));
      }
      let _ = writeln!(out, "  return {{ {} }};", entries.join(", "));
    }
  } else {
    out.push_str("  return undefined;\n");
  }
  out.push_str("}\n");
}

/// Emits `Type$hash` for a struct (ADR-0009).
#[allow(clippy::too_many_arguments, reason = "one shared generation context")]
pub fn emit_struct_hash(
  db: &dyn Db,
  package: Package,
  name: &str,
  prefix: &str,
  fields: &[togi_types::FieldSig],
  current: &str,
  imports: &mut HelperImports,
  out: &mut String,
) {
  hash_prologue(out, name, prefix);
  let mut counter = 0_usize;
  if fields.len() == 1 && fields[0].name.is_none() {
    hash_stmts(
      db,
      package,
      &fields[0].ty,
      "value",
      current,
      imports,
      out,
      "  ",
      &mut counter,
    );
  } else {
    for field in fields {
      let key = field.name.clone().unwrap_or_default();
      hash_stmts(
        db,
        package,
        &field.ty,
        &js_prop("value", &key),
        current,
        imports,
        out,
        "  ",
        &mut counter,
      );
    }
  }
  out.push_str("  return h | 0;\n}\n");
}

/// Emits `Type$hash` for an enum (ADR-0009).
#[allow(clippy::too_many_arguments, reason = "one shared generation context")]
pub fn emit_enum_hash(
  db: &dyn Db,
  package: Package,
  name: &str,
  prefix: &str,
  tag: &str,
  variants: &[togi_types::VariantSig],
  current: &str,
  imports: &mut HelperImports,
  out: &mut String,
) {
  hash_prologue(out, name, prefix);
  let mut counter = 0_usize;
  let with_fields = variants.iter().any(|v| !v.fields.is_empty());
  if with_fields {
    out
      .push_str("  if (typeof value === 'string') {\n    mixStr(value);\n    return h | 0;\n  }\n");
    let tag_access = js_prop("value", tag);
    let _ = writeln!(out, "  mixStr(String({tag_access}));");
    let _ = writeln!(out, "  switch ({tag_access}) {{");
    for variant in variants {
      if variant.fields.is_empty() {
        continue;
      }
      let _ = writeln!(out, "    case {}: {{", js_sq(&variant.name));
      for field in &variant.fields {
        let key = field.name.clone().unwrap_or_else(|| "value".to_owned());
        hash_stmts(
          db,
          package,
          &field.ty,
          &js_prop("value", &key),
          current,
          imports,
          out,
          "      ",
          &mut counter,
        );
      }
      out.push_str("      break;\n    }\n");
    }
    out.push_str("    default:\n      break;\n  }\n");
  } else {
    out.push_str("  mixStr(String(value));\n");
  }
  out.push_str("  return h | 0;\n}\n");
}
