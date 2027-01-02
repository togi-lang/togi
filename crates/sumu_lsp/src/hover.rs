//! Hover, definition and references for `sumu_lsp`.

use std::fmt::Write as _;

use togi_hir::{BuiltinBound, Expr, Item, ModuleItemTree, TypeId};
use togi_syntax::TextRange;

use super::{
  server::{Document, Server},
  util::{byte_range_usize, item_name, uri_parent_path},
};
use crate::{
  completion::{ReceiverShape, TypeDecl, shape_of_name, shape_of_type},
  json::{Json, object},
  position::identifier_at,
};

mod local_scope;
mod navigation;

/// A top-level togi symbol identified by its defining file
/// (package-relative path) and exported name there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalSymbol {
  pub path: String,
  pub name: String,
}

/// What a member selector (`b.describe`, `b.item`) or a `Type::…`
/// path (`Bag::describe`) at the cursor resolves to: the hover text
/// and, when the declaration lives in an indexed document, its URI,
/// text and name/field range there.
#[derive(Debug, Clone)]
pub struct MemberTarget {
  pub uri: String,
  pub text: String,
  pub range: Option<TextRange>,
  pub hover: String,
  pub is_method: bool,
}

impl Server {
  pub fn hover(&self, params: &Json) -> Json {
    let Some((doc, offset)) = self.cursor_doc(params) else {
      return Json::Null;
    };
    let Some((word, start, end)) = identifier_at(&doc.text, offset) else {
      return Json::Null;
    };
    let Some(text) = self.hover_text(doc, &word, offset) else {
      return Json::Null;
    };
    let range = byte_range_usize(&doc.text, start, end);
    object(vec![
      (
        "contents",
        object(vec![
          ("kind", Json::String("markdown".to_owned())),
          ("value", Json::String(format!("```togi\n{text}\n```"))),
        ]),
      ),
      ("range", range),
    ])
  }

