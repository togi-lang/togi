use std::collections::{BTreeMap, BTreeSet};

use togi_kernel::MAX_SAFE_INTEGER;

use crate::ir::{VBinaryOp, VContract, VExpr, VFunction, VType, VUnaryOp};

/// The safe-integer range condition `expr` (already rendered) must
/// satisfy for exact-integer SMT reasoning to match IEEE-754 double
/// arithmetic: `-(2^53 - 1) <= expr <= 2^53 - 1`
/// (`togi_kernel::MAX_SAFE_INTEGER`, the same bound the type checker
/// applies to integer literals, ADR-0017). Runtime guarantees no
/// more than that for a plain `Int` parameter or `+`/`-`/`*` result:
/// codegen emits the bare JavaScript operators with no overflow
/// guard, and only `Decode` / `Int::from` boundaries check
/// `Number.isSafeInteger`. An `Int` value outside this range (e.g.
/// `2^53`) makes `x + 1 == x` in JavaScript while SMT `Int`
/// arithmetic is exact, so an obligation proved over unbounded
/// `Int`s does not transfer to the emitted program.
fn int_range_condition(rendered: &str) -> String {
  format!("(and (>= {rendered} (- {MAX_SAFE_INTEGER})) (<= {rendered} {MAX_SAFE_INTEGER}))")
}

/// An execution context (the conjunction of branch/short-circuit
/// conditions under which an expression evaluates) together with
/// the `let`-scope depth in effect when it was created: conditions
/// created at depth `d` may reference the first `d` scope binders,
/// so the implication must sit inside those binders but outside
/// any inner binder entered afterwards (which might shadow a name
/// the context reads — see `scoped_contextual_condition`).
struct RangeContext {
  expr: VExpr,
  scope_depth: usize,
}

fn and_context(context: Option<&RangeContext>, added: VExpr, scope_depth: usize) -> RangeContext {
  let expr = match context {
    None => added,
    Some(existing) => VExpr::Binary(
      VBinaryOp::And,
      Box::new(existing.expr.clone()),
      Box::new(added),
    ),
  };
  RangeContext { expr, scope_depth }
}

/// Safe-range conditions split by role. Conditions on the
/// *inputs* of arithmetic — the declared `Int` variables feeding
/// an arithmetic node — are hypotheses: at runtime those values
/// are already-representable doubles or the obligation's guards
/// reject them, and exact-integer reasoning only transfers when
/// they lie in the safe range, so the script assumes it. Conditions
/// on *computed* values — arithmetic nodes themselves, and the
/// `result` variable when it feeds arithmetic — stay in the
/// negated goal: the obligation must prove the emitted JavaScript
/// stays in the safe range, never assume it.
#[derive(Default)]
struct RangeConditions {
  hypotheses: Vec<String>,
  goal: Vec<String>,
}

impl RangeConditions {
  fn push_hypothesis(&mut self, condition: String) {
    if !self.hypotheses.contains(&condition) {
      self.hypotheses.push(condition);
    }
  }

  fn push_goal(&mut self, condition: String) {
    if !self.goal.contains(&condition) {
      self.goal.push(condition);
    }
  }
}

/// Wraps `condition` in the `let` binders in scope where it was
/// collected, so a condition mentioning a let-bound variable
/// (e.g. the overflow guard for `y + 1` under `let y = abs_val(x)`)
/// stays well-scoped instead of referencing `y` free at the top
/// level of the script. Binders are applied innermost-first, so
/// the outermost `let` ends up outermost, matching lexical scope.
fn scope_condition(scope: &[(String, String)], condition: String) -> String {
  scope.iter().rev().fold(condition, |text, (name, value)| {
    format!("(let (({name} {value})) {text})")
  })
}

/// Wraps `condition` in the implication from `context` (when there
/// is one) and in the `let` binders in scope where it was collected
/// (see [`scope_condition`]), splitting the binders at the depth
/// the context was created: the implication sits *outside* the
/// inner binders entered after the context (an inner `let x` must
/// not capture the outer `x` the context reads) and *inside* the
/// binders already in scope then (which the context may itself
/// reference, e.g. a branch condition under `let y = …` reading
/// `y`). The condition itself sits inside every binder.
fn scoped_contextual_condition(
  scope: &[(String, String)],
  context: Option<&RangeContext>,
  condition: String,
) -> String {
  match context {
    None => scope_condition(scope, condition),
    Some(context) => {
      let depth = context.scope_depth.min(scope.len());
      let inner = scope_condition(&scope[depth ..], condition);
      let implied = format!("(=> {} {inner})", emit_smt_expr(&context.expr));
      scope_condition(&scope[.. depth], implied)
    },
  }
}

/// Adds the safe-range condition for a free variable occurring as
/// a direct operand of an arithmetic node, when the variable is
/// one of `bound_vars` (the free `Int` vars the script declares)
/// at an `Int` type. Variables used only in comparisons get no
/// condition: comparing doubles is exact for every representable
/// value (`2^53 > 0` in JavaScript, like in SMT), so bounding a
/// comparison-only variable — e.g. a loop bound `n` in
/// `0 <= n` at initiation — would refute true obligations
/// through the range conjunct alone. Only arithmetic, where
/// rounding at `2^53` can change the result (`x + 1 == x`),
/// needs the operand (and result) in the safe range. An input
/// variable's condition is a hypothesis (see
/// [`RangeConditions`]); `result` is a computed value, so its
/// condition stays in the negated goal.
fn collect_operand_var_condition(
  operand: &VExpr,
  env: &[(String, VType)],
  bound_vars: &BTreeSet<String>,
  context: Option<&RangeContext>,
  scope: &[(String, String)],
  out: &mut RangeConditions,
) {
  if let VExpr::Var(name) = operand
    && bound_vars.contains(name)
    && matches!(lookup_declared_type(env, name), Some(VType::Int))
  {
    let condition = scoped_contextual_condition(
      scope,
      context,
      int_range_condition(&sanitize_smt_name(name)),
    );
    if name == "result" {
      out.push_goal(condition);
    } else {
      out.push_hypothesis(condition);
    }
  }
}

