//! Extern collection projection (ADR-0024): `.d.ts` does not say
//! whether a `T[]` is fresh or live, so the origin is read from the
//! togi syntax — property reads (and live imported bindings) project
//! to `JsArray`/`JsMap`, function returns to plain `Array`/`Map` —
//! and the providing package's `package.json` may flip returns with
//! `"togi": { "returnArrays": "JsArray" }` (the only honored value;
//! every other shape reads as the default).
//!
//! Detection rides the interaction walk in `walk.rs`: a mutating
//! collection call (`push`, `set`, …) or an index write whose object is
//! `Extern`-typed gets classified by receiver origin, probed in the
//! shadow program (see `shadow::CollectionOrigin`), and a plain
//! (fresh) collection written through a root that may not be written is
//! reported here, by the rule `togi_types` applies to declared `Array`s
//! (ADR-0006). Receivers whose type
//! is already concrete (`Array`/`JsArray`/…) keep that gate and are
//! never classified.

use std::fmt::Write as _;

use rustc_hash::FxHashSet;
use togi_db::Diagnostic;
use togi_hir::{Expr, ExprId, Item, Statement, WriteRoot};
use togi_types::MUTATING_COLLECTION_METHODS;

use super::{Builder, ModuleChecker, await_::name_extern_init, collect::pattern_origin_expr};
use crate::shadow::{CollectionOrigin, ProjectedType};

/// One write into an extern collection.
pub(super) struct ProjectionCandidate {
  /// Context index of the write.
  ctx: usize,
  /// What the diagnostic points at: the receiver of a mutating call, or
  /// an assignment target.
  at: ExprId,
  /// The binding the write starts at, when the collection is a plain
  /// name.
  root: Option<WriteRoot>,
  /// Context holding the expression to probe (the defining
  /// initializer's context for a bound name).
  probe_ctx: usize,
  /// The expression whose shadow type decides array-vs-map.
  probe_expr: ExprId,
  /// Origin of the probed value before any package override.
  origin: CollectionOrigin,
  /// Root imported/global name of the probed value, for the
  /// `togi.returnArrays` override lookup.
  root_name: Option<String>,
  /// The start of the message ("cannot …").
  action: String,
}

/// The classification of one receiver expression.
struct Classified {
  probe_ctx: usize,
  probe_expr: ExprId,
  origin: CollectionOrigin,
  root_name: Option<String>,
}

