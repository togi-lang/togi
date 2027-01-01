use super::{
  BTreeMap,
  BTreeSet,
  DUPLICATE_ITEM_CODE,
  Diagnostic,
  Item,
  JS_GLOBALS,
  MAX_DEPTH,
  ModuleItemTree,
  Param,
  TextRange,
  TextSize,
  Type,
  TypeId,
  UNRESOLVED_TYPE_CODE,
  is_js_global,
};

/// One duplicate check under an explicit key (methods key by their
/// JavaScript name, so same-named methods on different types coexist).
pub(super) fn check_keyed(
  firsts: &mut BTreeMap<String, TextRange>,
  key: &str,
  display: &str,
  range: TextRange,
  diagnostics: &mut Vec<Diagnostic>,
  reported: &mut BTreeSet<(String, u32)>,
) {
  if key.is_empty() {
    return;
  }
  match firsts.get(key) {
    Some(first) =>
      if reported.insert((display.to_owned(), u32::from(range.start()))) {
        diagnostics.push(
          Diagnostic::new(
            DUPLICATE_ITEM_CODE,
            format!("duplicate item name `{display}`"),
            range,
          )
          .with_related("first defined here", *first),
        );
      },
    None => {
      firsts.insert(key.to_owned(), range);
    },
  }
}

/// Reports a repeated name within one declared list (parameters, fields,
/// variants, generic parameters), at the second occurrence with a
/// `first defined here` related location, like [`check_keyed`]. `_` and
/// pattern placeholders bind nothing comparable and are skipped.
fn check_name_list(entries: &[(String, TextRange)], diagnostics: &mut Vec<Diagnostic>) {
  let mut firsts: BTreeMap<String, TextRange> = BTreeMap::new();
  let mut reported: BTreeSet<(String, u32)> = BTreeSet::new();
  for (name, range) in entries {
    if name == "_" || name.starts_with('$') {
      continue;
    }
    check_keyed(&mut firsts, name, name, *range, diagnostics, &mut reported);
  }
}

/// Reports duplicate generic parameter names (`<T, T>`).
fn check_generic_params(
  params: &[String],
  ranges: &[TextRange],
  fallback: TextRange,
  diagnostics: &mut Vec<Diagnostic>,
) {
  check_name_list(
    &params
      .iter()
      .enumerate()
      .map(|(index, name)| (name.clone(), ranges.get(index).copied().unwrap_or(fallback)))
      .collect::<Vec<_>>(),
    diagnostics,
  );
}

/// Reports duplicate plain parameter names in one parameter list.
/// Pattern parameters are skipped here: their bindings are checked where
/// the pattern binds (see `bind_pattern`).
pub(super) fn duplicate_param_diagnostics(
  params: &[Param],
  ranges: &[TextRange],
  fallback: TextRange,
  diagnostics: &mut Vec<Diagnostic>,
) {
  let entries: Vec<(String, TextRange)> = params
    .iter()
    .enumerate()
    .filter(|(_, param)| param.pattern_text.is_none() && param.pattern.is_none())
    .map(|(index, param)| {
      (
        param.name.clone(),
        ranges.get(index).copied().unwrap_or(fallback),
      )
    })
    .collect();
  check_name_list(&entries, diagnostics);
}

