use super::{
  AMBIGUOUS_OPERATION_CODE,
  BTreeSet,
  Binding,
  BindingKind,
  ConstructorTarget,
  Diagnostic,
  ExportedDecl,
  Expr,
  ExprId,
  Fix,
  FixSafety,
  ForIterable,
  IfCondition,
  MAX_DEPTH,
  ModuleItemTree,
  NeverKind,
  ResolvedExpr,
  Resolver,
  STD_EFFECTS,
  SourceFile,
  TextEdit,
  TextRange,
  UNKNOWN_VARIANT_CODE,
  UNRESOLVED_NAME_CODE,
  bare_derived_target,
  did_you_mean,
  effect_env,
  effect_origin_decl,
  effects::EffectEntry,
  export_origin,
  exported_decl,
  find_derived_target,
  find_method_target,
  import_binding,
  index_of_expr,
  is_js_global,
  is_pascal_case,
  module_item_tree,
  target_module,
  unknown_message,
};
use crate::{CallArg, EffectTermHir, HandlerClause, Item, JsxTag, Statement};

impl Resolver<'_> {
  /// Reports a `PascalCase` pattern name that is no variant or constant in
  /// scope (`togi/unknown-variant`, ADR-0008): such a name never becomes a
  /// binding, so a misspelled variant cannot silently catch every value.
  /// When a close variant or constant is in scope the diagnostic suggests
  /// it and the fix writes it in place.
  pub(super) fn unknown_variant(&mut self, name: &str, range: TextRange) {
    // A failed import's enum variants are unknowable here: the link
    // diagnostic already stands (ADR-0031 cascade suppression).
    if !self.env.failed_import_locals.is_empty() && is_pascal_case(name) {
      return;
    }
    let suggestion = did_you_mean(name, &self.env.variant_names());
    let mut diagnostic = Diagnostic::new(
      UNKNOWN_VARIANT_CODE,
      unknown_message("variant", name, suggestion.clone()),
      range,
    );
    if let Some(suggestion) = suggestion {
      diagnostic = diagnostic.with_fix(Fix {
        safety: FixSafety::Suggestion,
        message: format!("write `{suggestion}`"),
        edits: vec![TextEdit {
          range,
          replacement: suggestion,
        }],
      });
    }
    self.diagnostics.push(diagnostic);
  }
}

impl Resolver<'_> {
  /// Classifies a bare effect-operation name (see the call site in
  /// `classify_name`), returning whether it classified one.
  pub(super) fn classify_operation_name(&mut self, id: ExprId, name: &str) -> bool {
    let op_candidates = self.effects.candidates(name);
    if op_candidates.is_empty() {
      return false;
    }
    // A `std` prelude operation (say `Console::log`) never makes a
    // bare call ambiguous against an operation of a declared effect
    // (say a local `Log::log`): the declared effect wins unqualified,
    // and the prelude one stays reachable qualified (`Console::log`).
    let op_candidates: Vec<_> = if op_candidates.iter().any(|entry| !entry.prelude) {
      op_candidates
        .into_iter()
        .filter(|entry| !entry.prelude)
        .collect()
    } else {
      op_candidates
    };
    let entry = op_candidates[0].clone();
    if let Some((_, ctl)) = entry.operations.iter().find(|(op, _)| op == name) {
      let ctl = *ctl;
      self.record_expr(
        id,
        ResolvedExpr::Operation(entry.target(name, ctl, self.db)),
      );
    }
    if op_candidates.len() > 1 {
      let listing = op_candidates
        .iter()
        .map(|candidate| format!("{}::{name}", candidate.local_name))
        .collect::<Vec<_>>()
        .join(", ");
      let range = self.expr_range(id);
      let qualified = format!("{}::{name}", entry.local_name);
      self.diagnostics.push(
        Diagnostic::new(
          AMBIGUOUS_OPERATION_CODE,
          format!(
            "ambiguous operation `{name}`: it belongs to several effects in scope ({listing}); qualify it"
          ),
          range,
        )
        .with_fix(Fix {
          safety: FixSafety::Suggestion,
          message: format!("qualify the operation as `{qualified}`"),
          edits: vec![TextEdit {
            range,
            replacement: qualified,
          }],
        }),
      );
    }
    true
  }
}

