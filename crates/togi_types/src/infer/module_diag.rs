use super::{
  BTreeMap,
  BTreeSet,
  Body,
  Db,
  Diagnostic,
  Expr,
  ExprId,
  HandlerClause,
  IfCondition,
  Item,
  ItemId,
  MISSING_EXPORT_CODE,
  Package,
  Pattern,
  PatternId,
  SourceFile,
  Statement,
  TextRange,
  UNRESOLVED_NAME_CODE,
  derive_codec_diagnostics,
  infer_body,
  infer_body_diagnostics,
  pattern_names,
  selectors::{SelectorValue, apply_selector, pattern_bind_selectors},
  signature_diagnostics,
};

/// Every type diagnostic of a module (signatures and bodies), in source
/// order.
#[salsa::tracked(returns(clone))]
pub fn module_type_diagnostics(db: &dyn Db, package: Package, file: SourceFile) -> Vec<Diagnostic> {
  let tree = togi_hir::module_item_tree(db, file);
  let mut diagnostics = Vec::new();
  for item in &tree.items {
    diagnostics.extend(signature_diagnostics(db, package, file, item.id()));
    diagnostics.extend(infer_body_diagnostics(db, package, file, item.id()));
  }
  diagnostics.extend(derive_codec_diagnostics(db, package, file, &tree));
  diagnostics.extend(entry_boundary_diagnostics(db, package, file, &tree));
  // Cascade reduction, as in `togi_hir::module_diagnostics`: a type
  // diagnostic inside an item whose parse failed repeats the syntax
  // error in other words — suppress it (the syntax diagnostic stands).
  let parsed = togi_db::parse(db, file);
  if !parsed.diagnostics().is_empty() {
    let with = togi_hir::module_item_tree_with_source_map(db, file);
    let syntax_ranges: Vec<TextRange> = parsed
      .diagnostics()
      .iter()
      .filter_map(Diagnostic::range)
      .collect();
    let overlaps = |a: TextRange, b: TextRange| a.start() <= b.end() && b.start() <= a.end();
    let suppressed: Vec<TextRange> = with
      .source_map
      .items
      .iter()
      .map(|item| item.range)
      .filter(|range| syntax_ranges.iter().any(|syntax| overlaps(*range, *syntax)))
      .collect();
    if !suppressed.is_empty() {
      diagnostics.retain(|diagnostic| {
        diagnostic.range().is_none_or(|range| {
          !suppressed
            .iter()
            .any(|suppressed| overlaps(range, *suppressed))
        })
      });
    }
  }
  sort_diagnostics(&mut diagnostics);
  diagnostics
}

/// ADR-0031 entry-module boundary for bare specifiers: when a bare
/// import resolves (through the named package's `package.json`
/// `exports`, or the importing package's own name) to a togi source
/// entry module, only that entry's expanded exports — its own
/// exports plus what its re-exports bring in — are public; importing
/// any other name (e.g. one defined in a non-entry sibling module
/// and not re-exported) is `togi/missing-export`. Built `.js`/`.d.ts`
/// entries and unmatched subpaths stay with their existing checks
/// (shadow type checking and `togi_hir`'s `exports` boundary).
/// A namespace import of such an entry is checked at its member
/// accesses instead: `aa.secret()` names entry export `secret`
/// exactly like a named import would, so a member the entry does
/// not export (ADR-0031's expanded set) is `togi/missing-export`
/// at the access. Namespace imports of external JS deps resolve
/// to no source entry (`None` above) and stay unchecked here.
/// Relative intra-package imports are unaffected:
/// an exported item is visible to every module of its package
/// (ADR-0031's first half).
/// The entry-export set a specifier is gated by: bare specifiers
/// resolve through the named package (ADR-0031 as before), and a
/// relative specifier that leaves the importing package into
/// another package's source tree is gated by that package's entry
/// (audit #57/B-1). Same-package relative imports return `None`.
fn entry_exports_for_specifier(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  source: &str,
) -> Option<BTreeSet<String>> {
  if crate::pkg_interface::split_bare(source).is_some() {
    crate::pkg_interface::bare_source_entry_exports(db, package, source)
  } else {
    crate::pkg_interface::relative_source_entry_exports(db, package, file, source)
  }
}

fn entry_boundary_diagnostics(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
) -> Vec<Diagnostic> {
  let mut cache: BTreeMap<String, Option<BTreeSet<String>>> = BTreeMap::new();
  let mut diagnostics = Vec::new();
  // Namespace aliases backed by a source entry: (local, source, exports).
  let mut namespaces: Vec<(String, String, BTreeSet<String>)> = Vec::new();
  let with = togi_hir::module_item_tree_with_source_map(db, file);
  for item in &tree.items {
    // Audit #57/B-2: `export { name } from 'pkg'` (bare or
    // relative into another package) is checked against the same
    // entry-export set as an import, at the specifier name.
    if let Item::ExportNamed(item) = item
      && let Some(source) = item.source.as_deref()
    {
      let exports = cache
        .entry(source.to_owned())
        .or_insert_with(|| entry_exports_for_specifier(db, package, file, source));
      if let Some(exports) = exports {
        let item_map = with.source_map.item(item.id);
        for (specifier, range) in item.specifiers.iter().zip(&item_map.specifiers) {
          if specifier.name == "*" || exports.contains(&specifier.name) {
            continue;
          }
          let message = format!(
            "module `{source}` does not export `{}` (only the exports of the \
             entry module named by its package.json `exports` are public)",
            specifier.name
          );
          diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, *range));
        }
      }
      continue;
    }
    let Item::Import(item) = item else {
      continue;
    };
    let Some(source) = item.source.as_deref() else {
      continue;
    };
    let exports = cache
      .entry(source.to_owned())
      .or_insert_with(|| entry_exports_for_specifier(db, package, file, source));
    let Some(exports) = exports else {
      continue;
    };
    let item_map = with.source_map.item(item.id);
    for (binding, range) in item.bindings.iter().zip(&item_map.imports) {
      if binding.kind == togi_hir::ImportBindingKind::Namespace {
        namespaces.push((binding.local.clone(), source.to_owned(), exports.clone()));
        continue;
      }
      if binding.imported == "*" || exports.contains(&binding.imported) {
        continue;
      }
      let message = if binding.imported == "default" {
        format!(
          "module `{source}` does not export a default value (only the exports of the \
           entry module named by its package.json `exports` are public)"
        )
      } else {
        format!(
          "module `{source}` does not export `{}` (only the exports of the entry module \
           named by its package.json `exports` are public)",
          binding.imported
        )
      };
      diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, *range));
    }
  }
  // Namespace members and their aliases: `aa.secret` / `aa::secret`
  // names entry export `secret`, and so does every spelling that
  // reaches the namespace through a binding derived from it — a
  // local or top-level alias (`let x = aa`, `let ss = aa` at module
  // level, assignment aliases, alias chains), checked at its member
  // accesses, and a destructured member (`let { secret } = aa`),
  // checked at the destructure against its origin field. A local
  // or module-level binding of the same name shadows the import
  // (as in `lookup`), so a name bound anywhere but by a deriving
  // write is skipped rather than risk a false positive.
  if !namespaces.is_empty() {
    namespace_alias_diagnostics(db, file, tree, &namespaces, &mut diagnostics);
  }
  diagnostics
}

/// The origin of a value deriving from a namespace import: the
/// whole namespace (an index into the namespaces table of
/// [`entry_boundary_diagnostics`]) or one exported member of it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NsOrigin {
  Namespace(usize),
  Member(usize, String),
}

/// One call argument's namespace origin, in call order: `named`
/// is the argument key for a named argument (`None` for a
/// positional one, which also covers spreads, flagged by `spread`
/// and carrying no usable per-parameter origin).
struct NsArgOrigin {
  named: Option<String>,
  origin: Option<NsOrigin>,
  spread: bool,
}

/// The origin a call with evaluated arguments `args` gives the
/// parameter at positional `index` (or named `param`): a named
/// argument for the parameter wins, else the positional argument
/// at that index; a spread or a missing argument carries none.
fn ns_arg_origin_for(args: &[NsArgOrigin], index: usize, param: &str) -> Option<NsOrigin> {
  if let Some(arg) = args.iter().find(|arg| arg.named.as_deref() == Some(param)) {
    return if arg.spread { None } else { arg.origin.clone() };
  }
  let positional = args.iter().filter(|arg| arg.named.is_none()).nth(index)?;
  if positional.spread {
    None
  } else {
    positional.origin.clone()
  }
}

/// The origin a pattern-bound name carries from source origin
/// `origin` through its `selectors`: every alternative must
/// agree, as in `ns_write_origins`.
fn ns_selector_agree_origin(
  origin: Option<&NsOrigin>,
  selectors: &[Vec<Option<String>>],
) -> Option<NsOrigin> {
  let mut candidates: Vec<Option<NsOrigin>> = selectors
    .iter()
    .map(|selector| origin.and_then(|origin| apply_selector(origin.clone(), selector)))
    .collect();
  if !candidates.is_empty()
    && candidates
      .iter()
      .all(|candidate| candidate == &candidates[0])
  {
    candidates.remove(0)
  } else {
    None
  }
}

/// The seeded origins of a traced callee's parameters (defined in
/// `body`) when called with arguments `args`: each parameter by
/// position/name, pattern-bound names through their selectors;
/// parameters no argument reaches carry none. A name present in
/// the map (even with `None`) shadows the caller's resolver.
fn ns_seed_params(
  body: &Body,
  params: &[togi_hir::Param],
  args: &[NsArgOrigin],
) -> BTreeMap<String, Option<NsOrigin>> {
  let mut seeded = BTreeMap::new();
  for (index, param) in params.iter().enumerate() {
    let arg = ns_arg_origin_for(args, index, &param.name);
    match param.pattern {
      Some(pattern) => {
        // The synthetic `$paramN` carries the whole argument origin:
        // the destructure replay at the top of the body
        // (`let <pattern> = $paramN`) re-derives each bound name's
        // origin from it, so seeding `None` here would clobber the
        // caller-arg origin seeded for the bound names.
        seeded.insert(param.name.clone(), arg.clone());
        for (bound, selectors) in pattern_bind_selectors(body, pattern, &|_, _| false) {
          seeded.insert(bound, ns_selector_agree_origin(arg.as_ref(), &selectors));
        }
      },
      None => {
        seeded.insert(param.name.clone(), arg);
      },
    }
  }
  seeded
}

/// A resolver over another resolver with seeded parameter
/// origins substituted first (see `ns_seeded_resolve`).
type NsSeededResolver<'a> = Box<dyn Fn(&str) -> Option<NsOrigin> + 'a>;