/// Collects safe-range conditions for every `Int` arithmetic node
/// (`+`, `-`, `*`, unary `-`, integer literal) that executes when
/// `expr` runs under `context`, as described on
/// [`int_range_condition`], plus the free-variable operands of
/// those nodes (see [`collect_operand_var_condition`]), with
/// input-operand conditions split into hypotheses and computed
/// conditions into the negated goal (see [`RangeConditions`]);
/// every condition is wrapped in the `let` binders in scope at
/// its node (see [`scope_condition`]). Branch
/// conditions refine the context for `if` branches and `&&`/`||`
/// right operands, which JavaScript evaluates conditionally;
/// subexpressions of a call are collected (arguments evaluate),
/// and a node *containing* a call still contributes its own
/// safe-range goal: the call term is declared by `declare_calls`
/// and constrained by instantiated callee contracts where
/// available, so the caller must prove the arithmetic result in
/// range from those hypotheses (a contract stating no upper bound
/// simply does not prove it). The callee's *internal* arithmetic
/// remains its own obligation's concern.
#[allow(
  clippy::too_many_arguments,
  reason = "one recursive walk over an obligation expression with its context and bound vars"
)]
fn collect_int_range_conditions(
  expr: &VExpr,
  env: &[(String, VType)],
  bound_vars: &BTreeSet<String>,
  context: Option<&RangeContext>,
  scope: &[(String, String)],
  out: &mut RangeConditions,
) {
  match expr {
    VExpr::Var(_) | VExpr::BoolLit(_) => {},
    VExpr::IntLit(value) =>
      if !togi_kernel::is_safe_int(*value) {
        let condition =
          scoped_contextual_condition(scope, context, int_range_condition(&emit_smt_expr(expr)));
        out.push_goal(condition);
      },
    VExpr::Unary(VUnaryOp::Neg, operand) => {
      if infer_smt_type(expr, env) == Some(VType::Int) {
        let condition =
          scoped_contextual_condition(scope, context, int_range_condition(&emit_smt_expr(expr)));
        out.push_goal(condition);
        collect_operand_var_condition(operand, env, bound_vars, context, scope, out);
      }
      collect_int_range_conditions(operand, env, bound_vars, context, scope, out);
    },
    VExpr::Unary(VUnaryOp::Not, operand) => {
      collect_int_range_conditions(operand, env, bound_vars, context, scope, out);
    },
    VExpr::Binary(op, left, right) => match op {
      VBinaryOp::Add | VBinaryOp::Sub | VBinaryOp::Mul => {
        if infer_smt_type(expr, env) == Some(VType::Int) {
          let condition =
            scoped_contextual_condition(scope, context, int_range_condition(&emit_smt_expr(expr)));
          out.push_goal(condition);
          collect_operand_var_condition(left, env, bound_vars, context, scope, out);
          collect_operand_var_condition(right, env, bound_vars, context, scope, out);
        }
        collect_int_range_conditions(left, env, bound_vars, context, scope, out);
        collect_int_range_conditions(right, env, bound_vars, context, scope, out);
      },
      VBinaryOp::And => {
        collect_int_range_conditions(left, env, bound_vars, context, scope, out);
        let right_context = and_context(context, (**left).clone(), scope.len());
        collect_int_range_conditions(right, env, bound_vars, Some(&right_context), scope, out);
      },
      VBinaryOp::Or => {
        collect_int_range_conditions(left, env, bound_vars, context, scope, out);
        let right_context = and_context(
          context,
          VExpr::Unary(VUnaryOp::Not, Box::new((**left).clone())),
          scope.len(),
        );
        collect_int_range_conditions(right, env, bound_vars, Some(&right_context), scope, out);
      },
      _ => {
        collect_int_range_conditions(left, env, bound_vars, context, scope, out);
        collect_int_range_conditions(right, env, bound_vars, context, scope, out);
      },
    },
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => {
      collect_int_range_conditions(cond, env, bound_vars, context, scope, out);
      let then_context = and_context(context, (**cond).clone(), scope.len());
      collect_int_range_conditions(
        then_branch,
        env,
        bound_vars,
        Some(&then_context),
        scope,
        out,
      );
      let else_context = and_context(
        context,
        VExpr::Unary(VUnaryOp::Not, Box::new((**cond).clone())),
        scope.len(),
      );
      collect_int_range_conditions(
        else_branch,
        env,
        bound_vars,
        Some(&else_context),
        scope,
        out,
      );
    },
    VExpr::Let { name, value, body } => {
      collect_int_range_conditions(value, env, bound_vars, context, scope, out);
      let value_ty = infer_smt_type(value, env).unwrap_or(VType::Int);
      let mut inner: Vec<(String, VType)> = env.to_vec();
      inner.push((name.clone(), value_ty));
      let mut inner_scope: Vec<(String, String)> = scope.to_vec();
      inner_scope.push((sanitize_smt_name(name), emit_smt_expr(value)));
      // A `let` binder that shadows a declared variable rebinds the
      // name: occurrences in the body denote the let value, a
      // computed value, never the declared input. Removing the name
      // from `bound_vars` keeps its operand condition out of the
      // hypotheses (where it would assert the let value safe and
      // prove obligations vacuously — e.g. `let x = 2^53; ensures
      // false`); the arithmetic nodes using it still contribute
      // scoped goal conditions on the let value itself.
      let mut inner_bound_vars = bound_vars.clone();
      inner_bound_vars.remove(name);
      collect_int_range_conditions(body, &inner, &inner_bound_vars, context, &inner_scope, out);
    },
    VExpr::Call { args, .. } =>
      for arg in args {
        collect_int_range_conditions(arg, env, bound_vars, context, scope, out);
      },
  }
}

/// The negated-goal assertion for one obligation: the clause must
/// hold *and* every executed `Int` arithmetic node must lie in
/// the safe range (see [`collect_int_range_conditions`]; the
/// declared variables feeding those nodes are asserted separately
/// as hypotheses — see [`RangeConditions`]).
/// Comparison-only variables are not bounded. `unsat` then proves the clause under
/// the runtime-enforced hypotheses with all arithmetic exact in
/// doubles; `sat` is a counterexample or an out-of-safe-range
/// witness, never a proof. Without the range conjuncts, SMT would
/// prove e.g. `x + 1 > x` for every `Int` `x`, which is false in
/// the emitted JavaScript at `x = 2^53`.
fn negated_goal_assert(clause: &VExpr, range_conditions: &[String]) -> String {
  let clause_smt = emit_smt_expr(clause);
  if range_conditions.is_empty() {
    format!("(assert (not {clause_smt}))\n")
  } else {
    format!(
      "(assert (not (and {clause_smt} {})))\n",
      range_conditions.join(" ")
    )
  }
}

/// Asserts the input-operand safe-range hypotheses (see
/// [`RangeConditions`]) ahead of the negated goal.
#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
fn assert_range_hypotheses(range_conditions: &RangeConditions, out: &mut String) {
  for hypothesis in &range_conditions.hypotheses {
    out.push_str(&format!("(assert {hypothesis})\n"));
  }
}

/// Whether `expr` contains `/` or `%`.
///
/// Codegen lowers both to the JavaScript operators (`crates/togi_codegen`
/// `binary_operator`): `/` is floating-point division and `%` truncates
/// toward zero, whereas SMT-LIB `div`/`mod` are Euclidean. Neither can be
/// modelled soundly for every operand (float division can be fractional,
/// division by zero is `Infinity`/`NaN` at runtime), so proof obligations
/// and `requires` checks containing either operator are not emitted and
/// stay runtime-guarded.
#[must_use]
pub fn contains_div_or_mod(expr: &VExpr) -> bool {
  match expr {
    VExpr::Binary(VBinaryOp::Div | VBinaryOp::Mod, _, _) => true,
    VExpr::Var(_) | VExpr::IntLit(_) | VExpr::BoolLit(_) => false,
    VExpr::Unary(_, operand) => contains_div_or_mod(operand),
    VExpr::Binary(_, left, right) => contains_div_or_mod(left) || contains_div_or_mod(right),
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } =>
      contains_div_or_mod(cond)
        || contains_div_or_mod(then_branch)
        || contains_div_or_mod(else_branch),
    VExpr::Let { value, body, .. } => contains_div_or_mod(value) || contains_div_or_mod(body),
    VExpr::Call { args, .. } => args.iter().any(contains_div_or_mod),
  }
}

/// Renders an IR expression as SMT-LIB 2.
///
/// `/` and `%` are rendered as bare Euclidean `div`/`mod`, which do
/// not match JavaScript semantics (see [`contains_div_or_mod`]);
/// proof-obligation emission refuses scripts containing them, so
/// this rendering is never relied on for a verdict.
#[must_use]
pub fn emit_smt_expr(expr: &VExpr) -> String {
  match expr {
    VExpr::Var(name) => sanitize_smt_name(name),
    VExpr::IntLit(value) =>
      if *value < 0 {
        format!("(- {})", value.unsigned_abs())
      } else {
        value.to_string()
      },
    VExpr::BoolLit(value) => value.to_string(),
    VExpr::Unary(VUnaryOp::Neg, operand) => format!("(- {})", emit_smt_expr(operand)),
    VExpr::Unary(VUnaryOp::Not, operand) => format!("(not {})", emit_smt_expr(operand)),
    VExpr::Binary(op, left, right) => {
      let left_smt = emit_smt_expr(left);
      let right_smt = emit_smt_expr(right);
      let symbol = match op {
        VBinaryOp::Add => "+",
        VBinaryOp::Sub => "-",
        VBinaryOp::Mul => "*",
        VBinaryOp::Div => "div",
        VBinaryOp::Mod => "mod",
        VBinaryOp::Eq => "=",
        VBinaryOp::Ne => "distinct",
        VBinaryOp::Lt => "<",
        VBinaryOp::Le => "<=",
        VBinaryOp::Gt => ">",
        VBinaryOp::Ge => ">=",
        VBinaryOp::And => "and",
        VBinaryOp::Or => "or",
      };
      format!("({symbol} {left_smt} {right_smt})")
    },
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => format!(
      "(ite {} {} {})",
      emit_smt_expr(cond),
      emit_smt_expr(then_branch),
      emit_smt_expr(else_branch)
    ),
    VExpr::Let { name, value, body } => {
      format!(
        "(let (({} {})) {})",
        sanitize_smt_name(name),
        emit_smt_expr(value),
        emit_smt_expr(body)
      )
    },
    VExpr::Call { name, args } => {
      let mut out = format!("({}", sanitize_smt_name(name));
      for arg in args {
        out.push(' ');
        out.push_str(&emit_smt_expr(arg));
      }
      out.push(')');
      out
    },
  }
}

