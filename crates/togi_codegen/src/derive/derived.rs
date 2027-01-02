use std::{collections::BTreeSet, fmt::Write as _};

use togi_db::{Db, Package, SourceFile};
use togi_hir::{self, Item};

use crate::{
  derive::{
    HelperImports,
    decode::{InvariantCtx, decode_expr, decode_invariant_guards, invariant_temp_name},
    default_hash::{emit_enum_default, emit_enum_hash, emit_struct_default, emit_struct_hash},
    encode::encode_expr,
    eq_helper::{emit_enum_eq, emit_struct_eq},
    inspect::inspect_expr,
    js_key,
    js_prop,
    js_sq,
    ord_helper::{emit_enum_ord, emit_struct_ord},
  },
  scope::{collect_user_names, final_module_scope},
};

/// The synthesized `Type$encode` / `Type$decode` / `Type$inspect` /
/// `Type$default` / `Type$hash` / `Type$eq` / `Type$cmp` functions for every type this module
/// declares with those derives (ADR-0009), plus the cross-module
/// imports they need. Static
/// nested-`None` depths the generated decode code references are
/// recorded in `none_levels` (the caller emits their cached
/// constants, see `Emitter::none_symbol_expr`).
#[allow(
  clippy::too_many_lines,
  reason = "one dispatch arm per derived kind over struct/enum items"
)]
pub fn derived_functions(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
  none_prefix: &str,
  none_levels: &mut BTreeSet<usize>,
  imports: HelperImports,
) -> (String, HelperImports) {
  let mut ctx = Derived {
    db,
    package,
    current: file.path(db).to_owned(),
    imports,
    none_prefix,
    none_levels,
  };
  let listed = listed_exports(tree);
  let all_user_names = collect_user_names(db, file, tree);
  let inv_ctx = InvariantCtx::new(
    package,
    file.path(db).to_owned(),
    all_user_names.clone(),
    final_module_scope(db, package, file, tree, &all_user_names),
  );
  let mut out = String::new();
  for item in &tree.items {
    let (name, exported, derives) = match item {
      Item::Struct(item) => (&item.name, item.exported, item.derives),
      Item::Enum(item) => (&item.name, item.exported, item.derives),
      _ => continue,
    };
    if !(derives.encode
      || derives.decode
      || derives.inspect
      || derives.default
      || derives.hash
      || derives.eq
      || derives.ord)
    {
      continue;
    }
    let exported = exported || listed.contains(name.as_str());
    let prefix = if exported { "export " } else { "" };
    // `$eq`/`$hash`/`$cmp`/`$inspect` helpers are always exported,
    // even for an unexported type: another module may reference them
    // for a value whose type it never names (e.g. `make() == make()`
    // or interpolating `make()` for a private type leaked through an
    // exported function's return type), and the import must link.
    // `$eq` (like `$hash` and the other derived helpers) now has a
    // `.d.ts` declaration for exported types; for an unexported type
    // the JS export alone lets another module's import link.
    match item {
      Item::Struct(struct_item) => {
        let fields = togi_types::struct_fields(db, package, file, struct_item.id).fields;
        if derives.encode {
          ctx.struct_encode(&mut out, name, prefix, &fields);
        }
        if derives.decode {
          ctx.struct_decode(
            &mut out,
            name,
            prefix,
            &fields,
            &struct_item.invariants,
            &inv_ctx,
          );
        }
        if derives.inspect {
          ctx.struct_inspect(&mut out, name, "export ", &fields);
        }
        if derives.default {
          emit_struct_default(
            db,
            package,
            name,
            prefix,
            &fields,
            &ctx.current.clone(),
            &mut ctx.imports,
            &mut out,
            &struct_item.invariants,
            &inv_ctx,
          );
        }
        if derives.hash {
          emit_struct_hash(
            db,
            package,
            name,
            "export ",
            &fields,
            &ctx.current.clone(),
            &mut ctx.imports,
            &mut out,
          );
        }
        if derives.eq {
          emit_struct_eq(
            db,
            package,
            name,
            "export ",
            &fields,
            &struct_item.generic_params,
            &ctx.current.clone(),
            &mut ctx.imports,
            &mut out,
          );
        }
        if derives.ord {
          emit_struct_ord(
            db,
            package,
            name,
            "export ",
            &fields,
            &struct_item.generic_params,
            &ctx.current.clone(),
            &mut ctx.imports,
            &mut out,
          );
        }
      },
      Item::Enum(enum_item) => {
        let variants = togi_types::enum_variants(db, package, file, enum_item.id).variants;
        if derives.encode {
          ctx.enum_encode(&mut out, name, prefix, &enum_item.tag, &variants);
        }
        if derives.decode {
          ctx.enum_decode(&mut out, name, prefix, &enum_item.tag, &variants);
        }
        if derives.inspect {
          ctx.enum_inspect(&mut out, name, "export ", &enum_item.tag, &variants);
        }
        if derives.default {
          emit_enum_default(
            db,
            package,
            name,
            prefix,
            &enum_item.tag,
            &variants,
            &ctx.current.clone(),
            &mut ctx.imports,
            &mut out,
          );
        }
        if derives.hash {
          emit_enum_hash(
            db,
            package,
            name,
            "export ",
            &enum_item.tag,
            &variants,
            &ctx.current.clone(),
            &mut ctx.imports,
            &mut out,
          );
        }
        if derives.eq {
          emit_enum_eq(
            db,
            package,
            name,
            "export ",
            &enum_item.tag,
            &variants,
            &enum_item.generic_params,
            &ctx.current.clone(),
            &mut ctx.imports,
            &mut out,
          );
        }
        if derives.ord {
          emit_enum_ord(
            db,
            package,
            name,
            "export ",
            &enum_item.tag,
            &variants,
            &enum_item.generic_params,
            &ctx.current.clone(),
            &mut ctx.imports,
            &mut out,
          );
        }
      },
      _ => {},
    }
  }
  let imports = std::mem::take(&mut ctx.imports);
  (out, imports)
}

