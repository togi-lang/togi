use std::ops::Deref;

use super::{
  BTreeMap,
  BTreeSet,
  ConstructorKind,
  ConstructorTarget,
  DeclKey,
  EffectApp,
  EffectRow,
  EffectVar,
  ExprId,
  ExternProvenance,
  ItemId,
  PendingEdge,
  PropagateKind,
  TaintSlot,
  Type,
  TypeData,
  expr::JsConversion,
};

/// Whether `ty` mentions `Unknown` anywhere (an inferred binding type
/// with an undetermined part is not reused across items: it would
/// freeze a variable that should unify at each use).
pub(super) fn contains_unknown(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Unknown => true,
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => contains_unknown(elem),
    TypeData::Map(a, b) => contains_unknown(a) || contains_unknown(b),
    TypeData::Tuple(elems) => elems.iter().any(contains_unknown),
    TypeData::Function { params, ret, .. } =>
      params.iter().any(contains_unknown) || contains_unknown(ret),
    TypeData::Record { fields, .. } => fields.iter().any(|(_, ty)| contains_unknown(ty)),
    TypeData::Nominal { args, .. } => args.iter().any(contains_unknown),
    TypeData::Union(members) => members.iter().any(contains_unknown),
    _ => false,
  }
}

/// The closest method name to `name` by edit distance, under the
/// same tight threshold as name resolution's suggestions (ties break
/// towards the lexicographically smallest candidate).
pub(super) fn method_suggestion(name: &str, candidates: &[String]) -> Option<String> {
  let name = name.trim();
  let length = name.chars().count();
  if length <= 1 {
    return None;
  }
  let threshold = if length <= 4 { 1 } else { 2 };
  let mut best: Option<(usize, &str)> = None;
  for candidate in candidates {
    let candidate = candidate.as_str();
    let distance = edit_distance(name, candidate);
    if distance > threshold {
      continue;
    }
    match best {
      Some((best_distance, _)) if distance >= best_distance => {},
      _ => best = Some((distance, candidate)),
    }
  }
  best.map(|(_, candidate)| candidate.to_owned())
}

/// Levenshtein distance over chars (mirrors resolution's helper).
pub(super) fn edit_distance(left: &str, right: &str) -> usize {
  strsim::levenshtein(left, right)
}

/// How a constructor is named qualified (`Shape::Rect`, `Option::Some`):
/// the spelling an ambiguous-variant fix writes.
pub(super) fn qualified_variant_name(target: &ConstructorTarget) -> String {
  if target.enum_name.is_empty() {
    match target.kind {
      ConstructorKind::Some | ConstructorKind::None => format!("Option::{}", target.name),
      _ => format!("Result::{}", target.name),
    }
  } else {
    format!("{}::{}", target.enum_name, target.name)
  }
}

/// The runtime key of a constructor-pattern field at `index` for
/// `target` (mirrors resolution's `field_runtime_key`): `None` when
/// the field is the subject itself (a newtype struct, `Some(x)`),
/// `value` for an unnamed single variant field, else the declared
/// name (or `fallback` when no declared field matched).
pub(super) fn pattern_field_runtime_key(
  target: &ConstructorTarget,
  index: Option<usize>,
  fallback: &str,
) -> Option<String> {
  if target.kind == ConstructorKind::Some {
    return None;
  }
  let single_unnamed_variant = target.kind == ConstructorKind::Variant
    && target.fields.len() == 1
    && target.fields[0].is_none();
  match index {
    Some(index) => {
      if target.kind == ConstructorKind::Struct
        && target.fields.len() == 1
        && target.fields[0].is_none()
      {
        return None;
      }
      if single_unnamed_variant {
        return Some("value".to_owned());
      }
      Some(
        target
          .fields
          .get(index)
          .cloned()
          .flatten()
          .unwrap_or_else(|| index.to_string()),
      )
    },
    None => Some(if fallback.is_empty() {
      if single_unnamed_variant {
        "value".to_owned()
      } else {
        "0".to_owned()
      }
    } else {
      fallback.to_owned()
    }),
  }
}