/// Makes a name safe to use as an SMT-LIB 2 symbol.
#[must_use]
pub fn sanitize_smt_name(name: &str) -> String {
  let cleaned: String = name
    .chars()
    .map(|c| {
      if c.is_alphanumeric() || c == '_' || c == '-' {
        c
      } else {
        '_'
      }
    })
    .collect();
  let cleaned = cleaned.trim_matches('_').to_owned();
  if cleaned.is_empty() {
    "x".to_owned()
  } else if cleaned.chars().next().is_some_and(|c| c.is_ascii_digit()) {
    format!("v{cleaned}")
  } else {
    cleaned
  }
}

/// Emits `(declare-sort <sort> 0)` for an opaque type's sort, unless
/// it was already declared in this script: redeclaring a sort is an
/// error in Z3, and every opaque sort must be declared before its
/// first use (a parameter, `result`, or a `declare-fun`).
#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
fn declare_opaque_sort(ty: &VType, declared_sorts: &mut BTreeSet<String>, out: &mut String) {
  if let VType::Opaque(_) = ty {
    let sort = ty.smt_name();
    if declared_sorts.insert(sort.clone()) {
      out.push_str(&format!("(declare-sort {sort} 0)\n"));
    }
  }
}

#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
fn header(function: &VFunction, declared_sorts: &mut BTreeSet<String>, out: &mut String) {
  out.push_str("(set-logic ALL)\n");
  for (_, ty) in &function.params {
    declare_opaque_sort(ty, declared_sorts, out);
  }
  declare_opaque_sort(&function.return_type, declared_sorts, out);
  for (name, ty) in &function.params {
    if name == "result" {
      continue;
    }
    out.push_str(&format!(
      "(declare-const {} {})\n",
      sanitize_smt_name(name),
      ty.smt_name()
    ));
  }
}

fn infer_smt_type(expr: &VExpr, env: &[(String, VType)]) -> Option<VType> {
  match expr {
    // Innermost binding wins: environments push `let` binders at
    // the end, so a shadowed name must resolve to the binder, not
    // to an outer parameter of the same name.
    VExpr::Var(name) => env
      .iter()
      .rev()
      .find(|(entry, _)| entry == name)
      .map(|(_, ty)| ty.clone()),
    VExpr::IntLit(_) => Some(VType::Int),
    VExpr::BoolLit(_) | VExpr::Unary(VUnaryOp::Not, _) => Some(VType::Bool),
    VExpr::Unary(VUnaryOp::Neg, operand) =>
      Some(infer_smt_type(operand, env).unwrap_or(VType::Int)),
    VExpr::Binary(op, left, right) => match op {
      VBinaryOp::Add | VBinaryOp::Sub | VBinaryOp::Mul | VBinaryOp::Div | VBinaryOp::Mod => Some(
        infer_smt_type(left, env)
          .or_else(|| infer_smt_type(right, env))
          .unwrap_or(VType::Int),
      ),
      _ => Some(VType::Bool),
    },
    VExpr::If {
      then_branch,
      else_branch,
      ..
    } => infer_smt_type(then_branch, env).or_else(|| infer_smt_type(else_branch, env)),
    VExpr::Let { name, value, body } => {
      let value_ty = infer_smt_type(value, env).unwrap_or(VType::Int);
      let mut inner: Vec<(String, VType)> = env.to_vec();
      inner.push((name.clone(), value_ty));
      infer_smt_type(body, &inner)
    },
    VExpr::Call { .. } => None,
  }
}

/// A called function's inferred signature, as IR types (rendered to
/// sorts only at `declare-fun` time, so an opaque argument or return
/// type keeps its own `TogiOpaque_…` sort instead of collapsing to
/// `Int`).
type CallSignature = (Vec<VType>, VType);

fn record_call(
  signatures: &mut BTreeMap<String, CallSignature>,
  name: &str,
  args: &[VType],
  ret: &VType,
) {
  // The first recording wins. There is no `Int`-sentinel upgrade: a
  // declared `Int` is a real type, not a placeholder for "unknown"
  // (inference defaults unknown types to `Int` before this point —
  // see `collect_call` — while a declared opaque type arrives here
  // as `VType::Opaque`, never conflated with that default).
  signatures
    .entry(name.to_owned())
    .or_insert_with(|| (args.to_vec(), ret.clone()));
}

/// The type `name` must have at its uses in `expr`, given the type
/// `expr` itself is expected to have. Looking through the use sites
/// lets a `let y = f(flag); y` (where `y` is used where a `Bool` is
/// expected) type the call `f(flag)` as returning `Bool` instead of
/// defaulting to `Int`.
fn infer_usage_type(
  name: &str,
  expr: &VExpr,
  expected: Option<VType>,
  env: &[(String, VType)],
  signatures: &BTreeMap<String, CallSignature>,
) -> Option<VType> {
  match expr {
    VExpr::Var(used) => (used == name).then_some(expected).flatten(),
    VExpr::IntLit(_) | VExpr::BoolLit(_) => None,
    VExpr::Unary(VUnaryOp::Neg, operand) => infer_usage_type(
      name,
      operand,
      expected.or(Some(VType::Int)),
      env,
      signatures,
    ),
    VExpr::Unary(VUnaryOp::Not, operand) =>
      infer_usage_type(name, operand, Some(VType::Bool), env, signatures),
    VExpr::Binary(op, left, right) => match op {
      VBinaryOp::And | VBinaryOp::Or =>
        infer_usage_type(name, left, Some(VType::Bool), env, signatures)
          .or_else(|| infer_usage_type(name, right, Some(VType::Bool), env, signatures)),
      VBinaryOp::Eq | VBinaryOp::Ne => infer_usage_type(
        name,
        left,
        infer_smt_type_with_signatures(right, env, signatures),
        env,
        signatures,
      )
      .or_else(|| {
        infer_usage_type(
          name,
          right,
          infer_smt_type_with_signatures(left, env, signatures),
          env,
          signatures,
        )
      }),
      VBinaryOp::Lt
      | VBinaryOp::Le
      | VBinaryOp::Gt
      | VBinaryOp::Ge
      | VBinaryOp::Add
      | VBinaryOp::Sub
      | VBinaryOp::Mul
      | VBinaryOp::Div
      | VBinaryOp::Mod => {
        let left_expected =
          infer_smt_type_with_signatures(right, env, signatures).or_else(|| expected.clone());
        let right_expected =
          infer_smt_type_with_signatures(left, env, signatures).or_else(|| expected.clone());
        infer_usage_type(name, left, left_expected, env, signatures)
          .or_else(|| infer_usage_type(name, right, right_expected, env, signatures))
      },
    },
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => infer_usage_type(name, cond, Some(VType::Bool), env, signatures)
      .or_else(|| infer_usage_type(name, then_branch, expected.clone(), env, signatures))
      .or_else(|| infer_usage_type(name, else_branch, expected, env, signatures)),
    VExpr::Let {
      name: inner_name,
      value,
      body,
    } => {
      let value_ty = infer_usage_type(inner_name, body, expected.clone(), env, signatures)
        .or_else(|| infer_smt_type(value, env));
      if inner_name == name {
        // `body` uses the inner binding; only `value` sees `name`.
        infer_usage_type(name, value, value_ty, env, signatures)
      } else {
        infer_usage_type(name, value, value_ty.clone(), env, signatures).or_else(|| {
          let mut inner: Vec<(String, VType)> = env.to_vec();
          inner.push((inner_name.clone(), value_ty.unwrap_or(VType::Int)));
          infer_usage_type(name, body, expected, &inner, signatures)
        })
      }
    },
    VExpr::Call { name: callee, args } => {
      let known = signatures.get(callee);
      args.iter().enumerate().find_map(|(index, arg)| {
        let arg_expected = known
          .and_then(|(arg_types, _)| arg_types.get(index))
          .cloned();
        infer_usage_type(name, arg, arg_expected, env, signatures)
      })
    },
  }
}

