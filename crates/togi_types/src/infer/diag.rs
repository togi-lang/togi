use togi_db::{
  ASSIGN_TO_IMMUTABLE_CODE,
  HABIT_NEW_COLLECTION_CODE,
  INVALID_METHOD_RECEIVER_CODE,
  MUTABLE_CAPTURE_CODE,
};

use super::{
  AMBIGUOUS_VARIANT_CODE,
  ARRAY_PATTERN_ON_TUPLE_CODE,
  BTreeMap,
  BodyTypes,
  ConstructorTarget,
  Db,
  Diagnostic,
  EdgeEffect,
  EffectExplanation,
  EffectOriginKind,
  ExprId,
  Fix,
  FixSafety,
  HABIT_AS_CAST_CODE,
  IssueAt,
  Item,
  ItemId,
  MISSING_ANNOTATION_CODE,
  MISSING_AWAIT_CODE,
  MISSING_EFFECTS_CODE,
  MISSING_RETURN_TYPE_CODE,
  NEEDLESS_AWAIT_CODE,
  Package,
  PatternId,
  RETURN_EFFECT_VAR_CODE,
  RelatedLocation,
  SourceFile,
  TUPLE_INDEX_CODE,
  TextEdit,
  TextRange,
  TextSize,
  TypeData,
  UNHANDLED_EFFECT_CODE,
  contains_unknown,
  declares_var,
  effect_decl,
  enum_variants,
  explain_declared,
  infer_body,
  item_signature,
  qualified_variant_name,
  struct_fields,
  union_rows,
  writes::with_write_root,
};

