use super::{
  ArrayPatternElement,
  BTreeMap,
  BTreeSet,
  BindingKind,
  Body,
  ConstructorTarget,
  DUPLICATE_ITEM_CODE,
  Diagnostic,
  ExprId,
  Item,
  MAX_DEPTH,
  ModuleItemTree,
  NeverKind,
  Pattern,
  PatternId,
  ResolvedExpr,
  ResolvedPattern,
  Resolver,
  SourceFile,
  SuggestionIndex,
  TextRange,
  TextSize,
  UNRESOLVED_NAME_CODE,
  WriteRootKind,
  is_pascal_case,
  module_value_candidates,
  suggestion_threshold,
  unknown_message,
};

/// The generic parameter names of the local `struct`/`enum` named
/// `base` in `tree` (empty when there is none): a method on that type
/// sees them in scope.
pub(super) fn local_type_generic_params(tree: &ModuleItemTree, base: &str) -> Vec<String> {
  for item in &tree.items {
    match item {
      Item::Struct(item) if item.name == base => return item.generic_params.clone(),
      Item::Enum(item) if item.name == base => return item.generic_params.clone(),
      _ => {},
    }
  }
  Vec::new()
}

/// The type names a module declares itself: `struct`/`enum`/alias names
/// and import locals (imports bind both namespaces, ADR-0023).
pub(super) fn declared_type_names(tree: &ModuleItemTree) -> BTreeSet<String> {
  let mut names = BTreeSet::new();
  for item in &tree.items {
    match item {
      Item::Struct(item) => {
        names.insert(item.name.clone());
      },
      Item::Enum(item) => {
        names.insert(item.name.clone());
      },
      Item::TypeAlias(item) => {
        names.insert(item.name.clone());
      },
      Item::Effect(item) => {
        names.insert(item.name.clone());
      },
      Item::EffectAlias(item) => {
        names.insert(item.name.clone());
      },
      Item::Import(item) =>
        for binding in &item.bindings {
          names.insert(binding.local.clone());
        },
      Item::Function(_)
      | Item::TopLevel(_)
      | Item::ExportNamed(_)
      | Item::ExportAll(_)
      | Item::ExportDefault(_)
      | Item::Unsupported(_) => {},
    }
  }
  names
}

/// One visible binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Binding {
  pub(super) mutable: bool,
  pub(super) kind: BindingKind,
  /// How the name is bound, for the write rule (ADR-0006).
  pub(super) root: WriteRootKind,
  /// Whether this is a top-level `let`, which a `fn` body may read but
  /// not write through.
  pub(super) top_level: bool,
  /// How many closures enclose the binding's declaration (ADR-0006):
  /// `0` at module and function level, incremented per nested closure.
  /// An assignment from a greater depth captures the binding mutably.
  pub(super) closure_depth: usize,
  /// Where the binding is declared, when this body knows it: the
  /// related location of a `togi/mutable-capture` diagnostic.
  pub(super) range: Option<TextRange>,
}

