//! Wiring shadow TypeScript into the compiler (ADR-0019, slice B).
//!
//! `check_module_externs` runs tsrs over a generated shadow `.ts`
//! file per module and maps semantic diagnostics back to togi
//! source ranges as `togi/extern-type-error` diagnostics.
//!
//! Only expressions that touch an `Extern`-typed value (a JS
//! global, a value from a JavaScript module import, or anything
//! derived from one) are emitted into the shadow file, as scoped
//! blocks with typed declarations for the togi bindings they
//! reference and literal arguments preserved verbatim (so
//! TypeScript overload selection works). Complex togi
//! sub-expressions become casts through their known togi type.
//! Packages that are not installed are declared `any` instead of
//! imported, so an uninstalled `zod` never produces `TS2307`. An
//! installed package without types is an error, and so is an `any`
//! that reaches a togi type (ADR-0004).

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use togi_db::{Db, Diagnostic, Package, SourceFile};
use togi_hir::{
  Body,
  BodySourceMap,
  ExprId,
  ItemId,
  ModuleItemTree,
  ResolvedExpr,
  Statement,
  WriteRoot,
};
use togi_syntax::TextRange;
use togi_types::{BodyTypes, DeclKey, Type};

mod await_;
mod boundaries;
mod check;
mod collect;
mod emit;
mod emit_ctor;
mod emit_expr;
mod imports;
mod inflow;
mod map;
mod outflow;
mod packages;
mod paths;
mod projection;
mod siblings;
mod ts_type;
mod walk;

#[cfg(test)]
mod tests;

/// The shadow diagnostic code every extern type error carries.
pub const EXTERN_TYPE_ERROR_CODE: &str = "togi/extern-type-error";

/// Type-checks one module's extern interactions with shadow TypeScript.
///
/// Returns diagnostics mapped back to togi source ranges (ADR-0019
/// slice B). Returns an empty vector without
/// invoking tsrs when the module has no extern interaction (no
/// non-`.tg`/`.tgx` imports in use and no `Extern`-typed
/// expressions reaching a call, `new`, member or index).
#[must_use]
pub fn check_module_externs(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  project_root: &Path,
) -> Vec<Diagnostic> {
  let mut checker = ModuleChecker::new(db, package, file, project_root);
  checker.run()
}

/// One lowered body plus its inference and resolution side tables.
struct BodyCtx {
  item: ItemId,
  body: Body,
  source_map: BodySourceMap,
  types: BodyTypes,
  resolved: FxHashMap<ExprId, ResolvedExpr>,
  /// See `togi_hir::ResolvedBody::write_roots`.
  write_roots: Vec<(ExprId, WriteRoot)>,
  declared_names: FxHashSet<String>,
  /// Whether this context is a top-level statement item: its `let`
  /// bindings are module values visible to later contexts.
  top_level: bool,
}

impl BodyCtx {
  fn expr_type(&self, id: ExprId) -> Option<Type> {
    self.types.expr_type(id).cloned()
  }

  fn range(&self, id: ExprId) -> TextRange {
    self.source_map.expr_range(id)
  }
}

/// Which shadow interaction shape an emitted block came from.
enum InteractionKind {
  Expr(ExprId),
  Assign {
    target: ExprId,
    value: ExprId,
  },
  /// An extern value crossing a typed togi boundary (an annotated
  /// `let`, a declared return type, or a togi function parameter):
  /// emitted as `const __togi_bound_N: <T> = <value>;` so a mismatch
  /// between the real TypeScript type and `T` is a TS2322.
  ///
  /// `compound` marks a boundary inside the [`Self::If`] or
  /// [`Self::Seq`] recorded before it. That block contains the value
  /// and checks its assignability, so nothing is emitted for it: it
  /// only says which togi type the value flows into.
  Boundary {
    value: ExprId,
    ty: Type,
    compound: bool,
  },
  /// A JSX element whose tag needs shadow checking: an intrinsic
  /// element (checked against `JSX.IntrinsicElements`) or a
  /// component with an extern/imported type (checked against its
  /// props type). Local togi components are already checked by
  /// `togi_types` and never become interactions on their own.
  Jsx(ExprId),
  /// An `if`/`else` whose condition touches an extern value and
  /// whose branches contain extern interactions: emitted as one
  /// real `if (cond) { … } else { … }` statement so shadow tsrs
  /// applies the same control-flow narrowing as the source
  /// (discriminated-union guards, nullable checks) instead of
  /// checking each branch expression detached (`TS18048`).
  /// `return_ty` is the enclosing function's declared return type
  /// when this `if` sits in return position: branch tails are then
  /// emitted through a typed `const __togi_ret_N: <T> = …` boundary
  /// so a wrong-typed narrowed branch still reports `TS2322`.
  If {
    id: ExprId,
    return_ty: Option<Type>,
    /// The `if` was collected inside a closure body: its explicit
    /// `return`s target the closure, never the enclosing function's
    /// declared return type, so emission must not borrow the
    /// enclosing context's return type for them.
    in_closure: bool,
  },
  /// A statement sequence starting at an early-exit guard
  /// `if (cond) { return … }` followed by the rest of the block:
  /// emitted verbatim so tsrs narrows after the guard.
  /// `return_ty` is the block tail's declared return type when the
  /// block sits in return position (see [`InteractionKind::If`]).
  Seq {
    statements: Vec<Statement>,
    tail: Option<ExprId>,
    return_ty: Option<Type>,
    /// See [`Self::If`]: collected inside a closure body.
    in_closure: bool,
  },
}

struct Interaction {
  ctx: usize,
  kind: InteractionKind,
}