impl Resolver<'_> {
  /// Classifies a bare name: a lexical or module value binding wins
  /// (shadowing), then an imported/local struct, then a unique bare
  /// variant, then a JavaScript global; anything else is unresolved.
  pub(super) fn classify_name(&mut self, id: ExprId, name: &str, brace_fields: bool) {
    if name.is_empty() {
      return;
    }
    if self.lookup_lexical(name).is_some() {
      return;
    }
    // An import naming an operation directly (`import { log } …`):
    // classified like a bare operation of a local effect.
    if let Some((_, entry, operation, ctl)) = self
      .effects
      .imported_operations
      .iter()
      .find(|(local, _, _, _)| local == name)
    {
      let (entry, operation, ctl) = (entry.clone(), operation.clone(), *ctl);
      self.record_expr(
        id,
        ResolvedExpr::Operation(entry.target(&operation, ctl, self.db)),
      );
      return;
    }
    match self.module_binding(name) {
      Some(Binding {
        kind: BindingKind::Value | BindingKind::ImportNamespace,
        ..
      }) => return,
      Some(Binding {
        kind: BindingKind::ImportStruct,
        ..
      }) => {
        if let Some(target) = self.env.imported_structs.get(name).cloned() {
          self.record_expr(id, ResolvedExpr::Constructor(target));
        }
        return;
      },
      Some(Binding {
        kind: BindingKind::ImportEnum,
        ..
      }) => {
        // An enum name alone is not a value (its variants are).
        if !is_js_global(name) {
          let range = self.expr_range(id);
          self.unresolved_name(name, range);
        }
        return;
      },
      None => {},
    }
    if let Some(target) = self.env.local_structs.get(name).cloned() {
      self.record_expr(id, ResolvedExpr::Constructor(target));
      return;
    }
    // A bare variant whose name is a JavaScript global resolves to the
    // global in value position (ADR-0023): `Error('x')` with an
    // `Event::Error` variant in scope is the global `Error`, and the
    // variant must be qualified (`Event::Error`). Braces are the
    // exception (handled below): `Error { … }` is always the variant.
    // Patterns are unaffected (they classify through
    // `bind_pattern`/`path_pattern` below).
    // `fetch` under a declared `Net` row is the `Net` operation
    // (ADR-0016), not the JavaScript global: handled network access
    // is refused by default in tests and bound by the entry in
    // programs, while `fetch` in any other row stays the global
    // (`Async + Js`) it has always been. The row is the resolved one
    // (effect aliases expanded, a user `Net` shadowing `std` whole)
    // of the innermost enclosing `fn`/closure that declares a row.
    // Directly inside a `handle` with a `fetch` clause, `fetch` is
    // the operation that clause handles, whatever the row says: the
    // expression would otherwise bypass its own handler.
    if name == "fetch"
      && ((self.fetch_handled && self.classify_operation_name(id, name)) || self.classify_fetch(id))
    {
      return;
    }
    if is_js_global(name) {
      let candidates = self.env.variant_candidates(name);
      if brace_fields {
        // Braces after a name never mean the JavaScript global: a
        // variant of that name in scope is the variant everywhere
        // (`Node { … }` with a `Tree::Node` variant), whatever the
        // DOM global of the same name. With no variant in scope the
        // name stays the global and the caller's brace check
        // reports it.
        if !candidates.is_empty() {
          self.record_expr_candidates(id, &candidates);
          let target = candidates.into_iter().next().expect("candidates exist");
          self.record_expr(id, ResolvedExpr::Constructor(target));
        }
        return;
      }
      if !candidates.is_empty() {
        // Parentheses keep resolving to the global, but record the
        // variant candidates so a resulting type error can name
        // the qualified form (`Event::Error(…)`).
        self.expr_candidates.push((id, candidates));
      }
      return;
    }
    // The built-ins `panic`/`unreachable` (ADR-0013), resolved like a
    // built-in variant unless a binding above shadowed them.
    let never = match name {
      "panic" => Some(NeverKind::Panic),
      "unreachable" => Some(NeverKind::Unreachable),
      _ => None,
    };
    if let Some(kind) = never {
      self.record_expr(id, ResolvedExpr::Never(kind));
      return;
    }
    // The built-in `inspect(value, expected)` assertion (ADR-0032),
    // resolved like `panic` unless a binding above shadowed it.
    if name == "inspect" {
      self.record_expr(id, ResolvedExpr::InspectBuiltin);
      return;
    }
    // An effect operation (ADR-0016): a bare name provided by effects
    // in scope. Two effects providing it make the bare call ambiguous
    // (qualify it as `Effect::op`); the first candidate is recorded
    // either way, and the diagnostic blocks emission.
    if self.classify_operation_name(id, name) {
      return;
    }
    let candidates = self.env.variant_candidates(name);
    if !candidates.is_empty() {
      self.record_expr_candidates(id, &candidates);
      let target = candidates.into_iter().next().expect("candidates exist");
      self.record_expr(id, ResolvedExpr::Constructor(target));
      return;
    }
    if !is_js_global(name) {
      let range = self.expr_range(id);
      self.unresolved_name(name, range);
    }
  }
}