/// A resolver over `resolve` with the seeded parameter origins
/// substituted first: a seeded name resolves to its caller's
/// argument origin, every other name to `resolve`.
fn ns_seeded_resolve(
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  seeded: BTreeMap<String, Option<NsOrigin>>,
) -> NsSeededResolver<'_> {
  Box::new(move |name| seeded.get(name).map_or_else(|| resolve(name), Clone::clone))
}

/// A resolver over `resolve` with `layers` (innermost first)
/// substituted before it.
fn ns_layered_resolve(
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: Vec<BTreeMap<String, Option<NsOrigin>>>,
) -> NsSeededResolver<'_> {
  Box::new(move |name| {
    for layer in &layers {
      if let Some(origin) = layer.get(name) {
        return origin.clone();
      }
    }
    resolve(name)
  })
}

/// A closure value resolved for namespace-origin tracing: its
/// defining body, parameters, body expression, captured env
/// layers (innermost first), and whether free names resolve
/// against the module seeds rather than the caller's resolver
/// (a module-level binding's closure).
struct NsClosure {
  body: Body,
  params: Vec<togi_hir::Param>,
  inner: ExprId,
  layers: Vec<BTreeMap<String, Option<NsOrigin>>>,
  module_seeds: bool,
}

/// The traced origins of one call's `args` under `resolve`.
fn ns_eval_args(
  body: &Body,
  args: &[togi_hir::CallArg],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  depth: usize,
  ctx: Option<&NsCallCtx<'_>>,
) -> Vec<NsArgOrigin> {
  args
    .iter()
    .map(|arg| {
      let (named, id, spread) = match arg {
        togi_hir::CallArg::Positional(id) => (None, *id, false),
        togi_hir::CallArg::Named { key, value } => (Some(key.clone()), *value, false),
        togi_hir::CallArg::Spread(id) => (None, *id, true),
      };
      NsArgOrigin {
        named,
        origin: ns_origin_of_value(body, id, resolve, depth, ctx),
        spread,
      }
    })
    .collect()
}

/// Context for tracing a call result's origin through a
/// same-module function declaration: the module's `fn` items by
/// name, and the seed origins (namespace roots plus module-level
/// aliases) a traced callee body resolves its free names against.
struct NsCallCtx<'a> {
  db: &'a dyn Db,
  file: SourceFile,
  fns: BTreeMap<String, ItemId>,
  seeds: &'a BTreeMap<String, NsOrigin>,
}

/// One binding write in a body: a pattern bind from `init`, or a
/// plain-name assignment of `init` (`compound` for `+=` and kin,
/// which never preserve an origin wholesale).
#[derive(Clone)]
struct NsWrite {
  pattern: Option<PatternId>,
  init: ExprId,
  assign: Option<String>,
  compound: bool,
}

/// The per-item scan: module-level aliases first, then each body's
/// local writes to a fixed point, diagnosing destructured members
/// against their origin field and member accesses through
/// namespace-valued bindings against the entry exports.
#[allow(
  clippy::too_many_lines,
  reason = "module-level fixed point plus the per-item scans in one pass"
)]
fn namespace_alias_diagnostics(
  db: &dyn Db,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
  namespaces: &[(String, String, BTreeSet<String>)],
  diagnostics: &mut Vec<Diagnostic>,
) {
  let module_bound = module_bound_names(db, file, tree);
  let fns: BTreeMap<String, ItemId> = tree
    .items
    .iter()
    .filter_map(|item| match item {
      Item::Function(fn_item) if !fn_item.is_method() => Some((fn_item.name.clone(), fn_item.id)),
      _ => None,
    })
    .collect();
  // Namespace roots no module-level binding shadows.
  let root_origins: BTreeMap<String, NsOrigin> = namespaces
    .iter()
    .enumerate()
    .filter(|(_, (local, _, _))| !module_bound.contains(local))
    .map(|(index, (local, _, _))| (local.clone(), NsOrigin::Namespace(index)))
    .collect();
  // Module-level aliases: the outer `let`s of top-level items plus
  // plain-name assignments anywhere in top-level bodies (writes to
  // module bindings), resolved to a fixed point over the module.
  let module_aliases: BTreeMap<String, NsOrigin> = {
    let bodies: Vec<Body> = tree
      .items
      .iter()
      .filter_map(|item| match item {
        Item::TopLevel(top) => Some(togi_hir::function_body(db, file, top.id)),
        _ => None,
      })
      .collect();
    let mut writes: Vec<(&Body, NsWrite)> = Vec::new();
    for body in &bodies {
      for stmt in &body.statements {
        if let Statement::Let { pattern, init, .. } = stmt {
          writes.push((body, NsWrite {
            pattern: Some(*pattern),
            init: *init,
            assign: None,
            compound: false,
          }));
        }
      }
      for write in collect_ns_writes(body) {
        if write.assign.is_some() {
          writes.push((body, write));
        }
      }
    }
    let mut written: BTreeSet<String> = BTreeSet::new();
    for (body, write) in &writes {
      if let Some(name) = &write.assign {
        written.insert(name.clone());
      }
      if let Some(pattern) = write.pattern {
        written.extend(pattern_names(body, pattern));
      }
    }
    let fp_writes: Vec<(&Body, &NsWrite)> =
      writes.iter().map(|(body, write)| (*body, write)).collect();
    let module_ctx = NsCallCtx {
      db,
      file,
      fns: fns.clone(),
      seeds: &root_origins,
    };
    ns_fixed_point(
      &fp_writes,
      &|name: &str, candidate: &BTreeMap<String, NsOrigin>| {
        if written.contains(name) {
          candidate.get(name).cloned()
        } else if module_bound.contains(name) {
          None
        } else {
          root_origins.get(name).cloned()
        }
      },
      Some(&module_ctx),
      0,
    )
  };
  let mut seeds: BTreeMap<String, NsOrigin> = root_origins;
  seeds.extend(module_aliases);
  for item in &tree.items {
    let item_id = match item {
      Item::Function(item) => item.id,
      Item::TopLevel(item) => item.id,
      Item::ExportDefault(item) => item.id,
      _ => continue,
    };
    let with_body = togi_hir::function_body_with_source_map(db, file, item_id);
    let body = &with_body.body;
    let writes = collect_ns_writes(body);
    let bound_all = body_bound_names(body);
    let pattern_bound: BTreeSet<String> = writes
      .iter()
      .filter_map(|write| write.pattern)
      .flat_map(|pattern| pattern_names(body, pattern))
      .collect();
    // Names bound anywhere but by a pattern write (parameters,
    // match/for/closure binds) shadow every derivation.
    let shadow_excluded: BTreeSet<String> = param_bound_names(body)
      .into_iter()
      .chain(
        bound_all
          .iter()
          .filter(|name| !pattern_bound.contains(*name))
          .cloned(),
      )
      .collect();
    let local_written: BTreeSet<String> = pattern_bound
      .iter()
      .cloned()
      .chain(writes.iter().filter_map(|write| write.assign.clone()))
      .collect();
    let fp_writes: Vec<(&Body, &NsWrite)> = writes.iter().map(|write| (body, write)).collect();
    let call_ctx = NsCallCtx {
      db,
      file,
      fns: fns.clone(),
      seeds: &seeds,
    };
    let candidate = ns_fixed_point(
      &fp_writes,
      &|name: &str, cand: &BTreeMap<String, NsOrigin>| {
        if shadow_excluded.contains(name) {
          None
        } else if local_written.contains(name) {
          cand.get(name).cloned()
        } else {
          seeds.get(name).cloned()
        }
      },
      Some(&call_ctx),
      0,
    );
    let mut visible: BTreeMap<String, NsOrigin> = seeds
      .iter()
      .filter(|(name, _)| !local_written.contains(*name) && !shadow_excluded.contains(*name))
      .map(|(name, origin)| (name.clone(), origin.clone()))
      .collect();
    visible.extend(
      candidate
        .iter()
        .map(|(name, origin)| (name.clone(), origin.clone())),
    );
    let resolve_final = |name: &str| {
      if shadow_excluded.contains(name) {
        None
      } else if local_written.contains(name) {
        candidate.get(name).cloned()
      } else {
        seeds.get(name).cloned()
      }
    };
    // Destructured members check their origin field at the pattern.
    let mut seen: BTreeSet<(usize, String)> = BTreeSet::new();
    for write in &writes {
      let Some(pattern) = write.pattern else {
        continue;
      };
      let Some(NsOrigin::Namespace(index)) =
        ns_origin_of_value(body, write.init, &resolve_final, 0, Some(&call_ctx))
      else {
        continue;
      };
      let (source, exports) = (&namespaces[index].1, &namespaces[index].2);
      for (_name, selectors) in pattern_bind_selectors(body, pattern, &|_, _| false) {
        for selector in &selectors {
          let Some(Some(field)) = selector.first() else {
            continue;
          };
          if exports.contains(field) || !seen.insert((pattern.index(), field.clone())) {
            continue;
          }
          let Some(range) = with_body
            .source_map
            .pattern_ranges
            .get(pattern.index())
            .copied()
            .or_else(|| {
              with_body
                .source_map
                .expr_ranges
                .get(write.init.index())
                .copied()
            })
          else {
            continue;
          };
          let message = format!(
            "module `{source}` does not export `{field}` (only the exports of the \
             entry module named by its package.json `exports` are public)"
          );
          diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, range));
        }
      }
    }
    // Member accesses through namespace-valued bindings.
    for (name, origin) in &visible {
      let NsOrigin::Namespace(index) = origin else {
        continue;
      };
      let (source, exports) = (&namespaces[*index].1, &namespaces[*index].2);
      for (expr_index, expr) in body.exprs.iter().enumerate() {
        let Some(member) = namespace_member(body, expr, name) else {
          continue;
        };
        if exports.contains(member) {
          continue;
        }
        let Some(range) = with_body.source_map.expr_ranges.get(expr_index) else {
          continue;
        };
        let message = format!(
          "module `{source}` does not export `{member}` (only the exports of the \
           entry module named by its package.json `exports` are public)"
        );
        diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, *range));
      }
    }
    // Member accesses on a call/pipe result that traces back to a
    // namespace (`get().secret()`, `aa |> _.secret` via a traced
    // receiver): the object spelling is not a plain binding, so the
    // scan above cannot see it. Plain name/path objects are skipped
    // (already diagnosed through their bindings), except a pipe
    // capture (`$capture.secret`), whose binding is the pipe's left
    // side and which no binding scan diagnoses.
    for (expr_index, expr) in body.exprs.iter().enumerate() {
      let Expr::Member { object, name } = expr else {
        continue;
      };
      let is_capture = matches!(
        body.exprs.get(object.index()),
        Some(Expr::Name(capture)) if capture == "$capture"
      );
      if !is_capture
        && matches!(
          body.exprs.get(object.index()),
          Some(Expr::Name(_) | Expr::Path(_))
        )
      {
        continue;
      }
      let object_origin = if is_capture {
        ns_pipe_capture_origin_for(body, *object, &resolve_final, Some(&call_ctx), 0)
      } else {
        ns_origin_of_value(body, *object, &resolve_final, 0, Some(&call_ctx))
      };
      let Some(NsOrigin::Namespace(index)) = object_origin else {
        continue;
      };
      let (source, exports) = (&namespaces[index].1, &namespaces[index].2);
      if exports.contains(name) {
        continue;
      }
      let Some(range) = with_body.source_map.expr_ranges.get(expr_index) else {
        continue;
      };
      let message = format!(
        "module `{source}` does not export `{name}` (only the exports of the \
         entry module named by its package.json `exports` are public)"
      );
      diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, *range));
    }
    // Members and destructures inside a traced closure body
    // (`let f = (x) => x.secret(); f(aa)`, a pipe capture on the
    // substituted parameter, a destructured parameter field):
    // the scans above see only the outer resolver, under which
    // the closure's parameters carry no origin. The traced scan
    // replays each traced call with its seeded parameters.
    let mut scan = NsTracedScan {
      namespaces,
      expr_ranges: &with_body.source_map.expr_ranges,
      pattern_ranges: &with_body.source_map.pattern_ranges,
      member_seen: BTreeSet::new(),
      destructure_seen: BTreeSet::new(),
    };
    ns_scan_traced_stmts(
      &mut scan,
      diagnostics,
      body,
      &body.statements,
      &resolve_final,
      &[],
      Some(&call_ctx),
      false,
      0,
    );
    if let Some(tail) = body.tail {
      ns_scan_traced_expr(
        &mut scan,
        diagnostics,
        body,
        tail,
        &resolve_final,
        &[],
        Some(&call_ctx),
        false,
        0,
      );
    }
  }
}

