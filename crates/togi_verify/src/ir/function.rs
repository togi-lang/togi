use std::collections::{BTreeMap, BTreeSet};

use togi_hir::{Body, TypeId};

use super::{
  lower::{Lowerer, binary_op, parse_int_literal},
  types::{
    AxiomEntry,
    CalleeImports,
    VClause,
    VExpr,
    VFunction,
    VLoopInvariant,
    VRefinement,
    VType,
  },
};

/// Lowers a HIR type into the IR.
#[must_use]
pub fn lower_type(body: &Body, ty: Option<TypeId>) -> VType {
  let Some(ty) = ty else {
    return VType::Opaque("Unknown".to_owned());
  };
  match body.ty(ty) {
    togi_hir::Type::Reference { names, .. } => {
      let last = names.last().map_or("", String::as_str);
      match last {
        "Int" => VType::Int,
        "Bool" | "Boolean" => VType::Bool,
        "Number" | "Float" | "Real" | "Double" => VType::Real,
        _ => VType::Opaque(names.join("::")),
      }
    },
    togi_hir::Type::Refined(inner) => lower_type(body, Some(*inner)),
    togi_hir::Type::Union(types) => types.first().map_or_else(
      || VType::Opaque("Unknown".to_owned()),
      |first| lower_type(body, Some(*first)),
    ),
    togi_hir::Type::Literal(text) =>
      if text == "true" || text == "false" {
        VType::Bool
      } else if parse_int_literal(text).is_some() {
        VType::Int
      } else {
        VType::Opaque(text.clone())
      },
    togi_hir::Type::Unsupported { message } => VType::Opaque(message.clone()),
    togi_hir::Type::Tuple(_) | togi_hir::Type::Record(_) | togi_hir::Type::Function { .. } =>
      VType::Opaque("Unknown".to_owned()),
  }
}

/// Lowers one function body into a [`VFunction`].
///
/// Covers `#[requires]`, `#[ensures]`, refinements, and the
/// expression body, recording extern / effectful calls into
/// `axioms`. `pure_callees` are the names a call may target while
/// staying inside the pure fragment; a bare name here means
/// `(file, name)` — the same-file identity — so this standalone
/// entry point cannot admit a cross-file callee. Package lowering
/// uses [`lower_function_with_package_tags`] with resolved
/// `(file, name)` keys.
pub fn lower_function(
  file: &str,
  function: &str,
  body: &Body,
  pure_callees: &BTreeSet<String>,
  axioms: &mut Vec<AxiomEntry>,
) -> VFunction {
  let qualified: BTreeSet<(String, String)> = pure_callees
    .iter()
    .map(|name| (file.to_owned(), name.clone()))
    .collect();
  lower_function_with_package_tags(
    file,
    function,
    body,
    &qualified,
    &CalleeImports::new(),
    axioms,
    &BTreeMap::new(),
  )
}