/// The signature diagnostics of one item (missing annotations, cyclic
/// aliases), with CST ranges.
#[salsa::tracked(returns(clone))]
#[allow(
  clippy::too_many_lines,
  reason = "the fix construction per diagnostic code"
)]
pub fn signature_diagnostics(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> Vec<Diagnostic> {
  let with = togi_hir::module_item_tree_with_source_map(db, file);
  let Some(item_map) = with.source_map.items.get(item.index()) else {
    return Vec::new();
  };
  let issues = match with.tree.items.get(item.index()) {
    Some(Item::Function(_)) => item_signature(db, package, file, item).issues.clone(),
    Some(Item::Struct(_)) => struct_fields(db, package, file, item).issues,
    Some(Item::Enum(_)) => enum_variants(db, package, file, item).issues,
    Some(Item::TypeAlias(_)) =>
      crate::signatures::type_alias_target(db, package, file, item).issues,
    Some(Item::Effect(_)) => effect_decl(db, package, file, item).issues,
    _ => Vec::new(),
  };
  let text = file.text(db).to_owned();
  let mut diagnostics: Vec<Diagnostic> = issues
    .iter()
    .map(|issue| {
      let range = match issue.at {
        IssueAt::Param(index) => item_map
          .params
          .get(index as usize)
          .copied()
          .unwrap_or(item_map.range),
        IssueAt::Receiver => item_map
          .receiver
          .unwrap_or_else(|| item_map.name.unwrap_or(item_map.range)),
        _ => item_map.name.unwrap_or(item_map.range),
      };
      let mut diagnostic = Diagnostic::new(issue.code.clone(), issue.message.clone(), range);
      // Fixes (ticket 02): when the body determines the missing type
      // uniquely, offer to insert it. The inferred types come from
      // the body's own inference, so applying the fix always
      // type-checks against the body that produced it.
      if issue.code == MISSING_ANNOTATION_CODE
        && let IssueAt::Param(index) = issue.at
        && let Some(param_range) = item_map.params.get(index as usize).copied()
        && let Some(param_ty) = infer_body(db, package, file, item)
          .param_types
          .get(index as usize)
          .filter(|ty| !contains_unknown(ty))
      {
        diagnostic = diagnostic.with_fix(Fix {
          safety: FixSafety::Exact,
          message: format!("add type annotation `: {param_ty}`"),
          edits: vec![TextEdit {
            range: TextRange::empty(param_range.end()),
            replacement: format!(": {param_ty}"),
          }],
        });
      }
      if issue.code == INVALID_METHOD_RECEIVER_CODE
        && matches!(issue.at, IssueAt::Param(0))
        && let Some(param_range) = item_map.params.first().copied()
        && let Some(togi_hir::Item::Function(fn_item)) = with.tree.items.get(item.index())
        && fn_item.receiver.is_some()
        && fn_item
          .params
          .first()
          .is_some_and(|param| param.name == "self" && param.ty.is_some())
      {
        let plain = if fn_item.params.first().is_some_and(|param| param.mutable) {
          "mut self"
        } else {
          "self"
        };
        if let Some(range) = self_annotation_range(&text, param_range) {
          diagnostic = diagnostic.with_fix(Fix {
            safety: FixSafety::Exact,
            message: format!("remove the redundant annotation: write `{plain}`"),
            edits: vec![TextEdit {
              range,
              replacement: plain.to_owned(),
            }],
          });
        }
      }
      if issue.code == MISSING_RETURN_TYPE_CODE
        && let Some(return_ty) = infer_body(db, package, file, item)
          .return_type
          .clone()
          .filter(|ty| !contains_unknown(ty))
        && let Some(at) = return_type_insert_position(&text, item_map)
      {
        diagnostic = diagnostic.with_fix(Fix {
          safety: FixSafety::Exact,
          message: format!("add return type `-> {return_ty}`"),
          edits: vec![TextEdit {
            range: TextRange::empty(at),
            replacement: format!(" -> {return_ty}"),
          }],
        });
      }
      diagnostic
    })
    .collect();
  diagnostics.sort_by_key(|diagnostic| {
    diagnostic
      .range()
      .map_or(0, |range| u32::from(range.start()))
  });
  diagnostics
}

/// The body-inference diagnostics of one item, with CST ranges.
#[salsa::tracked(returns(clone))]
#[allow(
  clippy::too_many_lines,
  reason = "the fix construction per diagnostic code"
)]
pub fn infer_body_diagnostics(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> Vec<Diagnostic> {
  let types = infer_body(db, package, file, item);
  if types.issues.is_empty() {
    return Vec::new();
  }
  let with = togi_hir::function_body_with_source_map(db, file, item);
  let map = &with.source_map;
  // The fix for an ambiguous bare variant (ADR-0023) qualifies it as
  // the first candidate; the candidate sets live in resolution.
  let resolved = togi_hir::resolve_body(db, package, file, item);
  let expr_candidates: BTreeMap<ExprId, Vec<ConstructorTarget>> =
    resolved.expr_candidates.iter().cloned().collect();
  let pattern_candidates: BTreeMap<PatternId, Vec<ConstructorTarget>> =
    resolved.pattern_candidates.iter().cloned().collect();
  // The missing-effects fix needs the item's signature ranges (its
  // declared row, or where a row would be inserted).
  let tree_with = togi_hir::module_item_tree_with_source_map(db, file);
  let item_map = tree_with.source_map.items.get(item.index());
  let return_type_range = match tree_with.tree.items.get(item.index()) {
    Some(Item::Function(f)) => f.return_type.map(|id| tree_with.source_map.type_range(id)),
    _ => None,
  };
  let empty = TextRange::empty(TextSize::from(0));
  let origins = issue_origins(db, package, file, item, types);
  let mut root_ranges = None;
  let mut diagnostics: Vec<Diagnostic> = types
    .issues
    .iter()
    .zip(origins)
    .map(|(issue, origins)| {
      let range = match issue.at {
        IssueAt::Expr(id) => map.expr_ranges.get(id.index()).copied().unwrap_or(empty),
        IssueAt::Pattern(id) => map.pattern_ranges.get(id.index()).copied().unwrap_or(empty),
        IssueAt::BodyType(id) => map.type_ranges.get(id.index()).copied().unwrap_or(empty),
        IssueAt::Param(index) => map
          .param_ranges
          .get(index as usize)
          .copied()
          .unwrap_or(empty),
        IssueAt::ClosureParam { expr, index } if issue.code == MISSING_ANNOTATION_CODE => map
          .closure_param_ranges
          .get(expr.index())
          .and_then(|ranges| ranges.get(index as usize).copied())
          .unwrap_or_else(|| map.expr_ranges.get(expr.index()).copied().unwrap_or(empty)),
        IssueAt::ClosureParam { expr, .. } =>
          map.expr_ranges.get(expr.index()).copied().unwrap_or(empty),
        IssueAt::Item if issue.code == MISSING_EFFECTS_CODE => item_map
          .and_then(|item_map| item_map.name)
          .or_else(|| map.expr_ranges.first().copied())
          .unwrap_or(empty),
        IssueAt::Item if issue.code == RETURN_EFFECT_VAR_CODE => return_type_range
          .or_else(|| map.expr_ranges.first().copied())
          .unwrap_or(empty),
        IssueAt::Receiver | IssueAt::Item => map.expr_ranges.first().copied().unwrap_or(empty),
      };
      // A habit-as-cast issue points at the cast argument alone
      // (`u` in `u as String`); span the whole cast construct,
      // through the asserted type when one was recorded.
      let range = if issue.code == HABIT_AS_CAST_CODE
        && let IssueAt::Expr(id) = issue.at
        // Several casts may wrap one argument (`u as String as
        // String` records both against `u`): span the outermost,
        // i.e. the cast whose asserted type ends widest.
        && let Some(cast) = with
          .body
          .casts
          .iter()
          .filter(|cast| cast.argument == id)
          .max_by_key(|cast| {
            cast.ty
              .and_then(|ty| map.type_ranges.get(ty.index()))
              .map_or(0, |ty_range| u32::from(ty_range.end()))
          })
        && let Some(ty) = cast.ty
        && let Some(ty_range) = map.type_ranges.get(ty.index())
        && ty_range.end() >= range.start()
      {
        TextRange::new(range.start(), ty_range.end())
      } else {
        range
      };
      let mut diagnostic = if issue.warning {
        Diagnostic::warning(issue.code.clone(), issue.message.clone(), range)
      } else {
        Diagnostic::new(issue.code.clone(), issue.message.clone(), range)
      };
      if issue.code == HABIT_AS_CAST_CODE {
        diagnostic = diagnostic.with_hint(
          "convert the value explicitly: write a conversion function \
           (`fn toInt(value) -> Int = …`) or `Type::from(value)`, and call that; \
           `as` is only allowed inside `unsafe { … }` or as an argument to an extern (JS) call (ADR-0004)",
        );
      }
      if issue.code == MISSING_EFFECTS_CODE
        && let Some(item_map) = item_map
        && let Some(performed) = &types.effect_row
      {
        // The fix writes the full inferred row (union with any
        // declared row), sorted with the natives last. It is only a
        // suggestion: the other way to resolve the diagnostic is to
        // remove the code that performs the effect, so a tool must not
        // widen the signature without a reason (ADR-0038).
        let declared = item_signature(db, package, file, item).effects.clone();
        let merged = declared.as_ref().map_or_else(
          || performed.clone(),
          |declared| union_rows(declared, performed),
        );
        let row_text = merged.display();
        if !row_text.is_empty() {
          let fix = item_map.effects.map_or_else(
            || {
              item_map.signature_tail.map(|tail| Fix {
                safety: FixSafety::Suggestion,
                message: format!("declare the row `with {row_text}`"),
                edits: vec![TextEdit {
                  range: TextRange::empty(tail.end()),
                  replacement: format!(" with {row_text}"),
                }],
              })
            },
            |row_range| {
              Some(Fix {
                safety: FixSafety::Suggestion,
                message: format!("declare the row `with {row_text}`"),
                edits: vec![TextEdit {
                  range: row_range,
                  replacement: format!("with {row_text}"),
                }],
              })
            },
          );
          if let Some(fix) = fix {
            diagnostic = diagnostic.with_fix(fix);
          }
        }
      }
      if issue.code == MISSING_AWAIT_CODE {
        diagnostic = diagnostic.with_fix(Fix {
          safety: FixSafety::Exact,
          message: "add `.await`".to_owned(),
          edits: vec![TextEdit {
            range: TextRange::empty(range.end()),
            replacement: ".await".to_owned(),
          }],
        });
      }
      if issue.code == NEEDLESS_AWAIT_CODE && u32::from(range.end()) >= 6 {
        diagnostic = diagnostic.with_fix(Fix {
          safety: FixSafety::Exact,
          message: "remove the needless `.await`".to_owned(),
          edits: vec![TextEdit {
            range: TextRange::new(TextSize::from(u32::from(range.end()) - 6), range.end()),
            replacement: String::new(),
          }],
        });
      }
      if issue.code == TUPLE_INDEX_CODE
        && let IssueAt::Expr(index_id) = issue.at
      {
        // `pair[0]` -> `pair.0`: replace `[` with `.` and drop `]`.
        let text = file.text(db).to_owned();
        let index_expr = with
          .body
          .exprs
          .iter()
          .enumerate()
          .find_map(|(position, expr)| match expr {
            togi_hir::Expr::Index { object, index } if *index == index_id => {
              // Only a plain integer literal index rewrites exactly to
              // `.N`; compound/non-literal indexes (`pair[i]`,
              // `pair[0 + 1]`, `pair[-1]`, `pair['0']`, `pair[1.0]`) get
              // no machine-applicable fix.
              match with.body.exprs.get(index_id.index()) {
                Some(togi_hir::Expr::NumberLiteral(raw))
                  if togi_hir::parse_tuple_index(raw).is_some() => {},
                _ => return None,
              }
              let whole = map.expr_ranges.get(position).copied()?;
              let object_range = map.expr_ranges.get(object.index()).copied()?;
              Some((whole, object_range))
            },
            _ => None,
          });
        if let Some((whole, object_range)) = index_expr {
          let bytes = text.as_bytes();
          let open = (usize::from(object_range.end()) .. usize::from(range.start()))
            .find(|at| bytes.get(*at) == Some(&b'['));
          let close = (usize::from(range.end()) .. usize::from(whole.end()))
            .find(|at| bytes.get(*at) == Some(&b']'));
          if let (Some(open), Some(close)) = (open, close) {
            let size = |at: usize| TextSize::from(u32::try_from(at).unwrap_or(u32::MAX));
            diagnostic = diagnostic.with_fix(Fix {
              safety: FixSafety::Exact,
              message: "rewrite tuple indexing as `.N`".to_owned(),
              edits: vec![
                TextEdit {
                  range: TextRange::new(size(open), size(open + 1)),
                  replacement: ".".to_owned(),
                },
                TextEdit {
                  range: TextRange::new(size(close), size(close + 1)),
                  replacement: String::new(),
                },
              ],
            });
          }
        }
      }
      if issue.code == ARRAY_PATTERN_ON_TUPLE_CODE
        && let IssueAt::Pattern(pattern_id) = issue.at
        && let Some(togi_hir::Pattern::Array(elems)) =
          with.body.patterns.get(pattern_id.index()).cloned()
        && !elems
          .iter()
          .any(|elem| matches!(elem, togi_hir::ArrayPatternElement::Rest(_)))
      {
        // `[a, b]` -> `(a, b)`: swap the brackets (a rest element
        // has no tuple-pattern spelling to offer, so it gets none).
        let text = file.text(db).to_owned();
        let bytes = text.as_bytes();
        let (start, end) = (usize::from(range.start()), usize::from(range.end()));
        if bytes.get(start) == Some(&b'[') && bytes.get(end.saturating_sub(1)) == Some(&b']') {
          let size = |at: usize| TextSize::from(u32::try_from(at).unwrap_or(u32::MAX));
          diagnostic = diagnostic.with_fix(Fix {
            safety: FixSafety::Exact,
            message: "rewrite the array pattern as a tuple pattern".to_owned(),
            edits: vec![
              TextEdit {
                range: TextRange::new(size(start), size(start + 1)),
                replacement: "(".to_owned(),
              },
              TextEdit {
                range: TextRange::new(size(end - 1), size(end)),
                replacement: ")".to_owned(),
              },
            ],
          });
        }
      }
      if issue.code == HABIT_NEW_COLLECTION_CODE
        && let IssueAt::Expr(new_id) = issue.at
        && let Some(togi_hir::Expr::New { callee, args }) = with.body.exprs.get(new_id.index())
        && let Some(callee_range) = map.expr_ranges.get(callee.index()).copied()
        && let Some(name) = match with.body.exprs.get(callee.index()) {
          Some(togi_hir::Expr::Name(name)) if name == "Map" || name == "Set" => {
            Some(name.clone())
          },
          _ => None,
        }
        && new_collection_rewrite_is_safe(name.as_str(), args, &with.body, types)
      {
        diagnostic = diagnostic.with_fix(Fix {
          safety: FixSafety::Exact,
          message: format!("rewrite as `{name}::new(...)`"),
          edits: vec![TextEdit {
            range: TextRange::new(range.start(), callee_range.end()),
            replacement: format!("{name}::new"),
          }],
        });
      }
      if issue.code == AMBIGUOUS_VARIANT_CODE {
        let candidates = match issue.at {
          IssueAt::Expr(id) => expr_candidates.get(&id),
          IssueAt::Pattern(id) => pattern_candidates.get(&id),
          _ => None,
        };
        if let Some(first) = candidates.and_then(|candidates| candidates.first()) {
          let qualified = qualified_variant_name(first);
          diagnostic = diagnostic.with_fix(Fix {
            safety: FixSafety::Suggestion,
            message: format!("qualify the variant as `{qualified}`"),
            edits: vec![TextEdit {
              range,
              replacement: qualified,
            }],
          });
        }
      }
      if (issue.code == ASSIGN_TO_IMMUTABLE_CODE || issue.code == MUTABLE_CAPTURE_CODE)
        && let IssueAt::Expr(id) = issue.at
      {
        let ranges = root_ranges
          .get_or_insert_with(|| togi_hir::write_root_ranges(db, package, file, item));
        diagnostic = with_write_root(diagnostic, &with.body, id, &resolved.write_roots, ranges);
      }
      with_origins(diagnostic, origins)
    })
    .collect();
  diagnostics.sort_by_key(|diagnostic| {
    diagnostic
      .range()
      .map_or(0, |range| u32::from(range.start()))
  });
  diagnostics
}

/// Whether rewriting `new Map(…)`/`new Set(…)` to `Map::new(…)`/`Set::new(…)`
/// is exact: no argument, or one argument whose inferred type `::new`
/// accepts unchanged (tuple pairs or a `Map` for `Map`, an `Array` or a
/// `Set` for `Set`). JavaScript nested-array entries (`[['a', 1]]`) are
/// not exact — `Map::new` wants tuple pairs — so they get no fix.
fn new_collection_rewrite_is_safe(
  name: &str,
  args: &[ExprId],
  body: &togi_hir::Body,
  types: &BodyTypes,
) -> bool {
  match args {
    [] => true,
    [arg] => {
      if matches!(body.exprs.get(arg.index()), Some(togi_hir::Expr::Spread(_))) {
        return false;
      }
      let Some(arg_ty) = types
        .expr_types
        .iter()
        .find_map(|(id, ty)| (*id == *arg).then(|| ty.clone()))
      else {
        return false;
      };
      match (name, arg_ty.data()) {
        ("Set", TypeData::Array(_) | TypeData::Set(_)) | ("Map", TypeData::Map(..)) => true,
        ("Map", TypeData::Array(elem)) => {
          matches!(elem.data(), TypeData::Tuple(elems) if elems.len() == 2)
        },
        _ => false,
      }
    },
    _ => false,
  }
}

/// The origin chains of the effects that each issue of `types` reports,
/// parallel to its issues. Only the two effect codes have chains, and a
/// body is checked again only if it has an issue with one of them.
fn issue_origins(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
  types: &BodyTypes,
) -> Vec<Vec<EffectExplanation>> {
  let mut origins = vec![Vec::new(); types.issues.len()];
  let Some(performed) = &types.effect_row else {
    return origins;
  };
  let issues_with = |code: &'static str| {
    types
      .issues
      .iter()
      .enumerate()
      .filter(move |(_, issue)| issue.code == code)
      .map(|(index, _)| index)
  };
  // One issue reports every effect that the declared row lacks.
  if let Some(index) = issues_with(MISSING_EFFECTS_CODE).next() {
    let declared = item_signature(db, package, file, item)
      .effects
      .clone()
      .unwrap_or_default();
    let missing: Vec<EdgeEffect> = performed
      .effects
      .iter()
      .filter(|app| !declared.contains_decl(&app.decl))
      .map(|app| EdgeEffect::Declared(app.decl.clone()))
      .chain(
        performed
          .vars
          .iter()
          .filter(|var| !declares_var(&declared, var))
          .filter_map(|var| var.param_name())
          .map(|name| EdgeEffect::Variable(name.to_owned())),
      )
      .collect();
    origins[index] = explain_declared(db, package, file, item, &missing)
      .into_iter()
      .map(|(_, explanation)| explanation)
      .collect();
  }
  // Each non-native application of the performed row has its own issue,
  // in row order.
  let unhandled: Vec<usize> = issues_with(UNHANDLED_EFFECT_CODE).collect();
  if !unhandled.is_empty() {
    let effects: Vec<EdgeEffect> = performed
      .effects
      .iter()
      .filter(|app| !app.is_native())
      .map(|app| EdgeEffect::Declared(app.decl.clone()))
      .collect();
    let explanations = explain_declared(db, package, file, item, &effects);
    for (index, effect) in unhandled.into_iter().zip(&effects) {
      origins[index] = explanations
        .iter()
        .filter(|(explained, _)| explained == effect)
        .map(|(_, explanation)| explanation.clone())
        .collect();
    }
  }
  origins
}

