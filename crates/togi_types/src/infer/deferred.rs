use togi_hir::BuiltinBound;

use super::{
  Checker,
  Expr,
  ExprId,
  FxHashSet,
  IssueAt,
  Item,
  ItemId,
  NEEDS_TYPE_ANNOTATION_CODE,
  PatternId,
  Statement,
  Type,
  TypeData,
  TypeIssue,
  pattern_names,
  spread::{FieldSource, SpreadCheck, SpreadShape},
};

/// A check whose answer depends on types that inference may not have
/// solved yet. [`Checker::check_solved`] runs it at once when they are
/// known and keeps it for the end of the body otherwise, so a variable
/// never causes an error by being unsolved.
pub(super) enum DeferredCheck {
  /// `...xs` in an array literal: `spread` must be iterable, with
  /// elements that fit `elem` when the literal's element type is known.
  ArraySpread {
    at: ExprId,
    spread: Type,
    elem: Option<Type>,
  },
  /// The fields a record literal or a struct update takes from spreads.
  Spread(SpreadCheck),
  /// `...value` in a record literal or struct update: `spread` must
  /// have fields to copy, checked again once its type solves.
  InvalidSpread { at: ExprId, spread: Type },
  /// A pattern against the type of the value it takes apart.
  Pattern {
    at: PatternId,
    subject: Type,
    nested: bool,
  },
  /// `<`, `<=`, `>` or `>=` between `left` and `right`.
  Ordering { at: ExprId, left: Type, right: Type },
  /// `==` or `!=` between two values of the same type.
  Equality { at: ExprId, left: Type, right: Type },
  /// A type against the built-in bounds it must satisfy (a call's
  /// instantiated generic, a `sort` element, a `Set` element), each
  /// with the requirement that names it in the diagnostic.
  Bounds {
    /// Where the requirement was written.
    at: ExprId,
    /// `(type, bound, requirement)` triples.
    checks: Vec<(Type, BuiltinBound, String)>,
  },
  /// `object.name`, with what a guard established about a `Result`
  /// object (see [`Checker::known_result`]).
  Member {
    at: ExprId,
    object: Type,
    name: String,
    known: Option<bool>,
  },
}

