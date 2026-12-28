use std::{
  collections::{BTreeMap, BTreeSet},
  path::{Path, PathBuf},
};

use togi_db::Diagnostic;
use togi_kernel::ranges_overlap;

use crate::{
  discharge::{Discharge, count_status, resolve_open_goal},
  ir::{AxiomEntry, VContract, VFunction},
  receipt::{ContractObligation, VerificationDiagnostic, VerificationReceipt},
  smt::{self, Solver, SolverResult, Z3Solver},
};

fn range_of(diagnostic: &Diagnostic) -> (u32, u32) {
  diagnostic.range().map_or((0, 0), |range| {
    (u32::from(range.start()), u32::from(range.end()))
  })
}

fn spec_slop(
  file: &str,
  function: &str,
  message: &str,
  start: u32,
  end: u32,
) -> VerificationDiagnostic {
  VerificationDiagnostic {
    file: file.to_owned(),
    function: function.to_owned(),
    code: "togi/spec-slop".to_owned(),
    message: message.to_owned(),
    severity: "warning".to_owned(),
    start,
    end,
  }
}

struct PendingFunction {
  file: String,
  display_name: String,
  plain_name: String,
  file_index: usize,
  /// `#[total]` as written (S26); the termination checker skips
  /// methods, recorded separately so the receipt can say so.
  is_total: bool,
  /// `#[decreases(...)]` argument text as written, when declared.
  decreases: Option<String>,
  is_method: bool,
  /// Callee names (as written in this file) whose type/purity came
  /// from another package's `@togi` tags, mapped to the receipt
  /// axiom reason naming that package and tag origin file.
  package_tags: BTreeMap<String, String>,
  /// This file's resolved togi imports (see `CalleeImports`).
  imports: crate::ir::CalleeImports,
}

struct Collected {
  pending: Vec<PendingFunction>,
  bodies: Vec<togi_hir::BodyWithSourceMap>,
  error_ranges_by_file: Vec<Vec<(u32, u32)>>,
}

/// The `node_modules/<pkg>` directory visible from `root` (walking
/// up ancestors, as package resolution does), if any.
fn pkg_dir_of(root: &str, pkg: &str) -> Option<PathBuf> {
  if root.is_empty() {
    return None;
  }
  Path::new(root).ancestors().find_map(|ancestor| {
    let candidate = ancestor.join("node_modules").join(pkg);
    (candidate.join("package.json").is_file() || candidate.is_dir()).then_some(candidate)
  })
}

/// The fn names carried by `@togi fn …` tags in one `.d.ts` text, in
/// source order (attributes before `fn` are skipped over).
fn togi_fn_tag_names(text: &str) -> Vec<String> {
  let mut names = Vec::new();
  for signature in togi_db::dts_surface::tag_signatures(text, "fn") {
    if let Some((name, rest)) = togi_db::dts_surface::decl_name_and_rest(&signature)
      && rest.starts_with(['(', '<'])
      && !names.contains(&name.to_owned())
    {
      names.push(name.to_owned());
    }
  }
  names
}

/// Render the actually-resolved `.d.ts` path `dts` for package
/// `pkg` as `node_modules/<pkg>/<rel>` so the receipt carries no
/// absolute path.
fn origin_label(root: &str, pkg: &str, dts: &Path) -> Option<String> {
  let pkg_dir = pkg_dir_of(root, pkg)?;
  let rel = dts.strip_prefix(&pkg_dir).ok()?;
  let rel = rel.to_string_lossy().replace('\\', "/");
  Some(format!("node_modules/{pkg}/{rel}"))
}

/// The receipt axiom reason for a callee whose type/purity was
/// taken from `specifier`'s `@togi` tags, when the tags really
/// provide `imported`: `None` for plain `.d.ts` dependencies, so
/// they keep the generic unverified-call axiom. The origin file is
/// the `.d.ts` `specifier` (subpath included) actually resolved to,
/// threaded through `bare_pkg_fn_type_with_origin` — never a scan
/// of the whole package, which could attribute the tag to another
/// entrypoint that happens to tag a fn of the same name.
fn package_tag_reason(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  specifier: &str,
  imported: &str,
) -> Option<String> {
  let (_ty, dts) = togi_types::bare_pkg_fn_type_with_origin(db, package, specifier, imported)?;
  let (pkg, _sub) = togi_types::split_bare(specifier)?;
  let root = package.root(db).to_owned();
  Some(origin_label(&root, &pkg, &dts).map_or_else(
    || format!("package tag from '{pkg}': {imported}"),
    |origin| format!("package tag from '{pkg}' ({origin}): {imported}"),
  ))
}