/// Duplicate item names within each namespace. A name defined once as a
/// type and once as a value (`struct Number` next to a JS-global `Number`
/// use, or a `fn` sharing a struct's name) is not a duplicate; an import
/// binding duplicates in both namespaces but is reported only once.
#[allow(
  clippy::too_many_lines,
  reason = "one duplicate check per item kind, per namespace"
)]
pub(super) fn duplicate_diagnostics(
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
) -> Vec<Diagnostic> {
  let mut diagnostics = Vec::new();
  let mut value_first: BTreeMap<String, TextRange> = BTreeMap::new();
  let mut type_first: BTreeMap<String, TextRange> = BTreeMap::new();
  let mut reported: BTreeSet<(String, u32)> = BTreeSet::new();
  for item in &tree.items {
    let item_map = map.item(item.id());
    let fallback = item_map.range;
    match item {
      Item::Function(item) => {
        // Methods live in their type's namespace (`Shape$area`):
        // two types may declare a method of the same name, and a
        // method never duplicates a plain function of its name.
        let (key, display) = item.receiver.as_ref().map_or_else(
          || (item.name.clone(), item.name.clone()),
          |receiver| {
            (
              item.js_name(),
              format!("{}::{}", receiver.base_name(), item.name),
            )
          },
        );
        check_keyed(
          &mut value_first,
          &key,
          &display,
          item_map.name.unwrap_or(fallback),
          &mut diagnostics,
          &mut reported,
        );
        duplicate_param_diagnostics(&item.params, &item_map.params, fallback, &mut diagnostics);
        check_name_list(
          &item
            .generic_params
            .iter()
            .enumerate()
            .map(|(index, name)| {
              (
                name.clone(),
                item_map
                  .generic_params
                  .get(index)
                  .copied()
                  .unwrap_or(fallback),
              )
            })
            .collect::<Vec<_>>(),
          &mut diagnostics,
        );
      },
      Item::Import(item) =>
        for (binding, range) in item.bindings.iter().zip(&item_map.imports) {
          check_keyed(
            &mut value_first,
            &binding.local,
            &binding.local,
            *range,
            &mut diagnostics,
            &mut reported,
          );
          check_keyed(
            &mut type_first,
            &binding.local,
            &binding.local,
            *range,
            &mut diagnostics,
            &mut reported,
          );
        },
      Item::Struct(item) => {
        check_keyed(
          &mut type_first,
          &item.name,
          &item.name,
          item_map.name.unwrap_or(fallback),
          &mut diagnostics,
          &mut reported,
        );
        let field_ranges = item_map.field_ranges.first();
        check_name_list(
          &item
            .fields
            .iter()
            .enumerate()
            .filter_map(|(index, field)| {
              field.name.clone().map(|name| {
                (
                  name,
                  field_ranges
                    .and_then(|ranges| ranges.get(index))
                    .copied()
                    .unwrap_or(fallback),
                )
              })
            })
            .collect::<Vec<_>>(),
          &mut diagnostics,
        );
        check_generic_params(
          &item.generic_params,
          &item_map.generic_params,
          fallback,
          &mut diagnostics,
        );
      },
      Item::Enum(item) => {
        check_keyed(
          &mut type_first,
          &item.name,
          &item.name,
          item_map.name.unwrap_or(fallback),
          &mut diagnostics,
          &mut reported,
        );
        check_name_list(
          &item
            .variants
            .iter()
            .enumerate()
            .map(|(index, variant)| {
              (
                variant.name.clone(),
                item_map
                  .variant_ranges
                  .get(index)
                  .copied()
                  .unwrap_or(fallback),
              )
            })
            .collect::<Vec<_>>(),
          &mut diagnostics,
        );
        for (index, variant) in item.variants.iter().enumerate() {
          let field_ranges = item_map.field_ranges.get(index);
          check_name_list(
            &variant
              .fields
              .iter()
              .enumerate()
              .filter_map(|(field_index, field)| {
                field.name.clone().map(|name| {
                  (
                    name,
                    field_ranges
                      .and_then(|ranges| ranges.get(field_index))
                      .copied()
                      .unwrap_or(fallback),
                  )
                })
              })
              .collect::<Vec<_>>(),
            &mut diagnostics,
          );
        }
        check_generic_params(
          &item.generic_params,
          &item_map.generic_params,
          fallback,
          &mut diagnostics,
        );
      },
      Item::TypeAlias(item) => {
        check_keyed(
          &mut type_first,
          &item.name,
          &item.name,
          item_map.name.unwrap_or(fallback),
          &mut diagnostics,
          &mut reported,
        );
        check_generic_params(
          &item.generic_params,
          &item_map.generic_params,
          fallback,
          &mut diagnostics,
        );
      },
      Item::Effect(item) => {
        check_keyed(
          &mut type_first,
          &item.name,
          &item.name,
          item_map.name.unwrap_or(fallback),
          &mut diagnostics,
          &mut reported,
        );
        check_generic_params(
          &item.generic_params,
          &item_map.generic_params,
          fallback,
          &mut diagnostics,
        );
      },
      Item::EffectAlias(item) => {
        check_keyed(
          &mut type_first,
          &item.name,
          &item.name,
          item_map.name.unwrap_or(fallback),
          &mut diagnostics,
          &mut reported,
        );
        check_generic_params(
          &item.generic_params,
          &item_map.generic_params,
          fallback,
          &mut diagnostics,
        );
      },
      Item::TopLevel(_)
      | Item::ExportNamed(_)
      | Item::ExportAll(_)
      | Item::ExportDefault(_)
      | Item::Unsupported(_) => {},
    }
  }
  diagnostics
}

