use super::{
  AstNode,
  Db,
  Diagnostic,
  Package,
  SourceFile,
  TextRange,
  TextSize,
  TogiModule,
  collect_items_from_root,
  function_body_with_source_map,
  module_item_tree_with_source_map,
};

/// Ranges semantic stages must not diagnose inside: every bogus node's
/// range, plus the whole range of every item whose parse produced a
/// diagnostic or that contains a bogus node.
pub(super) fn suppressed_ranges(parsed: &togi_db::ParsedFile) -> Vec<TextRange> {
  use togi_syntax::TogiSyntaxKind::{
    TOGI_BOGUS,
    TOGI_BOGUS_EXPRESSION,
    TOGI_BOGUS_ITEM,
    TOGI_BOGUS_MATCH_ARM,
    TOGI_BOGUS_PATTERN,
    TOGI_BOGUS_STATEMENT,
    TOGI_BOGUS_TYPE,
  };
  let root = parsed.syntax();
  // Under a bogus root (S21, #81) the generic `TOGI_BOGUS` wrappers span
  // the whole file over the recovered items, so they must not suppress:
  // only the typed bogus nodes do. Under a module root the generic kind
  // stays, as before.
  let generic_is_wrapper = TogiModule::cast(root.clone()).is_none();
  let bogus_kinds = [
    TOGI_BOGUS_EXPRESSION,
    TOGI_BOGUS_ITEM,
    TOGI_BOGUS_MATCH_ARM,
    TOGI_BOGUS_PATTERN,
    TOGI_BOGUS_STATEMENT,
    TOGI_BOGUS_TYPE,
  ];
  let mut ranges: Vec<TextRange> = root
    .descendants()
    .filter(|node| {
      bogus_kinds.contains(&node.kind()) || (!generic_is_wrapper && node.kind() == TOGI_BOGUS)
    })
    .map(|node| node.text_range_with_trivia())
    .collect();
  let bogus_max = sorted_range_max_ends(&mut ranges);
  let bogus_len = ranges.len();
  let mut syntax_ranges: Vec<TextRange> = parsed
    .diagnostics()
    .iter()
    .filter_map(Diagnostic::range)
    .collect();
  let syntax_max = sorted_range_max_ends(&mut syntax_ranges);
  // Item ranges pushed below are in source order, so their prefix
  // maxima grow incrementally and stay valid for later items.
  let mut pushed: Vec<TextRange> = Vec::new();
  let mut pushed_max: Vec<TextSize> = Vec::new();
  for item in collect_items_from_root(&root) {
    let range = item.range();
    if overlaps_any(&syntax_ranges, &syntax_max, range)
      || overlaps_any(&ranges[.. bogus_len], &bogus_max, range)
      || overlaps_any(&pushed, &pushed_max, range)
    {
      ranges.push(range);
      let max_end = pushed_max
        .last()
        .copied()
        .unwrap_or_else(|| range.start())
        .max(range.end());
      pushed.push(range);
      pushed_max.push(max_end);
    }
  }
  ranges
}

/// Sorts `ranges` by start and returns, per range, the largest end at
/// or before it, so overlap queries binary-search instead of scanning
/// (a scan per item/diagnostic is quadratic on error-heavy files).
fn sorted_range_max_ends(ranges: &mut [TextRange]) -> Vec<TextSize> {
  ranges.sort_by_key(|range| range.start());
  let mut maxima = Vec::with_capacity(ranges.len());
  let mut largest: Option<TextSize> = None;
  for range in ranges.iter() {
    largest = Some(largest.unwrap_or_else(|| range.end()).max(range.end()));
    maxima.push(largest.expect("just set"));
  }
  maxima
}

/// Whether any range in the sorted index overlaps `range`.
fn overlaps_any(sorted: &[TextRange], maxima: &[TextSize], range: TextRange) -> bool {
  let count = sorted.partition_point(|candidate| candidate.start() <= range.end());
  count > 0 && maxima[count - 1] >= range.start()
}

/// Whether the tree sink truncated this file's tree at its depth cap
/// (the parser's own nesting bail builds a complete tree, but a deep
/// postfix chain — calls, members — is iterative in the parser and
/// only the sink's cap stops it, leaving list slots empty that the
/// generated list accessors panic on). Lowering stops on such a file:
/// the depth diagnostic already stands and emission is refused.
pub(super) fn depth_truncated(diagnostics: &[Diagnostic]) -> bool {
  diagnostics.iter().any(|diagnostic| {
    diagnostic
      .message()
      .contains("Syntax nesting exceeds maximum depth of 3072")
  })
}

/// Every diagnostic for a file, from every stage, in source order: syntax
/// errors, lowering, module-level resolution and per-body resolution. The
/// sort is stable, so diagnostics at the same range keep stage order.
#[salsa::tracked(returns(clone))]
pub fn module_diagnostics(db: &dyn Db, package: Package, file: SourceFile) -> Vec<Diagnostic> {
  let mut diagnostics = Vec::new();
  let parsed = togi_db::parse(db, file);
  diagnostics.extend(parsed.diagnostics().iter().cloned());
  if depth_truncated(&diagnostics) {
    // The tree is truncated at the sink's depth cap (see
    // `depth_truncated`): report the depth error and stop at that node
    // instead of lowering, resolving or interpolating a tree whose
    // list slots are missing.
    diagnostics.sort_by_key(|diagnostic| {
      diagnostic
        .range()
        .map_or(0, |range| u32::from(range.start()))
    });
    return diagnostics;
  }
  // Cascade reduction (ADR-0008): a semantic diagnostic inside an item
  // whose parse failed, or inside a bogus node, repeats the parse error in
  // other words — suppress it. The parse diagnostic itself stands.
  let mut suppress_ranges = suppressed_ranges(&parsed);
  let suppress_max = sorted_range_max_ends(&mut suppress_ranges);
  let keep = |diagnostic: &Diagnostic, out: &mut Vec<Diagnostic>| {
    let suppressed = diagnostic
      .range()
      .is_some_and(|range| overlaps_any(&suppress_ranges, &suppress_max, range));
    if !suppressed {
      out.push(diagnostic.clone());
    }
  };
  let tree_with = module_item_tree_with_source_map(db, file);
  for diagnostic in &tree_with.source_map.diagnostics {
    keep(diagnostic, &mut diagnostics);
  }
  for diagnostic in &crate::resolution::resolve_module(db, package, file).diagnostics {
    keep(diagnostic, &mut diagnostics);
  }
  for item in &tree_with.tree.items {
    for diagnostic in &function_body_with_source_map(db, file, item.id())
      .source_map
      .diagnostics
    {
      keep(diagnostic, &mut diagnostics);
    }
    for diagnostic in &crate::resolution::resolve_body(db, package, file, item.id()).diagnostics {
      keep(diagnostic, &mut diagnostics);
    }
  }
  diagnostics.sort_by_key(|diagnostic| {
    diagnostic
      .range()
      .map_or(0, |range| u32::from(range.start()))
  });
  diagnostics
}
