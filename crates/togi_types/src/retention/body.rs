//! The walk over one function body.
//!
//! Every binding holds one [`Shares`] for the whole body, whatever the
//! order of its writes, and the body is walked again until no binding
//! grows. Bindings need no alias analysis: a write through one binding
//! never shows in another (ADR-0006), so only the binding written to
//! gains the stored value.

use std::collections::BTreeMap;

use togi_db::{Db, Package, SourceFile};
use togi_hir::{
  ArrayPatternElement,
  Body,
  CallArg,
  ConstructorKind,
  ConstructorTarget,
  Expr,
  ExprId,
  ForIterable,
  HandlerClause,
  IfCondition,
  ImportBindingKind,
  Item,
  ItemId,
  JsxAttribute,
  JsxTag,
  ModuleItemTree,
  Pattern,
  PatternId,
  RecordField,
  ResolvedExpr,
  ResolvedPattern,
  Statement,
};

use super::{
  RetentionSummary,
  builtins::{BuiltinCallback, BuiltinMethod, BuiltinResult, builtin_method},
  fn_retention,
  path::{PathStep, ShareSource, Shares, ValuePath},
  shape::{cut_recursion, field_names, is_newtype_struct, is_primitive, is_reference},
};
use crate::{
  infer::{BodyTypes, IntrinsicCallKind, PropagateKind, infer_body, module_let_bindings},
  signatures::{export_origin, namespace_module, target_module},
  ty::{Type, TypeData},
};

/// How deep expressions may nest before the walk gives up and the
/// function gets the conservative summary.
const MAX_DEPTH: usize = 256;

/// How often the body is walked before giving up likewise. A walk only
/// repeats when a binding grew, so real bodies settle in two or three.
const MAX_WALKS: usize = 64;

/// The identity of a binding, stable across walks.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
  Param(usize),
  /// A name bound by the pattern with this root.
  Pattern(PatternId, String),
  /// A parameter of a closure or local `fn`.
  ClosureParam(ExprId, usize),
  /// A local `fn`, by its closure expression.
  LocalFn(ExprId),
  /// A parameter of a handler clause: `handle`, clause, parameter.
  ClauseParam(ExprId, usize, usize),
}

#[derive(Debug, Clone)]
struct Binding {
  key: Key,
  /// The closure this binding always holds, when that is known.
  closure: Option<ExprId>,
}

/// Where `return` goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Exit {
  Function,
  Closure(ExprId),
  /// The clauses of a `handle`.
  Clauses(ExprId),
}

/// The function a callee expression names, as far as it is known.
enum Callee {
  Closure(ExprId),
  Function(RetentionSummary),
  Unknown,
}

struct Arg {
  expr: ExprId,
  /// The value as written; for a spread argument, what is spread.
  written: Shares,
  /// The name of a named argument.
  key: Option<String>,
  spread: bool,
  /// The value a parameter receives.
  value: Shares,
}

/// A closure being walked: the bindings of scopes below `scope` belong
/// to it, the others are captured.
struct Capture {
  scope: usize,
  held: Shares,
}

struct Walk<'a> {
  db: &'a dyn Db,
  package: Package,
  file: SourceFile,
  tree: &'a ModuleItemTree,
  body: &'a Body,
  types: &'a BodyTypes,
  expr_types: Vec<Option<Type>>,
  exprs: BTreeMap<ExprId, ResolvedExpr>,
  patterns: BTreeMap<PatternId, ResolvedPattern>,
  param_types: Vec<Type>,
  scopes: Vec<BTreeMap<String, Binding>>,
  values: BTreeMap<Key, Shares>,
  results: BTreeMap<Exit, Shares>,
  exits: Vec<Exit>,
  captures: Vec<Capture>,
  kept: Vec<bool>,
  /// Whether this walk changed `values`, `results` or `kept`.
  grew: bool,
  depth: usize,
  /// See [`Walk::quiet_expr`].
  quiet: Option<ExprId>,
  gave_up: bool,
}