/// Checks every reference type reachable from `id` against `scope` (which
/// must already contain the built-in types), reporting unresolved names.
pub(super) fn walk_type(
  types: &[Type],
  ranges: &[TextRange],
  id: TypeId,
  scope: &BTreeSet<String>,
  diagnostics: &mut Vec<Diagnostic>,
  depth: usize,
) {
  if depth > MAX_DEPTH {
    return;
  }
  let index = usize::try_from(id.0).unwrap_or(usize::MAX);
  let Some(ty) = types.get(index) else {
    return;
  };
  let range = ranges
    .get(index)
    .copied()
    .unwrap_or_else(|| TextRange::empty(TextSize::from(0)));
  match ty {
    Type::Reference { names, args } => {
      if let Some(first) = names.first()
        && !first.is_empty()
      {
        // A dotted reference (`THREE.Mesh`) resolves its first segment
        // against the JS globals too: members of extern values are JS.
        let known = scope.contains(first) || (names.len() > 1 && is_js_global(first));
        if !known {
          let mut candidates = scope.clone();
          if names.len() > 1 {
            candidates.extend(JS_GLOBALS.iter().map(|name| (*name).to_owned()));
          }
          diagnostics.push(Diagnostic::new(
            UNRESOLVED_TYPE_CODE,
            unknown_message("type", first, did_you_mean(first, &candidates)),
            range,
          ));
        }
      }
      for arg in args {
        walk_type(types, ranges, *arg, scope, diagnostics, depth + 1);
      }
    },
    Type::Tuple(elements) | Type::Union(elements) =>
      for element in elements {
        walk_type(types, ranges, *element, scope, diagnostics, depth + 1);
      },
    Type::Record(fields) => {
      let mut seen: BTreeSet<&str> = BTreeSet::new();
      for field in fields {
        if let Some(name) = field.name.as_deref()
          && !name.is_empty()
          && !seen.insert(name)
        {
          diagnostics.push(Diagnostic::new(
            DUPLICATE_ITEM_CODE,
            format!("duplicate item name `{name}`"),
            range,
          ));
        }
        walk_type(types, ranges, field.ty, scope, diagnostics, depth + 1);
      }
    },
    Type::Function {
      params,
      ret,
      effects,
    } => {
      for param in params {
        walk_type(types, ranges, *param, scope, diagnostics, depth + 1);
      }
      if let Some(ret) = ret {
        walk_type(types, ranges, *ret, scope, diagnostics, depth + 1);
      }
      walk_effect_terms(
        TypeWalk {
          types,
          ranges,
          scope,
          diagnostics,
          depth: depth + 1,
        },
        effects,
        range,
      );
    },
    Type::Refined(inner) => {
      walk_type(types, ranges, *inner, scope, diagnostics, depth + 1);
    },
    Type::Literal(_) | Type::Unsupported { .. } => {},
  }
}