/// Every binding write of `body`: `let`s and plain-name assignments
/// from its statements and every nested block's statements, plus
/// `if`/`while`-let and match-arm pattern binds (their subjects are
/// the transfer sources).
fn collect_ns_writes(body: &Body) -> Vec<NsWrite> {
  fn push_stmt(body: &Body, stmt: &Statement, writes: &mut Vec<NsWrite>) {
    match stmt {
      Statement::Let { pattern, init, .. } => writes.push(NsWrite {
        pattern: Some(*pattern),
        init: *init,
        assign: None,
        compound: false,
      }),
      Statement::Assign {
        target,
        operator,
        value,
      } =>
        if let Some(Expr::Name(name)) = body.exprs.get(target.index()).cloned() {
          writes.push(NsWrite {
            pattern: None,
            init: *value,
            assign: Some(name),
            compound: operator.is_some(),
          });
        },
      Statement::While {
        condition: IfCondition::Let { pattern, value },
        ..
      } => writes.push(NsWrite {
        pattern: Some(*pattern),
        init: *value,
        assign: None,
        compound: false,
      }),
      _ => {},
    }
  }
  let mut writes = Vec::new();
  for stmt in &body.statements {
    push_stmt(body, stmt, &mut writes);
  }
  for expr in &body.exprs {
    match expr {
      Expr::Block { statements, .. } =>
        for stmt in statements {
          push_stmt(body, stmt, &mut writes);
        },
      Expr::If {
        condition: IfCondition::Let { pattern, value },
        ..
      } => writes.push(NsWrite {
        pattern: Some(*pattern),
        init: *value,
        assign: None,
        compound: false,
      }),
      Expr::Match { subject, arms } =>
        for arm in arms {
          writes.push(NsWrite {
            pattern: Some(arm.pattern),
            init: *subject,
            assign: None,
            compound: false,
          });
        },
      _ => {},
    }
  }
  writes
}

/// The origin each write of `body` gives its bound names under
/// `resolve`: a name derives only when every write to it derives
/// the same origin (a must-analysis over the body's writes).
fn ns_write_origins(
  body: &Body,
  write: &NsWrite,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) -> Vec<(String, Option<NsOrigin>)> {
  if write.compound {
    return write
      .assign
      .clone()
      .map_or_else(Vec::new, |name| vec![(name, None)]);
  }
  if let Some(name) = &write.assign {
    return vec![(
      name.clone(),
      ns_origin_of_value(body, write.init, resolve, depth, ctx),
    )];
  }
  let Some(pattern) = write.pattern else {
    return Vec::new();
  };
  let init_origin = ns_origin_of_value(body, write.init, resolve, depth, ctx);
  pattern_bind_selectors(body, pattern, &|_, _| false)
    .into_iter()
    .map(|(name, selectors)| {
      let mut candidates: Vec<Option<NsOrigin>> = selectors
        .iter()
        .map(|selector| {
          init_origin
            .clone()
            .and_then(|origin| apply_selector(origin, selector))
        })
        .collect();
      let origin = if !candidates.is_empty()
        && candidates
          .iter()
          .all(|candidate| candidate == &candidates[0])
      {
        candidates.remove(0)
      } else {
        None
      };
      (name, origin)
    })
    .collect()
}

/// The namespace origin of the value at `expr` under `resolve`: a
/// plain name through its binding, a member/path step naming the
/// first exported member, wrappers recursing, and a call/pipe result
/// traced through the callee's resolved declaration (a same-module
/// `fn`'s return expressions, or a closure's body) when `ctx` is
/// present. Unresolvable callees carry no origin.
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the tracing walk"
)]
fn ns_origin_of_value(
  body: &Body,
  expr: ExprId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  depth: usize,
  ctx: Option<&NsCallCtx<'_>>,
) -> Option<NsOrigin> {
  if depth > 64 {
    return None;
  }
  match body.exprs.get(expr.index())?.clone() {
    Expr::Name(name) => {
      if name == "$capture" {
        if let Some(origin) = resolve(&name) {
          return Some(origin);
        }
        return ns_pipe_capture_origin_for(body, expr, resolve, ctx, depth);
      }
      resolve(&name)
    },
    Expr::Path(segments) => {
      let root = resolve(segments.first()?)?;
      Some(match root {
        NsOrigin::Namespace(index) => segments
          .get(1)
          .map_or(NsOrigin::Namespace(index), |second| {
            NsOrigin::Member(index, second.clone())
          }),
        member @ NsOrigin::Member(..) => member,
      })
    },
    Expr::Member { object, name } => {
      match ns_origin_of_value(body, object, resolve, depth + 1, ctx)? {
        NsOrigin::Namespace(index) => Some(NsOrigin::Member(index, name)),
        member @ NsOrigin::Member(..) => Some(member),
      }
    },
    Expr::Call { callee, args, .. } => {
      let arg_origins = ns_eval_args(body, &args, resolve, depth + 1, ctx);
      ns_call_origin(body, callee, &arg_origins, resolve, depth + 1, ctx)
    },
    Expr::Pipe { left, right } => {
      let left_arg = NsArgOrigin {
        named: None,
        origin: ns_origin_of_value(body, left, resolve, depth + 1, ctx),
        spread: false,
      };
      match body.exprs.get(right.index())?.clone() {
        Expr::Closure {
          params,
          body: inner,
          ..
        } => {
          let seeded = ns_seed_params(body, &params, &[left_arg]);
          let substituted = ns_seeded_resolve(resolve, seeded);
          ns_origin_of_value(body, inner, &substituted, depth + 1, ctx)
        },
        Expr::Call { callee, args, .. } => {
          let mut arg_origins = vec![left_arg];
          arg_origins.extend(ns_eval_args(body, &args, resolve, depth + 1, ctx));
          ns_call_origin(body, callee, &arg_origins, resolve, depth + 1, ctx)
        },
        _ => ns_call_origin(body, right, &[left_arg], resolve, depth + 1, ctx),
      }
    },
    Expr::Unsafe(inner) | Expr::Return(Some(inner)) =>
      ns_origin_of_value(body, inner, resolve, depth + 1, ctx),
    Expr::Block { statements, tail } => {
      // Every exit must agree: direct `return`s under the block
      // map in effect at their statement, plus the tail under the
      // final map (mirroring `traced_block_value_provenance`).
      let mut result: Option<NsOrigin> = None;
      let mut seen_exit = false;
      for (index, statement) in statements.iter().enumerate() {
        let Statement::Return(value) = statement else {
          continue;
        };
        let origin = value.and_then(|value| {
          let at_point = ns_block_map(
            body,
            &statements[.. index],
            resolve,
            ctx,
            depth + 1,
            &[],
            false,
          );
          let layered = ns_layered_resolve(resolve, vec![at_point]);
          ns_origin_of_value(body, value, &layered, depth + 1, ctx)
        })?;
        if !seen_exit {
          result = Some(origin);
          seen_exit = true;
        } else if result.as_ref() != Some(&origin) {
          return None;
        }
      }
      if let Some(tail) = tail {
        let block_map = ns_block_map(body, &statements, resolve, ctx, depth + 1, &[], false);
        let layered = ns_layered_resolve(resolve, vec![block_map]);
        let origin = ns_origin_of_value(body, tail, &layered, depth + 1, ctx)?;
        if !seen_exit {
          result = Some(origin);
        } else if result.as_ref() != Some(&origin) {
          return None;
        }
      }
      result
    },
    Expr::Index { object, .. } => match ns_origin_of_value(body, object, resolve, depth + 1, ctx) {
      Some(member @ NsOrigin::Member(..)) => Some(member),
      _ => None,
    },
    _ => None,
  }
}

