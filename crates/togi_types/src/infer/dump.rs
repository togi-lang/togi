use std::fmt::Write as _;

use super::{
  BindingType,
  Db,
  Item,
  Package,
  SourceFile,
  Type,
  effect_decl,
  enum_variants,
  infer_body,
  item_signature,
  struct_fields,
};

/// A deterministic `--types` dump of a module: every function signature
/// (with inferred returns for private functions), every `let` binding
/// type, and the lowered `struct`/`enum`/`type` declarations.
pub fn dump_types(db: &dyn Db, package: Package, file: SourceFile) -> String {
  let tree = togi_hir::module_item_tree(db, file);
  let mut out = String::new();
  for item in &tree.items {
    match item {
      Item::Function(fn_item) => dump_fn(&mut out, db, package, file, fn_item),
      Item::TopLevel(top) => {
        let inferred = infer_body(db, package, file, top.id);
        dump_bindings(&mut out, &inferred.bindings, "");
      },
      Item::ExportDefault(default_item) => {
        let inferred = infer_body(db, package, file, default_item.id);
        dump_bindings(&mut out, &inferred.bindings, "");
      },
      Item::Struct(struct_item) => dump_struct(&mut out, db, package, file, struct_item),
      Item::Enum(enum_item) => dump_enum(&mut out, db, package, file, enum_item),
      Item::TypeAlias(alias_item) => {
        let target = crate::signatures::type_alias_target(db, package, file, alias_item.id);
        let generics = dump_generics(&target.generic_params);
        let ty = target.ty.unwrap_or_else(Type::unknown);
        let _ = writeln!(out, "type {}{generics} = {ty}", alias_item.name);
      },
      Item::Effect(effect_item) => {
        let decl = effect_decl(db, package, file, effect_item.id);
        let generics = dump_generics(&decl.generic_params);
        let _ = writeln!(out, "effect {}{generics} {{", effect_item.name);
        for operation in &decl.operations {
          let kind = if operation.ctl { "ctl" } else { "fn" };
          let params: Vec<String> = operation.params.iter().map(ToString::to_string).collect();
          let _ = writeln!(
            out,
            "  {kind} {}({}) -> {}",
            operation.name,
            params.join(", "),
            operation.ret
          );
        }
        out.push_str("}\n");
      },
      Item::EffectAlias(alias_item) => {
        let generics = dump_generics(&alias_item.generic_params);
        let text = alias_item
          .effects
          .iter()
          .map(|term| term.name.clone())
          .collect::<Vec<_>>()
          .join(" + ");
        let _ = writeln!(out, "effect {}{generics} = {text}", alias_item.name);
      },
      _ => {},
    }
  }
  out
}

pub(super) fn dump_generics(names: &[String]) -> String {
  if names.is_empty() {
    String::new()
  } else {
    format!("<{}>", names.join(", "))
  }
}

pub(super) fn dump_bindings(out: &mut String, bindings: &[BindingType], indent: &str) {
  for binding in bindings {
    let _ = writeln!(out, "{indent}let {}: {}", binding.name, binding.ty);
  }
}

pub(super) fn dump_fn(
  out: &mut String,
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  fn_item: &togi_hir::FnItem,
) {
  let sig = item_signature(db, package, file, fn_item.id);
  let inferred = infer_body(db, package, file, fn_item.id);
  let ret = sig
    .return_type
    .clone()
    .or_else(|| inferred.return_type.clone())
    .unwrap_or_else(Type::unknown);
  let generics = dump_generics(&sig.generic_params);
  let params: Vec<String> = sig
    .params
    .iter()
    .map(|param| {
      let display = param.pattern_text.as_deref().unwrap_or(&param.name);
      param
        .ty
        .as_ref()
        .map_or_else(|| display.to_owned(), |ty| format!("{display}: {ty}"))
    })
    .collect();
  let display = sig.receiver_type_name.as_ref().map_or_else(
    || fn_item.name.clone(),
    |type_name| format!("{type_name}::{}", fn_item.name),
  );
  let row = sig
    .effects
    .clone()
    .or_else(|| inferred.effect_row.clone())
    .unwrap_or_default();
  let row_text = if row.is_empty() {
    String::new()
  } else {
    format!(" with {}", row.display())
  };
  let _ = writeln!(
    out,
    "fn {display}{generics}({}) -> {ret}{row_text}",
    params.join(", ")
  );
  dump_bindings(out, &inferred.bindings, "  ");
}

pub(super) fn dump_struct(
  out: &mut String,
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  struct_item: &togi_hir::StructItem,
) {
  let fields = struct_fields(db, package, file, struct_item.id);
  let generics = dump_generics(&fields.generic_params);
  let parts: Vec<String> = fields.fields.iter().map(dump_field).collect();
  let _ = writeln!(
    out,
    "struct {}{generics}({})",
    struct_item.name,
    parts.join(", ")
  );
}

pub(super) fn dump_enum(
  out: &mut String,
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  enum_item: &togi_hir::EnumItem,
) {
  let enums = enum_variants(db, package, file, enum_item.id);
  let generics = dump_generics(&enums.generic_params);
  let _ = writeln!(out, "enum {}{generics} {{", enum_item.name);
  for variant in &enums.variants {
    if variant.fields.is_empty() {
      let _ = writeln!(out, "  {},", variant.name);
    } else {
      let parts: Vec<String> = variant.fields.iter().map(dump_field).collect();
      let _ = writeln!(out, "  {}({}),", variant.name, parts.join(", "));
    }
  }
  out.push_str("}\n");
}

pub(super) fn dump_field(field: &crate::signatures::FieldSig) -> String {
  field.name.as_ref().map_or_else(
    || format!("{}", field.ty),
    |name| format!("{name}: {}", field.ty),
  )
}
