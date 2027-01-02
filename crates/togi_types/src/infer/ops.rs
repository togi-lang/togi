use super::{
  BinaryOp,
  BuiltinBound,
  Checker,
  DeferredCheck,
  Expr,
  ExprId,
  FxHashSet,
  IssueAt,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  UnaryOp,
};

/// The code of the `x == x` / `x != x` NaN-trap warning. Defined here
/// rather than in `togi_db`'s code table, alongside the other
/// type-checker-local codes.
pub(super) const NAN_SELF_COMPARISON_CODE: &str = "togi/nan-self-comparison";

impl Checker<'_> {
  pub(super) fn unary_result(&mut self, op: UnaryOp, operand: &Type, at_id: ExprId) -> Type {
    let pruned = self.resolve(operand);
    match op {
      UnaryOp::Not => {
        self.check_bool(at_id, operand);
        Type::bool_()
      },
      UnaryOp::Negate | UnaryOp::Plus => match pruned.data() {
        TypeData::Int | TypeData::Number | TypeData::BigInt => pruned.clone(),
        TypeData::Extern => Type::extern_(),
        // (`Unknown` falls through to the mismatch arm: ADR-0004.)
        TypeData::Var(id) => {
          let id = *id;
          let int_ty = Type::int();
          let _ = self.bind_var(id, &int_ty);
          int_ty
        },
        _ => {
          let number_ty = Type::number();
          self.mismatch(IssueAt::Expr(at_id), &number_ty, &pruned);
          Type::extern_()
        },
      },
    }
  }

  pub(super) fn binary_result(
    &mut self,
    op: BinaryOp,
    left: &Type,
    right: &Type,
    right_id: ExprId,
    left_id: ExprId,
    diagnose: bool,
  ) -> Type {
    let left_pruned = self.resolve(left);
    let right_pruned = self.resolve(right);
    match op {
      BinaryOp::And | BinaryOp::Or => {
        self.check_bool(left_id, left);
        self.check_bool(right_id, right);
        Type::bool_()
      },
      BinaryOp::Equal | BinaryOp::NotEqual => {
        if diagnose {
          self.check_nan_self_comparison(op, left, right, left_id, right_id);
          self.check_equality(left, right, right_id);
        }
        Type::bool_()
      },
      BinaryOp::LessThan
      | BinaryOp::GreaterThan
      | BinaryOp::LessOrEqual
      | BinaryOp::GreaterOrEqual => {
        if diagnose {
          self.check_solved(DeferredCheck::Ordering {
            at: right_id,
            left: left.clone(),
            right: right.clone(),
          });
        }
        Type::bool_()
      },
      arithmetic @ (BinaryOp::Add
      | BinaryOp::Subtract
      | BinaryOp::Multiply
      | BinaryOp::Divide
      | BinaryOp::Remainder
      | BinaryOp::Power) => self.arithmetic_result(
        arithmetic,
        &left_pruned,
        &right_pruned,
        left_id,
        right_id,
        diagnose,
      ),
    }
  }

  /// Warns on `x == x` / `x != x` for an `Int`/`Number` local `x`:
  /// the comparison is a tautology. For a `Number` (or a union
  /// containing one) the warning also names the `NaN` trap: under
  /// `SameValueZero` `NaN == NaN` is true, so the classic `n != n`
  /// NaN guard is silently always false. An `Int` can never hold
  /// `NaN`, so its warning is a plain tautology note. A warning, not
  /// an error, so existing code keeps compiling.
  pub(super) fn check_nan_self_comparison(
    &mut self,
    op: BinaryOp,
    left: &Type,
    right: &Type,
    left_id: ExprId,
    right_id: ExprId,
  ) {
    // Whether the value can hold `NaN`: a `Number`, or a union
    // containing one (at any depth). A plain `Int` cannot, and a
    // union cannot only when *every* member is `Int` or an integer
    // literal — `Int | String` and `Int | Unknown` stay unclassified.
    fn can_hold_nan(checker: &Checker<'_>, ty: &Type, depth: usize) -> Option<bool> {
      if depth > 64 {
        return None;
      }
      match checker.resolve(ty).data() {
        TypeData::Number => Some(true),
        TypeData::Int => Some(false),
        TypeData::Literal(text) if text.trim().parse::<i128>().is_ok() => Some(false),
        TypeData::Union(members) => {
          let mut all_int = !members.is_empty();
          for member in members {
            match can_hold_nan(checker, member, depth + 1) {
              Some(true) => return Some(true),
              Some(false) => {},
              None => all_int = false,
            }
          }
          all_int.then_some(false)
        },
        _ => None,
      }
    }
    let name_of = |id: ExprId| match self.body.exprs.get(id.index()) {
      Some(Expr::Name(name)) => Some(name.clone()),
      Some(Expr::Path(segments)) if segments.len() == 1 => segments.first().cloned(),
      _ => None,
    };
    let (Some(left_name), Some(right_name)) = (name_of(left_id), name_of(right_id)) else {
      return;
    };
    if left_name != right_name {
      return;
    }
    let classified = can_hold_nan(self, left, 0).or_else(|| can_hold_nan(self, right, 0));
    let Some(can_nan) = classified else {
      return;
    };
    let ty_name = can_hold_nan(self, left, 0).map_or_else(
      || self.resolve(right).print_abbreviated(),
      |_| self.resolve(left).print_abbreviated(),
    );
    let (symbol, truth) = match op {
      BinaryOp::Equal => ("==", "always true"),
      _ => ("!=", "always false"),
    };
    let message = if can_nan {
      format!(
        "`{left_name} {symbol} {left_name}` on {ty_name} is {truth}: togi `==` uses \
         SameValueZero (`NaN == NaN` is true), so it can never detect NaN; \
         use `Number.isNaN({left_name})` to test for NaN"
      )
    } else {
      format!("`{left_name} {symbol} {left_name}` on {ty_name} is {truth}")
    };
    self.issues.push(TypeIssue::warning(
      NAN_SELF_COMPARISON_CODE,
      message,
      IssueAt::Expr(right_id),
    ));
  }

  /// ADR-0025: `==` needs two operands of the same type (modulo the
  /// `Int`/`Number` qualifier), and never works on a generic type
  /// parameter without an `Eq` bound — generic code declares
  /// `<T: Eq>` (or takes a comparison function).
  /// `Extern` (the interim JavaScript hole) and `Never` pass silently;
  /// inference variables bind to the other side.
  pub(super) fn check_equality(&mut self, left: &Type, right: &Type, right_id: ExprId) {
    let left_pruned = self.resolve(left);
    let right_pruned = self.resolve(right);
    if left_pruned.is_extern()
      || right_pruned.is_extern()
      || left_pruned.is_never()
      || right_pruned.is_never()
    {
      return;
    }
    for side in [&left_pruned, &right_pruned] {
      if let TypeData::Param { owner, index, name } = side.data()
        && !self.param_declares_bound(owner, *index, BuiltinBound::Eq)
      {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!("`==` cannot compare values of generic type `{name}`"),
          IssueAt::Expr(right_id),
        ));
        return;
      }
    }
    if matches!(left_pruned.data(), TypeData::Var(_))
      || matches!(right_pruned.data(), TypeData::Var(_))
    {
      let (left_pruned, right_pruned) = (left_pruned.clone(), right_pruned.clone());
      let _ = self.assignable(&left_pruned, &right_pruned);
      self.check_solved(DeferredCheck::Equality {
        at: right_id,
        left: left_pruned,
        right: right_pruned,
      });
      return;
    }
    // ADR-0004: an undecoded `Unknown` cannot be compared to a
    // concrete value (nested `Unknown` inside an otherwise equal
    // shape, e.g. `Some(None) == Some(None)`, still passes below).
    if left_pruned.is_unknown() ^ right_pruned.is_unknown() {
      let expected = if left_pruned.is_unknown() {
        &right_pruned
      } else {
        &left_pruned
      };
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected {}, found Unknown (cannot compare an undecoded `Unknown`; decode it first)",
          expected.print_abbreviated(),
        ),
        IssueAt::Expr(right_id),
      ));
      return;
    }
    let numeric = |ty: &Type| matches!(ty.data(), TypeData::Int | TypeData::Number);
    if numeric(&left_pruned) && numeric(&right_pruned) {
      return;
    }
    if left_pruned == right_pruned || Self::equality_compatible(&left_pruned, &right_pruned, 0) {
      if left_pruned != right_pruned {
        // Bind inference variables nested inside composite types
        // (e.g. `Option<x>` against `Option<Int>`) where they line up.
        let (left, right) = (left_pruned.clone(), right_pruned.clone());
        if !self.assignable_snapshot(&left, &right) {
          let _ = self.assignable_snapshot(&right, &left);
        }
      }
      self.check_solved(DeferredCheck::Equality {
        at: right_id,
        left: left_pruned,
        right: right_pruned,
      });
      return;
    }
    if Self::literal_kind(&left_pruned).is_some() || Self::literal_kind(&right_pruned).is_some() {
      let kinds = |ty: &Type| -> Vec<Option<&'static str>> {
        match ty.data() {
          TypeData::Union(members) => members.iter().map(Self::literal_kind).collect(),
          _ => vec![Self::literal_kind(ty)],
        }
      };
      let left_kinds = kinds(&left_pruned);
      let right_kinds = kinds(&right_pruned);
      let base_kind = |ty: &Type| match ty.data() {
        TypeData::Str => Some("String"),
        TypeData::Int | TypeData::Number => Some("number"),
        TypeData::Bool => Some("Bool"),
        _ => None,
      };
      let left_literal: Vec<&str> = left_kinds.iter().flatten().copied().collect();
      let right_literal: Vec<&str> = right_kinds.iter().flatten().copied().collect();
      let compatible = left_literal
        .iter()
        .any(|kind| right_literal.contains(kind) || base_kind(&right_pruned) == Some(*kind))
        || right_literal
          .iter()
          .any(|kind| left_literal.contains(kind) || base_kind(&left_pruned) == Some(*kind));
      if compatible {
        return;
      }
    }
    self.mismatch(IssueAt::Expr(right_id), &left_pruned, &right_pruned);
  }

  /// Whether two (already resolved) types can be the same type for
  /// `==`, treating a nested `Unknown`/inference variable/`Extern`/
  /// `Never` as compatible with anything. This lets `Some(None) ==
  /// Some(None)` (both `Option<Option<Unknown>>`) and
  /// `Some(Some(3)) == Some(None)` type-check: the bare `None`
  /// payload's type is `Unknown`, nested inside an otherwise equal
  /// shape. Structural shapes must line up component-wise.
  pub(super) fn equality_compatible(left: &Type, right: &Type, depth: usize) -> bool {
    if depth > 64 {
      return left == right;
    }
    if left == right {
      return true;
    }
    let wildcard = |ty: &Type| {
      ty.is_extern() || ty.is_never() || ty.is_unknown() || matches!(ty.data(), TypeData::Var(_))
    };
    if wildcard(left) || wildcard(right) {
      return true;
    }
    match (left.data(), right.data()) {
      (TypeData::Int | TypeData::Number, TypeData::Int | TypeData::Number) => true,
      (TypeData::Array(e), TypeData::Array(f))
      | (TypeData::Set(e), TypeData::Set(f))
      | (TypeData::Promise(e), TypeData::Promise(f)) => Self::equality_compatible(e, f, depth + 1),
      (TypeData::Map(ek, ev), TypeData::Map(fk, fv)) =>
        Self::equality_compatible(ek, fk, depth + 1) && Self::equality_compatible(ev, fv, depth + 1),
      (TypeData::Tuple(es), TypeData::Tuple(fs)) =>
        es.len() == fs.len()
          && es
            .iter()
            .zip(fs.iter())
            .all(|(e, f)| Self::equality_compatible(e, f, depth + 1)),
      (TypeData::Record { fields: ef, .. }, TypeData::Record { fields: ff, .. }) =>
        ef.len() == ff.len()
          && ef.iter().all(|(name, field_ty)| {
            ff.iter()
              .find(|(other_name, _)| other_name == name)
              .is_some_and(|(_, other_ty)| Self::equality_compatible(field_ty, other_ty, depth + 1))
          }),
      (
        TypeData::Nominal {
          decl: ed, args: ea, ..
        },
        TypeData::Nominal {
          decl: fd, args: fa, ..
        },
      ) =>
        ed == fd
          && ea.len() == fa.len()
          && ea
            .iter()
            .zip(fa.iter())
            .all(|(e, f)| Self::equality_compatible(e, f, depth + 1)),
      (
        TypeData::Function {
          params: ep,
          ret: er,
          ..
        },
        TypeData::Function {
          params: fp,
          ret: fr,
          ..
        },
      ) =>
        ep.len() == fp.len()
          && ep
            .iter()
            .zip(fp.iter())
            .all(|(e, f)| Self::equality_compatible(e, f, depth + 1))
          && Self::equality_compatible(er, fr, depth + 1),
      (TypeData::Union(es), TypeData::Union(fs)) =>
        es.len() == fs.len()
          && es.iter().all(|e| {
            fs.iter()
              .any(|f| Self::equality_compatible(e, f, depth + 1))
          }),
      _ => false,
    }
  }

  /// The base kind of a literal type text (`'x'` → `String`, `1` →
  /// `number`, `true` → `Bool`).
  pub(super) fn literal_kind(ty: &Type) -> Option<&'static str> {
    match ty.data() {
      TypeData::Literal(text) =>
        if text.starts_with('\'') || text.starts_with('"') {
          Some("String")
        } else if text == "true" || text == "false" {
          Some("Bool")
        } else {
          Some("number")
        },
      _ => None,
    }
  }

  /// Unifies one more branch type into an accumulated branch type for
  /// `if`/`match`/array literals without an expected type: a genuine
  /// disagreement is a mismatch at this branch, while compatible
  /// types widen (`Int` with `Number` gives `Number`).
  pub(super) fn unify_branch(&mut self, at: ExprId, acc: &Type, other: &Type) -> Type {
    let joined = self.join_types(acc, other);
    let acc_pruned = self.resolve(acc);
    let other_pruned = self.resolve(other);
    let lenient = |ty: &Type| {
      ty.is_extern() || ty.is_never() || ty.is_unknown() || matches!(ty.data(), TypeData::Var(_))
    };
    if lenient(&acc_pruned)
      || lenient(&other_pruned)
      || self.assignable_snapshot(&acc_pruned, &other_pruned)
      || self.assignable_snapshot(&other_pruned, &acc_pruned)
    {
      return joined;
    }
    self.mismatch(IssueAt::Expr(at), &acc_pruned, &other_pruned);
    joined
  }

  /// Checks the operands of `<`, `<=`, `>` and `>=`: two `Number`s,
  /// two `BigInt`s or two `String`s, two values of a generic
  /// parameter bounded `Ord`, or two values of a type deriving
  /// `Ord`. JavaScript turns anything else into a string or number
  /// first, which orders nothing useful.
  /// `false` when an operand's type is not solved yet.
  pub(super) fn check_ordering(&mut self, left: &Type, right: &Type, right_id: ExprId) -> bool {
    let left = self.resolve(left);
    let right = self.resolve(right);
    if left.is_extern() || right.is_extern() || left.is_never() || right.is_never() {
      return true;
    }
    // ADR-0004: an undecoded `Unknown` is not comparable.
    if left.is_unknown() {
      self.mismatch(IssueAt::Expr(right_id), &right, &left);
      return true;
    }
    if right.is_unknown() {
      self.mismatch(IssueAt::Expr(right_id), &left, &right);
      return true;
    }
    for side in [&left, &right] {
      // #46: nothing is known about how an unbounded generic
      // parameter orders; `<T: Ord>` is the way to promise it.
      if let TypeData::Param { owner, index, .. } = side.data()
        && !self.param_declares_bound(owner, *index, BuiltinBound::Ord)
      {
        let number_ty = Type::number();
        self.mismatch(IssueAt::Expr(right_id), &number_ty, side);
        return true;
      }
      if !matches!(side.data(), TypeData::Var(_))
        && Self::ordering_class(side).is_none()
        && !self.ordering_via_ord(side)
      {
        let found = self.prune(side).print_abbreviated();
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!(
            "expected Number, BigInt or String, found {found}; ordering compares two values of one of these types"
          ),
          IssueAt::Expr(right_id),
        ));
        return true;
      }
    }
    if let (Some(left_class), Some(right_class)) =
      (Self::ordering_class(&left), Self::ordering_class(&right))
    {
      if left_class != right_class {
        self.mismatch(IssueAt::Expr(right_id), &left, &right);
      }
      return true;
    }
    let left_ord = self.ordering_via_ord(&left);
    let right_ord = self.ordering_via_ord(&right);
    if left_ord && right_ord {
      if left != right {
        self.mismatch(IssueAt::Expr(right_id), &left, &right);
      }
      true
    } else if (left_ord || right_ord)
      && (Self::ordering_class(&left).is_some() || Self::ordering_class(&right).is_some())
    {
      self.mismatch(IssueAt::Expr(right_id), &left, &right);
      true
    } else {
      false
    }
  }

  /// Whether ordering on `ty` is promised by an `Ord` bound or
  /// derive rather than by the scalar classes: a generic parameter
  /// declaring `Ord`, or a `struct`/`enum` deriving it (with field
  /// types satisfying it).
  fn ordering_via_ord(&mut self, ty: &Type) -> bool {
    match ty.data() {
      TypeData::Param { owner, index, .. } =>
        self.param_declares_bound(owner, *index, BuiltinBound::Ord),
      TypeData::Nominal { decl, .. } if decl.module != "core" =>
        self.nominal_derives_bound(decl, BuiltinBound::Ord)
          && self.satisfies_bound(ty, BuiltinBound::Ord),
      _ => false,
    }
  }

  /// The type `ty` orders as (`Number`, `BigInt` or `String`), with a
  /// literal type or a union of them counting as its base type.
  pub(super) fn ordering_class(ty: &Type) -> Option<&'static str> {
    match ty.data() {
      TypeData::Int | TypeData::Number => Some("Number"),
      TypeData::BigInt => Some("BigInt"),
      TypeData::Str => Some("String"),
      TypeData::Literal(_) => match Self::literal_kind(ty) {
        Some("String") => Some("String"),
        Some("number") => Some("Number"),
        _ => None,
      },
      TypeData::Union(members) => {
        let first = Self::ordering_class(members.first()?)?;
        members
          .iter()
          .all(|member| Self::ordering_class(member) == Some(first))
          .then_some(first)
      },
      _ => None,
    }
  }

  /// Why values of the resolved type `ty` have no structural equality,
  /// if they do not: a `struct` or `enum` in it, at any depth, without
  /// `#[derive(Eq)]` (ADR-0009), or a generic parameter without an
  /// `Eq` bound (ADR-0025).
  /// Without this `==` would compare such a part by reference.
  pub(super) fn equality_gap(&mut self, ty: &Type, seen: &mut FxHashSet<Type>) -> Option<String> {
    let parts: Vec<Type> = match ty.data() {
      TypeData::Param { owner, index, name } => {
        if self.param_declares_bound(owner, *index, BuiltinBound::Eq) {
          return None;
        }
        return Some(format!(
          "`==` cannot compare values of generic type `{name}`"
        ));
      },
      TypeData::Array(elem) | TypeData::Set(elem) => vec![(**elem).clone()],
      TypeData::Map(key, value) => vec![(**key).clone(), (**value).clone()],
      TypeData::Tuple(parts) | TypeData::Union(parts) => parts.clone(),
      TypeData::Record { fields, .. } => fields.iter().map(|(_, field)| field.clone()).collect(),
      TypeData::Nominal { decl, name, args } => {
        if decl.module == "core" {
          // `Ref`, `JsArray` and `JsMap` are references.
          if ty.option_inner().is_none() && ty.result_args().is_none() {
            return None;
          }
          args.clone()
        } else if self.nominal_derives_eq(decl) {
          if !seen.insert(ty.clone()) || seen.len() > 64 {
            return None;
          }
          self.nominal_field_types(ty)
        } else {
          return Some(format!(
            "`==` on `{name}` requires `#[derive(Eq)]` on its declaration"
          ));
        }
      },
      _ => return None,
    };
    parts.iter().find_map(|part| {
      let part = self.resolve(part);
      self.equality_gap(&part, seen)
    })
  }

  pub(super) fn type_class(ty: &Type) -> &'static str {
    match ty.data() {
      TypeData::Int => "Int",
      TypeData::Number => "Number",
      TypeData::BigInt => "BigInt",
      TypeData::Str => "String",
      TypeData::Bool => "Bool",
      TypeData::Var(_) => "var",
      TypeData::Extern => "Extern",
      TypeData::Unknown => "Unknown",
      TypeData::Never => "Never",
      _ => "other",
    }
  }
}