/// The origin of calling `callee` in `body` with arguments `args`
/// (already evaluated under `resolve`): a closure callee traces
/// its body with parameters substituted by `args`, a plain name
/// traces a same-module `fn`'s returns or a local closure
/// binding's bodies, and anything else carries no origin. A name
/// bound anywhere in `body` (a parameter, a `let`, a closure
/// parameter) shadows the module `fn` and traces only through
/// its local closure writes.
fn ns_call_origin(
  body: &Body,
  callee: ExprId,
  args: &[NsArgOrigin],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  depth: usize,
  ctx: Option<&NsCallCtx<'_>>,
) -> Option<NsOrigin> {
  match body.exprs.get(callee.index())?.clone() {
    Expr::Closure {
      params,
      body: inner,
      ..
    } => {
      let seeded = ns_seed_params(body, &params, args);
      let substituted = ns_seeded_resolve(resolve, seeded);
      ns_origin_of_value(body, inner, &substituted, depth + 1, ctx)
    },
    Expr::Name(name) => {
      let bound = body_bound_names(body).contains(&name);
      if let Some(closures) = ns_resolve_closure_value(
        body,
        callee,
        resolve,
        ctx,
        depth + 1,
        &mut BTreeSet::new(),
        &[],
        false,
      ) {
        return ns_trace_closures(&closures, args, resolve, ctx, depth + 1);
      }
      if bound {
        return None;
      }
      let ctx = ctx?;
      ns_fn_return_origin(ctx, &name, args, depth + 1)
    },
    _ => ns_resolve_closure_value(
      body,
      callee,
      resolve,
      ctx,
      depth + 1,
      &mut BTreeSet::new(),
      &[],
      false,
    )
    .and_then(|closures| ns_trace_closures(&closures, args, resolve, ctx, depth + 1)),
  }
}

/// State of the traced-body scan: the namespace table, the item
/// body's ranges, and the diagnostics already emitted by this scan
/// (so a closure called twice, or nested traced calls reaching the
/// same member, diagnose once).
struct NsTracedScan<'a> {
  namespaces: &'a [(String, String, BTreeSet<String>)],
  expr_ranges: &'a [TextRange],
  pattern_ranges: &'a [TextRange],
  member_seen: BTreeSet<(usize, String)>,
  destructure_seen: BTreeSet<(usize, String)>,
}

impl NsTracedScan<'_> {
  fn member_diag(
    &mut self,
    diagnostics: &mut Vec<Diagnostic>,
    expr_index: usize,
    namespace: usize,
    member: &str,
  ) {
    if !self.member_seen.insert((expr_index, member.to_owned())) {
      return;
    }
    let (source, exports) = (&self.namespaces[namespace].1, &self.namespaces[namespace].2);
    if exports.contains(member) {
      return;
    }
    let Some(range) = self.expr_ranges.get(expr_index).copied() else {
      return;
    };
    let message = format!(
      "module `{source}` does not export `{member}` (only the exports of the \
       entry module named by its package.json `exports` are public)"
    );
    diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, range));
  }

  fn destructure_diag(
    &mut self,
    diagnostics: &mut Vec<Diagnostic>,
    pattern_index: usize,
    fallback: Option<TextRange>,
    namespace: usize,
    field: &str,
  ) {
    if !self
      .destructure_seen
      .insert((pattern_index, field.to_owned()))
    {
      return;
    }
    let (source, exports) = (&self.namespaces[namespace].1, &self.namespaces[namespace].2);
    if exports.contains(field) {
      return;
    }
    let Some(range) = self.pattern_ranges.get(pattern_index).copied().or(fallback) else {
      return;
    };
    let message = format!(
      "module `{source}` does not export `{field}` (only the exports of the \
       entry module named by its package.json `exports` are public)"
    );
    diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, range));
  }
}

/// The traced-body scan of one item body: member accesses and
/// destructures *inside* a closure body that a call in this body
/// traces (with seeded parameter origins) are diagnosed against
/// the entry exports, exactly as a member access on the call
/// result is. Bodies defined in other items (`module_seeds`
/// closures) are skipped — their ranges are not this item's — as
/// are closures no call traces (their parameters carry no seeded
/// origin). `traced` marks being inside a traced closure body;
/// outside one, top-level members keep their existing scans.
#[allow(clippy::too_many_arguments, reason = "one tracing context")]
fn ns_scan_traced_stmts(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  statements: &[Statement],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  ctx: Option<&NsCallCtx<'_>>,
  traced: bool,
  depth: usize,
) {
  for statement in statements {
    ns_scan_traced_stmt(
      scan,
      diagnostics,
      body,
      statement,
      resolve,
      layers,
      ctx,
      traced,
      depth,
    );
  }
}

#[allow(clippy::too_many_arguments, reason = "one tracing context")]
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the tracing walk"
)]
fn ns_scan_traced_stmt(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  statement: &Statement,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  ctx: Option<&NsCallCtx<'_>>,
  traced: bool,
  depth: usize,
) {
  let layered = ns_layered_resolve(resolve, layers.to_vec());
  match statement {
    Statement::Let { pattern, init, .. } => {
      if traced {
        ns_scan_destructure(
          scan,
          diagnostics,
          body,
          *init,
          *pattern,
          &layered,
          ctx,
          depth,
        );
      }
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *init,
        resolve,
        layers,
        ctx,
        traced,
        depth,
      );
    },
    Statement::Assign { target, value, .. } => {
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *target,
        resolve,
        layers,
        ctx,
        traced,
        depth,
      );
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *value,
        resolve,
        layers,
        ctx,
        traced,
        depth,
      );
    },
    Statement::Expr(id) | Statement::Return(Some(id)) => {
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *id,
        resolve,
        layers,
        ctx,
        traced,
        depth,
      );
    },
    Statement::LocalFn { .. }
    | Statement::Return(None)
    | Statement::Break
    | Statement::Continue
    | Statement::Unsupported { .. } => {},
    Statement::For {
      pattern,
      iterable,
      body: loop_body,
    } => {
      if let togi_hir::ForIterable::Expr(id) = iterable {
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          *id,
          resolve,
          layers,
          ctx,
          traced,
          depth,
        );
      }
      let mut overlay: BTreeMap<String, Option<NsOrigin>> = BTreeMap::new();
      for name in pattern_names(body, *pattern) {
        overlay.insert(name, None);
      }
      let mut inner_layers = vec![overlay];
      inner_layers.extend(layers.iter().cloned());
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *loop_body,
        resolve,
        &inner_layers,
        ctx,
        traced,
        depth + 1,
      );
    },
    Statement::While {
      condition,
      body: loop_body,
    } => {
      let mut inner_layers: Vec<BTreeMap<String, Option<NsOrigin>>> = layers.to_vec();
      match condition {
        IfCondition::Expr(id) => {
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            *id,
            resolve,
            layers,
            ctx,
            traced,
            depth,
          );
        },
        IfCondition::Let { pattern, value } => {
          if traced {
            ns_scan_destructure(
              scan,
              diagnostics,
              body,
              *value,
              *pattern,
              &layered,
              ctx,
              depth,
            );
          }
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            *value,
            resolve,
            layers,
            ctx,
            traced,
            depth,
          );
          let overlay = ns_scan_pattern_overlay(body, *value, *pattern, &layered, ctx, depth);
          inner_layers.insert(0, overlay);
        },
      }
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        *loop_body,
        resolve,
        &inner_layers,
        ctx,
        traced,
        depth + 1,
      );
    },
  }
}

/// The layer a pattern binding contributes in a traced scan: each
/// bound name's origin through its selectors from the source
/// origin under `resolve`.
fn ns_scan_pattern_overlay(
  body: &Body,
  source: ExprId,
  pattern: PatternId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) -> BTreeMap<String, Option<NsOrigin>> {
  let source_origin = ns_origin_of_value(body, source, resolve, depth, ctx);
  let mut overlay = BTreeMap::new();
  for (name, selectors) in pattern_bind_selectors(body, pattern, &|_, _| false) {
    overlay.insert(
      name,
      ns_selector_agree_origin(source_origin.as_ref(), &selectors),
    );
  }
  overlay
}

/// Diagnoses a destructure of a namespace-valued source at its
/// pattern, when `traced` (the caller checks): a missing-export
/// field names the entry member it fails to name.
#[allow(clippy::too_many_arguments, reason = "one tracing context")]
fn ns_scan_destructure(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  source: ExprId,
  pattern: PatternId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) {
  let Some(NsOrigin::Namespace(index)) = ns_origin_of_value(body, source, resolve, depth + 1, ctx)
  else {
    return;
  };
  let fallback = scan.expr_ranges.get(source.index()).copied();
  for (_name, selectors) in pattern_bind_selectors(body, pattern, &|_, _| false) {
    let Some(Some(field)) = selectors.first().and_then(|s| s.first()) else {
      continue;
    };
    scan.destructure_diag(diagnostics, pattern.index(), fallback, index, field);
  }
}

/// Scans one traced call (`callee` applied to already-evaluated
/// `args` in call order): every closure the callee resolves to in
/// `body` is scanned with its parameters seeded by `args`.
#[allow(clippy::too_many_arguments, reason = "one tracing context")]
fn ns_scan_traced_call(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  callee: ExprId,
  args: &[NsArgOrigin],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) {
  let layered = ns_layered_resolve(resolve, layers.to_vec());
  let Some(closures) = ns_resolve_closure_value(
    body,
    callee,
    &layered,
    ctx,
    depth + 1,
    &mut BTreeSet::new(),
    layers,
    false,
  ) else {
    return;
  };
  for closure in &closures {
    if closure.module_seeds {
      continue;
    }
    let seeded = ns_seed_params(&closure.body, &closure.params, args);
    let mut inner_layers = vec![seeded];
    inner_layers.extend(closure.layers.iter().cloned());
    ns_scan_traced_expr(
      scan,
      diagnostics,
      &closure.body,
      closure.inner,
      resolve,
      &inner_layers,
      ctx,
      true,
      depth + 1,
    );
  }
}

