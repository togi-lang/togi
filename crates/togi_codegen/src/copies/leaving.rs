//! Leaving shapes and newness: what a value read at an expression
//! may share, and whether it was made fresh along a shape. Built on
//! `togi_types`' retention summaries (`fn_retention` for same-module
//! functions, `imported_fn_retention` for other togi packages,
//! `builtin_method` for collection methods).

use togi_hir::{Body, CallArg, ConstructorKind, Expr, ExprId, RecordField};
use togi_types::{
  Type,
  TypeData,
  retention::{
    BuiltinMethod,
    BuiltinResult,
    PathStep,
    RetentionSummary,
    ShareSource,
    ValuePath,
    builtin_method,
  },
};

use super::{Step, WrittenShape, access_path, call_arg_value};
use crate::emitter::Emitter;

fn steps_of(path: &ValuePath) -> Vec<Step> {
  path
    .steps
    .iter()
    .map(|step| match step {
      PathStep::Field(name) => Step::Field(name.clone()),
      PathStep::Element => Step::Elem,
    })
    .collect()
}

fn value_path_of(steps: &[Step]) -> ValuePath {
  ValuePath {
    steps: steps
      .iter()
      .map(|step| match step {
        Step::Field(name) => PathStep::Field(name.clone()),
        Step::Elem => PathStep::Element,
      })
      .collect(),
    below: false,
  }
}

fn deep_at(shape: &mut WrittenShape, steps: &[Step]) {
  if steps.is_empty() {
    shape.deep = true;
    return;
  }
  deep_at(shape.child_mut(&steps[0]), &steps[1 ..]);
}

fn scan_closure_let(
  body: &Body,
  stmts: &[togi_hir::Statement],
  name: &str,
  found: &mut Option<ExprId>,
) {
  for stmt in stmts {
    if let togi_hir::Statement::Let { pattern, init, .. } = stmt
      && let Some(pattern) = body.patterns.get(pattern.index())
      && matches!(pattern, togi_hir::Pattern::Bind { name: bound, .. } | togi_hir::Pattern::Identifier { name: bound, .. } if bound == name)
      && let Some(Expr::Closure {
        body: closure_body, ..
      }) = body.exprs.get(init.index()).cloned()
    {
      *found = Some(closure_body);
    }
  }
}

