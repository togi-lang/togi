use super::{
  BTreeMap,
  BTreeSet,
  BinaryOp,
  Body,
  CallArg,
  Checker,
  Expr,
  ExprId,
  ForIterable,
  HandlerClause,
  IfCondition,
  IssueAt,
  Item,
  MAX_DEPTH,
  RecordField,
  Statement,
  TERMINATION_CODE,
  TypeIssue,
  UnaryOp,
  pattern_names,
};

/// One call into the checked function's recursive cycle found by the
/// termination walk: the call expression, the canonical callee name
/// (the function itself, another member of its call-graph cycle, or
/// the target of a local alias), its arguments as written, the
/// measure names shadowed at the call site, and whether the call is
/// conditional (behind an `if`/`match`/loop body, or after an
/// early-exit guard in the same statement list).
type RecursiveCall = (ExprId, String, Vec<CallArg>, BTreeSet<String>, bool);

impl Checker<'_> {
  /// The plain (non-method) module functions sharing this item's
  /// cyclic call-graph component, by name — the function itself
  /// alone when it is not in a cycle. Calls between these names are
  /// the recursive calls the termination contracts must account
  /// for, direct and mutual alike.
  fn recursive_cycle_names(&mut self, name: &str) -> BTreeSet<String> {
    let mut targets = BTreeSet::from([name.to_owned()]);
    let sccs = self.scc_map().clone();
    let mine = u32::try_from(self.item_id.index()).unwrap_or(u32::MAX);
    if let Some((component, true)) = sccs.get(&mine) {
      for item in &self.tree.items {
        if let Item::Function(fn_item) = item
          && fn_item.receiver.is_none()
          && sccs
            .get(&u32::try_from(fn_item.id.index()).unwrap_or(u32::MAX))
            .is_some_and(|(other, _)| other == component)
        {
          targets.insert(fn_item.name.clone());
        }
      }
    }
    targets
  }

  /// Whether the parameter at `index` is annotated with a
  /// non-integer numeric type (`Number`, `Float`, `Float64`, possibly
  /// refined): repeated subtraction never reaches a base case on
  /// such a measure (`0.5 - 1` keeps going), so `#[decreases(p)]`
  /// on it cannot show termination. Unannotated parameters and
  /// other annotations (aliases, generics) are left alone.
  fn measure_type_is_number(&self, index: usize) -> bool {
    let Some(Item::Function(item)) = self.tree.items.get(self.item_id.index()) else {
      return false;
    };
    let Some(param) = item.params.get(index) else {
      return false;
    };
    let Some(mut ty) = param.ty else {
      return false;
    };
    for _ in 0 .. 64 {
      match self.tree.ty(ty) {
        togi_hir::Type::Refined(inner) => ty = *inner,
        togi_hir::Type::Reference { names, args } =>
          return args.is_empty()
            && names.len() == 1
            && matches!(names[0].as_str(), "Number" | "Float" | "Float64"),
        _ => return false,
      }
    }
    false
  }

  /// Enforces the `#[total]` / `#[decreases(p)]` termination contracts
  /// (ADR-0029) on this body, syntactically: a call to the function
  /// itself, to another member of its call-graph cycle (mutual
  /// recursion), or through a local alias of either (`let g = f;
  /// g(…)`) anywhere in its body (including inside closure bodies,
  /// and via a pipe into a cycle member, where the piped value
  /// becomes the first argument) must, under `#[decreases(p)]`,
  /// pass `p - …` for `p` at every such call and sit behind a
  /// conditional base case; a `#[total]` function with such a call
  /// must declare a `#[decreases(...)]`. A `while true` loop with
  /// no `break` of its own is rejected outright. Nested `fn`
  /// bodies are not descended into, and methods are out of scope.
  ///
  /// Binding awareness: if the measure name has been rebound at the
  /// call site — by an enclosing `let`/pattern, `for`/`while let`/
  /// `if let`, match-arm or handler binding, closure parameter, local
  /// `fn`, or an assignment to the name — the `x - …` argument no
  /// longer denotes the parameter, so the decrease proof is rejected
  /// conservatively. This holds even when the shadowing binding is
  /// itself `let n = n - 1`: the proof only accepts the parameter
  /// itself, unshadowed, at the call site.
  #[allow(
    clippy::too_many_lines,
    reason = "one diagnostic per termination violation shape in a single pass"
  )]
  pub(super) fn check_termination(&mut self) {
    let Some(Item::Function(item)) = self.tree.items.get(self.item_id.index()) else {
      return;
    };
    if item.receiver.is_some() || (!item.is_total && item.decreases.is_none()) {
      return;
    }
    let name = item.name.clone();
    let decreases = item.decreases.clone();
    let params: Vec<String> = item.params.iter().map(|param| param.name.clone()).collect();
    let measure_is_number = decreases.as_deref().is_some_and(|text| {
      params
        .iter()
        .position(|param| param == text.trim())
        .is_some_and(|index| self.measure_type_is_number(index))
    });
    let targets = self.recursive_cycle_names(&name);
    let mut callee_info: BTreeMap<String, (Vec<String>, Option<String>)> = BTreeMap::new();
    for other in &self.tree.items {
      if let Item::Function(fn_item) = other
        && fn_item.receiver.is_none()
        && targets.contains(&fn_item.name)
      {
        callee_info.insert(
          fn_item.name.clone(),
          (
            fn_item
              .params
              .iter()
              .map(|param| param.name.clone())
              .collect(),
            fn_item.decreases.clone(),
          ),
        );
      }
    }
    let mut calls: Vec<RecursiveCall> = Vec::new();
    let mut infinite_loops: Vec<ExprId> = Vec::new();
    {
      let mut bound: BTreeSet<String> = params.iter().cloned().collect();
      // Names rebound after the parameters (see the binding note
      // above); starts empty so the parameters themselves are not
      // "shadowed".
      let mut shadowed: BTreeSet<String> = BTreeSet::new();
      // Local aliases (`let g = f`) of cycle members, by alias name.
      let mut aliases: BTreeMap<String, String> = BTreeMap::new();
      let mut walk = CallWalk {
        body: &self.body,
        targets: &targets,
        calls: &mut calls,
        infinite_loops: &mut infinite_loops,
      };
      let tail_guarded = walk.walk_statements(
        &self.body.statements.clone(),
        &mut bound,
        &mut shadowed,
        &mut aliases,
        false,
        0,
      );
      if let Some(tail) = self.body.tail {
        walk.walk_expr(tail, &bound, &shadowed, &aliases, tail_guarded, 0);
      }
    }
    for condition in &infinite_loops {
      self.issues.push(TypeIssue::new(
        TERMINATION_CODE,
        format!(
          "`#[total]` function `{name}` contains `while true` without a \
           `break`: termination is not shown (the loop runs forever)"
        ),
        IssueAt::Expr(*condition),
      ));
    }
    match decreases {
      None =>
        for (call, callee, _, _, _) in calls {
          if callee == name {
            self.issues.push(TypeIssue::new(
              TERMINATION_CODE,
              format!(
                "`#[total]` function `{name}` calls itself recursively without \
                 `#[decreases(...)]`: termination is not shown (add `#[decreases(p)]` \
                 and pass a smaller `p` at every recursive call)"
              ),
              IssueAt::Expr(call),
            ));
          } else {
            self.issues.push(TypeIssue::new(
              TERMINATION_CODE,
              format!(
                "`#[total]` function `{name}` calls `{callee}` in a recursive \
                 cycle without `#[decreases(...)]` on `{name}`: termination is \
                 not shown (add `#[decreases(p)]` and pass a smaller `p` at \
                 every call in the cycle)"
              ),
              IssueAt::Expr(call),
            ));
          }
        },
      Some(text) => {
        let measure = text.trim();
        let Some(index) = params.iter().position(|param| param == measure) else {
          self.issues.push(TypeIssue::new(
            TERMINATION_CODE,
            format!(
              "`#[decreases({measure})]` on `{name}` does not name a parameter: \
               termination requires a measure over a parameter (for example \
               `#[decreases(n)]`)"
            ),
            IssueAt::Item,
          ));
          return;
        };
        if measure_is_number {
          self.issues.push(TypeIssue::new(
            TERMINATION_CODE,
            format!(
              "`#[decreases({measure})]` on `{name}` measures `{measure}`, whose \
               type is `Number`: repeated subtraction of a non-integer never \
               reaches a base case (termination): use an `Int` measure"
            ),
            IssueAt::Item,
          ));
          return;
        }
        for (call, callee, args, shadowed, guarded) in calls {
          // For a call into the cycle, the argument that must
          // decrease is the callee's own measure parameter when it
          // declares one, and this function's measure position
          // otherwise.
          let callee_index = if callee == name {
            index
          } else {
            callee_info
              .get(&callee)
              .and_then(|(callee_params, callee_decreases)| {
                callee_decreases.as_deref().and_then(|callee_text| {
                  callee_params
                    .iter()
                    .position(|param| param == callee_text.trim())
                })
              })
              .unwrap_or(index)
          };
          if shadowed.contains(measure) || !is_decreased(&self.body, &args, callee_index, measure) {
            self.issues.push(TypeIssue::new(
              TERMINATION_CODE,
              format!(
                "recursive call to `{callee}` does not decrease `{measure}` as \
                 required by `#[decreases({measure})]` (termination): pass \
                 `{measure} - …` for `{measure}`"
              ),
              IssueAt::Expr(call),
            ));
          }
          if !guarded {
            self.issues.push(TypeIssue::new(
              TERMINATION_CODE,
              format!(
                "recursive call to `{callee}` in `{name}` is not guarded by a \
                 base case: `#[decreases({measure})]` requires a conditional \
                 exit that stops the recursion (for example \
                 `if {measure} <= 0 {{ … }} else {{ … }}`), because the call \
                 is reached on every invocation"
              ),
              IssueAt::Expr(call),
            ));
          }
        }
      },
    }
  }
}