impl ModuleChecker<'_> {
  /// Records a projection candidate when `id` is a mutating
  /// collection call on an `Extern`-typed receiver (ADR-0024).
  /// Called from the interaction walk for every visited expression;
  /// each call site is recorded once.
  pub(super) fn note_projection_candidate(&mut self, ctx_index: usize, id: ExprId) {
    if !self.projection_seen.insert((ctx_index, id.index())) {
      return;
    }
    let ctx = &self.contexts[ctx_index];
    let Some(Expr::Call { callee, .. }) = ctx.body.exprs.get(id.index()) else {
      return;
    };
    let Some(Expr::Member { object, name }) = ctx.body.exprs.get(callee.index()) else {
      return;
    };
    if !MUTATING_COLLECTION_METHODS.contains(&name.as_str()) {
      return;
    }
    let action = format!("cannot call mutating method `{name}` on");
    let object = *object;
    self.note_write(ctx_index, object, object, action);
  }

  /// Records a projection candidate when `target` assigns to a member or
  /// an index of an `Extern`-typed value.
  pub(super) fn note_projection_write(&mut self, ctx_index: usize, target: ExprId) {
    // `projection_seen` marks every visited expression, so a target may
    // be in it already.
    if self
      .projection_candidates
      .iter()
      .any(|candidate| (candidate.ctx, candidate.at) == (ctx_index, target))
    {
      return;
    }
    let Some(Expr::Member { object, .. } | Expr::Index { object, .. }) =
      self.contexts[ctx_index].body.exprs.get(target.index())
    else {
      return;
    };
    let object = *object;
    self.note_write(ctx_index, object, target, "cannot write into".to_owned());
  }

  fn note_write(&mut self, ctx_index: usize, object: ExprId, at: ExprId, action: String) {
    // Concrete receiver types (`Array`/`JsArray`/…) already carry
    // the `togi_types` mutability gate; only opaque receivers are
    // projected here. `Unknown` counts as opaque, not concrete: a
    // conditional joining an unclassifiable local-closure call
    // stamps its binding `Unknown`, and classification below (which
    // still decides, returning no candidate for unknown origins)
    // must get to see it.
    let receiver_ty = self.contexts[ctx_index].expr_type(object);
    if receiver_ty
      .as_ref()
      .is_some_and(|ty| !ty.is_extern() && !ty.is_unknown())
    {
      return;
    }
    let Some(classified) = self.classify_receiver(ctx_index, object, 0) else {
      return;
    };
    let ctx = &self.contexts[ctx_index];
    let root = ctx
      .write_roots
      .iter()
      .find(|(id, _)| *id == object)
      .map(|(_, root)| root.clone());
    self.projection_candidates.push(ProjectionCandidate {
      ctx: ctx_index,
      at,
      root,
      probe_ctx: classified.probe_ctx,
      probe_expr: classified.probe_expr,
      origin: classified.origin,
      root_name: classified.root_name,
      action,
    });
  }

  /// Classifies a receiver expression by where its value came from:
  /// property/index reads and imported bindings are live, call
  /// results are fresh returns. Names bound by `let` follow their
  /// initializer (tuple-pattern bindings trace to their element);
  /// conditional initializers combine their branch origins (any
  /// fresh branch is fresh, live only when every branch is live;
  /// an unclassifiable call/match branch beside a live branch is
  /// fresh too — see [`Self::classify_branches`]; an unclassifiable
  /// branch never downgrades a fresh verdict).
  fn classify_receiver(&self, ctx_index: usize, id: ExprId, depth: usize) -> Option<Classified> {
    if depth > 8 {
      return None;
    }
    let ctx = &self.contexts[ctx_index];
    match ctx.body.exprs.get(id.index())? {
      Expr::Await(inner) => {
        let inner = *inner;
        self.classify_receiver(ctx_index, inner, depth + 1)
      },
      Expr::Member { object, .. } | Expr::Index { object, .. } => {
        let object = *object;
        self.externish_expr(ctx_index, object).then(|| Classified {
          probe_ctx: ctx_index,
          probe_expr: id,
          origin: CollectionOrigin::Live,
          root_name: self.root_name(ctx_index, object),
        })
      },
      Expr::Call { callee, .. } => {
        let callee = *callee;
        self.externish_expr(ctx_index, callee).then(|| Classified {
          probe_ctx: ctx_index,
          probe_expr: id,
          origin: CollectionOrigin::Fresh,
          root_name: self.root_name(ctx_index, callee),
        })
      },
      Expr::Block { statements, tail } => {
        let value = block_value(statements, *tail)?;
        self.classify_receiver(ctx_index, value, depth + 1)
      },
      Expr::If {
        then_branch,
        else_branch,
        ..
      } => {
        let branches = else_branch.map(|else_branch| [*then_branch, else_branch])?;
        self.classify_branches(ctx_index, &branches, depth)
      },
      Expr::Match { arms, .. } => {
        let branches: Vec<ExprId> = arms.iter().map(|arm| arm.body).collect();
        self.classify_branches(ctx_index, &branches, depth)
      },
      Expr::Name(name) => {
        let name = name.clone();
        // A local `let` shadows any same-named import.
        if let Some((init_ctx, pattern, init)) = self.find_binding(ctx_index, &name, id) {
          let origin = pattern_origin_expr(&self.contexts[init_ctx].body, pattern, init, &name, 0)?;
          return self.classify_receiver(init_ctx, origin, depth + 1);
        }
        if self.imported_locals.contains(&name) {
          Some(Classified {
            probe_ctx: ctx_index,
            probe_expr: id,
            origin: CollectionOrigin::Live,
            root_name: Some(name),
          })
        } else {
          None
        }
      },
      _ => None,
    }
  }

  /// Classifies a conditional (`if` branches or `match` arms) by
  /// combining its branch origins: any fresh branch makes the value
  /// fresh (the gate applies — the result may be a plain
  /// `Array`/`Map`), and the value is live only when every branch is
  /// live. Nested conditionals recurse through
  /// [`Self::classify_receiver`], so a fresh arm of a nested `match`
  /// inside one branch gates the whole value. An unclassifiable
  /// branch does not veto a fresh verdict from a sibling branch, so
  /// the probe is a fresh branch's origin expression whenever one is
  /// known (order-independent).
  ///
  /// Fail-closed extension for unclassifiable *call/match* origins:
  /// a call whose callee is not externish (e.g. a local closure
  /// `let make = () => fresh(); make()`) classifies to `None` on
  /// its own, so a conditional mixing it with a known-live branch
  /// used to return `None` and slip the gate. Such a branch could
  /// be a fresh return, so when at least one (other) branch is
  /// known live and one branch is an unclassifiable call/match
  /// origin ([`Self::branch_could_be_fresh`]), the verdict is
  /// fresh. Probe selection for that verdict: the unclassifiable
  /// branch's inner fresh-returning call when traceable
  /// ([`Self::trace_inner_fresh`]: a let-bound closure callee whose
  /// body is a fresh extern call), else the first branch (whose
  /// probe projects under the fresh origin; a documented residual
  /// — the fallback can hide behind a non-collection first branch).
  ///
  /// Documented residuals staying unclassified: a conditional with
  /// no classified branch at all (unclassifiable-only — no live
  /// sibling proves an extern-collection conditional, so no gate is
  /// invented); an unclassifiable branch beside live that is not a
  /// call/match origin (a parameter, a tuple-over-call origin);
  /// a missing `else`, or an empty `match`. Never fail-open on a
  /// known-fresh path.
  fn classify_branches(
    &self,
    ctx_index: usize,
    branches: &[ExprId],
    depth: usize,
  ) -> Option<Classified> {
    if branches.is_empty() {
      return None;
    }
    let mut values: Vec<Option<ExprId>> = Vec::new();
    let mut classifieds: Vec<Option<Classified>> = Vec::new();
    for branch in branches {
      let branch = *branch;
      let value = match self.contexts[ctx_index].body.exprs.get(branch.index()) {
        Some(Expr::Block { statements, tail }) => block_value(statements, *tail),
        _ => Some(branch),
      };
      classifieds.push(value.and_then(|value| self.classify_receiver(ctx_index, value, depth + 1)));
      values.push(value);
    }
    // Probe a fresh branch, preferring one whose imported
    // declaration returns a collection type: probing a fresh
    // non-collection branch (a string return) would hide a gated
    // fresh array/map branch in the other arm, making the verdict
    // depend on branch order.
    let fresh = classifieds
      .iter()
      .flatten()
      .filter(|classified| classified.origin == CollectionOrigin::Fresh)
      .find(|classified| self.declared_return_is_collection(classified))
      .or_else(|| {
        classifieds
          .iter()
          .flatten()
          .find(|classified| classified.origin == CollectionOrigin::Fresh)
      });
    if let Some(fresh) = fresh {
      return Some(Classified {
        probe_ctx: fresh.probe_ctx,
        probe_expr: fresh.probe_expr,
        origin: CollectionOrigin::Fresh,
        root_name: fresh.root_name.clone(),
      });
    }
    if classifieds.iter().all(|classified| {
      classified
        .as_ref()
        .is_some_and(|classified| classified.origin == CollectionOrigin::Live)
    }) {
      let live = classifieds.iter().flatten().next()?;
      return Some(Classified {
        probe_ctx: live.probe_ctx,
        probe_expr: live.probe_expr,
        origin: CollectionOrigin::Live,
        root_name: live.root_name.clone(),
      });
    }
    // No classified-fresh branch and not every branch live: a
    // known-live sibling plus an unclassifiable call/match branch
    // is fresh (that branch could be a fresh return). An
    // unclassifiable-only conditional (no live sibling) stays
    // unclassified — documented above.
    let has_live = classifieds
      .iter()
      .flatten()
      .any(|classified| classified.origin == CollectionOrigin::Live);
    let could_be_fresh: Vec<bool> = values
      .iter()
      .zip(&classifieds)
      .map(|(value, classified)| {
        classified.is_none()
          && value.is_some_and(|value| self.branch_could_be_fresh(ctx_index, value, depth + 1))
      })
      .collect();
    if has_live && could_be_fresh.iter().any(|could| *could) {
      // Probe the unclassifiable branch's inner fresh-returning
      // call when traceable, else the first branch (documented
      // fallback above).
      for (value, could) in values.iter().zip(&could_be_fresh) {
        if *could
          && let Some(value) = value
          && let Some(traced) = self.trace_inner_fresh(ctx_index, *value, depth + 1)
        {
          return Some(Classified {
            probe_ctx: traced.probe_ctx,
            probe_expr: traced.probe_expr,
            origin: CollectionOrigin::Fresh,
            root_name: traced.root_name,
          });
        }
      }
      let probe_expr = values.first().copied().flatten().unwrap_or(branches[0]);
      return Some(Classified {
        probe_ctx: ctx_index,
        probe_expr,
        origin: CollectionOrigin::Fresh,
        root_name: self.root_name(ctx_index, probe_expr),
      });
    }
    None
  }

  /// Whether the (unclassified) branch value `id` is a call/match
  /// origin that could be a fresh return: a call whose callee is
  /// not externish (a local closure call such as `make()`), an
  /// `.await`/block/`let`-name wrapping one, or a nested
  /// conditional with such an arm. Other unclassifiable origins
  /// (parameters, tuple-over-call names, literals) answer `false`.
  fn branch_could_be_fresh(&self, ctx_index: usize, id: ExprId, depth: usize) -> bool {
    if depth > 8 {
      return false;
    }
    let ctx = &self.contexts[ctx_index];
    match ctx.body.exprs.get(id.index()) {
      Some(Expr::Call { .. }) => true,
      Some(Expr::Await(inner)) => self.branch_could_be_fresh(ctx_index, *inner, depth + 1),
      Some(Expr::Block { statements, tail }) => block_value(statements, *tail)
        .is_some_and(|value| self.branch_could_be_fresh(ctx_index, value, depth + 1)),
      Some(Expr::If {
        then_branch,
        else_branch,
        ..
      }) =>
        self.branch_could_be_fresh(ctx_index, *then_branch, depth + 1)
          || else_branch
            .is_some_and(|branch| self.branch_could_be_fresh(ctx_index, branch, depth + 1)),
      Some(Expr::Match { arms, .. }) => arms
        .iter()
        .any(|arm| self.branch_could_be_fresh(ctx_index, arm.body, depth + 1)),
      Some(Expr::Name(name)) => {
        let name = name.clone();
        self
          .find_binding(ctx_index, &name, id)
          .and_then(|(init_ctx, pattern, init)| {
            let origin =
              pattern_origin_expr(&self.contexts[init_ctx].body, pattern, init, &name, 0)?;
            Some((init_ctx, origin))
          })
          .is_some_and(|(init_ctx, origin)| self.branch_could_be_fresh(init_ctx, origin, depth + 1))
      },
      _ => false,
    }
  }

  /// The inner fresh-returning call behind an unclassifiable
  /// branch value, when traceable: a call whose callee is a
  /// let-bound closure (or a closure literal) whose body — through
  /// blocks, name aliases and nested conditionals — classifies
  /// fresh. The returned classification names that inner call as
  /// the probe. `None` when the callee's origin cannot be followed
  /// to such a call (the caller then probes the first branch).
  fn trace_inner_fresh(&self, ctx_index: usize, id: ExprId, depth: usize) -> Option<Classified> {
    if depth > 8 {
      return None;
    }
    let ctx = &self.contexts[ctx_index];
    match ctx.body.exprs.get(id.index())? {
      Expr::Call { callee, .. } => {
        let callee = *callee;
        // Resolve the callee to the expression it denotes: a name
        // bound by `let` follows its (pattern-traced) initializer,
        // a closure literal is used as written.
        let (origin_ctx, origin) = match self.contexts[ctx_index].body.exprs.get(callee.index()) {
          Some(Expr::Name(name)) => {
            let name = name.clone();
            let (init_ctx, pattern, init) = self.find_binding(ctx_index, &name, callee)?;
            let origin =
              pattern_origin_expr(&self.contexts[init_ctx].body, pattern, init, &name, 0)?;
            (init_ctx, origin)
          },
          Some(Expr::Closure { .. }) => (ctx_index, callee),
          _ => return None,
        };
        self.trace_inner_fresh(origin_ctx, origin, depth + 1)
      },
      Expr::Closure { body, .. } => {
        let body = *body;
        let value = match self.contexts[ctx_index].body.exprs.get(body.index()) {
          Some(Expr::Block { statements, tail }) => block_value(statements, *tail),
          _ => Some(body),
        };
        let classified = self.classify_receiver(ctx_index, value?, depth + 1)?;
        (classified.origin == CollectionOrigin::Fresh).then_some(classified)
      },
      Expr::Await(inner) => {
        let inner = *inner;
        self.trace_inner_fresh(ctx_index, inner, depth + 1)
      },
      Expr::Block { statements, tail } => {
        let value = block_value(statements, *tail)?;
        self.trace_inner_fresh(ctx_index, value, depth + 1)
      },
      Expr::Name(name) => {
        let name = name.clone();
        let (init_ctx, pattern, init) = self.find_binding(ctx_index, &name, id)?;
        let origin = pattern_origin_expr(&self.contexts[init_ctx].body, pattern, init, &name, 0)?;
        self.trace_inner_fresh(init_ctx, origin, depth + 1)
      },
      Expr::If {
        then_branch,
        else_branch,
        ..
      } => {
        let branches = [*then_branch, (*else_branch)?];
        branches
          .iter()
          .find_map(|branch| self.trace_inner_fresh(ctx_index, *branch, depth + 1))
      },
      Expr::Match { arms, .. } => arms
        .iter()
        .find_map(|arm| self.trace_inner_fresh(ctx_index, arm.body, depth + 1)),
      _ => None,
    }
  }

  /// Whether `classified`'s probe is a plain imported call whose
  /// `.d.ts` declaration returns an array/map type. The declared
  /// return is resolved through union members and type aliases
  /// (same-file declarations and imported aliases), so
  /// `fresh(): Nums` with `type Nums = number[]` and
  /// `fresh(): number[] | null` both count as collection returns.
  /// Only the probe-selection signal for conditional branches (and
  /// the alias-probe fallback in [`Self::projection_diagnostics`]);
  /// every other shape answers `false` and the caller falls back to
  /// the first fresh branch.
  fn declared_return_is_collection(&self, classified: &Classified) -> bool {
    let ctx = &self.contexts[classified.probe_ctx];
    let Some(Expr::Call { callee, .. }) = ctx.body.exprs.get(classified.probe_expr.index()) else {
      return false;
    };
    let Some(Expr::Name(name)) = ctx.body.exprs.get(callee.index()) else {
      return false;
    };
    let Some(spec) = self.import_specifier_for(name) else {
      return false;
    };
    let Ok(resolution) = self.resolver.resolve_dts(&self.containing_file, &spec) else {
      return false;
    };
    let Some(text) = togi_db::external_text(
      self.db,
      self.package,
      togi_db::external::path_key(resolution.path()),
    ) else {
      return false;
    };
    let Some(ret) = declared_return_text(&text, name) else {
      return false;
    };
    let mut visited = FxHashSet::default();
    self.ret_is_collection(&ret, resolution.path(), &text, &mut visited, 0)
  }

  /// Whether the type text `ret` (declared in the `.d.ts` at `path`
  /// with source `text`) denotes an array/map type, resolving union
  /// members and bare type names through aliases in that file.
  fn ret_is_collection(
    &self,
    ret: &str,
    path: &std::path::Path,
    text: &str,
    visited: &mut FxHashSet<(std::path::PathBuf, String)>,
    depth: usize,
  ) -> bool {
    if depth > 8 {
      return false;
    }
    for member in split_top_level_union(ret) {
      let member = unwrap_parens(member.trim());
      if member_is_textual_collection(member) {
        return true;
      }
      let Some(name) = bare_type_name(member) else {
        continue;
      };
      // `Ns.Nums`: resolve `Nums` in the namespace import's file.
      if let Some((namespace, rest)) = name.split_once('.')
        && let Some(spec) = namespace_import_specifier(text, namespace)
        && let Ok(resolution) = self.resolver.resolve_dts(path, &spec)
        && let Some(other) = togi_db::external_text(
          self.db,
          self.package,
          togi_db::external::path_key(resolution.path()),
        )
        && self.named_type_is_collection(
          rest.rsplit('.').next().unwrap_or(rest),
          resolution.path(),
          &other,
          visited,
          depth + 1,
        )
      {
        return true;
      }
      if self.named_type_is_collection(&name, path, text, visited, depth + 1) {
        return true;
      }
    }
    false
  }

  /// Whether the type name `name` in the `.d.ts` at `path` resolves
  /// (through a same-file alias declaration, or an imported alias)
  /// to an array/map type. `visited` breaks alias cycles.
  fn named_type_is_collection(
    &self,
    name: &str,
    path: &std::path::Path,
    text: &str,
    visited: &mut FxHashSet<(std::path::PathBuf, String)>,
    depth: usize,
  ) -> bool {
    if depth > 8 || !visited.insert((path.to_path_buf(), name.to_owned())) {
      return false;
    }
    if let Some(rhs) = type_alias_rhs(text, name) {
      return self.ret_is_collection(&rhs, path, text, visited, depth + 1);
    }
    if let Some((spec, original)) = imported_alias(text, name)
      && let Ok(resolution) = self.resolver.resolve_dts(path, &spec)
      && let Some(other) = togi_db::external_text(
        self.db,
        self.package,
        togi_db::external::path_key(resolution.path()),
      )
    {
      return self.named_type_is_collection(
        &original,
        resolution.path(),
        &other,
        visited,
        depth + 1,
      );
    }
    false
  }

  /// Whether `id`'s value comes from JavaScript with no concrete
  /// togi type: `Extern`-typed, or a name bound to such a value.
  fn externish_expr(&self, ctx_index: usize, id: ExprId) -> bool {
    self.contexts[ctx_index]
      .expr_type(id)
      .is_some_and(|ty| ty.is_extern())
      || name_extern_init(self, ctx_index, id, id)
  }

  /// The root name of a member/call chain (`scene.children` →
  /// `scene`, `res.json()` → `res`), for override lookup.
  fn root_name(&self, ctx_index: usize, id: ExprId) -> Option<String> {
    let ctx = &self.contexts[ctx_index];
    match ctx.body.exprs.get(id.index())? {
      Expr::Name(name) => Some(name.clone()),
      Expr::Member { object, .. } | Expr::Index { object, .. } => {
        let object = *object;
        self.root_name(ctx_index, object)
      },
      Expr::Await(inner) => {
        let inner = *inner;
        self.root_name(ctx_index, inner)
      },
      Expr::Call { callee, .. } => {
        let callee = *callee;
        self.root_name(ctx_index, callee)
      },
      _ => None,
    }
  }

  /// The effective origin of a candidate: a fresh return flips to
  /// live when its providing package sets `togi.returnArrays` to
  /// exactly `"JsArray"` (ADR-0024). Maps follow the same flip
  /// (`JsMap`), as the key governs extern collection returns.
  pub(super) fn effective_origin(&self, candidate: &ProjectionCandidate) -> CollectionOrigin {
    if candidate.origin == CollectionOrigin::Fresh
      && candidate
        .root_name
        .as_deref()
        .is_some_and(|root| self.return_arrays_live(root))
    {
      return CollectionOrigin::Live;
    }
    candidate.origin
  }

  /// Whether the package providing the import bound to `root_name`
  /// sets `togi.returnArrays: "JsArray"`: the nearest
  /// `package.json` at or above the resolved declaration file of
  /// its specifier decides.
  fn return_arrays_live(&self, root_name: &str) -> bool {
    let Some(spec) = self.import_specifier_for(root_name) else {
      return false;
    };
    let Ok(resolution) = self.resolver.resolve_dts(&self.containing_file, &spec) else {
      return false;
    };
    togi_db::manifest::nearest_package_json(resolution.path())
      .is_some_and(|manifest| manifest.return_arrays_live())
  }

  /// The non-togi specifier binding `root_name`, if it is an import.
  fn import_specifier_for(&self, root_name: &str) -> Option<String> {
    for item in &self.tree.items {
      if let Item::Import(import) = item
        && import
          .bindings
          .iter()
          .any(|binding| binding.local == root_name)
        && let Some(source) = &import.source
        && !togi_hir::is_togi_specifier(source)
      {
        return Some(source.clone());
      }
    }
    None
  }

  /// Emits one top-level probe line (`const __togi_probe_N = …;`)
  /// for a candidate, with the declarations its expression needs
  /// hoisted above it. Probe spans are deliberately not recorded:
  /// the probe only observes types, and any diagnostic it raises
  /// duplicates the interaction emission for the same expression.
  pub(super) fn emit_probe(&self, candidate: &ProjectionCandidate, probe_name: &str) -> String {
    let mut builder = Builder {
      checker: self,
      ctx: &self.contexts[candidate.probe_ctx],
      ctx_index: candidate.probe_ctx,
      text: String::new(),
      spans: Vec::new(),
      decls: Vec::new(),
      decl_names: FxHashSet::default(),
      depth: 0,
      scopes: Vec::new(),
      return_ty: None,
      bound_counter: 0,
      promise_tys: rustc_hash::FxHashMap::default(),
    };
    if !builder.emit_expr(candidate.probe_expr) {
      return String::new();
    }
    let mut text = String::new();
    for decl in &builder.decls {
      text.push_str(&decl.line);
      text.push('\n');
    }
    let _ = writeln!(text, "const {probe_name} = {};", builder.text);
    text
  }

  /// The diagnostics for candidates whose probed type is a plain
  /// (fresh) collection written through a root that may not be written
  /// (ADR-0006, ADR-0024). Live projections, `let mut` bindings, and
  /// unbound receivers (an ephemeral return value) pass.
  pub(super) fn projection_diagnostics(
    &self,
    probe_types: &[(String, ProjectedType)],
  ) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for (index, candidate) in self.projection_candidates.iter().enumerate() {
      let probe_name = format!("__togi_probe_{index}");
      let Some((_, projected)) = probe_types.iter().find(|(name, _)| name == &probe_name) else {
        continue;
      };
      // A nullable collection (`number[] | null`) projects to
      // `Option(Array)`: unwrapping counts the union's collection
      // member for origin purposes, but only a fresh candidate is
      // gated — the shadow projection forces a fresh inner origin
      // under `Option`, so a live (or overridden) nullable must not
      // gate on the variant alone.
      let unwrapped = match projected {
        ProjectedType::Option(inner) => inner.as_ref(),
        other => other,
      };
      let (kind, live) = match unwrapped {
        ProjectedType::Array(_) => ("Array", "JsArray"),
        ProjectedType::Map(..) => ("Map", "JsMap"),
        _ => {
          // An alias return (`Nums` for `number[]`) can project to
          // `Extern`; a probe whose resolved declared return is a
          // collection still gates as a fresh array return.
          let probe = Classified {
            probe_ctx: candidate.probe_ctx,
            probe_expr: candidate.probe_expr,
            origin: candidate.origin,
            root_name: candidate.root_name.clone(),
          };
          let fresh_collection = candidate.origin == CollectionOrigin::Fresh
            && self.effective_origin(candidate) == CollectionOrigin::Fresh
            && self.declared_return_is_collection(&probe);
          if !fresh_collection {
            continue;
          }
          ("Array", "JsArray")
        },
      };
      if matches!(projected, ProjectedType::Option(_))
        && self.effective_origin(candidate) != CollectionOrigin::Fresh
      {
        continue;
      }
      let Some(root) = &candidate.root else {
        continue;
      };
      let Some((code, reason)) = togi_types::write_root_error(root) else {
        continue;
      };
      let ctx = &self.contexts[candidate.ctx];
      let diagnostic = Diagnostic::new(
        code,
        format!(
          "{} `{}` {reason} (the extern value is a fresh function return, \
           which projects to a plain `{kind}` — ADR-0024; set \
           `\"togi\": {{ \"returnArrays\": \"JsArray\" }}` in the providing \
           package's package.json to project returns as live `{live}`)",
          candidate.action, root.name
        ),
        ctx.range(candidate.at),
      );
      let ranges = togi_hir::write_root_ranges(self.db, self.package, self.file, ctx.item);
      diagnostics.push(togi_types::with_write_root(
        diagnostic,
        &ctx.body,
        candidate.at,
        &ctx.write_roots,
        &ranges,
      ));
    }
    diagnostics
  }
}

