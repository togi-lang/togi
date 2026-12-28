//! Extern values whose TypeScript type says less than the togi type
//! they flow into (see [`crate::shadow::InflowFault`]).

use std::ops::Range;

use rustc_hash::FxHashSet;
use togi_db::Diagnostic;
use togi_hir::{Expr, ExprId, Item};
use togi_types::{Type, TypeData};

use super::{Block, EXTERN_TYPE_ERROR_CODE, InteractionKind, ModuleChecker};
use crate::shadow::{Inflow, InflowAt, InflowFault, Member, ShadowDiagnostic};

/// The spellings of a value the shadow file knows no type for.
const HOLES: [&str; 3] = ["undefined as any)", ": any = undefined as any;", " as any)"];

/// Where a boundary's value stands in the shadow file.
pub(super) struct InflowSite<'a> {
  ctx: usize,
  value: ExprId,
  block_range: Range<usize>,
  block: &'a Block,
}

impl ModuleChecker<'_> {
  /// Every boundary whose value is in the shadow file, given the
  /// emitted `blocks` in interaction order.
  pub(super) fn boundary_inflows<'b>(
    &self,
    blocks: &'b [(Range<usize>, Block)],
  ) -> Vec<(InflowSite<'b>, Inflow)> {
    let mut compound_block = None;
    let mut out = Vec::new();
    for (index, (interaction, own_block)) in self.interactions.iter().zip(blocks).enumerate() {
      let (value, into, compound) = match &interaction.kind {
        InteractionKind::Boundary {
          value,
          ty,
          compound,
        } => (*value, ty.clone(), *compound),
        InteractionKind::If { .. } | InteractionKind::Seq { .. } => {
          compound_block = Some(own_block);
          continue;
        },
        _ => continue,
      };
      let ((block_range, block), at) = if compound {
        let Some(compound_block) = compound_block else {
          continue;
        };
        let togi_range = self.contexts[interaction.ctx].range(value);
        let spans = compound_block
          .1
          .spans
          .iter()
          .filter(|(_, _, range)| *range == togi_range)
          .map(|&(start, end, _)| (compound_block.0.start + start, compound_block.0.start + end))
          .collect();
        (compound_block, InflowAt::Expression(spans))
      } else {
        let probe = format!("__togi_bprobe_{index}");
        (own_block, InflowAt::Probe(probe))
      };
      let site = InflowSite {
        ctx: interaction.ctx,
        value,
        block_range: block_range.clone(),
        block,
      };
      // A detached spread boundary is emitted as `[...operand]`
      // (see `emit_boundary`), so the probe's type is an array of
      // the element type `into` names; a compound one is read at
      // the spread element in place, against the element type.
      let into = if !compound
        && matches!(
          self.contexts[interaction.ctx].body.exprs.get(value.index()),
          Some(Expr::Spread(_))
        ) {
        Type::array(into)
      } else {
        into
      };
      out.push((site, Inflow { at, into }));
    }
    out
  }

  /// Reports the inflow faults. An `any` that comes from the shadow
  /// file itself says nothing about the value: from a placeholder,
  /// from an import in `untyped`, or from an expression that already
  /// has an error.
  pub(super) fn inflow_diagnostics(
    &self,
    sites: &[InflowSite<'_>],
    faults: &[Option<(InflowFault, Type)>],
    raw: &[ShadowDiagnostic],
    untyped: &FxHashSet<String>,
  ) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (site, fault) in sites.iter().zip(faults) {
      let Some((fault, ty)) = fault else { continue };
      let block = site.block;
      let unknown_type = HOLES.iter().any(|hole| block.text.contains(hole))
        || block.imports_used.iter().any(|name| untyped.contains(name))
        || raw
          .iter()
          .any(|diagnostic| site.block_range.contains(&diagnostic.start));
      if *fault == InflowFault::Any && unknown_type {
        continue;
      }
      let message = match fault {
        InflowFault::Any => format!(
          "this value is `any` in TypeScript, or contains one, and `any` is `Unknown` in togi: \
           it cannot be used as `{ty}`. Take it as `Unknown`, then match on it or decode it \
           with `#[derive(Decode)]`"
        ),
        InflowFault::NotInt => format!(
          "this value is a TypeScript `number`, which may have a fraction: it cannot be used \
           as `{ty}`. Take it as `Number`, or check it with `Int::from(n)`"
        ),
      };
      out.push(Diagnostic::new(
        EXTERN_TYPE_ERROR_CODE,
        message,
        self.contexts[site.ctx].range(site.value),
      ));
    }
    out
  }

  /// The properties of a `struct` or `enum` of this package. A
  /// property whose type mentions a type parameter is left out.
  pub(super) fn declared_members(&self, ty: &Type) -> Vec<Member> {
    let TypeData::Nominal { decl, .. } = ty.data() else {
      return Vec::new();
    };
    let Some(file) = togi_db::package_file(self.db, self.package, decl.module.clone()) else {
      return Vec::new();
    };
    let tree = togi_hir::module_item_tree(self.db, file);
    let mut members = Vec::new();
    for item in &tree.items {
      match item {
        Item::Struct(item) if item.name == decl.name => {
          let fields = togi_types::struct_fields(self.db, self.package, file, item.id).fields;
          members.extend(fields.into_iter().filter_map(|field| {
            Some(Member {
              variant: None,
              key: field.name?,
              ty: field.ty,
            })
          }));
        },
        Item::Enum(item) if item.name == decl.name => {
          let declared = togi_types::enum_variants(self.db, self.package, file, item.id);
          for variant in declared.variants {
            members.extend(variant.fields.into_iter().map(|field| Member {
              variant: Some((declared.tag.clone(), variant.name.clone())),
              key: field.name.unwrap_or_else(|| "value".to_owned()),
              ty: field.ty,
            }));
          }
        },
        _ => {},
      }
    }
    members
  }
}