/// The `@togi`-tagged callees of one file: imported bare-package
/// bindings whose fn type really came from `@togi` tags
/// (`bare_pkg_fn_type`, ADR-0028), keyed by the callee name as
/// written at a call site. Namespace imports are expanded over
/// the tag names of the resolved `.d.ts`.
fn package_tags_of(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  tree: &togi_hir::ModuleItemTree,
) -> BTreeMap<String, String> {
  let mut tags: BTreeMap<String, String> = BTreeMap::new();
  for item in &tree.items {
    let togi_hir::Item::Import(import) = item else {
      continue;
    };
    let Some(source) = import.source.as_deref() else {
      continue;
    };
    if togi_types::split_bare(source).is_none() {
      continue;
    }
    for binding in &import.bindings {
      match binding.kind {
        togi_hir::ImportBindingKind::Namespace => {
          // Expand over the tag names of the `.d.ts` this specifier
          // (subpath included) actually resolved to, not every
          // entrypoint of the package.
          let Some(dts) = togi_types::bare_pkg_resolved_dts(db, package, source) else {
            continue;
          };
          let Ok(text) = std::fs::read_to_string(&dts) else {
            continue;
          };
          let names: BTreeSet<String> = togi_fn_tag_names(&text).into_iter().collect();
          for imported in names {
            if let Some(reason) = package_tag_reason(db, package, source, &imported) {
              tags.insert(format!("{}.{}", binding.local, imported), reason);
            }
          }
        },
        togi_hir::ImportBindingKind::Named => {
          if let Some(reason) = package_tag_reason(db, package, source, &binding.imported) {
            tags.insert(binding.local.clone(), reason);
          }
        },
        togi_hir::ImportBindingKind::Default => {},
      }
    }
  }
  tags
}

/// The resolved togi imports of one file: local name ->
/// (declaring file, exported name), for relative `.tg`/`.tgx`
/// specifiers only (bare packages and non-togi specifiers resolve
/// to nothing here, so their callees are never admitted pure).
/// Re-export chains are not followed (see `resolve_callee_key`).
fn callee_imports_of(file_path: &str, tree: &togi_hir::ModuleItemTree) -> crate::ir::CalleeImports {
  let mut imports = crate::ir::CalleeImports::new();
  for item in &tree.items {
    let togi_hir::Item::Import(import) = item else {
      continue;
    };
    let Some(source) = import.source.as_deref() else {
      continue;
    };
    let Some(declared_in) = togi_hir::resolve_togi_specifier(file_path, source) else {
      continue;
    };
    for binding in &import.bindings {
      let exported = match binding.kind {
        togi_hir::ImportBindingKind::Namespace => "*".to_owned(),
        _ => binding.imported.clone(),
      };
      imports.insert(binding.local.clone(), (declared_in.clone(), exported));
    }
  }
  imports
}

