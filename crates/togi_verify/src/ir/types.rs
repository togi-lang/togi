use std::collections::{BTreeMap, BTreeSet};

/// Resolved import bindings of one file, keyed by local name.
///
/// `local -> (declaring file, exported name)`. Namespace imports use
/// `"*"` as the exported name (the written member selects the rest).
/// Only relative `.tg`/`.tgx` specifiers that resolve inside the
/// package are recorded; anything else stays unresolved, which the
/// pure-callee admission treats conservatively as impure.
pub type CalleeImports = BTreeMap<String, (String, String)>;

/// The resolved identity of a written callee name.
///
/// The identity is `(declaring file, exported name)` for a name
/// written in `caller_file`'s file, given that file's
/// [`CalleeImports`]. A plain name with no import entry is a
/// same-file reference; `Type::method` stays as written (its head
/// resolves through an import of `Type`, when present); `ns.member`
/// and `ns::member` take `member` in the namespace's file.
///
/// This is the best identity available in this crate: HIR carries no
/// resolved target for plain function calls (`ResolvedBody` only
/// classifies constructors/methods/etc.), so same-file and direct
/// togi-import references are exact, while re-export chains are not
/// followed (they resolve to the re-exporting file and simply miss).
#[must_use]
pub fn resolve_callee_key(
  caller_file: &str,
  imports: &CalleeImports,
  written: &str,
) -> (String, String) {
  if let Some(pos) = written.find("::") {
    let head = &written[.. pos];
    if let Some((file, imported)) = imports.get(head) {
      if imported == "*" {
        return (file.clone(), written[pos + 2 ..].to_owned());
      }
      return (file.clone(), written.to_owned());
    }
    return (caller_file.to_owned(), written.to_owned());
  }
  if let Some(pos) = written.find('.') {
    let head = &written[.. pos];
    if let Some((file, _imported)) = imports.get(head) {
      return (file.clone(), written[pos + 1 ..].to_owned());
    }
    return (caller_file.to_owned(), written.to_owned());
  }
  match imports.get(written) {
    Some((file, imported)) if imported != "*" => (file.clone(), imported.clone()),
    _ => (caller_file.to_owned(), written.to_owned()),
  }
}

/// A type in the Core Verification IR.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VType {
  /// Integers (`Int`).
  Int,
  /// Booleans (`Bool`).
  Bool,
  /// Real numbers (`Number` / `Float` / `Real`).
  Real,
  /// Any other type, kept by name (`String`, a record, …).
  Opaque(String),
}

impl VType {
  /// The SMT-LIB 2 sort for this type. Each opaque name gets its own
  /// sort, `TogiOpaque_<encoded>`, so two distinct opaque types are
  /// never conflated (e.g. as `Int`): ASCII alphanumerics are kept
  /// and every other byte of the name (including `_`) is encoded as
  /// `_xHH_`, which is deterministic and injective over the name
  /// bytes — `::`, spaces, and punctuation in free-text
  /// `Unsupported` messages cannot collide with literal text. The
  /// sort must be introduced with `(declare-sort <name> 0)` before
  /// use (see `smt::emit`).
  #[must_use]
  pub fn smt_name(&self) -> String {
    match self {
      Self::Int => "Int".to_owned(),
      Self::Bool => "Bool".to_owned(),
      Self::Real => "Real".to_owned(),
      Self::Opaque(name) => {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut encoded = String::with_capacity(name.len());
        for byte in name.bytes() {
          if byte.is_ascii_alphanumeric() {
            encoded.push(char::from(byte));
          } else {
            encoded.push_str("_x");
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0xf)]));
            encoded.push('_');
          }
        }
        format!("TogiOpaque_{encoded}")
      },
    }
  }

  /// The Lean 4 type for this type.
  #[must_use]
  pub fn lean_name(&self) -> String {
    match self {
      Self::Int => "Int".to_owned(),
      Self::Bool => "Bool".to_owned(),
      Self::Real => "Float".to_owned(),
      Self::Opaque(name) => {
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
          "Int".to_owned()
        } else {
          name.clone()
        }
      },
    }
  }
}

/// A unary operator in the Core Verification IR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VUnaryOp {
  /// `-x`
  Neg,
  /// `!x`
  Not,
}