/// Whether the argument for the parameter at `index` (named `param`)
/// is written as `param - …` with an acceptable subtrahend (see
/// [`is_acceptable_subtrahend`]).
fn is_decreased(body: &Body, args: &[CallArg], index: usize, param: &str) -> bool {
  let mut positional = 0_usize;
  for arg in args {
    match arg {
      CallArg::Positional(id) => {
        if positional == index {
          return is_smaller(body, *id, param);
        }
        positional += 1;
      },
      CallArg::Named { key, value } =>
        if key == param {
          return is_smaller(body, *value, param);
        },
      // A spread before the measure argument is found hides which
      // value lands in `param`.
      CallArg::Spread(_) => return false,
    }
  }
  false
}

/// Whether `id` is syntactically `param - <expr>` with an acceptable
/// subtrahend.
fn is_smaller(body: &Body, id: ExprId, param: &str) -> bool {
  let Some(Expr::Binary {
    op: BinaryOp::Subtract,
    left,
    right,
  }) = body.exprs.get(id.index())
  else {
    return false;
  };
  let Some(Expr::Name(left_name)) = body.exprs.get(left.index()) else {
    return false;
  };
  left_name == param && is_acceptable_subtrahend(body, *right)
}

/// Whether the subtrahend of `param - …` is syntactically acceptable.
///
/// Choice: reject non-trivial arithmetic forms rather than trying to
/// prove them positive. Only two shapes are acceptable:
///
/// - constant-folded positive literal arithmetic (the existing
///   folder): a bare integer literal (`n - 0`, `n - 0n`), unary `+`
///   over one (`n - +0`, transparent), unary `-` over a foldable
///   literal (`n - -1` rejected, `n - -(0 - 1)` accepted), a negated
///   non-literal (`n - -k`, not foldable, rejected), and a binary
///   `+`/`-`/`*` subtrahend are accepted only when they fold, over
///   integer literals, to a positive value — so `n - (0 - 1)` and
///   `n - (1 - 1)` are rejected while `n - (2 - 1)` is accepted. A
///   literal that is not an integer (a float, an overflowing integer)
///   does not fold and is rejected.
/// - a name, call, or member subtrahend (whose sign this syntactic
///   check cannot see) is accepted. This is the documented
///   `stay(n - k, k)` residual (SV3, re-confirmed S12a): with `k`
///   unknown the subtrahend may be zero or negative, so the measure
///   need not decrease. Closing it requires proving the subtrahend
///   positive at the call site from guards/context — path-sensitive
///   facts (enclosing `if` conditions, early-exit negations) that
///   the recursive-call walk does not track (it records only
///   guarded/shadowed). A sound fix must also decide call/member
///   subtrahends (unknown sign by default) and only then flip the
///   accepting test in `contracts.rs` deliberately, with that
///   justification — not silently. Until then this acceptance is
///   the accepted residual, not a proof.
///
/// Every other composite form is rejected, however it evaluates:
/// an `if`/`match`/block (parenthesized or not) such as
/// `n - (if true { 0 } else { 0 })`, a pipe, an index, a path, a
/// tuple, a template, a closure, and so on all fail here, so a
/// concretely-zero subtrahend hidden inside a composite expression
/// cannot masquerade as a decrease.
fn is_acceptable_subtrahend(body: &Body, id: ExprId) -> bool {
  match body.exprs.get(id.index()) {
    Some(Expr::NumberLiteral(text)) => parse_int_literal(text).is_some_and(|value| value > 0),
    Some(Expr::Unary {
      op: UnaryOp::Plus,
      arg,
    }) => is_acceptable_subtrahend(body, *arg),
    Some(Expr::Unary {
      op: UnaryOp::Negate,
      ..
    }) => constant_value(body, id, 0).is_some_and(|value| value > 0),
    Some(Expr::Binary { .. }) => constant_value(body, id, 0).is_some_and(|value| value > 0),
    Some(Expr::Name(_) | Expr::Call { .. } | Expr::Member { .. }) => true,
    _ => false,
  }
}