fn collect(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  only_prefix: Option<&str>,
  receipt: &mut VerificationReceipt,
) -> Collected {
  let mut pending: Vec<PendingFunction> = Vec::new();
  let mut bodies: Vec<togi_hir::BodyWithSourceMap> = Vec::new();
  let mut error_ranges_by_file: Vec<Vec<(u32, u32)>> = Vec::new();
  for (file_index, file) in package.files(db).iter().copied().enumerate() {
    let file_path = file.path(db).to_owned();
    let diagnostics = togi_types::module_diagnostics(db, package, file);
    let mut error_ranges: Vec<(u32, u32)> = Vec::new();
    for diagnostic in &diagnostics {
      let (start, end) = range_of(diagnostic);
      if !diagnostic.is_warning() {
        error_ranges.push((start, end));
      }
      receipt.diagnostics.push(VerificationDiagnostic {
        file: file_path.clone(),
        function: String::new(),
        code: diagnostic.code().to_owned(),
        message: diagnostic.message().to_owned(),
        severity: if diagnostic.is_warning() {
          "warning".to_owned()
        } else {
          "error".to_owned()
        },
        start,
        end,
      });
    }
    error_ranges_by_file.push(error_ranges);
    let tree = togi_hir::module_item_tree(db, file);
    let package_tags = package_tags_of(db, package, tree);
    let imports = callee_imports_of(&file_path, tree);
    for item in &tree.items {
      // Struct invariants (ADR-0029) are runtime-guarded at
      // construction; list each one explicitly so `sumu verify`
      // never silently omits it.
      if let togi_hir::Item::Struct(item) = item {
        for (index, text) in item.invariants.iter().enumerate() {
          let function = format!("{}::invariant_{index}", item.name);
          if !matches_only(only_prefix, &file_path, &function) {
            continue;
          }
          receipt
            .obligations
            .push(crate::receipt::ContractObligation {
              file: file_path.clone(),
              function,
              kind: "invariant".to_owned(),
              name: Some(text.clone()),
              status: "runtime-guarded".to_owned(),
              counterexample: None,
              solver_status: None,
              unsupported_reason: None,
            });
        }
        continue;
      }
      let togi_hir::Item::Function(item) = item else {
        continue;
      };
      let function = item.receiver.as_ref().map_or_else(
        || item.name.clone(),
        |receiver| {
          format!(
            "{}::{}",
            receiver.names.last().map_or("", String::as_str),
            item.name
          )
        },
      );
      pending.push(PendingFunction {
        file: file_path.clone(),
        display_name: function,
        plain_name: item.name.clone(),
        file_index,
        is_total: item.is_total,
        decreases: item.decreases.clone(),
        is_method: item.receiver.is_some(),
        package_tags: package_tags.clone(),
        imports: imports.clone(),
      });
      bodies.push(togi_hir::function_body_with_source_map(db, file, item.id).clone());
    }
  }
  Collected {
    pending,
    bodies,
    error_ranges_by_file,
  }
}

/// The dotted name of a HIR callee expression (`foo`, `Shape::Circle`,
/// `ns.method`), when it is a plain name chain — mirroring the
/// lowering in `ir::lower`, whose admission to the pure fragment
/// also keys on this name.
fn hir_callee_name(body: &togi_hir::Body, id: togi_hir::ExprId) -> Option<String> {
  match body.expr(id) {
    togi_hir::Expr::Name(name) => Some(name.clone()),
    togi_hir::Expr::Path(segments) => Some(segments.join("::")),
    togi_hir::Expr::Member { object, name } =>
      hir_callee_name(body, *object).map(|base| format!("{base}.{name}")),
    _ => None,
  }
}

/// Every callee name called anywhere in a HIR body. A call through a
/// computed callee (no plain name) is reported as `None`: it cannot
/// be admitted as a pure call either.
fn hir_body_call_names(body: &togi_hir::Body) -> Vec<Option<String>> {
  body
    .exprs
    .iter()
    .filter_map(|expr| match expr {
      togi_hir::Expr::Call { callee, .. } => Some(hir_callee_name(body, *callee)),
      _ => None,
    })
    .collect()
}

/// The set of callee names admitted as pure calls: functions whose
/// declared effect row is empty *and* whose bodies only call admitted
/// pure callees (a fixpoint, so direct and mutual recursion stay
/// admitted). Declared-row purity alone is not enough: a function
/// can declare no effects yet call an effect operation or an
/// unverified callee in its body (`fn tick(x) { next() + x }`), and
/// admitting it would model two distinct effectful calls as one
/// deterministic term in callers' obligations.
fn pure_callees(
  pending: &[PendingFunction],
  bodies: &[togi_hir::BodyWithSourceMap],
) -> BTreeSet<(String, String)> {
  let mut candidates: BTreeSet<usize> = BTreeSet::new();
  for (index, with) in bodies.iter().enumerate() {
    let has_effects = with
      .body
      .effects
      .as_ref()
      .is_some_and(|effects| !effects.is_empty());
    if !has_effects {
      candidates.insert(index);
    }
  }
  // Resolved `(file, name)` identities (plain and display forms) of
  // the candidates: a bare name must never admit a call, or a pure
  // `tick` in one file would admit an impure same-named `tick` in
  // another.
  let names_of = |candidates: &BTreeSet<usize>| -> BTreeSet<(String, String)> {
    let mut names: BTreeSet<(String, String)> = BTreeSet::new();
    for &index in candidates {
      names.insert((
        pending[index].file.clone(),
        pending[index].plain_name.clone(),
      ));
      names.insert((
        pending[index].file.clone(),
        pending[index].display_name.clone(),
      ));
    }
    names.retain(|(_, name)| name != "result");
    names
  };
  loop {
    let names = names_of(&candidates);
    let mut impure: Vec<usize> = Vec::new();
    for &index in &candidates {
      let entry = &pending[index];
      let calls_foreign = hir_body_call_names(&bodies[index].body).iter().any(|name| {
        name.as_ref().is_none_or(|name| {
          !names.contains(&crate::ir::resolve_callee_key(
            &entry.file,
            &entry.imports,
            name,
          ))
        })
      });
      if calls_foreign {
        impure.push(index);
      }
    }
    if impure.is_empty() {
      return names;
    }
    for index in impure {
      candidates.remove(&index);
    }
  }
}