/// A binary operator in the Core Verification IR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VBinaryOp {
  /// `a + b`
  Add,
  /// `a - b`
  Sub,
  /// `a * b`
  Mul,
  /// `a / b`
  Div,
  /// `a % b`
  Mod,
  /// `a == b`
  Eq,
  /// `a != b`
  Ne,
  /// `a < b`
  Lt,
  /// `a <= b`
  Le,
  /// `a > b`
  Gt,
  /// `a >= b`
  Ge,
  /// `a && b`
  And,
  /// `a || b`
  Or,
}

/// An expression in the Core Verification IR.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VExpr {
  /// A variable (`x`, `result`, …).
  Var(String),
  /// An integer literal.
  IntLit(i64),
  /// A boolean literal.
  BoolLit(bool),
  /// `op operand`
  Unary(VUnaryOp, Box<Self>),
  /// `left op right`
  Binary(VBinaryOp, Box<Self>, Box<Self>),
  /// `if cond { then } else { else }`
  If {
    /// The condition.
    cond: Box<Self>,
    /// The then branch.
    then_branch: Box<Self>,
    /// The else branch.
    else_branch: Box<Self>,
  },
  /// `let name = value; body`
  Let {
    /// The bound name.
    name: String,
    /// The bound value.
    value: Box<Self>,
    /// The body, evaluated with `name` bound.
    body: Box<Self>,
  },
  /// A call to another pure function by name.
  Call {
    /// The callee name.
    name: String,
    /// The arguments, in order.
    args: Vec<Self>,
  },
}

impl VExpr {
  /// Whether `target` occurs as a variable anywhere in this expression.
  #[must_use]
  pub fn references(&self, target: &str) -> bool {
    match self {
      Self::Var(name) => name == target,
      Self::IntLit(_) | Self::BoolLit(_) => false,
      Self::Unary(_, operand) => operand.references(target),
      Self::Binary(_, left, right) => left.references(target) || right.references(target),
      Self::If {
        cond,
        then_branch,
        else_branch,
      } =>
        cond.references(target) || then_branch.references(target) || else_branch.references(target),
      Self::Let { value, body, .. } => value.references(target) || body.references(target),
      Self::Call { args, .. } => args.iter().any(|arg| arg.references(target)),
    }
  }

