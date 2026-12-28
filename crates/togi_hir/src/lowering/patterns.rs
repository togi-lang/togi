use super::{
  AnyTogiArrayPatternElement,
  AnyTogiPattern,
  AnyTogiRecordPatternField,
  AnyTogiVariantPatternField,
  ArrayPatternElement,
  AstNode,
  BodyBuilder,
  Diagnostic,
  LiteralPattern,
  PathVariantField,
  Pattern,
  PatternId,
  RecordPatternField,
  TextRange,
  brace_delimited,
  decode_string_literal,
  name_text,
  path_segment_names,
  record_key_text,
};

/// Whether a literal pattern's token text is a string literal in any
/// spelling: plain (`'…'`, `"…"`), raw (`r'…'`, `r#'…'#`) or multi-line
/// (`'''…'''`, `r'''…'''`). Raw spellings used to fall through to the
/// number classification and never match.
fn is_string_literal_text(text: &str) -> bool {
  let body = text.strip_prefix('r').map_or(text, |rest| {
    let hashes = rest
      .chars()
      .take_while(|character| *character == '#')
      .count();
    &rest[hashes ..]
  });
  body.starts_with('\'') || body.starts_with('"')
}

impl BodyBuilder {
  pub(super) fn lower_pattern(&mut self, pattern: &AnyTogiPattern) -> PatternId {
    let range = pattern.range();
    match pattern {
      AnyTogiPattern::TogiIdentifierPattern(identifier) => {
        let name = identifier
          .name()
          .ok()
          .map_or_else(String::new, |name| name_text(&name));
        // Neutral: resolution decides whether this binds or is a bare
        // variant (ADR-0023 stopgap); `mut` always binds there too.
        let lowered = if name == "_" {
          Pattern::Wildcard
        } else {
          Pattern::Identifier {
            name,
            mutable: identifier.mut_token().is_some(),
          }
        };
        self.push_pattern(lowered, range)
      },
      AnyTogiPattern::TogiVariantPattern(variant) => self.lower_variant_pattern(variant, range),
      AnyTogiPattern::TogiWildcardPattern(_) => self.push_pattern(Pattern::Wildcard, range),
      AnyTogiPattern::TogiRestPattern(_) => self.push_pattern(Pattern::Rest, range),
      AnyTogiPattern::TogiLiteralPattern(literal) => {
        let text = literal
          .value()
          .ok()
          .map_or_else(String::new, |token| token.text_trimmed().to_owned());
        let lowered = if is_string_literal_text(&text) {
          LiteralPattern::String(decode_string_literal(&text))
        } else if text == "true" || text == "false" {
          LiteralPattern::Bool(text == "true")
        } else if literal.minus_token().is_some() && !text.starts_with('-') {
          LiteralPattern::Number(format!("-{text}"))
        } else {
          LiteralPattern::Number(text)
        };
        self.push_pattern(Pattern::Literal(lowered), range)
      },
      AnyTogiPattern::TogiTuplePattern(tuple) => {
        let list = tuple.elements();
        let mut elements = Vec::new();
        for element in &list {
          match element {
            Ok(element) => elements.push(self.lower_pattern(&element)),
            Err(_) => elements.push(self.push_pattern(
              Pattern::Unsupported {
                message: "bogus patterns".to_owned(),
              },
              range,
            )),
          }
        }
        self.push_pattern(Pattern::Tuple(elements), range)
      },
      AnyTogiPattern::TogiArrayPattern(array) => self.lower_array_pattern(array, range),
      AnyTogiPattern::TogiOrPattern(or) => {
        let mut alternatives = Vec::new();
        self.collect_or_alternatives(
          &AnyTogiPattern::TogiOrPattern(or.clone()),
          &mut alternatives,
        );
        self.push_pattern(Pattern::Or(alternatives), range)
      },
      AnyTogiPattern::TogiRangePattern(range_pattern) =>
        self.lower_range_pattern(range_pattern, range),
      AnyTogiPattern::TogiRecordPattern(record) => self.lower_record_pattern(record, range),
      AnyTogiPattern::TogiBogusPattern(_) => self.push_pattern(
        Pattern::Unsupported {
          message: "bogus patterns".to_owned(),
        },
        range,
      ),
    }
  }