/// Reserves the JS names of this module's own derived helpers
/// (`Type$eq`, `Type$hash`, …) in `imports`, so a same-named helper
/// imported from another module is aliased instead of colliding
/// with the local declaration. Called before the module body lowers,
/// so imports encountered there already skip the local names.
pub fn reserve_local_derived_names(tree: &togi_hir::ModuleItemTree, imports: &mut HelperImports) {
  for item in &tree.items {
    let (name, derives) = match item {
      Item::Struct(item) => (&item.name, item.derives),
      Item::Enum(item) => (&item.name, item.derives),
      _ => continue,
    };
    for (kind, derives_kind) in [
      ("encode", derives.encode),
      ("decode", derives.decode),
      ("inspect", derives.inspect),
      ("default", derives.default),
      ("hash", derives.hash),
      ("eq", derives.eq),
      ("cmp", derives.ord),
    ] {
      if derives_kind {
        imports.reserve(&format!("{name}${kind}"));
      }
    }
  }
}

/// Names a local `export { … }` specifier lists.
fn listed_exports(tree: &togi_hir::ModuleItemTree) -> BTreeSet<String> {
  tree
    .items
    .iter()
    .filter_map(|item| match item {
      Item::ExportNamed(item) if item.source.is_none() => Some(
        item
          .specifiers
          .iter()
          .map(|s| s.name.clone())
          .collect::<Vec<_>>(),
      ),
      _ => None,
    })
    .flatten()
    .collect()
}

/// Generation context shared by the per-derive generators.
struct Derived<'a> {
  db: &'a dyn Db,
  package: Package,
  current: String,
  imports: HelperImports,
  none_prefix: &'a str,
  none_levels: &'a mut BTreeSet<usize>,
}