impl Checker<'_> {
  /// Runs `check` when its types are solved, else at the body's end.
  pub(super) fn check_solved(&mut self, mut check: DeferredCheck) {
    if !self.run_check(&mut check) {
      self.deferred.push(check);
    }
  }

  /// Runs the checks that waited for inference to finish. A check
  /// still waiting on an unsolved variable is reported as
  /// `togi/needs-type-annotation` at the parameter whose type never
  /// solved (or at the operation's expression): the operation was
  /// never checked at all, which is not the same as unconstrained.
  pub(super) fn run_deferred_checks(&mut self) {
    let mut waiting = Vec::new();
    for mut check in std::mem::take(&mut self.deferred) {
      if !self.run_check(&mut check) {
        waiting.push(check);
      }
    }
    let mut reported: FxHashSet<(IssueAt, Option<u32>)> = FxHashSet::default();
    for check in &waiting {
      self.report_unsolved_check(check, &mut reported);
    }
  }

  /// Reports a check whose types never solved, once per parameter
  /// (or, without one, once per unsolved variable), naming the
  /// operation that was left unchecked.
  fn report_unsolved_check(
    &mut self,
    check: &DeferredCheck,
    reported: &mut FxHashSet<(IssueAt, Option<u32>)>,
  ) {
    let (types, operation): (Vec<Type>, String) = match check {
      DeferredCheck::ArraySpread {
        at: _,
        spread,
        elem,
      } => (
        [Some(spread.clone()), elem.clone()]
          .into_iter()
          .flatten()
          .collect(),
        "spread into an array".to_owned(),
      ),
      DeferredCheck::Spread(spread_check) => {
        let types: Vec<Type> = spread_check
          .sources
          .iter()
          .filter_map(|source| match source {
            FieldSource::Spread(_, ty) => Some(ty.clone()),
            FieldSource::Field(_) => None,
          })
          .collect();
        (types, "spread".to_owned())
      },
      DeferredCheck::InvalidSpread { at: _, spread } => (vec![spread.clone()], "spread".to_owned()),
      DeferredCheck::Pattern { at: _, subject, .. } =>
        (vec![subject.clone()], "destructuring pattern".to_owned()),
      DeferredCheck::Ordering { at: _, left, right } => (
        vec![left.clone(), right.clone()],
        "ordering comparison".to_owned(),
      ),
      DeferredCheck::Equality { at: _, left, right } => (
        vec![left.clone(), right.clone()],
        "equality comparison `==`".to_owned(),
      ),
      DeferredCheck::Member {
        at: _,
        object,
        name,
        ..
      } => (vec![object.clone()], format!("field access `.{name}`")),
      DeferredCheck::Bounds { checks, .. } => (
        checks.iter().map(|(ty, _, _)| ty.clone()).collect(),
        "bound check".to_owned(),
      ),
    };
    // The variables this check is still waiting on. Only a variable
    // that is (or solved into) an unannotated parameter's type is
    // reported: other inference variables (a `None` payload, an
    // empty literal's element) are internal and settle or stay
    // harmless without an annotation site. Parameters whose
    // variables were unified with each other (`x == y` binds one to
    // the other) each report once.
    let mut unresolved: Vec<u32> = Vec::new();
    for ty in &types {
      let resolved = self.resolve(ty);
      collect_vars(&resolved, &mut unresolved);
    }
    let params: Vec<(u32, IssueAt, String)> = self
      .param_var_locations
      .iter()
      .map(|(var, (at, name))| (*var, *at, name.clone()))
      .collect();
    for (var, at, name) in params {
      let resolved = self.resolve(&Type::var(var));
      // Only a parameter whose type is still a bare variable is
      // reported: a parameter a pattern or member access already
      // gave a shape (a record opened for its fields) is solved
      // enough for the operation to have been checked.
      let TypeData::Var(root) = resolved.data() else {
        continue;
      };
      if !unresolved.contains(root) {
        continue;
      }
      let mut depends = Vec::new();
      collect_vars(&resolved, &mut depends);
      if !depends.iter().any(|dep| unresolved.contains(dep)) {
        continue;
      }
      // Checked against `Extern` at some use: the value really is
      // `Extern` there, which every operation allows.
      if depends.iter().any(|dep| self.extern_vars.contains(dep)) {
        continue;
      }
      // A closure only escapes its defining body when its binding
      // is used from another item or exported (uses in the same body
      // bind the parameter variable itself, so the operation is
      // checked against those calls): only then is the unchecked
      // operation reachable with a wrongly-typed value. A later
      // top-level statement counts only for ordering, whose
      // operands' types never reach this check from there; the
      // other operations keep their existing top-level-sequence
      // treatment, which valid programs there rely on.
      let ordering = matches!(check, DeferredCheck::Ordering { .. });
      if !self.param_escapes(at, ordering) {
        continue;
      }
      if !reported.insert((at, None)) {
        continue;
      }
      let message = format!(
        "parameter `{name}` needs a type annotation: its type is still unknown where this {operation} uses it, so the operation was never checked; annotate the parameter (or annotate it `Unknown`/`Extern` for a deliberately dynamic value)"
      );
      self
        .issues
        .push(TypeIssue::new(NEEDS_TYPE_ANNOTATION_CODE, message, at));
    }
  }

  /// Whether the parameter at `at` can be reached from another
  /// item than the defining body: a closure parameter whose binding
  /// no other item references and which is not exported (or a
  /// private function's parameter when nothing references the
  /// function) is only ever used where it is written, with types
  /// its call sites there supply.
  fn param_escapes(&self, at: IssueAt, ordering: bool) -> bool {
    match at {
      // Not the direct value of a `let` (returned, stored or
      // passed on) counts as escaping. An exported `let` escapes
      // whether or not this file uses it: importers instantiate
      // the stored type's holes per use, never binding the
      // parameter here, so the operation stays unchecked there.
      IssueAt::ClosureParam { expr, .. } => self.closure_binding_names(expr).is_none_or(|names| {
        names.iter().any(|name| {
          self.binding_is_exported(name) || self.referenced_in_other_item(name, ordering)
        })
      }),
      IssueAt::Param(_) =>
        self.signature.exported || self.referenced_in_other_item(&self.signature.name, true),
      _ => true,
    }
  }

  /// Whether the top-level item being checked exports `name` from
  /// this module (`export { name }`, under any alias): the binding
  /// then reaches importers in other files, whose uses never bind
  /// the closure's parameter variables here.
  fn binding_is_exported(&self, name: &str) -> bool {
    if !matches!(
      self.tree.items.get(self.item_id.index()),
      Some(Item::TopLevel(_))
    ) {
      return false;
    }
    self.tree.items.iter().any(|item| {
      matches!(item, Item::ExportNamed(item)
        if item.source.is_none()
          && item.specifiers.iter().any(|specifier| specifier.name == name))
    })
  }

  /// The names a `let` pattern binds the closure expression `closure`
  /// to, when it is a `let`'s direct initializer in this body.
  fn closure_binding_names(&self, closure: ExprId) -> Option<Vec<String>> {
    let in_statements = |statements: &[Statement]| {
      statements.iter().find_map(|statement| {
        if let Statement::Let { pattern, init, .. } = statement
          && *init == closure
        {
          Some(pattern_names(&self.body, *pattern))
        } else {
          None
        }
      })
    };
    if let Some(names) = in_statements(&self.body.statements) {
      return Some(names);
    }
    for expr in &self.body.exprs {
      if let Expr::Block { statements, .. } = expr
        && let Some(names) = in_statements(statements)
      {
        return Some(names);
      }
    }
    None
  }

  /// Whether `name` is referenced by any item other than this
  /// checker's own, in this file. References from `fn` items (and
  /// `export default`) always count. References from other items
  /// count only when `include_non_function` holds (an ordering
  /// check, or a function's own name, whose earlier behavior this
  /// preserves): a top-level `let`'s type is resolved once at its
  /// declaration and its holes instantiate per use (see
  /// `lookup.rs`), so a call from a later top-level statement
  /// never binds the closure's parameters — but the module
  /// sequence's other operations keep their existing treatment
  /// there. An earlier top-level statement cannot see this item's
  /// `let` at all, so it does not count when this checker is
  /// itself top-level.
  fn referenced_in_other_item(&self, name: &str, include_non_function: bool) -> bool {
    let self_is_top_level = matches!(
      self.tree.items.get(self.item_id.index()),
      Some(Item::TopLevel(_))
    );
    for index in 0 .. self.tree.items.len() {
      let item_id = ItemId(u32::try_from(index).unwrap_or(u32::MAX));
      if item_id == self.item_id {
        continue;
      }
      let other = self.tree.items.get(index);
      if !include_non_function && !matches!(other, Some(Item::Function(_) | Item::ExportDefault(_)))
      {
        continue;
      }
      if self_is_top_level
        && index < self.item_id.index()
        && matches!(other, Some(Item::TopLevel(_)))
      {
        continue;
      }
      let body = togi_hir::function_body(self.db, self.file, item_id);
      for expr in &body.exprs {
        let hit = match expr {
          Expr::Name(found) => found == name,
          Expr::Path(segments) => segments.first().is_some_and(|first| first == name),
          _ => false,
        };
        if hit {
          return true;
        }
      }
    }
    false
  }

  /// Runs one check; `false` when a type it needs is not solved.
  /// A bound check drops its resolved entries as it runs them, so
  /// a partially resolved check never reports an entry twice.
  fn run_check(&mut self, check: &mut DeferredCheck) -> bool {
    match check {
      DeferredCheck::ArraySpread { at, spread, elem } =>
        self.check_array_spread(*at, spread, elem.as_ref()),
      DeferredCheck::Spread(check) => self.check_spread_fields(check),
      DeferredCheck::InvalidSpread { at, spread } => match self.spread_shape(spread) {
        SpreadShape::Unsolved => false,
        SpreadShape::Invalid => {
          self.report_invalid_spread(*at, spread);
          true
        },
        SpreadShape::Fields(_) | SpreadShape::Any => true,
      },
      DeferredCheck::Pattern {
        at,
        subject,
        nested,
      } => {
        let subject = self.resolve(subject);
        if matches!(subject.data(), TypeData::Var(_)) {
          return false;
        }
        self.pattern_fits(*at, &subject, *nested);
        true
      },
      DeferredCheck::Bounds { at, checks } => self.run_bounds_check(*at, checks),
      DeferredCheck::Ordering { at, left, right } => self.check_ordering(left, right, *at),
      DeferredCheck::Equality { at, left, right } => {
        let (left, right) = (self.resolve(left), self.resolve(right));
        if let Some(message) = self
          .equality_gap(&left, &mut FxHashSet::default())
          .or_else(|| self.equality_gap(&right, &mut FxHashSet::default()))
        {
          self.issues.push(TypeIssue::new(
            super::TYPE_MISMATCH_CODE,
            message,
            IssueAt::Expr(*at),
          ));
          return true;
        }
        !mentions_var(&left) && !mentions_var(&right)
      },
      DeferredCheck::Member {
        at,
        object,
        name,
        known,
      } => {
        let object = self.resolve(object);
        if matches!(object.data(), TypeData::Var(_)) {
          return false;
        }
        if let Some(message) = self.member_problem(&object, name, *known) {
          self.issues.push(TypeIssue::new(
            super::NO_FIELD_CODE,
            message,
            IssueAt::Expr(*at),
          ));
        }
        true
      },
    }
  }
}

