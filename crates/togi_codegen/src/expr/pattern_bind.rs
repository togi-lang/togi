use oxc_ast::ast::{Expression, Statement, VariableDeclarationKind};
use togi_hir::{
  self,
  ArrayPatternElement,
  Body,
  BodySourceMap,
  Pattern,
  PatternId,
  ResolvedPattern,
};

use crate::{
  emitter::{Emitter, PatternUseCtx, span_of},
  patterns::{PathSeg, array_layout},
};

/// One leaf binding of a pattern: its name, its `mut`, the access
/// path it extracts from, and its leaf pattern (for its inferred type).
type LeafBind = (String, bool, Vec<PathSeg>, PatternId);

impl<'a> Emitter<'a> {
  /// The copy shape the current pattern-use context implies for the
  /// binding `name` (see `Emitter::pattern_use_ctx`): how the
  /// enclosing body (or the statements following the `let`) uses it.
  pub fn pattern_use_kind(&self, body: &Body, name: &str) -> Option<crate::copies::CopyKind> {
    match &self.pattern_use_ctx {
      Some(PatternUseCtx::Body(root)) => self.param_use_kind(body, *root, name),
      Some(PatternUseCtx::Following {
        statements,
        tail,
        bodies,
      }) => self.param_use_kind_following_bodies(body, statements, *tail, bodies, name),
      None => None,
    }
  }

  /// The copy shape for one pattern leaf (ADR-0006): entering when
  /// the leaf is `mut`, leaving the pattern subject along the shape
  /// below the leaf's path when the subject is known and a later
  /// write can still follow.
  pub fn pattern_leaf_shape(
    &self,
    body: &Body,
    name: &str,
    mutable: bool,
    path: &[PathSeg],
  ) -> crate::copies::WrittenShape {
    let mut shape = crate::copies::WrittenShape::default();
    if mutable {
      shape.union(&self.shape_of_name(name));
    }
    if let Some((subject, subject_id)) = &self.copies.pattern_subject {
      let seg_steps: Vec<crate::copies::Step> = path
        .iter()
        .filter_map(|seg| match seg {
          PathSeg::Key(key) => Some(crate::copies::Step::Field(key.clone())),
          PathSeg::Index(_) | PathSeg::IndexFromEnd(_) | PathSeg::Slice { .. } =>
            Some(crate::copies::Step::Elem),
          PathSeg::DecodeOption(_) => None,
        })
        .collect();
      let leaving = match subject {
        crate::copies::PatternSubject::Root(root, subject_path) => {
          let mut full = subject_path.clone();
          full.extend(seg_steps.iter().cloned());
          let needed = subject_id.is_none_or(|sid| self.later_write(sid, root, &full));
          if needed {
            Some(self.shape_below_name(root, &full))
          } else {
            None
          }
        },
        crate::copies::PatternSubject::Shape(subject_shape) => {
          let needed = subject_id.is_none_or(|sid| self.any_later_write(body, sid));
          if needed {
            Some(subject_shape.below(&seg_steps))
          } else {
            None
          }
        },
      };
      if let Some(leaving) = leaving {
        shape.union(&leaving);
      }
    }
    shape
  }

  /// `value`, copied along `shape` behind a fresh source temporary
  /// and a null guard (a destructured `None` payload stays put).
  fn pattern_leaf_copy(
    &mut self,
    span: oxc_span::Span,
    value: Expression<'a>,
    leaf_ty: Option<&togi_types::Type>,
    shape: &crate::copies::WrittenShape,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    if shape.is_empty() {
      return value;
    }
    let source = self.fresh_temp();
    sink.push(self.variable_statement(span, VariableDeclarationKind::Const, &source, Some(value)));
    let cloned = self.copy_along_shape(
      None,
      None,
      span,
      leaf_ty,
      shape,
      self.ident_expr(span, &source),
    );
    self.none_guarded(
      span,
      self.ident_expr(span, &source),
      cloned,
      self.ident_expr(span, &source),
    )
  }

