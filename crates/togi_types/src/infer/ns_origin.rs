use super::{
  BTreeMap,
  Body,
  Db,
  ExprId,
  ItemId,
  PatternId,
  SourceFile,
  ns_fold::ns_origin_of_value,
  selectors::{apply_selector, pattern_bind_selectors},
};

/// The origin of a value deriving from a namespace import: the
/// whole namespace (an index into the namespaces table of
/// [`entry_boundary_diagnostics`]) or one exported member of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NsOrigin {
  Namespace(usize),
  Member(usize, String),
}

/// One call argument's namespace origin, in call order: `named`
/// is the argument key for a named argument (`None` for a
/// positional one, which also covers spreads, flagged by `spread`
/// and carrying no usable per-parameter origin).
pub(super) struct NsArgOrigin {
  pub(super) named: Option<String>,
  pub(super) origin: Option<NsOrigin>,
  pub(super) spread: bool,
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
pub(super) fn ns_selector_agree_origin(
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
pub(super) fn ns_seed_params(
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
pub(super) type NsSeededResolver<'a> = Box<dyn Fn(&str) -> Option<NsOrigin> + 'a>;

/// A resolver over `resolve` with the seeded parameter origins
/// substituted first: a seeded name resolves to its caller's
/// argument origin, every other name to `resolve`.
pub(super) fn ns_seeded_resolve(
  resolve: &dyn Fn(&str) -> Option<NsOrigin>,
  seeded: BTreeMap<String, Option<NsOrigin>>,
) -> NsSeededResolver<'_> {
  Box::new(move |name| seeded.get(name).map_or_else(|| resolve(name), Clone::clone))
}

/// A resolver over `resolve` with `layers` (innermost first)
/// substituted before it.
pub(super) fn ns_layered_resolve(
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
pub(super) struct NsClosure {
  pub(super) body: Body,
  pub(super) params: Vec<togi_hir::Param>,
  pub(super) inner: ExprId,
  pub(super) layers: Vec<BTreeMap<String, Option<NsOrigin>>>,
  pub(super) module_seeds: bool,
}

/// The traced origins of one call's `args` under `resolve`.
pub(super) fn ns_eval_args(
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
pub(super) struct NsCallCtx<'a> {
  pub(super) db: &'a dyn Db,
  pub(super) file: SourceFile,
  pub(super) fns: BTreeMap<String, ItemId>,
  pub(super) seeds: &'a BTreeMap<String, NsOrigin>,
}

/// One binding write in a body: a pattern bind from `init`, or a
/// plain-name assignment of `init` (`compound` for `+=` and kin,
/// which never preserve an origin wholesale).
#[derive(Clone)]
pub(super) struct NsWrite {
  pub(super) pattern: Option<PatternId>,
  pub(super) init: ExprId,
  pub(super) assign: Option<String>,
  pub(super) compound: bool,
}
