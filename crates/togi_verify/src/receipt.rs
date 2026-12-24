use crate::{
  ir::{AxiomEntry, VFunction},
  lean::OpenGoal,
};

/// Escapes a string for inclusion in JSON output.
#[must_use]
pub fn json_string(text: &str) -> String {
  use std::fmt::Write as _;
  let mut out = String::with_capacity(text.len() + 2);
  out.push('"');
  for ch in text.chars() {
    match ch {
      '"' => out.push_str("\\\""),
      '\\' => out.push_str("\\\\"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      ch if (ch as u32) < 0x20 => {
        let _ = write!(out, "\\u{:04x}", ch as u32);
      },
      ch => out.push(ch),
    }
  }
  out.push('"');
  out
}

/// One `#[requires(...)]` / `#[ensures(...)]` clause of a function.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContractObligation {
  /// Package-relative path of the file declaring the function.
  pub file: String,
  /// The owning function's name (`Type::name` for a method).
  pub function: String,
  /// `"requires"`, `"ensures"`, `"invariant"` (a struct
  /// `#[invariant(...)]`, reported on `<Struct>::invariant_<i>`),
  /// `"total"` (`#[total]`/`#[decreases(...)]` termination, S26), or
  /// `"refinement"` (a parameter refinement guard; return
  /// refinements keep their existing `ensures` listing).
  pub kind: String,
  /// The clause label, when written (`#[requires(valid: …)]`).
  pub name: Option<String>,
  /// `"proven"`, `"satisfiable"` (a `requires` the solver found
  /// satisfiable: not proven, but not vacuous either),
  /// `"counterexample"`, `"runtime-guarded"`, or `"error"`.
  pub status: String,
  /// The counterexample model text, when the solver found one.
  pub counterexample: Option<String>,
  /// The solver verdict word (`unsat`, `sat`, `unknown`,
  /// `unavailable`, `unsupported`), when a solver was consulted.
  pub solver_status: Option<String>,
  /// Why the clause could not be lowered into the pure fragment.
  pub unsupported_reason: Option<String>,
}

/// The solver binary consulted for a receipt (SV5).
///
/// Identity recording is attribution, not authentication: a stub
/// solver on `PATH` (or named by `TOGI_Z3_BIN`) can print any
/// `--version` line too, so a recorded path/version names who was
/// asked, never proves who answered. `version` is the first line of
/// `<binary> --version`, or `None` when that probe was unavailable
/// (binary missing/unstartable, non-zero exit, empty output, or
/// timeout) — recorded honestly as unknown, never guessed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SolverIdentity {
  /// The resolved solver binary path (what `PATH`/`TOGI_Z3_BIN`
  /// resolution selected, made concrete for display).
  pub binary: String,
  /// First line of the solver's `--version` output, when probed.
  pub version: Option<String>,
}

/// One compiler diagnostic found while verifying a package.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VerificationDiagnostic {
  /// Package-relative path of the file the diagnostic belongs to.
  pub file: String,
  /// The owning function's name, or empty when the diagnostic is
  /// not tied to one function.
  pub function: String,
  /// The stable diagnostic code (`togi/…`).
  pub code: String,
  /// The diagnostic message.
  pub message: String,
  /// `"error"` or `"warning"`.
  pub severity: String,
  /// Byte range of the problem in `file` (0..0 when there is none).
  pub start: u32,
  /// Byte range of the problem in `file` (0..0 when there is none).
  pub end: u32,
}

/// The verification receipt for one package (ADR-0029).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VerificationReceipt {
  /// Every contract clause found, after the `only_prefix` filter.
  pub obligations: Vec<ContractObligation>,
  /// Every diagnostic found in the package.
  pub diagnostics: Vec<VerificationDiagnostic>,
  /// How many obligations are `runtime-guarded`.
  pub runtime_guarded: usize,
  /// How many obligations have status `error`.
  pub errors: usize,
  /// How many obligations are `proven` by the solver
  /// (`satisfiable` `requires` obligations excluded).
  pub proven: usize,
  /// How many obligations have a counterexample.
  pub counterexamples: usize,
  /// Every extern/effectful call assumed as an axiom.
  pub axioms: Vec<AxiomEntry>,
  /// Structured open goals for unproven ensures obligations.
  pub open_goals: Vec<OpenGoal>,
  /// Specification-slop warnings (`togi/spec-slop`).
  pub spec_slop: Vec<VerificationDiagnostic>,
  /// Every lowered pure function, after the `only_prefix` filter.
  pub functions: Vec<VFunction>,
  /// The solver consulted for this receipt, when it can name one
  /// (`None` for mock/test solvers, which have no binary identity).
  pub solver_identity: Option<SolverIdentity>,
}

impl VerificationReceipt {
  /// How many obligations the receipt lists.
  #[must_use]
  pub const fn obligation_count(&self) -> usize {
    self.obligations.len()
  }

  /// How many diagnostics the receipt lists.
  #[must_use]
  pub const fn diagnostic_count(&self) -> usize {
    self.diagnostics.len()
  }

  /// Whether every obligation is proven and there are no error
  /// diagnostics (the `--strict` success condition). A `satisfiable`
  /// `requires` counts as satisfied here (it does not block strict
  /// proof of the `ensures`); an unsatisfied or errored one does not.
  #[must_use]
  pub fn is_strictly_proven(&self) -> bool {
    let satisfiable = self
      .obligations
      .iter()
      .filter(|obligation| obligation.status == "satisfiable")
      .count();
    self.proven + satisfiable == self.obligations.len()
      && self
        .diagnostics
        .iter()
        .all(|diagnostic| diagnostic.severity != "error")
  }
}