  /// The hover text for `word` at `offset`: a local binding/parameter
  /// in scope, else a top-level item signature, else the inferred
  /// type of the name expression under the cursor.
  pub fn hover_text(&self, doc: &Document, word: &str, offset: usize) -> Option<String> {
    if let Some(local) = self.local_at(doc, word, offset) {
      return Some(local.hover);
    }
    // A local binder with no usable local hover (a handler-clause
    // parameter, a block-local `fn`, a synthetic contract binder):
    // only the expression type at the cursor may speak — never a
    // same-named top-level item or import.
    if self.local_resolution(doc, word, offset, None).is_local() {
      return self.expr_hover(doc, word, offset);
    }
    // A member selector or `Type::method` path resolves through the
    // receiver's type, in its defining module when imported — never
    // to a same-named top-level item or the receiver struct itself.
    if let Some(target) = self.member_target(doc, word, offset) {
      return Some(target.hover);
    }
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      if item_name(item) == Some(word) {
        return self.top_level_hover(doc, item);
      }
    }
    // An imported togi name shows its declaration's signature from
    // the defining file.
    if let Some(canon) = self.canonical_symbol(doc, word, offset)
      && canon.path != doc.path
      && let Some(target) = self.doc_for_path(&canon.path)
      && let Some((item, _)) = self.top_level_item_named(target, &canon.name)
      && let Some(text) = self.top_level_hover(target, &item)
    {
      return Some(text);
    }
    // An imported JavaScript name carries its `.d.ts` JSDoc when
    // it has one (ADR-0010 row 10.3), above the inferred type the
    // cursor name expression resolves to (`Extern` when the
    // cursor is on the import binding itself). The JSDoc attaches
    // only to the import binding itself or to a name expression
    // that actually resolves to it (`name_expr_resolves_to_import`:
    // scope-aware, so a closure parameter or block-local `fn`
    // shadowing the import name does not qualify): a same-named
    // field, member selector or object key is neither, and locals
    // and top-level items returned above, so none of them ever
    // carry the import's JSDoc.
    let expr = self.expr_hover(doc, word, offset);
    let jsdoc = if self.on_import_binding(doc, word, offset)
      || self.name_expr_resolves_to_import(doc, word, offset)
    {
      self.imported_jsdoc(doc, word)
    } else {
      None
    };
    match (expr, jsdoc) {
      (Some(base), Some(jsdoc)) => Some(format!("{jsdoc}\n\n{base}")),
      (None, Some(jsdoc)) => Some(format!("{jsdoc}\n\n{word}: Extern")),
      (base, None) => base,
    }
  }

  /// Whether `offset` is on the local-name token of an import
  /// binding for `word` (its `imports` source range): the import
  /// binding itself, as opposed to a same-named field, member
  /// selector or object key elsewhere in the document.
  pub fn on_import_binding(&self, doc: &Document, word: &str, offset: usize) -> bool {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for (item, item_map) in with.tree.items.iter().zip(&with.source_map.items) {
      let Item::Import(import) = item else {
        continue;
      };
      for (index, binding) in import.bindings.iter().enumerate() {
        if binding.local == word
          && let Some(range) = item_map.imports.get(index)
          && (u32::from(range.start()) as usize) <= offset
          && offset <= u32::from(range.end()) as usize
        {
          return true;
        }
      }
    }
    false
  }

  /// The `.d.ts` `JSDoc` of `word` when it is a named/default import
  /// from a JavaScript (non-togi) module, resolved through the
  /// shadow checker from the document's directory.
  pub fn imported_jsdoc(&self, doc: &Document, word: &str) -> Option<String> {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      let Some(source) = import.source.as_deref() else {
        continue;
      };
      if togi_hir::is_togi_specifier(source) {
        continue;
      }
      for binding in &import.bindings {
        if binding.local == word
          && matches!(
            binding.kind,
            togi_hir::ImportBindingKind::Named | togi_hir::ImportBindingKind::Default
          )
        {
          let root = uri_parent_path(&doc.uri, &doc.path);
          return self.cached_imported_jsdoc(&root, source, &binding.imported);
        }
      }
    }
    None
  }

  /// The `.d.ts` `JSDoc` for one imported name, through the session
  /// cache: a fresh cached lookup (keyed by importing directory,
  /// specifier and exported name, `None` results included) is
  /// returned without rebuilding the tsrs program; a stale or
  /// missing entry is rebuilt and re-stamped. Freshness is the
  /// stamped files' length/mtime check in `JsdocLookup::is_fresh`.
  pub fn cached_imported_jsdoc(
    &self,
    root: &std::path::Path,
    specifier: &str,
    export_name: &str,
  ) -> Option<String> {
    let key = (
      root.to_path_buf(),
      specifier.to_owned(),
      export_name.to_owned(),
    );
    {
      let cache = self.jsdoc_cache.borrow();
      if let Some(hit) = cache.get(&key)
        && hit.is_fresh()
      {
        return hit.text.clone();
      }
    }
    #[cfg(test)]
    self.jsdoc_builds.set(self.jsdoc_builds.get() + 1);
    let lookup = togi_dts::shadow::export_jsdoc_lookup(root, specifier, export_name);
    let text = lookup.text.clone();
    self.jsdoc_cache.borrow_mut().insert(key, lookup);
    text
  }

  pub fn top_level_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    match item {
      Item::Function(_) => self.function_hover(doc, item),
      Item::Struct(_) => self.struct_hover(doc, item),
      Item::Enum(_) => self.enum_hover(doc, item),
      Item::TypeAlias(_) => self.type_alias_hover(doc, item),
      Item::Effect(_) => self.effect_hover(doc, item),
      Item::EffectAlias(_) => Self::effect_alias_hover(doc, item),
      _ => None,
    }
  }

  /// Resolve `word` at `offset` as a member selector or the last
  /// segment of a `::` path in a body expression: a method call
  /// (`b.describe()`, `Bag::describe(b)`) resolves to the method
  /// declaration on the receiver's type — in its defining module
  /// when the type is imported — a field access (`b.item`) to the
  /// struct field, and an enum path to the variant.
  pub(crate) fn member_target(
    &self,
    doc: &Document,
    word: &str,
    offset: usize,
  ) -> Option<MemberTarget> {
    let tokens = self.identifier_tokens(doc);
    let tok_range = tokens.iter().find_map(|(text, range)| {
      (text == word
        && (u32::from(range.start()) as usize) <= offset
        && offset <= u32::from(range.end()) as usize)
        .then_some(*range)
    })?;
    let tok_start = u32::from(tok_range.start()) as usize;
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      let item_id = item.id();
      let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
      let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
      if inferred.expr_types.is_empty() {
        continue;
      }
      let mut callees: Vec<togi_hir::ExprId> = Vec::new();
      for (expr_id, _) in &inferred.expr_types {
        if let Expr::Call { callee, .. } = body_with.body.expr(*expr_id) {
          callees.push(*callee);
        }
      }
      for (expr_id, _ty) in &inferred.expr_types {
        let range = body_with.source_map.expr_range(*expr_id);
        if !((u32::from(range.start()) as usize) <= tok_start
          && (u32::from(range.end()) as usize) >= (u32::from(tok_range.end()) as usize))
        {
          continue;
        }
        match body_with.body.expr(*expr_id) {
          Expr::Member { object, name } if name == word => {
            let object_range = body_with.source_map.expr_range(*object);
            // The selector token itself, not a use of the receiver.
            if u32::from(tok_range.start()) < u32::from(object_range.end()) {
              continue;
            }
            let shape = inferred
              .expr_types
              .iter()
              .find(|(id, _)| *id == *object)
              .map(|(_, ty)| shape_of_type(ty))
              .or_else(|| match body_with.body.expr(*object) {
                Expr::Name(receiver) => Some(self.receiver_shape(doc, receiver, tok_start)),
                _ => None,
              })?;
            let prefer_method = callees.contains(expr_id);
            if let Some(target) =
              self.resolve_member_shape(doc, &shape, word, prefer_method, false, false)
            {
              return Some(target);
            }
          },
          Expr::Path(segments)
            if segments.len() >= 2 && segments.last().is_some_and(|last| last == word) =>
          {
            // Only the last segment token (not the `Type` segment).
            let last_in_range = tokens
              .iter()
              .rfind(|(_, token)| {
                (u32::from(range.start()) as usize) <= (u32::from(token.start()) as usize)
                  && (u32::from(token.end()) as usize) <= (u32::from(range.end()) as usize)
              })
              .map(|(_, token)| *token);
            if last_in_range != Some(tok_range) {
              continue;
            }
            let type_name = &segments[segments.len() - 2];
            let shape = shape_of_name(type_name, None);
            if let Some(target) = self.resolve_member_shape(doc, &shape, word, true, true, true) {
              return Some(target);
            }
          },
          _ => {},
        }
      }
    }
    None
  }

  fn resolve_member_shape(
    &self,
    doc: &Document,
    shape: &ReceiverShape,
    word: &str,
    prefer_method: bool,
    allow_associated: bool,
    is_path: bool,
  ) -> Option<MemberTarget> {
    match shape {
      ReceiverShape::Nominal { name, module, args } => {
        let decl = self.type_decl(doc, name, module.as_deref())?;
        let method = self.method_target(doc, &decl, word, allow_associated);
        let field = if is_path {
          None
        } else {
          self.field_target(&decl, word, args)
        };
        let resolved = if prefer_method {
          method.or(field)
        } else {
          field.or(method)
        };
        resolved.or_else(|| {
          if is_path {
            self.variant_target(&decl, word)
          } else {
            None
          }
        })
      },
      ReceiverShape::Record(fields) => fields
        .iter()
        .find(|(field_name, _)| field_name == word)
        .map(|(_, ty)| MemberTarget {
          uri: doc.uri.clone(),
          text: doc.text.clone(),
          range: None,
          hover: format!("{word}: {ty}"),
          is_method: false,
        }),
      ReceiverShape::Union(members) => members.iter().find_map(|member| {
        self.resolve_member_shape(doc, member, word, prefer_method, allow_associated, is_path)
      }),
      _ => None,
    }
  }

  /// The method named `word` on `decl`'s type: searched in the
  /// declaring module first, then the current document (methods may
  /// be declared beside their use for a same-module type). Dot
  /// members require `self`; `Type::` paths also allow associated
  /// functions.
  fn method_target(
    &self,
    doc: &Document,
    decl: &TypeDecl<'_>,
    word: &str,
    allow_associated: bool,
  ) -> Option<MemberTarget> {
    let mut scan: Vec<&Document> = vec![decl.doc];
    if decl.doc.path != doc.path {
      scan.push(doc);
    }
    for scanned in scan {
      let with = togi_hir::module_item_tree_with_source_map(&self.db, scanned.file);
      for (item, item_map) in with.tree.items.iter().zip(&with.source_map.items) {
        if let Item::Function(fn_item) = item
          && fn_item.name == word
          && fn_item
            .receiver
            .as_ref()
            .is_some_and(|receiver| receiver.base_name() == decl.name)
          && (allow_associated || fn_item.has_self())
          && let Some(hover) = self.top_level_hover(scanned, item)
        {
          return Some(MemberTarget {
            uri: scanned.uri.clone(),
            text: scanned.text.clone(),
            range: item_map.name,
            hover,
            is_method: true,
          });
        }
      }
    }
    None
  }

  /// The struct field `word` of `decl`, with its type substituted
  /// by the receiver application's arguments.
  fn field_target(
    &self,
    decl: &TypeDecl<'_>,
    word: &str,
    args: &[togi_types::Type],
  ) -> Option<MemberTarget> {
    let Item::Struct(struct_item) = &decl.item else {
      return None;
    };
    let index = struct_item
      .fields
      .iter()
      .position(|field| field.name.as_deref() == Some(word))?;
    let fields = togi_types::struct_fields(&self.db, self.package, decl.doc.file, struct_item.id);
    let declared_ty = &fields.fields.get(index)?.ty;
    let ty = crate::completion::substituted_type_display(declared_ty, &fields.generic_params, args);
    let with = togi_hir::module_item_tree_with_source_map(&self.db, decl.doc.file);
    let range = with
      .tree
      .items
      .iter()
      .zip(&with.source_map.items)
      .find_map(|(item, item_map)| {
        (item.id() == struct_item.id)
          .then(|| {
            item_map
              .field_ranges
              .first()
              .and_then(|ranges| ranges.get(index).copied())
          })
          .flatten()
      });
    Some(MemberTarget {
      uri: decl.doc.uri.clone(),
      text: decl.doc.text.clone(),
      range,
      hover: format!("{word}: {ty}"),
      is_method: false,
    })
  }

  /// The enum variant `word` of `decl`, for a `Type::Variant` path.
  fn variant_target(&self, decl: &TypeDecl<'_>, word: &str) -> Option<MemberTarget> {
    let Item::Enum(enum_item) = &decl.item else {
      return None;
    };
    let index = enum_item
      .variants
      .iter()
      .position(|variant| variant.name == word)?;
    let variants = togi_types::enum_variants(&self.db, self.package, decl.doc.file, enum_item.id);
    let variant = variants.variants.get(index)?;
    let hover = if variant.fields.is_empty() {
      word.to_owned()
    } else {
      let parts: Vec<String> = variant
        .fields
        .iter()
        .map(|field| {
          field.name.as_ref().map_or_else(
            || format!("{}", field.ty),
            |name| format!("{name}: {}", field.ty),
          )
        })
        .collect();
      if variant.fields.iter().all(|field| field.name.is_some()) {
        format!("{word} {{ {} }}", parts.join(", "))
      } else {
        format!("{word}({})", parts.join(", "))
      }
    };
    let with = togi_hir::module_item_tree_with_source_map(&self.db, decl.doc.file);
    let range = with
      .tree
      .items
      .iter()
      .zip(&with.source_map.items)
      .find_map(|(item, item_map)| {
        (item.id() == enum_item.id)
          .then(|| item_map.variant_ranges.get(index).copied())
          .flatten()
      });
    Some(MemberTarget {
      uri: decl.doc.uri.clone(),
      text: decl.doc.text.clone(),
      range,
      hover,
      is_method: false,
    })
  }

  fn function_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::Function(fn_item) = item else {
      return None;
    };
    let sig = togi_types::item_signature(&self.db, self.package, doc.file, fn_item.id);
    let inferred = togi_types::infer_body(&self.db, self.package, doc.file, fn_item.id);
    let params: Vec<String> = sig
      .params
      .iter()
      .enumerate()
      .map(|(index, param)| {
        // `self` is named by the receiver, never annotated on a method.
        if sig.has_self && index == 0 {
          return if param.mutable {
            "mut self".to_owned()
          } else {
            "self".to_owned()
          };
        }
        let display = param.pattern_text.as_deref().unwrap_or(&param.name);
        let ty = param
          .ty
          .clone()
          .or_else(|| inferred.param_types.get(index).cloned());
        ty.map_or_else(|| display.to_owned(), |ty| format!("{display}: {ty}"))
      })
      .collect();
    let ret = sig
      .return_type
      .clone()
      .or_else(|| inferred.return_type.clone())
      .unwrap_or_else(togi_types::Type::unknown);
    let generics = generic_params_render(&sig.generic_params, &sig.generic_bounds);
    let display = sig.receiver_type_name.as_ref().map_or_else(
      || fn_item.name.clone(),
      |receiver| {
        format!(
          "{}{}::{}",
          receiver,
          self.receiver_args_render(doc, fn_item, sig),
          fn_item.name
        )
      },
    );
    let row = sig
      .clone()
      .effects
      .or_else(|| inferred.effect_row.clone())
      .unwrap_or_default();
    let row_text = if row.is_empty() {
      String::new()
    } else {
      format!(" with {}", row.display())
    };
    Some(format!(
      "fn {display}{generics}({}) -> {ret}{row_text}",
      params.join(", ")
    ))
  }

  /// The receiver's written type arguments for `function_hover`:
  /// `Bag<T: Inspect>` for `fn Bag<T: Inspect>::describe(…)`,
  /// `<Int>` for a specialized receiver, and the declaring type's
  /// parameters (with merged bounds) when none were written.
  fn receiver_args_render(
    &self,
    doc: &Document,
    fn_item: &togi_hir::FnItem,
    sig: &togi_types::FnSignature,
  ) -> String {
    let Some(receiver) = &fn_item.receiver else {
      return String::new();
    };
    if receiver.args.is_empty() {
      return generic_params_render(&sig.type_generic_params, &sig.type_generic_bounds);
    }
    let tree = togi_hir::module_item_tree(&self.db, doc.file);
    let parts: Vec<String> = receiver
      .args
      .iter()
      .enumerate()
      .map(|(index, arg)| {
        let rendered = hir_type_render(tree, *arg, 0);
        let bounds = receiver
          .arg_bounds
          .get(index)
          .map_or_else(String::new, |bounds| bounds_render(bounds));
        if bounds.is_empty() {
          rendered
        } else {
          format!("{rendered}: {bounds}")
        }
      })
      .collect();
    format!("<{}>", parts.join(", "))
  }

  fn struct_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::Struct(struct_item) = item else {
      return None;
    };
    let fields = togi_types::struct_fields(&self.db, self.package, doc.file, struct_item.id);
    let generics = generic_params_render(&struct_item.generic_params, &struct_item.generic_bounds);
    let parts: Vec<String> = fields
      .fields
      .iter()
      .map(|field| {
        field.name.as_ref().map_or_else(
          || format!("{}", field.ty),
          |name| format!("{name}: {}", field.ty),
        )
      })
      .collect();
    // Named-field (and empty) structs use braces in togi syntax; only
    // a single unnamed newtype field keeps parentheses.
    let named = fields.fields.iter().all(|field| field.name.is_some());
    if named {
      if parts.is_empty() {
        Some(format!("struct {}{} {{}}", struct_item.name, generics))
      } else {
        Some(format!(
          "struct {}{} {{ {} }}",
          struct_item.name,
          generics,
          parts.join(", ")
        ))
      }
    } else {
      Some(format!(
        "struct {}{}({})",
        struct_item.name,
        generics,
        parts.join(", ")
      ))
    }
  }

  fn enum_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::Enum(enum_item) = item else {
      return None;
    };
    let variants = togi_types::enum_variants(&self.db, self.package, doc.file, enum_item.id);
    let generics = generic_params_render(&enum_item.generic_params, &enum_item.generic_bounds);
    let mut out = format!("enum {}{} {{", enum_item.name, generics);
    for variant in &variants.variants {
      out.push('\n');
      if variant.fields.is_empty() {
        let _ = write!(out, "  {},", variant.name);
      } else {
        let parts: Vec<String> = variant
          .fields
          .iter()
          .map(|field| {
            field.name.as_ref().map_or_else(
              || format!("{}", field.ty),
              |name| format!("{name}: {}", field.ty),
            )
          })
          .collect();
        // Named-field variants use braces, unnamed-field variants
        // keep parentheses (mirroring structs).
        if variant.fields.iter().all(|field| field.name.is_some()) {
          let _ = write!(out, "  {} {{ {} }},", variant.name, parts.join(", "));
        } else {
          let _ = write!(out, "  {}({}),", variant.name, parts.join(", "));
        }
      }
    }
    out.push_str("\n}");
    Some(out)
  }

  fn type_alias_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::TypeAlias(alias_item) = item else {
      return None;
    };
    let target = togi_types::type_alias_target(&self.db, self.package, doc.file, alias_item.id);
    let ty = target.ty.unwrap_or_else(togi_types::Type::unknown);
    Some(format!("type {} = {ty}", alias_item.name))
  }

  fn effect_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::Effect(effect_item) = item else {
      return None;
    };
    let decl = togi_types::effect_decl(&self.db, self.package, doc.file, effect_item.id);
    let mut out = format!("effect {} {{", effect_item.name);
    for operation in &decl.operations {
      let kind = if operation.ctl { "ctl" } else { "fn" };
      let params: Vec<String> = operation.params.iter().map(ToString::to_string).collect();
      let _ = write!(
        out,
        "\n  {kind} {}({}) -> {}",
        operation.name,
        params.join(", "),
        operation.ret
      );
    }
    out.push_str("\n}");
    Some(out)
  }

  fn effect_alias_hover(_doc: &Document, item: &Item) -> Option<String> {
    let Item::EffectAlias(alias_item) = item else {
      return None;
    };
    let text = alias_item
      .effects
      .iter()
      .map(|term| term.name.clone())
      .collect::<Vec<_>>()
      .join(" + ");
    Some(format!("effect {} = {text}", alias_item.name))
  }
}

