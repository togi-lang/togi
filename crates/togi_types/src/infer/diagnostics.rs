use super::{
  AMBIGUOUS_VARIANT_CODE,
  Checker,
  ConstructorKind,
  ConstructorTarget,
  EFFECT_MISMATCH_CODE,
  Expr,
  IssueAt,
  Item,
  ResolvedExpr,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  decl_key_of,
  qualified_variant_name,
  resolve_decl_for_path,
};

impl Checker<'_> {
  pub(super) fn mismatch(&mut self, at: IssueAt, expected: &Type, found: &Type) {
    let expected = self.prune(expected);
    let found = self.prune(found);
    // A shape-matching function mismatch is about effects alone:
    // name the extra effects under `togi/effect-mismatch`.
    if let Some(extra) = self.effect_mismatch_extra.take()
      && !extra.is_empty()
      && matches!(expected.data(), TypeData::Function { .. })
      && matches!(found.data(), TypeData::Function { .. })
    {
      self.issues.push(TypeIssue::new(
        EFFECT_MISMATCH_CODE,
        format!(
          "expected {}, found {}; the found function performs {} which the expected type does not allow",
          expected.print_abbreviated(),
          found.print_abbreviated(),
          extra.join(" + ")
        ),
        at,
      ));
      return;
    }
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      format!(
        "expected {}, found {}{}",
        expected.print_abbreviated(),
        found.print_abbreviated(),
        self.global_variant_hint(at)
      ),
      at,
    ));
  }

  /// For a mismatch at a call whose bare callee resolved to a
  /// JavaScript global while a variant of that name is in scope
  /// (`Number(…)` with an `E::Number` variant): name the qualified
  /// form the variant is written with. Empty when the callee was a
  /// constructor, or no variant candidates were recorded for it.
  fn global_variant_hint(&self, at: IssueAt) -> String {
    let IssueAt::Expr(id) = at else {
      return String::new();
    };
    let callee = match self.body.exprs.get(id.index()) {
      Some(Expr::Call { callee, .. }) => *callee,
      _ => id,
    };
    if matches!(
      self.resolved_exprs.get(&callee),
      Some(ResolvedExpr::Constructor(_))
    ) {
      return String::new();
    }
    let Some(candidates) = self.expr_candidates.get(&callee) else {
      return String::new();
    };
    let Some(first) = candidates.first() else {
      return String::new();
    };
    let qualified = candidates
      .iter()
      .map(|target| format!("`{}(…)`", qualified_variant_name(target)))
      .collect::<Vec<_>>()
      .join(" or ");
    format!(
      "; `{}(…)` resolved to the JavaScript global, not the variant — write {qualified} for the variant",
      first.name
    )
  }

  /// Appends the discard hint to a `-> ()` block-tail mismatch issued
  /// since `since` at `tail`: togi has no statement-terminating `;`
  /// (it is a `togi/habit-semicolon` error), so `let _ = ...` is how
  /// a value is explicitly dropped instead of becoming the tail.
  pub(super) fn annotate_unit_tail_hint(
    &mut self,
    since: usize,
    tail: super::ExprId,
    expected: &Type,
    result: &Type,
  ) {
    if !matches!(self.resolve(expected).data(), TypeData::Unit)
      || matches!(self.resolve(result).data(), TypeData::Unit)
    {
      return;
    }
    for issue in &mut self.issues[since ..] {
      if issue.code == TYPE_MISMATCH_CODE
        && issue.at == IssueAt::Expr(tail)
        && !issue.message.contains("let _ =")
      {
        issue.message.push_str(
          "; if this value is meant to be discarded, write `let _ = ...` instead of \
           leaving it as the block's tail expression (togi has no statement-terminating `;`)",
        );
      }
    }
  }

  /// Collects the result-producing tail expression IDs of `expr`
  /// (walking through blocks, `if` branches, and `match` arms, plus
  /// `expr` itself) so `ctl`-clause mismatch hints attach only to
  /// clause-result mismatches and never to unrelated inner statements.
  fn collect_tail_exprs(&self, expr: super::ExprId, out: &mut Vec<super::ExprId>) {
    out.push(expr);
    match self.body.exprs.get(expr.index()) {
      Some(togi_hir::Expr::Block { tail: Some(t), .. }) => self.collect_tail_exprs(*t, out),
      Some(togi_hir::Expr::If {
        then_branch,
        else_branch,
        ..
      }) => {
        self.collect_tail_exprs(*then_branch, out);
        if let Some(el) = else_branch {
          self.collect_tail_exprs(*el, out);
        }
      },
      Some(togi_hir::Expr::Match { arms, .. }) =>
        for arm in arms {
          self.collect_tail_exprs(arm.body, out);
        },
      _ => {},
    }
  }

  /// Appends the `resume(...)` hint to a `ctl` clause body's
  /// result-type mismatch issued since `since`: returning without
  /// `resume(...)` aborts the whole `handle` with the clause value,
  /// unlike an `fn` clause which returns to the operation caller.
  pub(super) fn annotate_ctl_clause_hint(&mut self, since: usize, clause_body: super::ExprId) {
    let mut tails = Vec::new();
    self.collect_tail_exprs(clause_body, &mut tails);
    let hint = "; hint: returning from a `ctl` clause without `resume(...)` aborts \
      the whole `handle` with this value; call `resume(...)` to pass a value \
      back to the operation";
    for issue in &mut self.issues[since ..] {
      if issue.code == TYPE_MISMATCH_CODE
        && matches!(issue.at, IssueAt::Expr(expr) if tails.contains(&expr))
        && !issue.message.contains("resume(...)")
      {
        issue.message.push_str(hint);
      }
    }
  }

  /// The declaration a constructor candidate belongs to: the core
  /// `Option`/`Result` for the built-ins, else the enum (or struct)
  /// its local name resolves to in this module.
  pub(super) fn candidate_decl(&self, target: &ConstructorTarget) -> Option<crate::ty::DeclKey> {
    match target.kind {
      ConstructorKind::Some | ConstructorKind::None => Some(crate::ty::DeclKey::core("Option")),
      ConstructorKind::Ok | ConstructorKind::Err => Some(crate::ty::DeclKey::core("Result")),
      ConstructorKind::Variant => {
        if target.enum_name.is_empty() {
          return None;
        }
        resolve_decl_for_path(
          self.db,
          self.package,
          self.file,
          std::slice::from_ref(&target.enum_name),
        )
        .map(|origin| decl_key_of(self.db, origin))
        .or_else(|| self.bare_pkg_pattern_decl(&target.enum_name))
      },
      ConstructorKind::Struct => resolve_decl_for_path(
        self.db,
        self.package,
        self.file,
        std::slice::from_ref(&target.name),
      )
      .map(|origin| decl_key_of(self.db, origin))
      .or_else(|| self.bare_pkg_pattern_decl(&target.name)),
    }
  }

  /// The nominal key of a constructor whose declaration is a bare
  /// package's `@togi` struct/enum tag (no source origin): the
  /// import binding introducing `local` names the package module
  /// key and the exported declaration. Pattern constructor ids
  /// must match the domain's, which uses this same key.
  fn bare_pkg_pattern_decl(&self, local: &str) -> Option<crate::ty::DeclKey> {
    for item in &self.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      if let Some(binding) = import
        .bindings
        .iter()
        .find(|binding| binding.local == local)
        && let Some(source) = import.source.as_deref()
        && let Some(module) = crate::pkg_interface::bare_pkg_module_key(source)
      {
        return Some(crate::ty::DeclKey::new(module, binding.imported.clone()));
      }
    }
    None
  }

  /// The nominal declaration an expected type names: the type itself,
  /// or — for a constructor used as a function value — its return
  /// type (`xs.map(Circle)` expects `fn(Number) -> Shape`).
  pub(super) fn expected_nominal_decl(&self, expected: &Type) -> Option<crate::ty::DeclKey> {
    let resolved = self.resolve(expected);
    match resolved.data() {
      TypeData::Nominal { decl, .. } => Some(decl.clone()),
      TypeData::Function { ret, .. } => match self.resolve(ret).data() {
        TypeData::Nominal { decl, .. } => Some(decl.clone()),
        _ => None,
      },
      _ => None,
    }
  }

  /// Chooses the candidate `candidates` an expected type denotes
  /// (ADR-0023): the one whose declaration the expected type names.
  /// With no expected type that disambiguates (none written, or an
  /// unbound variable / `Unknown` / `Extern` hole), the name is
  /// `togi/ambiguous-variant` and the first candidate is the fallback
  /// the choice records (emission is blocked by the diagnostic). A
  /// concrete expected type no candidate matches falls back to the
  /// first candidate too, leaving the ordinary type-mismatch
  /// diagnostic to name the expected and found types.
  pub(super) fn choose_variant(
    &mut self,
    candidates: &[ConstructorTarget],
    expected: Option<&Type>,
    at: IssueAt,
    name: &str,
  ) -> ConstructorTarget {
    let first = candidates
      .first()
      .expect("a candidate set is never empty")
      .clone();
    if candidates.len() == 1 {
      return first;
    }
    if let Some(expected_ty) = expected {
      if let Some(decl) = self.expected_nominal_decl(expected_ty) {
        if let Some(found) = candidates
          .iter()
          .find(|candidate| self.candidate_decl(candidate).as_ref() == Some(&decl))
        {
          return found.clone();
        }
        return first;
      }
      let resolved = self.resolve(expected_ty);
      // A function expected type disambiguates only through a
      // concrete nominal return (`xs.map(Circle)` with the element
      // function still a fresh variable does not).
      let ret_is_open = match resolved.data() {
        TypeData::Function { ret, .. } => matches!(
          self.resolve(ret).data(),
          TypeData::Var(_) | TypeData::Extern | TypeData::Unknown | TypeData::Never
        ),
        _ => false,
      };
      let concretely_wrong = !ret_is_open
        && !matches!(
          resolved.data(),
          TypeData::Var(_) | TypeData::Extern | TypeData::Unknown | TypeData::Never
        );
      if concretely_wrong {
        return first;
      }
    }
    let listing = candidates
      .iter()
      .map(qualified_variant_name)
      .collect::<Vec<_>>()
      .join(", ");
    self.issues.push(TypeIssue::new(
      AMBIGUOUS_VARIANT_CODE,
      format!(
        "ambiguous variant `{name}`: it belongs to several enums in scope ({listing}); qualify it"
      ),
      at,
    ));
    first
  }
}