#[allow(clippy::too_many_arguments, reason = "one tracing context")]
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the tracing walk"
)]
fn ns_scan_traced_expr(
  scan: &mut NsTracedScan<'_>,
  diagnostics: &mut Vec<Diagnostic>,
  body: &Body,
  id: ExprId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  ctx: Option<&NsCallCtx<'_>>,
  traced: bool,
  depth: usize,
) {
  if depth > 64 {
    return;
  }
  let Some(expr) = body.exprs.get(id.index()).cloned() else {
    return;
  };
  let layered = ns_layered_resolve(resolve, layers.to_vec());
  match expr {
    Expr::Member { object, name } => {
      if traced
        && let Some(NsOrigin::Namespace(index)) =
          ns_origin_of_value(body, object, &layered, depth + 1, ctx)
      {
        scan.member_diag(diagnostics, id.index(), index, &name);
      }
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        object,
        resolve,
        layers,
        ctx,
        traced,
        depth + 1,
      );
    },
    Expr::Call { callee, args, .. } => {
      let arg_origins = ns_eval_args(body, &args, &layered, depth + 1, ctx);
      ns_scan_traced_call(
        scan,
        diagnostics,
        body,
        callee,
        &arg_origins,
        resolve,
        layers,
        ctx,
        depth,
      );
      // A closure-literal callee's body is scanned through the
      // traced call above; every other callee shape is walked.
      if !matches!(body.exprs.get(callee.index()), Some(Expr::Closure { .. })) {
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          callee,
          resolve,
          layers,
          ctx,
          traced,
          depth + 1,
        );
      }
      for arg in &args {
        let arg_id = match arg {
          togi_hir::CallArg::Positional(arg_id)
          | togi_hir::CallArg::Named { value: arg_id, .. }
          | togi_hir::CallArg::Spread(arg_id) => *arg_id,
        };
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          arg_id,
          resolve,
          layers,
          ctx,
          traced,
          depth + 1,
        );
      }
    },
    Expr::Pipe { left, right } => {
      let left_arg = NsArgOrigin {
        named: None,
        origin: ns_origin_of_value(body, left, &layered, depth + 1, ctx),
        spread: false,
      };
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        left,
        resolve,
        layers,
        ctx,
        traced,
        depth + 1,
      );
      match body.exprs.get(right.index()).cloned() {
        Some(Expr::Closure {
          params,
          body: inner,
          ..
        }) => {
          let seeded = ns_seed_params(body, &params, &[left_arg]);
          let mut inner_layers = vec![seeded];
          inner_layers.extend(layers.iter().cloned());
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            inner,
            resolve,
            &inner_layers,
            ctx,
            traced,
            depth + 1,
          );
        },
        Some(Expr::Call { callee, args, .. }) => {
          let mut arg_origins = vec![left_arg];
          arg_origins.extend(ns_eval_args(body, &args, &layered, depth + 1, ctx));
          ns_scan_traced_call(
            scan,
            diagnostics,
            body,
            callee,
            &arg_origins,
            resolve,
            layers,
            ctx,
            depth,
          );
          if !matches!(body.exprs.get(callee.index()), Some(Expr::Closure { .. })) {
            ns_scan_traced_expr(
              scan,
              diagnostics,
              body,
              callee,
              resolve,
              layers,
              ctx,
              traced,
              depth + 1,
            );
          }
          for arg in &args {
            let arg_id = match arg {
              togi_hir::CallArg::Positional(arg_id)
              | togi_hir::CallArg::Named { value: arg_id, .. }
              | togi_hir::CallArg::Spread(arg_id) => *arg_id,
            };
            ns_scan_traced_expr(
              scan,
              diagnostics,
              body,
              arg_id,
              resolve,
              layers,
              ctx,
              traced,
              depth + 1,
            );
          }
        },
        _ => {
          ns_scan_traced_call(
            scan,
            diagnostics,
            body,
            right,
            &[left_arg],
            resolve,
            layers,
            ctx,
            depth,
          );
          if !matches!(body.exprs.get(right.index()), Some(Expr::Closure { .. })) {
            ns_scan_traced_expr(
              scan,
              diagnostics,
              body,
              right,
              resolve,
              layers,
              ctx,
              traced,
              depth + 1,
            );
          }
        },
      }
    },
    Expr::Block { statements, tail } => {
      for (index, statement) in statements.iter().enumerate() {
        let at_point = ns_block_map(
          body,
          &statements[.. index],
          resolve,
          ctx,
          depth + 1,
          layers,
          false,
        );
        let mut stmt_layers = vec![at_point];
        stmt_layers.extend(layers.iter().cloned());
        ns_scan_traced_stmt(
          scan,
          diagnostics,
          body,
          statement,
          resolve,
          &stmt_layers,
          ctx,
          traced,
          depth + 1,
        );
      }
      if let Some(tail) = tail {
        let final_map = ns_block_map(body, &statements, resolve, ctx, depth + 1, layers, false);
        let mut tail_layers = vec![final_map];
        tail_layers.extend(layers.iter().cloned());
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          tail,
          resolve,
          &tail_layers,
          ctx,
          traced,
          depth + 1,
        );
      }
    },
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let mut branch_layers: Vec<BTreeMap<String, Option<NsOrigin>>> = layers.to_vec();
      match condition {
        IfCondition::Expr(cond) => {
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            cond,
            resolve,
            layers,
            ctx,
            traced,
            depth + 1,
          );
        },
        IfCondition::Let { pattern, value } => {
          let cond_layered = ns_layered_resolve(resolve, layers.to_vec());
          if traced {
            ns_scan_destructure(
              scan,
              diagnostics,
              body,
              value,
              pattern,
              &cond_layered,
              ctx,
              depth,
            );
          }
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            value,
            resolve,
            layers,
            ctx,
            traced,
            depth + 1,
          );
          let overlay = ns_scan_pattern_overlay(body, value, pattern, &cond_layered, ctx, depth);
          branch_layers.insert(0, overlay);
        },
      }
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        then_branch,
        resolve,
        &branch_layers,
        ctx,
        traced,
        depth + 1,
      );
      if let Some(else_id) = else_branch {
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          else_id,
          resolve,
          &branch_layers,
          ctx,
          traced,
          depth + 1,
        );
      }
    },
    Expr::Match { subject, arms } => {
      ns_scan_traced_expr(
        scan,
        diagnostics,
        body,
        subject,
        resolve,
        layers,
        ctx,
        traced,
        depth + 1,
      );
      for arm in &arms {
        let overlay = ns_scan_pattern_overlay(body, subject, arm.pattern, &layered, ctx, depth);
        let mut arm_layers = vec![overlay];
        arm_layers.extend(layers.iter().cloned());
        if traced {
          ns_scan_destructure(
            scan,
            diagnostics,
            body,
            subject,
            arm.pattern,
            &layered,
            ctx,
            depth,
          );
        }
        if let Some(guard) = arm.guard {
          ns_scan_traced_expr(
            scan,
            diagnostics,
            body,
            guard,
            resolve,
            &arm_layers,
            ctx,
            traced,
            depth + 1,
          );
        }
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          arm.body,
          resolve,
          &arm_layers,
          ctx,
          traced,
          depth + 1,
        );
      }
    },
    // A closure literal's body is scanned only through a traced
    // call (see the `Call` arm); uncalled, it carries no seeded
    // parameter origins.
    Expr::Closure { .. } => {},
    _ =>
      for child in ns_scan_expr_children(body, id) {
        ns_scan_traced_expr(
          scan,
          diagnostics,
          body,
          child,
          resolve,
          layers,
          ctx,
          traced,
          depth + 1,
        );
      },
  }
}

/// Child expressions of one expression for the traced scan's
/// generic recursion (the shapes with traced-call meaning are
/// handled by `ns_scan_traced_expr` itself).
fn ns_scan_expr_children(body: &Body, id: ExprId) -> Vec<ExprId> {
  let Some(expr) = body.exprs.get(id.index()) else {
    return Vec::new();
  };
  match expr {
    Expr::Unary { arg, .. }
    | Expr::Spread(arg)
    | Expr::Propagate(arg)
    | Expr::Try(arg)
    | Expr::Await(arg)
    | Expr::Unsafe(arg) => vec![*arg],
    Expr::Index { object, index } => vec![*object, *index],
    Expr::Return(value) | Expr::Block { tail: value, .. } => value.iter().copied().collect(),
    Expr::Array(elems) | Expr::Tuple(elems) | Expr::Template { exprs: elems, .. } => elems.clone(),
    Expr::Binary { left, right, .. } => vec![*left, *right],
    Expr::Record { fields } => fields
      .iter()
      .map(|field| match field {
        togi_hir::RecordField::Field { value, .. } => *value,
        togi_hir::RecordField::Spread(spread) => *spread,
      })
      .collect(),
    Expr::Range { start, end, .. } => vec![*start, *end],
    Expr::New { callee, args } => {
      let mut ids = vec![*callee];
      ids.extend(args.iter().copied());
      ids
    },
    Expr::Handle { expr, clauses } => {
      let mut ids = vec![*expr];
      for clause in clauses {
        match clause {
          HandlerClause::Operation {
            body: clause_body, ..
          }
          | HandlerClause::Return {
            body: clause_body, ..
          } => ids.push(*clause_body),
        }
      }
      ids
    },
    Expr::Jsx {
      tag,
      attributes,
      children,
    } => {
      let mut ids = Vec::new();
      if let togi_hir::JsxTag::Component(tag_expr) = tag {
        ids.push(*tag_expr);
      }
      for attribute in attributes {
        ids.push(attribute.value());
      }
      ids.extend(children.iter().copied());
      ids
    },
    _ => Vec::new(),
  }
}

/// Sequential block-local origins for a traced block: `let`/
/// assignment origins transfer to later uses; a binding resolving
/// to closure(s) is left out of the map (its identity is recovered
/// at call sites by `ns_resolve_closure_value`): leaving it out,
/// rather than poisoning it with `None`, is what lets a
/// block-local closure binding (`let h = (x) => x; h`) resolve at
/// the tail instead of being rejected by its layer key.
#[allow(clippy::too_many_arguments, reason = "one tracing context")]
fn ns_block_map(
  body: &Body,
  statements: &[Statement],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
  base_layers: &[BTreeMap<String, Option<NsOrigin>>],
  module_seeds: bool,
) -> BTreeMap<String, Option<NsOrigin>> {
  let mut map: BTreeMap<String, Option<NsOrigin>> = BTreeMap::new();
  for statement in statements {
    let mut layers = vec![map.clone()];
    layers.extend(base_layers.iter().cloned());
    let layered = ns_layered_resolve(resolve, layers.clone());
    match statement {
      Statement::Let { pattern, init, .. } => {
        if ns_resolve_closure_value(
          body,
          *init,
          &layered,
          ctx,
          depth + 1,
          &mut BTreeSet::new(),
          &layers,
          module_seeds,
        )
        .is_some()
        {
          for name in pattern_names(body, *pattern) {
            map.remove(&name);
          }
        } else {
          let init_origin = ns_origin_of_value(body, *init, &layered, depth + 1, ctx);
          for (name, selectors) in pattern_bind_selectors(body, *pattern, &|_, _| false) {
            map.insert(
              name,
              ns_selector_agree_origin(init_origin.as_ref(), &selectors),
            );
          }
        }
      },
      Statement::Assign {
        target,
        operator,
        value,
      } =>
        if let Some(Expr::Name(name)) = body.exprs.get(target.index()).cloned() {
          if operator.is_some() {
            map.insert(name, None);
          } else if ns_resolve_closure_value(
            body,
            *value,
            &layered,
            ctx,
            depth + 1,
            &mut BTreeSet::new(),
            &layers,
            module_seeds,
          )
          .is_some()
          {
            map.remove(&name);
          } else {
            let origin = ns_origin_of_value(body, *value, &layered, depth + 1, ctx);
            map.insert(name, origin);
          }
        },
      Statement::LocalFn { name, .. } => {
        map.remove(name);
      },
      _ => {},
    }
  }
  map
}

