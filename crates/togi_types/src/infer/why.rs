//! Effect origin chains: why a body performs an effect.
//!
//! [`explain_effect`] re-runs [`Checker`] with [`Checker::explain`] set.
//! In that mode every unhandled effect the checker performs is also
//! recorded as an edge in the current [`EffectFrame`](super::EffectFrame),
//! so the snapshots that discard the effects of contract predicates
//! discard their edges too. Normal inference records nothing.
//!
//! An effect variable in a callee's row can be bound after the call was
//! checked. A [`PendingEdge`] therefore keeps the unbound variables and
//! [`Checker::settle_edges`] resolves them at the end of the body.
//!
//! The edges of a closure are kept apart, under its expression. An edge
//! leads into another body when the caller can see it: a togi function or
//! method of any module, or a closure written at the call or bound by the
//! checked body.

use std::collections::{BTreeMap, VecDeque};

use rustc_hash::{FxHashMap, FxHashSet};

use super::{
  ArgRef,
  Checker,
  Db,
  DeclKey,
  EffectApp,
  EffectFrame,
  EffectRow,
  EffectVar,
  Expr,
  ExprId,
  Item,
  ItemId,
  JsxAttribute,
  MethodDecl,
  Package,
  Pattern,
  PatternId,
  ResolvedExpr,
  SourceFile,
  TextRange,
  Type,
  TypeData,
  collect_function_rows,
  native_async_app,
  native_js_app,
  visible_methods_of_decl,
};

/// How one step of an origin chain performs the effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EffectOriginKind {
  /// A call of a togi function, method or closure that performs the
  /// effect.
  Call,
  /// A call on a JavaScript value, a mutating call on a live JavaScript
  /// collection, or a JavaScript value that is used as a togi function.
  ExternCall,
  /// `new` on a JavaScript value.
  ExternNew,
  /// A member or index write on a JavaScript value.
  ExternWrite,
  /// A call of an effect operation.
  Operation,
  /// An `.await` expression.
  Await,
  /// An effect that enters through a function value: an argument that
  /// the callee invokes, or a call of a value without a visible body.
  Callback,
  /// A declared effect parameter of the function that performs it.
  EffectVar,
  /// A call of a callee whose declared row names the effect.
  DeclaredRow,
  /// A call into a `@togi` package.
  PackageCall,
}

impl EffectOriginKind {
  /// The stable `snake_case` name of the kind.
  #[must_use]
  pub const fn as_str(self) -> &'static str {
    match self {
      Self::Call => "call",
      Self::ExternCall => "extern_call",
      Self::ExternNew => "extern_new",
      Self::ExternWrite => "extern_write",
      Self::Operation => "operation",
      Self::Await => "await",
      Self::Callback => "callback",
      Self::EffectVar => "effect_var",
      Self::DeclaredRow => "declared_row",
      Self::PackageCall => "package_call",
    }
  }
}

/// One step of an origin chain: an expression that performs the effect.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectStep {
  /// The path of the module that contains the expression.
  pub file: String,
  /// The source range of the expression.
  pub range: TextRange,
  /// How the expression performs the effect.
  pub kind: EffectOriginKind,
  /// What the expression refers to: a callee, an operation, a path or
  /// an argument.
  pub target: String,
}

impl EffectStep {
  /// What the step does, in one line without its position.
  #[must_use]
  pub fn describe(&self) -> String {
    let target = &self.target;
    match self.kind {
      EffectOriginKind::Call => format!("calls `{target}`"),
      EffectOriginKind::ExternCall => format!("extern call `{target}`"),
      EffectOriginKind::ExternNew => format!("extern `new {target}`"),
      EffectOriginKind::ExternWrite => format!("extern write to `{target}`"),
      EffectOriginKind::Operation => format!("performs operation `{target}`"),
      EffectOriginKind::Await => format!("`.await` on `{target}`"),
      EffectOriginKind::Callback => format!("runs function value `{target}`"),
      EffectOriginKind::EffectVar => format!("effect parameter through `{target}`"),
      EffectOriginKind::DeclaredRow => format!("uses `{target}`, whose `with` row declares it"),
      EffectOriginKind::PackageCall => format!("uses `@togi` package function `{target}`"),
    }
  }
}