/// The value expression of a block: its tail, else its last
/// expression statement.
fn block_value(statements: &[Statement], tail: Option<ExprId>) -> Option<ExprId> {
  if let Some(tail) = tail {
    return Some(tail);
  }
  statements
    .iter()
    .rev()
    .find_map(|statement| match statement {
      Statement::Expr(expr) => Some(*expr),
      _ => None,
    })
}

/// Whether `bytes[index]` is not an identifier byte (or is absent).
fn is_ident_boundary(bytes: &[u8], index: usize) -> bool {
  bytes
    .get(index)
    .is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_' && *byte != b'$')
}

/// The type text up to the first top-level `;` (or the whole text).
fn type_until_semicolon(types: &str) -> String {
  let bytes = types.as_bytes();
  let mut depth = 0_i32;
  let mut index = 0;
  while index < bytes.len() {
    match bytes[index] {
      b'=' if bytes.get(index + 1) == Some(&b'>') => index += 1,
      b'<' | b'(' | b'{' | b'[' => depth += 1,
      b'>' | b')' | b'}' | b']' => depth -= 1,
      b';' if depth <= 0 => return types[.. index].to_owned(),
      _ => {},
    }
    index += 1;
  }
  types.to_owned()
}

/// Splits a type text on top-level `|` union separators.
fn split_top_level_union(ret: &str) -> Vec<String> {
  let mut members = Vec::new();
  let mut depth = 0_i32;
  let mut quote: Option<u8> = None;
  let mut start = 0;
  for (index, byte) in ret.bytes().enumerate() {
    if let Some(active) = quote {
      if byte == active {
        quote = None;
      }
      continue;
    }
    match byte {
      b'\'' | b'"' => quote = Some(byte),
      b'<' | b'(' | b'{' | b'[' => depth += 1,
      b'>' | b')' | b'}' | b']' => depth -= 1,
      b'|' if depth <= 0 => {
        members.push(ret[start .. index].to_owned());
        start = index + 1;
      },
      _ => {},
    }
  }
  members.push(ret[start ..].to_owned());
  members
}