/// The most steps that a diagnostic shows for one chain. A longer chain
/// keeps the same number of steps at its start and at its end.
const MAX_DIAGNOSTIC_STEPS: usize = 8;

/// Adds the steps of each chain to `diagnostic` as related locations, at
/// most [`MAX_DIAGNOSTIC_STEPS`] for each chain.
fn with_origins(mut diagnostic: Diagnostic, origins: Vec<EffectExplanation>) -> Diagnostic {
  for explanation in origins {
    let effect = &explanation.effect;
    for chain in &explanation.chains {
      // The code frame of the diagnostic already shows this operation. A
      // chain starts in the body that the diagnostic is about, so its first
      // step is in the same file.
      if let [step] = chain.as_slice()
        && step.kind == EffectOriginKind::Operation
        && diagnostic.range() == Some(step.range)
      {
        continue;
      }
      let omitted = chain.len().saturating_sub(MAX_DIAGNOSTIC_STEPS);
      let first_omitted = MAX_DIAGNOSTIC_STEPS / 2;
      let resumed = first_omitted + omitted;
      for (index, step) in chain.iter().enumerate() {
        if (first_omitted .. resumed).contains(&index) {
          continue;
        }
        let verb = if index + 1 == chain.len() {
          "originates"
        } else {
          "propagates"
        };
        let note = if omitted > 0 && index == resumed {
          let steps = if omitted == 1 { "step" } else { "steps" };
          format!(" ({omitted} intermediate {steps} omitted; run `sumu why` for the full chain)")
        } else {
          String::new()
        };
        diagnostic = diagnostic.with_related_location(RelatedLocation::with_file(
          format!("`{effect}` {verb} here: {}{note}", step.describe()),
          step.file.clone(),
          step.range,
        ));
      }
    }
  }
  diagnostic
}

