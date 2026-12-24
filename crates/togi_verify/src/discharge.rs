use togi_kernel::ranges_overlap;

use crate::{
  ir::{VExpr, VFunction},
  lean::{self, OpenGoal},
  receipt::{ContractObligation, VerificationDiagnostic, VerificationReceipt},
  smt::{self, Solver, SolverResult},
};

pub struct Discharge<'a> {
  pub file: &'a str,
  pub function_name: &'a str,
  pub function: &'a VFunction,
  /// Every lowered function in the package (SV4): the Lean
  /// fallback emits same-file helpers from this slice so a call
  /// in `function` resolves to its module `def` instead of a
  /// Lean prelude namesake. Attached by `verify_package`.
  pub helpers: &'a [VFunction],
  pub error_ranges: &'a [(u32, u32)],
  pub requires_satisfied: bool,
  pub solver: &'a dyn Solver,
}

/// The jointly validated verdict for one loop invariant: preservation
/// may assume a sibling invariant only while the sibling stays active
/// (supported, not in an error range, and not refuted or undecided).
#[derive(Clone)]
enum InvariantVerdict {
  Proven,
  Counterexample { phase: &'static str, model: String },
  SolverIssue(&'static str),
  Unsupported,
}

impl Discharge<'_> {
  pub fn push(
    &self,
    receipt: &mut VerificationReceipt,
    kind: &str,
    name: Option<String>,
    range: Option<(u32, u32)>,
    unsupported_reason: Option<String>,
    clause_expr: Option<&VExpr>,
  ) {
    let is_error = range.is_some_and(|(start, end)| {
      self
        .error_ranges
        .iter()
        .any(|&(other_start, other_end)| ranges_overlap(start, end, other_start, other_end))
    });
    let mut obligation = ContractObligation {
      file: self.file.to_owned(),
      function: self.function_name.to_owned(),
      kind: kind.to_owned(),
      name,
      status: if is_error {
        "error".to_owned()
      } else {
        "runtime-guarded".to_owned()
      },
      counterexample: None,
      solver_status: unsupported_reason
        .as_ref()
        .map(|_| "unsupported".to_owned()),
      unsupported_reason,
    };
    if !is_error && kind == "requires" && self.requires_satisfied {
      // Sat only shows the `requires` is satisfiable (not vacuous);
      // it proves nothing about the clause itself, so it is not
      // `proven` and must not count toward the proven total.
      "satisfiable".clone_into(&mut obligation.status);
      obligation.solver_status = Some("sat".to_owned());
    }
    // `self.function` carries the package contract registry
    // (`callee_contracts`, attached by `verify_package`), so the
    // emitted script instantiates callee `ensures` at call sites
    // (G4 modular semantics: see `VContract`).
    if !is_error
      && kind == "ensures"
      && let Some(expr) = clause_expr
      && let Some(script) = smt::emit_proof_obligation(self.function, expr)
    {
      match self.solver.check(&script) {
        SolverResult::Unsat => {
          "proven".clone_into(&mut obligation.status);
          obligation.solver_status = Some("unsat".to_owned());
        },
        SolverResult::Sat(model) => {
          "counterexample".clone_into(&mut obligation.status);
          obligation.solver_status = Some("sat".to_owned());
          obligation.counterexample = Some(model);
        },
        SolverResult::Unknown(_) => {
          obligation.solver_status = Some("unknown".to_owned());
          lean_fallback(&mut obligation, self.function, self.helpers, expr);
        },
        SolverResult::Unavailable(_) => {
          obligation.solver_status = Some("unavailable".to_owned());
          lean_fallback(&mut obligation, self.function, self.helpers, expr);
        },
      }
    }
    receipt.obligations.push(obligation);
  }

  pub fn clauses(&self, receipt: &mut VerificationReceipt, with: &togi_hir::BodyWithSourceMap) {
    for (clause_index, clause) in self.function.requires.iter().enumerate() {
      let range = with
        .source_map
        .requires_ranges
        .get(clause_index)
        .map(|range| (u32::from(range.start()), u32::from(range.end())));
      self.push(
        receipt,
        "requires",
        clause.name.clone(),
        range,
        clause.unsupported_reason.clone(),
        clause.expr.as_ref(),
      );
    }
    for (clause_index, clause) in self.function.ensures.iter().enumerate() {
      let range = with
        .source_map
        .ensures_ranges
        .get(clause_index)
        .map(|range| (u32::from(range.start()), u32::from(range.end())));
      self.push(
        receipt,
        "ensures",
        clause.name.clone(),
        range,
        clause.unsupported_reason.clone(),
        clause.expr.as_ref(),
      );
    }
    for (guard_index, guard) in self.function.refinements.iter().enumerate() {
      let range = with
        .source_map
        .refinement_ranges
        .get(guard_index)
        .map(|range| (u32::from(range.start()), u32::from(range.end())));
      if guard.is_return {
        self.push(
          receipt,
          "ensures",
          Some("return".to_owned()),
          None,
          guard.unsupported_reason.clone(),
          guard.expr.as_ref(),
        );
      } else {
        // Parameter refinement (S26): an entry hypothesis the
        // runtime guards at the boundary — listed so the receipt
        // never silently assumes it. `push` discharges only
        // `ensures` with the solver, so this stays
        // `runtime-guarded` (or `error` over an error range,
        // `unsupported` when it did not lower).
        self.push(
          receipt,
          "refinement",
          Some(guard.target.clone()),
          range,
          guard.unsupported_reason.clone(),
          guard.expr.as_ref(),
        );
      }
    }
    self.loop_invariants(receipt, with);
  }

  /// Discharges each `#[invariant(...)]` on a `while` loop (ADR-0029)
  /// as two obligations rolled into one receipt entry: initiation
  /// (the invariant holds at the loop head on entry, unconditionally:
  /// the runtime check runs at the head even when the guard is
  /// already false, so conditioning initiation on the guard would
  /// prove any invariant vacuously on a loop that is never entered)
  /// and preservation (it holds after one straight-line execution of
  /// the body, assuming it held before together with the guard).
  /// Proven only when both are
  /// `unsat`; a counterexample in either is reported by name as an
  /// error diagnostic so `sumu verify` fails naming the invariant.
  ///
  /// Sibling invariants on the same loop are validated jointly:
  /// preservation may assume a sibling only while that sibling is
  /// itself supported (lowering left it no `unsupported_reason`, with
  /// initiation and preservation present), is not in an error range,
  /// and has not been refuted or left undecided. Refuted or undecided
  /// siblings are pruned from the active set and every remaining
  /// preservation obligation is rechecked under the weaker
  /// assumptions, to a fixed point; only invariants still active
  /// after a full pass are `proven`.
  #[allow(
    clippy::too_many_lines,
    reason = "joint sibling validation with its obligation construction"
  )]
  pub fn loop_invariants(
    &self,
    receipt: &mut VerificationReceipt,
    with: &togi_hir::BodyWithSourceMap,
  ) {
    let count = self.function.loop_invariants.len();
    let ranges: Vec<Option<(u32, u32)>> = (0 .. count)
      .map(|index| {
        with
          .source_map
          .loop_invariant_ranges
          .get(index)
          .map(|range| (u32::from(range.start()), u32::from(range.end())))
      })
      .collect();
    let error_flags: Vec<bool> = ranges
      .iter()
      .map(|range| {
        range.is_some_and(|(start, end)| {
          self
            .error_ranges
            .iter()
            .any(|&(other_start, other_end)| ranges_overlap(start, end, other_start, other_end))
        })
      })
      .collect();
    let mut active: Vec<bool> = (0 .. count)
      .map(|index| {
        let invariant = &self.function.loop_invariants[index];
        !error_flags[index]
          && invariant.unsupported_reason.is_none()
          && invariant.initiation.is_some()
          && invariant.preservation.is_some()
      })
      .collect();
    let mut verdicts: Vec<Option<InvariantVerdict>> = (0 .. count).map(|_| None).collect();

    // Initiation is assumption-free; a refuted or undecided invariant
    // leaves the active set so no sibling may assume it.
    for index in 0 .. count {
      if !active[index] {
        continue;
      }
      let invariant = &self.function.loop_invariants[index];
      let Some(target) = invariant.initiation.as_ref() else {
        continue;
      };
      let script = smt::emit_loop_invariant_obligation(self.function, &[], None, target);
      match script {
        None => {
          verdicts[index] = Some(InvariantVerdict::Unsupported);
          active[index] = false;
        },
        Some(script) => match self.solver.check(&script) {
          SolverResult::Unsat => {},
          SolverResult::Sat(model) => {
            verdicts[index] = Some(InvariantVerdict::Counterexample {
              phase: "initiation",
              model,
            });
            active[index] = false;
          },
          SolverResult::Unknown(_) => {
            verdicts[index] = Some(InvariantVerdict::SolverIssue("unknown"));
            active[index] = false;
          },
          SolverResult::Unavailable(_) => {
            verdicts[index] = Some(InvariantVerdict::SolverIssue("unavailable"));
            active[index] = false;
          },
        },
      }
    }

    // Preservation to a fixed point: each removal weakens the
    // assumptions of the survivors, so restart the pass on removal.
    loop {
      let mut removed = false;
      for index in 0 .. count {
        if !active[index] {
          continue;
        }
        let invariant = &self.function.loop_invariants[index];
        let Some(target) = invariant.preservation.as_ref() else {
          continue;
        };
        let assumptions: Vec<VExpr> = invariant
          .assumptions
          .iter()
          .filter(|assumption| {
            self.function.loop_invariants.iter().zip(active.iter()).any(
              |(sibling, sibling_active)| {
                *sibling_active && sibling.invariant.as_ref() == Some(*assumption)
              },
            )
          })
          .cloned()
          .collect();
        let script = smt::emit_loop_invariant_obligation(
          self.function,
          &assumptions,
          invariant.guard.as_ref(),
          target,
        );
        let verdict = script.map_or(Some(InvariantVerdict::Unsupported), |script| {
          match self.solver.check(&script) {
            SolverResult::Unsat => None,
            SolverResult::Sat(model) => Some(InvariantVerdict::Counterexample {
              phase: "preservation",
              model,
            }),
            SolverResult::Unknown(_) => Some(InvariantVerdict::SolverIssue("unknown")),
            SolverResult::Unavailable(_) => Some(InvariantVerdict::SolverIssue("unavailable")),
          }
        });
        if let Some(verdict) = verdict {
          verdicts[index] = Some(verdict);
          active[index] = false;
          removed = true;
          break;
        }
      }
      if !removed {
        break;
      }
    }
    for index in 0 .. count {
      if active[index] {
        verdicts[index] = Some(InvariantVerdict::Proven);
      }
    }

    for (index, invariant) in self.function.loop_invariants.iter().enumerate() {
      let range = ranges[index];
      let is_error = error_flags[index];
      let mut obligation = ContractObligation {
        file: self.file.to_owned(),
        function: self.function_name.to_owned(),
        kind: "invariant".to_owned(),
        name: invariant.name.clone(),
        status: if is_error {
          "error".to_owned()
        } else {
          "runtime-guarded".to_owned()
        },
        counterexample: None,
        solver_status: invariant
          .unsupported_reason
          .as_ref()
          .map(|_| "unsupported".to_owned()),
        unsupported_reason: invariant.unsupported_reason.clone(),
      };
      match verdicts[index].clone() {
        Some(InvariantVerdict::Proven) => {
          "proven".clone_into(&mut obligation.status);
          obligation.solver_status = Some("unsat".to_owned());
        },
        Some(InvariantVerdict::Counterexample { phase, model }) => {
          "counterexample".clone_into(&mut obligation.status);
          obligation.solver_status = Some("sat".to_owned());
          obligation.counterexample = Some(model);
          let (start, end) = range.unwrap_or((0, 0));
          receipt.diagnostics.push(VerificationDiagnostic {
            file: self.file.to_owned(),
            function: self.function_name.to_owned(),
            code: "togi/invariant-counterexample".to_owned(),
            message: format!(
              "loop invariant `{}` is false: {phase} has a counterexample",
              invariant.name.as_deref().unwrap_or_default()
            ),
            severity: "error".to_owned(),
            start,
            end,
          });
        },
        Some(InvariantVerdict::SolverIssue(status)) => {
          obligation.solver_status = Some(status.to_owned());
        },
        Some(InvariantVerdict::Unsupported) => {
          obligation.solver_status = Some("unsupported".to_owned());
          obligation.unsupported_reason = Some(
            "loop invariant obligation contains an expression outside the SMT fragment".to_owned(),
          );
        },
        None =>
          if !is_error && invariant.unsupported_reason.is_none() {
            obligation.solver_status = Some("unsupported".to_owned());
            obligation.unsupported_reason = Some(
              "loop invariant obligation contains an expression outside the SMT fragment"
                .to_owned(),
            );
          },
      }
      receipt.obligations.push(obligation);
    }
  }
}