impl Emitter<'_> {
  /// The built-in method classification of the member call at
  /// `call_id` (callee `object.name`), with its receiver expression.
  /// `None` for a recorded user method (those win over the table).
  pub fn builtin_info(
    &self,
    body: &Body,
    call_id: ExprId,
    callee: ExprId,
  ) -> Option<(BuiltinMethod, ExprId, Type)> {
    if self.method_calls.contains_key(&call_id.0) {
      return None;
    }
    let Expr::Member { object, name } = body.exprs.get(callee.index())? else {
      return None;
    };
    let receiver_ty = self.expr_types.get(&object.0)?.clone();
    if receiver_ty.is_js_array() || receiver_ty.is_js_map() {
      // A live JavaScript collection: its methods are the table's,
      // but its values are references the plan never enters; the
      // leaving shape of its elements is still the table's.
      let method = builtin_method(&receiver_ty, name)?;
      return Some((method, *object, receiver_ty));
    }
    Some((builtin_method(&receiver_ty, name)?, *object, receiver_ty))
  }

  /// The effective argument expressions of a call for retention
  /// purposes: a dot method call's receiver is parameter 0.
  fn effective_args(
    &self,
    body: &Body,
    call_id: ExprId,
    callee: ExprId,
    args: &[CallArg],
  ) -> Vec<ExprId> {
    let mut out = Vec::new();
    if let Some(call) = self.method_calls.get(&call_id.0)
      && let Some(receiver) = call.receiver
    {
      out.push(receiver);
    } else if let Some(Expr::Member { object, .. }) = body.exprs.get(callee.index()).cloned()
      && self.copies.retentions.contains_key(&call_id.0)
      && self.method_calls.contains_key(&call_id.0)
    {
      out.push(object);
    }
    out.extend(args.iter().map(call_arg_value));
    out
  }

  /// The shape a copy of the value read at `id` must cover so later
  /// writes through its sources stay apart: below the access path
  /// for a binding read, through a retention summary for a call
  /// result, per element/field for a fresh literal.
  pub fn leaving_shape(&self, body: &Body, id: ExprId, depth: usize) -> WrittenShape {
    if depth > 24 {
      return WrittenShape {
        deep: true,
        ..WrittenShape::default()
      };
    }
    if matches!(
      body.exprs.get(id.index()),
      Some(Expr::Name(_) | Expr::Member { .. } | Expr::Index { .. })
    ) && let Some((root, path)) = access_path(body, id)
    {
      return self.shape_below_name(&root, &path);
    }
    match body.exprs.get(id.index()).cloned() {
      Some(Expr::Await(inner) | Expr::Unsafe(inner) | Expr::Spread(inner)) =>
        self.leaving_shape(body, inner, depth + 1),
      Some(Expr::Try(inner)) => {
        let mut shape = WrittenShape::default();
        shape.place(
          &[Step::Field("value".to_owned())],
          &self.leaving_shape(body, inner, depth + 1),
        );
        shape
      },
      Some(Expr::Call { callee, args, .. }) =>
        self.leaving_shape_call(body, id, callee, &args, depth),
      Some(Expr::Array(elems) | Expr::Tuple(elems)) => {
        let mut shape = WrittenShape::default();
        for elem in elems {
          if let Some(Expr::Spread(inner)) = body.exprs.get(elem.index()) {
            let inner = *inner;
            let contrib = match access_path(body, inner) {
              Some((root, mut path)) => {
                path.push(Step::Elem);
                self.shape_below_name(&root, &path)
              },
              None => self.leaving_shape(body, inner, depth + 1),
            };
            shape.place(&[Step::Elem], &contrib);
          } else {
            let contrib = self.leaving_shape(body, elem, depth + 1);
            shape.place(&[Step::Elem], &contrib);
          }
        }
        shape
      },
      Some(Expr::Record { fields }) => {
        let mut shape = WrittenShape::default();
        for field in &fields {
          match field {
            RecordField::Field { key, value } => {
              let contrib = self.leaving_shape(body, *value, depth + 1);
              shape.place(&[Step::Field(key.clone())], &contrib);
            },
            RecordField::Spread(src) => {
              let src_shape = self.leaving_shape(body, *src, depth + 1);
              for (step, child) in &src_shape.children {
                if matches!(step, Step::Field(_)) {
                  shape.place(std::slice::from_ref(step), child);
                }
              }
            },
          }
        }
        shape
      },
      Some(Expr::If {
        then_branch,
        else_branch,
        ..
      }) => {
        let mut shape = self.branch_leaving(body, then_branch, depth);
        if let Some(else_id) = else_branch {
          shape.union(&self.branch_leaving(body, else_id, depth));
        }
        shape
      },
      Some(Expr::Match { arms, .. }) => {
        let mut shape = WrittenShape::default();
        for arm in &arms {
          shape.union(&self.branch_leaving(body, arm.body, depth));
        }
        shape
      },
      Some(Expr::Block { tail, .. }) => tail.map_or_else(WrittenShape::default, |tail| {
        self.leaving_shape(body, tail, depth + 1)
      }),
      Some(Expr::Pipe { left, right }) => {
        if let Some(Expr::Call { callee, args, .. }) = body.exprs.get(right.index()).cloned() {
          let mut all = vec![CallArg::Positional(left)];
          all.extend(args);
          self.leaving_shape_call(body, right, callee, &all, depth)
        } else {
          WrittenShape::default()
        }
      },
      _ => WrittenShape::default(),
    }
  }

  fn branch_leaving(&self, body: &Body, id: ExprId, depth: usize) -> WrittenShape {
    match body.exprs.get(id.index()) {
      Some(Expr::Block { tail, .. }) => tail.map_or_else(WrittenShape::default, |tail| {
        self.leaving_shape(body, tail, depth + 1)
      }),
      _ => self.leaving_shape(body, id, depth + 1),
    }
  }

  /// The body expression of the closure `callee` denotes, when it
  /// is a closure literal or a name bound to one by a `let` in this
  /// body: a returned closure's result shares what its body reads.
  pub(crate) fn closure_body_of(body: &Body, callee: ExprId) -> Option<ExprId> {
    match body.exprs.get(callee.index()) {
      Some(Expr::Closure { body, .. }) => Some(*body),
      Some(Expr::Name(name)) => {
        let mut found = None;
        scan_closure_let(body, &body.statements, name, &mut found);
        if found.is_none() {
          for expr in &body.exprs {
            if let Expr::Block { statements, .. } = expr {
              scan_closure_let(body, statements, name, &mut found);
            }
          }
        }
        found
      },
      _ => None,
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per call kind, like the other lowering helpers"
  )]
  fn leaving_shape_call(
    &self,
    body: &Body,
    call_id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    depth: usize,
  ) -> WrittenShape {
    // Constructor: a fresh container of the arguments' leaving
    // shapes (`Some` and a newtype are their payload).
    if let Some(target) = self.ctor_of_expr(callee).cloned() {
      let arg_of = |slot: usize| -> Option<ExprId> {
        args
          .iter()
          .filter_map(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) => Some(*value),
            CallArg::Named { .. } => None,
          })
          .nth(slot)
      };
      let named = |key: &str| -> Option<ExprId> {
        args.iter().find_map(|arg| match arg {
          CallArg::Named { key: k, value } if k == key => Some(*value),
          _ => None,
        })
      };
      return match target.kind {
        ConstructorKind::Some => arg_of(0).map_or_else(WrittenShape::default, |arg| {
          self.leaving_shape(body, arg, depth + 1)
        }),
        ConstructorKind::Struct if target.fields.len() == 1 && target.fields[0].is_none() =>
          arg_of(0).map_or_else(WrittenShape::default, |arg| {
            self.leaving_shape(body, arg, depth + 1)
          }),
        ConstructorKind::Ok => {
          let mut shape = WrittenShape::default();
          if let Some(arg) = arg_of(0) {
            shape.place(
              &[Step::Field("value".to_owned())],
              &self.leaving_shape(body, arg, depth + 1),
            );
          }
          shape
        },
        ConstructorKind::Err => {
          let mut shape = WrittenShape::default();
          if let Some(arg) = arg_of(0) {
            shape.place(
              &[Step::Field("error".to_owned())],
              &self.leaving_shape(body, arg, depth + 1),
            );
          }
          shape
        },
        ConstructorKind::Struct | ConstructorKind::Variant | ConstructorKind::None => {
          let mut shape = WrittenShape::default();
          for (slot, field) in target.fields.iter().enumerate() {
            let arg = field.as_deref().and_then(named).or_else(|| arg_of(slot));
            if let (Some(arg), Some(field)) = (arg, field) {
              let contrib = self.leaving_shape(body, arg, depth + 1);
              shape.place(&[Step::Field(field.clone())], &contrib);
            }
          }
          shape
        },
      };
    }
    // `Ref::new(v)` builds `{ value: v }`.
    if self.is_ref_new_path_expr(callee, body)
      && let Some(arg) = args.first().map(call_arg_value)
    {
      let mut shape = WrittenShape::default();
      shape.place(
        &[Step::Field("value".to_owned())],
        &self.leaving_shape(body, arg, depth + 1),
      );
      return shape;
    }
    // Built-in collection methods.
    if let Some((method, receiver, _)) = self.builtin_info(body, call_id, callee) {
      return self.leaving_shape_builtin(body, receiver, method, depth);
    }
    // `unwrapOr` returns the (plain) payload itself.
    if self
      .intrinsic_calls
      .get(&call_id.0)
      .is_some_and(|call| call.kind == togi_types::IntrinsicCallKind::UnwrapOr)
      && let Some(Expr::Member { object, .. }) = body.exprs.get(callee.index()).cloned()
    {
      return self.leaving_shape(body, object, depth + 1);
    }
    // A closure literal or closure-valued name: the result shares
    // what the closure body reads (a captured `mut` root included).
    if let Some(closure_body) = Self::closure_body_of(body, callee) {
      let mut shape = self.leaving_shape(body, closure_body, depth + 1);
      if let Some(Expr::Block { statements, .. }) = body.exprs.get(closure_body.index()) {
        for stmt in statements {
          if let togi_hir::Statement::Return(Some(value)) = stmt {
            shape.union(&self.leaving_shape(body, *value, depth + 1));
          }
        }
      }
      return shape;
    }
    // A togi function or method with a retention summary.
    if let Some(summary) = self.copies.retentions.get(&call_id.0).cloned() {
      let effective = self.effective_args(body, call_id, callee, args);
      let mut result = WrittenShape::default();
      for share in summary.shares() {
        let place = steps_of(&share.result);
        match &share.source {
          ShareSource::Param { index, path } => {
            let pp = steps_of(path);
            let contrib = effective.get(*index).map_or_else(
              || WrittenShape {
                deep: true,
                ..WrittenShape::default()
              },
              |arg| self.shape_at_arg_place(body, *arg, &pp, depth),
            );
            result.place(&place, &contrib);
            if share.result.below {
              deep_at(&mut result, &place);
            }
          },
          ShareSource::Outside => {
            result.place(&place, &WrittenShape {
              deep: true,
              ..WrittenShape::default()
            });
          },
        }
      }
      return result;
    }
    WrittenShape::default()
  }

  /// The shape below `pp` inside the value read at `arg`: an access
  /// path's written shape, a whole-value leaving shape at `pp = []`,
  /// else deep (the place is inside an opaque value).
  fn shape_at_arg_place(
    &self,
    body: &Body,
    arg: ExprId,
    pp: &[Step],
    depth: usize,
  ) -> WrittenShape {
    if let Some((root, mut path)) = access_path(body, arg) {
      path.extend(pp.iter().cloned());
      return self.shape_below_name(&root, &path);
    }
    if pp.is_empty() {
      return self.leaving_shape(body, arg, depth + 1);
    }
    WrittenShape {
      deep: true,
      ..WrittenShape::default()
    }
  }

  /// The leaving shape of a closure-valued call's result: what the
  /// closure body reads (used by `Ref.update`, whose closure result
  /// is stored into the cell).
  pub fn closure_result_shape(&self, body: &Body, func_id: ExprId, depth: usize) -> WrittenShape {
    let Some(closure_body) = Self::closure_body_of(body, func_id) else {
      return WrittenShape::default();
    };
    let mut shape = self.leaving_shape(body, closure_body, depth + 1);
    if let Some(Expr::Block { statements, .. }) = body.exprs.get(closure_body.index()) {
      for stmt in statements {
        if let togi_hir::Statement::Return(Some(value)) = stmt {
          shape.union(&self.leaving_shape(body, *value, depth + 1));
        }
      }
    }
    shape
  }

  fn leaving_shape_builtin(
    &self,
    body: &Body,
    receiver: ExprId,
    method: BuiltinMethod,
    depth: usize,
  ) -> WrittenShape {
    let at_receiver = |extra: &[Step]| -> WrittenShape {
      let mut pp = extra.to_vec();
      let _ = &mut pp;
      self.shape_at_arg_place(body, receiver, extra, depth)
    };
    match method.result {
      BuiltinResult::New | BuiltinResult::Iterator => WrittenShape::default(),
      BuiltinResult::Receiver => at_receiver(&[]),
      BuiltinResult::Element => at_receiver(&[Step::Elem]),
      BuiltinResult::Elements
      | BuiltinResult::CallbackResults
      | BuiltinResult::CallbackElements
      | BuiltinResult::Accumulator => {
        let mut shape = WrittenShape::default();
        shape.place(&[Step::Elem], &at_receiver(&[Step::Elem]));
        shape
      },
      BuiltinResult::NestedElements => {
        let mut shape = WrittenShape::default();
        let mut inner = WrittenShape::default();
        inner.place(&[Step::Elem], &at_receiver(&[Step::Elem, Step::Elem]));
        shape.place(&[Step::Elem], &inner);
        shape
      },
    }
  }

  /// Whether the value at `src` is already new along every path of
  /// `shape` (so a copy along it would be unobservable), for a value
  /// of type `ty`.
  pub fn new_along(
    &self,
    body: &Body,
    src: ExprId,
    ty: Option<Type>,
    shape: &WrittenShape,
    depth: usize,
  ) -> bool {
    if shape.is_empty() {
      return true;
    }
    if depth > 24 {
      return false;
    }
    match body.exprs.get(src.index()).cloned() {
      Some(Expr::Array(elems) | Expr::Tuple(elems)) =>
        shape.children.get(&Step::Elem).is_none_or(|elem_shape| {
          elems.iter().all(|elem| {
            !matches!(body.exprs.get(elem.index()), Some(Expr::Spread(_)))
              && self.new_along(
                body,
                *elem,
                ty.as_ref().and_then(elem_type_of),
                elem_shape,
                depth + 1,
              )
          })
        }),
      Some(Expr::Record { fields }) => shape.children.iter().all(|(step, child)| {
        let Step::Field(name) = step else {
          return false;
        };
        fields.iter().any(|field| match field {
          RecordField::Field { key, value } if key == name => self.new_along(
            body,
            *value,
            ty.as_ref().and_then(|ty| field_type_of(self, ty, name)),
            child,
            depth + 1,
          ),
          _ => false,
        })
      }),
      Some(Expr::Call { callee, args, .. }) =>
        self.new_along_call(body, src, callee, &args, ty, shape, depth),
      Some(Expr::If {
        then_branch,
        else_branch,
        ..
      }) =>
        self.new_along_branch(body, then_branch, ty.clone(), shape, depth)
          && else_branch
            .is_none_or(|else_id| self.new_along_branch(body, else_id, ty, shape, depth)),
      Some(Expr::Match { arms, .. }) => arms
        .iter()
        .all(|arm| self.new_along_branch(body, arm.body, ty.clone(), shape, depth)),
      Some(Expr::Block { statements, tail }) =>
        statements.is_empty()
          && tail.is_some_and(|tail| self.new_along(body, tail, ty, shape, depth + 1)),
      Some(Expr::Await(inner) | Expr::Unsafe(inner) | Expr::Spread(inner)) => {
        let inner_ty = self.expr_types.get(&inner.0).cloned();
        self.new_along(body, inner, inner_ty, shape, depth + 1)
      },
      Some(Expr::Pipe { left, right }) => {
        if let Some(Expr::Call { callee, args, .. }) = body.exprs.get(right.index()).cloned() {
          let mut all = vec![CallArg::Positional(left)];
          all.extend(args);
          self.new_along_call(body, right, callee, &all, ty, shape, depth)
        } else {
          false
        }
      },
      Some(Expr::Range { .. }) => true,
      Some(Expr::Closure { body: inner, .. }) => {
        // A closure value read as a result (only via a call-shaped
        // transfer): its newness is its body's.
        self.new_along(body, inner, ty, shape, depth + 1)
      },
      Some(
        Expr::StringLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::BooleanLiteral(_)
        | Expr::Template { .. }
        | Expr::New { .. },
      ) => !shape.has_children(),
      _ => false,
    }
  }

  fn new_along_branch(
    &self,
    body: &Body,
    id: ExprId,
    ty: Option<Type>,
    shape: &WrittenShape,
    depth: usize,
  ) -> bool {
    match body.exprs.get(id.index()) {
      Some(Expr::Block { statements, tail }) =>
        statements.is_empty()
          && tail.is_some_and(|tail| self.new_along(body, tail, ty, shape, depth + 1)),
      _ => self.new_along(body, id, ty, shape, depth + 1),
    }
  }

  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the call context bundled like the other call lowerings"
  )]
  fn new_along_call(
    &self,
    body: &Body,
    call_id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    ty: Option<Type>,
    shape: &WrittenShape,
    depth: usize,
  ) -> bool {
    if let Some(target) = self.ctor_of_expr(callee).cloned() {
      let positional: Vec<ExprId> = args
        .iter()
        .filter_map(|arg| match arg {
          CallArg::Positional(value) | CallArg::Spread(value) => Some(*value),
          CallArg::Named { .. } => None,
        })
        .collect();
      let named = |key: &str| -> Option<ExprId> {
        args.iter().find_map(|arg| match arg {
          CallArg::Named { key: k, value } if k == key => Some(*value),
          _ => None,
        })
      };
      return match target.kind {
        ConstructorKind::Some => positional.first().is_some_and(|arg| {
          let payload = ty
            .as_ref()
            .and_then(togi_types::Type::option_inner)
            .or_else(|| self.expr_types.get(&arg.0).cloned());
          self.new_along(body, *arg, payload, shape, depth + 1)
        }),
        ConstructorKind::Struct if target.fields.len() == 1 && target.fields[0].is_none() =>
          positional.first().is_some_and(|arg| {
            self.new_along(
              body,
              *arg,
              self.expr_types.get(&arg.0).cloned(),
              shape,
              depth + 1,
            )
          }),
        ConstructorKind::Ok | ConstructorKind::Err => {
          let field = if target.kind == ConstructorKind::Ok {
            "value"
          } else {
            "error"
          };
          shape
            .children
            .get(&Step::Field(field.to_owned()))
            .map_or_else(
              || !shape.has_children(),
              |child| {
                positional.first().is_some_and(|arg| {
                  self.new_along(
                    body,
                    *arg,
                    self.expr_types.get(&arg.0).cloned(),
                    child,
                    depth + 1,
                  )
                })
              },
            )
        },
        ConstructorKind::Struct | ConstructorKind::Variant | ConstructorKind::None =>
          shape.children.iter().all(|(step, child)| {
            let Step::Field(name) = step else {
              return false;
            };
            let arg = named(name).or_else(|| {
              target
                .fields
                .iter()
                .position(|field| field.as_deref() == Some(name.as_str()))
                .and_then(|slot| positional.get(slot).copied())
            });
            arg.is_some_and(|arg| {
              self.new_along(
                body,
                arg,
                ty.as_ref()
                  .and_then(|ty| field_type_of(self, ty, name))
                  .or_else(|| self.expr_types.get(&arg.0).cloned()),
                child,
                depth + 1,
              )
            })
          }),
      };
    }
    if let Some((method, receiver, _)) = self.builtin_info(body, call_id, callee) {
      return match method.result {
        BuiltinResult::New => true,
        BuiltinResult::Elements
        | BuiltinResult::CallbackResults
        | BuiltinResult::CallbackElements
        | BuiltinResult::NestedElements => !shape.has_children(),
        BuiltinResult::Receiver => self.new_along(
          body,
          receiver,
          self.expr_types.get(&receiver.0).cloned(),
          shape,
          depth + 1,
        ),
        BuiltinResult::Element | BuiltinResult::Accumulator | BuiltinResult::Iterator => false,
      };
    }
    if self
      .intrinsic_calls
      .get(&call_id.0)
      .is_some_and(|call| call.kind == togi_types::IntrinsicCallKind::UnwrapOr)
      && let Some(Expr::Member { object, .. }) = body.exprs.get(callee.index()).cloned()
    {
      return self.new_along(
        body,
        object,
        self.expr_types.get(&object.0).cloned(),
        shape,
        depth + 1,
      );
    }
    // `Array::fromJsUnchecked` / `Map::fromJsUnchecked` promise an
    // alias: never copy their result (the `unsafe` is the point).
    if matches!(
      self.js_conversion_path_expr(callee, body),
      Some(
        crate::expr::calls::JsConversion::ArrayFromJsUnchecked
          | crate::expr::calls::JsConversion::MapFromJsUnchecked
      )
    ) {
      return true;
    }
    if let Some(closure_body) = Self::closure_body_of(body, callee) {
      return self.new_along(body, closure_body, ty, shape, depth + 1);
    }
    if let Some(summary) = self.copies.retentions.get(&call_id.0) {
      let effective = self.effective_args(body, call_id, callee, args);
      return self.new_along_places(body, summary, &effective, ty, shape, &[], depth);
    }
    // `Map::new()` / `Set::new()` / `Ref::new(v)` / fresh `new`:
    // new at the root; below it only `Ref`'s payload can be asked.
    if self.is_ref_new_path_expr(callee, body) {
      return shape
        .children
        .get(&Step::Field("value".to_owned()))
        .map_or_else(
          || !shape.has_children(),
          |child| {
            args.first().is_some_and(|arg| {
              let arg = call_arg_value(arg);
              self.new_along(
                body,
                arg,
                self.expr_types.get(&arg.0).cloned(),
                child,
                depth + 1,
              )
            })
          },
        );
    }
    if matches!(
      body.exprs.get(callee.index()),
      Some(Expr::Path(segments))
        if segments.len() == 2
          && (segments[0] == "Map" || segments[0] == "Set")
          && segments[1] == "new"
    ) {
      return true;
    }
    false
  }

  /// Newness of a call result along `shape` through its retention
  /// summary, at the result place `prefix`: a place with no sources
  /// is new here (its children are asked separately); a place fed by
  /// parameters delegates to those arguments at their places.
  #[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "the retention context bundled like the other call lowerings"
  )]
  fn new_along_places(
    &self,
    body: &Body,
    summary: &RetentionSummary,
    args: &[ExprId],
    ty: Option<Type>,
    shape: &WrittenShape,
    prefix: &[Step],
    depth: usize,
  ) -> bool {
    if shape.is_empty() {
      return true;
    }
    if depth > 24 {
      return false;
    }
    let place = value_path_of(prefix);
    let sources = summary.sources(&place);
    if sources.is_empty() {
      return shape.children.iter().all(|(step, child)| {
        let mut next = prefix.to_vec();
        next.push(step.clone());
        self.new_along_places(body, summary, args, ty.clone(), child, &next, depth + 1)
      });
    }
    sources.iter().all(|source| match source {
      ShareSource::Param { index, path } => args.get(*index).is_some_and(|arg| {
        self.new_at_place(body, *arg, ty.clone(), shape, &steps_of(path), depth + 1)
      }),
      ShareSource::Outside => false,
    })
  }

  /// Whether the value at `steps` inside the value read at `id` is
  /// new along `shape`: descends literals and constructors, and
  /// fails (not new) at any opaque read.
  fn new_at_place(
    &self,
    body: &Body,
    id: ExprId,
    ty: Option<Type>,
    shape: &WrittenShape,
    steps: &[Step],
    depth: usize,
  ) -> bool {
    if steps.is_empty() {
      return self.new_along(body, id, ty, shape, depth + 1);
    }
    if depth > 24 {
      return false;
    }
    let (first, rest) = (&steps[0], &steps[1 ..]);
    match (first, body.exprs.get(id.index()).cloned()) {
      (Step::Elem, Some(Expr::Array(elems) | Expr::Tuple(elems))) => elems.iter().all(|elem| {
        !matches!(body.exprs.get(elem.index()), Some(Expr::Spread(_)))
          && self.new_at_place(
            body,
            *elem,
            ty.as_ref().and_then(elem_type_of),
            shape,
            rest,
            depth + 1,
          )
      }),
      (Step::Field(name), Some(Expr::Record { fields })) => fields.iter().any(|field| {
        matches!(field, RecordField::Field { key, .. } if key == name)
          && match field {
            RecordField::Field { value, .. } => self.new_at_place(
              body,
              *value,
              ty.as_ref().and_then(|ty| field_type_of(self, ty, name)),
              shape,
              rest,
              depth + 1,
            ),
            RecordField::Spread(_) => false,
          }
      }),
      (Step::Field(name), Some(Expr::Call { callee, args, .. })) => {
        if let Some(target) = self.ctor_of_expr(callee).cloned() {
          let positional: Vec<ExprId> = args
            .iter()
            .filter_map(|arg| match arg {
              CallArg::Positional(value) | CallArg::Spread(value) => Some(*value),
              CallArg::Named { .. } => None,
            })
            .collect();
          let arg = args
            .iter()
            .find_map(|arg| match arg {
              CallArg::Named { key, value } if key == name => Some(*value),
              _ => None,
            })
            .or_else(|| {
              target
                .fields
                .iter()
                .position(|field| field.as_deref() == Some(name.as_str()))
                .and_then(|slot| positional.get(slot).copied())
            });
          return arg.is_some_and(|arg| {
            self.new_at_place(
              body,
              arg,
              ty.as_ref()
                .and_then(|ty| field_type_of(self, ty, name))
                .or_else(|| self.expr_types.get(&arg.0).cloned()),
              shape,
              rest,
              depth + 1,
            )
          });
        }
        false
      },
      _ => false,
    }
  }
}