/// Why one effect is in a body's performed row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectExplanation {
  /// The effect's name without type arguments, or the name of an effect
  /// parameter.
  pub effect: String,
  /// Origin chains, shortest first. Each chain starts in the explained
  /// body and ends at an origin. There is at least one non-empty chain.
  pub chains: Vec<Vec<EffectStep>>,
  /// Whether more chains exist than [`Self::chains`] holds. This is
  /// only ever set when all chains were requested.
  pub truncated: bool,
}

/// The largest number of chains [`explain_effect`] returns per effect.
pub const DEFAULT_MAX_CHAINS: usize = 20;

/// The effect an edge carries.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum EdgeEffect {
  /// A concrete effect declaration.
  Declared(DeclKey),
  /// A declared effect parameter, by name.
  Variable(String),
}

/// A body to traverse: a function or top-level item, or one closure in
/// it. The module is part of the node, so a chain can cross modules.
pub(super) type Node = (SourceFile, ItemId, Option<ExprId>);

/// What a callee or an argument expression refers to.
#[derive(Debug, Clone)]
pub(super) struct Source {
  kind: EffectOriginKind,
  target: String,
  /// The body it runs, when the caller can see one.
  body: Option<Node>,
}

impl Source {
  /// A function value without a visible body.
  const fn is_opaque(&self) -> bool {
    matches!(self.kind, EffectOriginKind::Callback) && self.body.is_none()
  }
}

/// An argument that can supply an effect to its callee.
#[derive(Debug, Clone)]
struct Argument {
  expr: ExprId,
  source: Source,
}

/// An edge as recorded during inference, before its effect variables are
/// resolved.
#[derive(Debug, Clone)]
pub(super) struct PendingEdge {
  at: ExprId,
  source: Source,
  /// Effects the callee (or the expression) names itself.
  direct: Vec<DeclKey>,
  /// Effects that entered through effect variables bound at the site.
  via: Vec<DeclKey>,
  /// Effect variables not yet bound at the site, and rigid ones.
  vars: Vec<EffectVar>,
  /// Arguments that can supply the effects of `via` and `vars`.
  arguments: Vec<Argument>,
}

/// A finished edge of one body.
#[derive(Debug, Clone)]
pub(super) struct EffectEdge {
  effect: EdgeEffect,
  at: ExprId,
  kind: EffectOriginKind,
  target: String,
  body: Option<Node>,
  /// Set when no argument accounts for the effect. Such an edge is kept
  /// only if the effect has no other edge.
  weak: bool,
}

const fn declared_kind(sig: &crate::signatures::FnSignature) -> EffectOriginKind {
  if sig.effects.is_some() {
    EffectOriginKind::DeclaredRow
  } else {
    EffectOriginKind::Call
  }
}

