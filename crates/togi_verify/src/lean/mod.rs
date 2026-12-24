//! Lean 4 exporter and axioms manifest (ADR-0029).
//!
//! Effect-free functions from the Core Verification IR become Lean
//! `def`s, and each `#[ensures]` clause (plus each return refinement)
//! becomes a named theorem carrying the `#[requires]` hypotheses.
//! A theorem whose obligation the receipt marks proven carries a
//! real tactic proof, emitted only after a Lean check of that exact
//! script passed (discharge retains the SMT verdict, not a proof
//! term, so the proof is re-attempted with `candidate_proof`);
//! every other theorem is a `by sorry` placeholder. Each theorem is
//! labeled `PROVEN` or `STUB` in a comment above it so the two are
//! never confused. Every extern/effectful call is an axiom, listed
//! in the manifest (`axioms.json` under `--emit-lean`).
//!
//! Callee-name resolution (SV4): the scope is exactly the
//! `functions` slice handed to the emitter. A call whose name (or
//! whose plain suffix after `::`/`.`) matches a function in scope
//! is emitted as `_root_.<def-name>` — the root-qualified name of
//! that function's emitted `def`. A call with no match in scope is
//! emitted as `_root_.<lean_ident(name)>` too, so Lean reports an
//! unknown constant and fails closed instead of capturing a
//! prelude namesake (an unqualified `max` would otherwise resolve
//! to `Max.max`, whose `max a b ≥ b` can "prove" a false goal, or
//! be ambiguous when the module defines its own `max`). Defs stay
//! at the root under their `lean_ident` name, so `_root_.max`
//! unambiguously denotes the module's `def max`.
//!
//! `/` and `%` divergence (documented, not guarded): source `/` is
//! floating-point division and `%` truncates toward zero, while
//! Lean `Int` `/`/`%` are Euclidean — they differ for negative
//! operands with a nonzero remainder, and division by zero is
//! `Infinity`/`NaN` in JavaScript but `0` in Lean. No sound general
//! alignment exists at this seam (a truncating wrapper would need
//! to diverge on zero and duplicate its operands), so `/`/`%` print
//! as the bare Lean operators and any theorem over them may state
//! a Euclidean fact the source does not. The SMT side refuses such
//! obligations outright (`smt::contains_div_or_mod`); Lean export
//! keeps them as labeled `STUB`s, never `PROVEN`.

use std::collections::BTreeMap;

use crate::{
  VerificationReceipt,
  ir::{AxiomEntry, VBinaryOp, VExpr, VFunction, VType, VUnaryOp},
  smt::clause_label,
};

pub mod checker;

pub use checker::{
  LeanCheckResult,
  LeanChecker,
  LocalLeanChecker,
  candidate_proof,
  try_prove_obligation,
};

/// One structured open goal (ADR-0029's agent-friendly loop): the
/// goal's name, the facts available, the target to prove, and a
/// pasteable Lean skeleton.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OpenGoal {
  /// The source file declaring the function.
  pub file: String,
  /// The owning function's name.
  pub function: String,
  /// The goal name (`<fn>_<clause>`, Lean-identifier safe).
  pub goal_name: String,
  /// Hypothesis renderings (`h_valid : x > 0`), in order.
  pub hypotheses: Vec<String>,
  /// The target proposition, in Lean syntax.
  pub target: String,
  /// The pasteable theorem skeleton (`theorem … := by sorry`).
  pub lean_skeleton: String,
}

type LeanEnv = [(String, VType)];

fn env_type<'a>(env: &'a LeanEnv, name: &str) -> Option<&'a VType> {
  env
    .iter()
    .find(|(entry, _)| entry == name)
    .map(|(_, ty)| ty)
}