/// Lowers one function body like [`lower_function`], with pure
/// callees keyed by resolved `(file, name)` identity and the lowered
/// file's resolved togi `imports` for resolving written callee
/// names.
///
/// Additionally records a package-tag axiom (ADR-0028/0029) for
/// calls whose callee name (as written) is in `package_tags`: the
/// map value is the axiom reason, naming the package and the
/// `@togi` tag origin file the callee's type/purity was taken from.
#[allow(
  clippy::too_many_lines,
  reason = "one function lowering: signature, body, clauses, refinements, loop invariants"
)]
pub fn lower_function_with_package_tags(
  file: &str,
  function: &str,
  body: &Body,
  pure_callees: &BTreeSet<(String, String)>,
  imports: &CalleeImports,
  axioms: &mut Vec<AxiomEntry>,
  package_tags: &BTreeMap<String, String>,
) -> VFunction {
  let params: Vec<(String, VType)> = body
    .params
    .iter()
    .map(|param| (param.name.clone(), lower_type(body, param.ty)))
    .collect();
  let return_type = lower_type(body, body.return_type);
  let mut lowerer = Lowerer {
    file,
    function,
    pure_callees,
    imports,
    package_tags,
    axioms,
    substitutions: Vec::new(),
  };

  let has_effects = body
    .effects
    .as_ref()
    .is_some_and(|effects| !effects.is_empty());
  let (lowered_body, body_unsupported) = if has_effects {
    lowerer.axiom(function, "effectful function");
    (
      None,
      Some("effectful function is outside the pure SMT fragment".to_owned()),
    )
  } else {
    match lowerer.block(body, &body.statements, body.tail, true) {
      Ok(expr) => (Some(expr), None),
      Err(reason) => (None, Some(reason)),
    }
  };

  let lower_clause = |lowerer: &mut Lowerer, clause: &togi_hir::ContractClause, kind: &str| {
    lowerer.substitutions.clear();
    match lowerer.expr(body, clause.expr) {
      Ok(expr) => VClause {
        kind: kind.to_owned(),
        name: clause.name.clone(),
        expr: Some(expr),
        unsupported_reason: None,
      },
      Err(reason) => VClause {
        kind: kind.to_owned(),
        name: clause.name.clone(),
        expr: None,
        unsupported_reason: Some(reason),
      },
    }
  };
  let requires: Vec<VClause> = body
    .requires
    .iter()
    .map(|clause| lower_clause(&mut lowerer, clause, "requires"))
    .collect();
  let ensures: Vec<VClause> = body
    .ensures
    .iter()
    .map(|clause| lower_clause(&mut lowerer, clause, "ensures"))
    .collect();

  let refinements: Vec<VRefinement> = body
    .refinements
    .iter()
    .map(|guard| {
      let (target, is_return) = match guard.target {
        togi_hir::RefinementTarget::Param(index) => (
          params
            .get(index)
            .map_or_else(|| format!("param{index}"), |(name, _)| name.clone()),
          false,
        ),
        togi_hir::RefinementTarget::Return => ("result".to_owned(), true),
      };
      lowerer.substitutions = vec![("self".to_owned(), target.clone())];
      let (expr, unsupported_reason) = match lowerer.expr(body, guard.expr) {
        Ok(expr) => (Some(expr), None),
        Err(reason) => (None, Some(reason)),
      };
      lowerer.substitutions.clear();
      VRefinement {
        target,
        is_return,
        expr,
        unsupported_reason,
      }
    })
    .collect();

  lowerer.substitutions.clear();
  let hypothesis_vars = hypothesis_free_vars(&requires, &refinements);
  let loop_invariants = lower_loop_invariant_clauses(&mut lowerer, body, &params, &hypothesis_vars);

  VFunction {
    file: file.to_owned(),
    function: function.to_owned(),
    params,
    return_type,
    body: lowered_body,
    unsupported_reason: body_unsupported,
    requires,
    ensures,
    refinements,
    loop_invariants,
    // Attached later by `verify_package` (see `VFunction`).
    callee_contracts: Vec::new(),
    callee_imports: imports.clone(),
  }
}

/// Every variable named by the function's entry hypotheses
/// (`#[requires]` clauses and non-return refinements): assertions
/// SMT emission makes over the entry parameters.
fn hypothesis_free_vars(requires: &[VClause], refinements: &[VRefinement]) -> BTreeSet<String> {
  requires
    .iter()
    .filter_map(|clause| clause.expr.as_ref())
    .chain(
      refinements
        .iter()
        .filter(|guard| !guard.is_return)
        .filter_map(|guard| guard.expr.as_ref()),
    )
    .flat_map(VExpr::free_vars)
    .collect()
}

/// One simple binding that can be substituted into an invariant: a
/// `let name = value` or an assignment `name = value` (`+=` and friends
/// carry their operator). The flag distinguishes a `let` (which may
/// shadow an outer binding, changing which variable later reads and
/// the next iteration's invariant refer to) from an assignment to the
/// existing binding.
type SimpleBinding = (String, togi_hir::ExprId, Option<togi_hir::BinaryOp>, bool);