/// Strips fully-enclosing parentheses from a type member.
fn unwrap_parens(member: &str) -> &str {
  let mut member = member.trim();
  while member.starts_with('(') && member.ends_with(')') && member.len() >= 2 {
    let bytes = member.as_bytes();
    let mut depth = 0_i32;
    let mut enclosing = true;
    for (index, byte) in bytes.iter().enumerate() {
      match byte {
        b'(' => depth += 1,
        b')' => {
          depth -= 1;
          if depth == 0 && index != bytes.len() - 1 {
            enclosing = false;
            break;
          }
        },
        _ => {},
      }
    }
    if !enclosing || depth != 0 {
      break;
    }
    member = member[1 .. member.len() - 1].trim();
  }
  member
}

/// Whether a single (non-union) type member textually denotes an
/// array/map type (`T[]`, `Array<…>`, `Map<…>`, readonly forms).
fn member_is_textual_collection(member: &str) -> bool {
  let member = member.trim();
  member.ends_with("[]")
    || member.contains("Array<")
    || member.contains("Map<")
    || member.contains("ReadonlyArray<")
    || member.contains("ReadonlyMap<")
}

/// The bare (possibly qualified) type name a member consists of
/// alone (`Nums`, `Ns.Nums`, `Nums<number>`), else `None`.
fn bare_type_name(member: &str) -> Option<String> {
  let mut rest = member.trim();
  let first: String = rest
    .chars()
    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
    .collect();
  if first.is_empty() || !first.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$') {
    return None;
  }
  rest = rest[first.len() ..].trim_start();
  let mut name = first;
  while let Some(after_dot) = rest.strip_prefix('.') {
    let segment: String = after_dot
      .chars()
      .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
      .collect();
    if segment.is_empty() {
      return None;
    }
    let consumed = segment.len();
    name.push('.');
    name.push_str(&segment);
    rest = after_dot[consumed ..].trim_start();
  }
  if rest.is_empty() {
    return Some(name);
  }
  if rest.starts_with('<') {
    // Generic arguments must span the remainder.
    let bytes = rest.as_bytes();
    let mut depth = 0_i32;
    for (index, byte) in bytes.iter().enumerate() {
      match byte {
        b'<' => depth += 1,
        b'>' => depth -= 1,
        _ => {},
      }
      if depth == 0 {
        return rest[index + 1 ..].trim().is_empty().then_some(name);
      }
    }
  }
  None
}