/// The inference variables still present in the resolved type `ty`,
/// in writing order, each once.
fn collect_vars(ty: &Type, out: &mut Vec<u32>) {
  match ty.data() {
    TypeData::Var(id) =>
      if !out.contains(id) {
        out.push(*id);
      },
    TypeData::Array(inner) | TypeData::Set(inner) | TypeData::Promise(inner) =>
      collect_vars(inner, out),
    TypeData::Map(key, value) => {
      collect_vars(key, out);
      collect_vars(value, out);
    },
    TypeData::Tuple(types) | TypeData::Union(types) | TypeData::Nominal { args: types, .. } =>
      for ty in types {
        collect_vars(ty, out);
      },
    TypeData::Record { fields, .. } =>
      for (_, field) in fields {
        collect_vars(field, out);
      },
    TypeData::Function { params, ret, .. } => {
      for param in params {
        collect_vars(param, out);
      }
      collect_vars(ret, out);
    },
    _ => {},
  }
}

/// Whether the resolved type `ty` still contains an inference variable
/// outside a function type.
pub(super) fn mentions_var(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Var(_) => true,
    TypeData::Array(inner) | TypeData::Set(inner) | TypeData::Promise(inner) => mentions_var(inner),
    TypeData::Map(key, value) => mentions_var(key) || mentions_var(value),
    TypeData::Tuple(types) | TypeData::Union(types) | TypeData::Nominal { args: types, .. } =>
      types.iter().any(mentions_var),
    TypeData::Record { fields, .. } => fields.iter().any(|(_, field)| mentions_var(field)),
    _ => false,
  }
}