/// Lean fallback for an `ensures` obligation Z3 could not decide
/// (`Unknown`/`Unavailable` — never attempted after a `Sat`
/// counterexample, which is a real refutation). Only a `Proven`
/// Lean verdict changes the obligation; `HasSorry`, `Failed`, and
/// `Unavailable` keep the status/solver status Z3 produced.
///
/// The ambient fallback is opt-in via a non-empty `TOGI_LEAN_BIN`:
/// `verify_package_with_solver` also drives fake/unavailable test
/// solvers whose asserted `runtime-guarded` outcomes must stay
/// deterministic regardless of a `lean` binary on `PATH`. The
/// explicit `sumu verify --check-lean` path is itself the opt-in
/// and always uses PATH discovery. The script scope is the
/// same-file slice of `helpers` (the module `function` belongs
/// to, plus the function itself): cross-file callees are not
/// emitted, and `_root_.`-qualified calls to callees outside the
/// scope fail closed in Lean rather than resolving to a prelude
/// namesake (SV4; see `lean::callee_defs`).
fn lean_fallback(
  obligation: &mut ContractObligation,
  function: &VFunction,
  helpers: &[VFunction],
  expr: &VExpr,
) {
  if std::env::var_os("TOGI_LEAN_BIN").is_none_or(|value| value.is_empty()) {
    return;
  }
  let mut module: Vec<VFunction> = helpers
    .iter()
    .filter(|helper| helper.file == function.file)
    .cloned()
    .collect();
  if !module
    .iter()
    .any(|helper| helper.function == function.function)
  {
    module.insert(0, function.clone());
  }
  let goal = lean::goal_name(&function.function, "ensures", obligation.name.as_deref(), 0);
  let checker = lean::LocalLeanChecker::default();
  if lean::try_prove_obligation(&checker, &module, function, &goal, expr)
    == lean::LeanCheckResult::Proven
  {
    "proven".clone_into(&mut obligation.status);
    obligation.solver_status = Some("lean-proven".to_owned());
  }
}

pub fn resolve_open_goal(
  function: &VFunction,
  obligation: &ContractObligation,
) -> Option<OpenGoal> {
  for (index, clause) in function.ensures.iter().enumerate() {
    if clause.name == obligation.name {
      let expr = clause.expr.as_ref()?;
      return Some(lean::open_goal_for(
        function,
        "ensures",
        clause.name.as_deref(),
        index,
        expr,
      ));
    }
  }
  if obligation.name.as_deref() == Some("return") {
    for guard in &function.refinements {
      if guard.is_return {
        let expr = guard.expr.as_ref()?;
        return Some(lean::open_goal_for(
          function,
          "ensures",
          Some("return"),
          0,
          expr,
        ));
      }
    }
  }
  None
}

pub fn count_status(receipt: &VerificationReceipt, status: &str) -> usize {
  receipt
    .obligations
    .iter()
    .filter(|obligation| obligation.status == status)
    .count()
}