/// The range of a `self` parameter with its annotation (`mut self: Pair<T>`),
/// from an optional `mut` through the end of the annotated type. The
/// parameter's own range covers only the `self` name token.
fn self_annotation_range(text: &str, param_range: TextRange) -> Option<TextRange> {
  let bytes = text.as_bytes();
  let mut start = usize::from(param_range.start());
  let mut look = start;
  while look > 0 && bytes[look - 1].is_ascii_whitespace() {
    look -= 1;
  }
  if look >= 3
    && &text[look - 3 .. look] == "mut"
    && (look == 3 || !bytes[look - 4].is_ascii_alphanumeric() && bytes[look - 4] != b'_')
  {
    start = look - 3;
  }
  let mut stack: Vec<char> = Vec::new();
  let mut end = usize::from(param_range.end());
  for (offset, ch) in text[usize::from(param_range.end()) ..].char_indices() {
    let at = usize::from(param_range.end()) + offset;
    match ch {
      '<' | '(' | '[' | '{' => stack.push(ch),
      '>' =>
        if stack.last() == Some(&'<') {
          stack.pop();
        },
      ')' | ']' | '}' => {
        if stack.is_empty() {
          break;
        }
        stack.pop();
      },
      ',' if stack.is_empty() => break,
      _ => {},
    }
    end = at + ch.len_utf8();
  }
  while end > start && bytes[end - 1].is_ascii_whitespace() {
    end -= 1;
  }
  let start_size = TextSize::from(u32::try_from(start).ok()?);
  let end_size = TextSize::from(u32::try_from(end).ok()?);
  Some(TextRange::new(start_size, end_size))
}

/// The byte position just after a function's parameter list — where a
/// `-> Type` fix inserts. With parameters, that is the `)` following
/// the last one; without, the `)` after the opening `(`.
pub(super) fn return_type_insert_position(
  text: &str,
  item_map: &togi_hir::ItemSourceMap,
) -> Option<TextSize> {
  let bytes = text.as_bytes();
  let from = if let Some(last) = item_map.params.last() {
    u32::from(last.end()) as usize
  } else {
    let name_end = u32::from(item_map.name?.end()) as usize;
    let mut open = name_end;
    while open < bytes.len() && bytes[open] != b'(' {
      open += 1;
    }
    if open >= bytes.len() {
      return None;
    }
    open
  };
  let mut at = from;
  while at < bytes.len() && bytes[at] != b')' {
    at += 1;
  }
  if at >= bytes.len() {
    return None;
  }
  u32::try_from(at + 1).ok().map(TextSize::from)
}
