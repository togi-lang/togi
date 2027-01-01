use std::collections::{BTreeMap, BTreeSet};

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  BindingPattern,
  FormalParameter,
  FormalParameterKind,
  FormalParameters,
  PropertyKey,
};
use oxc_span::Span;
use togi_hir::{
  self,
  ArrayPatternElement,
  Body,
  ConstructorKind,
  Expr,
  Param,
  Pattern,
  PatternId,
  ResolvedPattern,
  Statement as HirStatement,
};
use togi_syntax::TextRange;

use crate::emitter::{Emitter, is_valid_ident, span_of};

/// Every binding a pattern introduces, in source order, given the
/// classifications resolution recorded for the body (a classified bare
/// variant binds nothing; a type test binds its first field only).
pub fn pattern_binds(
  body: &Body,
  pattern: PatternId,
  classified: &BTreeMap<PatternId, ResolvedPattern>,
  out: &mut Vec<(String, bool)>,
  depth: usize,
) {
  if depth > 512 {
    return;
  }
  match body.patterns.get(pattern.index()) {
    Some(Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable })
      if name != "_" && !name.is_empty() && !classified.contains_key(&pattern) =>
    {
      out.push((name.clone(), *mutable));
    },
    Some(Pattern::Tuple(elements)) =>
      for element in elements.clone() {
        pattern_binds(body, element, classified, out, depth + 1);
      },
    Some(Pattern::Array(elements)) =>
      for element in elements.clone() {
        match element {
          ArrayPatternElement::Pattern(pattern) | ArrayPatternElement::Rest(Some(pattern)) =>
            pattern_binds(body, pattern, classified, out, depth + 1),
          ArrayPatternElement::Rest(None) => {},
        }
      },
    Some(Pattern::Or(alternatives)) =>
      if let Some(first) = alternatives.first().copied() {
        pattern_binds(body, first, classified, out, depth + 1);
      },
    Some(Pattern::Record { fields, .. }) =>
      for field in fields.clone() {
        pattern_binds(body, field.pattern, classified, out, depth + 1);
      },
    Some(Pattern::PathVariant { fields, .. }) => {
      let fields = fields.clone();
      match classified.get(&pattern) {
        Some(ResolvedPattern::TypeTest) =>
          if let Some(first) = fields.first() {
            pattern_binds(body, first.pattern, classified, out, depth + 1);
          },
        Some(ResolvedPattern::NumberConstant(_)) => {},
        _ =>
          for field in fields {
            pattern_binds(body, field.pattern, classified, out, depth + 1);
          },
      }
    },
    _ => {},
  }
}

/// The layout of an array pattern: how many elements precede its rest
/// element, how many follow it, and where the rest element sits.
pub fn array_layout(elements: &[ArrayPatternElement]) -> (usize, usize, Option<usize>) {
  let rest_at = elements
    .iter()
    .position(|element| matches!(element, ArrayPatternElement::Rest(_)));
  let pre = rest_at.unwrap_or(elements.len());
  let post = elements.len() - pre - usize::from(rest_at.is_some());
  (pre, post, rest_at)
}

/// A segment of a pattern-access path from a subject temporary.
#[derive(Clone, PartialEq, Eq)]
pub enum PathSeg {
  Key(String),
  Index(usize),
  /// An index counted back from the end of an array (`length - offset`).
  IndexFromEnd(usize),
  /// `subject.slice(start, -trailing)`: the middle of an array pattern's
  /// rest element.
  Slice {
    /// The first included index.
    start: usize,
    /// How many trailing elements the slice excludes.
    trailing: usize,
  },
  /// Unwrap one `Option` layer (ADR-0015): the value so far is the
  /// encoded `Option<T>`; the segment yields the encoded `T`,
  /// shifting a `togi.none:n` marker down one level (or to
  /// `undefined` at level 1) when `T` may be empty.
  DecodeOption(togi_types::Type),
}

impl<'a> Emitter<'a> {
  /// Whether `pattern` maps 1:1 onto a JavaScript destructuring
  /// parameter: record fields, tuples (and arrays without a
  /// mid-pattern rest), nesting of those, a multi-field struct
  /// pattern's fields by key, and a newtype struct's payload — with
  /// no type tests, tag tests, literals or or-patterns. Wildcards
  /// are only destructurable as tuple/array elisions (handled by
  /// the parent pattern), never as a whole parameter.
  pub fn pattern_destructurable(&self, body: &Body, pattern: PatternId, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    match body.pattern(pattern).clone() {
      Pattern::Bind { name, .. } =>
        name != "_" && !name.is_empty() && !self.pattern_is_ctor(pattern),
      Pattern::Identifier { name, .. } =>
        if self.pattern_is_ctor(pattern) {
          self.ctor_pattern_destructurable(body, pattern, depth)
        } else {
          name != "_" && !name.is_empty()
        },
      Pattern::Tuple(elements) => elements.into_iter().all(|element| {
        matches!(body.pattern(element), Pattern::Wildcard | Pattern::Rest)
          || self.pattern_destructurable(body, element, depth + 1)
      }),
      Pattern::Array(elements) => {
        let last = elements.len().saturating_sub(1);
        elements
          .into_iter()
          .enumerate()
          .all(|(index, element)| match element {
            ArrayPatternElement::Pattern(sub) =>
              matches!(body.pattern(sub), Pattern::Wildcard)
                || self.pattern_destructurable(body, sub, depth + 1),
            ArrayPatternElement::Rest(Some(sub)) =>
              index == last && self.pattern_destructurable(body, sub, depth + 1),
            ArrayPatternElement::Rest(None) => index == last,
          })
      },
      Pattern::Record { fields, .. } => fields
        .into_iter()
        .all(|field| self.pattern_destructurable(body, field.pattern, depth + 1)),
      Pattern::PathVariant { .. } => self.ctor_pattern_destructurable(body, pattern, depth),
      Pattern::Wildcard
      | Pattern::Rest
      | Pattern::Or(_)
      | Pattern::Range { .. }
      | Pattern::Literal(_)
      | Pattern::Unsupported { .. } => false,
    }
  }