/// The constant value of a literal-arithmetic expression (`1`,
/// `-(2 + 3)`, `0x10 - 1`), or `None` when it is not one or overflows.
fn constant_value(body: &Body, id: ExprId, depth: usize) -> Option<i128> {
  if depth > 64 {
    return None;
  }
  match body.exprs.get(id.index())? {
    Expr::NumberLiteral(text) => parse_int_literal(text),
    Expr::Unary {
      op: UnaryOp::Negate,
      arg,
    } => constant_value(body, *arg, depth + 1)?.checked_neg(),
    Expr::Unary {
      op: UnaryOp::Plus,
      arg,
    } => constant_value(body, *arg, depth + 1),
    Expr::Binary { op, left, right } => {
      let left = constant_value(body, *left, depth + 1)?;
      let right = constant_value(body, *right, depth + 1)?;
      match op {
        BinaryOp::Add => left.checked_add(right),
        BinaryOp::Subtract => left.checked_sub(right),
        BinaryOp::Multiply => left.checked_mul(right),
        _ => None,
      }
    },
    _ => None,
  }
}

/// Parses an integer literal as written (`1_000`, `0xFF`, `10n`) into
/// its value; floats and exponents are not constant-folded here.
fn parse_int_literal(text: &str) -> Option<i128> {
  let digits: String = text
    .strip_suffix('n')
    .unwrap_or(text)
    .chars()
    .filter(|ch| *ch != '_')
    .collect();
  let (radix, digits) = [("0x", 16), ("0o", 8), ("0b", 2)]
    .iter()
    .find_map(|&(prefix, radix)| digits.strip_prefix(prefix).map(|rest| (radix, rest)))
    .unwrap_or((10, digits.as_str()));
  i128::from_str_radix(digits, radix).ok()
}