impl Resolver<'_> {
  pub(super) fn push_scope(&mut self) {
    self.scopes.push(BTreeMap::new());
  }

  pub(super) fn pop_scope(&mut self) {
    if let Some(scope) = self.scopes.pop() {
      for name in scope.into_keys() {
        match self.lexical_counts.get(&name).copied() {
          Some(1) => {
            self.lexical_counts.remove(&name);
            self.lexical_index = None;
          },
          Some(count) =>
            if let Some(current) = self.lexical_counts.get_mut(&name) {
              *current = count - 1;
            },
          None => {},
        }
      }
    }
  }

  pub(super) fn bind_leaf(&mut self, pattern: PatternId, name: &str, mutable: bool) {
    let range = self.pattern_range(pattern);
    // Within one pattern a name may bind only once (or-pattern
    // alternatives each start from the names bound outside them, so
    // `a | a` stays legal). Later sequential `let`s shadow legally and
    // never pass through here twice for one pattern.
    if !name.is_empty()
      && name != "_"
      && let Some(bound) = &mut self.pattern_binds
    {
      match bound.get(name) {
        Some(first) => {
          let first = *first;
          self.diagnostics.push(
            Diagnostic::new(
              DUPLICATE_ITEM_CODE,
              format!("duplicate item name `{name}`"),
              range,
            )
            .with_related("first defined here", first),
          );
        },
        None => {
          bound.insert(name.to_owned(), range);
        },
      }
    }
    self.bind_with_range(name, mutable, Some(range), self.pattern_root);
  }

  pub(super) fn bind_with_range(
    &mut self,
    name: &str,
    mutable: bool,
    range: Option<TextRange>,
    root: WriteRootKind,
  ) {
    if name.is_empty() || name == "_" {
      return;
    }
    let newly_bound = self.scopes.last_mut().is_some_and(|scope| {
      let newly_bound = !scope.contains_key(name);
      scope.insert(name.to_owned(), Binding {
        mutable,
        kind: BindingKind::Value,
        root,
        top_level: false,
        closure_depth: self.closure_depth,
        range,
      });
      newly_bound
    });
    if newly_bound {
      let was_visible = self.lexical_counts.contains_key(name);
      *self.lexical_counts.entry(name.to_owned()).or_insert(0) += 1;
      if !was_visible {
        self.lexical_index = None;
      }
    }
  }

  /// The module-level binding of `name`, with a visible top-level `let`
  /// shadowing a module function or import.
  pub(super) fn module_binding(&self, name: &str) -> Option<Binding> {
    self
      .module_lets
      .get(name)
      .or_else(|| self.module_scope.get(name))
      .copied()
  }

  /// Whether a lexical (non-module) binding shadows `name`.
  pub(super) fn lookup_lexical(&self, name: &str) -> Option<Binding> {
    self
      .scopes
      .iter()
      .rev()
      .find_map(|scope| scope.get(name).copied())
  }

  /// Whether a plain value binding (lexical, top-level `let`, `fn`, or
  /// an ordinary import) shadows `name` as a constructor or namespace.
  pub(super) fn value_shadowed(&self, name: &str) -> bool {
    if self.lookup_lexical(name).is_some() {
      return true;
    }
    matches!(
      self.module_binding(name),
      Some(Binding {
        kind: BindingKind::Value,
        ..
      })
    )
  }

  /// The module namespace import `name` stands for, unless shadowed.
  pub(super) fn namespace_target(&self, name: &str) -> Option<SourceFile> {
    if self.value_shadowed(name) {
      return None;
    }
    self.env.namespaces.get(name).copied()
  }

  pub(super) fn record_expr(&mut self, id: ExprId, resolved: ResolvedExpr) {
    if let ResolvedExpr::Constructor(_) = resolved {
      self.ctor_exprs.insert(id);
    }
    self.exprs.push((id, resolved));
  }

  pub(super) fn record_pattern(&mut self, id: PatternId, resolved: ResolvedPattern) {
    self.patterns.push((id, resolved));
  }

  /// Records a bare variant's full candidate set when several enums
  /// provide the name (ADR-0023): the classification recorded beside
  /// it is the first candidate, and type inference makes the final
  /// choice from the expected type (reporting `togi/ambiguous-variant`
  /// only when no expected type disambiguates).
  pub(super) fn record_expr_candidates(&mut self, id: ExprId, candidates: &[ConstructorTarget]) {
    if candidates.len() > 1 {
      self.expr_candidates.push((id, candidates.to_vec()));
    }
  }

  pub(super) fn record_pattern_candidates(
    &mut self,
    id: PatternId,
    candidates: &[ConstructorTarget],
  ) {
    if candidates.len() > 1 {
      self.pattern_candidates.push((id, candidates.to_vec()));
    }
  }

  /// Whether expression `id` is a bare variant with several candidates.
  pub(super) fn expr_is_ambiguous(&self, id: ExprId) -> bool {
    // A single stored candidate is a global-named variant a
    // parenthesized call resolved past (for the type-error hint);
    // ambiguity is several candidates (ADR-0023).
    self
      .expr_candidates
      .iter()
      .any(|(expr, candidates)| *expr == id && candidates.len() > 1)
  }

  /// The constructor `id` was classified as, if any.
  pub(super) fn ctor_target_of(&self, id: ExprId) -> Option<ConstructorTarget> {
    self
      .exprs
      .iter()
      .rev()
      .find_map(|(expr, resolved)| match resolved {
        ResolvedExpr::Constructor(target) if *expr == id => Some(target.clone()),
        _ => None,
      })
  }

  /// The `Never` built-in `id` was classified as, if any.
  pub(super) fn never_kind_of(&self, id: ExprId) -> Option<NeverKind> {
    self
      .exprs
      .iter()
      .rev()
      .find_map(|(expr, resolved)| match resolved {
        ResolvedExpr::Never(kind) if *expr == id => Some(*kind),
        _ => None,
      })
  }
}

/// Keep the closer of two indexed suggestions, breaking an equal
/// distance towards the lexicographically smallest candidate.
fn merge_best(best: &mut Option<(usize, String)>, candidate: Option<(usize, String)>) {
  let Some(candidate) = candidate else {
    return;
  };
  let replace = match best {
    None => true,
    Some((best_distance, best_candidate)) =>
      candidate.0 < *best_distance
        || (candidate.0 == *best_distance && candidate.1 < *best_candidate),
  };
  if replace {
    *best = Some(candidate);
  }
}