impl Checker<'_> {
  /// Performs the `Async` effect of the `.await` expression `id` over
  /// `operand`. `awaits_async_call` marks an operand that is a call
  /// already known to perform `Async`. That call has recorded its own
  /// edge, so the `.await` records none and a chain continues into the
  /// callee.
  pub(super) fn perform_await(&mut self, id: ExprId, operand: ExprId, awaits_async_call: bool) {
    self.add_effect(native_async_app(), id);
    if !awaits_async_call {
      self.trace_native(id, EffectOriginKind::Await, operand, native_async_app);
    }
  }

  /// The function type that an edge reads. `resolved` merges bound
  /// effect variables into the row, so this is the unresolved `ty` when
  /// it already is a function type.
  pub(super) fn unresolved_function<'t>(ty: &'t Type, resolved: &'t Type) -> &'t Type {
    if matches!(ty.data(), TypeData::Function { .. }) {
      ty
    } else {
      resolved
    }
  }

  /// Performs the row of a call of a function-typed value and records
  /// its edge.
  pub(super) fn perform_call(
    &mut self,
    at: ExprId,
    callee: ExprId,
    callee_ty: &Type,
    resolved: &Type,
    args: &[ArgRef],
  ) {
    let TypeData::Function {
      effects: performed, ..
    } = resolved.data()
    else {
      return;
    };
    if let TypeData::Function {
      params, effects, ..
    } = Self::unresolved_function(callee_ty, resolved).data()
    {
      self.trace_call(at, callee, effects, params, args);
    }
    self.add_row(performed, at);
  }

  /// Performs the `Js` effect of a call on a JavaScript value.
  pub(super) fn perform_extern_call(&mut self, at: ExprId, callee: ExprId) {
    self.add_effect(native_js_app(), at);
    if self.explain {
      let kind = if self.is_package_member(callee) {
        EffectOriginKind::PackageCall
      } else {
        EffectOriginKind::ExternCall
      };
      self.trace_native(at, kind, callee, native_js_app);
    }
  }

  /// How many coercions the current frame has an edge for.
  pub(super) fn coercion_count(&self) -> usize {
    self.effect_frames.last().map_or(0, |frame| frame.coercions)
  }

  /// Performs the `Js` effect of a JavaScript value that is used as a
  /// togi function. `before` is the [`Self::coercion_count`] from before
  /// `value` was checked. An `if`, a `match` or a tuple passes its
  /// expected type on to the values in it. When one of those has an edge
  /// already, `value` records none, so a chain names the inner value.
  pub(super) fn perform_extern_coercion(&mut self, value: ExprId, before: usize) {
    if self.coercion_count() > before {
      self.add_effect(native_js_app(), value);
      return;
    }
    self.perform_extern_call(value, value);
    if self.explain
      && let Some(frame) = self.effect_frames.last_mut()
    {
      frame.coercions += 1;
    }
  }

  /// Keeps the edges of the closure `id` and of the closures inside it
  /// in the enclosing frame.
  pub(super) fn keep_closure_edges(&mut self, id: ExprId, closure: &mut EffectFrame) {
    if let Some(parent) = self.effect_frames.last_mut() {
      parent.closures.append(&mut closure.closures);
      parent
        .closures
        .entry(id)
        .or_default()
        .append(&mut closure.edges);
    }
  }

  /// Records that the immutable binding `pattern` names the closure
  /// `init`, when `init` is written as one.
  pub(super) fn mark_closure_binding(&mut self, pattern: PatternId, init: ExprId) {
    if !matches!(
      self.body.exprs.get(init.index()),
      Some(Expr::Closure { .. })
    ) {
      return;
    }
    if let Some(
      Pattern::Bind {
        name,
        mutable: false,
      }
      | Pattern::Identifier {
        name,
        mutable: false,
      },
    ) = self.body.patterns.get(pattern.index())
      && let Some(scope) = self.scopes.last_mut()
    {
      scope.bind_closure(name, init);
    }
  }

  /// Settles the edges of the item body and of its closures at the end
  /// of `run`, when every effect variable has its final binding.
  pub(super) fn settle_frame(&mut self) {
    let Some(frame) = self.effect_frames.first_mut() else {
      return;
    };
    let body = std::mem::take(&mut frame.edges);
    let closures = std::mem::take(&mut frame.closures);
    let edges: BTreeMap<Option<ExprId>, Vec<EffectEdge>> = std::iter::once((None, body))
      .chain(closures.into_iter().map(|(id, edges)| (Some(id), edges)))
      .map(|(id, pending)| (id, self.settle_edges(pending)))
      .collect();
    self.edges = edges;
  }

  /// Records the edge of a call of `callee`, whose uninstantiated-row
  /// variables are still in `row`. `params` pairs with `args` by
  /// position.
  pub(super) fn trace_call(
    &mut self,
    at: ExprId,
    callee: ExprId,
    row: &EffectRow,
    params: &[Type],
    args: &[ArgRef],
  ) {
    if !self.explain {
      return;
    }
    let source = self.visible(callee);
    let through = EffectRow {
      effects: Vec::new(),
      vars: row.vars.clone(),
    };
    let arguments = self.callback_arguments(row, params, args);
    self.push_edge(at, source, &row.effects, &through, arguments);
  }

  /// Records the edge of a JSX element. The element calls the component
  /// `tag` with one record that holds the attributes, so an attribute
  /// pairs with the field of its name.
  pub(super) fn trace_component(
    &mut self,
    at: ExprId,
    tag: ExprId,
    component_ty: &Type,
    attributes: &[JsxAttribute],
  ) {
    let TypeData::Function {
      params, effects, ..
    } = component_ty.data()
    else {
      return;
    };
    let props = params.first().map(|param| {
      self
        .nominal_as_record(param)
        .unwrap_or_else(|| param.clone())
    });
    let fields = match props.as_ref().map(Type::data) {
      Some(TypeData::Record { fields, .. }) => fields.as_slice(),
      _ => &[],
    };
    let (types, values): (Vec<Type>, Vec<ArgRef>) = attributes
      .iter()
      .filter_map(|attribute| {
        let JsxAttribute::Field { key, value } = attribute else {
          return None;
        };
        let (_, ty) = fields.iter().find(|(name, _)| name == key)?;
        let value = ArgRef {
          expr: *value,
          named: None,
          spread: false,
        };
        Some((ty.clone(), value))
      })
      .unzip();
    self.trace_call(at, tag, effects, &types, &values);
  }

  /// Records the edge of a dot call of `method`.
  pub(super) fn trace_method_call(
    &mut self,
    at: ExprId,
    method: &MethodDecl,
    row: &EffectRow,
    params: &[Type],
    args: &[ArgRef],
  ) {
    if !self.explain {
      return;
    }
    let source = Self::method_source(method);
    let arguments = self.callback_arguments(row, params, args);
    let through = EffectRow {
      effects: Vec::new(),
      vars: row.vars.clone(),
    };
    self.push_edge(at, source, &row.effects, &through, arguments);
  }

  /// Records the edge of a built-in that invokes the callbacks in
  /// `args`, performing their `row`.
  pub(super) fn trace_builtin(&mut self, at: ExprId, row: &EffectRow, args: &[ArgRef]) {
    if !self.explain {
      return;
    }
    let source = Source {
      kind: EffectOriginKind::Callback,
      target: args
        .first()
        .map_or_else(|| "<expression>".to_owned(), |arg| self.label(arg.expr)),
      body: None,
    };
    let arguments = args.iter().map(|arg| self.argument(arg.expr)).collect();
    self.push_edge(at, source, &[], row, arguments);
  }

  /// Records the edge of an expression that performs a native effect by
  /// itself; `subject` is the expression the target text comes from.
  /// `native` is a constructor so that nothing is built outside explain
  /// mode.
  pub(super) fn trace_native(
    &mut self,
    at: ExprId,
    kind: EffectOriginKind,
    subject: ExprId,
    native: fn() -> EffectApp,
  ) {
    if !self.explain {
      return;
    }
    let source = Source {
      kind,
      target: self.label(subject),
      body: None,
    };
    self.push_edge(at, source, &[native()], &EffectRow::empty(), Vec::new());
  }

  /// Pushes one edge, with the same `handle` filtering as
  /// [`Checker::add_row`]: concrete effects and already bound variables
  /// are filtered, unbound variables are kept. `direct` holds the
  /// effects the source names; `through` holds what arrives through
  /// effect variables.
  fn push_edge(
    &mut self,
    at: ExprId,
    source: Source,
    direct: &[EffectApp],
    through: &EffectRow,
    arguments: Vec<Argument>,
  ) {
    let through = self.resolve_row(through);
    let Some(frame) = self.effect_frames.last_mut() else {
      return;
    };
    let unhandled = |apps: &[EffectApp]| -> Vec<DeclKey> {
      apps
        .iter()
        .filter(|app| !frame.handled.iter().any(|set| set.contains(&app.decl)))
        .map(|app| app.decl.clone())
        .collect()
    };
    let direct = unhandled(direct);
    let via = unhandled(&through.effects);
    if direct.is_empty() && via.is_empty() && through.vars.is_empty() {
      return;
    }
    frame.edges.push(PendingEdge {
      at,
      source,
      direct,
      via,
      vars: through.vars,
      arguments,
    });
  }

  /// The arguments whose parameter mentions one of `row`'s inference
  /// variables. A rigid variable in the row of a function value is an
  /// effect of that value itself, whatever its arguments are.
  fn callback_arguments(
    &mut self,
    row: &EffectRow,
    params: &[Type],
    args: &[ArgRef],
  ) -> Vec<Argument> {
    if row.vars.is_empty() {
      return Vec::new();
    }
    args
      .iter()
      .enumerate()
      .filter(|(index, _)| {
        params.get(*index).is_some_and(|param| {
          let mut rows = Vec::new();
          collect_function_rows(param, &mut rows);
          rows
            .iter()
            .flat_map(|found| &found.vars)
            .any(|var| matches!(var, EffectVar::Var(_)) && row.vars.contains(var))
        })
      })
      .map(|(_, arg)| self.argument(arg.expr))
      .collect()
  }

  /// What the argument `expr` supplies. Passing a function is a
  /// callback, even when the function has a visible body.
  fn argument(&mut self, expr: ExprId) -> Argument {
    let mut source = self.visible(expr);
    if matches!(
      source.kind,
      EffectOriginKind::Call | EffectOriginKind::Operation
    ) {
      source.kind = EffectOriginKind::Callback;
    }
    Argument { expr, source }
  }

  fn method_source(method: &MethodDecl) -> Source {
    let type_name = method
      .signature
      .receiver_type_name
      .as_deref()
      .unwrap_or_default();
    Source {
      kind: declared_kind(&method.signature),
      target: format!("{type_name}::{}", method.signature.name),
      body: (method.bare_specifier.is_none()).then_some((method.file, method.item, None)),
    }
  }

  /// The closure `id` of the body being checked.
  fn closure_source(&self, id: ExprId, target: String) -> Source {
    let declared = matches!(
      self.body.exprs.get(id.index()),
      Some(Expr::Closure {
        effects: Some(_),
        ..
      })
    );
    Source {
      kind: if declared {
        EffectOriginKind::DeclaredRow
      } else {
        EffectOriginKind::Call
      },
      target,
      body: Some((self.file, self.item_id, Some(id))),
    }
  }

  /// What `expr` refers to as a function, following the checker's own
  /// resolution at this point: a local binding shadows functions of the
  /// same name.
  fn visible(&mut self, expr: ExprId) -> Source {
    match self.resolved_exprs.get(&expr) {
      Some(ResolvedExpr::Operation(target)) => {
        return Source {
          kind: EffectOriginKind::Operation,
          target: format!("{}::{}", target.effect, target.operation),
          body: None,
        };
      },
      Some(ResolvedExpr::Method(target)) =>
        if let Some(method) = self.method_decl_of(target) {
          return Self::method_source(&method);
        },
      _ => {},
    }
    let target = self.label(expr);
    let opaque = |target| Source {
      kind: EffectOriginKind::Callback,
      target,
      body: None,
    };
    // Only a name, a path or `namespace.name` can name a function.
    let segments = match self.body.exprs.get(expr.index()) {
      Some(Expr::Closure { .. }) => return self.closure_source(expr, target),
      Some(Expr::Name(name)) => {
        if let Some(scope) = self
          .scopes
          .iter()
          .rev()
          .find(|scope| scope.contains_key(name))
        {
          return match scope.closure(name) {
            Some(id) => self.closure_source(id, target),
            None => opaque(target),
          };
        }
        vec![name.clone()]
      },
      Some(Expr::Path(segments)) => segments.clone(),
      Some(Expr::Member { object, name }) => {
        let (object, name) = (*object, name.clone());
        if let Some(method) = self.method_value(object, &name) {
          return Self::method_source(&method);
        }
        match self.body.exprs.get(object.index()) {
          Some(Expr::Name(namespace)) => vec![namespace.clone(), name],
          _ => Vec::new(),
        }
      },
      _ => Vec::new(),
    };
    if let Some((sig, Some((file, item)))) = self.resolve_callee_signature(&segments) {
      return Source {
        kind: declared_kind(&sig),
        target,
        body: Some((file, item, None)),
      };
    }
    let package = match segments.as_slice() {
      [name] => self.is_package_function(name),
      _ => self.is_package_member(expr),
    };
    if package {
      return Source {
        kind: EffectOriginKind::PackageCall,
        target,
        body: None,
      };
    }
    opaque(target)
  }

  /// The method that `object.name` names as a value.
  fn method_value(&mut self, object: ExprId, name: &str) -> Option<MethodDecl> {
    let ty = self.resolve(self.expr_types.get(&object)?);
    let origin = self.nominal_origin(&ty)?;
    if self.has_nominal_field(&ty, name) {
      return None;
    }
    visible_methods_of_decl(self.db, self.package, origin, self.file)
      .into_iter()
      .find(|method| method.signature.name == name)
  }

  /// Whether `callee` is `namespace.name` over a `@togi` package whose
  /// interface declares `name`. The shadowing rules are those of
  /// [`Checker::extern_callee_is_pure`].
  fn is_package_member(&self, callee: ExprId) -> bool {
    let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()) else {
      return false;
    };
    let Some(Expr::Name(head)) = self.body.exprs.get(object.index()) else {
      return false;
    };
    if self.scopes.iter().any(|scope| scope.contains_key(head)) || self.module_level_binds(head) {
      return false;
    }
    self
      .tree
      .items
      .iter()
      .find_map(|item| {
        let Item::Import(import) = item else {
          return None;
        };
        let source = import.source.as_deref()?;
        let binding = import.bindings.iter().find(|b| &b.local == head)?;
        Some((source, binding.kind))
      })
      .is_some_and(|(source, kind)| {
        kind == togi_hir::ImportBindingKind::Namespace
          && crate::pkg_interface::bare_pkg_fn_type(self.db, self.package, source, name).is_some()
      })
  }

  /// Whether `name` is a named import of a function from a `@togi`
  /// package. The caller has ruled out a local binding and a function of
  /// the module, which shadow the import.
  fn is_package_function(&self, name: &str) -> bool {
    self.tree.items.iter().any(|item| {
      let Item::Import(import) = item else {
        return false;
      };
      import.source.as_deref().is_some_and(|source| {
        import.bindings.iter().any(|binding| {
          binding.local == name
            && binding.kind == togi_hir::ImportBindingKind::Named
            && crate::pkg_interface::bare_pkg_fn_type(
              self.db,
              self.package,
              source,
              &binding.imported,
            )
            .is_some()
        })
      })
    })
  }

  /// The target text of an expression: its source path when it has one,
  /// else a fixed label.
  fn label(&self, id: ExprId) -> String {
    match self.body.exprs.get(id.index()) {
      Some(Expr::Name(name)) if name != "$capture" => name.clone(),
      Some(Expr::Path(segments)) => segments.join("::"),
      Some(Expr::Member { object, name }) => format!("{}.{name}", self.label(*object)),
      Some(Expr::Index { object, .. }) => format!("{}[]", self.label(*object)),
      Some(Expr::Call { callee, .. } | Expr::New { callee, .. }) => self.label(*callee),
      Some(Expr::Closure { .. }) => "<closure>".to_owned(),
      _ => "<expression>".to_owned(),
    }
  }

  /// The function rows of the type inferred for `argument`.
  fn argument_rows(&self, argument: ExprId) -> Vec<EffectRow> {
    let mut rows = Vec::new();
    if let Some(ty) = self.expr_types.get(&argument) {
      collect_function_rows(&self.resolve(ty), &mut rows);
    }
    rows.iter().map(|row| self.resolve_row(row)).collect()
  }

  /// Turns the recorded edges into one edge per effect, resolving the
  /// effect variables that were bound after the call.
  pub(super) fn settle_edges(&self, pending: Vec<PendingEdge>) -> Vec<EffectEdge> {
    let mut edges: Vec<EffectEdge> = Vec::new();
    for edge in pending {
      let settled = self.prune_row(&EffectRow {
        effects: Vec::new(),
        vars: edge.vars.clone(),
      });
      let source = edge.source;
      for decl in edge.direct {
        edges.push(EffectEdge {
          effect: EdgeEffect::Declared(decl),
          at: edge.at,
          kind: source.kind,
          target: source.target.clone(),
          body: source.body,
          weak: false,
        });
      }
      // A closure called by name or in place performs what its body
      // performs, so an effect that no argument supplies leads there.
      let closure = source.body.filter(|(_, _, closure)| closure.is_some());
      // Each effect that arrives through a variable, with the kind of
      // its edge.
      let through = edge
        .via
        .into_iter()
        .chain(settled.effects.into_iter().map(|app| app.decl))
        .map(|decl| (EdgeEffect::Declared(decl), EffectOriginKind::Callback))
        .chain(settled.vars.iter().filter_map(|var| {
          var.param_name().map(|name| {
            (
              EdgeEffect::Variable(name.to_owned()),
              EffectOriginKind::EffectVar,
            )
          })
        }));
      for (effect, kind) in through {
        let suppliers: Vec<&Argument> = edge
          .arguments
          .iter()
          .filter(|argument| {
            self
              .argument_rows(argument.expr)
              .iter()
              .any(|row| match &effect {
                EdgeEffect::Declared(decl) => row.contains_decl(decl),
                EdgeEffect::Variable(name) =>
                  row.vars.iter().any(|var| var.param_name() == Some(name)),
              })
          })
          .collect();
        if suppliers.is_empty() {
          edges.push(EffectEdge {
            effect,
            at: edge.at,
            kind: if closure.is_some() { source.kind } else { kind },
            target: source.target.clone(),
            body: closure,
            weak: closure.is_none() && !edge.arguments.is_empty(),
          });
          continue;
        }
        for supplier in suppliers {
          let supplied = &supplier.source;
          // A rigid variable that arrives through a value with no body
          // is the origin itself.
          let kind = if matches!(effect, EdgeEffect::Variable(_)) && supplied.is_opaque() {
            EffectOriginKind::EffectVar
          } else {
            supplied.kind
          };
          edges.push(EffectEdge {
            effect: effect.clone(),
            at: edge.at,
            kind,
            target: supplied.target.clone(),
            body: supplied.body,
            weak: false,
          });
        }
      }
    }
    let strong: Vec<EdgeEffect> = edges
      .iter()
      .filter(|edge| !edge.weak)
      .map(|edge| edge.effect.clone())
      .collect();
    edges.retain(|edge| !edge.weak || !strong.contains(&edge.effect));
    edges
  }
}

