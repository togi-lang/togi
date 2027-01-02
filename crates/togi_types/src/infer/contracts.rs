use super::{
  BTreeMap,
  BuiltinBound,
  Checker,
  Db,
  DeclKey,
  Diagnostic,
  EffectRow,
  IssueAt,
  MISSING_EFFECTS_CODE,
  Package,
  SourceFile,
  TextRange,
  TextSize,
  Type,
  TypeData,
  TypeIssue,
  contract_impure_form,
  enum_variants,
  row_subset_decl,
  struct_fields,
  union_rows,
};

/// The diagnostic code for an unsupported `#[derive(Encode)]` /
/// `#[derive(Decode)]` field shape (ADR-0009): the derived codec
/// would otherwise silently pass the value through unchecked.
pub const UNSUPPORTED_DERIVE_CODE: &str = "togi/unsupported-derive";

/// The `#[derive(...)]` flags of the declaration `decl`, if it is a
/// `struct`/`enum` in the package.
pub(super) fn decl_derive_flags(
  db: &dyn Db,
  package: Package,
  decl: &DeclKey,
) -> Option<togi_hir::DeriveFlags> {
  // A bare-package nominal (`node_modules/<pkg>`): its derives ride
  // on the `@togi` tag's `#[derive(...)]`.
  if let Some(specifier) = decl.module.strip_prefix("node_modules/")
    && let Some(decl_tag) =
      crate::pkg_interface::bare_pkg_type_decl(db, package, specifier, &decl.name)
  {
    return Some(match decl_tag {
      crate::pkg_interface::BarePkgTypeDecl::Struct { derives, .. }
      | crate::pkg_interface::BarePkgTypeDecl::Enum { derives, .. } => derives,
    });
  }
  let file = togi_db::package_file(db, package, decl.module.clone())?;
  let tree = togi_hir::module_item_tree(db, file);
  tree.items.iter().find_map(|item| match item {
    togi_hir::Item::Struct(item) if item.name == decl.name => Some(item.derives),
    togi_hir::Item::Enum(item) if item.name == decl.name => Some(item.derives),
    _ => None,
  })
}

/// Whether a value of type `ty` is its own encoded form, whatever the
/// value is: scalars, literals, and arrays, tuples and records of them.
fn encodes_to_itself(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Never
    | TypeData::Bool
    | TypeData::Number
    | TypeData::Int
    | TypeData::BigInt
    | TypeData::Str
    | TypeData::Literal(_) => true,
    TypeData::Array(elem) => encodes_to_itself(elem),
    TypeData::Tuple(members) | TypeData::Union(members) => members.iter().all(encodes_to_itself),
    TypeData::Record { fields, .. } => fields.iter().all(|(_, field)| encodes_to_itself(field)),
    _ => false,
  }
}