/// The syntactic state of the recursive-call walk.
struct CallWalk<'a> {
  body: &'a Body,
  targets: &'a BTreeSet<String>,
  calls: &'a mut Vec<RecursiveCall>,
  infinite_loops: &'a mut Vec<ExprId>,
}

impl CallWalk<'_> {
  /// Collects calls into the recursive cycle in a statement list,
  /// mirroring the reference walk's scoping. Nested `fn` bodies are
  /// not descended into. `shadowed` mirrors `bound` for bindings
  /// introduced after the function parameters: a name in it no
  /// longer denotes its parameter (if any) at the current point.
  /// `aliases` tracks local names bound directly to a cycle member
  /// (`let g = f`), which a later rebind of the name drops.
  /// Statements after an early-exit statement (a `return`, or an
  /// `if` one of whose branches returns) are guarded by that exit.
  /// Returns whether the tail of the list is guarded.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per statement kind in the recursive-call walk"
  )]
  fn walk_statements(
    &mut self,
    statements: &[Statement],
    bound: &mut BTreeSet<String>,
    shadowed: &mut BTreeSet<String>,
    aliases: &mut BTreeMap<String, String>,
    guarded: bool,
    depth: usize,
  ) -> bool {
    if depth > MAX_DEPTH {
      return guarded;
    }
    // Local `fn` names are hoisted over the whole statement list.
    for statement in statements {
      if let Statement::LocalFn { name: local, .. } = statement {
        bound.insert(local.clone());
        shadowed.insert(local.clone());
        aliases.remove(local);
      }
    }
    let mut after_guard = guarded;
    for statement in statements {
      let effective = after_guard;
      match statement {
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.walk_expr(*init, bound, shadowed, aliases, effective, depth + 1);
          if let Some(else_id) = else_block {
            self.walk_expr(*else_id, bound, shadowed, aliases, effective, depth + 1);
          }
          // `let g = f` (or `let g = h` for an existing alias `h`)
          // makes `g` an alias of the same cycle member.
          let single_bind = match self.body.patterns.get(pattern.index()) {
            Some(
              togi_hir::Pattern::Bind { name, .. } | togi_hir::Pattern::Identifier { name, .. },
            ) => Some(name.clone()),
            _ => None,
          };
          if let (Some(bind_name), Some(Expr::Name(source))) =
            (&single_bind, self.body.exprs.get(init.index()))
          {
            let canonical = aliases
              .get(source)
              .cloned()
              .or_else(|| resolve_callee(source, bound, aliases, self.targets));
            match canonical {
              Some(target) => {
                aliases.insert(bind_name.clone(), target);
              },
              None => {
                aliases.remove(bind_name);
              },
            }
          }
          for bound_name in pattern_names(self.body, *pattern) {
            let keep_alias =
              single_bind.as_ref() == Some(&bound_name) && aliases.contains_key(&bound_name);
            if !keep_alias {
              aliases.remove(&bound_name);
            }
            shadowed.insert(bound_name.clone());
            bound.insert(bound_name);
          }
        },
        Statement::Assign { target, value, .. } => {
          self.walk_expr(*target, bound, shadowed, aliases, effective, depth + 1);
          self.walk_expr(*value, bound, shadowed, aliases, effective, depth + 1);
          // Assigning to a bare name rebinds its value: afterwards the
          // name no longer holds the parameter's entry value, nor any
          // alias it held.
          if let Some(Expr::Name(target_name)) = self.body.exprs.get(target.index()) {
            shadowed.insert(target_name.clone());
            aliases.remove(target_name);
          }
        },
        Statement::Expr(id) => self.walk_expr(*id, bound, shadowed, aliases, effective, depth + 1),
        Statement::Return(value) =>
          if let Some(id) = value {
            self.walk_expr(*id, bound, shadowed, aliases, effective, depth + 1);
          },
        Statement::For {
          pattern,
          iterable,
          body: loop_body,
        } => {
          match iterable {
            ForIterable::Range { start, end, .. } => {
              self.walk_expr(*start, bound, shadowed, aliases, effective, depth + 1);
              self.walk_expr(*end, bound, shadowed, aliases, effective, depth + 1);
            },
            ForIterable::Expr(id) =>
              self.walk_expr(*id, bound, shadowed, aliases, effective, depth + 1),
          }
          let mut inner = bound.clone();
          let mut inner_shadowed = shadowed.clone();
          let mut inner_aliases = aliases.clone();
          for bound_name in pattern_names(self.body, *pattern) {
            inner_shadowed.insert(bound_name.clone());
            inner.insert(bound_name.clone());
            inner_aliases.remove(&bound_name);
          }
          self.walk_expr(
            *loop_body,
            &inner,
            &inner_shadowed,
            &inner_aliases,
            true,
            depth + 1,
          );
        },
        Statement::While {
          condition,
          body: loop_body,
        } => {
          let mut inner = bound.clone();
          let mut inner_shadowed = shadowed.clone();
          let mut inner_aliases = aliases.clone();
          match condition {
            IfCondition::Expr(id) => {
              self.walk_expr(*id, bound, shadowed, aliases, effective, depth + 1);
              if literal_bool(self.body, *id) == Some(true)
                && !contains_own_break(self.body, *loop_body)
              {
                self.infinite_loops.push(*id);
              }
            },
            IfCondition::Let { pattern, value } => {
              self.walk_expr(*value, bound, shadowed, aliases, effective, depth + 1);
              for bound_name in pattern_names(self.body, *pattern) {
                inner_shadowed.insert(bound_name.clone());
                inner.insert(bound_name.clone());
                inner_aliases.remove(&bound_name);
              }
            },
          }
          self.walk_expr(
            *loop_body,
            &inner,
            &inner_shadowed,
            &inner_aliases,
            true,
            depth + 1,
          );
        },
        // A nested `fn` body (`LocalFn`) is not a direct recursive
        // call of this function.
        Statement::Break
        | Statement::Continue
        | Statement::LocalFn { .. }
        | Statement::Unsupported { .. } => {},
      }
      if statement_exits(self.body, statement) {
        after_guard = true;
      }
    }
    after_guard
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the recursive-call walk"
  )]
  fn walk_expr(
    &mut self,
    id: ExprId,
    bound: &BTreeSet<String>,
    shadowed: &BTreeSet<String>,
    aliases: &BTreeMap<String, String>,
    guarded: bool,
    depth: usize,
  ) {
    if depth > MAX_DEPTH {
      return;
    }
    let Some(expr) = self.body.exprs.get(id.index()) else {
      return;
    };
    match expr {
      Expr::Call { callee, args, .. } => {
        if let Some(Expr::Name(callee_name)) = self.body.exprs.get(callee.index())
          && let Some(canonical) = resolve_callee(callee_name, bound, aliases, self.targets)
        {
          self
            .calls
            .push((id, canonical, args.clone(), shadowed.clone(), guarded));
        }
        self.walk_expr(*callee, bound, shadowed, aliases, guarded, depth + 1);
        for arg in args {
          match arg {
            CallArg::Positional(arg_id)
            | CallArg::Spread(arg_id)
            | CallArg::Named { value: arg_id, .. } => {
              self.walk_expr(*arg_id, bound, shadowed, aliases, guarded, depth + 1);
            },
          }
        }
      },
      Expr::Block { statements, tail } => {
        let mut inner = bound.clone();
        let mut inner_shadowed = shadowed.clone();
        let mut inner_aliases = aliases.clone();
        let tail_guarded = self.walk_statements(
          statements,
          &mut inner,
          &mut inner_shadowed,
          &mut inner_aliases,
          guarded,
          depth + 1,
        );
        if let Some(tail) = tail {
          self.walk_expr(
            *tail,
            &inner,
            &inner_shadowed,
            &inner_aliases,
            tail_guarded,
            depth + 1,
          );
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let mut inner = bound.clone();
        let mut inner_shadowed = shadowed.clone();
        let mut inner_aliases = aliases.clone();
        let condition_literal = match condition {
          IfCondition::Expr(cond) => {
            self.walk_expr(*cond, bound, shadowed, aliases, guarded, depth + 1);
            literal_bool(self.body, *cond)
          },
          IfCondition::Let { pattern, value } => {
            self.walk_expr(*value, bound, shadowed, aliases, guarded, depth + 1);
            for bound_name in pattern_names(self.body, *pattern) {
              inner_shadowed.insert(bound_name.clone());
              inner.insert(bound_name.clone());
              inner_aliases.remove(&bound_name);
            }
            None
          },
        };
        // A branch taken only under the condition is guarded by
        // it; a literal condition guards only the dead branch.
        let then_guarded = condition_literal != Some(true) || guarded;
        let else_guarded = condition_literal != Some(false) || guarded;
        self.walk_expr(
          *then_branch,
          &inner,
          &inner_shadowed,
          &inner_aliases,
          then_guarded,
          depth + 1,
        );
        if let Some(else_id) = else_branch {
          self.walk_expr(*else_id, bound, shadowed, aliases, else_guarded, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.walk_expr(*subject, bound, shadowed, aliases, guarded, depth + 1);
        for arm in arms {
          let mut inner = bound.clone();
          let mut inner_shadowed = shadowed.clone();
          let mut inner_aliases = aliases.clone();
          for bound_name in pattern_names(self.body, arm.pattern) {
            inner_shadowed.insert(bound_name.clone());
            inner.insert(bound_name.clone());
            inner_aliases.remove(&bound_name);
          }
          if let Some(guard) = arm.guard {
            self.walk_expr(
              guard,
              &inner,
              &inner_shadowed,
              &inner_aliases,
              true,
              depth + 1,
            );
          }
          self.walk_expr(
            arm.body,
            &inner,
            &inner_shadowed,
            &inner_aliases,
            true,
            depth + 1,
          );
        }
      },
      Expr::Handle { expr, clauses } => {
        self.walk_expr(*expr, bound, shadowed, aliases, guarded, depth + 1);
        for clause in clauses {
          let (params, clause_body) = match clause {
            HandlerClause::Operation { params, body, .. }
            | HandlerClause::Return { params, body } => (params, *body),
          };
          let mut inner = bound.clone();
          let mut inner_shadowed = shadowed.clone();
          let mut inner_aliases = aliases.clone();
          for param in params {
            inner_shadowed.insert(param.name.clone());
            inner.insert(param.name.clone());
            inner_aliases.remove(&param.name);
          }
          self.walk_expr(
            clause_body,
            &inner,
            &inner_shadowed,
            &inner_aliases,
            guarded,
            depth + 1,
          );
        }
      },
      Expr::Member { object, .. } =>
        self.walk_expr(*object, bound, shadowed, aliases, guarded, depth + 1),
      Expr::Record { fields } =>
        for field in fields {
          match field {
            RecordField::Field { value, .. } => {
              self.walk_expr(*value, bound, shadowed, aliases, guarded, depth + 1);
            },
            RecordField::Spread(spread) => {
              self.walk_expr(*spread, bound, shadowed, aliases, guarded, depth + 1);
            },
          }
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(tag_expr) = tag {
          self.walk_expr(*tag_expr, bound, shadowed, aliases, guarded, depth + 1);
        }
        for attribute in attributes {
          self.walk_expr(
            attribute.value(),
            bound,
            shadowed,
            aliases,
            guarded,
            depth + 1,
          );
        }
        for child in children {
          self.walk_expr(*child, bound, shadowed, aliases, guarded, depth + 1);
        }
      },
      Expr::Array(elems) | Expr::Tuple(elems) =>
        for elem in elems {
          self.walk_expr(*elem, bound, shadowed, aliases, guarded, depth + 1);
        },
      Expr::Template { exprs, tag, .. } =>
        for elem in tag.iter().chain(exprs.iter()) {
          self.walk_expr(*elem, bound, shadowed, aliases, guarded, depth + 1);
        },
      Expr::Unary { arg, .. } => self.walk_expr(*arg, bound, shadowed, aliases, guarded, depth + 1),
      Expr::Binary { op, left, right } => {
        self.walk_expr(*left, bound, shadowed, aliases, guarded, depth + 1);
        // The right operand of `&&`/`||` runs only conditionally.
        let right_guarded = guarded || matches!(op, BinaryOp::And | BinaryOp::Or);
        self.walk_expr(*right, bound, shadowed, aliases, right_guarded, depth + 1);
      },
      Expr::Range { start, end, .. }
      | Expr::Index {
        object: start,
        index: end,
      } => {
        self.walk_expr(*start, bound, shadowed, aliases, guarded, depth + 1);
        self.walk_expr(*end, bound, shadowed, aliases, guarded, depth + 1);
      },
      // A pipe into a cycle member (by name or alias) is a
      // recursive call whose first argument is the piped value:
      // synthesize the effective arguments (the left side, then any
      // written arguments) so the decrease rule sees the call as
      // `f(left, …)`.
      Expr::Pipe { left, right } => {
        self.walk_expr(*left, bound, shadowed, aliases, guarded, depth + 1);
        let right_expr = self.body.exprs.get(right.index());
        let name_target = match right_expr {
          Some(Expr::Name(right_name)) => resolve_callee(right_name, bound, aliases, self.targets),
          _ => None,
        };
        if let Some(canonical) = name_target {
          self.calls.push((
            id,
            canonical,
            vec![CallArg::Positional(*left)],
            shadowed.clone(),
            guarded,
          ));
        } else if let Some(Expr::Call { callee, args, .. }) = right_expr {
          let call_target = match self.body.exprs.get(callee.index()) {
            Some(Expr::Name(callee_name)) =>
              resolve_callee(callee_name, bound, aliases, self.targets),
            _ => None,
          };
          match call_target {
            Some(canonical) => {
              let mut effective = vec![CallArg::Positional(*left)];
              effective.extend(args.iter().cloned());
              self
                .calls
                .push((id, canonical, effective, shadowed.clone(), guarded));
              // Walk the written arguments for nested self-calls
              // without re-registering this call (already recorded,
              // with the pipe argument inserted).
              self.walk_expr(*callee, bound, shadowed, aliases, guarded, depth + 1);
              for arg in args {
                match arg {
                  CallArg::Positional(arg_id)
                  | CallArg::Spread(arg_id)
                  | CallArg::Named { value: arg_id, .. } => {
                    self.walk_expr(*arg_id, bound, shadowed, aliases, guarded, depth + 1);
                  },
                }
              }
            },
            None => self.walk_expr(*right, bound, shadowed, aliases, guarded, depth + 1),
          }
        } else {
          self.walk_expr(*right, bound, shadowed, aliases, guarded, depth + 1);
        }
      },
      Expr::New { callee, args } => {
        self.walk_expr(*callee, bound, shadowed, aliases, guarded, depth + 1);
        for arg in args {
          self.walk_expr(*arg, bound, shadowed, aliases, guarded, depth + 1);
        }
      },
      Expr::Propagate(inner)
      | Expr::Try(inner)
      | Expr::Await(inner)
      | Expr::Unsafe(inner)
      | Expr::Spread(inner) => self.walk_expr(*inner, bound, shadowed, aliases, guarded, depth + 1),
      Expr::Return(value) =>
        if let Some(inner) = value {
          self.walk_expr(*inner, bound, shadowed, aliases, guarded, depth + 1);
        },
      // A closure body runs (perhaps later) in this function's scope,
      // so a self-call inside it — with its arguments as written there —
      // counts exactly like a direct one. Closure parameters bind in
      // the closure's scope, like any other binder. Nested `fn` bodies
      // (`Statement::LocalFn`) are still not descended into.
      Expr::Closure {
        params,
        body: closure_body,
        ..
      } => {
        let mut inner = bound.clone();
        let mut inner_shadowed = shadowed.clone();
        let mut inner_aliases = aliases.clone();
        for param in params {
          inner_shadowed.insert(param.name.clone());
          inner.insert(param.name.clone());
          inner_aliases.remove(&param.name);
          if let Some(pattern) = param.pattern {
            for bound_name in pattern_names(self.body, pattern) {
              inner_shadowed.insert(bound_name.clone());
              inner.insert(bound_name.clone());
              inner_aliases.remove(&bound_name);
            }
          }
        }
        self.walk_expr(
          *closure_body,
          &inner,
          &inner_shadowed,
          &inner_aliases,
          guarded,
          depth + 1,
        );
      },
      Expr::ImportMeta
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => {},
    }
  }
}

/// The canonical cycle-member name a callee name denotes at this
/// point: a live local alias, or an unshadowed cycle-member name.
fn resolve_callee(
  callee_name: &str,
  bound: &BTreeSet<String>,
  aliases: &BTreeMap<String, String>,
  targets: &BTreeSet<String>,
) -> Option<String> {
  if let Some(canonical) = aliases.get(callee_name) {
    return Some(canonical.clone());
  }
  if targets.contains(callee_name) && !bound.contains(callee_name) {
    return Some(callee_name.to_owned());
  }
  None
}

/// Whether `id` is a boolean literal, and its value.
fn literal_bool(body: &Body, id: ExprId) -> Option<bool> {
  match body.exprs.get(id.index()) {
    Some(Expr::BooleanLiteral(value)) => Some(*value),
    _ => None,
  }
}

/// Whether a statement leaves the function (or the enclosing loop)
/// unconditionally, so code after it in the same list is unreachable
/// or behind that exit.
fn statement_exits(body: &Body, statement: &Statement) -> bool {
  match statement {
    Statement::Return(_) | Statement::Break | Statement::Continue => true,
    Statement::Expr(id) => expr_exits(body, *id, 0),
    _ => false,
  }
}

/// Whether an expression exits unconditionally: a `return`, a block
/// containing such a statement, or an `if` whose branches both do.
fn expr_exits(body: &Body, id: ExprId, depth: usize) -> bool {
  if depth > MAX_DEPTH {
    return false;
  }
  match body.exprs.get(id.index()) {
    Some(Expr::Return(_)) => true,
    Some(Expr::Block { statements, .. }) => statements
      .iter()
      .any(|statement| statement_exits(body, statement)),
    Some(Expr::If {
      then_branch,
      else_branch,
      ..
    }) => {
      // Either branch leaving unconditionally guards what follows:
      // the rest runs only on the path that did not leave.
      expr_exits(body, *then_branch, depth + 1)
        || else_branch.is_some_and(|else_id| expr_exits(body, else_id, depth + 1))
    },
    _ => false,
  }
}

/// Whether the loop body expression contains a `break` belonging to
/// this loop (not one nested in an inner loop or a closure).
fn contains_own_break(body: &Body, id: ExprId) -> bool {
  expr_has_own_break(body, id, 0, 0)
}

#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the own-break scan"
)]
fn expr_has_own_break(body: &Body, id: ExprId, nested: usize, depth: usize) -> bool {
  if depth > MAX_DEPTH {
    return false;
  }
  let Some(expr) = body.exprs.get(id.index()) else {
    return false;
  };
  match expr {
    Expr::Break => nested == 0,
    Expr::Block { statements, tail } =>
      statements_has_own_break(body, statements, nested, depth + 1)
        || tail.is_some_and(|tail| expr_has_own_break(body, tail, nested, depth + 1)),
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let in_condition = match condition {
        IfCondition::Expr(cond) => expr_has_own_break(body, *cond, nested, depth + 1),
        IfCondition::Let { value, .. } => expr_has_own_break(body, *value, nested, depth + 1),
      };
      in_condition
        || expr_has_own_break(body, *then_branch, nested, depth + 1)
        || else_branch.is_some_and(|else_id| expr_has_own_break(body, else_id, nested, depth + 1))
    },
    Expr::Match { subject, arms } =>
      expr_has_own_break(body, *subject, nested, depth + 1)
        || arms.iter().any(|arm| {
          arm
            .guard
            .is_some_and(|guard| expr_has_own_break(body, guard, nested, depth + 1))
            || expr_has_own_break(body, arm.body, nested, depth + 1)
        }),
    Expr::Call { callee, args, .. } =>
      expr_has_own_break(body, *callee, nested, depth + 1)
        || args.iter().any(|arg| match arg {
          CallArg::Positional(arg_id)
          | CallArg::Spread(arg_id)
          | CallArg::Named { value: arg_id, .. } =>
            expr_has_own_break(body, *arg_id, nested, depth + 1),
        }),
    Expr::Binary { left, right, .. }
    | Expr::Range {
      start: left,
      end: right,
      ..
    }
    | Expr::Index {
      object: left,
      index: right,
    }
    | Expr::Pipe { left, right } =>
      expr_has_own_break(body, *left, nested, depth + 1)
        || expr_has_own_break(body, *right, nested, depth + 1),
    Expr::Array(elems) | Expr::Tuple(elems) => elems
      .iter()
      .any(|elem| expr_has_own_break(body, *elem, nested, depth + 1)),
    Expr::Template { exprs, tag, .. } => tag
      .iter()
      .chain(exprs.iter())
      .any(|elem| expr_has_own_break(body, *elem, nested, depth + 1)),
    Expr::Record { fields } => fields.iter().any(|field| match field {
      RecordField::Field { value, .. } => expr_has_own_break(body, *value, nested, depth + 1),
      RecordField::Spread(spread) => expr_has_own_break(body, *spread, nested, depth + 1),
    }),
    Expr::Member { object, .. } => expr_has_own_break(body, *object, nested, depth + 1),
    Expr::Unary { arg, .. } => expr_has_own_break(body, *arg, nested, depth + 1),
    Expr::New { callee, args } =>
      expr_has_own_break(body, *callee, nested, depth + 1)
        || args
          .iter()
          .any(|arg| expr_has_own_break(body, *arg, nested, depth + 1)),
    Expr::Handle { expr, clauses } =>
      expr_has_own_break(body, *expr, nested, depth + 1)
        || clauses.iter().any(|clause| {
          let clause_body = match clause {
            HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
          };
          expr_has_own_break(body, clause_body, nested, depth + 1)
        }),
    Expr::Propagate(inner)
    | Expr::Try(inner)
    | Expr::Await(inner)
    | Expr::Unsafe(inner)
    | Expr::Spread(inner) => expr_has_own_break(body, *inner, nested, depth + 1),
    Expr::Return(value) =>
      value.is_some_and(|inner| expr_has_own_break(body, inner, nested, depth + 1)),
    Expr::Jsx {
      tag,
      attributes,
      children,
    } => {
      let in_tag = match tag {
        togi_hir::JsxTag::Component(tag_expr) =>
          expr_has_own_break(body, *tag_expr, nested, depth + 1),
        _ => false,
      };
      in_tag
        || attributes
          .iter()
          .any(|attribute| expr_has_own_break(body, attribute.value(), nested, depth + 1))
        || children
          .iter()
          .any(|child| expr_has_own_break(body, *child, nested, depth + 1))
    },
    // A `break` inside a closure body belongs to no loop here.
    Expr::Closure { .. }
    | Expr::ImportMeta
    | Expr::Name(_)
    | Expr::Path(_)
    | Expr::StringLiteral(_)
    | Expr::NumberLiteral(_)
    | Expr::BooleanLiteral(_)
    | Expr::Continue
    | Expr::Unsupported { .. } => false,
  }
}

fn statements_has_own_break(
  body: &Body,
  statements: &[Statement],
  nested: usize,
  depth: usize,
) -> bool {
  if depth > MAX_DEPTH {
    return false;
  }
  statements.iter().any(|statement| match statement {
    Statement::Break => nested == 0,
    Statement::While {
      body: loop_body, ..
    }
    | Statement::For {
      body: loop_body, ..
    } => expr_has_own_break(body, *loop_body, nested + 1, depth + 1),
    Statement::Let {
      init, else_block, ..
    } =>
      expr_has_own_break(body, *init, nested, depth + 1)
        || else_block.is_some_and(|else_id| expr_has_own_break(body, else_id, nested, depth + 1)),
    Statement::Assign { target, value, .. } =>
      expr_has_own_break(body, *target, nested, depth + 1)
        || expr_has_own_break(body, *value, nested, depth + 1),
    Statement::Expr(id) => expr_has_own_break(body, *id, nested, depth + 1),
    Statement::Return(value) =>
      value.is_some_and(|inner| expr_has_own_break(body, inner, nested, depth + 1)),
    Statement::Continue | Statement::LocalFn { .. } | Statement::Unsupported { .. } => false,
  })
}