/// Builds the modular contract registry (G4) from the lowered
/// package: one [`VContract`] per pure callee (no effects, the
/// same set [`pure_callees`] admits as pure `Call`s) whose every
/// contract clause lowered without `/` or `%`. A callee with any
/// unsupported/div-mod clause contributes no contract at all —
/// an unlowered contract is never assumed. This reuses the
/// existing whole-package `lower_all` seam; no new salsa query or
/// per-file registry is introduced.
fn callee_contracts(
  functions: &[VFunction],
  pure_callees: &BTreeSet<(String, String)>,
) -> Vec<VContract> {
  let mut contracts = Vec::new();
  for function in functions {
    let plain = function
      .function
      .rsplit("::")
      .next()
      .unwrap_or(&function.function);
    let admitted = |name: &str| pure_callees.contains(&(function.file.clone(), name.to_owned()));
    if !admitted(&function.function) && !admitted(plain) {
      continue;
    }
    if function.params.iter().any(|(name, _)| name == "result") {
      continue;
    }
    let lowered = |exprs: &[Option<crate::ir::VExpr>]| -> Option<Vec<crate::ir::VExpr>> {
      let mut out = Vec::with_capacity(exprs.len());
      for expr in exprs {
        let expr = expr.as_ref()?;
        if smt::contains_div_or_mod(expr) {
          return None;
        }
        out.push(expr.clone());
      }
      Some(out)
    };
    let requires_exprs: Vec<Option<crate::ir::VExpr>> = function
      .requires
      .iter()
      .map(|clause| clause.expr.clone())
      .chain(
        function
          .refinements
          .iter()
          .filter(|guard| !guard.is_return)
          .map(|guard| guard.expr.clone()),
      )
      .collect();
    let ensures_exprs: Vec<Option<crate::ir::VExpr>> = function
      .ensures
      .iter()
      .map(|clause| clause.expr.clone())
      .chain(
        function
          .refinements
          .iter()
          .filter(|guard| guard.is_return)
          .map(|guard| guard.expr.clone()),
      )
      .collect();
    let (Some(requires), Some(ensures)) = (lowered(&requires_exprs), lowered(&ensures_exprs))
    else {
      continue;
    };
    if ensures.is_empty() {
      continue;
    }
    let mut names = vec![function.function.clone()];
    if plain != function.function && !names.iter().any(|name| name == plain) {
      names.push(plain.to_owned());
    }
    contracts.push(VContract {
      names,
      file: function.file.clone(),
      function: function.function.clone(),
      imports: function.callee_imports.clone(),
      params: function.params.clone(),
      requires,
      ensures,
      calls: function
        .body
        .as_ref()
        .map_or_else(std::collections::BTreeSet::new, crate::ir::VExpr::calls),
    });
  }
  contracts
}

fn lower_all(
  pending: &[PendingFunction],
  bodies: &[togi_hir::BodyWithSourceMap],
  pure_callees: &BTreeSet<(String, String)>,
  receipt: &mut VerificationReceipt,
) -> Vec<VFunction> {
  let mut axioms: Vec<AxiomEntry> = Vec::new();
  let mut functions: Vec<VFunction> = Vec::new();
  for (entry, with) in pending.iter().zip(bodies) {
    functions.push(crate::ir::lower_function_with_package_tags(
      &entry.file,
      &entry.display_name,
      &with.body,
      pure_callees,
      &entry.imports,
      &mut axioms,
      &entry.package_tags,
    ));
  }
  axioms.sort();
  receipt.axioms = axioms;
  functions
}