fn infer_lean_type(
  expr: &VExpr,
  env: &LeanEnv,
  callees: &BTreeMap<String, VType>,
) -> Option<VType> {
  match expr {
    VExpr::Var(name) => env_type(env, name).cloned(),
    VExpr::IntLit(_) => Some(VType::Int),
    VExpr::BoolLit(_) | VExpr::Unary(VUnaryOp::Not, _) => Some(VType::Bool),
    VExpr::Unary(VUnaryOp::Neg, operand) =>
      Some(infer_lean_type(operand, env, callees).unwrap_or(VType::Int)),
    VExpr::Binary(op, left, right) => match op {
      VBinaryOp::Add | VBinaryOp::Sub | VBinaryOp::Mul | VBinaryOp::Div | VBinaryOp::Mod => Some(
        infer_lean_type(left, env, callees)
          .or_else(|| infer_lean_type(right, env, callees))
          .unwrap_or(VType::Int),
      ),
      VBinaryOp::Eq
      | VBinaryOp::Ne
      | VBinaryOp::Lt
      | VBinaryOp::Le
      | VBinaryOp::Gt
      | VBinaryOp::Ge
      | VBinaryOp::And
      | VBinaryOp::Or => Some(VType::Bool),
    },
    VExpr::If {
      then_branch,
      else_branch,
      ..
    } => infer_lean_type(then_branch, env, callees)
      .or_else(|| infer_lean_type(else_branch, env, callees)),
    VExpr::Let { name, value, body } => {
      let value_ty = infer_lean_type(value, env, callees).unwrap_or(VType::Int);
      let mut inner: Vec<(String, VType)> = env.to_vec();
      inner.push((name.clone(), value_ty));
      infer_lean_type(body, &inner, callees)
    },
    VExpr::Call { name, .. } => callees
      .get(name)
      .or_else(|| callees.get(name.rsplit("::").next().unwrap_or(name.as_str())))
      .cloned(),
  }
}

fn callee_returns(functions: &[VFunction]) -> BTreeMap<String, VType> {
  let mut out = BTreeMap::new();
  for function in functions {
    out.insert(function.function.clone(), function.return_type.clone());
    let plain = function
      .function
      .rsplit("::")
      .next()
      .unwrap_or(&function.function);
    out
      .entry(plain.to_owned())
      .or_insert_with(|| function.return_type.clone());
  }
  out
}

/// The callee-name scope for one emitter run: every alias a call
/// site may use for a function in `functions` (its display name,
/// the plain suffix after `::` or `.`, and the dotted display
/// variant) mapped to that function's emitted, root-qualified
/// `def` name (`_root_.<def>`; see the module docs). First
/// definition wins on a plain-alias collision, mirroring
/// [`callee_returns`].
fn callee_defs(functions: &[VFunction]) -> BTreeMap<String, String> {
  let mut out = BTreeMap::new();
  for function in functions {
    let qualified = format!("_root_.{}", lean_ident(&function.function));
    out.insert(function.function.clone(), qualified.clone());
    if let Some((receiver, plain)) = function.function.rsplit_once("::") {
      out
        .entry(format!("{receiver}.{plain}"))
        .or_insert_with(|| qualified.clone());
    }
    let plain = function
      .function
      .rsplit("::")
      .next()
      .unwrap_or(&function.function);
    let plain = plain.rsplit('.').next().unwrap_or(plain);
    out.entry(plain.to_owned()).or_insert(qualified);
  }
  out
}

/// Resolves one IR call name to its emitted Lean callee name (see
/// the module docs): the in-scope qualified `def` name when the
/// name (or its plain suffix) is in `defs`, else the root-qualified
/// `lean_ident` of the name as written, which Lean rejects as
/// unknown rather than resolving to a prelude namesake.
fn resolve_call(name: &str, defs: &BTreeMap<String, String>) -> String {
  if let Some(qualified) = defs.get(name) {
    return qualified.clone();
  }
  let plain = name.rsplit("::").next().unwrap_or(name);
  let plain = plain.rsplit('.').next().unwrap_or(plain);
  if plain != name
    && let Some(qualified) = defs.get(plain)
  {
    return qualified.clone();
  }
  format!("_root_.{}", lean_ident(name))
}