fn simple_binding(body: &Body, statement: &togi_hir::Statement) -> Option<SimpleBinding> {
  match statement {
    togi_hir::Statement::Let {
      pattern,
      init,
      else_block: None,
      ..
    } => {
      let name = match body.pattern(*pattern) {
        togi_hir::Pattern::Identifier { name, .. } | togi_hir::Pattern::Bind { name, .. } =>
          name.clone(),
        _ => return None,
      };
      Some((name, *init, None, true))
    },
    togi_hir::Statement::Assign {
      target,
      operator,
      value,
    } => match body.expr(*target) {
      togi_hir::Expr::Name(name) => Some((name.clone(), *value, *operator, false)),
      _ => None,
    },
    _ => None,
  }
}

/// Applies one simple binding to a substitution environment: the new
/// value is the assigned expression with the environment in effect
/// before the binding applied.
fn apply_binding(
  lowerer: &mut Lowerer<'_>,
  body: &Body,
  env: &mut Vec<(String, VExpr)>,
  binding: &SimpleBinding,
) -> Result<(), String> {
  let (name, value_id, operator, _is_let) = binding;
  let value = apply_env(&lowerer.expr(body, *value_id)?, env)
    .ok_or_else(|| "substitution captures a `let` binder".to_owned())?;
  let new_value = match operator {
    None => value,
    Some(operator) => {
      let current = env
        .iter()
        .find(|(bound, _)| bound == name)
        .map_or_else(|| VExpr::Var(name.clone()), |(_, bound)| bound.clone());
      VExpr::Binary(binary_op(*operator)?, Box::new(current), Box::new(value))
    },
  };
  match env.iter_mut().find(|(bound, _)| bound == name) {
    Some((_, slot)) => *slot = new_value,
    None => env.push((name.clone(), new_value)),
  }
  Ok(())
}

/// Applies an environment simultaneously: a variable is replaced by
/// its bound value verbatim, without re-substituting inside the
/// inserted value. Bound values were already expanded with the
/// environment in effect when the binding ran (`apply_binding`), so
/// their free names denote the state at that point; a sequential fold
/// would let a later binding rewrite a name captured by an earlier
/// substitution (e.g. `x = i` then `i = 0` would claim `x` is 0).
///
/// Returns `None` on capture: under a `let name = …`, an environment
/// value (the value being substituted in) that references `name`
/// would have that reference silently rebind to the `let`, so the
/// whole substitution poisons instead of alpha-renaming.
fn apply_env(expr: &VExpr, env: &[(String, VExpr)]) -> Option<VExpr> {
  match expr {
    VExpr::Var(name) => Some(
      env
        .iter()
        .find(|(bound, _)| bound == name)
        .map_or_else(|| expr.clone(), |(_, value)| value.clone()),
    ),
    VExpr::IntLit(_) | VExpr::BoolLit(_) => Some(expr.clone()),
    VExpr::Unary(op, operand) => Some(VExpr::Unary(*op, Box::new(apply_env(operand, env)?))),
    VExpr::Binary(op, left, right) => Some(VExpr::Binary(
      *op,
      Box::new(apply_env(left, env)?),
      Box::new(apply_env(right, env)?),
    )),
    VExpr::If {
      cond,
      then_branch,
      else_branch,
    } => Some(VExpr::If {
      cond: Box::new(apply_env(cond, env)?),
      then_branch: Box::new(apply_env(then_branch, env)?),
      else_branch: Box::new(apply_env(else_branch, env)?),
    }),
    VExpr::Let { name, value, body } => {
      if env.iter().any(|(_, bound)| bound.references(name)) {
        return None;
      }
      let substituted_value = apply_env(value, env)?;
      let outer: Vec<(String, VExpr)> = env
        .iter()
        .filter(|(bound, _)| bound != name)
        .cloned()
        .collect();
      Some(VExpr::Let {
        name: name.clone(),
        value: Box::new(substituted_value),
        body: Box::new(apply_env(body, &outer)?),
      })
    },
    VExpr::Call { name, args } => {
      let mut substituted_args = Vec::with_capacity(args.len());
      for arg in args {
        substituted_args.push(apply_env(arg, env)?);
      }
      Some(VExpr::Call {
        name: name.clone(),
        args: substituted_args,
      })
    },
  }
}