  /// The variable names occurring free in this expression (names
  /// bound by an enclosing `let` in the expression do not count).
  #[must_use]
  pub fn free_vars(&self) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    self.collect_free_vars(&mut BTreeSet::new(), &mut out);
    out
  }

  fn collect_free_vars(&self, bound: &mut BTreeSet<String>, out: &mut BTreeSet<String>) {
    match self {
      Self::Var(name) =>
        if !bound.contains(name) {
          out.insert(name.clone());
        },
      Self::IntLit(_) | Self::BoolLit(_) => {},
      Self::Unary(_, operand) => operand.collect_free_vars(bound, out),
      Self::Binary(_, left, right) => {
        left.collect_free_vars(bound, out);
        right.collect_free_vars(bound, out);
      },
      Self::If {
        cond,
        then_branch,
        else_branch,
      } => {
        cond.collect_free_vars(bound, out);
        then_branch.collect_free_vars(bound, out);
        else_branch.collect_free_vars(bound, out);
      },
      Self::Let { name, value, body } => {
        value.collect_free_vars(bound, out);
        let inserted = bound.insert(name.clone());
        body.collect_free_vars(bound, out);
        if inserted {
          bound.remove(name);
        }
      },
      Self::Call { args, .. } =>
        for arg in args {
          arg.collect_free_vars(bound, out);
        },
    }
  }

  /// The names of every function called anywhere in this expression.
  #[must_use]
  pub fn calls(&self) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    self.collect_calls(&mut out);
    out
  }

  fn collect_calls(&self, out: &mut BTreeSet<String>) {
    match self {
      Self::Var(_) | Self::IntLit(_) | Self::BoolLit(_) => {},
      Self::Unary(_, operand) => operand.collect_calls(out),
      Self::Binary(_, left, right) => {
        left.collect_calls(out);
        right.collect_calls(out);
      },
      Self::If {
        cond,
        then_branch,
        else_branch,
      } => {
        cond.collect_calls(out);
        then_branch.collect_calls(out);
        else_branch.collect_calls(out);
      },
      Self::Let { value, body, .. } => {
        value.collect_calls(out);
        body.collect_calls(out);
      },
      Self::Call { name, args } => {
        out.insert(name.clone());
        for arg in args {
          arg.collect_calls(out);
        }
      },
    }
  }

  /// Every name occurring here, free or bound (variable occurrences
  /// plus `let` binder names): the exclusion set for alpha-renaming.
  fn all_names(&self, out: &mut BTreeSet<String>) {
    match self {
      Self::Var(name) => {
        out.insert(name.clone());
      },
      Self::IntLit(_) | Self::BoolLit(_) => {},
      Self::Unary(_, operand) => operand.all_names(out),
      Self::Binary(_, left, right) => {
        left.all_names(out);
        right.all_names(out);
      },
      Self::If {
        cond,
        then_branch,
        else_branch,
      } => {
        cond.all_names(out);
        then_branch.all_names(out);
        else_branch.all_names(out);
      },
      Self::Let { name, value, body } => {
        out.insert(name.clone());
        value.all_names(out);
        body.all_names(out);
      },
      Self::Call { args, .. } =>
        for arg in args {
          arg.all_names(out);
        },
    }
  }

  /// Renames the variable `old` to `new` where it refers to an
  /// enclosing binding of `old` (a nested `let old` shadows, so its
  /// body is untouched). Only used with a `new` occurring nowhere in
  /// `self`, so no rename can be captured.
  fn rename_var(&self, old: &str, new: &str) -> Self {
    match self {
      Self::Var(name) if name == old => Self::Var(new.to_owned()),
      Self::Var(_) | Self::IntLit(_) | Self::BoolLit(_) => self.clone(),
      Self::Unary(op, operand) => Self::Unary(*op, Box::new(operand.rename_var(old, new))),
      Self::Binary(op, left, right) => Self::Binary(
        *op,
        Box::new(left.rename_var(old, new)),
        Box::new(right.rename_var(old, new)),
      ),
      Self::If {
        cond,
        then_branch,
        else_branch,
      } => Self::If {
        cond: Box::new(cond.rename_var(old, new)),
        then_branch: Box::new(then_branch.rename_var(old, new)),
        else_branch: Box::new(else_branch.rename_var(old, new)),
      },
      Self::Let { name, value, body } => Self::Let {
        name: name.clone(),
        value: Box::new(value.rename_var(old, new)),
        body: if name == old {
          Box::new((**body).clone())
        } else {
          Box::new(body.rename_var(old, new))
        },
      },
      Self::Call { name, args } => Self::Call {
        name: name.clone(),
        args: args.iter().map(|arg| arg.rename_var(old, new)).collect(),
      },
    }
  }

  /// A copy of this expression with every variable named `from`
  /// replaced by `to` (used to inline `result` / `self` bindings).
  /// Capture-avoiding: when `to` references a `let` binder in scope
  /// at a substituted occurrence, that binder is alpha-renamed to a
  /// fresh name (occurring nowhere in the expression or in `to`)
  /// instead of silently rebinding the inserted reference.
  #[must_use]
  pub fn substitute(&self, from: &str, to: &Self) -> Self {
    match self {
      Self::Var(name) if name == from => to.clone(),
      Self::Var(_) | Self::IntLit(_) | Self::BoolLit(_) => self.clone(),
      Self::Unary(op, operand) => Self::Unary(*op, Box::new(operand.substitute(from, to))),
      Self::Binary(op, left, right) => Self::Binary(
        *op,
        Box::new(left.substitute(from, to)),
        Box::new(right.substitute(from, to)),
      ),
      Self::If {
        cond,
        then_branch,
        else_branch,
      } => Self::If {
        cond: Box::new(cond.substitute(from, to)),
        then_branch: Box::new(then_branch.substitute(from, to)),
        else_branch: Box::new(else_branch.substitute(from, to)),
      },
      Self::Let { name, value, body } => {
        let value = Box::new(value.substitute(from, to));
        if name == from {
          // The binder shadows `from` in the body: no substitution
          // reaches there.
          Self::Let {
            name: name.clone(),
            value,
            body: Box::new((**body).clone()),
          }
        } else if to.references(name) && body.references(from) {
          // Inserting `to` under this binder would capture its
          // reference to `name`: alpha-rename the binder first.
          let mut taken: BTreeSet<String> = BTreeSet::new();
          self.all_names(&mut taken);
          to.all_names(&mut taken);
          taken.insert(from.to_owned());
          let mut index = 0_usize;
          let fresh = loop {
            let candidate = format!("{name}_{index}");
            if !taken.contains(&candidate) {
              break candidate;
            }
            index += 1;
          };
          let renamed_body = body.rename_var(name, &fresh);
          Self::Let {
            name: fresh,
            value,
            body: Box::new(renamed_body.substitute(from, to)),
          }
        } else {
          Self::Let {
            name: name.clone(),
            value,
            body: Box::new(body.substitute(from, to)),
          }
        }
      },
      Self::Call { name, args } => Self::Call {
        name: name.clone(),
        args: args.iter().map(|arg| arg.substitute(from, to)).collect(),
      },
    }
  }
}