impl Resolver<'_> {
  /// The constructor a `::` path denotes, if any: a namespace path
  /// (`ns::Struct`, `ns::Enum::Variant`) or a qualified variant.
  pub(super) fn path_ctor_target(&self, segments: &[String]) -> Option<ConstructorTarget> {
    if segments.len() >= 2
      && let Some(module) = self.namespace_target(&segments[0])
    {
      let by_namespace = match segments {
        [_, item] => match exported_decl(self.db, self.package, module, item, item) {
          Some(ExportedDecl::Struct(target)) => Some(target),
          _ => None,
        },
        [_, ty, variant] => match exported_decl(self.db, self.package, module, ty, ty) {
          Some(ExportedDecl::Enum(decl)) => decl.target(variant),
          _ => None,
        },
        _ => None,
      };
      if by_namespace.is_some() {
        return by_namespace;
      }
    }
    match segments {
      [ty, item] => self.env.qualified_variant(ty, item),
      _ => None,
    }
  }
}

impl Resolver<'_> {
  /// The method or associated function a `Type::name` (or
  /// `namespace::Type::name`) path denotes, traced to the module that
  /// declares `Type` (ADR-0005): resolution classifies the path
  /// here; visibility and typing are the type checker's.
  pub(super) fn method_target(&self, segments: &[String]) -> Option<crate::MethodTarget> {
    let (origin_file, declared) = self.path_type_origin(segments)?;
    let method = segments.last()?;
    find_method_target(self.db, origin_file, &declared, method)
  }
}

impl Resolver<'_> {
  /// The derived associated function a `Type::name` path denotes, when
  /// the type derives that function (ADR-0009).
  pub(super) fn derived_target(&self, segments: &[String]) -> Option<crate::DerivedTarget> {
    if let Some((origin_file, declared)) = self.path_type_origin(segments) {
      let method = segments.last()?;
      return find_derived_target(self.db, origin_file, &declared, method);
    }
    // A bare package's type has no source module to trace: its
    // `@togi` tag (through barrel re-exports) is the declaration.
    let [ty, method] = segments else {
      return None;
    };
    if self.lookup_lexical(ty).is_some() || self.value_shadowed(ty) {
      return None;
    }
    let (import_item, binding) = import_binding(self.tree, ty)?;
    if binding.kind != crate::ImportBindingKind::Named {
      return None;
    }
    let source = import_item.source.as_deref()?;
    bare_derived_target(self.db, self.package, source, &binding.imported, method)
  }
}