  pub(super) fn lower_array_pattern(
    &mut self,
    array: &togi_syntax::TogiArrayPattern,
    range: TextRange,
  ) -> PatternId {
    let list = array.elements();
    let mut elements = Vec::new();
    for element in &list {
      match element {
        Ok(AnyTogiArrayPatternElement::AnyTogiPattern(pattern)) =>
          elements.push(ArrayPatternElement::Pattern(self.lower_pattern(&pattern))),
        Ok(AnyTogiArrayPatternElement::TogiArrayRestPattern(rest)) => {
          let target = rest.pattern().map(|pattern| self.lower_pattern(&pattern));
          elements.push(ArrayPatternElement::Rest(target));
        },
        Err(_) => elements.push(ArrayPatternElement::Pattern(self.push_pattern(
          Pattern::Unsupported {
            message: "bogus patterns".to_owned(),
          },
          range,
        ))),
      }
    }
    self.push_pattern(Pattern::Array(elements), range)
  }

  pub(super) fn lower_range_pattern(
    &mut self,
    range_pattern: &togi_syntax::TogiRangePattern,
    range: TextRange,
  ) -> PatternId {
    let endpoint = |this: &mut Self, pattern: Option<AnyTogiPattern>| match pattern {
      Some(pattern) => this.lower_pattern(&pattern),
      None => this.push_pattern(
        Pattern::Unsupported {
          message: "bogus patterns".to_owned(),
        },
        range,
      ),
    };
    let start = endpoint(self, range_pattern.start().ok());
    let end = endpoint(self, range_pattern.end().ok());
    let inclusive = range_pattern
      .operator()
      .is_ok_and(|token| token.text_trimmed() == "..=");
    self.push_pattern(
      Pattern::Range {
        start,
        end,
        inclusive,
      },
      range,
    )
  }

  /// Flattens a (left-nested) or-pattern into its alternatives, in order.
  pub(super) fn collect_or_alternatives(
    &mut self,
    pattern: &AnyTogiPattern,
    out: &mut Vec<PatternId>,
  ) {
    match pattern {
      AnyTogiPattern::TogiOrPattern(or) => {
        if let Ok(left) = or.left() {
          self.collect_or_alternatives(&left, out);
        }
        if let Ok(right) = or.right() {
          out.push(self.lower_pattern(&right));
        }
      },
      other => out.push(self.lower_pattern(other)),
    }
  }

  /// The written fields of a path pattern, neutrally: an explicit
  /// `name: pattern` keeps its name; anything else is positional/punned
  /// until resolution assigns it to a declared field. A `..` rest is
  /// reported separately (unwritten fields simply do not appear).
  pub(super) fn lower_variant_fields(
    &mut self,
    variant: &togi_syntax::TogiVariantPattern,
    range: TextRange,
  ) -> (Vec<PathVariantField>, bool) {
    let mut fields = Vec::new();
    let mut has_rest = false;
    if let Some(arguments) = variant.arguments() {
      let list = arguments.fields();
      for field in &list {
        match field {
          Ok(AnyTogiVariantPatternField::TogiVariantPatternField(named)) => {
            let key_name = named
              .name()
              .ok()
              .map_or_else(String::new, |name| name_text(&name));
            let sub = match named.pattern().ok() {
              Some(pattern) => self.lower_pattern(&pattern),
              None => self.push_pattern(
                Pattern::Unsupported {
                  message: "bogus patterns".to_owned(),
                },
                range,
              ),
            };
            fields.push(PathVariantField {
              name: Some(key_name),
              pattern: sub,
            });
          },
          Ok(AnyTogiVariantPatternField::AnyTogiPattern(pattern)) => {
            if matches!(pattern, AnyTogiPattern::TogiRestPattern(_)) {
              has_rest = true;
              continue;
            }
            let sub = self.lower_pattern(&pattern);
            fields.push(PathVariantField {
              name: None,
              pattern: sub,
            });
          },
          Err(_) => {
            let sub = self.push_pattern(
              Pattern::Unsupported {
                message: "bogus patterns".to_owned(),
              },
              range,
            );
            fields.push(PathVariantField {
              name: None,
              pattern: sub,
            });
          },
        }
      }
    }
    (fields, has_rest)
  }