/// One edge of a checked body, ready for traversal.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Hop {
  effect: EdgeEffect,
  step: EffectStep,
  body: Option<Node>,
}

/// The performed row of a checked item, and the edges of its body and of
/// its closures, each in traversal order.
#[derive(Debug, PartialEq, Eq)]
struct CheckedItem {
  row: EffectRow,
  hops: FxHashMap<Option<ExprId>, Vec<Hop>>,
}

/// Checks the body of `item` in explain mode.
///
/// This is a query because the chains of many effect errors can pass
/// through the same items: each item is checked in this mode at most once.
#[salsa::tracked(returns(ref))]
fn checked_item(db: &dyn Db, package: Package, file: SourceFile, item: ItemId) -> CheckedItem {
  let with = togi_hir::function_body_with_source_map(db, file, item);
  let mut checker = Checker::new(db, package, file, item, &with.body);
  checker.explain = true;
  let types = checker.run();
  let path = file.path(db);
  let hops = std::mem::take(&mut checker.edges)
    .into_iter()
    .map(|(closure, edges)| {
      let hops = edges.into_iter().map(|edge| Hop {
        effect: edge.effect,
        step: EffectStep {
          file: path.to_owned(),
          range: with
            .source_map
            .expr_ranges
            .get(edge.at.index())
            .copied()
            .unwrap_or_default(),
          kind: edge.kind,
          target: edge.target,
        },
        body: edge.body,
      });
      (closure, ordered(hops.collect()))
    })
    .collect();
  CheckedItem {
    row: types.effect_row.unwrap_or_default(),
    hops,
  }
}