/// Whether a `let` binding shadows a name already captured by the
/// environment: the name occurs in an existing substitution value.
/// Such a shadow must poison instead of rebinding, because the
/// earlier value denotes the outer variable the shadowed name used
/// to refer to.
///
/// Merely rebinding the name's own slot does not poison: consecutive
/// `let a = 1; let a = 2` in the loop prefix simply replaces the
/// entry for `a` (neither value, and no other captured value,
/// references the outer `a`), and proves as before.
fn let_shadows_captured(binding: &SimpleBinding, env: &[(String, VExpr)]) -> bool {
  binding.3 && env.iter().any(|(_, value)| value.references(&binding.0))
}

/// Whether a HIR expression is in the pure whitelist allowed in a
/// loop-prefix binding (or as a discarded prefix expression):
/// literals and names combined with arithmetic, comparison, and
/// logic operators only. Calls, `let`-expressions (blocks), matches,
/// ifs, loops, handles, and every other form are outside the
/// whitelist and poison initiation conservatively.
fn is_whitelist_pure_expr(body: &Body, id: togi_hir::ExprId) -> bool {
  match body.expr(id) {
    togi_hir::Expr::Name(_)
    | togi_hir::Expr::StringLiteral(_)
    | togi_hir::Expr::NumberLiteral(_)
    | togi_hir::Expr::BooleanLiteral(_) => true,
    togi_hir::Expr::Unary { arg, .. } => is_whitelist_pure_expr(body, *arg),
    togi_hir::Expr::Binary { op, left, right } =>
      *op != togi_hir::BinaryOp::Power
        && is_whitelist_pure_expr(body, *left)
        && is_whitelist_pure_expr(body, *right),
    _ => false,
  }
}

/// Whether a simple binding has a whitelist-pure right-hand side (and
/// no compound `**=` operator, which the SMT fragment rejects anyway).
fn is_whitelist_pure_binding(body: &Body, binding: &SimpleBinding) -> bool {
  binding.2 != Some(togi_hir::BinaryOp::Power) && is_whitelist_pure_expr(body, binding.1)
}

/// Finds the `while` whose body is `target`, returning the simple
/// bindings executed before it (outermost first) and whether an
/// unsupported statement was passed on the way (which poisons the
/// initiation environment: such a statement may have mutated a
/// variable the straight-line bindings do not model).
fn loop_prefix(body: &Body, target: togi_hir::ExprId) -> Option<(Vec<SimpleBinding>, bool)> {
  let mut prefix: Vec<SimpleBinding> = Vec::new();
  let mut poisoned = false;
  let found = search_prefix_block(body, &body.statements, target, &mut prefix, &mut poisoned);
  if found {
    Some((prefix, poisoned))
  } else {
    None
  }
}

fn search_prefix_block(
  body: &Body,
  statements: &[togi_hir::Statement],
  target: togi_hir::ExprId,
  prefix: &mut Vec<SimpleBinding>,
  poisoned: &mut bool,
) -> bool {
  for statement in statements {
    if let togi_hir::Statement::While {
      body: loop_body, ..
    } = statement
      && *loop_body == target
    {
      return true;
    }
    if let Some(binding) = simple_binding(body, statement) {
      // Whitelist discipline: only a binding whose right-hand side is
      // a pure literal/name/arithmetic expression may be modelled in
      // the prefix. Any other binding form poisons initiation (its
      // effects are not modelled straight-line) but the search for
      // the target loop continues.
      if is_whitelist_pure_binding(body, &binding) {
        prefix.push(binding);
      } else {
        *poisoned = true;
      }
      continue;
    }
    let saved_len = prefix.len();
    let found = search_prefix_statement(body, statement, target, prefix, poisoned);
    if found {
      return true;
    }
    prefix.truncate(saved_len);
  }
  false
}