/// `infer_smt_type` extended with already-recorded call signatures,
/// so a call whose return sort is known types its result.
fn infer_smt_type_with_signatures(
  expr: &VExpr,
  env: &[(String, VType)],
  signatures: &BTreeMap<String, CallSignature>,
) -> Option<VType> {
  match expr {
    VExpr::Call { name, .. } => signatures.get(name).map(|(_, ret)| ret.clone()),
    VExpr::If {
      then_branch,
      else_branch,
      ..
    } => infer_smt_type_with_signatures(then_branch, env, signatures)
      .or_else(|| infer_smt_type_with_signatures(else_branch, env, signatures)),
    VExpr::Let { name, value, body } => {
      let value_ty = infer_smt_type_with_signatures(value, env, signatures)
        .or_else(|| infer_usage_type(name, body, None, env, signatures))
        .unwrap_or(VType::Int);
      let mut inner: Vec<(String, VType)> = env.to_vec();
      inner.push((name.clone(), value_ty));
      infer_smt_type_with_signatures(body, &inner, signatures)
    },
    _ => infer_smt_type(expr, env),
  }
}

fn collect_call(
  name: &str,
  args: &[VExpr],
  expected: Option<VType>,
  env: &[(String, VType)],
  signatures: &mut BTreeMap<String, CallSignature>,
) {
  let existing = signatures.get(name).cloned();
  let arg_types: Vec<VType> = args
    .iter()
    .enumerate()
    .map(|(index, arg)| {
      infer_smt_type(arg, env)
        .or_else(|| {
          existing
            .as_ref()
            .and_then(|(known, _)| known.get(index).cloned())
        })
        .unwrap_or(VType::Int)
    })
    .collect();
  let ret = expected
    .or_else(|| existing.as_ref().map(|(_, ret)| ret.clone()))
    .unwrap_or(VType::Int);
  record_call(signatures, name, &arg_types, &ret);
  let recorded = signatures.get(name).cloned();
  for (index, arg) in args.iter().enumerate() {
    let arg_expected = recorded
      .as_ref()
      .and_then(|(known, _)| known.get(index).cloned());
    collect_calls(arg, arg_expected, env, signatures);
  }
}

fn collect_calls(
  expr: &VExpr,
  expected: Option<VType>,
  env: &[(String, VType)],
  signatures: &mut BTreeMap<String, CallSignature>,
) {
  match expr {
    VExpr::Var(_) | VExpr::IntLit(_) | VExpr::BoolLit(_) => {},
    VExpr::Unary(VUnaryOp::Neg, operand) => {
      let operand_expected = infer_smt_type(operand, env)
        .or(expected)
        .or(Some(VType::Int));
      collect_calls(operand, operand_expected, env, signatures);
    },
    VExpr::Unary(VUnaryOp::Not, operand) =>
      collect_calls(operand, Some(VType::Bool), env, signatures),
    VExpr::Binary(op, left, right) => match op {
      VBinaryOp::And | VBinaryOp::Or => {
        collect_calls(left, Some(VType::Bool), env, signatures);
        collect_calls(right, Some(VType::Bool), env, signatures);
      },
      VBinaryOp::Eq | VBinaryOp::Ne => {
        collect_calls(
          left,
          infer_smt_type(right, env).or(Some(VType::Int)),
          env,
          signatures,
        );
        collect_calls(
          right,
          infer_smt_type(left, env).or(Some(VType::Int)),
          env,
          signatures,
        );
      },
      VBinaryOp::Lt
      | VBinaryOp::Le
      | VBinaryOp::Gt
      | VBinaryOp::Ge
      | VBinaryOp::Add
      | VBinaryOp::Sub
      | VBinaryOp::Mul
      | VBinaryOp::Div
      | VBinaryOp::Mod => {
        let left_expected = infer_smt_type(right, env)
          .or_else(|| expected.clone())
          .or(Some(VType::Int));
        let right_expected = infer_smt_type(left, env)
          .or_else(|| expected.clone())
          .or(Some(VType::Int));
        collect_calls(left, left_expected, env, signatures);
        collect_calls(right, right_expected, env, signatures);
      },
    },
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => {
      collect_calls(cond, Some(VType::Bool), env, signatures);
      collect_calls(then_branch, expected.clone(), env, signatures);
      collect_calls(else_branch, expected, env, signatures);
    },
    VExpr::Let { name, value, body } => {
      // A call in `value` whose sort is not yet known (e.g.
      // `let y = f(flag); y`) takes its expected type from the uses
      // of `name` in `body`, so `f` is declared `(Bool) -> Bool`.
      let usage_ty = infer_usage_type(name, body, expected.clone(), env, signatures);
      let value_expected = infer_smt_type(value, env).or(usage_ty);
      collect_calls(value, value_expected.clone(), env, signatures);
      let value_ty = infer_smt_type_with_signatures(value, env, signatures)
        .or(value_expected)
        .unwrap_or(VType::Int);
      let mut inner: Vec<(String, VType)> = env.to_vec();
      inner.push((name.clone(), value_ty));
      collect_calls(body, expected.clone(), &inner, signatures);
      // Collecting the body may have refined a known signature for
      // `value`; re-collect it once so the refinement sticks.
      if let Some(refined) = infer_usage_type(name, body, expected, env, signatures)
        && infer_smt_type(value, env).is_none()
      {
        collect_calls(value, Some(refined), env, signatures);
      }
    },
    VExpr::Call { name, args } => collect_call(name, args, expected, env, signatures),
  }
}

/// Declares every function called by `roots`, with argument and return
/// sorts inferred from the call sites (the expected type of each root
/// is the sort a call at its head must produce).
#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
fn declare_calls(
  function: &VFunction,
  roots: &[(&VExpr, Option<VType>)],
  declared_sorts: &mut BTreeSet<String>,
  out: &mut String,
) {
  let mut env = function.params.clone();
  env.push(("result".to_owned(), function.return_type.clone()));
  let mut signatures: BTreeMap<String, CallSignature> = BTreeMap::new();
  for (expr, expected) in roots {
    collect_calls(expr, (*expected).clone(), &env, &mut signatures);
  }
  // Opaque sorts a signature introduces (not already declared for a
  // parameter or the return type) must precede their `declare-fun`.
  for (args, ret) in signatures.values() {
    for ty in args {
      declare_opaque_sort(ty, declared_sorts, out);
    }
    declare_opaque_sort(ret, declared_sorts, out);
  }
  for (name, (args, ret)) in signatures {
    let arg_sorts: Vec<String> = args.iter().map(VType::smt_name).collect();
    out.push_str(&format!(
      "(declare-fun {} ({}) {})\n",
      sanitize_smt_name(&name),
      arg_sorts.join(" "),
      ret.smt_name()
    ));
  }
}

/// The plain (last `::` segment) name of a possibly qualified name.
fn plain_segment(name: &str) -> &str {
  name.rsplit("::").next().unwrap_or(name)
}

/// One callee contract instantiated at one call site: the callee's
/// premises (its `#[requires]` plus parameter refinements, with
/// the actual arguments substituted) and one `ensures` conclusion
/// (with `result` bound to the call term itself).
#[derive(Debug, Clone)]
struct Instantiation {
  premises: Vec<VExpr>,
  conclusion: VExpr,
}