struct ModuleChecker<'a> {
  db: &'a dyn togi_db::Db,
  package: Package,
  file: SourceFile,
  file_path: String,
  tree: &'a ModuleItemTree,
  effective_root: PathBuf,
  /// Absolute path of the source file being checked: the containing
  /// file for package-specifier resolution.
  containing_file: PathBuf,
  resolver: oxc_resolver::Resolver,
  imported_locals: FxHashSet<String>,
  module_value_names: FxHashSet<String>,
  /// Local `struct`/`enum`/`type` name -> shadow TypeScript name.
  local_type_names: FxHashMap<String, String>,
  /// Foreign declaration -> shadow import alias.
  foreign_type_names: FxHashMap<DeclKey, String>,
  import_lines: Vec<String>,
  /// Togi range for each `import_lines` entry (parallel), so
  /// shadow diagnostics on import lines (TS2305 for a name the
  /// package does not export) map instead of dropping (#52).
  import_line_ranges: Vec<Option<TextRange>>,
  any_locals: Vec<String>,
  siblings: Vec<(String, String)>,
  contexts: Vec<BodyCtx>,
  interactions: Vec<Interaction>,
  /// Mutating calls on extern collection receivers awaiting
  /// ADR-0024 projection (see `projection`).
  projection_candidates: Vec<projection::ProjectionCandidate>,
  /// `(context index, expression index)` pairs already classified
  /// for projection (the walk may visit a node more than once).
  projection_seen: FxHashSet<(usize, usize)>,
  /// Togi function name (local or imported from a `.tg` module) ->
  /// parameter types in order (`None` for unannotated): the boundary
  /// types for call arguments (ADR-0019 slice C).
  fn_params: FxHashMap<String, Vec<(String, Option<Type>)>>,
  /// Branded second shadow pass: `Int` renders as the branded
  /// alias and `Int`-typed sub-expressions are cast to it, so the
  /// checker itself tracks which numbers are integers.
  branded: bool,
  /// Suppresses the brand while rendering an asserted (placeholder)
  /// type for an extern-tainted value: casting it to the brand
  /// would launder the boundary the branded pass judges.
  suppress_brand: std::cell::Cell<bool>,
  /// Closure nesting depth during interaction collection: a
  /// `return` inside a closure is checked against the closure's
  /// own return type, never the enclosing function's.
  closure_depth: usize,
  /// Outflow candidates (see `outflow`): extern-call arguments
  /// that may have a fraction into a locally rooted callee.
  outflow_candidates: Vec<outflow::OutflowCandidate>,
}

/// One `const` declaration line hoisted above an interaction block:
/// the full line text (without its newline) plus the togi spans of
/// any expression inside it, relative to the line start. Extern
/// locals initialized from their defining expression keep their
/// real TypeScript type this way (ADR-0019 slice C).
struct Decl {
  name: String,
  line: String,
  /// The type text of a function placeholder. It is the type of the first
  /// use; a use instantiated differently is cast to its own type.
  function_ty: Option<String>,
  spans: Vec<(usize, usize, TextRange)>,
}

/// Per-interaction shadow text builder: appends TypeScript for one
/// togi expression, recording `(start, end, togi_range)` spans and
/// the local declarations the expression needs.
struct Builder<'m> {
  checker: &'m ModuleChecker<'m>,
  ctx: &'m BodyCtx,
  ctx_index: usize,
  text: String,
  spans: Vec<(usize, usize, TextRange)>,
  decls: Vec<Decl>,
  decl_names: FxHashSet<String>,
  /// Togi name -> shadow name for hoisted declarations: a reserved
  /// word (`package`, `delete`) is written through
  /// `togi_hir::js_binding_base` (`package_`), never verbatim.
  decl_shadow: FxHashMap<String, String>,
  depth: usize,
  /// Names bound by enclosing shadow arrow parameters / block
  /// locals, with the name each has in the shadow file: uses refer
  /// to those bindings, never to a hoisted declaration.
  scopes: Vec<FxHashMap<String, String>>,
  /// Counter for the shadow names of shadowing bindings.
  renamed: usize,
  /// Variables assigned inside an expression that became a
  /// placeholder. Their narrowing ends after the current statement.
  stale: Vec<StaleVar>,
  /// Imported names this block mentions.
  imports_used: FxHashSet<String>,
  /// Declared return type of the enclosing togi function for the
  /// interaction being emitted, when it is a compound `Seq`/`If`:
  /// explicit `return <extern>` statements inside it are emitted
  /// through a typed boundary so they are checked against it
  /// (cleared while emitting a nested closure body).
  return_ty: Option<Type>,
  /// Counter for unique `__togi_ret_N` boundary names within one
  /// shadow block.
  bound_counter: usize,
  /// `new Promise` expression -> shadow type-argument text, seeded
  /// from typed boundaries (see `specialize_promise`).
  promise_tys: FxHashMap<ExprId, String>,
  /// Branded second-pass emission (see `ModuleChecker::branded`):
  /// `Int`-typed, untainted sub-expressions are cast to the brand.
  branded: bool,
}

/// One emitted interaction block.
struct Block {
  text: String,
  /// `(start, end, togi range)` relative to the block start.
  spans: Vec<(usize, usize, TextRange)>,
  imports_used: FxHashSet<String>,
}

type Checkpoint = (usize, usize, usize);

/// A variable assigned inside a hidden (placeholder) expression:
/// its shadow name, the assigned values, and whether any
/// assignment was compound (`+=` and friends).
struct StaleVar {
  name: String,
  values: Vec<ExprId>,
  compound: bool,
}

impl StaleVar {
  fn note(&mut self, value: ExprId, compound: bool) {
    if compound {
      self.compound = true;
    } else if !self.values.contains(&value) {
      self.values.push(value);
    }
  }
}
