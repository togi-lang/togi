use std::{fmt::Write as _, path::Path};

use rustc_hash::{FxHashMap, FxHashSet};
use togi_db::{Db, Diagnostic, Package, SourceFile};
use togi_hir::{Item, ItemId};
use togi_syntax::TextRange;

use super::{
  BodyCtx,
  InteractionKind,
  ModuleChecker,
  map::{map_diagnostics, togi_fn_params},
  paths::{absolutize, nearest_node_modules_root},
};
use crate::shadow::{CollectionOrigin, ShadowCheckRequest, check_shadow_ts};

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
    let fn_params = togi_fn_params(db, package, file, &tree, &file_path);
    Self {
      db,
      package,
      file,
      file_path,
      tree,
      project_root: absolute,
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
      closure_depth: 0,
    }
  }

  pub(super) fn run(&mut self) -> Vec<Diagnostic> {
    self.build_contexts();
    self.collect_interactions();
    // Fast path: no extern interaction anywhere in the module, so
    // tsrs is never invoked (an unused import cannot hurt either).
    if self.interactions.is_empty() {
      return Vec::new();
    }
    self.process_imports();
    self.process_foreign_siblings();
    self.assign_local_type_names();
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
    for name in &self.any_locals {
      let _ = writeln!(shadow, "declare const {name}: any;");
    }
    for line in &local_decls {
      shadow.push_str(line);
      shadow.push('\n');
    }
    for (index, interaction) in self.interactions.iter().enumerate() {
      let (block, block_spans) = self.emit_interaction(interaction, index);
      let offset = shadow.len();
      for (start, end, range) in block_spans {
        spans.push((offset + start, offset + end, range));
      }
      shadow.push_str(&block);
    }
    // ADR-0024 projection probes: one top-level const per
    // candidate, types read back after the shadow run. Spans are
    // not recorded (see `emit_probe`).
    let mut probe_names: Vec<String> = Vec::new();
    let mut probe_origins: Vec<CollectionOrigin> = Vec::new();
    // Audit #54: detached-boundary probes (see `emit_boundary`),
    // read back to spot return-only generics left uninferred.
    for (index, interaction) in self.interactions.iter().enumerate() {
      if matches!(interaction.kind, InteractionKind::Boundary { .. }) {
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
    let result = check_shadow_ts(&ShadowCheckRequest {
      project_root: &self.effective_root,
      virtual_file_name,
      source: &shadow,
      probes: &probe_names,
      probe_origins: &probe_origins,
      sibling_files: &sibling_refs,
    });
    let mut diagnostics = map_diagnostics(&result.diagnostics, &spans);
    diagnostics.extend(self.projection_diagnostics(&result.probe_types));
    diagnostics.extend(self.boundary_probe_diagnostics(&result.probe_types));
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
        body: with.body,
        source_map: with.source_map,
        types,
        resolved: resolved.exprs.into_iter().collect(),
        write_roots: resolved.write_roots,
        declared_names,
        top_level: matches!(
          self.tree.items.get(item_id.index()),
          Some(Item::TopLevel(_))
        ),
      });
    }
  }
}