  /// The leaf bindings of a pattern, each with the access path it extracts
  /// from and its leaf pattern (for the binding's inferred type): used
  /// to merge an or-pattern's alternatives, whose bindings for one name
  /// may come from different paths.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per pattern form, mirroring emit_pattern_bindings"
  )]
  pub fn collect_leaf_binds(
    &self,
    body: &Body,
    pattern: PatternId,
    path: &mut Vec<PathSeg>,
    out: &mut Vec<LeafBind>,
    depth: usize,
  ) {
    if depth > 512 {
      return;
    }
    match body.pattern(pattern).clone() {
      Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable }
        if name != "_" && !self.pattern_is_ctor(pattern) =>
      {
        out.push((name, mutable, path.clone(), pattern));
      },
      Pattern::Tuple(elements) =>
        for (index, element) in elements.into_iter().enumerate() {
          path.push(PathSeg::Index(index));
          self.collect_leaf_binds(body, element, path, out, depth + 1);
          path.pop();
        },
      Pattern::Array(elements) => {
        let (pre, post, rest_at) = array_layout(&elements);
        for (index, element) in elements.into_iter().enumerate() {
          match element {
            ArrayPatternElement::Pattern(sub) => {
              if rest_at.is_some() && index > pre {
                path.push(PathSeg::IndexFromEnd(post + pre + 1 - index));
              } else {
                path.push(PathSeg::Index(index));
              }
              self.collect_leaf_binds(body, sub, path, out, depth + 1);
              path.pop();
            },
            ArrayPatternElement::Rest(Some(sub)) => {
              path.push(PathSeg::Slice {
                start: pre,
                trailing: post,
              });
              self.collect_leaf_binds(body, sub, path, out, depth + 1);
              path.pop();
            },
            ArrayPatternElement::Rest(None) => {},
          }
        }
      },
      Pattern::Or(alternatives) =>
        if let Some(first) = alternatives.first().copied() {
          self.collect_leaf_binds(body, first, path, out, depth + 1);
        },
      Pattern::Record { fields, .. } =>
        for field in fields {
          path.push(PathSeg::Key(field.key));
          self.collect_leaf_binds(body, field.pattern, path, out, depth + 1);
          path.pop();
        },
      Pattern::Identifier { .. } =>
        if let Some(ResolvedPattern::Constructor(info)) = self.resolved_pattern(pattern).cloned() {
          let seg = self.some_decode_seg(pattern, &info.target);
          if let Some(seg) = seg.clone() {
            path.push(seg);
          }
          for field in info.fields {
            if let Some(key) = &field.key {
              path.push(PathSeg::Key(key.clone()));
              self.collect_leaf_binds(body, field.pattern, path, out, depth + 1);
              path.pop();
            } else {
              self.collect_leaf_binds(body, field.pattern, path, out, depth + 1);
            }
          }
          if seg.is_some() {
            path.pop();
          }
        },
      Pattern::PathVariant { fields, .. } => match self.resolved_pattern(pattern).cloned() {
        Some(ResolvedPattern::Constructor(info)) => {
          let seg = self.some_decode_seg(pattern, &info.target);
          if let Some(seg) = seg.clone() {
            path.push(seg);
          }
          for field in info.fields {
            if let Some(key) = &field.key {
              path.push(PathSeg::Key(key.clone()));
              self.collect_leaf_binds(body, field.pattern, path, out, depth + 1);
              path.pop();
            } else {
              self.collect_leaf_binds(body, field.pattern, path, out, depth + 1);
            }
          }
          if seg.is_some() {
            path.pop();
          }
        },
        Some(ResolvedPattern::TypeTest) =>
          if let Some(first) = fields.first() {
            self.collect_leaf_binds(body, first.pattern, path, out, depth + 1);
          },
        _ => {},
      },
      Pattern::Bind { .. }
      | Pattern::Wildcard
      | Pattern::Rest
      | Pattern::Literal(_)
      | Pattern::Range { .. }
      | Pattern::Unsupported { .. } => {},
    }
  }

  /// Emits an or-pattern's bindings: every name is declared once, then
  /// assigned from the alternative that matched (its test decides, in
  /// order), so alternatives extracting one name from different paths
  /// (`Ok(x) | Err(x)`) bind correctly. Each assignment applies the
  /// single-bind branch's record/collection copy (see below).
  pub fn emit_or_bindings(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    pattern: PatternId,
    base_js: &str,
    path: &mut Vec<PathSeg>,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let span = span_of(map.pattern_range(pattern));
    let Pattern::Or(alternatives) = body.pattern(pattern).clone() else {
      return;
    };
    if let [only] = alternatives.as_slice() {
      self.emit_pattern_bindings(body, map, *only, base_js, path, sink);
      return;
    }
    let mut per_alt: Vec<Vec<LeafBind>> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for alternative in &alternatives {
      let mut binds = Vec::new();
      let mut alt_path = path.clone();
      self.collect_leaf_binds(body, *alternative, &mut alt_path, &mut binds, 0);
      for (name, _, _, _) in &binds {
        if !names.contains(name) {
          names.push(name.clone());
        }
      }
      per_alt.push(binds);
    }
    for name in &names {
      let js = self.bind_here(name);
      sink.push(self.variable_statement(span, VariableDeclarationKind::Let, &js, None));
      let mut assignments: Vec<(Option<Expression<'a>>, Vec<Statement<'a>>)> = Vec::new();
      for (alternative, binds) in alternatives.iter().zip(&per_alt) {
        if let Some((_, mutable, bind_path, leaf)) =
          binds.iter().find(|(bound, _, _, _)| bound == name)
        {
          let test = self.pattern_test(body, map, *alternative, base_js, &mut path.clone(), 0);
          let value = self.path_expr(span, base_js, bind_path);
          // ADR-0006: entering when the leaf is `mut`, leaving the
          // subject along the written shape below its path.
          let leaf_ty = self.pattern_types.get(&leaf.0).cloned();
          let shape = self.pattern_leaf_shape(body, name, *mutable, bind_path);
          let mut branch: Vec<Statement<'a>> = Vec::new();
          let value = self.pattern_leaf_copy(span, value, leaf_ty.as_ref(), &shape, &mut branch);
          branch.push(self.assign_to(span, &js, value));
          assignments.push((test, branch));
        }
      }
      let mut else_sink: Vec<Statement<'a>> = Vec::new();
      for (test, branch) in assignments.into_iter().rev() {
        else_sink = match test {
          Some(test) => vec![Statement::new_if_statement(
            span,
            test,
            self.block_statement(span, branch),
            (!else_sink.is_empty()).then(|| self.else_statement(span, else_sink)),
            &self.builder,
          )],
          None => branch,
        };
      }
      sink.extend(else_sink);
    }
  }

  /// Emits the bindings of `pattern` extracted from the subject at
  /// `base_js` (through `path`), in the current scope.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per pattern form, mirroring collect_leaf_binds"
  )]
  pub fn emit_pattern_bindings(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    pattern: PatternId,
    base_js: &str,
    path: &mut Vec<PathSeg>,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let span = span_of(map.pattern_range(pattern));
    match body.pattern(pattern).clone() {
      Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable }
        if !self.pattern_is_ctor(pattern) =>
      {
        if name == "_" {
          return;
        }
        let js = self.bind_here(&name);
        let kind = if mutable {
          VariableDeclarationKind::Let
        } else {
          VariableDeclarationKind::Const
        };
        let value = self.path_expr(span, base_js, path);
        // ADR-0006: entering when the leaf is `mut`, leaving the
        // subject along the written shape below its path. An
        // uninformed leaf type (e.g. an `Extern` element of a
        // heterogeneous array subject) falls back to how the
        // enclosing body uses the binding.
        let leaf_ty = self.pattern_types.get(&pattern.0).cloned();
        let mut shape = self.pattern_leaf_shape(body, &name, mutable, path);
        if shape.is_empty() {
          let uninformed = leaf_ty.as_ref().is_none_or(|ty| {
            matches!(
              ty.data(),
              togi_types::TypeData::Var(_)
                | togi_types::TypeData::Unknown
                | togi_types::TypeData::Extern
            )
          });
          if uninformed && let Some(kind) = self.pattern_use_kind(body, &name) {
            let fallback = crate::copies::WrittenShape {
              self_written: true,
              hint: Some(match kind {
                crate::copies::CopyKind::Array => crate::copies::Hint::Array,
                crate::copies::CopyKind::Map => crate::copies::Hint::Map,
                crate::copies::CopyKind::Set => crate::copies::Hint::Set,
                crate::copies::CopyKind::Record => crate::copies::Hint::Record,
              }),
              ..crate::copies::WrittenShape::default()
            };
            shape = fallback;
          }
        }
        let value = self.pattern_leaf_copy(span, value, leaf_ty.as_ref(), &shape, sink);
        sink.push(self.variable_statement(span, kind, &js, Some(value)));
      },
      Pattern::Tuple(elements) =>
        for (index, element) in elements.into_iter().enumerate() {
          path.push(PathSeg::Index(index));
          self.emit_pattern_bindings(body, map, element, base_js, path, sink);
          path.pop();
        },
      Pattern::Array(elements) => {
        let (pre, post, rest_at) = array_layout(&elements);
        for (index, element) in elements.into_iter().enumerate() {
          match element {
            ArrayPatternElement::Pattern(sub) => {
              if rest_at.is_some() && index > pre {
                path.push(PathSeg::IndexFromEnd(post + pre + 1 - index));
              } else {
                path.push(PathSeg::Index(index));
              }
              self.emit_pattern_bindings(body, map, sub, base_js, path, sink);
              path.pop();
            },
            ArrayPatternElement::Rest(Some(sub)) => {
              path.push(PathSeg::Slice {
                start: pre,
                trailing: post,
              });
              self.emit_pattern_bindings(body, map, sub, base_js, path, sink);
              path.pop();
            },
            ArrayPatternElement::Rest(None) => {},
          }
        }
      },
      Pattern::Or(_) => {
        self.emit_or_bindings(body, map, pattern, base_js, path, sink);
      },
      Pattern::Record { fields, .. } =>
        for field in fields {
          path.push(PathSeg::Key(field.key));
          self.emit_pattern_bindings(body, map, field.pattern, base_js, path, sink);
          path.pop();
        },
      Pattern::Identifier { .. } => {
        if let Some(ResolvedPattern::Constructor(info)) = self.resolved_pattern(pattern).cloned() {
          let seg = self.some_decode_seg(pattern, &info.target);
          if let Some(seg) = seg.clone() {
            path.push(seg);
          }
          for field in info.fields {
            if let Some(key) = &field.key {
              path.push(PathSeg::Key(key.clone()));
              self.emit_pattern_bindings(body, map, field.pattern, base_js, path, sink);
              path.pop();
            } else {
              self.emit_pattern_bindings(body, map, field.pattern, base_js, path, sink);
            }
          }
          if seg.is_some() {
            path.pop();
          }
        }
      },
      Pattern::PathVariant { fields, .. } => match self.resolved_pattern(pattern).cloned() {
        Some(ResolvedPattern::Constructor(info)) => {
          let seg = self.some_decode_seg(pattern, &info.target);
          if let Some(seg) = seg.clone() {
            path.push(seg);
          }
          for field in info.fields {
            if let Some(key) = &field.key {
              path.push(PathSeg::Key(key.clone()));
              self.emit_pattern_bindings(body, map, field.pattern, base_js, path, sink);
              path.pop();
            } else {
              self.emit_pattern_bindings(body, map, field.pattern, base_js, path, sink);
            }
          }
          if seg.is_some() {
            path.pop();
          }
        },
        Some(ResolvedPattern::TypeTest) =>
          if let Some(first) = fields.first() {
            self.emit_pattern_bindings(body, map, first.pattern, base_js, path, sink);
          },
        _ => {},
      },
      Pattern::Bind { .. }
      | Pattern::Wildcard
      | Pattern::Rest
      | Pattern::Literal(_)
      | Pattern::Range { .. }
      | Pattern::Unsupported { .. } => {},
    }
  }
}