/// `<T: Eq + Ord, U>` for a parameter list with its parallel bounds,
/// or empty when there are no parameters.
fn generic_params_render(params: &[String], bounds: &[Vec<BuiltinBound>]) -> String {
  if params.is_empty() {
    return String::new();
  }
  let parts: Vec<String> = params
    .iter()
    .enumerate()
    .map(|(index, param)| {
      let bound_text = bounds
        .get(index)
        .map_or_else(String::new, |declared| bounds_render(declared));
      if bound_text.is_empty() {
        param.clone()
      } else {
        format!("{param}: {bound_text}")
      }
    })
    .collect();
  format!("<{}>", parts.join(", "))
}

fn bounds_render(bounds: &[BuiltinBound]) -> String {
  bounds
    .iter()
    .map(|bound| bound.as_str())
    .collect::<Vec<_>>()
    .join(" + ")
}

/// A lowered signature type as written (`Bag<Int>`, `(Int, String)`,
/// …), for receiver rendering in `function_hover`.
fn hir_type_render(tree: &ModuleItemTree, ty: TypeId, depth: usize) -> String {
  if depth > 32 {
    return "Unknown".to_owned();
  }
  let inner = |id: TypeId| hir_type_render(tree, id, depth + 1);
  match tree.ty(ty) {
    togi_hir::Type::Reference { names, args } => {
      let base = names.join("::");
      if args.is_empty() {
        base
      } else {
        let parts: Vec<String> = args.iter().map(|arg| inner(*arg)).collect();
        format!("{base}<{}>", parts.join(", "))
      }
    },
    togi_hir::Type::Tuple(elems) => {
      let parts: Vec<String> = elems.iter().map(|elem| inner(*elem)).collect();
      format!("({})", parts.join(", "))
    },
    togi_hir::Type::Record(fields) => {
      let parts: Vec<String> = fields
        .iter()
        .map(|field| {
          field.name.as_ref().map_or_else(
            || inner(field.ty),
            |name| format!("{name}: {}", inner(field.ty)),
          )
        })
        .collect();
      format!("{{ {} }}", parts.join(", "))
    },
    togi_hir::Type::Literal(text) => text.clone(),
    togi_hir::Type::Function { params, ret, .. } => {
      let params: Vec<String> = params.iter().map(|param| inner(*param)).collect();
      let ret = ret.map_or_else(|| "()".to_owned(), inner);
      format!("fn({}) -> {ret}", params.join(", "))
    },
    togi_hir::Type::Union(members) => members
      .iter()
      .map(|member| inner(*member))
      .collect::<Vec<_>>()
      .join(" | "),
    togi_hir::Type::Refined(inner_ty) => inner(*inner_ty),
    togi_hir::Type::Unsupported { .. } => "Unknown".to_owned(),
  }
}