/// The right-hand side of `type <name> … = <rhs>;` in a `.d.ts`
/// text (generic parameters on the alias are skipped).
fn type_alias_rhs(text: &str, name: &str) -> Option<String> {
  let bytes = text.as_bytes();
  for (start, _) in text.match_indices("type") {
    if start > 0 && !is_ident_boundary(bytes, start - 1) {
      continue;
    }
    if !is_ident_boundary(bytes, start + "type".len()) {
      continue;
    }
    let rest = text[start + "type".len() ..].trim_start();
    if !rest.starts_with(name) || !is_ident_boundary(rest.as_bytes(), name.len()) {
      continue;
    }
    let mut rest = rest[name.len() ..].trim_start();
    if let Some(generics) = rest.strip_prefix('<') {
      let mut depth = 1_i32;
      let mut end = None;
      for (index, byte) in generics.bytes().enumerate() {
        match byte {
          b'<' => depth += 1,
          b'>' => {
            depth -= 1;
            if depth == 0 {
              end = Some(index);
              break;
            }
          },
          _ => {},
        }
      }
      let Some(end) = end else { continue };
      rest = generics[end + 1 ..].trim_start();
    }
    let Some(rhs) = rest.strip_prefix('=') else {
      continue;
    };
    if rhs.starts_with('>') {
      continue;
    }
    return Some(type_until_semicolon(rhs));
  }
  None
}