/// Validates one field type for a derived `Encode`/`Decode` codec
/// (ADR-0009), appending a message per unsupported shape. `kind` is
/// `Encode` or `Decode`.
#[allow(
  clippy::too_many_arguments,
  reason = "the validation context threaded through the recursion"
)]
pub(super) fn validate_codec_ty(
  db: &dyn Db,
  package: Package,
  ty: &Type,
  kind: &str,
  owner: &str,
  depth: usize,
  out: &mut Vec<String>,
) {
  if depth > 64 {
    return;
  }
  let unsupported = |what: &str, out: &mut Vec<String>| {
    out.push(format!(
      "`{owner}` derives `{kind}` but its field type includes {what}, which cannot be encoded/decoded soundly"
    ));
  };
  match ty.data() {
    TypeData::Never
    | TypeData::Unit
    | TypeData::Bool
    | TypeData::Number
    | TypeData::Int
    | TypeData::BigInt
    | TypeData::Str
    | TypeData::Literal(_) => {},
    TypeData::Extern => unsupported("`Extern`", out),
    TypeData::Unknown => unsupported("`Unknown`", out),
    TypeData::Var(_) | TypeData::Promise(_) => unsupported(&format!("`{ty}`"), out),
    TypeData::Param { name, .. } => {
      out.push(format!(
        "`{owner}` derives `{kind}` but its field type includes the uninstantiated generic parameter `{name}`, which cannot be encoded/decoded soundly"
      ));
    },
    TypeData::Function { .. } => unsupported("a function type", out),
    TypeData::Array(elem) | TypeData::Set(elem) => {
      validate_codec_ty(db, package, elem, kind, owner, depth + 1, out);
    },
    TypeData::Map(key, value) => {
      if !matches!(key.data(), TypeData::Str) {
        out.push(format!(
          "`{owner}` derives `{kind}` but its `Map` key type `{key}` is not `String`, so the map cannot be encoded/decoded as a JSON object"
        ));
      }
      validate_codec_ty(db, package, value, kind, owner, depth + 1, out);
    },
    TypeData::Tuple(elems) =>
      for elem in elems {
        validate_codec_ty(db, package, elem, kind, owner, depth + 1, out);
      },
    TypeData::Record { fields, .. } =>
      for (_, field_ty) in fields {
        validate_codec_ty(db, package, field_ty, kind, owner, depth + 1, out);
      },
    TypeData::Union(members) => {
      for member in members {
        // An untagged union carries nothing that says which member's
        // encoder to run, so each member must encode to itself.
        if kind == "Encode" && !encodes_to_itself(member) {
          unsupported(
            &format!("the union member `{member}`, whose encoded form differs from its value"),
            out,
          );
        }
        validate_codec_ty(db, package, member, kind, owner, depth + 1, out);
      }
    },
    TypeData::Nominal { decl, args, .. } => {
      if decl.module == "core" && (decl.name == "Option" || decl.name == "Result") {
        for arg in args {
          validate_codec_ty(db, package, arg, kind, owner, depth + 1, out);
        }
      } else if decl.module == "core" {
        unsupported(&format!("`{ty}`"), out);
      } else {
        let derives = decl_derive_flags(db, package, decl).unwrap_or_default();
        let ok = if kind == "Encode" {
          derives.encode
        } else {
          derives.decode
        };
        if !ok {
          out.push(format!(
            "`{owner}` derives `{kind}` but its field type `{ty}` does not derive `{kind}`"
          ));
        }
        for arg in args {
          validate_codec_ty(db, package, arg, kind, owner, depth + 1, out);
        }
      }
    },
  }
}

/// Diagnostics for `#[derive(Encode)]` / `#[derive(Decode)]`
/// declarations whose field shapes the derived codec cannot encode
/// or decode soundly (ADR-0009), instead of silently passing values
/// through unchecked, and for `#[derive(Ord)]` declarations whose
/// field types do not satisfy `Ord`.
pub(super) fn derive_codec_diagnostics(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
) -> Vec<Diagnostic> {
  let with = togi_hir::module_item_tree_with_source_map(db, file);
  let mut diagnostics = Vec::new();
  for item in &tree.items {
    let (name, derives, field_tys): (String, togi_hir::DeriveFlags, Vec<Type>) = match item {
      togi_hir::Item::Struct(item) => {
        let fields = struct_fields(db, package, file, item.id);
        (
          item.name.clone(),
          item.derives,
          fields.fields.iter().map(|field| field.ty.clone()).collect(),
        )
      },
      togi_hir::Item::Enum(item) => {
        let variants = enum_variants(db, package, file, item.id);
        (
          item.name.clone(),
          item.derives,
          variants
            .variants
            .iter()
            .flat_map(|variant| {
              variant
                .fields
                .iter()
                .map(|field| field.ty.clone())
                .collect::<Vec<_>>()
            })
            .collect(),
        )
      },
      _ => continue,
    };
    if !derives.encode && !derives.decode && !derives.ord {
      continue;
    }
    let range = with
      .source_map
      .items
      .get(item.id().index())
      .and_then(|item_map| item_map.name)
      .unwrap_or_else(|| TextRange::empty(TextSize::from(0)));
    if derives.ord {
      // `#[derive(Ord)]` compares fields in order, so every field
      // type must itself satisfy `Ord` (a generic field type only
      // when the declaring item bounds its parameter `Ord`).
      let mut scanner = Checker::module_scan(db, package, file);
      let mut messages = Vec::new();
      for ty in &field_tys {
        if !scanner.satisfies_bound(ty, BuiltinBound::Ord) {
          messages.push(format!(
            "`{name}` derives `Ord` but its field type `{ty}` does not satisfy `Ord`"
          ));
        }
      }
      messages.sort();
      messages.dedup();
      for message in messages {
        diagnostics.push(Diagnostic::new(UNSUPPORTED_DERIVE_CODE, message, range));
      }
    }
    for kind in ["Encode", "Decode"] {
      let active = if kind == "Encode" {
        derives.encode
      } else {
        derives.decode
      };
      if !active {
        continue;
      }
      let mut messages = Vec::new();
      for ty in &field_tys {
        validate_codec_ty(db, package, ty, kind, &name, 0, &mut messages);
      }
      messages.sort();
      messages.dedup();
      for message in messages {
        diagnostics.push(Diagnostic::new(UNSUPPORTED_DERIVE_CODE, message, range));
      }
    }
  }
  diagnostics
}