/// The type of a number literal as written: `…n` is `BigInt`, an integer
/// spelling is `Int`, anything with a fraction/exponent is `Number`.
pub(super) fn number_literal_type(text: &str) -> Type {
  let trimmed = text.trim_end_matches('n');
  let clean: String = trimmed.chars().filter(|ch| *ch != '_').collect();
  if text.ends_with('n') {
    return Type::big_int();
  }
  let lower = clean.to_ascii_lowercase();
  if lower.starts_with("0x") || lower.starts_with("0b") || lower.starts_with("0o") {
    return Type::int();
  }
  if clean.contains('.') || clean.contains('e') {
    Type::number()
  } else {
    Type::int()
  }
}

/// One call argument, normalized for checking.
#[derive(Clone)]
pub(super) struct ArgRef {
  pub(super) expr: ExprId,
  pub(super) named: Option<String>,
  pub(super) spread: bool,
}

/// The callee and parameter names a call's argument mismatches are
/// labelled with (`expected String, found Int (parameter `name` of
/// `greet`)`), when the callee's signature is known.
pub(super) struct ArgContext {
  pub(super) callee: String,
  pub(super) params: Vec<String>,
}

impl ArgContext {
  /// The context for a signature's parameters as its arguments
  /// receive them (`self` skipped for a method signature).
  pub(super) fn from_signature(sig: &crate::signatures::FnSignature, callee: String) -> Self {
    let skip = usize::from(sig.has_self);
    Self {
      callee,
      params: sig
        .params
        .iter()
        .skip(skip)
        .map(|param| param.name.clone())
        .collect(),
    }
  }
}

/// One deferred `?`-against-return check: `err` is the operand
/// `Result`'s error type (`None` for an `Option` operand), and
/// `ret` is the enclosing function's return type as captured while
/// its body was being checked (a variable that later binds).
pub(super) struct PropagateCheck {
  pub(super) expr: ExprId,
  pub(super) kind: PropagateKind,
  pub(super) err: Option<Type>,
  pub(super) ret: Type,
}

/// Effects performed directly in the frame of an `fn` handler clause
/// while its body is inferred (ADR-0016): `add_effect` records each
/// one with whether a `handle` inside the clause handled it (those
/// are the clause's own business). Effects performed only through a
/// nested closure land in that closure's frame, not this tracker.
#[derive(Debug, Clone)]
pub(super) struct FnClauseTracker {
  /// `effect_frames.len()` when the clause started: only performances
  /// in that frame count.
  pub(super) frame_depth: usize,
  /// The enclosing frame's `handled` stack length when the clause
  /// started: sets past this were pushed by `handle`s inside the
  /// clause.
  pub(super) handled_len: usize,
  /// `(effect, handled by an inner handle)` per performance.
  pub(super) performed: Vec<(EffectApp, bool)>,
  /// Effect variables performed, each with the effects a `handle`
  /// inside the clause handles there. What a variable stands for is
  /// known only once the whole body is inferred.
  pub(super) performed_vars: Vec<(EffectVar, BTreeSet<DeclKey>)>,
}

/// An `fn` clause whose performed effects are checked when the body
/// is fully inferred.
pub(super) struct FnClauseCheck {
  pub(super) tracker: FnClauseTracker,
  pub(super) operation: crate::signatures::OperationSig,
  pub(super) body: ExprId,
}

/// The native `Async` effect application.
pub(super) fn native_async_app() -> EffectApp {
  EffectApp {
    decl: DeclKey::core("Async"),
    name: "Async".to_owned(),
    args: Vec::new(),
  }
}

/// The native `Js` effect application.
pub(super) fn native_js_app() -> EffectApp {
  EffectApp {
    decl: DeclKey::core("Js"),
    name: "Js".to_owned(),
    args: Vec::new(),
  }
}

/// Whether every concrete effect and declared effect parameter of
/// `performed` is named by `declared` (declaration-level: a generic
/// `State<S>` row covers any instantiation). Used for the declared-row
/// checks, where a larger declared row is allowed.
pub(super) fn row_subset_decl(performed: &EffectRow, declared: &EffectRow) -> bool {
  performed
    .effects
    .iter()
    .all(|app| declared.contains_decl(&app.decl))
    && performed.vars.iter().all(|var| declares_var(declared, var))
}