/// The specifier and original name of `local` imported (or
/// re-exported `from`) in a `.d.ts` text:
/// `import type { Nums as Local } from './x.js'`.
fn imported_alias(text: &str, local: &str) -> Option<(String, String)> {
  for keyword in ["import", "export"] {
    let bytes = text.as_bytes();
    for (start, _) in text.match_indices(keyword) {
      if start > 0 && !is_ident_boundary(bytes, start - 1) {
        continue;
      }
      if !is_ident_boundary(bytes, start + keyword.len()) {
        continue;
      }
      let clause = &text[start + keyword.len() ..];
      let Some(clause) = clause.split(';').next() else {
        continue;
      };
      let Some((bindings, spec)) = clause.split_once(" from ") else {
        continue;
      };
      let Some(spec) = quoted_specifier(spec) else {
        continue;
      };
      let (Some(braces), Some(close)) = (bindings.find('{'), bindings.rfind('}')) else {
        continue;
      };
      let list = bindings[braces + 1 .. close].trim();
      for entry in list.split(',') {
        let entry = entry.trim();
        let entry = entry.strip_prefix("type ").unwrap_or(entry).trim();
        if entry.is_empty() {
          continue;
        }
        let (original, bound) = match entry.split_once(" as ") {
          Some((original, bound)) => (original.trim(), bound.trim()),
          None => (entry, entry),
        };
        if bound == local {
          return Some((spec, original.to_owned()));
        }
      }
    }
  }
  None
}