fn emit_term(
  expr: &VExpr,
  env: &LeanEnv,
  callees: &BTreeMap<String, VType>,
  defs: &BTreeMap<String, String>,
) -> String {
  match expr {
    VExpr::Var(name) => lean_ident(name),
    // Parenthesized: a bare `-5` after an operator or in application
    // position parses unpredictably against Lean's unary `-`.
    VExpr::IntLit(value) if *value < 0 => format!("({value})"),
    VExpr::IntLit(value) => value.to_string(),
    VExpr::BoolLit(value) => value.to_string(),
    VExpr::Unary(VUnaryOp::Neg, operand) => {
      format!("(-{})", emit_term(operand, env, callees, defs))
    },
    VExpr::Unary(VUnaryOp::Not, operand) => {
      format!("(!{})", emit_term(operand, env, callees, defs))
    },
    VExpr::Binary(op, left, right) => {
      let left = emit_term(left, env, callees, defs);
      let right = emit_term(right, env, callees, defs);
      match op {
        VBinaryOp::Add => format!("({left} + {right})"),
        VBinaryOp::Sub => format!("({left} - {right})"),
        VBinaryOp::Mul => format!("({left} * {right})"),
        VBinaryOp::Div => format!("({left} / {right})"),
        VBinaryOp::Mod => format!("({left} % {right})"),
        VBinaryOp::Eq => format!("(decide ({left} = {right}))"),
        VBinaryOp::Ne => format!("(decide ({left} ≠ {right}))"),
        VBinaryOp::Lt => format!("(decide ({left} < {right}))"),
        VBinaryOp::Le => format!("(decide ({left} ≤ {right}))"),
        VBinaryOp::Gt => format!("(decide ({left} > {right}))"),
        VBinaryOp::Ge => format!("(decide ({left} ≥ {right}))"),
        VBinaryOp::And => format!("({left} && {right})"),
        VBinaryOp::Or => format!("({left} || {right})"),
      }
    },
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => format!(
      "(if {} then {} else {})",
      emit_term(cond, env, callees, defs),
      emit_term(then_branch, env, callees, defs),
      emit_term(else_branch, env, callees, defs)
    ),
    VExpr::Let { name, value, body } => {
      let value_ty = infer_lean_type(value, env, callees).unwrap_or(VType::Int);
      let mut inner: Vec<(String, VType)> = env.to_vec();
      inner.push((name.clone(), value_ty));
      format!(
        "(let {} := {}; {})",
        lean_ident(name),
        emit_term(value, env, callees, defs),
        emit_term(body, &inner, callees, defs)
      )
    },
    VExpr::Call { name, args } => {
      let mut out = resolve_call(name, defs);
      for arg in args {
        out.push(' ');
        out.push_str(&emit_term(arg, env, callees, defs));
      }
      out
    },
  }
}

fn emit_prop(
  expr: &VExpr,
  env: &LeanEnv,
  callees: &BTreeMap<String, VType>,
  defs: &BTreeMap<String, String>,
) -> String {
  match expr {
    VExpr::Binary(VBinaryOp::And, left, right) => format!(
      "({} ∧ {})",
      emit_prop(left, env, callees, defs),
      emit_prop(right, env, callees, defs)
    ),
    VExpr::Binary(VBinaryOp::Or, left, right) => format!(
      "({} ∨ {})",
      emit_prop(left, env, callees, defs),
      emit_prop(right, env, callees, defs)
    ),
    VExpr::Binary(op, left, right)
      if matches!(
        op,
        VBinaryOp::Eq
          | VBinaryOp::Ne
          | VBinaryOp::Lt
          | VBinaryOp::Le
          | VBinaryOp::Gt
          | VBinaryOp::Ge
      ) =>
    {
      let symbol = match op {
        VBinaryOp::Eq => "=",
        VBinaryOp::Ne => "≠",
        VBinaryOp::Lt => "<",
        VBinaryOp::Le => "≤",
        VBinaryOp::Gt => ">",
        _ => "≥",
      };
      format!(
        "({} {symbol} {})",
        emit_term(left, env, callees, defs),
        emit_term(right, env, callees, defs)
      )
    },
    VExpr::Unary(VUnaryOp::Not, operand) => {
      format!("(¬ {})", emit_prop(operand, env, callees, defs))
    },
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => format!(
      "(if {} then {} else {})",
      emit_prop(cond, env, callees, defs),
      emit_prop(then_branch, env, callees, defs),
      emit_prop(else_branch, env, callees, defs)
    ),
    VExpr::Let { name, value, body } => {
      let value_ty = infer_lean_type(value, env, callees).unwrap_or(VType::Int);
      let mut inner: Vec<(String, VType)> = env.to_vec();
      inner.push((name.clone(), value_ty));
      format!(
        "(let {} := {}; {})",
        lean_ident(name),
        emit_term(value, env, callees, defs),
        emit_prop(body, &inner, callees, defs)
      )
    },
    // Any other Bool-valued expression used as a proposition: coerce
    // the Bool term to the proposition `<term> = true`.
    other => format!("({} = true)", emit_term(other, env, callees, defs)),
  }
}