  /// The struct-pattern arm of `pattern_destructurable`.
  pub fn ctor_pattern_destructurable(&self, body: &Body, pattern: PatternId, depth: usize) -> bool {
    let Some(ResolvedPattern::Constructor(info)) = self.resolved_pattern(pattern).cloned() else {
      return false;
    };
    if info.target.kind != ConstructorKind::Struct {
      return false;
    }
    let is_newtype = info.target.fields.len() == 1 && info.target.fields[0].is_none();
    if is_newtype {
      return info
        .fields
        .first()
        .is_some_and(|field| self.pattern_destructurable(body, field.pattern, depth + 1));
    }
    info.fields.iter().all(|field| {
      field.key.is_some() && self.pattern_destructurable(body, field.pattern, depth + 1)
    })
  }

  /// The JavaScript destructuring pattern for a pattern
  /// `pattern_destructurable` admitted, binding every leaf in the
  /// current scope. `None` when the pattern is not destructurable
  /// after all (the caller keeps the prologue).
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per pattern form, mirroring pattern_destructurable"
  )]
  pub fn destructure_pattern(
    &mut self,
    body: &Body,
    pattern: PatternId,
    span: Span,
    depth: usize,
  ) -> Option<BindingPattern<'a>> {
    if depth > 512 {
      return None;
    }
    match body.pattern(pattern).clone() {
      Pattern::Bind { name, .. } | Pattern::Identifier { name, .. }
        if !self.pattern_is_ctor(pattern) =>
      {
        let js = self.bind_here(&name);
        Some(BindingPattern::new_binding_identifier(
          span,
          self.ident(&js),
          &self.builder,
        ))
      },
      Pattern::Tuple(elements) => {
        let mut lowered = ArenaVec::new_in(&self.builder);
        for element in elements {
          if matches!(body.pattern(element), Pattern::Wildcard | Pattern::Rest) {
            lowered.push(oxc_ast::ast::ArrayPatternElement::new_elision(
              span,
              &self.builder,
            ));
          } else {
            lowered.push(
              self
                .destructure_pattern(body, element, span, depth + 1)?
                .into(),
            );
          }
        }
        Some(BindingPattern::new_array_pattern(
          span,
          lowered,
          None,
          &self.builder,
        ))
      },
      Pattern::Array(elements) => {
        let mut lowered = ArenaVec::new_in(&self.builder);
        let mut rest = None;
        for element in elements {
          match element {
            ArrayPatternElement::Pattern(sub) =>
              if matches!(body.pattern(sub), Pattern::Wildcard) {
                lowered.push(oxc_ast::ast::ArrayPatternElement::new_elision(
                  span,
                  &self.builder,
                ));
              } else {
                lowered.push(self.destructure_pattern(body, sub, span, depth + 1)?.into());
              },
            ArrayPatternElement::Rest(Some(sub)) => {
              let argument = self.destructure_pattern(body, sub, span, depth + 1)?;
              rest = Some(oxc_ast::ast::BindingRestElement::boxed(
                span,
                argument,
                &self.builder,
              ));
            },
            ArrayPatternElement::Rest(None) => {},
          }
        }
        Some(BindingPattern::new_array_pattern(
          span,
          lowered,
          rest,
          &self.builder,
        ))
      },
      Pattern::Record { fields, .. } => {
        let fields: Vec<(String, PatternId)> = fields
          .into_iter()
          .map(|field| (field.key, field.pattern))
          .collect();
        self.object_destructure(body, span, &fields, depth)
      },
      Pattern::Identifier { .. } | Pattern::PathVariant { .. } => {
        let Some(ResolvedPattern::Constructor(info)) = self.resolved_pattern(pattern).cloned()
        else {
          return None;
        };
        if info.target.kind != ConstructorKind::Struct {
          return None;
        }
        let is_newtype = info.target.fields.len() == 1 && info.target.fields[0].is_none();
        if is_newtype {
          let first = info.fields.first()?;
          self.destructure_pattern(body, first.pattern, span, depth + 1)
        } else {
          let fields: Vec<(String, PatternId)> = info
            .fields
            .iter()
            .filter_map(|field| field.key.clone().map(|key| (key, field.pattern)))
            .collect();
          if fields.len() != info.fields.len() {
            return None;
          }
          self.object_destructure(body, span, &fields, depth)
        }
      },
      Pattern::Bind { .. }
      | Pattern::Wildcard
      | Pattern::Rest
      | Pattern::Or(_)
      | Pattern::Range { .. }
      | Pattern::Literal(_)
      | Pattern::Unsupported { .. } => None,
    }
  }

  /// An object destructuring pattern over `(key, sub-pattern)` pairs.
  pub fn object_destructure(
    &mut self,
    body: &Body,
    span: Span,
    fields: &[(String, PatternId)],
    depth: usize,
  ) -> Option<BindingPattern<'a>> {
    let mut properties = ArenaVec::new_in(&self.builder);
    for (key, sub) in fields {
      let value = self.destructure_pattern(body, *sub, span, depth + 1)?;
      let shorthand = is_valid_ident(key)
        && matches!(&value, BindingPattern::BindingIdentifier(id) if id.name.as_str() == key.as_str());
      let prop_key = if is_valid_ident(key) {
        PropertyKey::new_static_identifier(span, self.ident(key), &self.builder)
      } else {
        PropertyKey::new_static_string_literal(span, self.alloc(key), None, &self.builder)
      };
      properties.push(oxc_ast::ast::BindingProperty::new(
        span,
        prop_key,
        value,
        shorthand,
        &self.builder,
      ));
    }
    Some(BindingPattern::new_object_pattern(
      span,
      properties,
      None,
      &self.builder,
    ))
  }

  /// Binds the parameters and builds their formal-parameter list.
  /// A pattern parameter that maps 1:1 onto a JavaScript
  /// destructuring pattern is emitted as one (and its synthetic
  /// prologue `let` in `statements` is reported in the returned
  /// skip set); every other parameter binds its (possibly fresh
  /// `$param<index>`) name plainly and keeps the prologue. The
  /// `bound_params` (built-in bound evidence, `$eq_T` and so on)
  /// follow as plain trailing parameters, before `evidence_param`
  /// (the `$h` handlers parameter, ADR-0007) when given; both are
  /// reserved in the current scope.
  #[allow(
    clippy::too_many_arguments,
    reason = "the parameter parts bundled like the other lowering helpers"
  )]
  pub fn bind_and_formal_params(
    &mut self,
    params: &[Param],
    ranges: &[TextRange],
    fallback: Span,
    body: &Body,
    statements: &[HirStatement],
    evidence_param: Option<&str>,
    bound_params: &[String],
    plain_params: bool,
  ) -> (
    oxc_allocator::ArenaBox<'a, FormalParameters<'a>>,
    BTreeSet<usize>,
    BTreeSet<usize>,
  ) {
    let mut formal = ArenaVec::new_in(&self.builder);
    let mut converted: Vec<(PatternId, String)> = Vec::new();
    let mut destructured_params = BTreeSet::new();
    for (index, param) in params.iter().enumerate() {
      let param_span = ranges.get(index).copied().map_or(fallback, span_of);
      let mut destructured = None;
      if !plain_params
        && let Some(pattern) = param.pattern
        && self.pattern_destructurable(body, pattern, 0)
      {
        destructured = self.destructure_pattern(body, pattern, param_span, 0);
        if destructured.is_some() {
          converted.push((pattern, param.name.clone()));
          destructured_params.insert(index);
        }
      }
      let binding = if let Some(pattern) = destructured {
        pattern
      } else {
        let js = self.bind_here(&param.name);
        BindingPattern::new_binding_identifier(param_span, self.ident(&js), &self.builder)
      };
      formal.push(FormalParameter::new_plain(fallback, binding, &self.builder));
    }
    for bound in bound_params {
      let binding =
        BindingPattern::new_binding_identifier(fallback, self.ident(bound), &self.builder);
      formal.push(FormalParameter::new_plain(fallback, binding, &self.builder));
      if let Some(scope) = self.scopes.last_mut() {
        scope.js_names.insert(bound.clone());
      }
    }
    if let Some(evidence) = evidence_param {
      let binding =
        BindingPattern::new_binding_identifier(fallback, self.ident(evidence), &self.builder);
      formal.push(FormalParameter::new_plain(fallback, binding, &self.builder));
      if let Some(scope) = self.scopes.last_mut() {
        scope.js_names.insert(evidence.to_owned());
      }
    }
    let mut skip = BTreeSet::new();
    if !converted.is_empty() {
      for (statement_index, statement) in statements.iter().enumerate() {
        if let HirStatement::Let { pattern, init, .. } = statement {
          let from_param = matches!(body.exprs.get(init.index()), Some(Expr::Name(name)) if converted.iter().any(|(converted_pattern, param_name)| converted_pattern == pattern && param_name == name));
          if from_param {
            skip.insert(statement_index);
          }
        }
      }
    }
    (
      FormalParameters::boxed(
        fallback,
        FormalParameterKind::UniqueFormalParameters,
        formal,
        None,
        &self.builder,
      ),
      skip,
      destructured_params,
    )
  }
}