/// The hops of one body in traversal order, without repeats. One call
/// can reach an effect through several effect variables. The sort is
/// stable, so hops that differ only in the body they lead to keep the
/// order of their arguments.
fn ordered(mut hops: Vec<Hop>) -> Vec<Hop> {
  hops.sort_by(|a, b| {
    let key = |hop: &Hop| (hop.step.range.start(), hop.step.range.end(), hop.step.kind);
    key(a)
      .cmp(&key(b))
      .then_with(|| a.step.target.cmp(&b.step.target))
      .then_with(|| a.effect.cmp(&b.effect))
  });
  let mut seen: FxHashSet<Hop> = FxHashSet::default();
  hops.retain(|hop| seen.insert(hop.clone()));
  hops
}

/// The search for origin chains in one package.
#[derive(Clone, Copy)]
struct Explainer<'a> {
  db: &'a dyn Db,
  package: Package,
}

impl<'a> Explainer<'a> {
  fn hops(self, (file, item, closure): Node) -> &'a [Hop] {
    checked_item(self.db, self.package, file, item)
      .hops
      .get(&closure)
      .map_or(&[], Vec::as_slice)
  }

  /// Breadth-first search for the origins of `effect`, returning at
  /// most `limit` chains, shortest first.
  ///
  /// Chains of equal length are ordered hop by hop. They first differ at
  /// two hops of one body, which the queue visits in that body's order,
  /// so the order never depends on a comparison between modules.
  fn chains(self, start: Node, effect: &EdgeEffect, limit: usize) -> Vec<Vec<EffectStep>> {
    // The call steps that lead to each queued body, as a parent tree.
    let mut path: Vec<(Option<usize>, EffectStep)> = Vec::new();
    let mut queue: VecDeque<(Node, Option<usize>)> = VecDeque::from([(start, None)]);
    let mut visited: FxHashSet<Node> = FxHashSet::from_iter([start]);
    let mut chains: Vec<Vec<EffectStep>> = Vec::new();
    // Bodies that a chain already ends at. Another reference to one adds
    // no new origin.
    let mut ended: FxHashSet<Node> = FxHashSet::default();
    // Chains that end in a cycle. They explain the effect only when no
    // chain reaches an origin, as when a function's own declared row is
    // the only source.
    let mut cycles: Vec<Vec<EffectStep>> = Vec::new();
    while let Some((node, parent)) = queue.pop_front() {
      for hop in self.hops(node).iter().filter(|hop| &hop.effect == effect) {
        let mut cyclic = false;
        // An effect variable belongs to one item, so another item's
        // variable of the same name is not the same effect.
        let followed = hop.body.filter(|(file, item, _)| {
          matches!(effect, EdgeEffect::Declared(_)) || (*file, *item) == (node.0, node.1)
        });
        if let Some(next) = followed {
          if matches!(
            hop.step.kind,
            EffectOriginKind::Call | EffectOriginKind::Callback
          ) {
            if visited.contains(&next) {
              cyclic = true;
            } else if self.hops(next).iter().any(|hop| &hop.effect == effect) {
              visited.insert(next);
              queue.push_back((next, Some(path.len())));
              path.push((parent, hop.step.clone()));
              continue;
            }
          } else {
            cyclic = next == start;
          }
        }
        if !cyclic && hop.body.is_some_and(|body| !ended.insert(body)) {
          continue;
        }
        let mut chain = vec![hop.step.clone()];
        let mut at = parent;
        while let Some(index) = at {
          let (next, step) = &path[index];
          chain.push(step.clone());
          at = *next;
        }
        chain.reverse();
        if cyclic {
          cycles.push(chain);
          continue;
        }
        // Two bodies with the same label can give the same chain.
        if chains.contains(&chain) {
          continue;
        }
        chains.push(chain);
        if chains.len() == limit {
          return chains;
        }
      }
    }
    if chains.is_empty() {
      cycles.truncate(limit);
      return cycles;
    }
    chains
  }
}

