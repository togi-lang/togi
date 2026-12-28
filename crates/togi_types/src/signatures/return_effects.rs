//! Return-type effect variables (ADR-0007): a function type the
//! signature *produces* (not one it merely takes as a callback
//! parameter) must name every effect variable the signature
//! declares, somewhere in its subtree. `fn pick<e1, e2>(f:
//! fn(Int) -> Int with e1, g: fn(Int) -> Int with e2) -> fn(Int)
//! -> Int with e1` returns `f` as a plain function when `e1` is
//! pure, but the variant the caller selects is the join of the
//! whole signature: with a `ctl` `g` the call needs a generator
//! to extract the value the type calls plain. The same leak
//! hits a produced function type naming no variable at all
//! (`fn first<e>(p: fn(Int) -> Int, f: fn(Int) -> Int with e) ->
//! fn(Int) -> Int = p`, an `Array<fn(Int) -> Int>` element, a
//! concrete `with Ask` return beside `e`): the caller reads the
//! produced function at the named convention while the enclosing
//! variant is built for the join. Two positions are exempt,
//! because no produced function's convention depends on the
//! variables there: a function type inside another function
//! type's parameters (a callback the caller supplies later,
//! typed at the call site), and a pure record field beside an
//! effectful one (`{ pure: fn() -> Int, run: fn(Int) -> Int
//! with e }` — the field's closure is plain in every variant,
//! and a value performing `e` cannot be stored in it).

use std::collections::BTreeSet;

use togi_db::RETURN_EFFECT_VAR_CODE;

use super::{EffectRow, EffectVar, IssueAt, ParamSig, Type, TypeData, TypeIssue};

/// One declared effect parameter, by declaring owner and index
/// (its written name is for messages).
type EffectParam = (String, u32, String);

/// The effect parameters named in `row`.
fn row_params(row: &EffectRow, out: &mut BTreeSet<EffectParam>) {
  for var in &row.vars {
    if let EffectVar::Param { owner, index, name } = var {
      out.insert((owner.clone(), *index, name.clone()));
    }
  }
  for app in &row.effects {
    for arg in &app.args {
      collect_params(arg, out);
    }
  }
}

/// Every function-type row nested in `ty`: its own declared effect
/// parameters are appended to `out` (one set per function type).
fn collect_fn_rows(ty: &Type, out: &mut Vec<BTreeSet<EffectParam>>) {
  match ty.data() {
    TypeData::Function {
      params,
      ret,
      effects,
    } => {
      let mut own = BTreeSet::new();
      row_params(effects, &mut own);
      out.push(own);
      for param in params {
        collect_fn_rows(param, out);
      }
      collect_fn_rows(ret, out);
    },
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => {
      collect_fn_rows(elem, out);
    },
    TypeData::Union(elems) | TypeData::Tuple(elems) =>
      for elem in elems {
        collect_fn_rows(elem, out);
      },
    TypeData::Map(key, value) => {
      collect_fn_rows(key, out);
      collect_fn_rows(value, out);
    },
    TypeData::Record { fields, .. } =>
      for (_, field_ty) in fields {
        collect_fn_rows(field_ty, out);
      },
    TypeData::Nominal { args, .. } =>
      for arg in args {
        collect_fn_rows(arg, out);
      },
    _ => {},
  }
}

/// Every declared effect parameter named anywhere in `ty`'s
/// function rows (for parameters and the declared row, where any
/// subset is legitimate).
fn collect_params(ty: &Type, out: &mut BTreeSet<EffectParam>) {
  let mut rows = Vec::new();
  collect_fn_rows(ty, &mut rows);
  for row in rows {
    out.extend(row);
  }
}

/// Walks `ty` in produced position (`value`): a function type
/// there whose subtree names some but not all declared effect
/// parameters — or none, outside a record field — is reported.
/// Parameter types of a function type are supplied position,
/// where any subset is legitimate.
fn walk_return_fn_types(
  ty: &Type,
  declared: &BTreeSet<EffectParam>,
  display_name: &str,
  value: bool,
  record_field: bool,
  issues: &mut Vec<TypeIssue>,
) {
  match ty.data() {
    TypeData::Function { params, ret, .. } => {
      if value {
        let mut subtree: BTreeSet<EffectParam> = BTreeSet::new();
        collect_params(ty, &mut subtree);
        subtree.retain(|param| declared.contains(param));
        if subtree != *declared && !(subtree.is_empty() && record_field) {
          let missing: Vec<&str> = declared
            .iter()
            .filter(|param| !subtree.contains(param))
            .map(|(_, _, name)| name.as_str())
            .collect();
          issues.push(TypeIssue::new(
            RETURN_EFFECT_VAR_CODE,
            format!(
              "the return type of `{display_name}` has a function type that does not name \
               every effect variable of the signature (missing {}); write the returned \
               function's row with all of them (`with {}`)",
              missing.join(", "),
              declared
                .iter()
                .map(|(_, _, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(" + "),
            ),
            IssueAt::Item,
          ));
        }
      }
      for param in params {
        walk_return_fn_types(param, declared, display_name, false, false, issues);
      }
      walk_return_fn_types(ret, declared, display_name, value, false, issues);
    },
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => {
      walk_return_fn_types(elem, declared, display_name, value, false, issues);
    },
    TypeData::Union(elems) | TypeData::Tuple(elems) =>
      for elem in elems {
        walk_return_fn_types(elem, declared, display_name, value, false, issues);
      },
    TypeData::Map(key, val) => {
      walk_return_fn_types(key, declared, display_name, value, false, issues);
      walk_return_fn_types(val, declared, display_name, value, false, issues);
    },
    TypeData::Record { fields, .. } =>
      for (_, field_ty) in fields {
        walk_return_fn_types(field_ty, declared, display_name, value, true, issues);
      },
    TypeData::Nominal { args, .. } =>
      for arg in args {
        walk_return_fn_types(arg, declared, display_name, value, false, issues);
      },
    _ => {},
  }
}

/// Checks the return type of the signature being lowered: each
/// produced function type in it must name every effect parameter
/// the signature declares (in its parameters and its own declared
/// row), per the module note. A return type with no function
/// type is unconstrained.
pub(super) fn check_return_effect_vars(
  display_name: &str,
  params: &[ParamSig],
  effects: Option<&EffectRow>,
  return_type: Option<&Type>,
) -> Vec<TypeIssue> {
  let Some(return_type) = return_type else {
    return Vec::new();
  };
  let mut declared: BTreeSet<EffectParam> = BTreeSet::new();
  if let Some(row) = effects {
    row_params(row, &mut declared);
  }
  for param in params {
    if let Some(ty) = &param.ty {
      collect_params(ty, &mut declared);
    }
  }
  if declared.is_empty() {
    return Vec::new();
  }
  let mut issues = Vec::new();
  walk_return_fn_types(
    return_type,
    &declared,
    display_name,
    true,
    false,
    &mut issues,
  );
  issues
}