fn search_prefix_statement(
  body: &Body,
  statement: &togi_hir::Statement,
  target: togi_hir::ExprId,
  prefix: &mut Vec<SimpleBinding>,
  poisoned: &mut bool,
) -> bool {
  match statement {
    togi_hir::Statement::While {
      body: loop_body, ..
    }
    | togi_hir::Statement::For {
      body: loop_body, ..
    } => {
      // Any preceding or enclosing loop poisons the prefix: its
      // iterations may have mutated variables the straight-line
      // bindings do not model (and a `for` loop variable's value is
      // not a simple binding either).
      *poisoned = true;
      let block_id = *loop_body;
      match body.expr(block_id) {
        togi_hir::Expr::Block { statements, .. } =>
          search_prefix_block(body, statements, target, prefix, poisoned),
        _ => false,
      }
    },
    togi_hir::Statement::Let {
      else_block: Some(block_id),
      ..
    } => {
      *poisoned = true;
      match body.expr(*block_id) {
        togi_hir::Expr::Block { statements, .. } =>
          search_prefix_block(body, statements, target, prefix, poisoned),
        _ => false,
      }
    },
    togi_hir::Statement::Expr(id) | togi_hir::Statement::Return(Some(id)) =>
      search_prefix_expr(body, *id, target, prefix, poisoned),
    _ => {
      *poisoned = true;
      false
    },
  }
}

fn search_prefix_expr(
  body: &Body,
  id: togi_hir::ExprId,
  target: togi_hir::ExprId,
  prefix: &mut Vec<SimpleBinding>,
  poisoned: &mut bool,
) -> bool {
  match body.expr(id) {
    togi_hir::Expr::Block { statements, tail } =>
      search_prefix_block(body, statements, target, prefix, poisoned)
        || tail.is_some_and(|tail_id| search_prefix_expr(body, tail_id, target, prefix, poisoned)),
    togi_hir::Expr::If {
      then_branch,
      else_branch,
      ..
    } => {
      *poisoned = true;
      search_prefix_expr(body, *then_branch, target, prefix, poisoned)
        || else_branch
          .is_some_and(|else_id| search_prefix_expr(body, else_id, target, prefix, poisoned))
    },
    _ => {
      // Whitelist discipline: a preceding expression poisons
      // initiation unless it is a pure literal/name/arithmetic
      // expression evaluated for no effect. Matches, handles, calls,
      // closures, and every other form may have mutated variables
      // the straight-line prefix bindings do not model (e.g. a
      // `match` arm assigning `x = 5`), so poison conservatively.
      // `Block` and `If` above are searched for the target loop
      // instead: a plain block runs its statements through the same
      // whitelist, and an `if` already poisons.
      if !is_whitelist_pure_expr(body, id) {
        *poisoned = true;
      }
      false
    },
  }
}