/// Whether `declared` names the effect parameter `var`. An inference
/// variable needs no declaration.
pub(super) fn declares_var(declared: &EffectRow, var: &EffectVar) -> bool {
  match var {
    EffectVar::Var(_) => true,
    EffectVar::Param { owner, index, .. } => declared.vars.iter().any(|declared_var| {
      matches!(declared_var, EffectVar::Param { owner: o, index: i, .. } if o == owner && i == index)
    }),
  }
}

/// Whether `ty` mentions `Extern` or `Unknown` anywhere outside a
/// function type (the interim JavaScript holes: such values may be
/// promises at runtime — `new Promise(…)` infers `Unknown` today —
/// so `.await` on them is not needless).
pub(super) fn type_mentions_extern(ty: &Type) -> bool {
  pub(super) fn go(ty: &Type, depth: usize) -> bool {
    if depth > 32 {
      return false;
    }
    match ty.data() {
      TypeData::Extern | TypeData::Unknown => true,
      TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => go(elem, depth + 1),
      TypeData::Map(key, value) => go(key, depth + 1) || go(value, depth + 1),
      TypeData::Tuple(elems) | TypeData::Union(elems) =>
        elems.iter().any(|elem| go(elem, depth + 1)),
      TypeData::Record { fields, .. } => fields.iter().any(|(_, ty)| go(ty, depth + 1)),
      TypeData::Nominal { args, .. } => args.iter().any(|arg| go(arg, depth + 1)),
      _ => false,
    }
  }
  go(ty, 0)
}

/// Bare JavaScript-global calls known pure (no `Js`, ADR-0016's list).
pub(super) const PURE_BARE_GLOBALS: &[&str] = &[
  "decodeURI",
  "decodeURIComponent",
  "encodeURI",
  "encodeURIComponent",
  "isFinite",
  "isNaN",
  "parseFloat",
  "parseInt",
];

/// Whether the call path `segments` (a callee's flattened path) is on
/// the pure built-in list: `Math.*`, `JSON.stringify`/`parse`,
/// `Number.isNaN` and friends, and the pure bare globals. Everything
/// else on an `Extern` value performs `Js`.
pub(super) fn is_pure_extern_callee(segments: &[String]) -> bool {
  match segments {
    [name] => PURE_BARE_GLOBALS.contains(&name.as_str()),
    [first, member, ..] =>
      (first == "Math")
        || (first == "JSON" && matches!(member.as_str(), "stringify" | "parse"))
        || (first == "Number"
          && matches!(
            member.as_str(),
            "isNaN" | "isFinite" | "isInteger" | "parseInt" | "parseFloat"
          ))
        || (first == "String"
          && matches!(member.as_str(), "fromCharCode" | "fromCodePoint" | "raw")),
    _ => false,
  }
}

/// One resolved `handle` operation clause: the effect and operation
/// it names, with the clause's written parameters and body.
pub(super) struct ResolvedClause {
  pub(super) decl: crate::signatures::EffectDecl,
  pub(super) operation: crate::signatures::OperationSig,
  pub(super) params: Vec<togi_hir::Param>,
  pub(super) body: ExprId,
}

/// One operation-call argument's facts captured at the call site
/// while its enclosing bindings are live, for transfer to the
/// enclosing `handle`'s matching operation clause parameter.
#[derive(Debug, Clone)]
pub(super) struct CapturedOpArg {
  pub(super) named: Option<String>,
  pub(super) spread: bool,
  pub(super) taint: Vec<(TaintSlot, JsConversion)>,
  pub(super) fn_alias: Vec<(TaintSlot, ItemId)>,
  pub(super) genuine: bool,
  pub(super) provenance: Option<ExternProvenance>,
}

/// Captured argument lists for every handled operation call inside
/// one active `handle` frame, keyed by `(effect decl, op name)`.
pub(super) type HandledOpCalls = BTreeMap<(DeclKey, String), Vec<Vec<CapturedOpArg>>>;