/// The origin calling resolved `closures` with `args` carries:
/// each closure body traced with its parameters substituted by
/// `args` over its captured layers, only when they all agree.
fn ns_trace_closures(
  closures: &[NsClosure],
  args: &[NsArgOrigin],
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) -> Option<NsOrigin> {
  let mut result: Option<NsOrigin> = None;
  for (index, closure) in closures.iter().enumerate() {
    let seeded = ns_seed_params(&closure.body, &closure.params, args);
    let mut layers = vec![seeded];
    layers.extend(closure.layers.iter().cloned());
    let origin = if closure.module_seeds {
      let ctx = ctx?;
      let seeds_resolve = |name: &str| ctx.seeds.get(name).cloned();
      let layered = ns_layered_resolve(&seeds_resolve, layers);
      ns_origin_of_value(&closure.body, closure.inner, &layered, depth + 1, Some(ctx))
    } else {
      let layered = ns_layered_resolve(resolve, layers);
      ns_origin_of_value(&closure.body, closure.inner, &layered, depth + 1, ctx)
    };
    let origin = origin?;
    if index == 0 {
      result = Some(origin);
    } else if result.as_ref() != Some(&origin) {
      return None;
    }
  }
  result
}

/// The closure value(s) `expr` evaluates to in `body` under the
/// tracing context: closure literals, binding alias chains
/// (local, or module-level when `ctx` decides and no local bind
/// shadows), block tails, and factory calls. `layers` are the
/// captured env layers (innermost first) a literal captures;
/// `module_seeds` marks resolution inside a module-level
/// defining body. `None` when any step is unknown.
#[allow(
  clippy::too_many_arguments,
  clippy::too_many_lines,
  reason = "one tracing context, one arm per closure-value shape"
)]
fn ns_resolve_closure_value(
  body: &Body,
  expr: ExprId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
  visited: &mut BTreeSet<String>,
  layers: &[BTreeMap<String, Option<NsOrigin>>],
  module_seeds: bool,
) -> Option<Vec<NsClosure>> {
  if depth > 32 {
    return None;
  }
  match body.exprs.get(expr.index())?.clone() {
    Expr::Closure {
      params,
      body: inner,
      ..
    } => Some(vec![NsClosure {
      body: body.clone(),
      params,
      inner,
      layers: layers.to_vec(),
      module_seeds,
    }]),
    Expr::Name(name) => {
      if layers.iter().any(|layer| layer.contains_key(&name)) {
        return None;
      }
      if !visited.insert(name.clone()) {
        return None;
      }
      let inits = ns_closure_binding_inits(body, &name);
      if !inits.is_empty() {
        let mut out = Vec::new();
        for init in &inits {
          let mut branch = visited.clone();
          let mut resolved = ns_resolve_closure_value(
            body,
            *init,
            resolve,
            ctx,
            depth + 1,
            &mut branch,
            layers,
            module_seeds,
          )?;
          out.append(&mut resolved);
        }
        return Some(out);
      }
      let ctx = ctx?;
      if body_bound_names(body).contains(&name) {
        return None;
      }
      let tree = togi_hir::module_item_tree(ctx.db, ctx.file);
      let seeds_resolve = |candidate: &str| ctx.seeds.get(candidate).cloned();
      let mut out = Vec::new();
      let mut seen = false;
      for item in &tree.items {
        let Item::TopLevel(top) = item else {
          continue;
        };
        let def_body = togi_hir::function_body(ctx.db, ctx.file, top.id);
        for init in ns_closure_binding_inits(&def_body, &name) {
          seen = true;
          let mut branch = visited.clone();
          let mut resolved = ns_resolve_closure_value(
            &def_body,
            init,
            &seeds_resolve,
            Some(ctx),
            depth + 1,
            &mut branch,
            &[],
            true,
          )?;
          out.append(&mut resolved);
        }
      }
      seen.then_some(out)
    },
    Expr::Call { callee, args, .. } => {
      let mut branch = visited.clone();
      let factories = ns_resolve_closure_value(
        body,
        callee,
        resolve,
        ctx,
        depth + 1,
        &mut branch,
        layers,
        module_seeds,
      )?;
      let layered = ns_layered_resolve(resolve, layers.to_vec());
      let arg_origins = ns_eval_args(body, &args, &layered, depth + 1, ctx);
      let mut out = Vec::new();
      for factory in &factories {
        let seeded = ns_seed_params(&factory.body, &factory.params, &arg_origins);
        let mut inner_layers = vec![seeded];
        inner_layers.extend(factory.layers.iter().cloned());
        let mut fresh = visited.clone();
        let resolved = if factory.module_seeds {
          let ctx = ctx?;
          let seeds_resolve = |candidate: &str| ctx.seeds.get(candidate).cloned();
          let inner_layered = ns_layered_resolve(&seeds_resolve, inner_layers.clone());
          ns_resolve_closure_value(
            &factory.body,
            factory.inner,
            &inner_layered,
            Some(ctx),
            depth + 1,
            &mut fresh,
            &inner_layers,
            true,
          )?
        } else {
          let inner_layered = ns_layered_resolve(resolve, inner_layers.clone());
          ns_resolve_closure_value(
            &factory.body,
            factory.inner,
            &inner_layered,
            ctx,
            depth + 1,
            &mut fresh,
            &inner_layers,
            false,
          )?
        };
        out.extend(resolved);
      }
      Some(out)
    },
    Expr::Block { statements, tail } => {
      if !statements
        .iter()
        .any(|statement| matches!(statement, Statement::Return(_)))
        && tail.is_none()
      {
        return None;
      }
      let mut out = Vec::new();
      for (index, statement) in statements.iter().enumerate() {
        let Statement::Return(Some(value)) = statement else {
          if matches!(statement, Statement::Return(_)) {
            return None;
          }
          continue;
        };
        let map = ns_block_map(
          body,
          &statements[.. index],
          resolve,
          ctx,
          depth + 1,
          layers,
          module_seeds,
        );
        let mut inner_layers = vec![map];
        inner_layers.extend(layers.iter().cloned());
        let layered = ns_layered_resolve(resolve, inner_layers.clone());
        let mut branch = visited.clone();
        let mut resolved = ns_resolve_closure_value(
          body,
          *value,
          &layered,
          ctx,
          depth + 1,
          &mut branch,
          &inner_layers,
          module_seeds,
        )?;
        out.append(&mut resolved);
      }
      if let Some(tail) = tail {
        let map = ns_block_map(
          body,
          &statements,
          resolve,
          ctx,
          depth + 1,
          layers,
          module_seeds,
        );
        let mut inner_layers = vec![map];
        inner_layers.extend(layers.iter().cloned());
        let layered = ns_layered_resolve(resolve, inner_layers.clone());
        let mut resolved = ns_resolve_closure_value(
          body,
          tail,
          &layered,
          ctx,
          depth + 1,
          visited,
          &inner_layers,
          module_seeds,
        )?;
        out.append(&mut resolved);
      }
      Some(out)
    },
    Expr::Unsafe(inner) => ns_resolve_closure_value(
      body,
      inner,
      resolve,
      ctx,
      depth + 1,
      visited,
      layers,
      module_seeds,
    ),
    Expr::Return(Some(value)) => ns_resolve_closure_value(
      body,
      value,
      resolve,
      ctx,
      depth + 1,
      visited,
      layers,
      module_seeds,
    ),
    _ => None,
  }
}

/// Every initializer expression written to the plain binding
/// `name` in `body`: plain-name pattern `let`s, plain-name
/// assignments, and local `fn` definitions, from the body's
/// statements and every nested block's statements (the
/// `closure_binding_inits` scan of the extern-provenance walk).
fn ns_closure_binding_inits(body: &Body, name: &str) -> Vec<ExprId> {
  fn push_stmt(body: &Body, stmt: &Statement, name: &str, out: &mut Vec<ExprId>) {
    match stmt {
      Statement::Let { pattern, init, .. } => {
        if let Some(Pattern::Bind { name: bound, .. } | Pattern::Identifier { name: bound, .. }) =
          body.patterns.get(pattern.index())
          && bound == name
        {
          out.push(*init);
        }
      },
      Statement::Assign { target, value, .. } => {
        if let Some(Expr::Name(written)) = body.exprs.get(target.index()).cloned()
          && written == name
        {
          out.push(*value);
        }
      },
      Statement::LocalFn {
        name: fn_name,
        definition,
      } if fn_name == name => {
        out.push(*definition);
      },
      _ => {},
    }
  }
  let mut out = Vec::new();
  for stmt in &body.statements {
    push_stmt(body, stmt, name, &mut out);
  }
  for expr in &body.exprs {
    if let Expr::Block { statements, .. } = expr {
      for stmt in statements {
        push_stmt(body, stmt, name, &mut out);
      }
    }
  }
  out
}

/// The namespace origin the `$capture` at `capture` carries:
/// only its own pipe's left side, found as the innermost pipe
/// capture closure whose body reaches `capture`. An unprovenanced
/// owning pipe carries none and poisons no other capture.
fn ns_pipe_capture_origin_for(
  body: &Body,
  capture: ExprId,
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) -> Option<NsOrigin> {
  let mut best: Option<(usize, ExprId)> = None;
  for expr in &body.exprs {
    let Expr::Pipe { left, right } = expr else {
      continue;
    };
    let Some(Expr::Closure {
      params,
      body: inner,
      ..
    }) = body.exprs.get(right.index()).cloned()
    else {
      continue;
    };
    if params.len() != 1 || params[0].name != "$capture" {
      continue;
    }
    let mut reached: BTreeSet<usize> = BTreeSet::new();
    ns_mark_closure(&mut reached, body, inner, 0);
    if !reached.contains(&capture.index()) {
      continue;
    }
    let size = reached.len();
    if best.as_ref().is_none_or(|(best_size, _)| size < *best_size) {
      best = Some((size, *left));
    }
  }
  let (_, left) = best?;
  ns_origin_of_value(body, left, resolve, depth + 1, ctx)
}