impl Emitter<'_> {
  /// Computes the retention summaries of this body's calls that
  /// resolve to a togi function or method: same-module items via
  /// [`togi_types::fn_retention`], another togi package's via
  /// [`togi_types::imported_fn_retention`], methods via their
  /// declaring item. Unresolvable callees (function values, externs)
  /// get no entry and are treated as returning fresh values, as
  /// before.
  pub fn compute_call_retentions(
    &mut self,
    db: &dyn togi_db::Db,
    file: togi_db::SourceFile,
    body: &Body,
  ) {
    self.copies.retentions.clear();
    let tree = togi_hir::module_item_tree(db, file);
    let find_fn =
      |origin: togi_db::SourceFile, name: &str| -> Option<togi_types::RetentionSummary> {
        let origin_tree = togi_hir::module_item_tree(db, origin);
        let item = origin_tree.items.iter().find_map(|item| match item {
          togi_hir::Item::Function(f) if f.name == name && !f.is_method() => Some(f.id),
          _ => None,
        })?;
        Some(togi_types::fn_retention(db, self.package, origin, item))
      };
    for (index, expr) in body.exprs.iter().enumerate() {
      let Expr::Call { callee, .. } = expr else {
        continue;
      };
      let callee_id = *callee;
      let call_id = togi_hir::ExprId(u32::try_from(index).unwrap_or(u32::MAX));
      let by_js_name = self.method_calls.get(&call_id.0).and_then(|call| {
        togi_db::package_file(db, self.package, call.module.clone()).and_then(|origin| {
          let origin_tree = togi_hir::module_item_tree(db, origin);
          let item = origin_tree.items.iter().find_map(|item| match item {
            togi_hir::Item::Function(f) if f.js_name() == call.js_name => Some(f.id),
            _ => None,
          })?;
          Some(togi_types::fn_retention(db, self.package, origin, item))
        })
      });
      let summary = by_js_name.or_else(|| {
        if let Some(togi_hir::ResolvedExpr::Method(target)) = self.expr_resolved.get(&callee_id.0) {
          togi_db::package_file(db, self.package, target.module.clone()).and_then(|origin| {
            let origin_tree = togi_hir::module_item_tree(db, origin);
            let item = origin_tree.items.get(target.item as usize)?;
            match item {
              togi_hir::Item::Function(_) => Some(togi_types::fn_retention(
                db,
                self.package,
                origin,
                item.id(),
              )),
              _ => None,
            }
          })
        } else {
          let name = match body.exprs.get(callee_id.index()) {
            Some(Expr::Name(name)) => Some(name.clone()),
            Some(Expr::Path(segments)) if segments.len() == 1 => Some(segments[0].clone()),
            _ => None,
          };
          let name = name?;
          // A same-module function wins over an import of the name.
          if let Some(summary) = find_fn(file, &name) {
            Some(summary)
          } else {
            let mut found = None;
            for item in &tree.items {
              let togi_hir::Item::Import(import) = item else {
                continue;
              };
              for binding in &import.bindings {
                if binding.local != name || binding.kind == togi_hir::ImportBindingKind::Namespace {
                  continue;
                }
                let Some(source) = import.source.as_deref() else {
                  continue;
                };
                if let Some(target) =
                  togi_types::signatures::target_module(db, self.package, file.path(db), source)
                {
                  let imported = if binding.kind == togi_hir::ImportBindingKind::Default {
                    "default"
                  } else {
                    &binding.imported
                  };
                  let mut visited = std::collections::BTreeSet::new();
                  if let Some((origin, origin_name)) = togi_types::signatures::export_origin(
                    db,
                    self.package,
                    target,
                    imported,
                    &mut visited,
                  ) {
                    found = find_fn(origin, &origin_name);
                  }
                } else {
                  found =
                    togi_types::imported_fn_retention(db, self.package, source, &binding.imported);
                }
              }
            }
            found
          }
        }
      });
      if let Some(summary) = summary {
        self.copies.retentions.insert(call_id.0, summary);
      }
    }
  }

  /// The call arena indices in `body` whose callee is a method with
  /// a `mut self` receiver, and the receiver arena indices whose
  /// type is a live JavaScript collection.
  #[must_use]
  pub fn mut_self_and_js_calls(
    &self,
    db: &dyn togi_db::Db,
    body: &Body,
  ) -> (
    std::collections::BTreeSet<u32>,
    std::collections::BTreeSet<u32>,
  ) {
    let mut mut_self = std::collections::BTreeSet::new();
    for index in self.method_calls.keys() {
      let Some(callee) = body.exprs.get(*index as usize).and_then(|expr| match expr {
        Expr::Call { callee, .. } => Some(*callee),
        _ => None,
      }) else {
        continue;
      };
      let Some(togi_hir::ResolvedExpr::Method(target)) = self.expr_resolved.get(&callee.0) else {
        continue;
      };
      let Some(origin) = togi_db::package_file(db, self.package, target.module.clone()) else {
        continue;
      };
      let origin_tree = togi_hir::module_item_tree(db, origin);
      let Some(togi_hir::Item::Function(f)) = origin_tree.items.get(target.item as usize) else {
        continue;
      };
      if f.params.first().is_some_and(|param| param.mutable) {
        mut_self.insert(*index);
      }
    }
    let mut js_receivers = std::collections::BTreeSet::new();
    for expr in &body.exprs {
      let Expr::Call { callee, .. } = expr else {
        continue;
      };
      let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()) else {
        continue;
      };
      if togi_types::MUTATING_COLLECTION_METHODS.contains(&name.as_str())
        && self
          .expr_types
          .get(&object.0)
          .is_some_and(|ty| ty.is_js_array() || ty.is_js_map())
      {
        js_receivers.insert(object.0);
      }
    }
    (mut_self, js_receivers)
  }
}