/// The contract a written callee name in `caller_file` (with its
/// resolved `imports`) refers to, by `(file, name)` identity (see
/// `resolve_callee_key`): an exact identity match wins, so a
/// same-named callee in another file never supplies the contract.
/// With no exact match, a name matching exactly one contract
/// package-wide (the imported-callee case, where the caller file
/// differs) still resolves; an ambiguous plain name resolves to
/// none instead of guessing.
fn find_contract(
  contracts: &[VContract],
  caller_file: &str,
  imports: &crate::ir::CalleeImports,
  written: &str,
) -> Option<usize> {
  let key = crate::ir::resolve_callee_key(caller_file, imports, written);
  let exact = contracts.iter().position(|contract| {
    contract.file == key.0
      && (contract.function == key.1 || contract.names.iter().any(|name| name == &key.1))
  });
  if exact.is_some() {
    return exact;
  }
  let plain = plain_segment(written);
  let mut candidates = contracts.iter().enumerate().filter(|(_, contract)| {
    contract.function == written
      || contract
        .names
        .iter()
        .any(|name| name == written || name == plain)
      || plain_segment(&contract.function) == plain
  });
  match (candidates.next(), candidates.next()) {
    (Some((index, _)), None) => Some(index),
    _ => None,
  }
}

/// Lookup context for modular instantiation over one function's
/// registry.
struct ModularContext<'a> {
  contracts: &'a [VContract],
  /// `(file, display name)` identities of contracts that can reach
  /// the caller through the call graph (including the caller
  /// itself): instantiating those would let a function assume its
  /// own (or a mutually recursive partner's) ensures circularly,
  /// so they stay uninterpreted in the caller's obligation.
  excluded: BTreeSet<(String, String)>,
}

impl<'a> ModularContext<'a> {
  fn new(function: &'a VFunction) -> Self {
    let contracts = &function.callee_contracts;
    let target = (function.file.clone(), function.function.clone());
    let mut excluded = BTreeSet::new();
    for (index, contract) in contracts.iter().enumerate() {
      if reaches_contract(index, &target, contracts) {
        excluded.insert((contract.file.clone(), contract.function.clone()));
      }
    }
    Self {
      contracts,
      excluded,
    }
  }

  fn contract_for(
    &self,
    caller_file: &str,
    imports: &crate::ir::CalleeImports,
    name: &str,
  ) -> Option<usize> {
    find_contract(self.contracts, caller_file, imports, name)
  }
}

/// Whether the contract at `start` is, or can reach by following
/// body call names through the registry, the contract with
/// identity `target` (`(file, display name)`).
fn reaches_contract(start: usize, target: &(String, String), contracts: &[VContract]) -> bool {
  let target_plain = plain_segment(&target.1);
  let mut visited: BTreeSet<usize> = BTreeSet::new();
  let mut stack = vec![start];
  while let Some(index) = stack.pop() {
    if !visited.insert(index) {
      continue;
    }
    let contract = &contracts[index];
    if contract.file == target.0
      && (contract.function == target.1 || plain_segment(&contract.function) == target_plain)
    {
      return true;
    }
    for call in &contract.calls {
      if let Some(next) = find_contract(contracts, &contract.file, &contract.imports, call) {
        stack.push(next);
      } else {
        let key = crate::ir::resolve_callee_key(&contract.file, &contract.imports, call);
        if key.0 == target.0 && (key.1 == target.1 || plain_segment(&key.1) == target_plain) {
          return true;
        }
      }
    }
  }
  false
}

/// Simultaneous substitution (a sequential fold would rewrite
/// variables captured inside an already-inserted argument).
/// Returns `None` on capture: a replacement referencing a `let`
/// binder's name would silently rebind under that binder.
fn substitute_many(expr: &VExpr, subs: &[(String, VExpr)]) -> Option<VExpr> {
  match expr {
    VExpr::Var(name) => Some(
      subs
        .iter()
        .find(|(from, _)| from == name)
        .map_or_else(|| expr.clone(), |(_, to)| to.clone()),
    ),
    VExpr::IntLit(_) | VExpr::BoolLit(_) => Some(expr.clone()),
    VExpr::Unary(op, operand) => Some(VExpr::Unary(*op, Box::new(substitute_many(operand, subs)?))),
    VExpr::Binary(op, left, right) => Some(VExpr::Binary(
      *op,
      Box::new(substitute_many(left, subs)?),
      Box::new(substitute_many(right, subs)?),
    )),
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => Some(VExpr::If {
      cond: Box::new(substitute_many(cond, subs)?),
      then_branch: Box::new(substitute_many(then_branch, subs)?),
      else_branch: Box::new(substitute_many(else_branch, subs)?),
    }),
    VExpr::Let { name, value, body } => {
      if subs.iter().any(|(_, to)| to.references(name)) {
        return None;
      }
      let value = substitute_many(value, subs)?;
      let inner: Vec<(String, VExpr)> = subs
        .iter()
        .filter(|(from, _)| from != name)
        .cloned()
        .collect();
      Some(VExpr::Let {
        name: name.clone(),
        value: Box::new(value),
        body: Box::new(substitute_many(body, &inner)?),
      })
    },
    VExpr::Call { name, args } => {
      let mut substituted = Vec::with_capacity(args.len());
      for arg in args {
        substituted.push(substitute_many(arg, subs)?);
      }
      Some(VExpr::Call {
        name: name.clone(),
        args: substituted,
      })
    },
  }
}

/// Instantiates `contract` at the call term `call` (arity already
/// checked by the caller), or `None` when a substitution captures.
fn instantiate(contract: &VContract, call: &VExpr) -> Option<Vec<Instantiation>> {
  let VExpr::Call { args, .. } = call else {
    return None;
  };
  if contract.params.iter().any(|(name, _)| name == "result") {
    return None;
  }
  let param_subs: Vec<(String, VExpr)> = contract
    .params
    .iter()
    .zip(args)
    .map(|((name, _), arg)| (name.clone(), arg.clone()))
    .collect();
  // Duplicate parameter names would make substitution ambiguous.
  let param_names: BTreeSet<&str> = param_subs.iter().map(|(name, _)| name.as_str()).collect();
  if param_names.len() != param_subs.len() {
    return None;
  }
  let mut premises = Vec::with_capacity(contract.requires.len());
  for require in &contract.requires {
    premises.push(substitute_many(require, &param_subs)?);
  }
  let mut all_subs = param_subs;
  all_subs.push(("result".to_owned(), call.clone()));
  let mut out = Vec::with_capacity(contract.ensures.len());
  for ensure in &contract.ensures {
    let conclusion = substitute_many(ensure, &all_subs)?;
    if contains_div_or_mod(&conclusion) || premises.iter().any(contains_div_or_mod) {
      continue;
    }
    out.push(Instantiation {
      premises: premises.clone(),
      conclusion,
    });
  }
  Some(out)
}

fn instantiation_key(instantiation: &Instantiation) -> String {
  let mut key = String::new();
  for premise in &instantiation.premises {
    key.push_str(&emit_smt_expr(premise));
    key.push(';');
  }
  key.push_str("=>");
  key.push_str(&emit_smt_expr(&instantiation.conclusion));
  key
}