/// The origin every return of the same-module `fn` named `name`
/// carries: its body's fixed-point origins resolve the return
/// expressions (tail plus explicit returns), and every exit must
/// agree — a bare `return`, a missing return, or disagreeing exits
/// carry no origin. `depth` bounds crossings between bodies.
fn ns_fn_return_origin(
  ctx: &NsCallCtx<'_>,
  name: &str,
  args: &[NsArgOrigin],
  depth: usize,
) -> Option<NsOrigin> {
  if depth > 64 {
    return None;
  }
  let item = *ctx.fns.get(name)?;
  let body = togi_hir::function_body(ctx.db, ctx.file, item);
  let writes = collect_ns_writes(&body);
  let bound_all = body_bound_names(&body);
  let pattern_bound: BTreeSet<String> = writes
    .iter()
    .filter_map(|write| write.pattern)
    .flat_map(|pattern| pattern_names(&body, pattern))
    .collect();
  let shadow_excluded: BTreeSet<String> = param_bound_names(&body)
    .into_iter()
    .chain(
      bound_all
        .iter()
        .filter(|bound| !pattern_bound.contains(*bound))
        .cloned(),
    )
    .collect();
  let local_written: BTreeSet<String> = pattern_bound
    .iter()
    .cloned()
    .chain(writes.iter().filter_map(|write| write.assign.clone()))
    .collect();
  let fp_writes: Vec<(&Body, &NsWrite)> = writes.iter().map(|write| (&body, write)).collect();
  let seeds = ctx.seeds;
  // The caller's argument origins, by parameter position/name: a
  // seeded parameter resolves to its argument origin unless a
  // write in this body rebinds the name (`local_written` wins).
  let seeded = ns_seed_params(&body, &body.params, args);
  let candidate = ns_fixed_point(
    &fp_writes,
    &|candidate_name: &str, cand: &BTreeMap<String, NsOrigin>| {
      if local_written.contains(candidate_name) {
        cand.get(candidate_name).cloned()
      } else if let Some(origin) = seeded.get(candidate_name) {
        origin.clone()
      } else if shadow_excluded.contains(candidate_name) {
        None
      } else {
        seeds.get(candidate_name).cloned()
      }
    },
    Some(ctx),
    depth,
  );
  let resolve_final = |candidate_name: &str| {
    if local_written.contains(candidate_name) {
      candidate.get(candidate_name).cloned()
    } else if let Some(origin) = seeded.get(candidate_name) {
      origin.clone()
    } else if shadow_excluded.contains(candidate_name) {
      None
    } else {
      seeds.get(candidate_name).cloned()
    }
  };
  let mut result: Option<NsOrigin> = None;
  for (index, returned) in ns_return_sites(&body).iter().enumerate() {
    let origin = returned
      .and_then(|returned| ns_origin_of_value(&body, returned, &resolve_final, depth, Some(ctx)))?;
    if index == 0 {
      result = Some(origin);
    } else if result.as_ref() != Some(&origin) {
      return None;
    }
  }
  result
}

/// The value expressions a body exits with: its tail plus every
/// explicit `return`/`return …` outside a closure, each as
/// `Some(expr)` (`None` for a bare `return`).
fn ns_return_sites(body: &Body) -> Vec<Option<ExprId>> {
  fn unwrap(body: &Body, id: ExprId) -> Option<ExprId> {
    match body.exprs.get(id.index()) {
      Some(Expr::Return(value)) => *value,
      _ => Some(id),
    }
  }
  fn collect_stmts(body: &Body, statements: &[Statement], out: &mut Vec<Option<ExprId>>) {
    for statement in statements {
      match statement {
        Statement::Return(value) => out.push(*value),
        Statement::Expr(id) | Statement::LocalFn { definition: id, .. } => {
          collect_expr(body, *id, out);
        },
        _ => {},
      }
    }
  }
  fn collect_expr(body: &Body, id: ExprId, out: &mut Vec<Option<ExprId>>) {
    match body.exprs.get(id.index()) {
      Some(Expr::Block { statements, .. }) => collect_stmts(body, statements, out),
      Some(Expr::Return(value)) => out.push(*value),
      _ => {},
    }
  }
  let mut out: Vec<Option<ExprId>> = Vec::new();
  if let Some(tail) = body.tail {
    out.push(unwrap(body, tail));
  }
  collect_stmts(body, &body.statements, &mut out);
  // `return` expressions in expression position (match arms, block
  // tails) outside any closure body.
  let mut in_closure: BTreeSet<usize> = BTreeSet::new();
  for (index, expr) in body.exprs.iter().enumerate() {
    if let Expr::Closure { body: inner, .. } = expr {
      ns_mark_closure(&mut in_closure, body, *inner, 0);
      let _ = index;
    }
  }
  for (index, expr) in body.exprs.iter().enumerate() {
    if in_closure.contains(&index) {
      continue;
    }
    if let Expr::Return(value) = expr
      && !out.contains(value)
    {
      out.push(*value);
    }
  }
  out
}

fn ns_mark_stmt_children(
  marked: &mut BTreeSet<usize>,
  body: &Body,
  statements: &[Statement],
  depth: usize,
) {
  for statement in statements {
    let ids: Vec<ExprId> = match statement {
      Statement::Let {
        init, else_block, ..
      } => else_block.map_or_else(|| vec![*init], |else_id| vec![*init, else_id]),
      Statement::Assign { target, value, .. } => vec![*target, *value],
      Statement::Expr(id) | Statement::Return(Some(id)) => vec![*id],
      Statement::LocalFn { definition, .. } => vec![*definition],
      Statement::For {
        pattern: _,
        iterable,
        body,
      } => {
        let mut ids = vec![*body];
        if let togi_hir::ForIterable::Expr(iterable) = iterable {
          ids.push(*iterable);
        }
        ids
      },
      Statement::While { condition, body } => {
        let mut ids = vec![*body];
        if let IfCondition::Expr(cond) = condition {
          ids.push(*cond);
        }
        if let IfCondition::Let { value, .. } = condition {
          ids.push(*value);
        }
        ids
      },
      Statement::Return(None)
      | Statement::Break
      | Statement::Continue
      | Statement::Unsupported { .. } => Vec::new(),
    };
    for child in ids {
      ns_mark_closure(marked, body, child, depth + 1);
    }
  }
}

/// Marks every expression reachable from `id` (the inside of one
/// closure body) in `marked`, so return sites there are not counted
/// as the enclosing body's exits.
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the closure-reachability walk"
)]
fn ns_mark_closure(marked: &mut BTreeSet<usize>, body: &Body, id: ExprId, depth: usize) {
  if depth > 64 || !marked.insert(id.index()) {
    return;
  }
  let Some(expr) = body.exprs.get(id.index()).cloned() else {
    return;
  };
  let mut children: Vec<ExprId> = Vec::new();
  match &expr {
    Expr::Block { statements, tail } => {
      ns_mark_stmt_children(marked, body, statements, depth + 1);
      children.extend(*tail);
    },
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      match condition {
        IfCondition::Expr(cond) => children.push(*cond),
        IfCondition::Let { value, .. } => children.push(*value),
      }
      children.push(*then_branch);
      children.extend(*else_branch);
    },
    Expr::Match { subject, arms } => {
      children.push(*subject);
      for arm in arms {
        children.extend(arm.guard);
        children.push(arm.body);
      }
    },
    Expr::Handle {
      expr: inner,
      clauses,
    } => {
      children.push(*inner);
      for clause in clauses {
        match clause {
          HandlerClause::Operation {
            body: clause_body, ..
          }
          | HandlerClause::Return {
            body: clause_body, ..
          } => children.push(*clause_body),
        }
      }
    },
    Expr::Call { callee, args, .. } => {
      children.push(*callee);
      for arg in args {
        children.push(match arg {
          togi_hir::CallArg::Positional(arg) | togi_hir::CallArg::Spread(arg) => *arg,
          togi_hir::CallArg::Named { value, .. } => *value,
        });
      }
    },
    Expr::Member { object, .. } | Expr::Index { object, .. } => children.push(*object),
    Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
      children.push(*left);
      children.push(*right);
    },
    Expr::Unary { arg, .. }
    | Expr::Spread(arg)
    | Expr::Propagate(arg)
    | Expr::Try(arg)
    | Expr::Await(arg)
    | Expr::Unsafe(arg) => children.push(*arg),
    Expr::Array(elems) | Expr::Tuple(elems) => children.extend(elems.iter().copied()),
    Expr::Record { fields } =>
      for field in fields {
        match field {
          togi_hir::RecordField::Field { value, .. } => children.push(*value),
          togi_hir::RecordField::Spread(spread) => children.push(*spread),
        }
      },
    Expr::Template { exprs, .. } => children.extend(exprs.iter().copied()),
    Expr::Range { start, end, .. } => {
      children.push(*start);
      children.push(*end);
    },
    Expr::New { callee, args } => {
      children.push(*callee);
      children.extend(args.iter().copied());
    },
    Expr::Return(Some(value)) => children.push(*value),
    Expr::Closure { body: inner, .. } => children.push(*inner),
    Expr::Jsx {
      tag,
      attributes,
      children: jsx_children,
    } => {
      if let togi_hir::JsxTag::Component(tag_expr) = tag {
        children.push(*tag_expr);
      }
      for attribute in attributes {
        children.push(attribute.value());
      }
      children.extend(jsx_children.iter().copied());
    },
    _ => {},
  }
  for child in children {
    ns_mark_closure(marked, body, child, depth + 1);
  }
}

/// Applies a pattern selector to an origin: the first field step
/// of a namespace names that exported member; any selector of a
/// member value derives from that member. Only the first step
/// applies ([`SelectorValue::FIRST_STEP_ONLY`]); deeper steps
/// derive from that member unchanged.
impl SelectorValue<Option<String>> for NsOrigin {
  const FIRST_STEP_ONLY: bool = true;

  fn selector_step(self, step: &Option<String>) -> Option<Self> {
    match (self, step) {
      (Self::Namespace(index), Some(field)) => Some(Self::Member(index, field.clone())),
      (member @ Self::Member(..), _) => Some(member),
      (Self::Namespace(_), None) => None,
    }
  }
}

/// The fixed point of `writes` under `resolve` (which reads the
/// current candidate map): a name keeps an origin only when every
/// write to it derives that same origin under the candidate.
/// A name resolver over a candidate fixed-point map.
type NsResolver<'a> = dyn Fn(&str, &BTreeMap<String, NsOrigin>) -> Option<NsOrigin> + 'a;

fn ns_fixed_point(
  writes: &[(&Body, &NsWrite)],
  resolve: &NsResolver<'_>,
  ctx: Option<&NsCallCtx<'_>>,
  depth: usize,
) -> BTreeMap<String, NsOrigin> {
  let mut candidate: BTreeMap<String, NsOrigin> = BTreeMap::new();
  for _ in 0 ..= writes.len() {
    let resolver = |name: &str| resolve(name, &candidate);
    let mut next: BTreeMap<String, NsOrigin> = BTreeMap::new();
    let mut failed: BTreeSet<String> = BTreeSet::new();
    for (body, write) in writes {
      for (name, origin) in ns_write_origins(body, write, &resolver, ctx, depth) {
        match origin {
          Some(origin)
            if next.get(&name).is_none_or(|existing| existing == &origin)
              && !failed.contains(&name) =>
          {
            next.insert(name, origin);
          },
          Some(origin) if next.get(&name).is_some_and(|existing| existing != &origin) => {
            failed.insert(name);
          },
          Some(_) => {},
          None => {
            failed.insert(name);
          },
        }
      }
    }
    next.retain(|name, _| !failed.contains(name));
    if next == candidate {
      return next;
    }
    candidate = next;
  }
  candidate
}