impl Resolver<'_> {
  pub(super) fn lookup(&self, name: &str) -> Option<Binding> {
    self
      .lookup_lexical(name)
      .or_else(|| self.module_binding(name))
  }

  pub(super) fn did_you_mean_value(&mut self, name: &str) -> Option<String> {
    let name = name.trim();
    let threshold = suggestion_threshold(name)?;
    let index = module_value_candidates(self.db, self.package, self.file);
    let mut best = index.best_trimmed(name, threshold);
    merge_best(
      &mut best,
      self.module_let_index.best_trimmed(name, threshold),
    );
    if self.lexical_index.is_none() {
      self.lexical_index = Some(SuggestionIndex::new(
        self.lexical_counts.keys().map(String::as_str),
      ));
    }
    merge_best(
      &mut best,
      self
        .lexical_index
        .as_ref()
        .and_then(|index| index.best_trimmed(name, threshold)),
    );
    best.map(|(_, candidate)| candidate)
  }

  pub(super) fn expr_range(&self, id: ExprId) -> TextRange {
    let index = usize::try_from(id.0).unwrap_or(usize::MAX);
    self
      .map
      .expr_ranges
      .get(index)
      .copied()
      .unwrap_or_else(|| TextRange::empty(TextSize::from(0)))
  }

  pub(super) fn pattern_range(&self, id: PatternId) -> TextRange {
    let index = usize::try_from(id.0).unwrap_or(usize::MAX);
    self
      .map
      .pattern_ranges
      .get(index)
      .copied()
      .unwrap_or_else(|| TextRange::empty(TextSize::from(0)))
  }
}

impl Resolver<'_> {
  pub(super) fn unresolved_name(&mut self, name: &str, range: TextRange) {
    if name.is_empty() {
      return;
    }
    // A `PascalCase` name with a failed import in the module may be a
    // variant of the enum that import failed to bring in: the link
    // diagnostic already stands (ADR-0031 cascade suppression).
    if !self.env.failed_import_locals.is_empty() && is_pascal_case(name) {
      return;
    }
    let suggestion = self.did_you_mean_value(name);
    self.diagnostics.push(Diagnostic::new(
      UNRESOLVED_NAME_CODE,
      unknown_message("name", name, suggestion),
      range,
    ));
  }
}

/// Every binding a pattern introduces, in source order (later bindings
/// shadow earlier ones), given the classifications resolution recorded
/// for this body: a classified bare variant binds nothing, a type-test
/// pattern binds through its first field only. Literals, wildcards and
/// rests bind nothing.
pub(super) fn pattern_binds(
  body: &Body,
  pattern: PatternId,
  classified: &BTreeMap<PatternId, ResolvedPattern>,
  ranges: &[TextRange],
) -> Vec<(String, bool, Option<TextRange>)> {
  pub(super) fn go(
    body: &Body,
    pattern: PatternId,
    classified: &BTreeMap<PatternId, ResolvedPattern>,
    ranges: &[TextRange],
    out: &mut Vec<(String, bool, Option<TextRange>)>,
    depth: usize,
  ) {
    if depth > MAX_DEPTH {
      return;
    }
    match body.patterns.get(index_of_pattern(pattern)) {
      Some(Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable })
        if name != "_" && !name.is_empty() && !classified.contains_key(&pattern) =>
      {
        let range = ranges.get(index_of_pattern(pattern)).copied();
        out.push((name.clone(), *mutable, range));
      },
      Some(Pattern::Tuple(elements)) => {
        let elements = elements.clone();
        for element in elements {
          go(body, element, classified, ranges, out, depth + 1);
        }
      },
      Some(Pattern::Array(elements)) => {
        let elements = elements.clone();
        for element in elements {
          match element {
            ArrayPatternElement::Pattern(pattern) | ArrayPatternElement::Rest(Some(pattern)) =>
              go(body, pattern, classified, ranges, out, depth + 1),
            ArrayPatternElement::Rest(None) => {},
          }
        }
      },
      // Every alternative binds the same names (checked in `bind_pattern`),
      // so the first alternative's bindings are the pattern's bindings.
      Some(Pattern::Or(alternatives)) =>
        if let Some(first) = alternatives.first().copied() {
          go(body, first, classified, ranges, out, depth + 1);
        },
      Some(Pattern::Range { start, end, .. }) => {
        let (start, end) = (*start, *end);
        go(body, start, classified, ranges, out, depth + 1);
        go(body, end, classified, ranges, out, depth + 1);
      },
      Some(Pattern::Record { fields, .. }) => {
        let fields = fields.clone();
        for field in fields {
          go(body, field.pattern, classified, ranges, out, depth + 1);
        }
      },
      Some(Pattern::PathVariant { fields, .. }) => {
        let fields = fields.clone();
        match classified.get(&pattern) {
          Some(ResolvedPattern::TypeTest) =>
            if let Some(first) = fields.first() {
              go(body, first.pattern, classified, ranges, out, depth + 1);
            },
          Some(ResolvedPattern::NumberConstant(_)) => {},
          _ =>
            for field in fields {
              go(body, field.pattern, classified, ranges, out, depth + 1);
            },
        }
      },
      _ => {},
    }
  }
  let mut out = Vec::new();
  go(body, pattern, classified, ranges, &mut out, 0);
  out
}

pub(super) fn index_of_expr(id: ExprId) -> usize {
  usize::try_from(id.0).unwrap_or(usize::MAX)
}

pub(super) fn index_of_pattern(id: crate::PatternId) -> usize {
  usize::try_from(id.0).unwrap_or(usize::MAX)
}
