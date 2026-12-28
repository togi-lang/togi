//! Outflow candidates: arguments of extern calls whose value may
//! have a fraction, where the callee is a locally bound function
//! (a setter destructured from a generic call, a parameter, a
//! returned function) rather than a directly named import or
//! global. Only these can have a parameter type that stems from a
//! togi `Int` instead of being declared in the `.d.ts`; the
//! branded shadow pass judges them (see `crate::shadow::Outflow`).

use togi_hir::{CallArg, Expr, ExprId};
use togi_types::{Type, TypeData};

use super::ModuleChecker;

/// One positional argument of one extern call that may have a
/// fraction and whose callee stems from a local binding.
pub(super) struct OutflowCandidate {
  pub(super) ctx: usize,
  pub(super) call: ExprId,
  pub(super) arg: ExprId,
  pub(super) position: usize,
}

impl ModuleChecker<'_> {
  /// Collects outflow candidates and the call ranges that gate
  /// declaration reconstruction in the first shadow pass.
  pub(super) fn compute_outflow_candidates(&mut self) {
    let mut candidates = Vec::new();
    for (index, ctx) in self.contexts.iter().enumerate() {
      for (position_in_arena, expr) in ctx.body.exprs.iter().enumerate() {
        let Expr::Call { callee, args, .. } = expr else {
          continue;
        };
        let call_id = ExprId(u32::try_from(position_in_arena).unwrap_or(u32::MAX));
        if ctx.resolved.contains_key(callee)
          || ctx
            .types
            .method_calls
            .iter()
            .any(|(call, _)| *call == call_id)
          || ctx
            .types
            .intrinsic_calls
            .iter()
            .any(|(call, _)| *call == call_id)
          || !self.is_interaction_root(index, call_id)
          || !self.callee_is_candidate(index, *callee, call_id)
        {
          continue;
        }
        let mut position = 0_usize;
        for arg in args {
          let CallArg::Positional(value) = arg else {
            continue;
          };
          if self.fraction_possible(index, *value) {
            candidates.push(OutflowCandidate {
              ctx: index,
              call: call_id,
              arg: *value,
              position,
            });
          }
          position += 1;
        }
      }
    }
    self.outflow_call_ranges = candidates
      .iter()
      .map(|candidate| {
        (
          candidate.ctx,
          self.contexts[candidate.ctx].range(candidate.call),
        )
      })
      .collect();
    self.outflow_candidates = candidates;
  }

  /// Whether `use_id` sits inside a candidate call in its context,
  /// so a binding it uses may be declared from its origin in the
  /// first shadow pass too (contextual callback typing).
  pub(super) fn in_outflow_call(&self, ctx_index: usize, use_id: ExprId) -> bool {
    let use_range = self.contexts[ctx_index].range(use_id);
    let (start, end) = (u32::from(use_range.start()), u32::from(use_range.end()));
    self.outflow_call_ranges.iter().any(|(ctx, range)| {
      *ctx == ctx_index && u32::from(range.start()) <= start && end <= u32::from(range.end())
    })
  }

  /// Whether the callee of the call at `call_id` is a locally
  /// rooted function: a local binding or parameter used directly,
  /// a member/index of one, or a call result. A directly named
  /// import or global (`takeNum(x: number)`, `Math.floor`) is not:
  /// its parameter types are declared, never inferred from `Int`.
  fn callee_is_candidate(&self, index: usize, callee: ExprId, call_id: ExprId) -> bool {
    match self.contexts[index].body.exprs.get(callee.index()) {
      Some(Expr::Name(name)) => self.is_local_root(index, name, call_id),
      Some(Expr::Path(segments)) if segments.len() == 1 =>
        self.is_local_root(index, &segments[0], call_id),
      Some(Expr::Call { .. }) => true,
      Some(Expr::Member { .. } | Expr::Index { .. }) => {
        let mut root = callee;
        loop {
          match self.contexts[index].body.exprs.get(root.index()) {
            Some(Expr::Member { object, .. } | Expr::Index { object, .. }) => root = *object,
            Some(Expr::Call { .. } | Expr::New { .. }) => return true,
            Some(Expr::Name(name)) => return self.is_local_root(index, name, call_id),
            Some(Expr::Path(segments)) if segments.len() == 1 => {
              return self.is_local_root(index, &segments[0], call_id);
            },
            _ => return false,
          }
        }
      },
      _ => false,
    }
  }

  /// Whether `name` is bound by a `let` visible at `use_id` or is
  /// a parameter of the using context.
  fn is_local_root(&self, index: usize, name: &str, use_id: ExprId) -> bool {
    self.find_binding(index, name, use_id).is_some()
      || self.contexts[index]
        .body
        .params
        .iter()
        .any(|param| param.name == name)
  }

  /// Whether the value at `id` may be a number with a fraction:
  /// a closure (its result may have to be `Int`), or a type
  /// mentioning `Number`/`Extern`/`Unknown` anywhere.
  fn fraction_possible(&self, index: usize, id: ExprId) -> bool {
    if matches!(
      self.contexts[index].body.exprs.get(id.index()),
      Some(Expr::Closure { .. })
    ) {
      return true;
    }
    self.contexts[index]
      .expr_type(id)
      .is_some_and(|ty| mentions_fractionable(&ty))
  }
}

/// Whether `ty` mentions a fractionable type (`Number`, `Extern`
/// or `Unknown`) anywhere inside it.
fn mentions_fractionable(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Number | TypeData::Extern | TypeData::Unknown => true,
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
      mentions_fractionable(elem),
    TypeData::Map(key, value) => mentions_fractionable(key) || mentions_fractionable(value),
    TypeData::Tuple(elems) | TypeData::Union(elems) => elems.iter().any(mentions_fractionable),
    TypeData::Record { fields, .. } => fields.iter().any(|(_, field)| mentions_fractionable(field)),
    TypeData::Function { params, ret, .. } =>
      params.iter().any(mentions_fractionable) || mentions_fractionable(ret),
    TypeData::Nominal { args, .. } => args.iter().any(mentions_fractionable),
    _ => false,
  }
}