/// Explains why the body of `item` performs each effect of its performed
/// row (not its declared row): one explanation per effect declaration,
/// in canonical row order, then one per effect parameter, by name.
///
/// `effect_filter` keeps only the effect of exactly that name. With
/// `all`, each explanation holds one shortest chain per distinct origin,
/// up to [`DEFAULT_MAX_CHAINS`]; otherwise it holds one shortest chain.
///
/// Chains follow calls into any module of `package` and into closures
/// whose body the caller can see. A chain ends at a callee that declares
/// its row, at an `@togi` package call, at a native origin, or at a
/// function value without a visible body.
#[must_use]
pub fn explain_effect(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
  effect_filter: Option<&str>,
  all: bool,
) -> Vec<EffectExplanation> {
  let selected = |name: &str, _: &EdgeEffect| effect_filter.is_none_or(|filter| filter == name);
  explain(db, package, file, item, selected, all)
    .into_iter()
    .filter_map(|(_, explanation)| {
      debug_assert!(
        !explanation.chains.is_empty(),
        "no origin chain for the performed effect `{}`",
        explanation.effect
      );
      (!explanation.chains.is_empty()).then_some(explanation)
    })
    .collect()
}

/// One shortest chain for each effect of the performed row of `item` that
/// is in `effects`, in the order of [`explain_effect`]. Effects are told
/// apart by declaration, because two declarations can share a name.
pub(super) fn explain_declared(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
  effects: &[EdgeEffect],
) -> Vec<(EdgeEffect, EffectExplanation)> {
  let selected = |_: &str, effect: &EdgeEffect| effects.contains(effect);
  explain(db, package, file, item, selected, false)
}