/// Renders an IR expression as a Lean 4 term (a value: `def` bodies and
/// operands). Bool-valued comparisons become `decide (…)` so the
/// result is a genuine `Bool`.
#[must_use]
pub fn emit_lean_term(expr: &VExpr) -> String {
  emit_term(expr, &[], &BTreeMap::new(), &BTreeMap::new())
}

/// Renders an IR expression as a Lean 4 proposition (theorem targets
/// and hypotheses): `∧`/`∨`/`¬`/`=`/`≠` with term operands.
#[must_use]
pub fn emit_lean_prop(expr: &VExpr) -> String {
  emit_prop(expr, &[], &BTreeMap::new(), &BTreeMap::new())
}

/// Renders an IR expression as Lean 4 in term context (see
/// [`emit_lean_term`]); kept for callers that emit `def` bodies.
#[must_use]
pub fn emit_lean_expr(expr: &VExpr) -> String {
  emit_lean_term(expr)
}

fn function_env(function: &VFunction) -> Vec<(String, VType)> {
  let mut env = function.params.clone();
  env.push(("result".to_owned(), function.return_type.clone()));
  env
}

/// Makes a name safe to use as a Lean identifier.
#[must_use]
pub fn lean_ident(name: &str) -> String {
  let cleaned: String = name
    .chars()
    .map(|c| {
      if c.is_alphanumeric() || c == '_' {
        c
      } else {
        '_'
      }
    })
    .collect();
  let cleaned = cleaned.trim_matches('_').to_owned();
  match cleaned.as_str() {
    "" => "x".to_owned(),
    "theorem" | "def" | "let" | "if" | "then" | "else" | "match" | "fun" => {
      format!("{cleaned}_")
    },
    _ if cleaned.chars().next().is_some_and(|c| c.is_ascii_digit()) => format!("v{cleaned}"),
    _ => cleaned,
  }
}

/// The Lean goal/theorem name for one clause: `<fn>_<clause>`.
#[must_use]
pub fn goal_name(function: &str, kind: &str, name: Option<&str>, index: usize) -> String {
  format!(
    "{}_{}",
    lean_ident(function),
    lean_ident(&clause_label(kind, name, index))
  )
}

fn hypotheses(
  function: &VFunction,
  callees: &BTreeMap<String, VType>,
  defs: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
  let env = function_env(function);
  let mut out = Vec::new();
  for (index, clause) in function.requires.iter().enumerate() {
    let Some(expr) = &clause.expr else { continue };
    let label = clause
      .name
      .clone()
      .unwrap_or_else(|| format!("req_{index}"));
    out.push((
      lean_ident(&format!("h_{label}")),
      emit_prop(expr, &env, callees, defs),
    ));
  }
  for (index, guard) in function
    .refinements
    .iter()
    .filter(|guard| !guard.is_return)
    .enumerate()
  {
    let Some(expr) = &guard.expr else { continue };
    out.push((
      lean_ident(&format!("h_ref_{index}")),
      emit_prop(expr, &env, callees, defs),
    ));
  }
  out
}

#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
fn theorem_for(
  function: &VFunction,
  callees: &BTreeMap<String, VType>,
  defs: &BTreeMap<String, String>,
  goal: &str,
  target_expr: &VExpr,
) -> (String, Vec<String>, String) {
  theorem_for_with_proof(function, callees, defs, goal, target_expr, "sorry")
}