impl Checker<'_> {
  /// Checks `#[requires(...)]` / `#[ensures(...)]` clauses (ADR-0029):
  /// each must be a pure `Bool` expression in the parameter scope, with
  /// `result` (the return type) additionally bound for `ensures`. The
  /// effect frame, pending-async set and deferred `?` checks are
  /// snapshotted and restored around each clause, so a contract's
  /// effects (reported as `togi/contract-effect`) never join the
  /// function's own row; type mismatches inside the clause still
  /// surface as ordinary issues at their expressions.
  pub(super) fn check_contracts(&mut self) {
    if self.body.requires.is_empty() && self.body.ensures.is_empty() {
      return;
    }
    let bool_ty = Type::bool_();
    let clauses: Vec<(&str, Vec<togi_hir::ContractClause>)> = vec![
      ("requires", self.body.requires.clone()),
      ("ensures", self.body.ensures.clone()),
    ];
    for (kind, clauses) in clauses {
      for clause in clauses {
        let frame_before = self.effect_frames.clone();
        let pending_before = self.pending_async.clone();
        let propagates_before = self.propagate_checks.len();
        let effect_uses_before = self.effect_uses.len();
        let impure_form = contract_impure_form(&self.body, clause.expr);
        if kind == "ensures" {
          let result_ty = self
            .return_stack
            .last()
            .cloned()
            .unwrap_or_else(Type::unknown);
          self
            .scopes
            .push(BTreeMap::from([("result".to_owned(), result_ty)]).into());
          let _ = self.infer(clause.expr, Some(&bool_ty));
          self.scopes.pop();
        } else {
          let _ = self.infer(clause.expr, Some(&bool_ty));
        }
        let frame_after = self.effect_frames.first().cloned().unwrap_or_default();
        let frame_before_head = frame_before.first().cloned().unwrap_or_default();
        let performed_effects = frame_after.effects.len() > frame_before_head.effects.len()
          || frame_after.vars.len() > frame_before_head.vars.len();
        let impure = impure_form
          || performed_effects
          || self.propagate_checks.len() > propagates_before
          || self.effect_uses.len() > effect_uses_before;
        self.effect_frames = frame_before;
        self.pending_async = pending_before;
        self.propagate_checks.truncate(propagates_before);
        if impure {
          let label = clause.name.as_ref().map_or_else(
            || format!("`#[{kind}]` contract"),
            |name| format!("`#[{kind}({name}: …)]` contract"),
          );
          self.issues.push(TypeIssue::new(
            "togi/contract-effect",
            format!("{label} must be pure: specifications may not perform effects"),
            IssueAt::Expr(clause.expr),
          ));
        }
      }
    }
  }

  /// Checks refinement predicates (ADR-0029): each `T where expr` on a
  /// parameter or the return type must be a pure `Bool` expression with
  /// `self` bound to the base type `T` (the signature type, which a
  /// refined annotation lowers to). Effects are snapshotted and
  /// restored around each predicate, exactly as for contracts.
  pub(super) fn check_refinements(&mut self) {
    if self.body.refinements.is_empty() {
      return;
    }
    let bool_ty = Type::bool_();
    for guard in self.body.refinements.clone() {
      let frame_before = self.effect_frames.clone();
      let pending_before = self.pending_async.clone();
      let propagates_before = self.propagate_checks.len();
      let effect_uses_before = self.effect_uses.len();
      let impure_form = contract_impure_form(&self.body, guard.expr);
      let self_ty = match guard.target {
        togi_hir::RefinementTarget::Param(index) => self
          .signature
          .params
          .get(index)
          .and_then(|param| param.ty.clone())
          .unwrap_or_else(Type::unknown),
        togi_hir::RefinementTarget::Return => self
          .return_stack
          .last()
          .cloned()
          .or_else(|| self.signature.return_type.clone())
          .unwrap_or_else(Type::unknown),
      };
      self
        .scopes
        .push(BTreeMap::from([("self".to_owned(), self_ty)]).into());
      let ty = self.infer(guard.expr, Some(&bool_ty));
      self.scopes.pop();
      let frame_after = self.effect_frames.first().cloned().unwrap_or_default();
      let frame_before_head = frame_before.first().cloned().unwrap_or_default();
      let performed_effects = frame_after.effects.len() > frame_before_head.effects.len()
        || frame_after.vars.len() > frame_before_head.vars.len();
      let impure = impure_form
        || performed_effects
        || self.propagate_checks.len() > propagates_before
        || self.effect_uses.len() > effect_uses_before;
      self.effect_frames = frame_before;
      self.pending_async = pending_before;
      self.propagate_checks.truncate(propagates_before);
      if impure {
        self.issues.push(TypeIssue::new(
          "togi/invalid-refinement",
          "refinement predicate must be pure: specifications may not perform effects",
          IssueAt::Expr(guard.expr),
        ));
      } else if !matches!(
        ty.data(),
        TypeData::Bool | TypeData::Unknown | TypeData::Extern | TypeData::Never | TypeData::Var(_)
      ) {
        self.issues.push(TypeIssue::new(
          "togi/invalid-refinement",
          format!("refinement predicate must be Bool, found {ty}"),
          IssueAt::Expr(guard.expr),
        ));
      }
    }
  }

  /// The export/declaration rule for one function's performed row
  /// (ADR-0007): an exported function must declare a non-empty row;
  /// any declared row must cover what the body performs. The fix is
  /// added by the rangeful diagnostics from the stored row.
  pub(super) fn check_declared_row(&mut self, performed: &EffectRow) {
    let name = self.signature.name.clone();
    // ADR-0032: a `#[test]` function is hermetic by default — even a
    // private one must declare the effects it performs, exactly like
    // an exported function; `#[test]` carries no exemption.
    let is_test = matches!(
      self.tree.items.get(self.item_id.index()),
      Some(togi_hir::Item::Function(item)) if item.is_test
    );
    match &self.signature.effects {
      None =>
        if self.signature.exported || is_test {
          let kind = if is_test {
            "test function"
          } else {
            "exported function"
          };
          self.issues.push(TypeIssue::new(
            MISSING_EFFECTS_CODE,
            format!(
              "{kind} `{name}` performs effects {} but does not declare them (write `with {}`)",
              performed.display(),
              performed.display()
            ),
            IssueAt::Item,
          ));
        },
      Some(declared) =>
        if !row_subset_decl(performed, declared) {
          let merged = union_rows(declared, performed);
          self.issues.push(TypeIssue::new(
            MISSING_EFFECTS_CODE,
            format!(
              "function `{name}` performs effects {} that its row does not declare (write `with {}`)",
              performed.display(),
              merged.display()
            ),
            IssueAt::Item,
          ));
        },
    }
  }
}