/// The explanations of the effects that `selected` keeps. An explanation
/// has no chain if the checker recorded no edge for its effect.
fn explain(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
  selected: impl Fn(&str, &EdgeEffect) -> bool,
  all: bool,
) -> Vec<(EdgeEffect, EffectExplanation)> {
  let explainer = Explainer { db, package };
  let start = (file, item, None);
  let row = &checked_item(db, package, file, item).row;
  let mut effects: Vec<(String, EdgeEffect)> = Vec::new();
  for app in row.sorted_effects() {
    let effect = EdgeEffect::Declared(app.decl);
    if !effects.iter().any(|(_, seen)| *seen == effect) {
      effects.push((app.name, effect));
    }
  }
  let mut vars: Vec<&str> = row.vars.iter().filter_map(EffectVar::param_name).collect();
  vars.sort_unstable();
  vars.dedup();
  effects.extend(
    vars
      .into_iter()
      .map(|name| (name.to_owned(), EdgeEffect::Variable(name.to_owned()))),
  );
  let limit = if all { DEFAULT_MAX_CHAINS + 1 } else { 1 };
  effects
    .into_iter()
    .filter(|(name, effect)| selected(name, effect))
    .map(|(name, effect)| {
      let mut chains = explainer.chains(start, &effect, limit);
      let truncated = all && chains.len() > DEFAULT_MAX_CHAINS;
      chains.truncate(DEFAULT_MAX_CHAINS);
      (effect, EffectExplanation {
        effect: name,
        chains,
        truncated,
      })
    })
    .collect()
}