/// One extern / effectful / otherwise unverified dependency a lowered
/// function relies on. Every such call is an axiom in the Lean export
/// (ADR-0029) and is listed in the axioms manifest.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AxiomEntry {
  /// Package-relative path of the file declaring the function.
  pub file: String,
  /// The owning function's name.
  pub function: String,
  /// The callee that is assumed rather than verified.
  pub callee: String,
  /// Why the callee is an axiom (extern, effectful, unknown, …).
  pub reason: String,
}

/// One contract clause lowered into the IR.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VClause {
  /// `"requires"` or `"ensures"`.
  pub kind: String,
  /// The clause label, when written (`#[requires(valid: …)]`).
  pub name: Option<String>,
  /// The lowered clause expression, or `None` when unsupported.
  pub expr: Option<VExpr>,
  /// Why the clause could not be lowered, when `expr` is `None`.
  pub unsupported_reason: Option<String>,
}

/// One refinement guard (`T where predicate`, ADR-0029) lowered into
/// the IR, with `self` already bound to the guarded value's name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VRefinement {
  /// The guarded parameter's name, or `"result"` for the return type.
  pub target: String,
  /// Whether this guards the return value (vs. a parameter).
  pub is_return: bool,
  /// The lowered predicate, or `None` when unsupported.
  pub expr: Option<VExpr>,
  /// Why the predicate could not be lowered, when `expr` is `None`.
  pub unsupported_reason: Option<String>,
}

/// One `#[invariant(...)]` clause on a `while` loop (ADR-0029),
/// lowered into initiation and preservation obligations.
///
/// `initiation` is the invariant after substituting the simple
/// bindings that precede the loop; `preservation` is the invariant
/// after substituting one straight-line execution of the loop body.
/// `assumptions` are every invariant on the same loop (the hypotheses
/// preservation may assume). Anything outside the straight-line pure
/// fragment leaves the corresponding field `None` with an
/// `unsupported_reason` instead.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VLoopInvariant {
  /// The invariant as written (`i <= n`), when labelled.
  pub name: Option<String>,
  /// The lowered invariant predicate.
  pub invariant: Option<VExpr>,
  /// The lowered loop guard, when it is a plain expression.
  pub guard: Option<VExpr>,
  /// The invariant at loop entry (initiation target), after
  /// substituting the simple bindings that precede the loop. It is
  /// checked unconditionally (no guard): runtime invariant checks
  /// run at the loop head even when the guard is already false, so a
  /// guard-conditioned initiation would prove any invariant
  /// vacuously on a loop that is never entered.
  pub initiation: Option<VExpr>,
  /// The invariant after one loop-body execution (preservation target).
  pub preservation: Option<VExpr>,
  /// Every invariant on the same loop, including this one.
  pub assumptions: Vec<VExpr>,
  /// Why an obligation could not be lowered, when a field is `None`.
  pub unsupported_reason: Option<String>,
}