/// The effects performed so far in one function frame (the item body
/// or one closure body). A `handle` pushes the handled declarations
/// onto `handled` while its expression is checked, so performing
/// them there does not join this frame's row; clause bodies are
/// checked after the pop, so their effects do join it.
#[derive(Debug, Clone, Default)]
pub(super) struct EffectFrame {
  /// Concrete effects performed, in first-performed order.
  pub(super) effects: Vec<EffectApp>,
  /// Row variables performed (unbound inference variables and rigid
  /// effect parameters of the enclosing declaration).
  pub(super) vars: Vec<EffectVar>,
  /// Stack of handled-effect declaration sets (nested `handle`s).
  pub(super) handled: Vec<BTreeSet<DeclKey>>,
  /// Parallel to `handled`: argument facts captured at operation
  /// call sites targeting each active `handle`.
  pub(super) op_calls: Vec<HandledOpCalls>,
  /// First expression performing each declaration (for the
  /// top-level unhandled-effect diagnostic).
  pub(super) performed_at: BTreeMap<DeclKey, ExprId>,
  /// Origin edges of this frame; empty outside explain mode.
  pub(super) edges: Vec<PendingEdge>,
  /// How many of `edges` are coercions of a JavaScript value to a
  /// function type.
  pub(super) coercions: usize,
  /// Origin edges of the closures checked inside this frame, by closure
  /// expression. A snapshot of the frame covers them too.
  pub(super) closures: BTreeMap<ExprId, Vec<PendingEdge>>,
}

/// What a guard establishes about one name.
pub(super) enum Refinement {
  /// An `Option` is present: the name has its payload's type.
  Present(String, Type),
  /// A `Result` is `Ok` (`true`) or `Err` (`false`).
  Checked(String, bool),
}

/// One lexical scope: the type of each name bound in it.
#[derive(Debug, Clone, Default)]
pub(super) struct Scope {
  types: BTreeMap<String, Type>,
  /// The names bound to a closure written at the binding, for explain
  /// mode.
  closures: BTreeMap<String, ExprId>,
  /// What a guard showed the `Result` under a name to be: `true` for
  /// `Ok`, `false` for `Err`.
  results: BTreeMap<String, bool>,
  /// The names bound here to the payload of an `Option` that a guard
  /// showed to be present.
  present: BTreeSet<String>,
}

impl Scope {
  /// Binds `name`, which forgets what was known of an earlier binding.
  pub(super) fn insert(&mut self, name: String, ty: Type) {
    self.closures.remove(&name);
    self.results.remove(&name);
    self.present.remove(&name);
    self.types.insert(name, ty);
  }

  /// Marks the binding of `name` in this scope as the closure `id`.
  pub(super) fn bind_closure(&mut self, name: &str, id: ExprId) {
    self.closures.insert(name.to_owned(), id);
  }

  /// Refines the `Option` under `name` to its payload type.
  pub(super) fn set_present(&mut self, name: String, payload: Type) {
    self.insert(name.clone(), payload);
    self.present.insert(name);
  }

  /// The payload type of `name` when it is a present `Option` here.
  pub(super) fn present(&self, name: &str) -> Option<&Type> {
    self
      .present
      .contains(name)
      .then(|| self.types.get(name))
      .flatten()
  }

  /// Records that the `Result` under `name` is `Ok` (or `Err`) here.
  pub(super) fn set_known_result(&mut self, name: String, ok: bool) {
    self.results.insert(name, ok);
  }

  pub(super) fn known_result(&self, name: &str) -> Option<bool> {
    self.results.get(name).copied()
  }

  pub(super) fn closure(&self, name: &str) -> Option<ExprId> {
    self.closures.get(name).copied()
  }
}

impl From<BTreeMap<String, Type>> for Scope {
  fn from(types: BTreeMap<String, Type>) -> Self {
    Self {
      types,
      closures: BTreeMap::new(),
      results: BTreeMap::new(),
      present: BTreeSet::new(),
    }
  }
}

impl Deref for Scope {
  type Target = BTreeMap<String, Type>;

  fn deref(&self) -> &Self::Target {
    &self.types
  }
}