/// The specifier bound to namespace import `local`
/// (`import type * as Ns from './x.js'`), if any.
fn namespace_import_specifier(text: &str, local: &str) -> Option<String> {
  let bytes = text.as_bytes();
  for (start, _) in text.match_indices("import") {
    if start > 0 && !is_ident_boundary(bytes, start - 1) {
      continue;
    }
    if !is_ident_boundary(bytes, start + "import".len()) {
      continue;
    }
    let clause = &text[start + "import".len() ..];
    let Some(clause) = clause.split(';').next() else {
      continue;
    };
    let Some((bindings, spec)) = clause.split_once(" from ") else {
      continue;
    };
    let marker = format!("* as {local}");
    if let Some(at) = bindings.find(&marker)
      && is_ident_boundary(bindings.as_bytes(), at + marker.len())
    {
      return quoted_specifier(spec);
    }
  }
  None
}

/// The first quoted string in a `from …` tail.
fn quoted_specifier(tail: &str) -> Option<String> {
  let tail = tail.trim_start();
  let quote = tail.chars().next()?;
  if quote != '\'' && quote != '"' {
    return None;
  }
  let rest = &tail[quote.len_utf8() ..];
  let end = rest.find(quote)?;
  Some(rest[.. end].to_owned())
}

/// The declared return-type text of `name` in a `.d.ts` source: a
/// `function` declaration's return annotation, or a `const` arrow
/// type's result. A best-effort text scan used only to choose
/// which fresh conditional branch to probe; `None` keeps the
/// first-fresh fallback.
fn declared_return_text(text: &str, name: &str) -> Option<String> {
  fn boundary(bytes: &[u8], index: usize) -> bool {
    is_ident_boundary(bytes, index)
  }
  for (start, _) in text.match_indices("function") {
    if !boundary(text.as_bytes(), start + "function".len()) {
      continue;
    }
    let rest = text[start + "function".len() ..].trim_start();
    if !rest.starts_with(name) || !boundary(rest.as_bytes(), name.len()) {
      continue;
    }
    let rest = &rest[name.len() ..];
    let Some(open) = rest.find('(') else { continue };
    let bytes = rest.as_bytes();
    let mut depth = 0_i32;
    let mut close = None;
    for (index, byte) in bytes.iter().enumerate().skip(open) {
      match byte {
        b'(' => depth += 1,
        b')' => {
          depth -= 1;
          if depth == 0 {
            close = Some(index);
            break;
          }
        },
        _ => {},
      }
    }
    let Some(close) = close else { continue };
    let after = rest[close + 1 ..].trim_start();
    if let Some(types) = after.strip_prefix(':') {
      return Some(type_until_semicolon(types));
    }
  }
  for (start, _) in text.match_indices("const") {
    if !boundary(text.as_bytes(), start + "const".len()) {
      continue;
    }
    let rest = text[start + "const".len() ..].trim_start();
    if !rest.starts_with(name) || !boundary(rest.as_bytes(), name.len()) {
      continue;
    }
    let rest = &rest[name.len() ..];
    let Some(colon) = rest.find(':') else {
      continue;
    };
    let Some(arrow) = rest[colon ..].find("=>") else {
      continue;
    };
    return Some(type_until_semicolon(&rest[colon + arrow + 2 ..]));
  }
  None
}