#[cfg(test)]
mod tests {
  use crate::{json::Json, server::Server};

  #[test]
  fn repeated_hover_on_an_import_reuses_the_cached_jsdoc_lookup() {
    // Regression: every hover rebuilt a full tsrs program for the
    // imported name's JSDoc. The second hover on the same import
    // must come from the session cache (counted via the
    // `jsdoc_builds` test seam, not wall-clock), `None` results
    // cache too, and editing the `.d.ts` (length changes) must
    // invalidate and rebuild.
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-jsdoc-cache-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, text).expect("write fixture");
    };
    write(
      "node_modules/libpkg/package.json",
      "{\"name\":\"libpkg\",\"type\":\"module\",\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}",
    );
    write(
      "node_modules/libpkg/index.d.ts",
      "/** Adds two numbers. */\nexport declare function add(a: number, b: number): number;\n\
       export declare function undocumented(x: number): number;\n",
    );
    write(
      "node_modules/libpkg/index.js",
      "export function add(a, b) { return a + b }\n",
    );
    let source = "import { add, undocumented } from 'libpkg'\n\
                  export fn f() -> Int with Js {\n  add(1, 2)\n}\n";
    let uri = format!("file://{}/src/m.tg", root.display());

    let mut server = Server::new();
    server.open_document(uri, source.to_owned());
    let doc = server.docs.values().next().expect("open document");

    let first = server.imported_jsdoc(doc, "add").expect("JSDoc resolves");
    assert!(first.contains("Adds two numbers"), "{first}");
    assert_eq!(server.jsdoc_builds.get(), 1, "first hover builds once");
    let second = server.imported_jsdoc(doc, "add").expect("JSDoc resolves");
    assert_eq!(second, first);
    assert_eq!(server.jsdoc_builds.get(), 1, "second hover hits the cache");

    // A `None` (no JSDoc on the export) is a result and caches too.
    assert_eq!(server.imported_jsdoc(doc, "undocumented"), None);
    assert_eq!(server.jsdoc_builds.get(), 2);
    assert_eq!(server.imported_jsdoc(doc, "undocumented"), None);
    assert_eq!(
      server.jsdoc_builds.get(),
      2,
      "the None must come from cache"
    );

    // Editing the declaration file changes its length stamp: the
    // next hover rebuilds and sees the new comment.
    let dts = root.join("node_modules/libpkg/index.d.ts");
    let edited = std::fs::read_to_string(&dts)
      .expect("fixture readable")
      .replace("Adds two numbers.", "Adds two numbers, edited edition.");
    std::fs::write(&dts, edited).expect("rewrite fixture");
    let third = server.imported_jsdoc(doc, "add").expect("JSDoc resolves");
    assert!(third.contains("edited edition"), "{third}");
    assert_eq!(server.jsdoc_builds.get(), 3, "a changed .d.ts rebuilds");

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn jsdoc_attaches_only_to_the_import_binding_and_its_uses() {
    // Regression: JSDoc attached to any same-named identifier —
    // hovering a struct field, member selector or object key
    // named like a JS import returned that import's `.d.ts` JSDoc
    // plus a fabricated `add: Extern`. Only the import binding
    // itself and name expressions resolving to it may carry the
    // JSDoc; locals never do.
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-jsdoc-binding-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, text).expect("write fixture");
    };
    write(
      "node_modules/libpkg/package.json",
      "{\"name\":\"libpkg\",\"type\":\"module\",\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}",
    );
    write(
      "node_modules/libpkg/index.d.ts",
      "/** Adds two numbers. */\nexport declare function add(a: number, b: number): number;\n",
    );
    write(
      "node_modules/libpkg/index.js",
      "export function add(a, b) { return a + b }\n",
    );
    let source = "import { add } from 'libpkg'\n\
                  struct S { add: Int }\n\
                  fn paramUser(add: Int) -> Int = add\n\
                  fn letUser() -> Int {\n  \
                    let add = 3\n  \
                    add\n\
                  }\n\
                  export fn f(p: S) -> Int with Js {\n  \
                    let rec = { add: 1 }\n  \
                    p.add + rec.add + add(1, 2)\n\
                  }\n";
    let uri = format!("file://{}/src/m.tg", root.display());

    let mut server = Server::new();
    server.open_document(uri, source.to_owned());
    let doc = server.docs.values().next().expect("open document");
    let at = |needle: &str, delta: usize| source.find(needle).expect("fixture needle") + delta;
    let hover = |offset: usize| server.hover_text(doc, "add", offset);

    // The import binding itself and a call-site use carry the JSDoc.
    for (label, offset) in [
      ("import binding", at("{ add }", 2)),
      ("call site", at("add(1, 2)", 1)),
    ] {
      let got = hover(offset).unwrap_or_else(|| panic!("{label} hover missing"));
      assert!(got.contains("Adds two numbers"), "{label}: {got}");
      assert!(got.contains("add: Extern"), "{label}: {got}");
    }

    // A struct field declaration and an object key named `add` are
    // unrelated identifiers: no hover at all, and never the
    // import's JSDoc. Member selectors show their own field type
    // (`add: Int` on `S` / the record), still never the JSDoc.
    for (label, offset) in [
      ("struct field", at("{ add: Int }", 2)),
      ("object key", at("{ add: 1 }", 2)),
    ] {
      let got = hover(offset);
      assert!(got.is_none(), "{label} must stay clean, got {got:?}");
    }
    for (label, offset) in [
      ("member selector", at("p.add", 3)),
      ("record member selector", at("rec.add", 5)),
    ] {
      let got = hover(offset).unwrap_or_else(|| panic!("{label} hover missing"));
      assert!(got.contains("add: Int"), "{label}: {got}");
      assert!(
        !got.contains("Adds two numbers"),
        "{label} must not carry JSDoc: {got}"
      );
    }

    // Locals named `add` (parameter and `let`, at declaration and
    // use) show their own type and never the import's JSDoc.
    for (label, offset, expected) in [
      ("parameter declaration", at("paramUser(add", 10), "add: Int"),
      ("parameter use", at("= add\n", 3), "add: Int"),
      ("let declaration", at("let add = 3", 5), "let add: Int"),
      ("let use", at("add\n}", 1), "let add: Int"),
    ] {
      let got = hover(offset).unwrap_or_else(|| panic!("{label} hover missing"));
      assert!(got.contains(expected), "{label}: {got}");
      assert!(!got.contains("Adds two numbers"), "{label}: {got}");
    }

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn jsdoc_skips_closure_param_and_local_fn_shadows_of_an_import() {
    // Regression: `expr.is_some()` proved only that *some* name
    // expression sat at the cursor, not that it resolved to the
    // import. A closure parameter or a block-local `fn` shadowing
    // the import name still carried the import's `.d.ts` JSDoc.
    // JSDoc may attach only when the name expression actually
    // resolves to the import binding (scope-aware lookup).
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-jsdoc-shadow-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, text).expect("write fixture");
    };
    write(
      "node_modules/libpkg/package.json",
      "{\"name\":\"libpkg\",\"type\":\"module\",\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}",
    );
    write(
      "node_modules/libpkg/index.d.ts",
      "/** Adds two numbers. */\nexport declare function add(a: number, b: number): number;\n",
    );
    write(
      "node_modules/libpkg/index.js",
      "export function add(a, b) { return a + b }\n",
    );
    let source = "import { add } from 'libpkg'\n\
                  export fn f() -> Int {\n  \
                    let g = (add: Int) => add + 1\n  \
                    g(2)\n\
                  }\n\
                  export fn h() -> Int {\n  \
                    fn add(x: Int) -> Int = x + 1\n  \
                    add(2)\n\
                  }\n\
                  export fn genuine() -> Int with Js {\n  \
                    add(1, 2)\n\
                  }\n";
    let uri = format!("file://{}/src/m.tg", root.display());

    let mut server = Server::new();
    server.open_document(uri, source.to_owned());
    let doc = server.docs.values().next().expect("open document");
    let at = |needle: &str, delta: usize| source.find(needle).expect("fixture needle") + delta;
    let hover = |offset: usize| server.hover_text(doc, "add", offset);

    // The closure-parameter shadow shows its own type, never the
    // import's JSDoc.
    let shadowed = hover(at("add + 1", 1)).expect("closure shadow hover");
    assert!(shadowed.contains("add: Int"), "closure shadow: {shadowed}");
    assert!(
      !shadowed.contains("Adds two numbers"),
      "closure shadow: {shadowed}"
    );

    // The block-local `fn add` call likewise stays clean.
    let local = hover(at("add(2)", 1));
    assert!(
      local
        .as_deref()
        .is_none_or(|got| !got.contains("Adds two numbers")),
      "local-fn shadow must stay clean, got {local:?}"
    );

    // A genuine use of the import still carries the JSDoc.
    let genuine = hover(at("add(1, 2)", 1)).expect("genuine import hover");
    assert!(genuine.contains("Adds two numbers"), "genuine: {genuine}");

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn jsdoc_skips_module_let_and_ensures_result_shadows_of_an_import() {
    // Regression: the shadow walk seeded only the body it was
    // searching. A module-level `let add = 3` shadows the imported
    // `add` in every `fn` body (a function body sees all top-level
    // `let`s, wherever the `let` sits), and the synthetic `result`
    // binder shadows an imported `result` inside `#[ensures(...)]`
    // — yet uses in those scopes still carried the import's JSDoc.
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-jsdoc-module-shadow-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, text).expect("write fixture");
    };
    write(
      "node_modules/libpkg/package.json",
      "{\"name\":\"libpkg\",\"type\":\"module\",\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}",
    );
    write(
      "node_modules/libpkg/index.d.ts",
      "/** Adds two numbers. */\nexport declare function add(a: number, b: number): number;\n\
       /** The imported result value. */\nexport declare const result: number;\n",
    );
    write(
      "node_modules/libpkg/index.js",
      "export function add(a, b) { return a + b }\nexport const result = 0\n",
    );
    // `user` precedes the module-level `let add` on purpose: a `fn`
    // body sees every top-level `let` regardless of order.
    let source = "import { add, result } from 'libpkg'\n\
                  export fn user() -> Int {\n  \
                    add + 1\n\
                  }\n\
                  let add = 3\n\
                  let doubled = add + add\n\
                  #[ensures(result > 0)]\n\
                  export fn positive(x: Int) -> Int = x + 1\n\
                  export fn genuine() -> Int with Js = result\n";
    let uri = format!("file://{}/src/m.tg", root.display());

    let mut server = Server::new();
    server.open_document(uri, source.to_owned());
    let doc = server.docs.values().next().expect("open document");
    let at = |needle: &str, delta: usize| source.find(needle).expect("fixture needle") + delta;

    // Inside `user`, `add` resolves to the module-level `let`, not
    // the import: its own type shows, never the import's JSDoc.
    let module_let = server.hover_text(doc, "add", at("add + 1", 1));
    assert!(
      module_let
        .as_deref()
        .is_some_and(|got| got.contains("add: Int") && !got.contains("Adds two numbers")),
      "module-let shadow must stay clean, got {module_let:?}"
    );

    // A later top-level statement also sees the earlier `let add`.
    let later_top = server.hover_text(doc, "add", at("let doubled = add", 15));
    assert!(
      later_top
        .as_deref()
        .is_none_or(|got| !got.contains("Adds two numbers")),
      "later top-level use must stay clean, got {later_top:?}"
    );

    // `result` in `#[ensures(...)]` is the synthetic return-value
    // binder, not the imported `result`.
    let ensures = server.hover_text(doc, "result", at("ensures(result", 9));
    assert!(
      ensures
        .as_deref()
        .is_none_or(|got| !got.contains("The imported result value")),
      "ensures result must stay clean, got {ensures:?}"
    );

    // A genuine use of the imported `result` in a body still
    // carries its JSDoc.
    let genuine = server
      .hover_text(doc, "result", at("= result\n", 3))
      .expect("genuine import hover");
    assert!(
      genuine.contains("The imported result value"),
      "genuine: {genuine}"
    );

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  #[allow(
    clippy::too_many_lines,
    reason = "one regression scenario, asserted step by step"
  )]
  fn method_member_hover_definition_and_references_resolve_to_the_method() {
    // Regression: hovering/jumping on `describe` in `b.describe()`
    // (and `Bag::describe(b)`) must land on the method declaration
    // `fn Bag<T: Inspect>::describe(self) -> String`, never on
    // `struct Bag`; a field access resolves to the field.
    let source = "struct Bag<T> { item: T }\n\
                  struct UserId(String)\n\
                  struct Empty {}\n\
                  struct Pair<A: Eq + Ord, B: Hash> { first: A, second: B }\n\
                  enum Shape { Named { x: Int }, Tup(Int), Unit }\n\
                  fn Bag<T: Inspect>::describe(self) -> String = 'x'\n\
                  fn Bag<T>::empty() -> Bag<T> = Bag { item: fake }\n\
                  fn useBag(b: Bag<UserId>) -> String = b.describe()\n\
                  fn useField(b: Bag<UserId>) -> UserId = b.item\n\
                  fn useAssoc(b: Bag<UserId>) -> String = Bag::describe(b)\n";
    let mut server = Server::new();
    let uri = "file:///tmp/sumu-lsp-method-test/main.tg".to_owned();
    server.open_document(uri.clone(), source.to_owned());
    let doc = server.docs.values().next().expect("open document");
    let at = |needle: &str, delta: usize| source.find(needle).expect("fixture needle") + delta;
    let range_of = |needle: &str, delta: usize, len: usize| {
      let start = u32::try_from(at(needle, delta)).expect("offset fits");
      togi_syntax::TextRange::new(
        togi_syntax::TextSize::from(start),
        togi_syntax::TextSize::from(start + u32::try_from(len).expect("len fits")),
      )
    };

    let expected_hover = "fn Bag<T: Inspect>::describe(self) -> String";
    let method_range = range_of("::describe(self)", 2, "describe".len());
    for (label, offset) in [
      ("dot call", at("b.describe()", 3)),
      ("associated path", at("Bag::describe(b)", 6)),
    ] {
      let got = server
        .hover_text(doc, "describe", offset)
        .unwrap_or_else(|| panic!("{label} hover missing"));
      assert_eq!(got, expected_hover, "{label}");
      assert_eq!(
        server.definition_range(doc, "describe", offset),
        Some(method_range),
        "{label} definition must be the method name token"
      );
    }

    // Field access: substituted field type, definition at the field.
    let field_range = range_of("{ item: T }", 2, "item".len());
    let field_offset = at("b.item", 3);
    assert_eq!(
      server.hover_text(doc, "item", field_offset).as_deref(),
      Some("item: UserId")
    );
    assert_eq!(
      server.definition_range(doc, "item", field_offset),
      Some(field_range)
    );

    // Struct/enum hover formatting follows togi syntax.
    for (word, offset, expected) in [
      ("Bag", at("struct Bag", 8), "struct Bag<T> { item: T }"),
      ("UserId", at("struct UserId", 8), "struct UserId(String)"),
      ("Empty", at("struct Empty", 8), "struct Empty {}"),
      (
        "Pair",
        at("struct Pair", 8),
        "struct Pair<A: Eq + Ord, B: Hash> { first: A, second: B }",
      ),
    ] {
      let got = server
        .hover_text(doc, word, offset)
        .unwrap_or_else(|| panic!("{word} hover missing"));
      assert_eq!(got, expected, "{word}");
    }
    let shape_hover = server
      .hover_text(doc, "Shape", at("enum Shape", 6))
      .expect("enum hover");
    assert!(shape_hover.contains("Named { x: Int }"), "{shape_hover}");
    assert!(shape_hover.contains("Tup(Int)"), "{shape_hover}");
    assert!(shape_hover.contains("Unit,"), "{shape_hover}");

    // References on the method call: declaration + both call forms.
    let (line, ch) = crate::position::offset_to_position(
      &doc.text,
      u32::try_from(at("b.describe()", 3)).expect("offset fits"),
    );
    let pos = crate::json::object(vec![
      ("line", Json::Number(i64::from(line).into())),
      ("character", Json::Number(i64::from(ch).into())),
    ]);
    let params = crate::json::object(vec![
      (
        "textDocument",
        crate::json::object(vec![("uri", Json::String(uri.clone()))]),
      ),
      ("position", pos.clone()),
      (
        "context",
        crate::json::object(vec![("includeDeclaration", Json::Bool(true))]),
      ),
    ]);
    let references = server.references(&params);
    let references_text = serde_json::to_string(&references).expect("references serialize");
    assert_eq!(
      references_text
        .matches(&format!("\"uri\":\"{uri}\""))
        .count(),
      3,
      "{references_text}"
    );
    let definition_params = crate::json::object(vec![
      (
        "textDocument",
        crate::json::object(vec![("uri", Json::String(uri))]),
      ),
      ("position", pos),
    ]);
    let definition = server.definition(&definition_params);
    let definition_text = serde_json::to_string(&definition).expect("definition serialize");
    let (def_line, def_ch) =
      crate::position::offset_to_position(source, u32::from(method_range.start()));
    assert!(
      definition_text.contains(&format!(
        "\"start\":{{\"line\":{def_line},\"character\":{def_ch}}}"
      )),
      "{definition_text}"
    );
  }

  #[test]
  #[allow(
    clippy::too_many_lines,
    reason = "one cross-file regression scenario, asserted step by step"
  )]
  fn imported_method_member_hover_and_definition_land_in_the_defining_module() {
    // Cross-file form of the regression above: `Bag` (and its
    // method) live in `lib.tg`; hover/definition in `main.tg` must
    // resolve to the method declaration there, not to `struct Bag`
    // in `lib.tg` and not to nothing.
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-imported-method-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("fixture root");
    let lib = "export struct Bag<T> { item: T }\n\
               export fn Bag<T: Inspect>::describe(self) -> String = 'x'\n\
               export fn Bag<T>::empty() -> Bag<T> = Bag { item: fake }\n";
    let main = "import { Bag } from './lib.tg'\n\
                struct UserId(String)\n\
                fn useBag(b: Bag<UserId>) -> String = b.describe()\n\
                fn useField(b: Bag<UserId>) -> UserId = b.item\n\
                fn useAssoc(b: Bag<UserId>) -> String = Bag::describe(b)\n\
                fn useBag2(b: Bag<UserId>) {\n  b.\n}\n";
    std::fs::write(root.join("lib.tg"), lib).expect("write lib");
    std::fs::write(root.join("main.tg"), main).expect("write main");

    let mut server = Server::new();
    server.set_workspace_roots(vec![root.clone()]);
    let uri = format!("file://{}/main.tg", root.display());
    let lib_uri = format!("file://{}/lib.tg", root.display());
    server.open_document(uri.clone(), main.to_owned());
    let doc = server.docs.get(&uri).expect("open main");
    let at = |needle: &str, delta: usize| main.find(needle).expect("fixture needle") + delta;

    for (label, offset) in [
      ("dot call", at("b.describe()", 3)),
      ("associated path", at("Bag::describe(b)", 6)),
    ] {
      let got = server
        .hover_text(doc, "describe", offset)
        .unwrap_or_else(|| panic!("{label} hover missing"));
      assert_eq!(
        got, "fn Bag<T: Inspect>::describe(self) -> String",
        "{label}"
      );
      let (line, ch) =
        crate::position::offset_to_position(&doc.text, u32::try_from(offset).expect("offset fits"));
      let params = crate::json::object(vec![
        (
          "textDocument",
          crate::json::object(vec![("uri", Json::String(uri.clone()))]),
        ),
        (
          "position",
          crate::json::object(vec![
            ("line", Json::Number(i64::from(line).into())),
            ("character", Json::Number(i64::from(ch).into())),
          ]),
        ),
      ]);
      let definition = server.definition(&params);
      let text = serde_json::to_string(&definition).expect("definition serialize");
      let method_at = lib.find("::describe(self)").expect("lib method") + 2;
      let (def_line, def_ch) =
        crate::position::offset_to_position(lib, u32::try_from(method_at).expect("offset fits"));
      assert!(
        text.contains(&format!("\"uri\":\"{lib_uri}\"")),
        "{label}: {text}"
      );
      assert!(
        text.contains(&format!(
          "\"start\":{{\"line\":{def_line},\"character\":{def_ch}}}"
        )),
        "{label}: {text} (method token at {def_line}:{def_ch})"
      );
    }

    // Imported field access resolves to the field in `lib.tg`.
    assert_eq!(
      server.hover_text(doc, "item", at("b.item", 3)).as_deref(),
      Some("item: UserId")
    );

    // Dot completion on the imported generic receiver: the field
    // (kind 5, substituted detail) and the method under its plain
    // name (kind 2), never the associated-only `empty` / `Bag::…`.
    let offset = at("  b.", 4);
    let items = server.completion_items(doc, offset);
    let entry = |label: &str| {
      items
        .iter()
        .find(|item| item.get("label").and_then(|value| value.as_str()) == Some(label))
    };
    let field = entry("item").expect("field completes");
    assert_eq!(
      field.get("kind").and_then(Json::as_i64),
      Some(5),
      "{field:?}"
    );
    assert_eq!(
      field.get("detail").and_then(|value| value.as_str()),
      Some("UserId"),
      "{field:?}"
    );
    let method = entry("describe").expect("method completes");
    assert_eq!(
      method.get("kind").and_then(Json::as_i64),
      Some(2),
      "{method:?}"
    );
    assert!(
      entry("empty").is_none(),
      "associated-only must not complete: {items:?}"
    );
    assert!(
      entry("Bag::describe").is_none(),
      "no Type:: prefix in dot completion: {items:?}"
    );

    let _ = std::fs::remove_dir_all(&root);
  }
}