/// Checks the effect terms of a row (`with Log + State<String> + e`)
/// against `scope` (which includes the native `Async`/`Js` and the
/// enclosing item's generic parameters): a lowercase term must be a
/// declared effect variable, any other term an effect or alias in
/// scope. The term's type arguments are walked like any nested type.
/// Diagnostics point at the type's range (the function type, row or
/// item being walked carries no per-term range in HIR).
pub(super) struct TypeWalk<'a> {
  pub(super) types: &'a [Type],
  pub(super) ranges: &'a [TextRange],
  pub(super) scope: &'a BTreeSet<String>,
  pub(super) diagnostics: &'a mut Vec<Diagnostic>,
  pub(super) depth: usize,
}

pub(super) fn walk_effect_terms(
  walk: TypeWalk<'_>,
  terms: &[crate::EffectTermHir],
  range: TextRange,
) {
  let TypeWalk {
    types,
    ranges,
    scope,
    diagnostics,
    depth,
  } = walk;
  if depth > MAX_DEPTH {
    return;
  }
  for term in terms {
    let name = term.name.trim();
    if name.is_empty() {
      continue;
    }
    if name
      .chars()
      .next()
      .is_some_and(|first| first.is_lowercase() || first == '_')
    {
      if !scope.contains(name) {
        diagnostics.push(Diagnostic::new(
          UNRESOLVED_TYPE_CODE,
          unknown_message("effect variable", name, None),
          range,
        ));
      }
    } else if !scope.contains(name) {
      diagnostics.push(Diagnostic::new(
        UNRESOLVED_TYPE_CODE,
        unknown_message("effect", name, did_you_mean(name, scope)),
        range,
      ));
    }
    for arg in &term.args {
      walk_type(types, ranges, *arg, scope, diagnostics, depth + 1);
    }
  }
}

pub(super) fn unknown_message(kind: &str, name: &str, suggestion: Option<String>) -> String {
  // A name's text never carries trivia into a message (ADR-0008): the
  // trimmed spelling is the only one ever spelled out.
  let name = name.trim();
  suggestion.map_or_else(
    || format!("unknown {kind} `{name}`"),
    |suggestion| format!("unknown {kind} `{name}`; did you mean `{suggestion}`?"),
  )
}

/// The closest candidate to `name` by edit distance, if close enough for a
/// typo to be plausible. The threshold is tight relative to the name
/// length — a one-letter name never gets a suggestion, a short one only a
/// one-edit neighbour — so unrelated short names (`var` → `Map`,
/// `m` → `p`) are not suggested. Ties break towards the lexicographically
/// smallest candidate, so suggestions are deterministic. Callers pass
/// only same-namespace, same-kind candidates that themselves resolve.
pub(super) fn did_you_mean(name: &str, candidates: &BTreeSet<String>) -> Option<String> {
  let name = name.trim();
  let length = name.chars().count();
  if length <= 1 {
    return None;
  }
  let threshold = if length <= 4 { 1 } else { 2 };
  let mut best: Option<(usize, &str)> = None;
  for candidate in candidates {
    let distance = edit_distance(name, candidate);
    if distance > threshold {
      continue;
    }
    match best {
      Some((best_distance, _)) if distance >= best_distance => {},
      _ => best = Some((distance, candidate.as_str())),
    }
  }
  best.map(|(_, candidate)| candidate.to_owned())
}

/// The one declared field `name` evidently means — by prefix either way
/// (`h` → `height`) or by close edit distance (`wdith` → `width`) — or
/// `None` when it matches none or several.
pub(super) fn matched_field(name: &str, declared: &[String]) -> Option<String> {
  let mut matches: BTreeSet<String> = declared
    .iter()
    .filter(|field| field.starts_with(name) || name.starts_with(field.as_str()))
    .cloned()
    .collect();
  let candidates: BTreeSet<String> = declared.iter().cloned().collect();
  if let Some(suggestion) = did_you_mean(name, &candidates) {
    matches.insert(suggestion);
  }
  (matches.len() == 1).then(|| matches.into_iter().next().expect("one match"))
}