#[cfg(test)]
mod tests {
  use super::{
    bare_type_name,
    declared_return_text,
    imported_alias,
    namespace_import_specifier,
    split_top_level_union,
    type_alias_rhs,
  };

  #[test]
  fn return_arrays_reader_honors_only_exact_jsarray() {
    let return_arrays_from_package_json =
      |text: &str| togi_db::manifest::PackageManifest::from_text(text).return_arrays_live();
    assert!(return_arrays_from_package_json(
      "{\"togi\":{\"returnArrays\":\"JsArray\"}}"
    ));
    assert!(!return_arrays_from_package_json(
      "{\"togi\":{\"returnArrays\":\"Array\"}}"
    ));
    assert!(!return_arrays_from_package_json(
      "{\"togi\":{\"returnArrays\":true}}"
    ));
    assert!(!return_arrays_from_package_json("{\"togi\":{}}"));
    assert!(!return_arrays_from_package_json("{}"));
    assert!(!return_arrays_from_package_json("not json"));
    assert!(return_arrays_from_package_json(
      "\u{feff}{\"togi\":{\"returnArrays\":\"JsArray\"}}"
    ));
  }

  #[test]
  fn declared_return_text_reads_function_and_arrow_returns() {
    let text = "export declare function fresh(): number[];\n\
                export declare function freshStr(): string;\n\
                export declare const make: () => Map<string, number[]>;\n\
                export declare function fresh2(extra: { x: number }): Array<string>;\n";
    assert_eq!(
      declared_return_text(text, "fresh").as_deref(),
      Some(" number[]")
    );
    assert_eq!(
      declared_return_text(text, "freshStr").as_deref(),
      Some(" string")
    );
    assert_eq!(
      declared_return_text(text, "fresh2").as_deref(),
      Some(" Array<string>")
    );
    assert_eq!(
      declared_return_text(text, "make").as_deref(),
      Some(" Map<string, number[]>")
    );
    assert_eq!(declared_return_text(text, "missing"), None);
  }

  #[test]
  fn type_alias_rhs_reads_same_file_decls() {
    let text = "export type Nums = number[];\n\
                export type Pair<T> = Array<T> | null;\n\
                export type Strs = string;\n";
    assert_eq!(type_alias_rhs(text, "Nums").as_deref(), Some(" number[]"));
    assert_eq!(
      type_alias_rhs(text, "Pair").as_deref(),
      Some(" Array<T> | null")
    );
    assert_eq!(type_alias_rhs(text, "Strs").as_deref(), Some(" string"));
    assert_eq!(type_alias_rhs(text, "Missing"), None);
  }

  #[test]
  fn imported_alias_reads_import_and_reexport_clauses() {
    let text = "import type { Nums } from './types.js';\n\
                import { type Renamed as Local, other } from './more.js';\n\
                export type { Reexported } from \"./re.js\";\n\
                import type * as Ns from './ns.js';\n";
    assert_eq!(
      imported_alias(text, "Nums"),
      Some(("./types.js".to_owned(), "Nums".to_owned()))
    );
    assert_eq!(
      imported_alias(text, "Local"),
      Some(("./more.js".to_owned(), "Renamed".to_owned()))
    );
    assert_eq!(
      imported_alias(text, "Reexported"),
      Some(("./re.js".to_owned(), "Reexported".to_owned()))
    );
    assert_eq!(imported_alias(text, "Missing"), None);
    assert_eq!(
      namespace_import_specifier(text, "Ns").as_deref(),
      Some("./ns.js")
    );
  }

  #[test]
  fn union_split_and_bare_name_shapes() {
    assert_eq!(split_top_level_union("number[] | null"), vec![
      "number[] ".to_owned(),
      " null".to_owned()
    ]);
    assert_eq!(
      split_top_level_union("Map<string, number[]> | string"),
      vec!["Map<string, number[]> ".to_owned(), " string".to_owned()]
    );
    assert_eq!(bare_type_name("Nums"), Some("Nums".to_owned()));
    assert_eq!(bare_type_name("Ns.Nums"), Some("Ns.Nums".to_owned()));
    assert_eq!(bare_type_name("Nums<number>"), Some("Nums".to_owned()));
    assert_eq!(bare_type_name("number[]"), None);
    assert_eq!(bare_type_name("string | null"), None);
  }
}