#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
fn theorem_for_with_proof(
  function: &VFunction,
  callees: &BTreeMap<String, VType>,
  defs: &BTreeMap<String, String>,
  goal: &str,
  target_expr: &VExpr,
  proof: &str,
) -> (String, Vec<String>, String) {
  let params: Vec<String> = function
    .params
    .iter()
    .map(|(name, ty)| format!("({} : {})", lean_ident(name), ty.lean_name()))
    .collect();
  let hyps = hypotheses(function, callees, defs);
  let hypothesis_strings: Vec<String> = hyps
    .iter()
    .map(|(name, expr)| format!("{name} : {expr}"))
    .collect();
  let env = function_env(function);
  // `result` is never a theorem parameter, so it must never reach
  // the printed target unbound. With a body it is substituted by
  // the body; without one (the body is outside the supported
  // fragment, e.g. a `match`) it is bound to the call term
  // `_root_.<fn> <params>`, which states exactly the ensures about
  // the function's value and fails closed in Lean (no `def` is
  // emitted for a body-less function) instead of coasting on a
  // free `result`.
  let target = function.body.as_ref().map_or_else(
    || {
      let call = VExpr::Call {
        name: function.function.clone(),
        args: function
          .params
          .iter()
          .map(|(name, _)| VExpr::Var(name.clone()))
          .collect(),
      };
      emit_prop(
        &target_expr.substitute("result", &call),
        &env,
        callees,
        defs,
      )
    },
    |body| emit_prop(&target_expr.substitute("result", body), &env, callees, defs),
  );
  let mut header = format!("theorem {goal}");
  if !params.is_empty() {
    header.push(' ');
    header.push_str(&params.join(" "));
  }
  for hypothesis in &hypothesis_strings {
    header.push_str(&format!(" ({hypothesis})"));
  }
  header.push_str(&format!(" : {target} := by {proof}"));
  (header, hypothesis_strings, target)
}

/// Builds the open goal for one ensures/return clause of `function`.
#[must_use]
pub fn open_goal_for(
  function: &VFunction,
  kind: &str,
  name: Option<&str>,
  index: usize,
  clause_expr: &VExpr,
) -> OpenGoal {
  let goal = goal_name(&function.function, kind, name, index);
  let callees = callee_returns(std::slice::from_ref(function));
  let defs = callee_defs(std::slice::from_ref(function));
  let (skeleton, hypothesis_strings, target) =
    theorem_for(function, &callees, &defs, &goal, clause_expr);
  OpenGoal {
    file: function.file.clone(),
    function: function.function.clone(),
    goal_name: goal,
    hypotheses: hypothesis_strings,
    target,
    lean_skeleton: skeleton,
  }
}

/// Renders one ensures theorem with its honesty label (G11).
///
/// An obligation the receipt marks `proven` gets the candidate
/// tactic proof ([`candidate_proof`]) — but only once a real Lean
/// check of that exact script passed, so the emitted file checks
/// clean — preceded by a `PROVEN` comment naming the solver
/// status. Everything else (unproven, or proven by SMT with no
/// Lean proof found, or no Lean binary available to check) keeps
/// `by sorry` preceded by a `STUB` comment, so a sorry-stub is
/// never mistaken for a proven theorem. Discharge retains only
/// the SMT verdict (unsat/sat/…), no proof term, so the Lean proof
/// is re-attempted here rather than transcribed.
#[allow(
  clippy::format_push_string,
  clippy::too_many_arguments,
  reason = "one formatted append per line; the emit context is threaded explicitly"
)]
fn clause_theorem(
  receipt: &VerificationReceipt,
  functions: &[VFunction],
  function: &VFunction,
  callees: &BTreeMap<String, VType>,
  defs: &BTreeMap<String, String>,
  goal: &str,
  obligation_name: Option<&str>,
  expr: &VExpr,
) -> String {
  let obligation = receipt.obligations.iter().find(|obligation| {
    obligation.kind == "ensures"
      && obligation.function == function.function
      && obligation.name.as_deref() == obligation_name
  });
  let proven = obligation.is_some_and(|obligation| obligation.status == "proven");
  let mut out = String::new();
  if proven
    && try_prove_obligation(
      &LocalLeanChecker::default(),
      functions,
      function,
      goal,
      expr,
    ) == LeanCheckResult::Proven
  {
    let solver_status = obligation
      .and_then(|obligation| obligation.solver_status.as_deref())
      .unwrap_or("proven");
    out.push_str(&format!(
      "-- PROVEN by togi verify (solver_status: {solver_status}); proof checked with lean.\n"
    ));
    let proof = candidate_proof(functions);
    let (skeleton, _, _) = theorem_for_with_proof(function, callees, defs, goal, expr, &proof);
    out.push_str(&skeleton);
  } else if proven {
    let solver_status = obligation
      .and_then(|obligation| obligation.solver_status.as_deref())
      .unwrap_or("proven");
    out.push_str(&format!(
      "-- STUB: proven by togi SMT (solver_status: {solver_status}) but no Lean proof was found; the sorry below is a placeholder.\n"
    ));
    let (skeleton, _, _) = theorem_for(function, callees, defs, goal, expr);
    out.push_str(&skeleton);
  } else {
    out.push_str("-- STUB: unproven obligation; the sorry below is a placeholder.\n");
    let (skeleton, _, _) = theorem_for(function, callees, defs, goal, expr);
    out.push_str(&skeleton);
  }
  out
}