/// Every parameter name of `body` (function, closure and handler
/// parameters, including pattern-bound names).
fn param_bound_names(body: &Body) -> BTreeSet<String> {
  let mut out = BTreeSet::new();
  let add_param = |param: &togi_hir::Param, out: &mut BTreeSet<String>| {
    out.insert(param.name.clone());
    if let Some(pattern) = param.pattern {
      out.extend(pattern_names(body, pattern));
    }
  };
  for param in &body.params {
    add_param(param, &mut out);
  }
  for expr in &body.exprs {
    match expr {
      Expr::Closure { params, .. } =>
        for param in params {
          add_param(param, &mut out);
        },
      Expr::Handle { clauses, .. } =>
        for clause in clauses {
          if let HandlerClause::Operation { params, .. } = clause {
            for param in params {
              add_param(param, &mut out);
            }
          }
        },
      _ => {},
    }
  }
  out
}

/// The first member a namespace-rooted access names: `local.member`
/// (the innermost `Member` on a plain `local` name, so a deeper chain
/// reports once) or `local::member…` (a `Path`).
fn namespace_member<'a>(body: &Body, expr: &'a Expr, local: &str) -> Option<&'a str> {
  match expr {
    Expr::Member { object, name } => {
      if matches!(body.exprs.get(object.index()), Some(Expr::Name(root)) if root == local) {
        Some(name)
      } else {
        None
      }
    },
    Expr::Path(segments) if segments.len() >= 2 && segments[0] == local => Some(&segments[1]),
    _ => None,
  }
}

/// Every name `body` binds anywhere (parameters, patterns, closure and
/// handler parameters): a deliberately coarse shadowing test for the
/// namespace scan above.
fn body_bound_names(body: &Body) -> BTreeSet<String> {
  let mut out = BTreeSet::new();
  let add_param = |param: &togi_hir::Param, out: &mut BTreeSet<String>| {
    out.insert(param.name.clone());
    if let Some(pattern) = param.pattern {
      out.extend(pattern_names(body, pattern));
    }
  };
  for param in &body.params {
    add_param(param, &mut out);
  }
  for index in 0 .. body.patterns.len() {
    if let Ok(index) = u32::try_from(index) {
      out.extend(pattern_names(body, PatternId(index)));
    }
  }
  for expr in &body.exprs {
    match expr {
      Expr::Closure { params, .. } =>
        for param in params {
          add_param(param, &mut out);
        },
      Expr::Handle { clauses, .. } =>
        for clause in clauses {
          if let HandlerClause::Operation { params, .. } = clause {
            for param in params {
              add_param(param, &mut out);
            }
          }
        },
      _ => {},
    }
  }
  out
}

/// Every name a module-level `fn` or top-level `let` of this
/// module binds, shadowing any import of the same name (mirrors
/// `lookup`).
fn module_bound_names(
  db: &dyn Db,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
) -> BTreeSet<String> {
  let mut out = BTreeSet::new();
  for item in &tree.items {
    match item {
      Item::Function(fn_item) if !fn_item.is_method() => {
        out.insert(fn_item.name.clone());
      },
      Item::TopLevel(top) => {
        let body = togi_hir::function_body(db, file, top.id);
        for statement in &body.statements {
          if let Statement::Let { pattern, .. } = statement {
            out.extend(pattern_names(&body, *pattern));
          }
        }
      },
      _ => {},
    }
  }
  out
}

/// Every diagnostic of a module, from every stage, in source order:
/// `togi_hir::module_diagnostics` (syntax, lowering, name resolution)
/// plus this crate's type diagnostics. This is the gate emission checks
/// (`emit_js` refuses while it is non-empty).
#[salsa::tracked(returns(clone))]
pub fn module_diagnostics(db: &dyn Db, package: Package, file: SourceFile) -> Vec<Diagnostic> {
  let mut diagnostics = togi_hir::module_diagnostics(db, package, file);
  diagnostics.extend(module_type_diagnostics(db, package, file));
  // The built-in `decode::<T>(…)` is bound by inference, not by name
  // resolution, so resolution's `unknown name decode` stands next to
  // the (valid) call: drop that one diagnostic where a recorded
  // decode call's callee range covers it.
  let mut decode_ranges: Vec<TextRange> = Vec::new();
  // Likewise `resume` in a `ctl` clause body (ADR-0016): bound by
  // inference, not by name resolution, so resolution's `unknown name
  // resume` stands next to the valid call; drop it where a recorded
  // `ctl` clause body's range covers it.
  let mut resume_ranges: Vec<TextRange> = Vec::new();
  let tree = togi_hir::module_item_tree(db, file);
  for item in &tree.items {
    let item_id = match item {
      Item::Function(item) => item.id,
      Item::TopLevel(item) => item.id,
      Item::ExportDefault(item) => item.id,
      _ => continue,
    };
    let types = infer_body(db, package, file, item_id);
    if types.decode_calls.is_empty() && types.ctl_handle_effects.is_empty() {
      continue;
    }
    let with = togi_hir::function_body_with_source_map(db, file, item_id);
    for (call_id, _) in &types.decode_calls {
      let Some(Expr::Call { callee, .. }) = with.body.exprs.get(call_id.index()) else {
        continue;
      };
      if let Some(range) = with.source_map.expr_ranges.get(callee.index()) {
        decode_ranges.push(*range);
      }
    }
    for (handle_id, ctl_pairs) in &types.ctl_handle_effects {
      let Some(Expr::Handle { clauses, .. }) = with.body.exprs.get(handle_id.index()) else {
        continue;
      };
      for clause in clauses {
        let HandlerClause::Operation {
          name,
          body: clause_body,
          ..
        } = clause
        else {
          continue;
        };
        if ctl_pairs.iter().any(|(_, op)| op == name)
          && let Some(range) = with.source_map.expr_ranges.get(clause_body.index())
        {
          resume_ranges.push(*range);
        }
      }
    }
  }
  if !decode_ranges.is_empty() {
    diagnostics.retain(|diagnostic| {
      !(diagnostic.code() == UNRESOLVED_NAME_CODE
        && diagnostic.message().contains("`decode`")
        && diagnostic.range().is_some_and(|range| {
          decode_ranges
            .iter()
            .any(|decode| (decode.start() .. decode.end()).contains(&range.start()))
        }))
    });
  }
  if !resume_ranges.is_empty() {
    diagnostics.retain(|diagnostic| {
      !(diagnostic.code() == UNRESOLVED_NAME_CODE
        && diagnostic.message().contains("`resume`")
        && diagnostic.range().is_some_and(|range| {
          resume_ranges
            .iter()
            .any(|clause| (clause.start() .. clause.end()).contains(&range.start()))
        }))
    });
  }
  sort_diagnostics(&mut diagnostics);
  dedup_diagnostics(&mut diagnostics);
  diagnostics
}

/// Sorts diagnostics deterministically by range, code, message, severity, and
/// attached metadata counts.
fn sort_diagnostics(diagnostics: &mut [Diagnostic]) {
  diagnostics.sort_by(|a, b| {
    let (a_start, a_end) = a.range().map_or((0, 0), |range| {
      (u32::from(range.start()), u32::from(range.end()))
    });
    let (b_start, b_end) = b.range().map_or((0, 0), |range| {
      (u32::from(range.start()), u32::from(range.end()))
    });
    a_start
      .cmp(&b_start)
      .then_with(|| a_end.cmp(&b_end))
      .then_with(|| a.code().cmp(b.code()))
      .then_with(|| a.message().cmp(b.message()))
      .then_with(|| a.is_warning().cmp(&b.is_warning()))
      .then_with(|| a.related().len().cmp(&b.related().len()))
      .then_with(|| a.fixes().len().cmp(&b.fixes().len()))
  });
}

/// Drops adjacent identical diagnostics (full [`Diagnostic`] equality), keeping
/// the first of each run so sorted order is preserved.
fn dedup_diagnostics(diagnostics: &mut Vec<Diagnostic>) {
  diagnostics.dedup();
}

#[cfg(test)]
mod tests {
  use togi_syntax::{TextRange, TextSize};

  use super::{Diagnostic, dedup_diagnostics, sort_diagnostics};

  fn diagnostic(code: &'static str, message: &'static str, start: u32, end: u32) -> Diagnostic {
    Diagnostic::new(
      code,
      message,
      TextRange::new(TextSize::from(start), TextSize::from(end)),
    )
  }

  #[test]
  fn sorts_ties_deterministically_and_dedups_identical() {
    let mut diagnostics = vec![
      diagnostic("togi/b", "second at range", 2, 5),
      diagnostic("togi/a", "same range later code", 2, 5),
      diagnostic("togi/a", "shorter range", 2, 3),
      diagnostic("togi/z", "later start", 7, 9),
      diagnostic("togi/a", "same range later code", 2, 5),
      diagnostic("togi/a", "earlier message", 2, 5),
    ];
    sort_diagnostics(&mut diagnostics);
    dedup_diagnostics(&mut diagnostics);
    let got: Vec<(&str, &str, u32, u32)> = diagnostics
      .iter()
      .map(|diagnostic| {
        let range = diagnostic.range().expect("test diagnostics carry ranges");
        (
          diagnostic.code(),
          diagnostic.message(),
          u32::from(range.start()),
          u32::from(range.end()),
        )
      })
      .collect();
    assert_eq!(got, vec![
      ("togi/a", "shorter range", 2, 3),
      ("togi/a", "earlier message", 2, 5),
      ("togi/a", "same range later code", 2, 5),
      ("togi/b", "second at range", 2, 5),
      ("togi/z", "later start", 7, 9),
    ]);
  }

  #[test]
  fn dedup_preserves_diagnostics_with_distinct_metadata() {
    let range = TextRange::new(TextSize::from(0), TextSize::from(4));
    let mut diagnostics = vec![
      Diagnostic::new("togi/a", "same message", range),
      Diagnostic::warning("togi/a", "same message", range),
    ];
    sort_diagnostics(&mut diagnostics);
    dedup_diagnostics(&mut diagnostics);
    assert_eq!(diagnostics.len(), 2);
  }
}