  pub(super) fn lower_variant_pattern(
    &mut self,
    variant: &togi_syntax::TogiVariantPattern,
    range: TextRange,
  ) -> PatternId {
    let Some(segments) = path_segment_names(&variant.segments()) else {
      self.diagnostics.push(Diagnostic::unsupported(
        "not supported yet: self patterns".to_owned(),
        range,
      ));
      return self.push_pattern(
        Pattern::Unsupported {
          message: "not supported yet: self patterns".to_owned(),
        },
        range,
      );
    };
    let has_arguments = variant.arguments().is_some();
    let brace_fields = variant
      .arguments()
      .is_some_and(|arguments| brace_delimited(arguments.syntax().first_token().map(|t| t.kind())));
    let (fields, has_rest) = self.lower_variant_fields(variant, range);
    self.push_pattern(
      Pattern::PathVariant {
        segments,
        fields,
        has_arguments,
        brace_fields,
        has_rest,
      },
      range,
    )
  }

  pub(super) fn lower_record_pattern(
    &mut self,
    record: &togi_syntax::TogiRecordPattern,
    range: TextRange,
  ) -> PatternId {
    let list = record.fields();
    let mut fields = Vec::new();
    let mut has_rest = false;
    for field in &list {
      match field {
        Ok(AnyTogiRecordPatternField::TogiRecordPatternField(field)) => {
          let key = field
            .key()
            .ok()
            .map_or_else(String::new, |key| record_key_text(&key));
          let sub = match field.pattern().ok() {
            Some(pattern) => self.lower_pattern(&pattern),
            None => self.push_pattern(
              Pattern::Unsupported {
                message: "bogus patterns".to_owned(),
              },
              field.range(),
            ),
          };
          fields.push(RecordPatternField { key, pattern: sub });
        },
        Ok(AnyTogiRecordPatternField::TogiIdentifierPattern(identifier)) => {
          let name = identifier
            .name()
            .ok()
            .map_or_else(String::new, |name| name_text(&name));
          let lowered = if name == "_" {
            Pattern::Wildcard
          } else {
            Pattern::Bind {
              name: name.clone(),
              mutable: identifier.mut_token().is_some(),
            }
          };
          let sub = self.push_pattern(lowered, identifier.range());
          fields.push(RecordPatternField {
            key: name,
            pattern: sub,
          });
        },
        Ok(AnyTogiRecordPatternField::TogiWildcardPattern(node)) => {
          let sub = self.push_pattern(Pattern::Wildcard, node.range());
          fields.push(RecordPatternField {
            key: "_".to_owned(),
            pattern: sub,
          });
        },
        Ok(AnyTogiRecordPatternField::TogiRestPattern(_)) => {
          has_rest = true;
        },
        Ok(AnyTogiRecordPatternField::TogiBogusPattern(node)) => {
          let sub = self.push_pattern(
            Pattern::Unsupported {
              message: "bogus patterns".to_owned(),
            },
            node.range(),
          );
          fields.push(RecordPatternField {
            key: String::new(),
            pattern: sub,
          });
        },
        Err(_) => {
          let sub = self.push_pattern(
            Pattern::Unsupported {
              message: "bogus patterns".to_owned(),
            },
            range,
          );
          fields.push(RecordPatternField {
            key: String::new(),
            pattern: sub,
          });
        },
      }
    }
    self.push_pattern(Pattern::Record { fields, has_rest }, range)
  }
}