/// Generates a Lean 4 module for `functions`: one `def` per pure
/// function and one labeled theorem per ensures obligation
/// (`PROVEN` with a Lean-checked tactic proof, or `STUB` with
/// `by sorry`; see `clause_theorem`).
#[must_use]
#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
pub fn emit_lean_module(receipt: &VerificationReceipt, functions: &[VFunction]) -> String {
  let mut out = String::from(
    "-- Generated by `togi verify --emit-lean` (ADR-0029).\nset_option linter.unusedVariables false\n\n",
  );
  let callees = callee_returns(functions);
  let defs = callee_defs(functions);
  for function in functions {
    let Some(body) = &function.body else { continue };
    let params: Vec<String> = function
      .params
      .iter()
      .map(|(name, ty)| format!("({} : {})", lean_ident(name), ty.lean_name()))
      .collect();
    let ret = function.return_type.lean_name();
    let name = lean_ident(&function.function);
    let env = function_env(function);
    let body_term = emit_term(body, &env, &callees, &defs);
    if params.is_empty() {
      out.push_str(&format!("def {name} : {ret} := {body_term}\n\n"));
    } else {
      out.push_str(&format!(
        "def {name} {} : {ret} := {body_term}\n\n",
        params.join(" ")
      ));
    }
    for (index, clause) in function.ensures.iter().enumerate() {
      let Some(expr) = &clause.expr else { continue };
      let goal = goal_name(&function.function, "ensures", clause.name.as_deref(), index);
      let skeleton = clause_theorem(
        receipt,
        functions,
        function,
        &callees,
        &defs,
        &goal,
        clause.name.as_deref(),
        expr,
      );
      out.push_str(&skeleton);
      out.push_str("\n\n");
    }
    for guard in &function.refinements {
      if !guard.is_return {
        continue;
      }
      let Some(expr) = &guard.expr else { continue };
      let goal = goal_name(&function.function, "ensures", Some("return"), 0);
      let skeleton = clause_theorem(
        receipt,
        functions,
        function,
        &callees,
        &defs,
        &goal,
        Some("return"),
        expr,
      );
      out.push_str(&skeleton);
      out.push_str("\n\n");
    }
  }
  out
}

/// Generates the Lean 4 module for one source file.
#[must_use]
pub fn emit_lean_for_file(
  receipt: &VerificationReceipt,
  functions: &[VFunction],
  file: &str,
) -> String {
  let selected: Vec<VFunction> = functions
    .iter()
    .filter(|function| function.file == file)
    .cloned()
    .collect();
  emit_lean_module(receipt, &selected)
}

/// Renders the axioms manifest (`axioms.json`) as JSON.
#[must_use]
#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
pub fn axioms_json(axioms: &[AxiomEntry]) -> String {
  let mut entries = String::from("[");
  for (index, axiom) in axioms.iter().enumerate() {
    if index > 0 {
      entries.push(',');
    }
    entries.push_str(&format!(
      "{{\"file\":{},\"function\":{},\"callee\":{},\"reason\":{}}}",
      crate::json_string(&axiom.file),
      crate::json_string(&axiom.function),
      crate::json_string(&axiom.callee),
      crate::json_string(&axiom.reason),
    ));
  }
  entries.push(']');
  entries
}

#[cfg(test)]
mod tests;
