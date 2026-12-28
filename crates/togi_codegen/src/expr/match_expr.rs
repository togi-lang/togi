use std::collections::BTreeMap;

use oxc_ast::ast::{Statement, VariableDeclarationKind};
use oxc_span::Span;
use togi_hir::{
  self,
  ArrayPatternElement,
  Body,
  BodySourceMap,
  Expr,
  ExprId,
  MatchArm,
  Pattern,
  PatternId,
  ResolvedPattern,
};

use crate::{
  analysis::assigns_in_expr,
  emitter::Emitter,
  expr::value::ValueTarget,
  patterns::{PathSeg, array_layout},
};

/// The parts of a `match`, bundled for the lowering helpers.
#[derive(Clone)]
pub struct MatchParts<'a> {
  /// The match expression itself (its exhaustiveness is keyed by it).
  pub id: ExprId,
  pub subject: ExprId,
  pub arms: &'a [MatchArm],
  pub target: ValueTarget,
  pub span: Span,
}

/// Runtime context shared by the match arm emitters.
#[derive(Clone)]
pub struct MatchCtx<'a> {
  pub subject_temp: &'a str,
  /// The match subject's binding root and access path, when it is
  /// one, with the subject expression (for pattern-leaf copies).
  pub subject_root: Option<(crate::copies::PatternSubject, ExprId)>,
  pub target: ValueTarget,
  pub span: Span,
  /// Whether type checking proved the match exhaustive over a
  /// concrete type: the final runtime throw is then dropped.
  /// `Extern`/`Unknown` subjects keep it (they require a catch-all
  /// arm, and inference never records them exhaustive).
  pub exhaustive: bool,
}