impl Derived<'_> {
  fn struct_encode(
    &mut self,
    out: &mut String,
    name: &str,
    prefix: &str,
    fields: &[togi_types::FieldSig],
  ) {
    let _ = writeln!(out, "{prefix}function {name}$encode(value) {{");
    if fields.len() == 1 && fields[0].name.is_none() {
      let code = encode_expr(
        self.db,
        self.package,
        &fields[0].ty,
        "value",
        &self.current,
        &mut self.imports,
      );
      let _ = writeln!(out, "  return {code};");
    } else {
      let entries: Vec<String> = fields
        .iter()
        .map(|field| {
          let key = field.name.clone().unwrap_or_default();
          let code = encode_expr(
            self.db,
            self.package,
            &field.ty,
            &js_prop("value", &key),
            &self.current,
            &mut self.imports,
          );
          format!("{}: {code}", js_key(&key))
        })
        .collect();
      let _ = writeln!(out, "  return {{ {} }};", entries.join(", "));
    }
    out.push_str("}\n");
  }

  fn enum_encode(
    &mut self,
    out: &mut String,
    name: &str,
    prefix: &str,
    tag: &str,
    variants: &[togi_types::VariantSig],
  ) {
    let _ = writeln!(out, "{prefix}function {name}$encode(value) {{");
    let with_fields = variants.iter().any(|v| !v.fields.is_empty());
    if with_fields {
      out.push_str("  if (typeof value === 'string') {\n    return value;\n  }\n");
      let _ = writeln!(out, "  switch ({}) {{", js_prop("value", tag));
      for variant in variants {
        if variant.fields.is_empty() {
          continue;
        }
        let _ = writeln!(out, "    case {}:", js_sq(&variant.name));
        let entries: Vec<String> = variant
          .fields
          .iter()
          .map(|field| {
            let key = field.name.clone().unwrap_or_else(|| "value".to_owned());
            let code = encode_expr(
              self.db,
              self.package,
              &field.ty,
              &js_prop("value", &key),
              &self.current,
              &mut self.imports,
            );
            format!("{}: {code}", js_key(&key))
          })
          .collect();
        let _ = writeln!(
          out,
          "      return {{ {}: {}, {} }};",
          js_key(tag),
          js_sq(&variant.name),
          entries.join(", ")
        );
      }
      out.push_str("    default:\n      return value;\n  }\n");
    } else {
      out.push_str("  return value;\n");
    }
    out.push_str("}\n");
  }

  fn struct_decode(
    &mut self,
    out: &mut String,
    name: &str,
    prefix: &str,
    fields: &[togi_types::FieldSig],
    invariants: &[String],
    inv_ctx: &InvariantCtx,
  ) {
    let _ = writeln!(out, "{prefix}function {name}$decode(raw) {{");
    let is_newtype = fields.len() == 1 && fields[0].name.is_none();
    if !is_newtype {
      let _ = writeln!(
        out,
        "  if (typeof raw !== 'object' || raw === null) {{\n    return {{ ok: false, error: {} }};\n  }}",
        js_sq(&format!("expected {name}"))
      );
    }
    if is_newtype {
      let code = decode_expr(
        self.db,
        self.package,
        &fields[0].ty,
        "raw",
        name,
        &self.current,
        &mut self.imports,
        self.none_prefix,
        self.none_levels,
      );
      let _ = writeln!(out, "  const _d0 = {code};");
      out.push_str("  if (!_d0.ok) {\n    return _d0;\n  }\n");
      if invariants.is_empty() {
        out.push_str("  return { ok: true, value: _d0.value };\n");
      } else {
        let temp = invariant_temp_name(invariants);
        let _ = writeln!(out, "  const {temp} = _d0.value;");
        out.push_str(&decode_invariant_guards(
          name, invariants, &temp, inv_ctx, "  ", is_newtype,
        ));
        let _ = writeln!(out, "  return {{ ok: true, value: {temp} }};");
      }
    } else if fields.is_empty() {
      if invariants.is_empty() {
        out.push_str("  return { ok: true, value: raw };\n");
      } else {
        let temp = invariant_temp_name(invariants);
        let _ = writeln!(out, "  const {temp} = raw;");
        out.push_str(&decode_invariant_guards(
          name, invariants, &temp, inv_ctx, "  ", is_newtype,
        ));
        let _ = writeln!(out, "  return {{ ok: true, value: {temp} }};");
      }
    } else {
      let mut values = Vec::new();
      for (index, field) in fields.iter().enumerate() {
        let key = field.name.clone().unwrap_or_default();
        let code = decode_expr(
          self.db,
          self.package,
          &field.ty,
          &js_prop("raw", &key),
          &format!("{name}.{key}"),
          &self.current,
          &mut self.imports,
          self.none_prefix,
          self.none_levels,
        );
        let _ = writeln!(out, "  const _d{index} = {code};");
        let _ = writeln!(out, "  if (!_d{index}.ok) {{\n    return _d{index};\n  }}");
        values.push(format!("{}: _d{index}.value", js_key(&key)));
      }
      if invariants.is_empty() {
        let _ = writeln!(
          out,
          "  return {{ ok: true, value: {{ {} }} }};",
          values.join(", ")
        );
      } else {
        let temp = invariant_temp_name(invariants);
        let _ = writeln!(out, "  const {temp} = {{ {} }};", values.join(", "));
        out.push_str(&decode_invariant_guards(
          name, invariants, &temp, inv_ctx, "  ", is_newtype,
        ));
        let _ = writeln!(out, "  return {{ ok: true, value: {temp} }};");
      }
    }
    out.push_str("}\n");
  }

  fn enum_decode(
    &mut self,
    out: &mut String,
    name: &str,
    prefix: &str,
    tag: &str,
    variants: &[togi_types::VariantSig],
  ) {
    let _ = writeln!(out, "{prefix}function {name}$decode(raw) {{");
    let fieldless: Vec<&togi_types::VariantSig> =
      variants.iter().filter(|v| v.fields.is_empty()).collect();
    if !fieldless.is_empty() {
      out.push_str("  if (typeof raw === 'string') {\n");
      for variant in &fieldless {
        let _ = writeln!(
          out,
          "    if (raw === {}) {{\n      return {{ ok: true, value: raw }};\n    }}",
          js_sq(&variant.name)
        );
      }
      let _ = writeln!(
        out,
        "    return {{ ok: false, error: {} }};\n  }}",
        js_sq(&format!("expected {name}"))
      );
    }
    let _ = writeln!(
      out,
      "  if (typeof raw !== 'object' || raw === null) {{\n    return {{ ok: false, error: {} }};\n  }}",
      js_sq(&format!("expected {name}"))
    );
    for variant in variants {
      if variant.fields.is_empty() {
        continue;
      }
      let _ = writeln!(
        out,
        "  if ({} === {}) {{",
        js_prop("raw", tag),
        js_sq(&variant.name)
      );
      let mut values = vec![format!("{}: {}", js_key(tag), js_sq(&variant.name))];
      for (index, field) in variant.fields.iter().enumerate() {
        let key = field.name.clone().unwrap_or_else(|| "value".to_owned());
        let code = decode_expr(
          self.db,
          self.package,
          &field.ty,
          &js_prop("raw", &key),
          &format!("{name}.{}.{}", variant.name, key),
          &self.current,
          &mut self.imports,
          self.none_prefix,
          self.none_levels,
        );
        let _ = writeln!(out, "    const _d{index} = {code};");
        let _ = writeln!(
          out,
          "    if (!_d{index}.ok) {{\n      return _d{index};\n    }}"
        );
        values.push(format!("{}: _d{index}.value", js_key(&key)));
      }
      let _ = writeln!(
        out,
        "    return {{ ok: true, value: {{ {} }} }};",
        values.join(", ")
      );
      out.push_str("  }\n");
    }
    let _ = writeln!(
      out,
      "  return {{ ok: false, error: {} }};",
      js_sq(&format!("expected {name}"))
    );
    out.push_str("}\n");
  }

  fn struct_inspect(
    &mut self,
    out: &mut String,
    name: &str,
    prefix: &str,
    fields: &[togi_types::FieldSig],
  ) {
    let _ = writeln!(out, "{prefix}function {name}$inspect(value) {{");
    if fields.len() == 1 && fields[0].name.is_none() {
      let code = inspect_expr(
        self.db,
        self.package,
        &fields[0].ty,
        "value",
        &self.current,
        &mut self.imports,
      );
      let _ = writeln!(out, "  return {code};");
    } else if fields.is_empty() {
      let _ = writeln!(out, "  return {};", js_sq(&format!("{name} {{}}")));
    } else {
      let mut out_expr = format!("{} + ' {{ '", js_sq(name));
      for (index, field) in fields.iter().enumerate() {
        let key = field.name.clone().unwrap_or_default();
        if index > 0 {
          out_expr.push_str(" + ', '");
        }
        let _ = write!(
          out_expr,
          " + {} + ': ' + {}",
          js_sq(&key),
          inspect_expr(
            self.db,
            self.package,
            &field.ty,
            &js_prop("value", &key),
            &self.current,
            &mut self.imports
          )
        );
      }
      out_expr.push_str(" + ' }'");
      let _ = writeln!(out, "  return {out_expr};");
    }
    out.push_str("}\n");
  }

  fn enum_inspect(
    &mut self,
    out: &mut String,
    name: &str,
    prefix: &str,
    tag: &str,
    variants: &[togi_types::VariantSig],
  ) {
    let _ = writeln!(out, "{prefix}function {name}$inspect(value) {{");
    let with_fields = variants.iter().any(|v| !v.fields.is_empty());
    if with_fields {
      out.push_str("  if (typeof value === 'string') {\n    return value;\n  }\n");
      let _ = writeln!(out, "  switch ({}) {{", js_prop("value", tag));
      for variant in variants {
        if variant.fields.is_empty() {
          continue;
        }
        let _ = writeln!(out, "    case {}:", js_sq(&variant.name));
        if variant.fields.len() == 1 && variant.fields[0].name.is_none() {
          let _ = writeln!(
            out,
            "      return {} + '(' + {} + ')';",
            js_sq(&variant.name),
            inspect_expr(
              self.db,
              self.package,
              &variant.fields[0].ty,
              "value.value",
              &self.current,
              &mut self.imports
            )
          );
        } else {
          let mut expr = format!("{} + ' {{ '", js_sq(&variant.name));
          for (index, field) in variant.fields.iter().enumerate() {
            let key = field.name.clone().unwrap_or_else(|| "value".to_owned());
            if index > 0 {
              expr.push_str(" + ', '");
            }
            let _ = write!(
              expr,
              " + {} + ': ' + {}",
              js_sq(&key),
              inspect_expr(
                self.db,
                self.package,
                &field.ty,
                &js_prop("value", &key),
                &self.current,
                &mut self.imports
              )
            );
          }
          expr.push_str(" + ' }'");
          let _ = writeln!(out, "      return {expr};");
        }
      }
      out.push_str("    default:\n      return String(value);\n  }\n");
    } else {
      out.push_str("  return String(value);\n");
    }
    out.push_str("}\n");
  }
}
