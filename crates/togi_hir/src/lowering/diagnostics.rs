use super::{
  AMBIGUOUS_VARIANT_CODE,
  AstNode,
  Db,
  Diagnostic,
  Package,
  SourceFile,
  TextRange,
  TextSize,
  TogiModule,
  UNKNOWN_VARIANT_CODE,
  UNRESOLVED_NAME_CODE,
  UNRESOLVED_TYPE_CODE,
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
  // An interpolation that parses but does not resolve (`'.btn { display }'`)
  // was probably literal text: its inner diagnostics become one report at
  // the `{` (ADR-0008), exactly as the parser does for a failed parse.
  replace_failed_interpolations(&parsed, file.text(db), &mut diagnostics);
  diagnostics.sort_by_key(|diagnostic| {
    diagnostic
      .range()
      .map_or(0, |range| u32::from(range.start()))
  });
  diagnostics
}

/// Diagnostic codes that mean an interpolation expression did not resolve.
pub(super) const RESOLUTION_CODES: &[&str] = &[
  UNRESOLVED_NAME_CODE,
  UNRESOLVED_TYPE_CODE,
  UNKNOWN_VARIANT_CODE,
  AMBIGUOUS_VARIANT_CODE,
];

/// One interpolation whose expression failed to resolve: its `{`, its
/// expression's range, the whole string's range, and how many elements the
/// string has.
pub(super) struct FailedInterpolation {
  pub(super) brace: TextRange,
  pub(super) expression: TextRange,
  pub(super) string: TextRange,
  pub(super) elements: usize,
  /// Whether the raw-string fix applies (plain single-quoted strings only;
  /// a multi-line string gets the `\{` fix).
  pub(super) single_line: bool,
}

/// Replaces unresolved-name-style diagnostics inside a single-quoted
/// string's interpolation with one brace diagnostic (its fix rewrites the
/// string as raw when nothing else in it interpolates or escapes, and
/// escapes this one brace otherwise). Nested failures keep only the
/// innermost, so a string reports one brace per literal-text mistake.
pub(super) fn replace_failed_interpolations(
  parsed: &togi_db::ParsedFile,
  source: &str,
  diagnostics: &mut Vec<Diagnostic>,
) {
  let Some(module) = parsed.module() else {
    return;
  };
  let failed = failed_interpolations(&module, diagnostics);
  if failed.is_empty() {
    return;
  }
  diagnostics.retain(|diagnostic| {
    !(is_resolution_failure(diagnostic)
      && diagnostic.range().is_some_and(|range| {
        failed
          .iter()
          .any(|candidate| range_inside(range, candidate.expression))
      }))
  });
  for candidate in &failed {
    diagnostics.push(brace_diagnostic(candidate, source));
  }
}

pub(super) fn is_resolution_failure(diagnostic: &Diagnostic) -> bool {
  RESOLUTION_CODES.contains(&diagnostic.code())
}

pub(super) fn range_inside(range: TextRange, outer: TextRange) -> bool {
  range.start() >= outer.start() && range.end() <= outer.end()
}

/// Every interpolation in `module` whose expression carries a resolution
/// failure, keeping only innermost ones (an outer interpolation whose only
/// failure is a nested string's brace reports at the inner brace).
pub(super) fn failed_interpolations(
  module: &TogiModule,
  diagnostics: &[Diagnostic],
) -> Vec<FailedInterpolation> {
  use togi_syntax::TogiSyntaxKind::{TOGI_STRING_HEAD, TOGI_TEMPLATE_EXPRESSION};

  let mut failed: Vec<FailedInterpolation> = Vec::new();
  for node in module.syntax().descendants() {
    if node.kind() != TOGI_TEMPLATE_EXPRESSION {
      continue;
    }
    let Some(template) = togi_syntax::TogiTemplateExpression::cast(node) else {
      continue;
    };
    let Ok(head) = template.head() else {
      continue;
    };
    // Backtick templates already carry their habit diagnostic, so their
    // interpolations keep their own errors.
    if head.text_trimmed().starts_with('`') {
      continue;
    }
    let single_line = head.kind() == TOGI_STRING_HEAD;
    let string_range = template.range();
    // Not the infallible `elements()` accessor: a depth-truncated
    // template has no element-list slot and the accessor panics.
    let element_list: Vec<togi_syntax::TogiTemplateElement> = template
      .syntax()
      .children()
      .find(|child| child.kind() == togi_syntax::TogiSyntaxKind::TOGI_TEMPLATE_ELEMENT_LIST)
      .and_then(togi_syntax::TogiTemplateElementList::cast)
      .map_or_else(Vec::new, |list| (&list).into_iter().collect());
    let mut elements = Vec::new();
    for element in &element_list {
      elements.push(element);
    }
    let mut prev_chunk_end = head.text_range().end();
    for element in &elements {
      let brace = TextRange::new(prev_chunk_end - TextSize::from(1_u32), prev_chunk_end);
      if let Ok(expression) = element.expression()
        && let Some(chunk) = element.chunk().ok()
      {
        let expression_range = expression.range();
        if diagnostics.iter().any(|diagnostic| {
          is_resolution_failure(diagnostic)
            && diagnostic
              .range()
              .is_some_and(|range| range_inside(range, expression_range))
        }) {
          failed.push(FailedInterpolation {
            brace,
            expression: expression_range,
            string: string_range,
            elements: elements.len(),
            single_line,
          });
        }
        prev_chunk_end = chunk.text_range().end();
      }
    }
  }
  let keep: Vec<bool> = failed
    .iter()
    .enumerate()
    .map(|(index, candidate)| {
      !failed.iter().enumerate().any(|(other_index, other)| {
        other_index != index && range_inside(other.brace, candidate.expression)
      })
    })
    .collect();
  failed
    .into_iter()
    .zip(keep)
    .filter_map(|(candidate, keep)| keep.then_some(candidate))
    .collect()
}

/// The brace diagnostic for one [`FailedInterpolation`]: its fix rewrites
/// the string as raw when nothing else in it interpolates or escapes (and
/// no `'` would end the raw string early), and escapes this one brace
/// otherwise.
pub(super) fn brace_diagnostic(candidate: &FailedInterpolation, source: &str) -> Diagnostic {
  let (start, end) = (
    usize::from(candidate.string.start()),
    usize::from(candidate.string.end()),
  );
  let interior = if end >= start + 2 {
    source.get(start + 1 .. end - 1).unwrap_or("")
  } else {
    ""
  };
  let raw_ok = candidate.single_line
    && candidate.elements == 1
    && !interior.contains('\\')
    && !interior.contains('\'');
  let (message, replacement, at) = if raw_ok {
    (
      "rewrite the string as a raw string `r'…'`",
      "r",
      candidate.string.start(),
    )
  } else {
    ("escape the `{` as `\\{`", "\\", candidate.brace.start())
  };
  Diagnostic::new(
    togi_syntax::BRACE_INTERPOLATION_CODE,
    togi_syntax::BRACE_INTERPOLATION_MESSAGE,
    candidate.brace,
  )
  .with_fix(togi_syntax::Fix {
    safety: togi_syntax::FixSafety::Exact,
    message: message.to_owned(),
    edits: vec![togi_syntax::TextEdit {
      range: TextRange::empty(at),
      replacement: replacement.to_owned(),
    }],
  })
}
