//! The `sumu/unproven-contract` rule (ADR-0029 pedantic lint): a
//! `#[requires]` / `#[ensures]` / `#[invariant]` clause that the
//! verification receipt does not report as proven is flagged as an
//! unproven, runtime-guarded obligation.
//!
//! The verdict comes from `togi_verify::verify_package` — the same
//! SMT discharge behind `sumu verify --strict` — so this rule never
//! claims a solver verdict it did not compute. When no solver is
//! available the receipt leaves obligations `runtime-guarded`, and
//! they are flagged as unproven on that basis alone. Clauses whose
//! status is `error` are skipped: a compiler error already reports
//! them.

use std::collections::BTreeMap;

use togi_syntax::{
  AstNode as _,
  TextRange,
  TogiAttribute,
  TogiFnDeclaration,
  TogiStructDeclaration,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiWhileStatement,
};

use super::helpers::name_info;
use crate::{LintDiagnostic, Severity, UNPROVEN_CONTRACT_CODE, allow::State};

/// One `#[requires]` / `#[ensures]` / `#[invariant]` attribute and the
/// receipt key it belongs to: the owning function's display name
/// (`Type::name` for methods, `Struct::invariant_<i>` for struct
/// invariants), the clause kind, and the clause's index among the
/// clauses of that kind on that owner.
struct ContractAttribute {
  display: String,
  kind: &'static str,
  index: usize,
  range: TextRange,
}

/// Whether `root` carries any contract clause (including a
/// `#[invariant(...)]` on a `while` loop) whose verdict needs the
/// verification receipt.
pub fn has_contract_attributes(db: &togi_db::Database, file: togi_db::SourceFile) -> bool {
  let Some(root) = togi_db::parse(db, file)
    .module()
    .map(|module| module.syntax().clone())
  else {
    return false;
  };
  !contract_attributes(&root).is_empty()
}