impl Resolver<'_> {
  /// The `(declaring module, declared name)` a two- or three-segment
  /// qualified path's type part denotes, for method and derived
  /// classification.
  pub(super) fn path_type_origin(&self, segments: &[String]) -> Option<(SourceFile, String)> {
    let first = segments.first()?;
    if self.lookup_lexical(first).is_some() {
      return None;
    }
    Some(match segments {
      [ty, _method] => {
        if self.value_shadowed(ty) {
          return None;
        }
        let local = self.env.local_structs.contains_key(ty)
          || self.env.local_enums.iter().any(|decl| decl.name == *ty);
        if local {
          (self.file, ty.clone())
        } else {
          let (import_item, binding) = import_binding(self.tree, ty)?;
          let source = import_item.source.as_deref()?;
          let target = target_module(self.db, self.package, self.file.path(self.db), source)?;
          export_origin(
            self.db,
            self.package,
            target,
            &binding.imported,
            &mut BTreeSet::new(),
          )?
        }
      },
      [namespace, ty, _method] => {
        let module = self.namespace_target(namespace)?;
        export_origin(self.db, self.package, module, ty, &mut BTreeSet::new())?
      },
      _ => return None,
    })
  }
}

impl Resolver<'_> {
  /// The effect operation a qualified path denotes (`Log::log`, or
  /// `namespace::Log::log` through a namespace import).
  pub(super) fn operation_target(&self, segments: &[String]) -> Option<crate::OperationTarget> {
    match segments {
      [effect, op] => {
        if self.lookup_lexical(effect).is_some() {
          return None;
        }
        let entry = self.effects.by_local_name(effect)?;
        let (_, ctl) = entry.operations.iter().find(|(name, _)| name == op)?;
        let ctl = *ctl;
        Some(entry.target(op, ctl, self.db))
      },
      [namespace, effect, op] => {
        let module = self.namespace_target(namespace)?;
        let entry = effect_origin_decl(self.db, self.package, module, effect)?;
        let (_, ctl) = entry.operations.iter().find(|(name, _)| name == op)?;
        let ctl = *ctl;
        Some(entry.target(op, ctl, self.db))
      },
      _ => None,
    }
  }
}

impl Resolver<'_> {
  pub(super) fn classify_path(&mut self, id: ExprId, segments: &[String]) {
    if segments.len() == 2
      && segments[0] == "Number"
      && (segments[1] == "NaN" || segments[1] == "Infinity")
    {
      self.record_expr(id, ResolvedExpr::Number(segments[1].clone()));
      return;
    }
    if let Some(target) = self.path_ctor_target(segments) {
      self.record_expr(id, ResolvedExpr::Constructor(target));
    } else if let Some(target) = self.operation_target(segments) {
      self.record_expr(id, ResolvedExpr::Operation(target));
    } else if let Some(target) = self.method_target(segments) {
      self.record_expr(id, ResolvedExpr::Method(target));
    } else if let Some(target) = self.derived_target(segments) {
      self.record_expr(id, ResolvedExpr::Derived(target));
    } else if segments.len() == 2
      && segments[1] == "new"
      && (segments[0] == "Map" || segments[0] == "Set")
    {
      // The built-in associated constructors `Map::new()` /
      // `Set::new()` (a user-defined `Map::new` method, found above,
      // still wins).
      self.record_expr(id, ResolvedExpr::BuiltinNew(segments[0].clone()));
    } else if segments.len() == 2 && segments[0] == "Ref" && segments[1] == "new" {
      // The built-in `Ref::new(value: T) -> Ref<T>`: pure, no `Js`
      // effect; type inference and codegen recognise the path
      // directly (a user-defined `Ref::new` method, found above,
      // still wins).
    } else if segments.len() == 2 && segments[0] == "Int" && segments[1] == "from" {
      // The built-in `Int::from(n: Number) -> Option<Int>` (ADR-0017):
      // type inference and codegen recognise the path directly, so
      // it records no classification (a user-defined `Int::from`
      // method, found above, still wins).
    } else if segments.len() == 2 && segments[0] == "Int" && segments[1] == "parse" {
      // The built-in `Int::parse(s: String) -> Option<Int>`: type
      // inference and codegen recognise the path directly, so it
      // records no classification (a user-defined `Int::parse`
      // method, found above, still wins).
    } else if segments.len() == 2
      && (segments[0] == "Array" || segments[0] == "Map")
      && (segments[1] == "from" || segments[1] == "fromJsUnchecked")
    {
      // The built-in collection conversions `Array::from` /
      // `Map::from` (a shallow copy) and `Array::fromJsUnchecked` /
      // `Map::fromJsUnchecked` (no copy, `unsafe` only; ADR-0024):
      // type inference and codegen recognise the path directly, so
      // they record no classification (a user-defined method found
      // above still wins).
    } else if !segments
      .first()
      .is_some_and(|first| self.env.failed_import_locals.contains(first))
    {
      // A qualified variant of an enum whose import failed is the link
      // diagnostic's cascade, not a second mistake.
      let range = self.expr_range(id);
      self.diagnostics.push(Diagnostic::unsupported(
        "not supported yet: paths with ::".to_owned(),
        range,
      ));
    }
  }
}