impl<'a> Emitter<'a> {
  /// The base expression every arm test and binding reads: the
  /// subject itself when it is a plain local/parameter binding (arms
  /// cannot rebind it before their tests run — assignments are
  /// statements, and a guard runs only after its arm's test), and a
  /// fresh temporary holding the evaluated subject otherwise.
  pub fn subject_base(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    subject: ExprId,
    span: Span,
    sink: &mut Vec<Statement<'a>>,
  ) -> String {
    if self.is_simple_name(body, subject)
      && let Some(Expr::Name(name)) = body.exprs.get(subject.index())
    {
      return self.lookup(name);
    }
    let subject_temp = self.fresh_temp();
    let value = self.lower_expr(body, map, subject, sink);
    sink.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &subject_temp,
      Some(value),
    ));
    subject_temp
  }

  /// Evaluates the subject once (or reads it in place, see
  /// `subject_base`), then emits the arms to `target`: assigned,
  /// returned, or as statements. A match inference proved exhaustive
  /// over a concrete type drops the final throw; other matches (an
  /// `Extern`/`Unknown` subject, which must have a catch-all arm)
  /// keep it.
  pub fn lower_match_into(
    &mut self,
    parts: MatchParts,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let MatchParts {
      id,
      subject,
      arms,
      target,
      span,
    } = parts;
    let exhaustive = self.exhaustive_matches.contains(&id.0);
    let subject_temp = self.subject_base(body, map, subject, span, sink);
    let saved_decode_temps = std::mem::take(&mut self.decode_temps);
    for arm in arms {
      let mut path = Vec::new();
      self.declare_decode_temps(body, map, arm.pattern, &subject_temp, &mut path, sink);
    }
    let ctx = MatchCtx {
      subject_temp: &subject_temp,
      subject_root: Some((self.pattern_subject_of(body, subject), subject)),
      target,
      span,
      exhaustive,
    };
    if self.emit_match_switch(arms, &ctx, body, map, sink) {
    } else if arms.iter().any(|arm| arm.guard.is_some())
      && !arms
        .iter()
        .all(|arm| arm.guard.is_none() || self.guard_bind_paths(body, arm).is_some())
    {
      self.emit_match_flagged(arms, &ctx, body, map, sink);
    } else {
      let statements = self.emit_match_chain(arms, &ctx, body, map);
      if matches!(statements.as_slice(), [Statement::IfStatement(_)]) {
        sink.extend(statements);
      } else {
        sink.push(self.block_statement(span, statements));
      }
    }
    self.decode_temps = saved_decode_temps;
  }

  /// The access path of every binding a guarded arm's pattern
  /// introduces, when the guard can fold into the arm condition:
  /// bindings are pure paths from the subject, every or-alternative
  /// extracts a given name from the same path, the guard assigns to
  /// none of them, and the guard lowers without hoisted statements
  /// (a pure expression in the `is_pure` sense — calls included, so a
  /// side-effecting guard still runs exactly once, inside the
  /// short-circuit condition). `None` keeps the flagged emission.
  pub fn guard_bind_paths(
    &self,
    body: &Body,
    arm: &MatchArm,
  ) -> Option<BTreeMap<String, (String, Vec<PathSeg>)>> {
    let guard = arm.guard?;
    if !self.is_pure(body, guard, 0) {
      return None;
    }
    let mut paths: BTreeMap<String, Vec<PathSeg>> = BTreeMap::new();
    let mut path = Vec::new();
    if !self.collect_guard_paths(body, arm.pattern, &mut path, &mut paths, 0) {
      return None;
    }
    let names: Vec<String> = paths.keys().cloned().collect();
    if names
      .iter()
      .any(|name| assigns_in_expr(body, guard, name, 0))
    {
      return None;
    }
    if Self::guard_equality_on(body, guard, &names, 0) {
      return None;
    }
    Some(
      paths
        .into_iter()
        .map(|(name, path)| (name, (String::new(), path)))
        .collect(),
    )
  }

  /// Collects binding → access path for [`Self::guard_bind_paths`],
  /// mirroring `collect_leaf_binds`; or-alternatives must agree on
  /// every name's path.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per pattern form, mirroring collect_leaf_binds"
  )]
  pub fn collect_guard_paths(
    &self,
    body: &Body,
    pattern: PatternId,
    path: &mut Vec<PathSeg>,
    out: &mut BTreeMap<String, Vec<PathSeg>>,
    depth: usize,
  ) -> bool {
    if depth > 512 {
      return true;
    }
    match body.pattern(pattern).clone() {
      Pattern::Bind { name, .. } | Pattern::Identifier { name, .. }
        if name != "_" && !self.pattern_is_ctor(pattern) =>
        match out.get(&name) {
          Some(existing) if *existing == *path => true,
          Some(_) => false,
          None => {
            out.insert(name, path.clone());
            true
          },
        },
      Pattern::Tuple(elements) => {
        for (index, element) in elements.into_iter().enumerate() {
          path.push(PathSeg::Index(index));
          let ok = self.collect_guard_paths(body, element, path, out, depth + 1);
          path.pop();
          if !ok {
            return false;
          }
        }
        true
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
              let ok = self.collect_guard_paths(body, sub, path, out, depth + 1);
              path.pop();
              if !ok {
                return false;
              }
            },
            ArrayPatternElement::Rest(Some(sub)) => {
              path.push(PathSeg::Slice {
                start: pre,
                trailing: post,
              });
              let ok = self.collect_guard_paths(body, sub, path, out, depth + 1);
              path.pop();
              if !ok {
                return false;
              }
            },
            ArrayPatternElement::Rest(None) => {},
          }
        }
        true
      },
      Pattern::Or(alternatives) => {
        for alternative in alternatives {
          let mut alt_out: BTreeMap<String, Vec<PathSeg>> = BTreeMap::new();
          let mut alt_path = path.clone();
          if !self.collect_guard_paths(body, alternative, &mut alt_path, &mut alt_out, depth + 1) {
            return false;
          }
          for (name, alt_path) in alt_out {
            match out.get(&name) {
              Some(existing) if *existing == alt_path => {},
              Some(_) => return false,
              None => {
                out.insert(name, alt_path);
              },
            }
          }
        }
        true
      },
      Pattern::Record { fields, .. } => {
        for field in fields {
          path.push(PathSeg::Key(field.key));
          let ok = self.collect_guard_paths(body, field.pattern, path, out, depth + 1);
          path.pop();
          if !ok {
            return false;
          }
        }
        true
      },
      Pattern::Identifier { .. } => {
        if let Some(ResolvedPattern::Constructor(info)) = self.resolved_pattern(pattern).cloned() {
          self.collect_ctor_guard_paths(body, &info, pattern, path, out, depth)
        } else {
          true
        }
      },
      Pattern::PathVariant { fields, .. } => match self.resolved_pattern(pattern).cloned() {
        Some(ResolvedPattern::Constructor(info)) =>
          self.collect_ctor_guard_paths(body, &info, pattern, path, out, depth),
        Some(ResolvedPattern::TypeTest) => fields
          .first()
          .is_none_or(|first| self.collect_guard_paths(body, first.pattern, path, out, depth + 1)),
        _ => true,
      },
      Pattern::Bind { .. }
      | Pattern::Wildcard
      | Pattern::Rest
      | Pattern::Literal(_)
      | Pattern::Range { .. }
      | Pattern::Unsupported { .. } => true,
    }
  }

  pub fn collect_ctor_guard_paths(
    &self,
    body: &Body,
    info: &togi_hir::VariantPatternInfo,
    pattern: PatternId,
    path: &mut Vec<PathSeg>,
    out: &mut BTreeMap<String, Vec<PathSeg>>,
    depth: usize,
  ) -> bool {
    let seg = self.some_decode_seg(pattern, &info.target);
    if let Some(seg) = seg.clone() {
      path.push(seg);
    }
    let mut ok = true;
    for field in &info.fields {
      if let Some(key) = &field.key {
        path.push(PathSeg::Key(key.clone()));
        ok = self.collect_guard_paths(body, field.pattern, path, out, depth + 1) && ok;
        path.pop();
      } else {
        ok = self.collect_guard_paths(body, field.pattern, path, out, depth + 1) && ok;
      }
    }
    if seg.is_some() {
      path.pop();
    }
    ok
  }
}