pub(super) fn edit_distance(left: &str, right: &str) -> usize {
  strsim::levenshtein(left, right)
}

/// The edit-distance threshold for suggestions to `name`: none for a
/// one-character name, one edit up to four characters, two beyond.
pub(super) fn suggestion_threshold(name: &str) -> Option<usize> {
  let length = name.chars().count();
  if length <= 1 {
    None
  } else {
    Some(if length <= 4 { 1 } else { 2 })
  }
}

/// Consider `candidate` as a suggestion for the trimmed `name`, keeping
/// the closest match and breaking ties towards the lexicographically
/// smallest candidate like [`did_you_mean`].
pub(super) fn consider_candidate(
  name: &str,
  candidate: &str,
  threshold: usize,
  best: &mut Option<(usize, String)>,
) {
  let name_length = name.chars().count();
  let candidate_length = candidate.chars().count();
  if name_length.abs_diff(candidate_length) > threshold {
    return;
  }
  let distance = edit_distance(name, candidate);
  if distance > threshold {
    return;
  }
  let replace = match best {
    None => true,
    Some((best_distance, best_candidate)) =>
      distance < *best_distance
        || (distance == *best_distance && candidate < best_candidate.as_str()),
  };
  if replace {
    *best = Some((distance, candidate.to_owned()));
  }
}

/// A candidate set indexed by the strings within two character deletions
/// of each candidate (a symmetric-delete index): a query only visits
/// candidates that can be within edit distance two, so looking up a
/// suggestion does not scan every name in scope. Exact results match
/// [`did_you_mean`], including its lexical tie-break.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SuggestionIndex {
  candidates: Vec<String>,
  deletions: BTreeMap<String, Vec<u32>>,
}

impl SuggestionIndex {
  pub(super) fn new<'a>(candidates: impl IntoIterator<Item = &'a str>) -> Self {
    let candidates: Vec<String> = candidates
      .into_iter()
      .map(str::to_owned)
      .collect::<BTreeSet<_>>()
      .into_iter()
      .collect();
    let mut deletions: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
      let mut variants = BTreeSet::new();
      deletion_variants(candidate, 2, &mut variants);
      let index = u32::try_from(index).unwrap_or(u32::MAX);
      for variant in variants {
        deletions.entry(variant).or_default().push(index);
      }
    }
    Self {
      candidates,
      deletions,
    }
  }

  /// The closest candidate to an already-trimmed `name` within
  /// `threshold` edits, so a query combining several indexes neither
  /// re-trims nor recomputes the threshold per index. Callers who
  /// need both can trim once and pass [`suggestion_threshold`]'s result.
  pub(super) fn best_trimmed(&self, name: &str, threshold: usize) -> Option<(usize, String)> {
    let mut query_variants = BTreeSet::new();
    deletion_variants(name, threshold, &mut query_variants);
    let mut best: Option<(usize, String)> = None;
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    for variant in &query_variants {
      let Some(indices) = self.deletions.get(variant) else {
        continue;
      };
      for &index in indices {
        if !seen.insert(index) {
          continue;
        }
        let Some(candidate) = self.candidates.get(index as usize) else {
          continue;
        };
        consider_candidate(name, candidate, threshold, &mut best);
      }
    }
    best
  }
}

fn deletion_variants(text: &str, depth: usize, out: &mut BTreeSet<String>) {
  out.insert(text.to_owned());
  if depth == 0 {
    return;
  }
  let chars: Vec<char> = text.chars().collect();
  for index in 0 .. chars.len() {
    let mut next = String::with_capacity(text.len());
    next.extend(&chars[.. index]);
    next.extend(&chars[index + 1 ..]);
    deletion_variants(&next, depth - 1, out);
  }
}

/// Whether `name` starts with an uppercase letter (`PascalCase`, ADR-0022):
/// in a pattern such a name always denotes a variant or constant.
pub(super) fn is_pascal_case(name: &str) -> bool {
  name.chars().next().is_some_and(char::is_uppercase)
}