/// Walks `expr` collecting one [`Instantiation`] per
/// (call site, ensures clause) pair. Calls introduced by an
/// instantiated ensures are themselves instantiated, with the
/// callee pushed on `stack` so recursive and mutually recursive
/// contracts terminate instead of unfolding forever. Calls in the
/// original expression are walked at the caller's stack level.
fn collect_from(
  expr: &VExpr,
  ctx: &ModularContext<'_>,
  file: &str,
  imports: &crate::ir::CalleeImports,
  stack: &mut Vec<(String, String)>,
  out: &mut Vec<Instantiation>,
  seen: &mut BTreeSet<String>,
) {
  match expr {
    VExpr::Call { name, args } => {
      if let Some(index) = ctx.contract_for(file, imports, name) {
        let contract = &ctx.contracts[index];
        let identity = (contract.file.clone(), contract.function.clone());
        if !ctx.excluded.contains(&identity)
          && !stack.contains(&identity)
          && args.len() == contract.params.len()
          && let Some(instantiations) = instantiate(contract, expr)
        {
          let mut fresh = Vec::new();
          for instantiation in instantiations {
            if seen.insert(instantiation_key(&instantiation)) {
              fresh.push(instantiation);
            }
          }
          for instantiation in &fresh {
            out.push(instantiation.clone());
          }
          stack.push(identity);
          for instantiation in &fresh {
            for premise in &instantiation.premises {
              collect_from(
                premise,
                ctx,
                &contract.file,
                &contract.imports,
                stack,
                out,
                seen,
              );
            }
            collect_from(
              &instantiation.conclusion,
              ctx,
              &contract.file,
              &contract.imports,
              stack,
              out,
              seen,
            );
          }
          stack.pop();
        }
      }
      for arg in args {
        collect_from(arg, ctx, file, imports, stack, out, seen);
      }
    },
    VExpr::Unary(_, operand) => collect_from(operand, ctx, file, imports, stack, out, seen),
    VExpr::Binary(_, left, right) => {
      collect_from(left, ctx, file, imports, stack, out, seen);
      collect_from(right, ctx, file, imports, stack, out, seen);
    },
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => {
      collect_from(cond, ctx, file, imports, stack, out, seen);
      collect_from(then_branch, ctx, file, imports, stack, out, seen);
      collect_from(else_branch, ctx, file, imports, stack, out, seen);
    },
    VExpr::Let { value, body, .. } => {
      collect_from(value, ctx, file, imports, stack, out, seen);
      collect_from(body, ctx, file, imports, stack, out, seen);
    },
    VExpr::Var(_) | VExpr::IntLit(_) | VExpr::BoolLit(_) => {},
  }
}

/// Every callee contract instantiated at a call site occurring in
/// `roots`, deduplicated. Instantiation is per call site: the
/// callee's ensures with its parameters bound to the actual
/// arguments and `result` bound to the call term, asserted only
/// under its requires — discharging those requires from the
/// caller's hypotheses is therefore the caller's obligation, not
/// an assumption (see [`VContract`]).
fn collect_instantiations(
  ctx: &ModularContext<'_>,
  function: &VFunction,
  roots: &[&VExpr],
) -> Vec<Instantiation> {
  let mut out = Vec::new();
  let mut seen = BTreeSet::new();
  let mut stack = Vec::new();
  for root in roots {
    collect_from(
      root,
      ctx,
      &function.file,
      &function.callee_imports,
      &mut stack,
      &mut out,
      &mut seen,
    );
  }
  out
}

fn instantiation_assert(instantiation: &Instantiation) -> String {
  let conclusion = emit_smt_expr(&instantiation.conclusion);
  match instantiation.premises.len() {
    0 => format!("(assert {conclusion})\n"),
    1 => format!(
      "(assert (=> {} {conclusion}))\n",
      emit_smt_expr(&instantiation.premises[0])
    ),
    _ => {
      let premises: Vec<String> = instantiation.premises.iter().map(emit_smt_expr).collect();
      format!("(assert (=> (and {}) {conclusion}))\n", premises.join(" "))
    },
  }
}

#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
fn assert_hypotheses(function: &VFunction, out: &mut String) {
  for clause in &function.requires {
    if let Some(expr) = &clause.expr {
      out.push_str(&format!("(assert {})\n", emit_smt_expr(expr)));
    }
  }
  for guard in &function.refinements {
    if guard.is_return {
      continue;
    }
    if let Some(expr) = &guard.expr {
      out.push_str(&format!("(assert {})\n", emit_smt_expr(expr)));
    }
  }
}

/// Safe-range conditions for a proof obligation (see
/// `negated_goal_assert`): every executed `Int` arithmetic node
/// in the body, the clause, and the runtime-enforced hypotheses
/// (whose arithmetic the runtime guards evaluate in JavaScript,
/// so it needs the same exactness condition) contributes a
/// negated-goal condition, plus the declared `Int` parameters
/// feeding such a node contribute hypotheses (and an `Int`
/// `result` feeding one stays a goal condition). A variable used
/// only in comparisons is deliberately unbounded here (see
/// [`collect_operand_var_condition`]): double comparison is
/// exact at every magnitude, so `x + 1 > x`-style refutations
/// come from the arithmetic node's own result bound, while
/// comparison-only obligations (identity, `0 <= n`) still prove.
fn proof_obligation_range_conditions(
  function: &VFunction,
  body: &VExpr,
  clause_expr: &VExpr,
) -> RangeConditions {
  let mut range_conditions = RangeConditions::default();
  let mut bound_vars: BTreeSet<String> = function
    .params
    .iter()
    .filter(|(name, ty)| *ty == VType::Int && name != "result")
    .map(|(name, _)| name.clone())
    .collect();
  if function.return_type == VType::Int {
    bound_vars.insert("result".to_owned());
  }
  let mut env: Vec<(String, VType)> = function.params.clone();
  env.push(("result".to_owned(), function.return_type.clone()));
  collect_int_range_conditions(body, &env, &bound_vars, None, &[], &mut range_conditions);
  collect_int_range_conditions(
    clause_expr,
    &env,
    &bound_vars,
    None,
    &[],
    &mut range_conditions,
  );
  for clause in &function.requires {
    if let Some(expr) = &clause.expr {
      collect_int_range_conditions(expr, &env, &bound_vars, None, &[], &mut range_conditions);
    }
  }
  for guard in &function.refinements {
    if !guard.is_return
      && let Some(expr) = &guard.expr
    {
      collect_int_range_conditions(expr, &env, &bound_vars, None, &[], &mut range_conditions);
    }
  }
  range_conditions
}

/// Safe-range conjuncts for a loop-invariant obligation, as in
/// [`proof_obligation_range_conditions`], but collected only from
/// the hypothesis roots (assumptions, guard, `#[requires]`,
/// parameter refinements) — never from `target`. Initiation and
/// preservation targets are predicates over loop-head states
/// satisfying the invariant, a strict superset of the reachable
/// states (e.g. `i <= n` with no lower bound admits
/// `i = -2^60`, which no execution reaches from `i = 0`): a
/// range conjunct on the target's substituted arithmetic
/// (`i + 1`) would refute true invariants through unreachable
/// states alone. The hypotheses are runtime-evaluated guards, so
/// their arithmetic operands and results keep the exactness
/// conditions, as do the loop locals feeding them. (The
/// substituted body-step arithmetic itself is checked by the
/// runtime invariant guard on the actual next state.)
fn loop_obligation_range_conditions(
  function: &VFunction,
  declared_env: &[(String, VType)],
  declared: &BTreeSet<&str>,
  int_vars: &BTreeSet<String>,
  roots: &[&VExpr],
  target: &VExpr,
) -> RangeConditions {
  let mut range_conditions = RangeConditions::default();
  let mut bound_vars: BTreeSet<String> = function
    .params
    .iter()
    .filter(|(name, ty)| *ty == VType::Int && name != "result")
    .map(|(name, _)| name.clone())
    .collect();
  for name in int_vars {
    if !declared.contains(name.as_str()) {
      bound_vars.insert(name.clone());
    }
  }
  for root in roots {
    if std::ptr::eq(*root, target) {
      continue;
    }
    collect_int_range_conditions(
      root,
      declared_env,
      &bound_vars,
      None,
      &[],
      &mut range_conditions,
    );
  }
  range_conditions
}