/// Lowers every loop invariant of `body` (ADR-0029) into initiation
/// and preservation targets, assuming straight-line simple bindings in
/// the loop prefix and body. Anything else is an
/// `unsupported_reason`, never a panic.
#[allow(
  clippy::too_many_lines,
  reason = "one clause lowering with its initiation and preservation sides"
)]
fn lower_loop_invariant_clauses(
  lowerer: &mut Lowerer<'_>,
  body: &Body,
  params: &[(String, VType)],
  hypothesis_vars: &BTreeSet<String>,
) -> Vec<VLoopInvariant> {
  let mut clauses: Vec<VLoopInvariant> = Vec::new();
  let mut clause_bodies: Vec<togi_hir::ExprId> = Vec::new();
  for invariant in &body.loop_invariants {
    let mut unsupported: Option<String> = None;
    let mut note = |reason: String| {
      if unsupported.is_none() {
        unsupported = Some(reason);
      }
    };
    let predicate = match lowerer.expr(body, invariant.expr) {
      Ok(expr) => Some(expr),
      Err(reason) => {
        note(format!(
          "loop invariant is outside the SMT fragment: {reason}"
        ));
        None
      },
    };
    let guard = match invariant.condition {
      togi_hir::IfCondition::Expr(condition_id) => match lowerer.expr(body, condition_id) {
        Ok(expr) => Some(expr),
        Err(reason) => {
          note(format!("loop guard is outside the SMT fragment: {reason}"));
          None
        },
      },
      togi_hir::IfCondition::Let { .. } => {
        note("`while let` guard is outside the SMT fragment".to_owned());
        None
      },
    };
    // A prefix or loop-body binding of a parameter name that the
    // function's `#[requires]`/refinements mention rebinds the
    // loop-head variable away from the entry parameter: SMT
    // emission asserts those hypotheses over the entry parameter
    // while the guard/invariant read the loop variable, and one
    // shared name would conflate the two. Poison the clause
    // instead of proving it over the wrong variable.
    if let Some(predicate_expr) = &predicate {
      let mut head_refs = predicate_expr.free_vars();
      if let Some(guard_expr) = &guard {
        head_refs.extend(guard_expr.free_vars());
      }
      let param_names: BTreeSet<&str> = params.iter().map(|(name, _)| name.as_str()).collect();
      let is_shadowed_param = |name: &str| {
        param_names.contains(name) && hypothesis_vars.contains(name) && head_refs.contains(name)
      };
      let prefix_shadow = loop_prefix(body, invariant.body)
        .is_some_and(|(prefix, _)| prefix.iter().any(|binding| is_shadowed_param(&binding.0)));
      let body_shadow = matches!(
        body.expr(invariant.body),
        togi_hir::Expr::Block { statements, .. }
          if statements
            .iter()
            .filter_map(|statement| simple_binding(body, statement))
            .any(|binding| is_shadowed_param(&binding.0))
      );
      if prefix_shadow || body_shadow {
        note(
          "loop variable shadows or rebinds a parameter named in requires/refinements: \
           invariant is outside the straight-line SMT fragment"
            .to_owned(),
        );
      }
    }
    let initiation = match (&predicate, loop_prefix(body, invariant.body)) {
      (Some(predicate), Some((prefix, false))) => {
        let mut env: Vec<(String, VExpr)> = Vec::new();
        let mut failed = None;
        for binding in &prefix {
          // A prefix `let` defines the variable the invariant reads at
          // loop entry, so shadowing the invariant's own names is the
          // definition, not a shadow. But a `let` that shadows a name
          // captured by an earlier substitution (free in one of its
          // values, as in `let a = i; let i = 5`) would rewrite that
          // captured outer variable: poison initiation instead of
          // rebinding. Rebinding a name's own slot (as in consecutive
          // `let a = 1; let a = 2`) is not a captured shadow.
          if let_shadows_captured(binding, &env) {
            failed = Some(
              "loop prefix shadows a captured variable: initiation is outside the \
               straight-line SMT fragment"
                .to_owned(),
            );
            break;
          }
          if let Err(reason) = apply_binding(lowerer, body, &mut env, binding) {
            failed = Some(format!("loop prefix is outside the SMT fragment: {reason}"));
            break;
          }
        }
        if let Some(reason) = failed {
          note(reason);
          None
        } else if let Some(initiated) = apply_env(predicate, &env) {
          // A capture (`let` binder referenced by a substituted
          // value) poisons initiation (see the `else` arm).
          Some(initiated)
        } else {
          note(
            "loop invariant substitution captures a `let` binder: initiation is outside \
             the straight-line SMT fragment"
              .to_owned(),
          );
          None
        }
      },
      (Some(_), Some((_, true))) => {
        note("loop prefix contains a statement outside the straight-line SMT fragment".to_owned());
        None
      },
      _ => {
        note("loop statement was not found in the body".to_owned());
        None
      },
    };
    let preservation = predicate.as_ref().and_then(|predicate| {
      if let togi_hir::Expr::Block {
        statements,
        tail: None,
      } = body.expr(invariant.body)
      {
        let mut env: Vec<(String, VExpr)> = Vec::new();
        let mut failed = None;
        for statement in statements {
          if let Some(binding) = simple_binding(body, statement) {
            // A `let` shadowing a name already substituted in this
            // body, or named by the invariant, binds a fresh variable
            // whose scope ends with the iteration: rebinding the
            // substituted name would claim the outer variable (which
            // the invariant reads at the next iteration) took the
            // shadow's value. Poison preservation instead.
            // Also poison when the shadowed name occurs free inside an
            // existing substitution value (e.g. `x = i` then `let i = 0`
            // would rewrite the `i` captured by `x`).
            let shadows_substituted = binding.3
              && (predicate.references(&binding.0) || let_shadows_captured(&binding, &env));
            if shadows_substituted {
              failed = Some(
                "loop body shadows a substituted variable: preservation is outside the \
                 straight-line SMT fragment"
                  .to_owned(),
              );
              break;
            }
            if let Err(reason) = apply_binding(lowerer, body, &mut env, &binding) {
              failed = Some(format!("loop body is outside the SMT fragment: {reason}"));
              break;
            }
          } else {
            failed = Some(
              "loop body contains a statement outside the straight-line SMT fragment".to_owned(),
            );
            break;
          }
        }
        if let Some(reason) = failed {
          note(reason);
          None
        } else {
          apply_env(predicate, &env).map_or_else(
            || {
              note(
                "loop invariant substitution captures a `let` binder: preservation is outside \
                 the straight-line SMT fragment"
                  .to_owned(),
              );
              None
            },
            Some,
          )
        }
      } else {
        note("loop body is outside the SMT fragment".to_owned());
        None
      }
    });
    // A `Number` (`Real`) parameter reaching an obligation —
    // directly, through a prefix substitution (`let mut x = h`),
    // or through a loop-body binding — would be emitted against
    // integer literals and free locals sorted as `Int`, proving
    // the invariant over the wrong sort (e.g. `x <= 0 || x >= 1`
    // holds for every integer but not for `x = -0.5`). Poison.
    let real_params: BTreeSet<&str> = params
      .iter()
      .filter(|(_, ty)| *ty == VType::Real)
      .map(|(name, _)| name.as_str())
      .collect();
    let mentions_real_param = [&initiation, &preservation].iter().any(|expr| {
      expr.as_ref().is_some_and(|expr| {
        expr
          .free_vars()
          .iter()
          .any(|name| real_params.contains(name.as_str()))
      })
    });
    if mentions_real_param {
      note("loop invariant involves a `Number` variable: outside the Int SMT fragment".to_owned());
    }
    clause_bodies.push(invariant.body);
    clauses.push(VLoopInvariant {
      name: Some(invariant.text.clone()),
      invariant: predicate,
      guard,
      initiation,
      preservation,
      // Filled in after every clause is lowered: only jointly
      // supported siblings may be assumed (see below).
      assumptions: Vec::new(),
      unsupported_reason: unsupported,
    });
  }
  // Preservation may assume only sibling invariants on the same loop
  // that are themselves supported (lowered, with initiation and
  // preservation): assuming an unsupported sibling would let a false
  // invariant prove a true-looking one. Counterexampled siblings are
  // pruned again at discharge time.
  let supported: Vec<bool> = clauses
    .iter()
    .map(|clause| {
      clause.unsupported_reason.is_none()
        && clause.invariant.is_some()
        && clause.initiation.is_some()
        && clause.preservation.is_some()
    })
    .collect();
  let all_assumptions: Vec<Vec<VExpr>> = clauses
    .iter()
    .enumerate()
    .map(|(index, _)| {
      clauses
        .iter()
        .zip(clause_bodies.iter().zip(supported.iter()))
        .filter(|(_, (sibling_body, sibling_supported))| {
          **sibling_body == clause_bodies[index] && **sibling_supported
        })
        .filter_map(|(sibling, _)| sibling.invariant.clone())
        .collect()
    })
    .collect();
  for (clause, assumptions) in clauses.iter_mut().zip(all_assumptions) {
    clause.assumptions = assumptions;
  }
  clauses
}