fn elem_type_of(ty: &Type) -> Option<Type> {
  match ty.data() {
    TypeData::Array(elem) | TypeData::Set(elem) => Some((**elem).clone()),
    TypeData::Map(_, value) => Some((**value).clone()),
    TypeData::Tuple(elems) => elems.first().cloned(),
    TypeData::Nominal { decl, args, .. } if decl.module == "core" => match decl.name.as_str() {
      "Array" | "Set" => args.first().cloned(),
      "Map" => args.get(1).cloned(),
      _ => None,
    },
    _ => None,
  }
}

/// The type at field `name` of a value of type `ty`, when known.
fn field_type_of(emitter: &Emitter<'_>, ty: &Type, name: &str) -> Option<Type> {
  match ty.data() {
    TypeData::Record { fields, .. } => fields
      .iter()
      .find(|(field_name, _)| field_name == name)
      .map(|(_, field_ty)| field_ty.clone()),
    TypeData::Nominal { decl, args, .. } => {
      if decl.module == "core" {
        return match (decl.name.as_str(), name) {
          ("Result", "value") | ("Option", _) => args.first().cloned(),
          ("Result", "error") => args.get(1).cloned(),
          _ => None,
        };
      }
      let shape = emitter
        .copy_shapes
        .get(&(decl.module.clone(), decl.name.clone()))?;
      shape
        .fields
        .iter()
        .find(|(field_name, _)| field_name == name)
        .map(|(_, field_ty)| {
          crate::derive::substitute_type_params(field_ty, &shape.generic_params, args, 0)
        })
    },
    _ => None,
  }
}
