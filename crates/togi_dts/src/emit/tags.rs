use togi_hir::Item;
use togi_types::Type;

use super::{
  Ctx,
  util::{bounded_generics_str, derives_prefix, param_name},
};

impl Ctx<'_> {
  /// The ADR-0028 `@togi` signature tag for an exported declaration
  /// item, in togi syntax (types render via their `Display`).
  pub(super) fn togi_tag(&self, item: &Item) -> Option<String> {
    match item {
      Item::Function(item) => {
        if item.is_test
          || !(item.is_exported_value(self.tree)
            || self.is_listed(&item.js_name())
            || self.is_listed(&item.name))
        {
          return None;
        }
        let signature = togi_types::item_signature(self.db, self.package, self.file, item.id);
        let inferred = togi_types::infer_body(self.db, self.package, self.file, item.id);
        // Receiver generics (with their merged bounds) first, then the
        // method's/function's own: the tag's `<…>` is the one list an
        // importer splits back into those two groups by the receiver
        // type's own declaration.
        let mut generics: Vec<String> = Vec::new();
        let mut generic_bounds: Vec<Vec<togi_hir::BuiltinBound>> = Vec::new();
        for (index, name) in signature.type_generic_params.iter().enumerate() {
          if !generics.contains(name) {
            generics.push(name.clone());
            generic_bounds.push(
              signature
                .type_generic_bounds
                .get(index)
                .cloned()
                .unwrap_or_default(),
            );
          }
        }
        for (index, name) in signature.generic_params.iter().enumerate() {
          if !generics.contains(name) {
            generics.push(name.clone());
            generic_bounds.push(
              signature
                .generic_bounds
                .get(index)
                .cloned()
                .unwrap_or_default(),
            );
          }
        }
        let mut params: Vec<String> = signature
          .params
          .iter()
          .enumerate()
          .map(|(index, param)| {
            let ty = param
              .ty
              .clone()
              .or_else(|| inferred.param_types.get(index).cloned())
              .unwrap_or_else(Type::unknown);
            format!("{}: {ty}", param_name(&param.name, index))
          })
          .collect();
        // The bound-evidence parameters the TS declaration carries
        // (`$eq_T: (a: T, b: T) => boolean`, …), in togi spelling and
        // in the declaration's order/naming, so the tag projects to
        // the declaration (ADR-0028 trust) and an importer can tell
        // evidence apart from written parameters.
        params.extend(self.tag_evidence_params(signature));
        let ret = signature
          .return_type
          .clone()
          .or_else(|| togi_types::fn_return_type(self.db, self.package, self.file, item.id))
          .or_else(|| inferred.return_type.clone())
          .unwrap_or_else(Type::unknown);
        let row = togi_types::fn_effect_row(self.db, self.package, self.file, item.id);
        let with = if row.is_empty() {
          String::new()
        } else {
          format!(" with {}", row.display())
        };
        let generics = bounded_generics_str(&generics, &generic_bounds);
        let retention =
          togi_types::retention::interface_attribute(self.db, self.package, self.file, item.id)
            .map_or_else(String::new, |attribute| format!("{attribute} "));
        Some(format!(
          "{retention}fn {}{generics}({}) -> {ret}{with}",
          item.name,
          params.join(", ")
        ))
      },
      Item::Struct(item) if self.type_exported(item.exported, &item.name) =>
        Some(self.togi_tag_struct(item)),
      Item::Enum(item) if self.type_exported(item.exported, &item.name) =>
        Some(self.togi_tag_enum(item)),
      Item::TypeAlias(item) if self.type_exported(item.exported, &item.name) => {
        let target = togi_types::type_alias_target(self.db, self.package, self.file, item.id);
        let ty = target.ty.unwrap_or_else(Type::unknown);
        let generics = bounded_generics_str(&item.generic_params, &item.generic_bounds);
        Some(format!("type {}{generics} = {ty}", item.name))
      },
      Item::Effect(item) if self.type_exported(item.exported, &item.name) =>
        Some(self.togi_tag_effect(item)),
      _ => None,
    }
  }

  /// The tag's bound-evidence parameters for `signature`, mirroring
  /// `render::bound_param_texts` naming/order in togi spelling:
  /// receiver generics first, then the function's own, one per
  /// `(parameter, bound)` pair, deduplicated.
  fn tag_evidence_params(&self, signature: &togi_types::FnSignature) -> Vec<String> {
    let mut taken: std::collections::BTreeSet<String> = self.all_user_names.clone();
    let mut seen: std::collections::BTreeSet<(String, &'static str)> =
      std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for (names, all_bounds) in [
      (
        &signature.type_generic_params,
        &signature.type_generic_bounds,
      ),
      (&signature.generic_params, &signature.generic_bounds),
    ] {
      for (index, generic) in names.iter().enumerate() {
        let Some(bounds) = all_bounds.get(index) else {
          continue;
        };
        for bound in bounds {
          if !seen.insert((generic.clone(), bound.as_str())) {
            continue;
          }
          let base = format!("${}_{generic}", bound.as_str().to_ascii_lowercase());
          let mut candidate = base.clone();
          let mut suffix = 2_u32;
          while taken.contains(&candidate) {
            candidate = format!("{base}${suffix}");
            suffix += 1;
          }
          taken.insert(candidate.clone());
          let evidence_ty = match bound {
            togi_hir::BuiltinBound::Eq => format!("fn({generic}, {generic}) -> Bool"),
            togi_hir::BuiltinBound::Ord => format!("fn({generic}, {generic}) -> Int"),
            togi_hir::BuiltinBound::Hash => format!("fn({generic}) -> Int"),
            togi_hir::BuiltinBound::Inspect => format!("fn({generic}) -> String"),
          };
          out.push(format!("{candidate}: {evidence_ty}"));
        }
      }
    }
    out
  }

  fn togi_tag_struct(&self, item: &togi_hir::StructItem) -> String {
    let fields = togi_types::struct_fields(self.db, self.package, self.file, item.id);
    let body = if fields.fields.len() == 1 && fields.fields[0].name.is_none() {
      // Newtype: `UserId(String)`, no space before the parens.
      let generics = bounded_generics_str(&item.generic_params, &item.generic_bounds);
      return format!(
        "{}struct {}{generics}({})",
        derives_prefix(item.derives),
        item.name,
        fields.fields[0].ty
      );
    } else if fields.fields.is_empty() {
      "{}".to_owned()
    } else {
      let members: Vec<String> = fields
        .fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
          let name = field
            .name
            .clone()
            .unwrap_or_else(|| format!("field{index}"));
          format!("{name}: {}", field.ty)
        })
        .collect();
      format!("{{ {} }}", members.join(", "))
    };
    let generics = bounded_generics_str(&item.generic_params, &item.generic_bounds);
    format!(
      "{}struct {}{generics} {body}",
      derives_prefix(item.derives),
      item.name
    )
  }

  fn togi_tag_enum(&self, item: &togi_hir::EnumItem) -> String {
    let variants = togi_types::enum_variants(self.db, self.package, self.file, item.id);
    let members: Vec<String> = variants
      .variants
      .iter()
      .map(|variant| {
        if variant.fields.is_empty() {
          variant.name.clone()
        } else if variant.fields.iter().all(|field| field.name.is_none()) {
          let tys: Vec<String> = variant
            .fields
            .iter()
            .map(|field| field.ty.to_string())
            .collect();
          format!("{}({})", variant.name, tys.join(", "))
        } else {
          let parts: Vec<String> = variant
            .fields
            .iter()
            .map(|field| {
              field.name.as_ref().map_or_else(
                || field.ty.to_string(),
                |name| format!("{name}: {}", field.ty),
              )
            })
            .collect();
          format!("{} {{ {} }}", variant.name, parts.join(", "))
        }
      })
      .collect();
    let tag_attr = if variants.tag.is_empty() || variants.tag == "type" {
      String::new()
    } else {
      format!("#[tag('{}')] ", variants.tag.replace('\'', "\\'"))
    };
    let generics = bounded_generics_str(&item.generic_params, &item.generic_bounds);
    format!(
      "{}{tag_attr}enum {}{generics} {{ {} }}",
      derives_prefix(item.derives),
      item.name,
      members.join(", ")
    )
  }

  fn togi_tag_effect(&self, item: &togi_hir::EffectItem) -> String {
    let decl = togi_types::effect_decl(self.db, self.package, self.file, item.id);
    let ops: Vec<String> = decl
      .operations
      .iter()
      .enumerate()
      .map(|(op_index, operation)| {
        let hir_op = item.operations.get(op_index);
        let params: Vec<String> = operation
          .params
          .iter()
          .enumerate()
          .map(|(index, ty)| {
            let name = hir_op.and_then(|op| op.params.get(index)).map_or_else(
              || format!("arg{index}"),
              |param| param_name(&param.name, index),
            );
            format!("{name}: {ty}")
          })
          .collect();
        // Audit #58/M-H: a `ctl` operation must keep its kind in
        // the tag, not degrade to a plain `fn`. ADR-0016: a declared
        // native row (`with Async`) rides in the tag too, so the row
        // round-trips across packages.
        let with = if operation.effects.is_empty() {
          String::new()
        } else {
          format!(" with {}", operation.effects.display())
        };
        format!(
          "{} {}({}) -> {}{with}",
          if operation.ctl { "ctl" } else { "fn" },
          operation.name,
          params.join(", "),
          operation.ret
        )
      })
      .collect();
    let generics = bounded_generics_str(&item.generic_params, &item.generic_bounds);
    let body = if ops.is_empty() {
      "{}".to_owned()
    } else {
      format!("{{ {} }}", ops.join(", "))
    };
    format!("effect {}{generics} {body}", item.name)
  }
}