/// The summary of the function `item`, computed from its body.
pub(super) fn summarize(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> RetentionSummary {
  let body = togi_hir::function_body(db, file, item);
  let types = infer_body(db, package, file, item);
  let resolved = togi_hir::resolve_body(db, package, file, item);
  let signature = crate::signatures::item_signature(db, package, file, item);
  let count = body.params.len();
  let mut exprs: BTreeMap<ExprId, ResolvedExpr> = resolved.exprs.iter().cloned().collect();
  for (id, target) in &types.expr_ctors {
    exprs.insert(*id, ResolvedExpr::Constructor(target.clone()));
  }
  let mut patterns: BTreeMap<PatternId, ResolvedPattern> =
    resolved.patterns.iter().cloned().collect();
  for (id, info) in &types.pattern_ctors {
    patterns.insert(*id, ResolvedPattern::Constructor(info.clone()));
  }
  let mut expr_types = vec![None; body.exprs.len()];
  for (id, ty) in &types.expr_types {
    if let Some(slot) = expr_types.get_mut(id.index()) {
      *slot = Some(ty.clone());
    }
  }
  // A cast lowers to its argument, so the argument may be of either type.
  for cast in &body.casts {
    if let Some(slot) = expr_types.get_mut(cast.argument.index()) {
      *slot = None;
    }
  }
  let param_types: Vec<Type> = (0 .. count)
    .map(|index| {
      signature
        .params
        .get(index)
        .and_then(|param| param.ty.clone())
        .or_else(|| types.param_types.get(index).cloned())
        .unwrap_or_else(Type::unknown)
    })
    .collect();
  let return_type = signature
    .return_type
    .clone()
    .or_else(|| types.return_type.clone())
    .unwrap_or_else(Type::unknown);
  let mut walk = Walk {
    db,
    package,
    file,
    tree: togi_hir::module_item_tree(db, file),
    body,
    types,
    expr_types,
    exprs,
    patterns,
    param_types,
    scopes: Vec::new(),
    values: BTreeMap::new(),
    results: BTreeMap::new(),
    exits: vec![Exit::Function],
    captures: Vec::new(),
    kept: vec![false; count],
    grew: true,
    depth: 0,
    quiet: None,
    gave_up: false,
  };
  let mut walks = 0;
  while walk.grew && !walk.gave_up {
    walk.grew = false;
    walk.function();
    walks += 1;
    walk.gave_up |= walks == MAX_WALKS;
  }
  if walk.gave_up {
    return RetentionSummary::conservative(count);
  }
  walk.finish(&return_type)
}

impl Walk<'_> {
  fn function(&mut self) {
    let body = self.body;
    let mut scope = BTreeMap::new();
    for (index, param) in body.params.iter().enumerate() {
      scope.insert(param.name.clone(), Binding {
        key: Key::Param(index),
        closure: None,
      });
      if !is_primitive(self.db, self.package, &self.param_types[index]) {
        self.bind_value(Key::Param(index), &Shares::param(index, ValuePath::root()));
      }
    }
    self.scopes = vec![scope];
    for clause in body.requires.iter().chain(&body.ensures) {
      self.expr(clause.expr);
    }
    let result = self.block(&body.statements, body.tail);
    self.exit_with(Exit::Function, &result);
  }

  fn finish(mut self, return_type: &Type) -> RetentionSummary {
    let result = if is_primitive(self.db, self.package, return_type) {
      Shares::default()
    } else {
      self.results.remove(&Exit::Function).unwrap_or_default()
    };
    let mut shares = Shares::default();
    for share in result.iter() {
      let mut share = share.clone();
      share.at = cut_recursion(self.db, self.package, return_type, &share.at);
      if share.source == ShareSource::Outside {
        // What was handed out during the call may be what came back.
        for (index, kept) in self.kept.iter().enumerate() {
          if *kept {
            shares.extend(
              &Shares::param(index, ValuePath::root())
                .anywhere()
                .stored_at(&share.at),
            );
          }
        }
      }
      share.captured = false;
      shares.insert(share);
    }
    // Held by the result, but not the result itself: the container or
    // closure that is returned keeps the value.
    let mut kept = self.kept;
    for share in result.iter() {
      if let ShareSource::Param { index, .. } = share.source
        && (share.captured || share.at != ValuePath::root())
      {
        kept[index] = true;
      }
    }
    RetentionSummary::new(kept, &shares)
  }

  // ---------- state ----------

  fn bind_value(&mut self, key: Key, value: &Shares) {
    self.grew |= self.values.entry(key).or_default().extend(value);
  }

  fn exit_with(&mut self, exit: Exit, value: &Shares) {
    self.grew |= self.results.entry(exit).or_default().extend(value);
  }

  /// The value may be used after the call by something that is not known.
  fn keep(&mut self, value: &Shares) {
    for share in value.iter() {
      if let ShareSource::Param { index, .. } = share.source
        && !std::mem::replace(&mut self.kept[index], true)
      {
        self.grew = true;
      }
    }
  }

  /// What code that is not known may return after it was given `values`.
  fn unknown_result(&mut self, values: &[&Shares]) -> Shares {
    let mut result = Shares::outside();
    for value in values {
      self.keep(value);
      result.extend(&value.anywhere());
    }
    result
  }

  fn lookup(&mut self, name: &str) -> Option<Binding> {
    let (scope, binding) = self
      .scopes
      .iter()
      .enumerate()
      .rev()
      .find_map(|(index, scope)| scope.get(name).map(|binding| (index, binding.clone())))?;
    if let Some(value) = self.values.get(&binding.key) {
      for capture in &mut self.captures {
        if scope < capture.scope {
          capture.held.extend(&value.captured());
        }
      }
    }
    Some(binding)
  }

  fn is_local(&self, name: &str) -> bool {
    self.scopes.iter().any(|scope| scope.contains_key(name))
  }

  // ---------- types ----------

  fn ty(&self, id: ExprId) -> Option<&Type> {
    self.expr_types.get(id.index()).and_then(Option::as_ref)
  }

  fn is_reference(&self, id: ExprId) -> bool {
    self
      .ty(id)
      .is_none_or(|ty| is_reference(self.db, self.package, ty))
  }

  /// Whether `object.name` is `.0` on a one-field newtype struct: a
  /// transparent (zero-step) projection, since the newtype is its
  /// payload at runtime (ADR-0021).
  fn is_newtype_zero(&self, object: ExprId, name: &str) -> bool {
    togi_hir::parse_tuple_index(name) == Some(0)
      && self
        .ty(object)
        .is_some_and(|ty| is_newtype_struct(self.db, self.package, ty))
  }

  /// The value one step into `value`; `reference` says whether others
  /// may write the object it is read from.
  fn read(&self, value: &Shares, step: &PathStep, reference: bool) -> Shares {
    let mut out = self.cut(&value.project(step));
    if reference {
      out.extend(&Shares::outside());
    }
    out
  }

  /// Cuts the places of arguments where their type repeats.
  fn cut(&self, value: &Shares) -> Shares {
    value.map(|mut share| {
      if let ShareSource::Param { index, path } = &mut share.source {
        *path = cut_recursion(self.db, self.package, &self.param_types[*index], path);
      }
      share
    })
  }

  fn element(&self, value: &Shares, of: ExprId) -> Shares {
    self.read(value, &PathStep::Element, self.is_reference(of))
  }

  /// One item of iterating `of`: a `Map` yields new `[key, value]` pairs.
  fn item(&self, value: &Shares, of: ExprId) -> Shares {
    let element = self.element(value, of);
    let Some(ty) = self.ty(of) else {
      return value.anywhere().union(&element);
    };
    if ty.is_js_map() || matches!(ty.data(), TypeData::Map(..)) {
      element.stored_at(&in_new_container())
    } else if self.is_reference(of) && !ty.is_js_array() {
      value.anywhere().union(&element)
    } else {
      element
    }
  }

  // ---------- statements and patterns ----------

  fn block(&mut self, statements: &[Statement], tail: Option<ExprId>) -> Shares {
    let mut scope = BTreeMap::new();
    for statement in statements {
      if let Statement::LocalFn { name, definition } = statement {
        scope.insert(name.clone(), Binding {
          key: Key::LocalFn(*definition),
          closure: Some(*definition),
        });
      }
    }
    self.scopes.push(scope);
    for statement in statements {
      self.statement(statement);
    }
    let value = tail.map_or_else(Shares::default, |tail| self.expr(tail));
    self.scopes.pop();
    value
  }

  fn statement(&mut self, statement: &Statement) {
    match statement {
      Statement::Let {
        pattern,
        init,
        else_block,
        ..
      } => {
        let closure = self.names_closure(*pattern, *init);
        let value = if closure.is_some() {
          self.quiet_expr(*init)
        } else {
          self.expr(*init)
        };
        if let Some(block) = else_block {
          self.expr(*block);
        }
        self.bind(*pattern, &value);
        if let Some(name) = closure
          && let Some(binding) = self
            .scopes
            .last_mut()
            .and_then(|scope| scope.get_mut(&name))
        {
          binding.closure = Some(*init);
        }
      },
      Statement::Assign {
        target,
        operator,
        value,
      } => {
        self.expr(*target);
        let value = self.expr(*value);
        // A compound assignment computes a primitive.
        if operator.is_none() {
          self.store(*target, &[], &value);
        }
      },
      Statement::Expr(id) => {
        self.expr(*id);
      },
      Statement::Return(value) => self.return_value(*value),
      Statement::LocalFn { definition, .. } => {
        let value = self.quiet_expr(*definition);
        self.bind_value(Key::LocalFn(*definition), &value);
      },
      Statement::For {
        pattern,
        iterable,
        body,
      } => {
        let item = match iterable {
          ForIterable::Expr(id) => {
            let value = self.expr(*id);
            self.item(&value, *id)
          },
          ForIterable::Range { start, end, .. } => {
            self.expr(*start);
            self.expr(*end);
            Shares::default()
          },
        };
        self.scopes.push(BTreeMap::new());
        self.bind(*pattern, &item);
        self.expr(*body);
        self.scopes.pop();
      },
      Statement::While { condition, body } => {
        self.scopes.push(BTreeMap::new());
        self.condition(*condition);
        self.expr(*body);
        self.scopes.pop();
      },
      Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
    }
  }

  fn condition(&mut self, condition: IfCondition) {
    match condition {
      IfCondition::Expr(id) => {
        self.expr(id);
      },
      IfCondition::Let { pattern, value } => {
        let value = self.expr(value);
        self.bind(pattern, &value);
      },
    }
  }

  fn return_value(&mut self, value: Option<ExprId>) {
    let value = value.map_or_else(Shares::default, |id| self.expr(id));
    self.leave_with(&value);
  }

  /// `return value`, from the innermost function. Inside a handler
  /// clause it may leave the clause or the function around it.
  fn leave_with(&mut self, value: &Shares) {
    for exit in self.exits.clone().into_iter().rev() {
      self.exit_with(exit, value);
      if !matches!(exit, Exit::Clauses(_)) {
        break;
      }
    }
  }

  /// The name of a plain `let name = closure`, which always holds that
  /// closure.
  fn names_closure(&self, pattern: PatternId, init: ExprId) -> Option<String> {
    match (
      self.body.patterns.get(pattern.index()),
      self.body.exprs.get(init.index()),
    ) {
      (
        Some(Pattern::Identifier {
          name,
          mutable: false,
        }),
        Some(Expr::Closure { .. }),
      ) if !self.patterns.contains_key(&pattern) => Some(name.clone()),
      _ => None,
    }
  }

  fn bind(&mut self, pattern: PatternId, value: &Shares) {
    self.bind_in(pattern, pattern, value, 0);
  }

  /// Binds the names of `id`, a part of the pattern `root`.
  fn bind_in(&mut self, root: PatternId, id: PatternId, value: &Shares, depth: usize) {
    if depth > MAX_DEPTH {
      self.gave_up = true;
      return;
    }
    let body = self.body;
    let Some(pattern) = body.patterns.get(id.index()) else {
      return;
    };
    let reference = self
      .types
      .pattern_type(id)
      .is_none_or(|ty| is_reference(self.db, self.package, ty));
    match self.patterns.get(&id).cloned() {
      Some(ResolvedPattern::Constructor(info)) => {
        for field in &info.fields {
          let part = field.key.as_ref().map_or_else(
            || value.clone(),
            |key| self.read(value, &PathStep::Field(key.clone()), reference),
          );
          self.bind_in(root, field.pattern, &part, depth + 1);
        }
        return;
      },
      Some(ResolvedPattern::NumberConstant(_)) => return,
      Some(ResolvedPattern::TypeTest) => {
        if let Pattern::PathVariant { fields, .. } = pattern {
          for field in fields {
            self.bind_in(root, field.pattern, value, depth + 1);
          }
        }
        return;
      },
      None => {},
    }
    match pattern {
      Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } => {
        // Alternatives of an or-pattern share one binding per name.
        let key = Key::Pattern(root, name.clone());
        self.bind_value(key.clone(), value);
        if let Some(scope) = self.scopes.last_mut() {
          scope.insert(name.clone(), Binding { key, closure: None });
        }
      },
      Pattern::Tuple(parts) => {
        let element = self.read(value, &PathStep::Element, reference);
        for part in parts {
          self.bind_in(root, *part, &element, depth + 1);
        }
      },
      Pattern::Array(parts) => {
        let element = self.read(value, &PathStep::Element, reference);
        for part in parts {
          match part {
            ArrayPatternElement::Pattern(part) => self.bind_in(root, *part, &element, depth + 1),
            ArrayPatternElement::Rest(Some(part)) => {
              let rest = element.stored_at(&in_new_container());
              self.bind_in(root, *part, &rest, depth + 1);
            },
            ArrayPatternElement::Rest(None) => {},
          }
        }
      },
      Pattern::Or(parts) =>
        for part in parts {
          self.bind_in(root, *part, value, depth + 1);
        },
      Pattern::Record { fields, .. } =>
        for field in fields {
          let part = self.read(value, &PathStep::Field(field.key.clone()), reference);
          self.bind_in(root, field.pattern, &part, depth + 1);
        },
      // An unresolved constructor: any part of the value.
      Pattern::PathVariant { fields, .. } =>
        for field in fields {
          self.bind_in(root, field.pattern, &value.anywhere(), depth + 1);
        },
      Pattern::Range { .. }
      | Pattern::Wildcard
      | Pattern::Rest
      | Pattern::Literal(_)
      | Pattern::Unsupported { .. } => {},
    }
  }

  // ---------- writes ----------

  /// The binding `target` is a place of, the steps from it, and whether
  /// an object others may write lies on the way.
  fn place(&mut self, target: ExprId) -> Option<(Key, Vec<PathStep>, bool)> {
    let mut steps = Vec::new();
    let mut reference = false;
    let mut here = target;
    let body = self.body;
    loop {
      let (object, step) = match body.exprs.get(here.index())? {
        Expr::Name(name) => {
          let binding = self.lookup(name)?;
          steps.reverse();
          return Some((binding.key, steps, reference));
        },
        Expr::Member { object, name } if self.is_newtype_zero(*object, name) => {
          // `.0` on a newtype adds no step: the place below it is
          // the place of the object itself.
          reference |= self.is_reference(*object);
          here = *object;
          continue;
        },
        Expr::Member { object, name } => (
          *object,
          if togi_hir::is_tuple_index_name(name) {
            PathStep::Element
          } else {
            PathStep::Field(name.clone())
          },
        ),
        Expr::Index { object, .. } => (*object, PathStep::Element),
        _ => return None,
      };
      reference |= self.is_reference(object);
      steps.push(step);
      here = object;
    }
  }

  /// `value` is stored `below` the place `target`.
  fn store(&mut self, target: ExprId, below: &[PathStep], value: &Shares) {
    let place = self.place(target);
    let reference = !below.is_empty() && self.is_reference(target);
    match place {
      Some((key, steps, on_the_way)) => {
        if reference || on_the_way {
          self.keep(value);
        }
        let path = steps
          .into_iter()
          .chain(below.iter().cloned())
          .fold(ValuePath::root(), ValuePath::then);
        self.bind_value(key, &value.stored_at(&path));
      },
      // A module binding, an import, or an object that has no name here.
      None => self.keep(value),
    }
  }

  // ---------- expressions ----------

  fn expr(&mut self, id: ExprId) -> Shares {
    if self.depth >= MAX_DEPTH {
      self.gave_up = true;
      return Shares::default();
    }
    let body = self.body;
    let Some(expr) = body.exprs.get(id.index()) else {
      return Shares::default();
    };
    if self.quiet.take() != Some(id)
      && let Some(closure) = self.known_closure(id)
    {
      self.expose(closure);
    }
    self.depth += 1;
    let value = match expr {
      Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => self.leaf(id, expr),
      Expr::Array(_) | Expr::Tuple(_) | Expr::Record { .. } | Expr::Jsx { .. } =>
        self.literal(expr),
      Expr::If { .. } | Expr::Match { .. } | Expr::Block { .. } | Expr::Handle { .. } =>
        self.scoped(id, expr),
      Expr::Closure {
        params,
        body: inner,
        ..
      } => self.closure(id, params.iter().map(|param| param.name.clone()), *inner),
      Expr::Call { .. } | Expr::Pipe { .. } | Expr::New { .. } => self.any_call(id, expr),
      _ => self.postfix(id, expr),
    };
    self.depth -= 1;
    if self
      .ty(id)
      .is_some_and(|ty| is_primitive(self.db, self.package, ty))
    {
      return Shares::default();
    }
    value
  }

  /// Walks an expression whose value, if it is a closure of this body,
  /// is only called by code the walk follows, or exposed by the caller.
  fn quiet_expr(&mut self, id: ExprId) -> Shares {
    self.quiet = Some(id);
    self.expr(id)
  }

  /// Code that is not known may call this closure, with any arguments.
  fn expose(&mut self, closure: ExprId) {
    for index in 0 .. self.closure_arity(closure) {
      self.bind_value(Key::ClosureParam(closure, index), &Shares::outside());
    }
  }

  /// Whether the walk follows every call this call makes of its
  /// arguments (see [`Self::call_back`]).
  fn takes_callback(&self, id: ExprId, callee: ExprId) -> bool {
    if self.types.method_calls.iter().any(|(expr, _)| *expr == id) {
      return false;
    }
    if self
      .types
      .intrinsic_calls
      .iter()
      .any(|(expr, _)| *expr == id)
    {
      return true;
    }
    let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()) else {
      return false;
    };
    self.ty(*object).is_some_and(|ty| {
      ty.is_ref() && name == "update"
        || builtin_method(ty, name).is_some_and(|method| method.callback.is_some())
    })
  }

  fn exprs(&mut self, ids: &[ExprId]) {
    for id in ids {
      self.expr(*id);
    }
  }

  fn leaf(&mut self, id: ExprId, expr: &Expr) -> Shares {
    match expr {
      Expr::Name(name) => {
        if let Some(binding) = self.lookup(name) {
          return self.values.get(&binding.key).cloned().unwrap_or_default();
        }
        if self.exprs.contains_key(&id) {
          // A nullary variant, or a function-like name.
          return Shares::default();
        }
        if matches!(self.callee(id), Callee::Function(_)) {
          return Shares::default();
        }
        Shares::outside()
      },
      Expr::Path(_) => match self.exprs.get(&id) {
        Some(_) => Shares::default(),
        None => Shares::outside(),
      },
      Expr::Unsupported { .. } => Shares::outside(),
      _ => Shares::default(),
    }
  }

  fn literal(&mut self, expr: &Expr) -> Shares {
    let mut out = Shares::default();
    match expr {
      Expr::Array(elems) | Expr::Tuple(elems) =>
        for elem in elems {
          let value = if let Some(Expr::Spread(inner)) = self.body.exprs.get(elem.index()) {
            let value = self.expr(*inner);
            self.item(&value, *inner)
          } else {
            self.expr(*elem)
          };
          out.extend(&value.stored_at(&in_new_container()));
        },
      Expr::Record { fields } =>
        for field in fields {
          match field {
            RecordField::Field { key, value } => {
              let value = self.expr(*value);
              out.without_field(key);
              out.extend(&value.stored_at(&field_path(key)));
            },
            RecordField::Spread(base) => {
              let value = self.expr(*base);
              out.extend(&self.spread_fields(&value, *base));
            },
          }
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        // An element is built by the JSX runtime, which is an extern.
        let mut parts = Vec::new();
        if let JsxTag::Component(tag) = tag {
          parts.push(self.expr(*tag));
        }
        for value in attributes.iter().map(JsxAttribute::value) {
          parts.push(self.expr(value));
        }
        for child in children {
          parts.push(self.expr(*child));
        }
        out = self.unknown_result(&parts.iter().collect::<Vec<_>>());
      },
      _ => {},
    }
    out
  }

  /// The fields `...base` copies into a new object.
  fn spread_fields(&self, value: &Shares, base: ExprId) -> Shares {
    let steps = self
      .ty(base)
      .and_then(|ty| field_names(self.db, self.package, ty))
      .map_or_else(
        || vec![PathStep::Element],
        |names| names.into_iter().map(PathStep::Field).collect(),
      );
    let reference = self.is_reference(base);
    let mut out = Shares::default();
    for step in steps {
      let part = self.read(value, &step, reference);
      out.extend(&part.stored_at(&ValuePath::root().then(step)));
    }
    out
  }

  fn scoped(&mut self, id: ExprId, expr: &Expr) -> Shares {
    match expr {
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        self.scopes.push(BTreeMap::new());
        self.condition(*condition);
        let mut value = self.expr(*then_branch);
        self.scopes.pop();
        if let Some(branch) = else_branch {
          value.extend(&self.expr(*branch));
        }
        value
      },
      Expr::Match { subject, arms } => {
        let subject = self.expr(*subject);
        let mut value = Shares::default();
        for arm in arms {
          self.scopes.push(BTreeMap::new());
          self.bind(arm.pattern, &subject);
          if let Some(guard) = arm.guard {
            self.expr(guard);
          }
          value.extend(&self.expr(arm.body));
          self.scopes.pop();
        }
        value
      },
      Expr::Block { statements, tail } => self.block(statements, *tail),
      Expr::Handle { expr, clauses } => self.handle(id, *expr, clauses),
      _ => Shares::default(),
    }
  }

  fn handle(&mut self, id: ExprId, handled: ExprId, clauses: &[HandlerClause]) -> Shares {
    let mut value = self.expr(handled);
    self.exits.push(Exit::Clauses(id));
    for (index, clause) in clauses.iter().enumerate() {
      let (params, body, input) = match clause {
        // What an operation is performed with comes from code that is
        // not known here.
        HandlerClause::Operation { params, body, .. } => (params, *body, Shares::outside()),
        HandlerClause::Return { params, body } => (params, *body, value.clone()),
      };
      let mut scope = BTreeMap::new();
      for (position, param) in params.iter().enumerate() {
        let key = Key::ClauseParam(id, index, position);
        self.bind_value(key.clone(), &input);
        scope.insert(param.name.clone(), Binding { key, closure: None });
      }
      self.scopes.push(scope);
      let result = self.expr(body);
      self.scopes.pop();
      self.exit_with(Exit::Clauses(id), &result);
    }
    self.exits.pop();
    // A clause's value goes to whoever performed the operation, or is
    // the value of the whole `handle`.
    let results = self
      .results
      .get(&Exit::Clauses(id))
      .cloned()
      .unwrap_or_default();
    if clauses
      .iter()
      .any(|clause| matches!(clause, HandlerClause::Operation { .. }))
    {
      self.keep(&results);
    }
    value.extend(&results);
    value
  }

  fn closure(&mut self, id: ExprId, params: impl Iterator<Item = String>, body: ExprId) -> Shares {
    let mut scope = BTreeMap::new();
    for (index, name) in params.enumerate() {
      let key = Key::ClosureParam(id, index);
      scope.insert(name, Binding { key, closure: None });
    }
    self.captures.push(Capture {
      scope: self.scopes.len(),
      held: Shares::default(),
    });
    self.scopes.push(scope);
    self.exits.push(Exit::Closure(id));
    let result = self.expr(body);
    self.exit_with(Exit::Closure(id), &result);
    self.exits.pop();
    self.scopes.pop();
    let held = self
      .captures
      .pop()
      .map_or_else(Shares::default, |capture| capture.held);
    let results = self
      .results
      .get(&Exit::Closure(id))
      .map_or_else(Shares::default, Shares::captured);
    held.union(&results)
  }

  fn postfix(&mut self, id: ExprId, expr: &Expr) -> Shares {
    match expr {
      Expr::Member { object, name } => {
        if matches!(self.callee(id), Callee::Function(_)) {
          return Shares::default();
        }
        let value = self.expr(*object);
        if self.is_newtype_zero(*object, name) {
          // Zero-step projection: the read is the object itself.
          return value;
        }
        let is_method = self.types.method_values.iter().any(|(expr, _)| *expr == id);
        let is_builtin = self
          .ty(*object)
          .is_some_and(|ty| builtin_method(ty, name).is_some() || ty.is_ref());
        if is_method || is_builtin {
          // A method taken as a value holds its receiver.
          return value.captured().union(&value.anywhere());
        }
        self.read(
          &value,
          &if togi_hir::is_tuple_index_name(name) {
            PathStep::Element
          } else {
            PathStep::Field(name.clone())
          },
          self.is_reference(*object),
        )
      },
      Expr::Index { object, index } => {
        let value = self.expr(*object);
        self.expr(*index);
        self.element(&value, *object)
      },
      Expr::Unsafe(inner) | Expr::Spread(inner) | Expr::Await(inner) => self.expr(*inner),
      Expr::Try(inner) => {
        let value = self.expr(*inner);
        Shares::outside()
          .stored_at(&field_path("error"))
          .union(&value.stored_at(&field_path("value")))
      },
      Expr::Propagate(inner) => {
        let value = self.expr(*inner);
        let kind = self
          .types
          .propagates
          .iter()
          .find(|(expr, _)| *expr == id)
          .map(|(_, kind)| *kind);
        let reference = self.is_reference(*inner);
        let ok = self.read(&value, &PathStep::Field("value".to_owned()), reference);
        match kind {
          // `None` leaves the function, and shares nothing.
          Some(PropagateKind::Option) => value,
          Some(PropagateKind::Result) => {
            // The `Err` object itself leaves; it has no `value`.
            let mut left = value;
            left.without_field("value");
            self.leave_with(&left);
            ok
          },
          Some(PropagateKind::Dynamic) | None => {
            self.leave_with(&value);
            value.union(&ok)
          },
        }
      },
      Expr::Return(value) => {
        self.return_value(*value);
        Shares::default()
      },
      Expr::Binary { left, right, .. } => {
        self.exprs(&[*left, *right]);
        Shares::default()
      },
      Expr::Range { start, end, .. } => {
        self.exprs(&[*start, *end]);
        Shares::default()
      },
      Expr::Unary { arg, .. } => {
        self.expr(*arg);
        Shares::default()
      },
      Expr::Template { exprs, tag, .. } => {
        if let Some(tag_id) = tag {
          self.expr(*tag_id);
          // A tagged template passes its interpolations to the tag
          // unchecked: the tag may retain them, so the result
          // conservatively shares with every interpolated argument.
          // Only an untagged template (a plain string) shares nothing.
          let mut out = Shares::default();
          for expr in exprs {
            out.extend(&self.expr(*expr));
          }
          out
        } else {
          self.exprs(exprs);
          Shares::default()
        }
      },
      _ => Shares::outside(),
    }
  }

  // ---------- calls ----------

  fn any_call(&mut self, id: ExprId, expr: &Expr) -> Shares {
    match expr {
      Expr::Call { callee, args, .. } => {
        let args = self.args(args);
        self.call(id, *callee, &args)
      },
      Expr::Pipe { left, right } => {
        let value = self.quiet_expr(*left);
        let mut piped = vec![Arg {
          expr: *left,
          written: value.clone(),
          key: None,
          spread: false,
          value,
        }];
        if let Some(Expr::Call { callee, args, .. }) = self.body.exprs.get(right.index()) {
          piped.extend(self.args(args));
          self.call(*right, *callee, &piped)
        } else {
          self.call(*right, *right, &piped)
        }
      },
      Expr::New { callee, args } => {
        let mut parts = vec![self.expr(*callee)];
        for arg in args {
          parts.push(self.expr(*arg));
        }
        self.unknown_result(&parts.iter().collect::<Vec<_>>())
      },
      _ => Shares::default(),
    }
  }

  fn args(&mut self, args: &[CallArg]) -> Vec<Arg> {
    args
      .iter()
      .map(|arg| {
        let (expr, key, spread) = match arg {
          CallArg::Positional(id) => (*id, None, false),
          CallArg::Named { key, value } => (*value, Some(key.clone()), false),
          CallArg::Spread(id) => (*id, None, true),
        };
        let written = self.quiet_expr(expr);
        let value = if spread {
          self.item(&written, expr)
        } else {
          written.clone()
        };
        Arg {
          expr,
          written,
          key,
          spread,
          value,
        }
      })
      .collect()
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one branch per kind of callee, in the order inference tries them"
  )]
  fn call(&mut self, id: ExprId, callee: ExprId, args: &[Arg]) -> Shares {
    if !self.takes_callback(id, callee) {
      for arg in args {
        if let Some(closure) = self.known_closure(arg.expr) {
          self.expose(closure);
        }
      }
    }
    let values: Vec<&Shares> = args.iter().map(|arg| &arg.value).collect();
    match self.exprs.get(&callee).cloned() {
      Some(ResolvedExpr::Constructor(target)) => return self.construct(&target, args),
      // The message is thrown to whoever catches it.
      Some(ResolvedExpr::Never(_) | ResolvedExpr::InspectBuiltin) => {
        self.unknown_result(&values);
        return Shares::default();
      },
      Some(ResolvedExpr::Operation(_)) => return self.unknown_result(&values),
      Some(ResolvedExpr::Derived(_)) => return made_from(&values),
      Some(ResolvedExpr::BuiltinNew(_)) => return in_container(&values),
      Some(ResolvedExpr::Number(_) | ResolvedExpr::Method(_)) | None => {},
    }
    if self.types.decode_calls.iter().any(|(expr, _)| *expr == id) {
      return made_from(&values);
    }
    if let Some(method) = self
      .types
      .method_calls
      .iter()
      .find(|(expr, _)| *expr == id)
      .map(|(_, method)| method.clone())
    {
      let receiver = method.receiver.map(|receiver| self.expr(receiver));
      let mut slots = Vec::new();
      if method.has_self
        && let Some(receiver) = receiver
      {
        slots.push(receiver);
      }
      let callee = self
        .method(&method.module, &method.js_name)
        .map_or(Callee::Unknown, Callee::Function);
      let count = match &callee {
        Callee::Function(summary) => summary.param_count().saturating_sub(slots.len()),
        _ => args.len(),
      };
      slots.extend(positional(args, count));
      return self.apply(&callee, &Shares::default(), &slots);
    }
    if let Some(value) = self.path_builtin(callee, &values) {
      return value;
    }
    let target = self.callee(callee);
    if let Callee::Function(summary) = &target {
      let slots = positional(args, summary.param_count());
      return self.apply(&target, &Shares::default(), &slots);
    }
    if let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()) {
      return self.member_call(id, *object, name, args);
    }
    let value = self.quiet_expr(callee);
    let count = match &target {
      Callee::Closure(closure) => self.closure_arity(*closure),
      _ => args.len(),
    };
    self.apply(&target, &value, &positional(args, count))
  }

  /// The value a constructor call builds.
  fn construct(&self, target: &ConstructorTarget, args: &[Arg]) -> Shares {
    let mut out = Shares::default();
    let bare = target.fields.len() == 1 && target.fields[0].is_none();
    for (index, arg) in args.iter().enumerate() {
      if arg.spread {
        out.extend(&self.spread_fields(&arg.written, arg.expr));
        continue;
      }
      let key = match target.kind {
        // These values are their payload.
        ConstructorKind::Some => None,
        ConstructorKind::Struct if bare => None,
        ConstructorKind::Ok => Some("value".to_owned()),
        ConstructorKind::Err => Some("error".to_owned()),
        _ if bare => Some("value".to_owned()),
        _ => Some(
          arg
            .key
            .clone()
            .or_else(|| target.fields.get(index).cloned().flatten())
            .unwrap_or_else(|| index.to_string()),
        ),
      };
      if let Some(key) = key {
        out.without_field(&key);
        out.extend(&arg.value.stored_at(&field_path(&key)));
      } else {
        out.extend(&arg.value);
      }
    }
    out
  }

  /// The built-in functions written as a path (`Ref::new`, `Array::from`).
  fn path_builtin(&mut self, callee: ExprId, values: &[&Shares]) -> Option<Shares> {
    if self.exprs.contains_key(&callee) {
      return None;
    }
    let Some(Expr::Path(segments)) = self.body.exprs.get(callee.index()) else {
      return None;
    };
    let [owner, name] = segments.as_slice() else {
      return None;
    };
    match (owner.as_str(), name.as_str()) {
      ("Ref", "new") => {
        for value in values {
          self.keep(value);
        }
        Some(in_container(values))
      },
      ("Array" | "Map", "from") => {
        let mut out = Shares::outside().stored_at(&in_new_container());
        for value in values {
          let element = self.read(value, &PathStep::Element, true);
          out.extend(&element.stored_at(&in_new_container()));
        }
        Some(out)
      },
      _ => None,
    }
  }

  /// A call `object.name(args)` that is not a call of a togi method.
  fn member_call(&mut self, id: ExprId, object: ExprId, name: &str, args: &[Arg]) -> Shares {
    let receiver = self.expr(object);
    let kind = self
      .types
      .intrinsic_calls
      .iter()
      .find(|(expr, _)| *expr == id)
      .map(|(_, call)| (call.kind, call.is_result));
    if let Some((kind, is_result)) = kind {
      return self.intrinsic(kind, is_result, object, &receiver, args);
    }
    let ty = self.ty(object).cloned();
    if let Some(ty) = &ty {
      if ty.is_ref() && matches!(name, "get" | "set" | "update") {
        return self.ref_method(name, object, &receiver, args);
      }
      if let Some(method) = builtin_method(ty, name) {
        return self.builtin(method, object, &receiver, args);
      }
    }
    // A member of an extern, or a function stored in a field: it is
    // called with the object as `this`.
    let function = self.read(&receiver, &PathStep::Field(name.to_owned()), false);
    let mut values = vec![&receiver, &function];
    values.extend(args.iter().map(|arg| &arg.value));
    self.unknown_result(&values)
  }

  fn ref_method(&mut self, name: &str, object: ExprId, receiver: &Shares, args: &[Arg]) -> Shares {
    let content = self.element(receiver, object);
    match name {
      "get" => content,
      "set" => {
        for arg in args {
          self.store(object, &[PathStep::Element], &arg.value);
          self.keep(&arg.value);
        }
        Shares::default()
      },
      _ => {
        if let Some(arg) = args.first() {
          let updated = self.call_back(arg, &[content]);
          self.keep(&updated);
        }
        Shares::default()
      },
    }
  }

  fn builtin(
    &mut self,
    method: BuiltinMethod,
    object: ExprId,
    receiver: &Shares,
    args: &[Arg],
  ) -> Shares {
    let element = self.element(receiver, object);
    let nested = self.read(&element, &PathStep::Element, false);
    let list = in_new_container();
    let returned = match (method.callback, args.first()) {
      (Some(callback), Some(arg)) => {
        let mut handed = match callback {
          BuiltinCallback::Item => vec![element.clone(), Shares::default(), receiver.clone()],
          BuiltinCallback::Compare => vec![element.clone(), element.clone()],
          BuiltinCallback::Reduce => vec![
            args.get(1).map_or(&element, |arg| &arg.value).clone(),
            element.clone(),
            Shares::default(),
            receiver.clone(),
          ],
        };
        let mut result = self.call_back(arg, &handed);
        // What the callback returned is its next accumulator.
        while callback == BuiltinCallback::Reduce && handed[0].extend(&result) {
          result.extend(&self.call_back(arg, &handed));
        }
        result
      },
      _ => Shares::default(),
    };
    let mut stored = Shares::default();
    if let Some(from) = method.stores_from {
      for (index, arg) in args.iter().enumerate() {
        if index >= from || args[.. index].iter().any(|arg| arg.spread) || arg.spread {
          stored.extend(&arg.value);
        }
      }
      self.store(object, &[PathStep::Element], &stored);
    }
    match method.result {
      BuiltinResult::New => Shares::default(),
      BuiltinResult::Receiver => receiver.clone().union(&stored.stored_at(&list)),
      BuiltinResult::Element => element,
      BuiltinResult::Elements => {
        let mut out = element.stored_at(&list);
        // The arguments of `concat`; every other method of this kind
        // takes indexes, a callback, or what it stores.
        if method.callback.is_none() && method.stores_from.is_none() {
          for arg in args {
            out.extend(&self.element(&arg.value, arg.expr).stored_at(&list));
            if self
              .ty(arg.expr)
              .is_none_or(|ty| !matches!(ty.data(), TypeData::Array(_)))
            {
              out.extend(&arg.value.anywhere().stored_at(&list));
            }
          }
        }
        out
      },
      BuiltinResult::NestedElements => {
        let nested_arrays = self.ty(object).is_some_and(
          |ty| matches!(ty.data(), TypeData::Array(elem) if matches!(elem.data(), TypeData::Array(_))),
        );
        if args.is_empty() && nested_arrays {
          nested.stored_at(&list)
        } else {
          element.anywhere().stored_at(&list)
        }
      },
      BuiltinResult::Iterator => {
        let mut out = receiver.anywhere();
        if self.is_reference(object) {
          out.extend(&Shares::outside());
        }
        out
      },
      BuiltinResult::CallbackResults => returned.stored_at(&list),
      BuiltinResult::CallbackElements => self
        .read(&returned, &PathStep::Element, false)
        .stored_at(&list),
      BuiltinResult::Accumulator => returned.union(args.get(1).map_or(&element, |arg| &arg.value)),
    }
  }

  fn intrinsic(
    &mut self,
    kind: IntrinsicCallKind,
    is_result: bool,
    object: ExprId,
    receiver: &Shares,
    args: &[Arg],
  ) -> Shares {
    let reference = self.is_reference(object);
    let (payload, error) = if is_result {
      (
        self.read(receiver, &PathStep::Field("value".to_owned()), reference),
        self.read(receiver, &PathStep::Field("error".to_owned()), reference),
      )
    } else {
      (receiver.clone(), Shares::default())
    };
    let argument = args
      .first()
      .map_or_else(Shares::default, |arg| arg.value.clone());
    let call = |walk: &mut Self, input: &Shares| {
      args.first().map_or_else(Shares::default, |arg| {
        walk.call_back(arg, std::slice::from_ref(input))
      })
    };
    // A `Result` method that does not apply returns its receiver.
    let unchanged = if is_result {
      receiver.clone()
    } else {
      Shares::default()
    };
    match kind {
      IntrinsicCallKind::UnwrapOr => payload.union(&argument),
      IntrinsicCallKind::UnwrapOrElse => payload.union(&call(self, &error)),
      IntrinsicCallKind::Expect | IntrinsicCallKind::Unwrap | IntrinsicCallKind::Ok => payload,
      IntrinsicCallKind::Err => error,
      IntrinsicCallKind::Map => {
        let mapped = call(self, &payload);
        if is_result {
          unchanged.union(&mapped.stored_at(&field_path("value")))
        } else {
          mapped
        }
      },
      IntrinsicCallKind::AndThen => unchanged.union(&call(self, &payload)),
      IntrinsicCallKind::OrElse => receiver.clone().union(&call(self, &error)),
      IntrinsicCallKind::MapErr => {
        let mapped = call(self, &error);
        unchanged.union(&mapped.stored_at(&field_path("error")))
      },
      IntrinsicCallKind::OkOr => payload
        .stored_at(&field_path("value"))
        .union(&argument.stored_at(&field_path("error"))),
      IntrinsicCallKind::IsSome
      | IntrinsicCallKind::IsNone
      | IntrinsicCallKind::IsOk
      | IntrinsicCallKind::IsErr => Shares::default(),
    }
  }

  /// A built-in calls its argument `arg` with `values`.
  fn call_back(&mut self, arg: &Arg, values: &[Shares]) -> Shares {
    let callee = self.callee(arg.expr);
    let value = arg.value.clone();
    self.apply(&callee, &value, values)
  }

  /// Calls `callee`, whose own value is `function`. Arguments past the
  /// parameters of a known function are ignored, as in JavaScript.
  fn apply(&mut self, callee: &Callee, function: &Shares, args: &[Shares]) -> Shares {
    match callee {
      Callee::Closure(id) => {
        for (index, arg) in args.iter().enumerate().take(self.closure_arity(*id)) {
          self.bind_value(Key::ClosureParam(*id, index), arg);
        }
        self
          .results
          .get(&Exit::Closure(*id))
          .cloned()
          .unwrap_or_default()
      },
      Callee::Function(summary) => {
        for (index, arg) in args.iter().enumerate().take(summary.param_count()) {
          if summary.is_kept(index) {
            self.keep(arg);
          }
        }
        let mut out = Shares::default();
        for share in summary.shares() {
          let value = match &share.source {
            ShareSource::Param { index, path } => args
              .get(*index)
              .map_or_else(Shares::default, |arg| self.cut(&arg.at(path))),
            ShareSource::Outside => Shares::outside(),
          };
          out.extend(&value.stored_at(&share.result));
        }
        out
      },
      Callee::Unknown => {
        let mut result = self.unknown_result(&args.iter().collect::<Vec<_>>());
        result.extend(&function.anywhere());
        result
      },
    }
  }

  fn closure_arity(&self, id: ExprId) -> usize {
    match self.body.exprs.get(id.index()) {
      Some(Expr::Closure { params, .. }) => params.len(),
      _ => 0,
    }
  }

  // ---------- naming functions ----------

  fn known_closure(&self, id: ExprId) -> Option<ExprId> {
    match self.body.exprs.get(id.index())? {
      Expr::Closure { .. } => Some(id),
      Expr::Name(name) =>
        self
          .scopes
          .iter()
          .rev()
          .find_map(|scope| scope.get(name))?
          .closure,
      _ => None,
    }
  }

  fn callee(&self, id: ExprId) -> Callee {
    if let Some(closure) = self.known_closure(id) {
      return Callee::Closure(closure);
    }
    if let Some((_, method)) = self
      .types
      .method_values
      .iter()
      .find(|(expr, method)| *expr == id && method.receiver.is_none())
    {
      return self
        .method(&method.module, &method.js_name)
        .map_or(Callee::Unknown, Callee::Function);
    }
    if self.exprs.contains_key(&id) {
      return Callee::Unknown;
    }
    let summary = match self.body.exprs.get(id.index()) {
      Some(Expr::Name(name)) if !self.is_local(name) => self.module_function(name),
      Some(Expr::Path(segments)) => match segments.as_slice() {
        [namespace, name] if !self.is_local(namespace) => self.namespaced(namespace, name),
        _ => None,
      },
      Some(Expr::Member { object, name }) => match self.body.exprs.get(object.index()) {
        Some(Expr::Name(namespace)) if !self.is_local(namespace) =>
          self.namespaced(namespace, name),
        _ => None,
      },
      _ => None,
    };
    summary.map_or(Callee::Unknown, Callee::Function)
  }

  fn method(&self, module: &str, js_name: &str) -> Option<RetentionSummary> {
    let file = togi_db::package_file(self.db, self.package, module.to_owned())?;
    let tree = togi_hir::module_item_tree(self.db, file);
    tree.items.iter().find_map(|item| match item {
      Item::Function(item) if item.js_name() == js_name =>
        Some(fn_retention(self.db, self.package, file, item.id).clone()),
      _ => None,
    })
  }

  /// The function `name` of this module or imported into it.
  fn module_function(&self, name: &str) -> Option<RetentionSummary> {
    if module_let_bindings(self.db, self.file).contains(name) {
      return None;
    }
    if let Some(summary) = self.function_in(self.file, name) {
      return Some(summary);
    }
    let (import, binding) = self.tree.items.iter().find_map(|item| match item {
      Item::Import(import) => import
        .bindings
        .iter()
        .find(|binding| binding.local == name)
        .map(|binding| (import, binding)),
      _ => None,
    })?;
    let source = import.source.as_deref()?;
    if binding.kind == ImportBindingKind::Namespace {
      return None;
    }
    if let Some(module) = target_module(self.db, self.package, self.file.path(self.db), source) {
      return self.exported(module, &binding.imported);
    }
    super::imported_fn_retention(self.db, self.package, source, &binding.imported)
  }

  fn namespaced(&self, namespace: &str, name: &str) -> Option<RetentionSummary> {
    let module = namespace_module(self.db, self.package, self.tree, self.file, namespace)?;
    self.exported(module, name)
  }

  fn exported(&self, module: SourceFile, name: &str) -> Option<RetentionSummary> {
    let (file, name) = export_origin(
      self.db,
      self.package,
      module,
      name,
      &mut std::collections::BTreeSet::new(),
    )?;
    self.function_in(file, &name)
  }

  fn function_in(&self, file: SourceFile, name: &str) -> Option<RetentionSummary> {
    let tree = togi_hir::module_item_tree(self.db, file);
    tree.items.iter().find_map(|item| match item {
      Item::Function(item) if item.name == name && !item.is_method() =>
        Some(fn_retention(self.db, self.package, file, item.id).clone()),
      _ => None,
    })
  }
}