impl Resolver<'_> {
  /// A namespace member that is a struct (`shapes.Item` where
  /// `shapes` is a namespace import) is that struct's constructor.
  pub(super) fn classify_member(&mut self, id: ExprId, object: ExprId, name: &str) {
    if let Some(Expr::Name(ns)) = self.body.exprs.get(index_of_expr(object)).cloned()
      && let Some(module) = self.namespace_target(&ns)
      && let Some(ExportedDecl::Struct(target)) =
        exported_decl(self.db, self.package, module, name, name)
    {
      self.record_expr(id, ResolvedExpr::Constructor(target));
    }
  }
}

/// State of the containment search for a `fetch` name: still
/// searching, or found with the innermost declared row in force
/// there (`None` when no enclosing closure/local `fn` declares one).
enum RowSearch {
  Searching,
  Found(Option<Vec<EffectTermHir>>),
}

/// What a resolved effect row says about a bare `fetch`.
enum NetFetch {
  /// The row contains the `std` prelude `Net` (its `fetch` operation).
  Std,
  /// The row contains a user-declared `Net`, shadowing `std` whole.
  User(EffectEntry),
}

impl Resolver<'_> {
  /// Classifies a bare `fetch` against the resolved active row (see
  /// `classify_name`), returning whether it classified one. A user
  /// `Net` without a `fetch` operation is an error, never the
  /// JavaScript global and never a silent binding to a nonexistent
  /// operation.
  fn classify_fetch(&mut self, id: ExprId) -> bool {
    let Some(terms) = self.active_row_terms(id) else {
      return false;
    };
    let Some(net) = self.net_in_row(&terms, self.file, self.tree, &mut BTreeSet::new()) else {
      return false;
    };
    match net {
      NetFetch::Std => {
        let entry = EffectEntry {
          local_name: "Net".to_owned(),
          file: self.file,
          item: STD_EFFECTS
            .iter()
            .position(|(name, _)| *name == "Net")
            .map_or(u32::MAX, |index| u32::try_from(index).unwrap_or(u32::MAX)),
          effect: "Net".to_owned(),
          exported: true,
          operations: vec![("fetch".to_owned(), false)],
          prelude: true,
        };
        self.record_expr(
          id,
          ResolvedExpr::Operation(entry.target("fetch", false, self.db)),
        );
      },
      NetFetch::User(entry) => {
        if let Some((_, ctl)) = entry.operations.iter().find(|(op, _)| op == "fetch") {
          let ctl = *ctl;
          self.record_expr(
            id,
            ResolvedExpr::Operation(entry.target("fetch", ctl, self.db)),
          );
        } else {
          let range = self.expr_range(id);
          self.diagnostics.push(Diagnostic::new(
            UNRESOLVED_NAME_CODE,
            "effect `Net` has no operation `fetch`; `fetch` does not resolve to the \
             JavaScript global or a `std` operation here"
              .to_owned(),
            range,
          ));
        }
      },
    }
    true
  }

  /// The resolved `Net` a row `terms` (written in module `file` with
  /// item tree `tree`) contains, expanding effect aliases in their
  /// defining module's context: a user `Net` (effect or alias,
  /// declared or imported) shadows the `std` one whole, matching the
  /// type checker's row lowering. Each term is resolved through the
  /// module's effect environment, so a user `Net` imported under an
  /// alias (`import { Net as N } …`, row term `N`) is the user `Net`,
  /// and the raw term name alone never claims the `std` `Net`: `std`
  /// binds only when the resolved declaration is the prelude entry.
  fn net_in_row(
    &self,
    terms: &[EffectTermHir],
    file: SourceFile,
    tree: &ModuleItemTree,
    seen: &mut BTreeSet<(String, String)>,
  ) -> Option<NetFetch> {
    let env = effect_env(self.db, self.package, tree, file);
    for term in terms {
      if let Some((origin_file, origin_tree, alias_name, alias_terms)) =
        self.effect_alias(&term.name, file, tree)
      {
        let key = (origin_file.path(self.db).to_owned(), alias_name);
        if seen.insert(key.clone()) {
          let found = self.net_in_row(&alias_terms, origin_file, &origin_tree, seen);
          seen.remove(&key);
          if found.is_some() {
            return found;
          }
        }
        continue;
      }
      if let Some(entry) = env
        .by_local_name(&term.name)
        .filter(|entry| entry.effect == "Net")
      {
        return Some(if entry.prelude {
          NetFetch::Std
        } else {
          NetFetch::User(entry.clone())
        });
      }
    }
    None
  }

  /// The `(origin file, origin tree, declared name, terms)` of the
  /// effect alias `name` denotes in module `file`, declared there or
  /// imported (traced to its origin), if any.
  fn effect_alias(
    &self,
    name: &str,
    file: SourceFile,
    tree: &ModuleItemTree,
  ) -> Option<(SourceFile, ModuleItemTree, String, Vec<EffectTermHir>)> {
    for item in &tree.items {
      if let Item::EffectAlias(alias) = item
        && alias.name == name
      {
        return Some((
          file,
          tree.clone(),
          alias.name.clone(),
          alias.effects.clone(),
        ));
      }
    }
    let from_path = file.path(self.db);
    for item in &tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      let Some(source) = import.source.as_deref() else {
        continue;
      };
      let Some(binding) = import.bindings.iter().find(|b| b.local == name) else {
        continue;
      };
      let Some(target) = target_module(self.db, self.package, from_path, source) else {
        continue;
      };
      let (origin_file, origin_name) = export_origin(
        self.db,
        self.package,
        target,
        &binding.imported,
        &mut BTreeSet::new(),
      )?;
      let origin_tree = module_item_tree(self.db, origin_file);
      for origin_item in &origin_tree.items {
        if let Item::EffectAlias(alias) = origin_item
          && alias.name == origin_name
        {
          return Some((
            origin_file,
            origin_tree.clone(),
            alias.name.clone(),
            alias.effects.clone(),
          ));
        }
      }
      return None;
    }
    None
  }

  /// The effect row in force at `target`: the declared row of the
  /// innermost enclosing closure/local `fn` that writes one, else the
  /// owning body's declared row. Containment is structural over this
  /// body's arena (contracts and refinements resolve in the owning
  /// function's row).
  fn active_row_terms(&self, target: ExprId) -> Option<Vec<EffectTermHir>> {
    let mut stack: Vec<Option<Vec<EffectTermHir>>> = Vec::new();
    let mut found = RowSearch::Searching;
    for clause in &self.body.requires {
      self.search_expr(clause.expr, target, &mut stack, 0, &mut found);
    }
    for clause in &self.body.ensures {
      self.search_expr(clause.expr, target, &mut stack, 0, &mut found);
    }
    for guard in &self.body.refinements {
      self.search_expr(guard.expr, target, &mut stack, 0, &mut found);
    }
    for invariant in &self.body.loop_invariants {
      self.search_expr(invariant.expr, target, &mut stack, 0, &mut found);
    }
    for statement in &self.body.statements {
      self.search_statement(statement, target, &mut stack, 0, &mut found);
    }
    if let Some(tail) = self.body.tail {
      self.search_expr(tail, target, &mut stack, 0, &mut found);
    }
    match found {
      RowSearch::Found(Some(terms)) => Some(terms),
      RowSearch::Found(None) | RowSearch::Searching => self.body.effects.clone(),
    }
  }

  fn found_row(stack: &[Option<Vec<EffectTermHir>>]) -> Option<Vec<EffectTermHir>> {
    stack.iter().rev().find_map(Clone::clone)
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression form, mirroring the resolver's own dispatch"
  )]
  fn search_expr(
    &self,
    id: ExprId,
    target: ExprId,
    stack: &mut Vec<Option<Vec<EffectTermHir>>>,
    depth: usize,
    found: &mut RowSearch,
  ) {
    if !matches!(found, RowSearch::Searching) || depth > MAX_DEPTH {
      return;
    }
    if id == target {
      *found = RowSearch::Found(Self::found_row(stack));
      return;
    }
    let Some(expr) = self.body.exprs.get(index_of_expr(id)) else {
      return;
    };
    match expr {
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.search_expr(*left, target, stack, depth + 1, found);
        self.search_expr(*right, target, stack, depth + 1, found);
      },
      Expr::Unary { arg, .. } => self.search_expr(*arg, target, stack, depth + 1, found),
      Expr::Array(items) | Expr::Tuple(items) =>
        for item in items {
          self.search_expr(*item, target, stack, depth + 1, found);
        },
      Expr::Record { fields } =>
        for field in fields {
          self.search_expr(field.value(), target, stack, depth + 1, found);
        },
      Expr::Template { exprs, tag, .. } => {
        if let Some(tag) = tag {
          self.search_expr(*tag, target, stack, depth + 1, found);
        }
        for expr in exprs {
          self.search_expr(*expr, target, stack, depth + 1, found);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        self.search_condition(*condition, target, stack, depth + 1, found);
        self.search_expr(*then_branch, target, stack, depth + 1, found);
        if let Some(else_branch) = else_branch {
          self.search_expr(*else_branch, target, stack, depth + 1, found);
        }
      },
      Expr::Range { start, end, .. } => {
        self.search_expr(*start, target, stack, depth + 1, found);
        self.search_expr(*end, target, stack, depth + 1, found);
      },
      Expr::Spread(inner)
      | Expr::Unsafe(inner)
      | Expr::Propagate(inner)
      | Expr::Try(inner)
      | Expr::Await(inner) => {
        self.search_expr(*inner, target, stack, depth + 1, found);
      },
      Expr::New { callee, args } => {
        self.search_expr(*callee, target, stack, depth + 1, found);
        for arg in args {
          self.search_expr(*arg, target, stack, depth + 1, found);
        }
      },
      Expr::Index { object, index } => {
        self.search_expr(*object, target, stack, depth + 1, found);
        self.search_expr(*index, target, stack, depth + 1, found);
      },
      Expr::Match { subject, arms } => {
        self.search_expr(*subject, target, stack, depth + 1, found);
        for arm in arms {
          if let Some(guard) = arm.guard {
            self.search_expr(guard, target, stack, depth + 1, found);
          }
          self.search_expr(arm.body, target, stack, depth + 1, found);
        }
      },
      Expr::Return(Some(value)) => {
        self.search_expr(*value, target, stack, depth + 1, found);
      },
      Expr::Member { object, .. } => {
        self.search_expr(*object, target, stack, depth + 1, found);
      },
      Expr::Call { callee, args, .. } => {
        self.search_expr(*callee, target, stack, depth + 1, found);
        for arg in args {
          let value = match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              *value,
          };
          self.search_expr(value, target, stack, depth + 1, found);
        }
      },
      Expr::Closure { effects, body, .. } => {
        stack.push(effects.clone());
        self.search_expr(*body, target, stack, depth + 1, found);
        stack.pop();
      },
      Expr::Handle { expr, clauses } => {
        self.search_expr(*expr, target, stack, depth + 1, found);
        for clause in clauses {
          let body = match clause {
            HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
          };
          self.search_expr(body, target, stack, depth + 1, found);
        }
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let JsxTag::Component(component) = tag {
          self.search_expr(*component, target, stack, depth + 1, found);
        }
        for attribute in attributes {
          self.search_expr(attribute.value(), target, stack, depth + 1, found);
        }
        for child in children {
          self.search_expr(*child, target, stack, depth + 1, found);
        }
      },
      Expr::Block { statements, tail } => {
        for statement in statements {
          self.search_statement(statement, target, stack, depth + 1, found);
        }
        if let Some(tail) = tail {
          self.search_expr(*tail, target, stack, depth + 1, found);
        }
      },
      Expr::ImportMeta
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Return(None)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => {},
    }
  }

  fn search_statement(
    &self,
    statement: &Statement,
    target: ExprId,
    stack: &mut Vec<Option<Vec<EffectTermHir>>>,
    depth: usize,
    found: &mut RowSearch,
  ) {
    if !matches!(found, RowSearch::Searching) || depth > MAX_DEPTH {
      return;
    }
    match statement {
      Statement::Let {
        init, else_block, ..
      } => {
        self.search_expr(*init, target, stack, depth + 1, found);
        if let Some(else_block) = else_block {
          self.search_expr(*else_block, target, stack, depth + 1, found);
        }
      },
      Statement::Assign {
        target: hole,
        value,
        ..
      } => {
        self.search_expr(*hole, target, stack, depth + 1, found);
        self.search_expr(*value, target, stack, depth + 1, found);
      },
      Statement::Expr(expr)
      | Statement::LocalFn {
        definition: expr, ..
      } => {
        self.search_expr(*expr, target, stack, depth + 1, found);
      },
      Statement::Return(Some(value)) => {
        self.search_expr(*value, target, stack, depth + 1, found);
      },
      Statement::For { iterable, body, .. } => {
        match iterable {
          ForIterable::Expr(iterable) => {
            self.search_expr(*iterable, target, stack, depth + 1, found);
          },
          ForIterable::Range { start, end, .. } => {
            self.search_expr(*start, target, stack, depth + 1, found);
            self.search_expr(*end, target, stack, depth + 1, found);
          },
        }
        self.search_expr(*body, target, stack, depth + 1, found);
      },
      Statement::While { condition, body } => {
        self.search_condition(*condition, target, stack, depth + 1, found);
        self.search_expr(*body, target, stack, depth + 1, found);
      },
      Statement::Return(None)
      | Statement::Break
      | Statement::Continue
      | Statement::Unsupported { .. } => {},
    }
  }

  fn search_condition(
    &self,
    condition: IfCondition,
    target: ExprId,
    stack: &mut Vec<Option<Vec<EffectTermHir>>>,
    depth: usize,
    found: &mut RowSearch,
  ) {
    match condition {
      IfCondition::Expr(expr) => {
        self.search_expr(expr, target, stack, depth + 1, found);
      },
      IfCondition::Let { value, .. } => {
        self.search_expr(value, target, stack, depth + 1, found);
      },
    }
  }
}