/// Emits the proof obligation for one clause.
///
/// Parameters and `result` are declared, `result` is tied to the
/// body, hypotheses are asserted, instantiated same-package
/// callee contracts (see [`VContract`]) are asserted at their call
/// sites, and the negation of the clause is asserted, followed by
/// `(check-sat)`. Returns `None` when the body or clause did not
/// lower.
#[must_use]
#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
pub fn emit_proof_obligation(function: &VFunction, clause_expr: &VExpr) -> Option<String> {
  let body = function.body.as_ref()?;
  // `/` and `%` have no sound SMT-LIB rendering (see
  // `contains_div_or_mod`); any script mentioning them stays
  // runtime-guarded instead of risking an unsound verdict.
  if contains_div_or_mod(body) || contains_div_or_mod(clause_expr) {
    return None;
  }
  for clause in &function.requires {
    if clause.expr.as_ref().is_some_and(contains_div_or_mod) {
      return None;
    }
  }
  for guard in &function.refinements {
    if !guard.is_return && guard.expr.as_ref().is_some_and(contains_div_or_mod) {
      return None;
    }
  }
  let mut roots: Vec<(&VExpr, Option<VType>)> = vec![
    (body, Some(function.return_type.clone())),
    (clause_expr, Some(VType::Bool)),
  ];
  for clause in &function.requires {
    if let Some(expr) = &clause.expr {
      roots.push((expr, Some(VType::Bool)));
    }
  }
  for guard in &function.refinements {
    if !guard.is_return
      && let Some(expr) = &guard.expr
    {
      roots.push((expr, Some(VType::Bool)));
    }
  }
  // G4: instantiate same-package callee contracts at every call
  // site in the body, the clause, and the hypotheses. Calls that
  // instantiation introduces (inside a callee's ensures) also need
  // declarations, so their expressions join the declare roots.
  let ctx = ModularContext::new(function);
  let root_exprs: Vec<&VExpr> = roots.iter().map(|(expr, _)| *expr).collect();
  let instantiations = collect_instantiations(&ctx, function, &root_exprs);
  let extra_exprs: Vec<VExpr> = instantiations
    .iter()
    .flat_map(|instantiation| {
      instantiation
        .premises
        .iter()
        .chain(std::iter::once(&instantiation.conclusion))
        .cloned()
        .collect::<Vec<VExpr>>()
    })
    .collect();
  let mut declare_roots = roots.clone();
  for expr in &extra_exprs {
    declare_roots.push((expr, Some(VType::Bool)));
  }
  let mut out = String::new();
  let mut declared_sorts = BTreeSet::new();
  header(function, &mut declared_sorts, &mut out);
  declare_calls(function, &declare_roots, &mut declared_sorts, &mut out);
  out.push_str(&format!(
    "(declare-const result {})\n",
    function.return_type.smt_name()
  ));
  out.push_str(&format!("(assert (= result {}))\n", emit_smt_expr(body)));
  assert_hypotheses(function, &mut out);
  for instantiation in &instantiations {
    out.push_str(&instantiation_assert(instantiation));
  }
  let range_conditions = proof_obligation_range_conditions(function, body, clause_expr);
  assert_range_hypotheses(&range_conditions, &mut out);
  out.push_str(&negated_goal_assert(clause_expr, &range_conditions.goal));
  out.push_str("(check-sat)\n(get-model)\n");
  Some(out)
}

/// Emits the satisfiability check for a function's `requires`.
///
/// Covers `requires` clauses and parameter refinements: `unsat`
/// there means the requirements can never hold — specification slop
/// (ADR-0029). Returns `None` when there is nothing to check or
/// something did not lower.
#[must_use]
#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
pub fn emit_requires_satisfiability(function: &VFunction) -> Option<String> {
  let mut hypotheses: Vec<&VExpr> = Vec::new();
  for clause in &function.requires {
    hypotheses.push(clause.expr.as_ref()?);
  }
  for guard in &function.refinements {
    if !guard.is_return {
      hypotheses.push(guard.expr.as_ref()?);
    }
  }
  if hypotheses.is_empty() {
    return None;
  }
  if hypotheses.iter().any(|expr| contains_div_or_mod(expr)) {
    return None;
  }
  let roots: Vec<(&VExpr, Option<VType>)> = hypotheses
    .iter()
    .map(|expr| (*expr, Some(VType::Bool)))
    .collect();
  let mut out = String::new();
  let mut declared_sorts = BTreeSet::new();
  header(function, &mut declared_sorts, &mut out);
  declare_calls(function, &roots, &mut declared_sorts, &mut out);
  if hypotheses.len() == 1 {
    out.push_str(&format!("(assert {})\n", emit_smt_expr(hypotheses[0])));
  } else {
    let conjunction: Vec<String> = hypotheses.iter().map(|e| emit_smt_expr(e)).collect();
    out.push_str(&format!("(assert (and {}))\n", conjunction.join(" ")));
  }
  out.push_str("(check-sat)\n(get-model)\n");
  Some(out)
}

/// Records the sort a variable's uses imply: `Bool` when every use is
/// in a boolean position, `Int` when any use is arithmetic (a name
/// used both ways defaults to `Int`, matching the opaque fallback).
/// Declared sorts win over use-implied sorts: a use of a variable
/// whose declared (or `let`-bound) type is `Real` (`Number`) is
/// recorded in `real_vars`, as is every variable combined or
/// compared with a `Real`-typed operand — declaring such a free
/// local as `Int` would prove the obligation over the wrong sort.
fn collect_var_sorts(
  expr: &VExpr,
  expected_bool: Option<bool>,
  env: &[(String, VType)],
  bool_vars: &mut BTreeSet<String>,
  int_vars: &mut BTreeSet<String>,
  real_vars: &mut BTreeSet<String>,
) {
  match expr {
    VExpr::Var(name) => {
      if matches!(lookup_declared_type(env, name), Some(VType::Real)) {
        real_vars.insert(name.clone());
      }
      match expected_bool {
        Some(true) => {
          bool_vars.insert(name.clone());
        },
        Some(false) => {
          int_vars.insert(name.clone());
        },
        None => {},
      }
    },
    VExpr::IntLit(_) | VExpr::BoolLit(_) => {},
    VExpr::Unary(VUnaryOp::Not, operand) => {
      collect_var_sorts(operand, Some(true), env, bool_vars, int_vars, real_vars);
    },
    VExpr::Unary(VUnaryOp::Neg, operand) => {
      collect_var_sorts(operand, Some(false), env, bool_vars, int_vars, real_vars);
    },
    VExpr::Binary(op, left, right) => match op {
      VBinaryOp::And | VBinaryOp::Or => {
        collect_var_sorts(left, Some(true), env, bool_vars, int_vars, real_vars);
        collect_var_sorts(right, Some(true), env, bool_vars, int_vars, real_vars);
      },
      VBinaryOp::Eq | VBinaryOp::Ne => {
        record_real_operand_vars(left, right, env, real_vars);
        record_real_operand_vars(right, left, env, real_vars);
        let left_bool = matches!(**right, VExpr::BoolLit(_))
          || matches!(infer_smt_type(right, env), Some(VType::Bool));
        let right_bool = matches!(**left, VExpr::BoolLit(_))
          || matches!(infer_smt_type(left, env), Some(VType::Bool));
        collect_var_sorts(left, Some(left_bool), env, bool_vars, int_vars, real_vars);
        collect_var_sorts(right, Some(right_bool), env, bool_vars, int_vars, real_vars);
      },
      _ => {
        record_real_operand_vars(left, right, env, real_vars);
        record_real_operand_vars(right, left, env, real_vars);
        collect_var_sorts(left, Some(false), env, bool_vars, int_vars, real_vars);
        collect_var_sorts(right, Some(false), env, bool_vars, int_vars, real_vars);
      },
    },
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => {
      collect_var_sorts(cond, Some(true), env, bool_vars, int_vars, real_vars);
      collect_var_sorts(
        then_branch,
        expected_bool,
        env,
        bool_vars,
        int_vars,
        real_vars,
      );
      collect_var_sorts(
        else_branch,
        expected_bool,
        env,
        bool_vars,
        int_vars,
        real_vars,
      );
    },
    VExpr::Let { name, value, body } => {
      let value_ty = infer_smt_type(value, env).unwrap_or(VType::Int);
      collect_var_sorts(value, None, env, bool_vars, int_vars, real_vars);
      let mut inner: Vec<(String, VType)> = env.to_vec();
      inner.push((name.clone(), value_ty));
      collect_var_sorts(body, expected_bool, &inner, bool_vars, int_vars, real_vars);
    },
    VExpr::Call { args, .. } =>
      for arg in args {
        collect_var_sorts(arg, None, env, bool_vars, int_vars, real_vars);
      },
  }
}