fn check_result_slop(
  entry: &PendingFunction,
  with: &togi_hir::BodyWithSourceMap,
  receipt: &mut VerificationReceipt,
) {
  for (clause_index, clause) in with.body.ensures.iter().enumerate() {
    if !crate::ir::hir_references(&with.body, clause.expr, "result") {
      let (start, end) = with
        .source_map
        .ensures_ranges
        .get(clause_index)
        .map_or((0, 0), |range| {
          (u32::from(range.start()), u32::from(range.end()))
        });
      receipt.spec_slop.push(spec_slop(
        &entry.file,
        &entry.display_name,
        "ensures clause does not constrain result",
        start,
        end,
      ));
    }
  }
}

fn check_requires(
  function: &VFunction,
  solver: &dyn Solver,
  file: &str,
  function_name: &str,
  receipt: &mut VerificationReceipt,
) -> bool {
  match smt::emit_requires_satisfiability(function) {
    Some(script) => match solver.check(&script) {
      SolverResult::Sat(_) => true,
      SolverResult::Unsat => {
        receipt.spec_slop.push(spec_slop(
          file,
          function_name,
          "unsatisfiable requires",
          0,
          0,
        ));
        false
      },
      SolverResult::Unknown(_) | SolverResult::Unavailable(_) => false,
    },
    None => false,
  }
}

/// Whether a `togi/termination` error diagnostic in the receipt
/// falls inside this function's own source ranges (its parameters,
/// types, clauses, and body expressions — item-level termination
/// diagnostics such as a `Number` measure land on the parameter).
/// Diagnostics carry no owning function, so range attribution is
/// the only link available here.
fn termination_failed(
  entry: &PendingFunction,
  with: &togi_hir::BodyWithSourceMap,
  receipt: &VerificationReceipt,
) -> bool {
  let map = &with.source_map;
  let mut ranges: Vec<(u32, u32)> = Vec::new();
  let collect_ranges = |ranges_in: &[togi_syntax::TextRange], ranges: &mut Vec<(u32, u32)>| {
    for range in ranges_in {
      ranges.push((u32::from(range.start()), u32::from(range.end())));
    }
  };
  collect_ranges(&map.param_ranges, &mut ranges);
  collect_ranges(&map.type_ranges, &mut ranges);
  collect_ranges(&map.expr_ranges, &mut ranges);
  collect_ranges(&map.requires_ranges, &mut ranges);
  collect_ranges(&map.ensures_ranges, &mut ranges);
  collect_ranges(&map.refinement_ranges, &mut ranges);
  collect_ranges(&map.loop_invariant_ranges, &mut ranges);
  receipt.diagnostics.iter().any(|diagnostic| {
    diagnostic.file == entry.file
      && diagnostic.code == "togi/termination"
      && diagnostic.severity == "error"
      && ranges
        .iter()
        .any(|&(start, end)| ranges_overlap(diagnostic.start, diagnostic.end, start, end))
  })
}

/// Lists the `#[total]`/`#[decreases(...)]` termination verdict for
/// one function (S26): the verdict is whatever the type checker's
/// termination walk already decided — `proven` when no termination
/// diagnostic lands in the function, `error` when one does.
/// Methods are outside that walk, so they are listed
/// `runtime-guarded`/`unsupported` rather than silently omitted.
fn push_total_obligation(
  entry: &PendingFunction,
  with: &togi_hir::BodyWithSourceMap,
  receipt: &mut VerificationReceipt,
) {
  if !entry.is_total && entry.decreases.is_none() {
    return;
  }
  let (status, solver_status, unsupported_reason) = if entry.is_method {
    (
      "runtime-guarded",
      Some("unsupported".to_owned()),
      Some("termination check does not cover methods".to_owned()),
    )
  } else if termination_failed(entry, with, receipt) {
    ("error", None, None)
  } else {
    ("proven", None, None)
  };
  receipt.obligations.push(ContractObligation {
    file: entry.file.clone(),
    function: entry.display_name.clone(),
    kind: "total".to_owned(),
    name: entry.decreases.as_ref().map(|text| text.trim().to_owned()),
    status: status.to_owned(),
    counterexample: None,
    solver_status,
    unsupported_reason,
  });
}