/// The place of an element in a new collection.
fn in_new_container() -> ValuePath {
  ValuePath::root().then(PathStep::Element)
}

fn field_path(key: &str) -> ValuePath {
  ValuePath::root().then(PathStep::Field(key.to_owned()))
}

/// A value that was made from `values` without keeping them.
fn made_from(values: &[&Shares]) -> Shares {
  let mut out = Shares::default();
  for value in values {
    out.extend(&value.anywhere());
  }
  out
}

/// A new collection that holds `values`.
fn in_container(values: &[&Shares]) -> Shares {
  let mut out = Shares::default();
  for value in values {
    out.extend(&value.stored_at(&in_new_container()));
  }
  out
}

/// The arguments by parameter. From the first spread argument on, any
/// of the remaining ones may be any parameter.
fn positional(args: &[Arg], params: usize) -> Vec<Shares> {
  let fixed = args
    .iter()
    .position(|arg| arg.spread || arg.key.is_some())
    .unwrap_or(args.len());
  let mut out: Vec<Shares> = args[.. fixed].iter().map(|arg| arg.value.clone()).collect();
  if fixed < args.len() {
    let mut rest = Shares::default();
    for arg in &args[fixed ..] {
      rest.extend(&arg.value);
    }
    while out.len() < params.max(fixed + 1) {
      out.push(rest.clone());
    }
  }
  out
}