/// The declared type of `name` in `env`, innermost binding first.
fn lookup_declared_type<'a>(env: &'a [(String, VType)], name: &str) -> Option<&'a VType> {
  env
    .iter()
    .rev()
    .find(|(entry, _)| entry == name)
    .map(|(_, ty)| ty)
}

/// When `typed` infers as `Real`, every free variable of `other`
/// takes the `Real` sort too (arithmetic and comparison operands
/// share a sort), so `other`'s variables must not be declared `Int`.
fn record_real_operand_vars(
  other: &VExpr,
  typed: &VExpr,
  env: &[(String, VType)],
  real_vars: &mut BTreeSet<String>,
) {
  if matches!(infer_smt_type(typed, env), Some(VType::Real)) {
    real_vars.extend(other.free_vars());
  }
}

/// Whether a `Real`-sorted variable would have to be declared by
/// this obligation (i.e. it is neither a declared parameter nor
/// `result`): such an obligation cannot be emitted soundly.
fn has_undeclared_real_var(
  real_vars: &BTreeSet<String>,
  declared: &BTreeSet<&str>,
  bool_vars: &BTreeSet<String>,
  int_vars: &BTreeSet<String>,
) -> bool {
  real_vars.iter().any(|name| {
    !declared.contains(name.as_str()) && (bool_vars.contains(name) || int_vars.contains(name))
  })
}

/// Collects variable sorts over every expression an invariant
/// obligation asserts: the assumptions, the guard, the target, and
/// the entry hypotheses (`#[requires]`, non-return refinements).
#[allow(
  clippy::too_many_arguments,
  reason = "the sort sets and roots of one obligation, passed together"
)]
fn collect_obligation_var_sorts(
  function: &VFunction,
  assumptions: &[VExpr],
  guard: Option<&VExpr>,
  target: &VExpr,
  declared_env: &[(String, VType)],
  bool_vars: &mut BTreeSet<String>,
  int_vars: &mut BTreeSet<String>,
  real_vars: &mut BTreeSet<String>,
) {
  for assumption in assumptions {
    collect_var_sorts(
      assumption,
      Some(true),
      declared_env,
      bool_vars,
      int_vars,
      real_vars,
    );
  }
  if let Some(guard) = guard {
    collect_var_sorts(
      guard,
      Some(true),
      declared_env,
      bool_vars,
      int_vars,
      real_vars,
    );
  }
  collect_var_sorts(
    target,
    Some(true),
    declared_env,
    bool_vars,
    int_vars,
    real_vars,
  );
  for clause in &function.requires {
    if let Some(expr) = &clause.expr {
      collect_var_sorts(
        expr,
        Some(true),
        declared_env,
        bool_vars,
        int_vars,
        real_vars,
      );
    }
  }
  for refinement in &function.refinements {
    if !refinement.is_return
      && let Some(expr) = &refinement.expr
    {
      collect_var_sorts(
        expr,
        Some(true),
        declared_env,
        bool_vars,
        int_vars,
        real_vars,
      );
    }
  }
}

/// Emits one loop-invariant obligation (ADR-0029).
///
/// Initiation or preservation: the function's `requires` and
/// parameter refinements, the `assumptions` (for preservation, every
/// invariant on the loop plus the loop guard), and the negation of
/// `target` (the invariant at loop entry, resp. after one body
/// execution). Free locals are declared here, sorted by their uses.
/// Returns `None` when any involved expression contains `/` or `%`.
#[must_use]
#[allow(
  clippy::format_push_string,
  reason = "one formatted append per line reads clearer"
)]
#[allow(
  clippy::too_many_lines,
  reason = "one loop-invariant obligation emission with its range conditions"
)]
pub fn emit_loop_invariant_obligation(
  function: &VFunction,
  assumptions: &[VExpr],
  guard: Option<&VExpr>,
  target: &VExpr,
) -> Option<String> {
  let mut roots: Vec<&VExpr> = assumptions.iter().collect();
  if let Some(guard) = guard {
    roots.push(guard);
  }
  roots.push(target);
  for clause in &function.requires {
    if let Some(expr) = &clause.expr {
      roots.push(expr);
    }
  }
  for refinement in &function.refinements {
    if !refinement.is_return
      && let Some(expr) = &refinement.expr
    {
      roots.push(expr);
    }
  }
  if roots.iter().any(|expr| contains_div_or_mod(expr)) {
    return None;
  }
  let mut declared_env: Vec<(String, VType)> = function.params.clone();
  declared_env.push(("result".to_owned(), function.return_type.clone()));
  let mut bool_vars: BTreeSet<String> = BTreeSet::new();
  let mut int_vars: BTreeSet<String> = BTreeSet::new();
  let mut real_vars: BTreeSet<String> = BTreeSet::new();
  collect_obligation_var_sorts(
    function,
    assumptions,
    guard,
    target,
    &declared_env,
    &mut bool_vars,
    &mut int_vars,
    &mut real_vars,
  );
  let declared: BTreeSet<&str> = function
    .params
    .iter()
    .map(|(name, _)| name.as_str())
    .chain(std::iter::once("result"))
    .collect();
  // A free local whose declared/inferred sort is `Real` cannot be
  // declared here: only `Bool`/`Int` sorts are inferred for free
  // locals, and guessing `Int` for a `Number` local proves the
  // invariant over integers instead. Staying unemitted leaves the
  // obligation runtime-guarded. Declared parameters are exempt:
  // `header` declares them at their declared sort.
  if has_undeclared_real_var(&real_vars, &declared, &bool_vars, &int_vars) {
    return None;
  }
  // G4: same modular instantiation as proof obligations, over the
  // invariant/guard/hypothesis roots.
  let ctx = ModularContext::new(function);
  let instantiations = collect_instantiations(&ctx, function, &roots);
  let extra_exprs: Vec<VExpr> = instantiations
    .iter()
    .flat_map(|instantiation| {
      instantiation
        .premises
        .iter()
        .chain(std::iter::once(&instantiation.conclusion))
        .cloned()
        .collect::<Vec<VExpr>>()
    })
    .collect();
  let mut out = String::new();
  let mut declared_sorts = BTreeSet::new();
  header(function, &mut declared_sorts, &mut out);
  let mut call_roots: Vec<(&VExpr, Option<VType>)> = roots
    .iter()
    .map(|expr| (*expr, Some(VType::Bool)))
    .collect();
  for expr in &extra_exprs {
    call_roots.push((expr, Some(VType::Bool)));
  }
  declare_calls(function, &call_roots, &mut declared_sorts, &mut out);
  for name in bool_vars.union(&int_vars) {
    if declared.contains(name.as_str()) {
      continue;
    }
    let sort = if bool_vars.contains(name) && !int_vars.contains(name) {
      "Bool"
    } else {
      "Int"
    };
    out.push_str(&format!(
      "(declare-const {} {sort})\n",
      sanitize_smt_name(name)
    ));
  }
  assert_hypotheses(function, &mut out);
  for instantiation in &instantiations {
    out.push_str(&instantiation_assert(instantiation));
  }
  for assumption in assumptions {
    out.push_str(&format!("(assert {})\n", emit_smt_expr(assumption)));
  }
  if let Some(guard) = guard {
    out.push_str(&format!("(assert {})\n", emit_smt_expr(guard)));
  }
  let range_conditions = loop_obligation_range_conditions(
    function,
    &declared_env,
    &declared,
    &int_vars,
    &roots,
    target,
  );
  assert_range_hypotheses(&range_conditions, &mut out);
  out.push_str(&negated_goal_assert(target, &range_conditions.goal));
  out.push_str("(check-sat)\n(get-model)\n");
  Some(out)
}