pub fn check_unproven_contracts(
  db: &togi_db::Database,
  receipt: Option<&togi_verify::VerificationReceipt>,
  file: togi_db::SourceFile,
  root: &TogiSyntaxNode,
  state: &mut State,
) {
  let attributes = contract_attributes(root);
  if attributes.is_empty() {
    return;
  }
  let Some(receipt) = receipt else {
    return;
  };
  let file_path = file.path(db).to_owned();
  let mut by_key: BTreeMap<(String, &'static str), Vec<&togi_verify::ContractObligation>> =
    BTreeMap::new();
  for obligation in &receipt.obligations {
    if obligation.file != file_path {
      continue;
    }
    let kind = match obligation.kind.as_str() {
      "requires" => "requires",
      "ensures" => "ensures",
      "invariant" => "invariant",
      _ => continue,
    };
    by_key
      .entry((obligation.function.clone(), kind))
      .or_default()
      .push(obligation);
  }
  for attribute in &attributes {
    let Some(obligation) = by_key
      .get(&(attribute.display.clone(), attribute.kind))
      .and_then(|obligations| obligations.get(attribute.index))
    else {
      continue;
    };
    if obligation.status == "proven"
      || obligation.status == "satisfiable"
      || obligation.status == "error"
    {
      continue;
    }
    let mut message = format!(
      "unproven `{}` obligation on `{}` is runtime-guarded",
      attribute.kind, attribute.display
    );
    if let Some(model) = &obligation.counterexample {
      use std::fmt::Write as _;
      let _ = write!(message, " with an SMT counterexample ({model})");
    } else if obligation.solver_status.as_deref() == Some("unavailable") {
      message.push_str(" (no SMT solver verdict was available)");
    }
    state.push(
      LintDiagnostic::new(
        UNPROVEN_CONTRACT_CODE,
        Severity::Warning,
        message,
        attribute.range,
      )
      .with_hint(
        "prove the obligation (`sumu verify` shows the receipt), or suppress with \
         `#[allow(unproven-contract, reason: '...')]`",
      ),
    );
  }
}

/// Collects every contract attribute in source order, grouped by
/// owner display name and clause kind.
fn contract_attributes(root: &TogiSyntaxNode) -> Vec<ContractAttribute> {
  let mut attributes = Vec::new();
  let mut counters: BTreeMap<(String, &'static str), usize> = BTreeMap::new();
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_FN_DECLARATION => {
        let Some(decl) = TogiFnDeclaration::cast(node) else {
          continue;
        };
        let Ok(name_node) = decl.name() else {
          continue;
        };
        let (name, _) = name_info(&name_node);
        let display = decl
          .receiver()
          .and_then(|receiver| receiver.ty().ok())
          .map_or_else(
            || name.clone(),
            |ty| {
              let text = ty.syntax().to_string();
              let head = text.split('<').next().unwrap_or("").trim();
              let last = head.rsplit("::").next().unwrap_or(head).trim();
              format!("{last}::{name}")
            },
          );
        collect_attributes(
          &decl,
          &display,
          &["requires", "ensures"],
          &mut counters,
          &mut attributes,
        );
        // `#[invariant(...)]` on a `while` loop inside this function:
        // the receipt lists it under the owning function's display
        // name with kind `invariant` (ADR-0029 loop invariants), in
        // source order across the function's loops.
        for node in decl.syntax().descendants() {
          if node.kind() != TogiSyntaxKind::TOGI_WHILE_STATEMENT {
            continue;
          }
          let Some(stmt) = TogiWhileStatement::cast(node) else {
            continue;
          };
          let Some(attrs) = stmt.attributes() else {
            continue;
          };
          for attribute in &attrs.items() {
            if attribute_kind(&attribute) != Some("invariant") {
              continue;
            }
            let key = (display.clone(), "invariant");
            let index = counters.entry(key).or_insert(0);
            attributes.push(ContractAttribute {
              display: display.clone(),
              kind: "invariant",
              index: *index,
              range: attribute.syntax().text_trimmed_range(),
            });
            *index += 1;
          }
        }
      },
      TogiSyntaxKind::TOGI_STRUCT_DECLARATION => {
        let Some(decl) = TogiStructDeclaration::cast(node) else {
          continue;
        };
        let Ok(name_node) = decl.name() else {
          continue;
        };
        let (name, _) = name_info(&name_node);
        // Struct-invariant receipt entries are keyed by
        // `<Struct>::invariant_<i>`; the per-owner counter below
        // supplies `<i>` through the display name itself.
        let mut invariant_index = 0usize;
        if let Some(attrs) = decl.attributes() {
          for attribute in &attrs.items() {
            if attribute_kind(&attribute) == Some("invariant") {
              let display = format!("{name}::invariant_{invariant_index}");
              invariant_index += 1;
              attributes.push(ContractAttribute {
                display,
                kind: "invariant",
                index: 0,
                range: attribute.syntax().text_trimmed_range(),
              });
            }
          }
        }
      },
      _ => {},
    }
  }
  attributes
}

fn collect_attributes(
  decl: &TogiFnDeclaration,
  display: &str,
  kinds: &[&'static str],
  counters: &mut BTreeMap<(String, &'static str), usize>,
  attributes: &mut Vec<ContractAttribute>,
) {
  let Some(attrs) = decl.attributes() else {
    return;
  };
  for attribute in &attrs.items() {
    let Some(kind) = attribute_kind(&attribute) else {
      continue;
    };
    if !kinds.contains(&kind) {
      continue;
    }
    let key = (display.to_owned(), kind);
    let index = counters.entry(key).or_insert(0);
    attributes.push(ContractAttribute {
      display: display.to_owned(),
      kind,
      index: *index,
      range: attribute.syntax().text_trimmed_range(),
    });
    *index += 1;
  }
}

fn attribute_kind(attribute: &TogiAttribute) -> Option<&'static str> {
  let name = attribute.name().ok()?;
  match name_info(&name).0.as_str() {
    "requires" => Some("requires"),
    "ensures" => Some("ensures"),
    "invariant" => Some("invariant"),
    _ => None,
  }
}
