use std::{fmt::Write as _, path::Path};

use rustc_hash::{FxHashMap, FxHashSet};
use togi_db::{Db, Diagnostic, Package, SourceFile};
use togi_hir::{Item, ItemId};
use togi_syntax::TextRange;

use super::{
  Block,
  BodyCtx,
  InteractionKind,
  ModuleChecker,
  inflow::InflowSite,
  map::{map_diagnostics, togi_fn_params},
  paths::{absolutize, nearest_node_modules_root},
};
use crate::shadow::{
  CollectionOrigin,
  Inflow,
  InflowAt,
  Outflow,
  ShadowCheckRequest,
  ShadowDiagnostic,
  check_shadow_inflows,
};

/// One built shadow text with its block ranges, probe names and
/// diagnostic spans (see `emit_shadow`).
type ShadowBuild = (
  String,
  Vec<(std::ops::Range<usize>, Block)>,
  Vec<String>,
  Vec<CollectionOrigin>,
  Vec<(usize, usize, TextRange)>,
);

impl<'a> ModuleChecker<'a> {
  pub(super) fn new(
    db: &'a dyn Db,
    package: Package,
    file: SourceFile,
    project_root: &Path,
  ) -> Self {
    let tree = togi_hir::module_item_tree(db, file);
    let file_path = file.path(db).to_owned();
    let mut imported_locals: FxHashSet<String> = FxHashSet::default();
    for item in &tree.items {
      if let Item::Import(item) = item
        && let Some(source) = &item.source
        && !togi_hir::is_togi_specifier(source)
      {
        for binding in &item.bindings {
          imported_locals.insert(binding.local.clone());
        }
      }
    }
    let absolute = absolutize(project_root);
    let effective_root = nearest_node_modules_root(&absolute);
    let containing_file = absolute.join(&file_path);
    let resolver = oxc_resolver::Resolver::new(oxc_resolver::ResolveOptions {
      condition_names: vec!["import".to_owned(), "default".to_owned()],
      ..oxc_resolver::ResolveOptions::default()
    });
    let fn_params = togi_fn_params(db, package, file, tree, &file_path);
    Self {
      db,
      package,
      file,
      file_path,
      tree,
      effective_root,
      containing_file,
      resolver,
      imported_locals,
      module_value_names: FxHashSet::default(),
      local_type_names: FxHashMap::default(),
      foreign_type_names: FxHashMap::default(),
      import_lines: Vec::new(),
      import_line_ranges: Vec::new(),
      any_locals: Vec::new(),
      siblings: Vec::new(),
      contexts: Vec::new(),
      interactions: Vec::new(),
      projection_candidates: Vec::new(),
      projection_seen: FxHashSet::default(),
      fn_params,
      branded: false,
      suppress_brand: std::cell::Cell::new(false),
      closure_depth: 0,
      outflow_candidates: Vec::new(),
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one pipeline: collect, first shadow check, branded second pass, diagnostic assembly"
  )]
  pub(super) fn run(&mut self) -> Vec<Diagnostic> {
    self.build_contexts();
    self.collect_interactions();
    self.compute_outflow_candidates();
    // Fast path: no extern interaction anywhere in the module, so
    // tsrs is never invoked (an unused import cannot hurt either).
    if self.interactions.is_empty() {
      return Vec::new();
    }
    self.process_imports();
    self.process_foreign_siblings();
    self.assign_local_type_names();
    let (shadow, blocks, probe_names, probe_origins, spans) = self.emit_shadow();
    let sibling_refs: Vec<(&str, &str)> = self
      .siblings
      .iter()
      .map(|(name, text)| (name.as_str(), text.as_str()))
      .collect();
    let has_jsx = self
      .interactions
      .iter()
      .any(|interaction| matches!(interaction.kind, InteractionKind::Jsx(_)));
    let virtual_file_name = if has_jsx
      || Path::new(&self.file_path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tgx"))
    {
      "__togi_shadow__.tsx"
    } else {
      "__togi_shadow__.ts"
    };
    let boundaries = self.boundary_inflows(&blocks);
    let (sites, inflows): (Vec<InflowSite<'_>>, Vec<Inflow>) = boundaries.into_iter().unzip();
    let (result, mut faults, _) = check_shadow_inflows(
      &ShadowCheckRequest {
        project_root: &self.effective_root,
        virtual_file_name,
        source: &shadow,
        probes: &probe_names,
        probe_origins: &probe_origins,
        sibling_files: &sibling_refs,
      },
      &inflows,
      &[],
      &|ty| self.declared_members(ty),
      false,
    );
    // C3 second opinion: only a boundary the first pass would
    // reject as a plain `number` pays for a second TypeScript
    // check, over the branded shadow where togi `Int` is the
    // branded alias. Clean modules run exactly one check.
    let retry: Vec<usize> = faults
      .iter()
      .enumerate()
      .filter(|(_, fault)| matches!(fault, Some((crate::shadow::InflowFault::NotInt, _))))
      .map(|(index, _)| index)
      .collect();
    // Outflow: the same branded pass also judges candidate call
    // arguments (see `outflow`); a module with neither pays once.
    let mut outflow_diagnostics: Vec<(TextRange, Diagnostic)> = Vec::new();
    if !retry.is_empty() || !self.outflow_candidates.is_empty() {
      self.branded = true;
      let (shadow2, blocks2, probe_names2, probe_origins2, _) = self.emit_shadow();
      self.branded = false;
      let boundaries2 = self.boundary_inflows(&blocks2);
      let inflows2: Vec<Inflow> = boundaries2.into_iter().map(|(_, inflow)| inflow).collect();
      let owned: Vec<Inflow> = retry.iter().map(|&index| inflows2[index].clone()).collect();
      let shadow_ranges = |togi_range: TextRange| -> Vec<(usize, usize)> {
        blocks2
          .iter()
          .flat_map(|(range, block)| {
            block
              .spans
              .iter()
              .filter(|&&(_, _, span_range)| span_range == togi_range)
              .map(move |&(start, end, _)| (range.start + start, range.start + end))
          })
          .collect()
      };
      let mut outflows: Vec<Outflow> = Vec::new();
      let mut outflow_args: Vec<(TextRange, bool)> = Vec::new();
      for candidate in &self.outflow_candidates {
        let ctx = &self.contexts[candidate.ctx];
        let call_ranges = shadow_ranges(ctx.range(candidate.call));
        let arg_ranges = shadow_ranges(ctx.range(candidate.arg));
        if call_ranges.is_empty() || arg_ranges.is_empty() {
          continue;
        }
        outflows.push(Outflow {
          call_at: InflowAt::Expression(call_ranges),
          arg_at: InflowAt::Expression(arg_ranges),
          position: candidate.position,
        });
        outflow_args.push((ctx.range(candidate.arg), candidate.togi_number));
      }
      let (_, branded_faults, outflow_faults) = check_shadow_inflows(
        &ShadowCheckRequest {
          project_root: &self.effective_root,
          virtual_file_name,
          source: &shadow2,
          probes: &probe_names2,
          probe_origins: &probe_origins2,
          sibling_files: &sibling_refs,
        },
        &owned,
        &outflows,
        &|ty| self.declared_members(ty),
        true,
      );
      for (&index, fault) in retry.iter().zip(branded_faults.iter()) {
        if fault.is_none() {
          faults[index] = None;
        }
      }
      for ((range, togi_number), fault) in outflow_args.iter().zip(outflow_faults.iter()) {
        if *fault {
          // A togi `Number` value is named as such; a value that
          // came from JavaScript is a TypeScript `number`.
          let message = if *togi_number {
            "this value is a togi `Number`, which may have a fraction: it cannot \
             be passed to an `Int` parameter. Pass an `Int`, round it with \
             `Math.floor(...)`, or check it with `Int::from(n)`"
          } else {
            "this value is a TypeScript `number`, which may have a fraction: it cannot \
             be passed to an `Int` parameter. Pass an `Int`, round it with \
             `Math.floor(...)`, or check it with `Int::from(n)`"
          };
          outflow_diagnostics.push((
            *range,
            Diagnostic::new(super::EXTERN_TYPE_ERROR_CODE, message.to_owned(), *range),
          ));
        }
      }
    }
    // TS7006 ("parameter implicitly has an `any` type") is
    // suppressed for unannotated parameters in direct `Extern`
    // callback slots (or typed exactly `Extern`): when the callee
    // package or JSX types are absent/untyped, shadow TS has no
    // contextual type for them, so the finding would force users
    // to write fake annotations on parameters that are really
    // typed by JavaScript. The parameter stays bare in the shadow
    // program, so when real `.d.ts` types ARE installed TS still
    // contextually types it and reports real errors inside the
    // callback; only this implicit-`any` finding is dropped, and
    // only for such params.
    let extern_param_ranges = self.extern_closure_param_ranges();
    let shadow_diagnostics: Vec<ShadowDiagnostic> = result
      .diagnostics
      .iter()
      .filter(|diagnostic| {
        diagnostic.code != 7006
          || !super::map::mapped_range(diagnostic.start, diagnostic.end, &spans).is_some_and(
            |range| {
              extern_param_ranges.contains(&(u32::from(range.start()), u32::from(range.end())))
            },
          )
      })
      .cloned()
      .collect();
    let mut diagnostics = map_diagnostics(&shadow_diagnostics, &spans);
    // An outflow fault already reported by the first pass at the
    // same argument is not reported twice.
    let reported: FxHashSet<(u32, u32)> = diagnostics
      .iter()
      .filter_map(togi_db::Diagnostic::range)
      .map(|range| (u32::from(range.start()), u32::from(range.end())))
      .collect();
    diagnostics.extend(
      outflow_diagnostics
        .into_iter()
        .filter(|(range, _)| {
          !reported.contains(&(u32::from(range.start()), u32::from(range.end())))
        })
        .map(|(_, diagnostic)| diagnostic),
    );
    diagnostics.extend(self.projection_diagnostics(&result.probe_types));
    diagnostics.extend(self.boundary_probe_diagnostics(&result.probe_types));
    let untyped = self.untyped_imports(&result.diagnostics);
    diagnostics.extend(self.inflow_diagnostics(&sites, &faults, &result.diagnostics, &untyped));
    // The same finding can be produced by two interactions over
    // one value (a detached boundary and the enclosing sequence's
    // annotated binding): collapse identical span+message
    // duplicates, keeping the first.
    let mut seen: FxHashSet<(u32, u32, String)> = FxHashSet::default();
    diagnostics.retain(|diagnostic| {
      let (start, end) = diagnostic.range().map_or((0, 0), |range| {
        (u32::from(range.start()), u32::from(range.end()))
      });
      seen.insert((start, end, diagnostic.message().to_owned()))
    });
    diagnostics
  }

  /// Builds the shadow source for the current `branded` mode:
  /// the branded pass writes `Int` as `__TogiInt` (declared here)
  /// and casts untainted `Int` sub-expressions to it, so the
  /// checker's own inference carries integrality through
  /// generics, callbacks and collections.
  pub(super) fn emit_shadow(&self) -> ShadowBuild {
    let local_decls = self.local_type_declarations();
    let mut shadow = String::new();
    let mut spans: Vec<(usize, usize, TextRange)> = Vec::new();
    for (line, range) in self.import_lines.iter().zip(self.import_line_ranges.iter()) {
      if let Some(range) = range {
        spans.push((shadow.len(), shadow.len() + line.len(), *range));
      }
      shadow.push_str(line);
      shadow.push('\n');
    }
    if self.branded {
      shadow.push_str("type __TogiInt = number & { readonly __togi_int_brand: true };\n");
    }
    for name in &self.any_locals {
      let shadow_name = togi_hir::js_binding_base(name);
      let _ = writeln!(shadow, "declare const {shadow_name}: any;");
    }
    // Runtime globals with no bundled TS lib (`Bun`, `Deno`): when
    // `@types/bun`/`@types/deno` is not installed (or not loaded by
    // the effective tsconfig), shadow TS would fail a bare
    // `Bun.file(...)` with TS2868/TS2304 even though togi accepts
    // it via `JS_GLOBALS`. Declare a fallback `any` — only when
    // the real types will not load, so an installed `@types/bun`
    // is never shadowed and still checked.
    for (global, type_name) in [("Bun", "bun"), ("Deno", "deno")] {
      if self.references_free_global(global)
        && !self.any_locals.iter().any(|name| name == global)
        && !crate::shadow::ambient_types_will_load(&self.effective_root, type_name)
      {
        let _ = writeln!(shadow, "declare const {global}: any;");
      }
    }
    for line in &local_decls {
      shadow.push_str(line);
      shadow.push('\n');
    }
    let mut blocks: Vec<(std::ops::Range<usize>, Block)> = Vec::new();
    for (index, interaction) in self.interactions.iter().enumerate() {
      let block = self.emit_interaction(interaction, index);
      let offset = shadow.len();
      for &(start, end, range) in &block.spans {
        spans.push((offset + start, offset + end, range));
      }
      shadow.push_str(&block.text);
      blocks.push((offset .. shadow.len(), block));
    }
    let mut probe_names: Vec<String> = Vec::new();
    let mut probe_origins: Vec<CollectionOrigin> = Vec::new();
    for (index, interaction) in self.interactions.iter().enumerate() {
      if matches!(interaction.kind, InteractionKind::Boundary {
        compound: false,
        ..
      }) {
        probe_names.push(format!("__togi_bprobe_{index}"));
        probe_origins.push(CollectionOrigin::Fresh);
      }
    }
    for (index, candidate) in self.projection_candidates.iter().enumerate() {
      let probe_name = format!("__togi_probe_{index}");
      shadow.push_str(&self.emit_probe(candidate, &probe_name));
      probe_names.push(probe_name);
      probe_origins.push(self.effective_origin(candidate));
    }
    shadow.push_str("export {};\n");
    (shadow, blocks, probe_names, probe_origins, spans)
  }

  /// Whether any body references `name` as a bare (undeclared,
  /// unimported) JS global value.
  fn references_free_global(&self, name: &str) -> bool {
    if self.imported_locals.contains(name) || self.module_value_names.contains(name) {
      return false;
    }
    self.contexts.iter().any(|ctx| {
      !ctx.declared_names.contains(name)
        && ctx.body.exprs.iter().any(|expr| match expr {
          togi_hir::Expr::Name(value) => value == name,
          togi_hir::Expr::Path(segments) => segments.len() == 1 && segments[0] == name,
          _ => false,
        })
    })
  }

  /// The local names of imports whose line in the shadow file has an
  /// error, so that their type is unknown and shows up as `any`.
  fn untyped_imports(&self, diagnostics: &[ShadowDiagnostic]) -> FxHashSet<String> {
    let mut untyped: FxHashSet<String> = self.any_locals.iter().cloned().collect();
    let mut start = 0_usize;
    for (line, range) in self.import_lines.iter().zip(&self.import_line_ranges) {
      let end = start + line.len();
      let failed = diagnostics
        .iter()
        .any(|diagnostic| (start .. end).contains(&diagnostic.start));
      if failed && let Some(range) = range {
        untyped.extend(self.locals_imported_at(*range));
      }
      start = end + 1;
    }
    untyped
  }

  /// Collects the closure at `id` (descending through record/array
  /// literals, transparent wrappers, and `if`/`block` branches —
  /// matching inference, whose extern-arg depth spans them — only)
  /// into `out`.
  fn collect_extern_slot(
    ctx: &BodyCtx,
    id: togi_hir::ExprId,
    out: &mut FxHashSet<togi_hir::ExprId>,
    depth: usize,
  ) {
    if depth > 32 {
      return;
    }
    match ctx.body.exprs.get(id.index()) {
      Some(togi_hir::Expr::Closure { .. }) => {
        out.insert(id);
      },
      Some(togi_hir::Expr::Record { fields }) =>
        for field in fields {
          match field {
            togi_hir::RecordField::Field { value, .. } => {
              Self::collect_extern_slot(ctx, *value, out, depth + 1);
            },
            togi_hir::RecordField::Spread(base) => {
              Self::collect_extern_slot(ctx, *base, out, depth + 1);
            },
          }
        },
      Some(togi_hir::Expr::Array(elems) | togi_hir::Expr::Tuple(elems)) =>
        for elem in elems {
          Self::collect_extern_slot(ctx, *elem, out, depth + 1);
        },
      Some(togi_hir::Expr::Spread(inner) | togi_hir::Expr::Unsafe(inner)) => {
        Self::collect_extern_slot(ctx, *inner, out, depth + 1);
      },
      Some(togi_hir::Expr::If {
        then_branch,
        else_branch,
        ..
      }) => {
        Self::collect_extern_slot(ctx, *then_branch, out, depth + 1);
        if let Some(else_branch) = else_branch {
          Self::collect_extern_slot(ctx, *else_branch, out, depth + 1);
        }
      },
      Some(togi_hir::Expr::Block {
        tail: Some(tail), ..
      }) => {
        Self::collect_extern_slot(ctx, *tail, out, depth + 1);
      },
      _ => {},
    }
  }

  /// Whether `callee` is the native JS `Map`/`Set` global (mirroring
  /// `togi_types`' `global_collection`): its argument is a
  /// collection, not a callback, so `new Map(...)`/`new Set(...)`
  /// args are never extern callback slots. A togi binding named
  /// `Map`/`Set` (a resolved constructor/method) is not the global.
  fn is_native_global_collection(ctx: &BodyCtx, callee: togi_hir::ExprId) -> bool {
    match ctx.body.exprs.get(callee.index()) {
      Some(togi_hir::Expr::Name(name)) if name == "Map" || name == "Set" =>
        ctx.expr_type(callee).is_some_and(|ty| ty.is_extern())
          && !matches!(
            ctx.resolved.get(&callee),
            Some(togi_hir::ResolvedExpr::Constructor(_) | togi_hir::ResolvedExpr::Method(_))
          ),
      _ => false,
    }
  }

  /// The closures in `ctx` sitting in a direct `Extern` callback
  /// slot: arguments of `Extern`-typed calls/`new`s, attribute
  /// values on intrinsic/`Extern` JSX tags (`key` excluded, as in
  /// inference), and direct closure children of an `Extern` JSX
  /// component tag (a render prop, mirroring inference's
  /// `infer_extern_arg` on such children).
  fn extern_slot_closures(ctx: &BodyCtx) -> FxHashSet<togi_hir::ExprId> {
    let mut slot_closures: FxHashSet<togi_hir::ExprId> = FxHashSet::default();
    for expr in &ctx.body.exprs {
      match expr {
        togi_hir::Expr::Call { callee, args, .. }
          if ctx.expr_type(*callee).is_some_and(|ty| ty.is_extern()) =>
          for arg in args {
            Self::collect_extern_slot(
              ctx,
              super::await_::call_arg_value(arg),
              &mut slot_closures,
              0,
            );
          },
        togi_hir::Expr::New { callee, args }
          if ctx.expr_type(*callee).is_some_and(|ty| ty.is_extern())
            && !Self::is_native_global_collection(ctx, *callee) =>
          for arg in args {
            Self::collect_extern_slot(ctx, *arg, &mut slot_closures, 0);
          },
        togi_hir::Expr::Jsx {
          tag,
          attributes,
          children,
        } => {
          let is_component = matches!(tag, togi_hir::JsxTag::Component(_));
          let extern_tag = match tag {
            togi_hir::JsxTag::Intrinsic(_) => true,
            togi_hir::JsxTag::Component(tag_expr) =>
              ctx.expr_type(*tag_expr).is_some_and(|ty| ty.is_extern()),
            togi_hir::JsxTag::Fragment => false,
          };
          if extern_tag {
            // A direct closure child of an `Extern` component is a
            // render-prop callback slot (`<For each={xs}>{n => …}</For>`);
            // intrinsic/fragment children and togi components keep
            // normal inference (see `togi_types`).
            if is_component {
              for child in children {
                if matches!(
                  ctx.body.exprs.get(child.index()),
                  Some(togi_hir::Expr::Closure { .. })
                ) {
                  Self::collect_extern_slot(ctx, *child, &mut slot_closures, 0);
                }
              }
            }
            for attribute in attributes {
              match attribute {
                togi_hir::JsxAttribute::Spread(value) => {
                  Self::collect_extern_slot(ctx, *value, &mut slot_closures, 0);
                },
                togi_hir::JsxAttribute::Field { key, value } if key != "key" => {
                  Self::collect_extern_slot(ctx, *value, &mut slot_closures, 0);
                },
                togi_hir::JsxAttribute::Field { .. } => {},
              }
            }
          }
        },
        _ => {},
      }
    }
    slot_closures
  }

  /// Togi ranges of unannotated closure parameters that sit in a
  /// direct `Extern` callback slot (Round 4): a direct argument of
  /// an `Extern`-typed call/`new`, a direct field/element of a
  /// record/array literal passed as one, an attribute value on
  /// an intrinsic/`Extern` JSX tag, or a direct closure child of
  /// an `Extern` JSX component — or whose inferred (pruned)
  /// type is exactly `Extern` (the still-unsolved parameter Round 4
  /// binds to `Extern`; a body-pinned one like zustand's `set` has a
  /// function type instead, which the slot check covers). A TS7006
  /// landing on one of these ranges is suppressed (see `run`);
  /// annotated params and ordinary togi closures (a concrete togi
  /// callee, a local component's props) are never in this set.
  fn extern_closure_param_ranges(&self) -> FxHashSet<(u32, u32)> {
    let mut ranges = FxHashSet::default();
    for ctx in &self.contexts {
      let slot_closures = Self::extern_slot_closures(ctx);
      for (position, expr) in ctx.body.exprs.iter().enumerate() {
        let togi_hir::Expr::Closure { params, .. } = expr else {
          continue;
        };
        let id = togi_hir::ExprId(u32::try_from(position).unwrap_or(u32::MAX));
        let tys = match ctx.types.expr_type(id).map(|ty| ty.data().clone()) {
          Some(togi_types::TypeData::Function { params: tys, .. }) => tys,
          _ => Vec::new(),
        };
        let Some(param_ranges) = ctx.source_map.closure_param_ranges.get(position) else {
          continue;
        };
        let in_slot = slot_closures.contains(&id);
        for (index, param) in params.iter().enumerate() {
          if param.ty.is_none()
            && param.pattern.is_none()
            && (in_slot
              || tys
                .get(index)
                .is_some_and(|ty| matches!(ty.data(), togi_types::TypeData::Extern)))
            && let Some(range) = param_ranges.get(index)
          {
            ranges.insert((u32::from(range.start()), u32::from(range.end())));
          }
        }
      }
    }
    ranges
  }

  /// Lowers and infers every body item of the module, once.
  pub(super) fn build_contexts(&mut self) {
    let items: Vec<ItemId> = self
      .tree
      .items
      .iter()
      .filter_map(|item| match item {
        Item::Function(_) | Item::TopLevel(_) | Item::ExportDefault(_) => Some(item.id()),
        _ => None,
      })
      .collect();
    for item in &self.tree.items {
      if let Item::Function(fn_item) = item {
        self.module_value_names.insert(fn_item.name.clone());
        self.module_value_names.insert(fn_item.js_name());
      }
    }
    for item_id in items {
      let with = togi_hir::function_body_with_source_map(self.db, self.file, item_id);
      let types = togi_types::infer_body(self.db, self.package, self.file, item_id);
      let resolved = togi_hir::resolve_body(self.db, self.package, self.file, item_id);
      // Mirror codegen (`set_resolved`): inference's chosen
      // constructor for a bare variant name several enums provide
      // (ADR-0023) replaces resolution's first (or absent) candidate.
      let mut resolved_exprs: rustc_hash::FxHashMap<togi_hir::ExprId, togi_hir::ResolvedExpr> =
        resolved.exprs.iter().cloned().collect();
      for (id, target) in &types.expr_ctors {
        resolved_exprs.insert(*id, togi_hir::ResolvedExpr::Constructor(target.clone()));
      }
      let mut declared_names: FxHashSet<String> = with
        .body
        .params
        .iter()
        .map(|param| param.name.clone())
        .collect();
      for binding in &types.bindings {
        declared_names.insert(binding.name.clone());
      }
      if matches!(
        self.tree.items.get(item_id.index()),
        Some(Item::TopLevel(_))
      ) {
        for binding in &types.bindings {
          self.module_value_names.insert(binding.name.clone());
        }
      }
      self.contexts.push(BodyCtx {
        item: item_id,
        body: with.body.clone(),
        source_map: with.source_map.clone(),
        types: types.clone(),
        resolved: resolved_exprs,
        write_roots: resolved.write_roots.clone(),
        declared_names,
        top_level: matches!(
          self.tree.items.get(item_id.index()),
          Some(Item::TopLevel(_))
        ),
      });
    }
  }
}