/// The declared contract of one same-package pure callee.
///
/// Carried on every lowered function in the package (see
/// [`VFunction::callee_contracts`]) so SMT emission can instantiate
/// it at call sites without a separate registry parameter.
///
/// Semantics (modular verification, G4): ALL declared contracts
/// whose clauses lowered into the SMT fragment without `/` or `%`
/// are assumed at call sites — the standard modular contract
/// semantics in which a caller is checked against callee contracts
/// and each callee body is checked against its own contracts
/// separately. A caller verdict is therefore conditional on the
/// callee contracts it used; the callee's own obligation is still
/// reported independently in the receipt (a false callee `ensures`
/// is a counterexample there, and compiled calls are additionally
/// runtime-guarded), so assuming a contract never hides its
/// refutation. Contracts with any unsupported or `/`/`%` clause are
/// excluded entirely: an unlowered contract is not assumed.
/// `ensures` are instantiated only under `requires` (the callee's
/// `#[requires]` plus parameter refinements), so a caller that
/// cannot establish the callee's requires from its own hypotheses
/// does not get the contract for free.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VContract {
  /// Names a call site may use for this callee: the display name
  /// (`Type::method`) and the plain name, mirroring `pure_callees`.
  /// Matching is by resolved `(file, name)` identity first (see
  /// [`resolve_callee_key`]); these names are only the fallback for
  /// a name that matches exactly one contract package-wide.
  pub names: Vec<String>,
  /// Package-relative path of the file declaring the callee: half
  /// of its resolved identity. Two files may declare same-named
  /// callees with different contracts; the file keeps them apart.
  pub file: String,
  /// The callee's display name (`Type::method` for a method).
  pub function: String,
  /// The callee file's resolved togi imports, used to resolve the
  /// written names in `calls` against this contract's file.
  pub imports: CalleeImports,
  /// Callee parameters, in order: name and IR type.
  pub params: Vec<(String, VType)>,
  /// Premises: lowered `#[requires]` expressions followed by
  /// parameter-refinement expressions (with `self` already bound
  /// to the parameter name).
  pub requires: Vec<VExpr>,
  /// Conclusions: lowered `#[ensures]` expressions followed by
  /// return-refinement expressions (`result` refers to the
  /// callee's return value).
  pub ensures: Vec<VExpr>,
  /// Callee names called by the callee's lowered body, used to
  /// keep recursive/mutually-recursive callees from assuming the
  /// caller (and each other) circularly.
  pub calls: BTreeSet<String>,
}

/// A pure function lowered into the Core Verification IR.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VFunction {
  /// Package-relative path of the file declaring the function.
  pub file: String,
  /// The function's name (`Type::name` for a method).
  pub function: String,
  /// Parameters, in order: name and IR type.
  pub params: Vec<(String, VType)>,
  /// The return type.
  pub return_type: VType,
  /// The lowered body expression, or `None` when the body is outside
  /// the pure fragment (see `unsupported_reason`).
  pub body: Option<VExpr>,
  /// Why the body could not be lowered.
  pub unsupported_reason: Option<String>,
  /// `#[requires(...)]` clauses, in source order.
  pub requires: Vec<VClause>,
  /// `#[ensures(...)]` clauses, in source order.
  pub ensures: Vec<VClause>,
  /// Refinement guards from the signature, in source order.
  pub refinements: Vec<VRefinement>,
  /// `#[invariant(...)]` clauses on `while` loops, in source order.
  pub loop_invariants: Vec<VLoopInvariant>,
  /// Declared contracts of same-package pure callees, attached by
  /// `verify_package` after lowering (empty for standalone
  /// lowering): SMT emission instantiates them at call sites.
  /// Carrying the registry here keeps emission working for the
  /// receipt's `functions` (e.g. `--emit-smt`) with no extra
  /// parameter threaded through callers.
  pub callee_contracts: Vec<VContract>,
  /// Resolved togi imports of this function's file (see
  /// [`CalleeImports`]), used by SMT emission to resolve a written
  /// callee name to its `(file, name)` identity for contract
  /// matching. Empty for standalone lowering.
  pub callee_imports: CalleeImports,
}

impl VFunction {
  /// Whether the function is effect-free and fully lowered (body and
  /// every clause), so it can be exported to Lean / SMT.
  #[must_use]
  pub fn is_pure(&self) -> bool {
    self.body.is_some()
      && self.requires.iter().all(|clause| clause.expr.is_some())
      && self.ensures.iter().all(|clause| clause.expr.is_some())
      && self.refinements.iter().all(|guard| guard.expr.is_some())
      && self.loop_invariants.iter().all(|invariant| {
        invariant.invariant.is_some()
          && invariant.initiation.is_some()
          && invariant.preservation.is_some()
      })
  }
}