fn matches_only(only_prefix: Option<&str>, file: &str, function: &str) -> bool {
  only_prefix.is_none_or(|prefix| file.starts_with(prefix) || function.starts_with(prefix))
}

/// Runs the whole-compiler diagnostics for every file of `package`
/// and discharges its contract obligations with `solver`.
///
/// Collects their contract clauses into a receipt. When `only_prefix`
/// is given, only obligations whose file path or function name starts
/// with it are listed (diagnostics are always package-wide).
#[must_use]
pub fn verify_package_with_solver(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  only_prefix: Option<&str>,
  solver: &dyn Solver,
) -> VerificationReceipt {
  let mut receipt = VerificationReceipt {
    solver_identity: solver.identity(),
    ..Default::default()
  };
  let collected = collect(db, package, only_prefix, &mut receipt);
  let pure = pure_callees(&collected.pending, &collected.bodies);
  let mut functions = lower_all(&collected.pending, &collected.bodies, &pure, &mut receipt);
  // G4: attach the same-package contract registry so discharge
  // (and later `--emit-smt` over `receipt.functions`) instantiates
  // callee `ensures` at call sites instead of leaving callees as
  // unconstrained uninterpreted functions.
  let contracts = callee_contracts(&functions, &pure);
  for function in &mut functions {
    function.callee_contracts.clone_from(&contracts);
  }

  for (index, (entry, with)) in collected.pending.iter().zip(&collected.bodies).enumerate() {
    if !matches_only(only_prefix, &entry.file, &entry.display_name) {
      continue;
    }
    let function = &functions[index];
    check_result_slop(entry, with, &mut receipt);
    let requires_satisfied = check_requires(
      function,
      solver,
      &entry.file,
      &entry.display_name,
      &mut receipt,
    );
    push_total_obligation(entry, with, &mut receipt);
    Discharge {
      file: &entry.file,
      function_name: &entry.display_name,
      function,
      helpers: &functions,
      error_ranges: &collected.error_ranges_by_file[entry.file_index],
      requires_satisfied,
      solver,
    }
    .clauses(&mut receipt, with);
  }

  for obligation in &receipt.obligations {
    if obligation.kind != "ensures" || obligation.status == "proven" {
      continue;
    }
    let Some(function) = functions.iter().find(|function| {
      function.file == obligation.file && function.function == obligation.function
    }) else {
      continue;
    };
    if let Some(goal) = resolve_open_goal(function, obligation) {
      receipt.open_goals.push(goal);
    }
  }

  receipt.functions = functions
    .iter()
    .filter(|function| matches_only(only_prefix, &function.file, &function.function))
    .cloned()
    .collect();
  receipt.runtime_guarded = count_status(&receipt, "runtime-guarded");
  receipt.proven = count_status(&receipt, "proven");
  receipt.counterexamples = count_status(&receipt, "counterexample");
  receipt.errors = count_status(&receipt, "error");
  receipt
}

/// Runs the whole-compiler diagnostics for every file of `package`
/// and discharges its contracts with the default Z3 driver
/// (`TOGI_Z3_BIN` or `z3` on `PATH`).
///
/// Collects their contract clauses into a receipt. When `only_prefix`
/// is given, only obligations whose file path or function name starts
/// with it are listed (diagnostics are always package-wide).
#[must_use]
pub fn verify_package(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  only_prefix: Option<&str>,
) -> VerificationReceipt {
  verify_package_with_solver(db, package, only_prefix, &Z3Solver::new())
}

#[cfg(test)]
mod fn_tag_name_tests {
  use super::togi_fn_tag_names;

  #[test]
  fn fn_tag_names_read_only_fn_tags_with_a_call_shape() {
    let dts = "/** @togi-interface 1 */\n\
      /** @togi fn double(x: Int) -> Int */\n\
      /** @togi #[derive(Eq)] fn generic<T>(x: T) -> T */\n\
      /** @togi fn twice(x: Int) -> Int */\n\
      /** @togi fn twice(x: Int) -> Int */\n\
      /** @togi struct Point { x: Int } */\n\
      /** @togi fn odd */\n";
    assert_eq!(togi_fn_tag_names(dts), vec!["double", "generic", "twice"]);
  }
}
