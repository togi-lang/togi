//! Completion for `sumu_lsp`.

use togi_hir::{Item, ItemId};
use togi_syntax::{TextRange, TextSize};
use togi_types::{Type, TypeData};

use super::{
  server::{Document, Server},
  util::{item_name, path_suffix, symbol_name_kind},
};
use crate::json::{Json, object};

impl Server {
  /// `textDocument/completion`: real completions for the document at
  /// the cursor — member access after `.`, variants/associated items
  /// after `::`, otherwise top-level items, in-scope locals, import
  /// bindings and keywords, filtered by the identifier prefix.
  pub fn completion(&self, params: &Json) -> Json {
    let Some((doc, offset)) = self.cursor_doc(params) else {
      return Json::Null;
    };
    Json::Array(self.completion_items(doc, offset))
  }

  pub fn completion_items(&self, doc: &Document, offset: usize) -> Vec<Json> {
    let offset = offset.min(doc.text.len());
    let mut prefix_start = offset;
    while prefix_start > 0 {
      let ch = doc.text[.. prefix_start]
        .chars()
        .next_back()
        .unwrap_or('\0');
      if ch.is_alphanumeric() || ch == '_' {
        prefix_start -= ch.len_utf8();
      } else {
        break;
      }
    }
    let prefix = &doc.text[prefix_start .. offset];
    let before = &doc.text[.. prefix_start];
    // With an empty prefix, a cursor just past a single line break
    // after `.`/`::` (`b.\n`) still completes the member context;
    // a typed identifier on a fresh line never inherits the
    // previous line's context.
    let collapsed;
    let before = if prefix.is_empty() {
      let trimmed = before.trim_end_matches([' ', '\t', '\r']);
      match trimmed.strip_suffix('\n') {
        Some(head) if !head.trim_end_matches([' ', '\t', '\r']).ends_with('\n') => {
          collapsed = head.trim_end_matches([' ', '\t', '\r']).to_owned();
          &collapsed
        },
        _ => before,
      }
    } else {
      before
    };
    let mut items: Vec<(String, i64, Option<String>)> = Vec::new();
    if let Some(type_name) = path_suffix(before, "::") {
      self.completion_after_colons(doc, &type_name, prefix, &mut items);
    } else if let Some(receiver) = path_suffix(before, ".") {
      self.completion_after_dot(doc, &receiver, offset, prefix, &mut items);
    } else {
      self.completion_general(doc, offset, prefix, &mut items);
    }
    items
      .into_iter()
      .map(|(label, kind, detail)| {
        let mut fields = vec![
          ("label", Json::String(label)),
          ("kind", Json::Number(kind.into())),
        ];
        if let Some(detail) = detail {
          fields.push(("detail", Json::String(detail)));
        }
        object(fields)
      })
      .collect()
  }

  fn completion_after_colons(
    &self,
    doc: &Document,
    type_name: &str,
    prefix: &str,
    items: &mut Vec<(String, i64, Option<String>)>,
  ) {
    // The type may be declared in another indexed file (G6): find
    // its defining module (same file, an import, or any effective
    // document), then offer its variants, its declared methods
    // (defining module plus the current file), and only the helper
    // associated functions that actually exist for it. An unknown
    // type name stays permissive (the legacy helper list).
    let decl = self.type_decl(doc, type_name, None);
    // An effect's `Effect::` path selects its operations, not any
    // struct associated functions or derive helpers.
    if let Some(decl) = &decl
      && let Item::Effect(effect_item) = &decl.item
    {
      let effect_decl =
        togi_types::effect_decl(&self.db, self.package, decl.doc.file, effect_item.id);
      for operation in &effect_decl.operations {
        let keyword = if operation.ctl { "ctl" } else { "fn" };
        let params: Vec<String> = operation.params.iter().map(ToString::to_string).collect();
        let mut detail = format!(
          "{keyword} {}({}) -> {}",
          operation.name,
          params.join(", "),
          operation.ret
        );
        if !operation.effects.is_empty() {
          use std::fmt::Write as _;
          let _ = write!(detail, " with {}", operation.effects.display());
        }
        push_completion(items, prefix, &operation.name, 2, Some(detail));
      }
      return;
    }
    let effective_name = decl
      .as_ref()
      .map_or_else(|| type_name.to_owned(), |decl| decl.name.clone());
    let mut scan: Vec<&Document> = Vec::new();
    if let Some(decl_doc) = decl.as_ref().map(|decl| decl.doc) {
      scan.push(decl_doc);
    }
    if scan.iter().all(|scanned| scanned.path != doc.path) {
      scan.push(doc);
    }
    for scanned in &scan {
      let with = togi_hir::module_item_tree_with_source_map(&self.db, scanned.file);
      for item in &with.tree.items {
        if let Item::Function(fn_item) = item
          && fn_item
            .receiver
            .as_ref()
            .is_some_and(|r| r.base_name() == effective_name)
        {
          push_completion(items, prefix, &fn_item.name, 3, None);
        }
      }
    }
    if let Some(decl) = &decl {
      let derives = match &decl.item {
        Item::Struct(struct_item) => Some(struct_item.derives),
        Item::Enum(enum_item) => Some(enum_item.derives),
        _ => None,
      };
      if let Item::Enum(enum_item) = &decl.item {
        let variants =
          togi_types::enum_variants(&self.db, self.package, decl.doc.file, enum_item.id);
        for variant in &variants.variants {
          push_completion(items, prefix, &variant.name, 20, None);
        }
      }
      if let Some(derives) = derives {
        if derives.encode {
          push_completion(items, prefix, "encode", 3, None);
        }
        if derives.decode {
          push_completion(items, prefix, "decode", 3, None);
        }
        if derives.inspect {
          push_completion(items, prefix, "inspect", 3, None);
        }
      }
      // `new` is the built-in associated constructor of the core
      // collections (`Map::new()` / `Set::new()`), nothing else.
      if matches!(type_name, "Map" | "Set") {
        push_completion(items, prefix, "new", 3, None);
      }
    } else {
      for helper in ["decode", "encode", "inspect", "new"] {
        push_completion(items, prefix, helper, 3, None);
      }
    }
  }

  fn completion_after_dot(
    &self,
    doc: &Document,
    receiver: &str,
    offset: usize,
    prefix: &str,
    items: &mut Vec<(String, i64, Option<String>)>,
  ) {
    // Resolve the receiver through inference first (`let q = p`
    // carries `p`'s type), falling back to the textual annotation
    // scan; every candidate list below is then filtered by the
    // resolved shape. An unresolved, `Extern` or `Unknown`
    // receiver is permissive and keeps the whole blanket list.
    let shape = self.receiver_shape(doc, receiver, offset);
    match &shape {
      ReceiverShape::Record(fields) =>
        for (field_name, field_ty) in fields {
          push_completion(items, prefix, field_name, 5, Some(format!("{field_ty}")));
        },
      ReceiverShape::Nominal { name, module, args } => {
        if let Some(decl) = self.type_decl(doc, name, module.as_deref()) {
          if let Item::Struct(struct_item) = &decl.item {
            let fields =
              togi_types::struct_fields(&self.db, self.package, decl.doc.file, struct_item.id);
            for field in &fields.fields {
              if let Some(field_name) = &field.name {
                let ty = substituted_type_display(&field.ty, &fields.generic_params, args);
                push_completion(items, prefix, field_name, 5, Some(ty));
              }
            }
          }
          let mut scan: Vec<&Document> = vec![decl.doc];
          if decl.doc.path != doc.path {
            scan.push(doc);
          }
          for scanned in &scan {
            let with = togi_hir::module_item_tree_with_source_map(&self.db, scanned.file);
            for item in &with.tree.items {
              if let Item::Function(fn_item) = item
                && fn_item.has_self()
                && fn_item
                  .receiver
                  .as_ref()
                  .is_some_and(|r| r.base_name() == decl.name)
              {
                push_completion(items, prefix, &fn_item.name, 2, None);
              }
            }
          }
        }
      },
      _ => {},
    }
    for method in BLANKET_METHODS {
      if blanket_applies(method, &shape) {
        push_completion(items, prefix, method, 2, None);
      }
    }
  }

  /// The item whose source range contains `offset` in `doc`.
  fn containing_item_id(&self, doc: &Document, offset: usize) -> Option<ItemId> {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    with
      .source_map
      .items
      .iter()
      .zip(&with.tree.items)
      .filter(|(item_map, _)| {
        (u32::from(item_map.range.start()) as usize) <= offset
          && offset <= u32::from(item_map.range.end()) as usize
      })
      .map(|(_, item)| item.id())
      .next()
  }

  /// The declared struct/enum/effect `name` for a receiver or `Type::`
  /// context: in `module` when known (the nominal type's declaring
  /// path), else in the current document, else through an import
  /// of `name`, else in any effective (indexed) document.
  pub(crate) fn type_decl<'a>(
    &'a self,
    doc: &'a Document,
    name: &str,
    module: Option<&str>,
  ) -> Option<TypeDecl<'a>> {
    let in_doc = |candidate: &'a Document, sought: &str| {
      let with = togi_hir::module_item_tree_with_source_map(&self.db, candidate.file);
      with.tree.items.iter().find_map(|item| match item {
        Item::Struct(struct_item) if struct_item.name == sought => Some(item.clone()),
        Item::Enum(enum_item) if enum_item.name == sought => Some(item.clone()),
        Item::Effect(effect_item) if effect_item.name == sought => Some(item.clone()),
        _ => None,
      })
    };
    if let Some(module) = module
      && let Some(candidate) = self.doc_for_path(module)
      && let Some(item) = in_doc(candidate, name)
    {
      return Some(TypeDecl {
        doc: candidate,
        name: name.to_owned(),
        item,
      });
    }
    if let Some(item) = in_doc(doc, name) {
      return Some(TypeDecl {
        doc,
        name: name.to_owned(),
        item,
      });
    }
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      for binding in &import.bindings {
        if binding.local == name
          && let Some(canon) = self.import_canonical(doc, import, binding)
          && let Some(candidate) = self.doc_for_path(&canon.path)
          && let Some(item) = in_doc(candidate, &canon.name)
        {
          return Some(TypeDecl {
            doc: candidate,
            name: canon.name,
            item,
          });
        }
      }
    }
    for candidate in self.effective_documents() {
      if candidate.path == doc.path {
        continue;
      }
      if let Some(item) = in_doc(candidate, name) {
        return Some(TypeDecl {
          doc: candidate,
          name: name.to_owned(),
          item,
        });
      }
    }
    None
  }

  /// The receiver's shape at `offset`: its inferred type when a
  /// containing body binds it (parameter or `let`, annotated or
  /// inferred), else the type of the name expression itself, else
  /// the textual `receiver: Type` annotation nearby, else
  /// permissive. The `infer_body` query is salsa-cached per item
  /// and document version, so completion reuses the per-document
  /// analysis hover and diagnostics already computed — one cached
  /// query per request, no new scan of the workspace beyond the
  /// item-tree lookups [`Self::type_decl`] already does.
  pub(crate) fn receiver_shape(
    &self,
    doc: &Document,
    receiver: &str,
    offset: usize,
  ) -> ReceiverShape {
    if let Some(ty) = self.inferred_receiver_type(doc, receiver, offset) {
      return shape_of_type(&ty);
    }
    if let Some(type_name) = Self::textual_receiver_type_name(doc, receiver, offset) {
      return shape_of_name(&type_name, None);
    }
    if self.type_decl(doc, receiver, None).is_some() {
      return shape_of_name(receiver, None);
    }
    ReceiverShape::Permissive
  }

  /// The inferred type bound to `receiver` at `offset` in the
  /// containing item: the latest preceding parameter or pattern
  /// binding of that name (types from `infer_body`), else the type
  /// of the `receiver` name expression just before the dot.
  fn inferred_receiver_type(&self, doc: &Document, receiver: &str, offset: usize) -> Option<Type> {
    let item_id = self.containing_item_id(doc, offset)?;
    let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
    let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
    let mut best: Option<(usize, Type)> = None;
    let mut consider = |start: usize, ty: Type| {
      if start <= offset && best.as_ref().is_none_or(|(at, _)| start >= *at) {
        best = Some((start, ty));
      }
    };
    for (index, param) in body_with.body.params.iter().enumerate() {
      if param.name == receiver
        && !param.name.starts_with('$')
        && let Some(range) = body_with.source_map.param_ranges.get(index).copied()
        && let Some(ty) = inferred.param_types.get(index)
      {
        consider(u32::from(range.start()) as usize, ty.clone());
      }
    }
    for binding in &inferred.bindings {
      if binding.name == receiver
        && let Some(range) = body_with
          .source_map
          .pattern_ranges
          .get(binding.pattern.index())
          .copied()
      {
        consider(u32::from(range.start()) as usize, binding.ty.clone());
      }
    }
    if let Some((_, ty)) = best {
      return Some(ty);
    }
    // The receiver token itself: `p.` with the cursor after the
    // dot puts the name expression's end just before `offset`.
    let before = &doc.text[.. offset.min(doc.text.len())];
    let head = before.trim_end_matches([' ', '\t', '.']);
    let receiver_start = head.len().saturating_sub(receiver.len());
    if !head.ends_with(receiver) {
      return None;
    }
    inferred.expr_types.iter().find_map(|(expr_id, ty)| {
      let range = body_with.source_map.expr_range(*expr_id);
      (u32::from(range.start()) as usize == receiver_start
        && matches!(body_with.body.expr(*expr_id), togi_hir::Expr::Name(name) if name == receiver))
      .then(|| ty.clone())
    })
  }

  fn completion_general(
    &self,
    doc: &Document,
    offset: usize,
    prefix: &str,
    items: &mut Vec<(String, i64, Option<String>)>,
  ) {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for (label, detail) in self.locals_in_scope(doc, offset) {
      push_completion(items, prefix, &label, 6, Some(detail));
    }
    for item in &with.tree.items {
      match item {
        Item::Import(import) =>
          for binding in &import.bindings {
            let detail = import
              .source
              .as_ref()
              .map(|source| format!("from '{source}'"));
            push_completion(items, prefix, &binding.local, 9, detail);
          },
        _ =>
          if let Some((label, kind)) = symbol_name_kind(item) {
            let detail = item_name(item).map(|name| {
              let _ = name;
              label.clone()
            });
            push_completion(items, prefix, &label, kind, detail);
          },
      }
    }
    for keyword in [
      "fn", "let", "mut", "struct", "enum", "effect", "handle", "match", "export", "import", "if",
      "else", "return", "with", "where",
    ] {
      push_completion(items, prefix, keyword, 14, Some("keyword".to_owned()));
    }
  }

  pub fn locals_in_scope(&self, doc: &Document, offset: usize) -> Vec<(String, String)> {
    let mut locals: Vec<(usize, String, String)> = Vec::new();
    if let Some(item_id) = self.containing_item_id(doc, offset) {
      locals.extend(self.inferred_locals(doc, offset, item_id));
    }
    locals.extend(Self::textual_locals(doc, offset));
    locals.sort_by_key(|(start, _, _)| *start);
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for (_, name, detail) in locals.into_iter().rev() {
      if seen.insert(name.clone()) {
        out.push((name, detail));
      }
    }
    out
  }

  fn inferred_locals(
    &self,
    doc: &Document,
    offset: usize,
    item_id: togi_hir::ItemId,
  ) -> Vec<(usize, String, String)> {
    let mut locals: Vec<(usize, String, String)> = Vec::new();
    let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
    let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
    for (index, param) in body_with.body.params.iter().enumerate() {
      if param.name.starts_with('$') {
        continue;
      }
      let range = body_with
        .source_map
        .param_ranges
        .get(index)
        .copied()
        .unwrap_or_else(|| TextRange::new(TextSize::from(0), TextSize::from(0)));
      let ty = inferred
        .param_types
        .get(index)
        .map_or_else(|| "Unknown".to_owned(), ToString::to_string);
      locals.push((u32::from(range.start()) as usize, param.name.clone(), ty));
    }
    for binding in &inferred.bindings {
      let Some(range) = body_with
        .source_map
        .pattern_ranges
        .get(binding.pattern.index())
        .copied()
      else {
        continue;
      };
      let start = u32::from(range.start()) as usize;
      if start <= offset {
        locals.push((
          start,
          binding.name.clone(),
          format!("let {}: {}", binding.name, binding.ty),
        ));
      }
    }
    locals
  }

  fn textual_locals(doc: &Document, offset: usize) -> Vec<(usize, String, String)> {
    let mut locals: Vec<(usize, String, String)> = Vec::new();
    let before = &doc.text[.. offset.min(doc.text.len())];
    let words: Vec<(usize, &str)> = {
      let mut words = Vec::new();
      let mut start: Option<usize> = None;
      for (index, ch) in before.char_indices() {
        if ch.is_alphanumeric() || ch == '_' {
          start.get_or_insert(index);
        } else if let Some(word_start) = start.take() {
          words.push((word_start, &before[word_start .. index]));
        }
      }
      if let Some(word_start) = start {
        words.push((word_start, &before[word_start ..]));
      }
      words
    };
    for (index, word) in words.iter().enumerate() {
      if word.1 == "let"
        && let Some(&(name_start, name)) = words.get(index + 1)
        && name != "_"
      {
        locals.push((name_start, (*name).to_owned(), format!("let {name}")));
      }
      if word.1 == "fn"
        && let Some(open) = before[word.0 ..].find('(')
      {
        let params_start = word.0 + open + 1;
        let params = before[params_start ..].split(')').next().unwrap_or("");
        // Track each segment's offset cumulatively: slicing at
        // `params_start + segment.len()` for a later segment lands
        // before that segment (and possibly inside a multibyte
        // character of an earlier one).
        let mut cursor = params_start;
        for segment in params.split(',') {
          let name: String = segment
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
          if !name.is_empty() && name != "_" && !name.starts_with('$') {
            let at = before[cursor .. cursor + segment.len()]
              .rfind(&name)
              .map_or(params_start, |index| cursor + index);
            locals.push((at, name.clone(), name));
          }
          cursor += segment.len() + 1;
        }
      }
    }
    locals
  }

  /// The type name written nearby as `receiver: Type` (parameter
  /// or annotated `let`), when inference has nothing better. The
  /// last such annotation before `offset` wins.
  fn textual_receiver_type_name(doc: &Document, receiver: &str, offset: usize) -> Option<String> {
    let before = &doc.text[.. offset.min(doc.text.len())];
    let needle = format!("{receiver}:");
    let mut search_from = 0usize;
    let mut found = None;
    while let Some(at) = before[search_from ..].find(&needle) {
      let at = search_from + at;
      // The name must start a binding, not be the tail of a longer
      // identifier or a record field (`{ p: … }` is not `p`'s type).
      let word_start = at == 0
        || !before[.. at]
          .chars()
          .next_back()
          .is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
      let after = before[at + needle.len() ..].trim_start();
      let type_name: String = after
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
      if word_start && !type_name.is_empty() {
        found = Some(type_name);
      }
      search_from = at + needle.len();
    }
    found
  }
}

/// A declared struct/enum/effect and the document defining it.
pub struct TypeDecl<'a> {
  pub doc: &'a Document,
  /// The declared name in `doc` (the canonical name on an aliased
  /// import).
  pub name: String,
  pub item: Item,
}

/// The blanket member names offered after a dot when the receiver
/// shape allows them; filtered by [`blanket_applies`] per shape
/// (the tables in `togi_types`' intrinsics/builtins), never
/// appended whole to a known receiver.
const BLANKET_METHODS: [&str; 19] = [
  "map", "filter", "length", "isSome", "isNone", "isOk", "isErr", "unwrapOr", "unwrap", "inspect",
  "encode", "decode", "new", "push", "get", "keys", "values", "contains", "toString",
];

/// What a receiver expression is known to be, for filtering
/// completion candidates. `Permissive` (unresolved, `Extern`,
/// `Unknown`, a variable or generic parameter) keeps every
/// candidate; a known shape keeps only its own.
#[derive(Debug, Clone)]
pub enum ReceiverShape {
  Permissive,
  Option,
  Result,
  Array,
  JsArray,
  Map,
  JsMap,
  Set,
  Str,
  Ref,
  /// A user nominal type: its declared name and, when the type
  /// itself named it, the module declaring it.
  Nominal {
    name: String,
    module: Option<String>,
    /// Generic arguments of the receiver type application (empty
    /// when only the type name is known textually).
    args: Vec<Type>,
  },
  /// A closed record type's fields.
  Record(Vec<(String, Type)>),
  /// A known shape with none of the blanket members (numbers,
  /// booleans, tuples, functions, `()` …).
  Other,
  Union(Vec<Self>),
}

pub fn shape_of_type(ty: &Type) -> ReceiverShape {
  match ty.data().clone() {
    TypeData::Extern
    | TypeData::Unknown
    | TypeData::Var(_)
    | TypeData::Param { .. }
    | TypeData::Never => ReceiverShape::Permissive,
    TypeData::Array(_) => ReceiverShape::Array,
    TypeData::Map(..) => ReceiverShape::Map,
    TypeData::Set(_) => ReceiverShape::Set,
    TypeData::Str => ReceiverShape::Str,
    TypeData::Record { fields, .. } => ReceiverShape::Record(fields),
    TypeData::Union(members) => ReceiverShape::Union(members.iter().map(shape_of_type).collect()),
    TypeData::Nominal { decl, name, .. } if decl.module == "core" => match name.as_str() {
      "Option" => ReceiverShape::Option,
      "Result" => ReceiverShape::Result,
      "JsArray" => ReceiverShape::JsArray,
      "JsMap" => ReceiverShape::JsMap,
      "Ref" => ReceiverShape::Ref,
      _ => ReceiverShape::Other,
    },
    TypeData::Nominal { decl, name, args } => ReceiverShape::Nominal {
      name,
      module: Some(decl.module),
      args,
    },
    _ => ReceiverShape::Other,
  }
}

/// Display of `ty` with generic parameters in `params` replaced
/// by the matching entry of `args` (by name, falling back to
/// position), for field details/hover on a generic receiver type.
pub fn substituted_type_display(ty: &Type, params: &[String], args: &[Type]) -> String {
  let inner = |inner_ty: &Type| substituted_type_display(inner_ty, params, args);
  match ty.data() {
    TypeData::Param { index, name, .. } => params
      .iter()
      .position(|param| param == name)
      .or_else(|| usize::try_from(*index).ok().filter(|at| *at < params.len()))
      .and_then(|position| args.get(position))
      .map_or_else(|| name.clone(), ToString::to_string),
    TypeData::Array(elem) => format!("Array<{}>", inner(elem)),
    TypeData::Set(elem) => format!("Set<{}>", inner(elem)),
    TypeData::Promise(elem) => format!("Promise<{}>", inner(elem)),
    TypeData::Map(key, value) => format!("Map<{}, {}>", inner(key), inner(value)),
    TypeData::Tuple(elems) => {
      let parts: Vec<String> = elems.iter().map(inner).collect();
      if parts.len() == 1 {
        format!("({},)", parts[0])
      } else {
        format!("({})", parts.join(", "))
      }
    },
    TypeData::Nominal {
      name,
      args: nominal_args,
      ..
    } if nominal_args.is_empty() => name.clone(),
    TypeData::Nominal {
      name,
      args: nominal_args,
      ..
    } => {
      let parts: Vec<String> = nominal_args.iter().map(inner).collect();
      format!("{name}<{}>", parts.join(", "))
    },
    TypeData::Record { fields, .. } => {
      let parts: Vec<String> = fields
        .iter()
        .map(|(field_name, field_ty)| format!("{field_name}: {}", inner(field_ty)))
        .collect();
      format!("{{ {} }}", parts.join(", "))
    },
    TypeData::Union(members) => members.iter().map(inner).collect::<Vec<_>>().join(" | "),
    TypeData::Function {
      params: fn_params,
      ret,
      effects,
    } => {
      let params_text: Vec<String> = fn_params.iter().map(inner).collect();
      let row = if effects.is_empty() {
        String::new()
      } else {
        format!(" with {}", effects.display())
      };
      format!("fn({}) -> {}{row}", params_text.join(", "), inner(ret))
    },
    _ => ty.to_string(),
  }
}

pub fn shape_of_name(name: &str, module: Option<String>) -> ReceiverShape {
  match name {
    "Option" => ReceiverShape::Option,
    "Result" => ReceiverShape::Result,
    "Array" => ReceiverShape::Array,
    "Map" => ReceiverShape::Map,
    "Set" => ReceiverShape::Set,
    "String" => ReceiverShape::Str,
    "JsArray" => ReceiverShape::JsArray,
    "JsMap" => ReceiverShape::JsMap,
    "Ref" => ReceiverShape::Ref,
    _ => ReceiverShape::Nominal {
      name: name.to_owned(),
      module,
      args: Vec::new(),
    },
  }
}

/// Whether the blanket `method` exists on a receiver of `shape`:
/// the `Option`/`Result` intrinsic methods on their owners, the
/// collection/`String` member tables on theirs, associated helpers
/// (`inspect`/`encode`/`decode`/`new`) and the JavaScript-only
/// names (`contains`/`toString`) only on a permissive receiver.
fn blanket_applies(method: &str, shape: &ReceiverShape) -> bool {
  match shape {
    ReceiverShape::Permissive => true,
    ReceiverShape::Union(members) =>
      !members.is_empty() && members.iter().all(|member| blanket_applies(method, member)),
    ReceiverShape::Option => matches!(method, "map" | "isSome" | "isNone" | "unwrapOr" | "unwrap"),
    ReceiverShape::Result => matches!(method, "map" | "isOk" | "isErr" | "unwrapOr" | "unwrap"),
    ReceiverShape::Array | ReceiverShape::JsArray => {
      matches!(
        method,
        "map" | "filter" | "length" | "push" | "keys" | "values"
      )
    },
    ReceiverShape::Map | ReceiverShape::JsMap => matches!(method, "get" | "keys" | "values"),
    ReceiverShape::Set => matches!(method, "keys" | "values"),
    ReceiverShape::Str => method == "length",
    ReceiverShape::Ref => method == "get",
    ReceiverShape::Nominal { .. } | ReceiverShape::Record(_) | ReceiverShape::Other => false,
  }
}

fn push_completion(
  items: &mut Vec<(String, i64, Option<String>)>,
  prefix: &str,
  label: &str,
  kind: i64,
  detail: Option<String>,
) {
  if !prefix.is_empty() && !label.starts_with(prefix) {
    return;
  }
  if items.iter().any(|(l, _, _)| l == label) {
    return;
  }
  items.push((label.to_owned(), kind, detail));
}

#[cfg(test)]
mod tests {
  use crate::{json::Json, server::Server};

  fn labels_at(server: &Server, doc: &crate::server::Document, needle: &str) -> Vec<String> {
    let offset = doc.text.find(needle).expect("fixture needle") + needle.len();
    server
      .completion_items(doc, offset)
      .iter()
      .filter_map(|item| item.get("label").and_then(|label| label.as_str()))
      .map(ToOwned::to_owned)
      .collect()
  }

  fn server_with(source: &str) -> (Server, String) {
    let mut server = Server::new();
    let uri = "file:///tmp/sumu-lsp-completion-test/main.tg".to_owned();
    server.open_document(uri.clone(), source.to_owned());
    (server, uri)
  }

  #[test]
  fn textual_locals_tolerates_multibyte_text_in_an_earlier_parameter() {
    // Regression: the parameter scan sliced at
    // `params_start + segment.len()` (this segment alone, not
    // cumulative), which lands inside a multibyte character of an
    // earlier parameter and panics on a non-char-boundary slice.
    let source = "fn f(alpha /* 日本語コメント 🎉 */, beta: Int) -> Int {\n  \n}\n";
    let (server, uri) = server_with(source);
    let doc = &server.docs[&uri];
    let offset = source.find("{\n").expect("body brace") + 1;
    let locals = Server::textual_locals(doc, offset);
    let at = |name: &str| {
      locals
        .iter()
        .find(|(_, local, _)| local == name)
        .map(|(start, _, _)| *start)
    };
    assert_eq!(at("alpha"), Some(source.find("alpha").expect("alpha")));
    assert_eq!(at("beta"), Some(source.find("beta").expect("beta")));
  }

  #[test]
  fn annotated_receiver_offers_fields_and_own_methods_only() {
    let source = "struct Point { x: Int, y: Int }\n\
                  fn Point::dist(self) -> Int = self.x + self.y\n\
                  fn useIt(p: Point) {\n  p.\n}\n";
    let (server, uri) = server_with(source);
    let doc = &server.docs[&uri];
    let labels = labels_at(&server, doc, "  p.");
    for expected in ["x", "y", "dist"] {
      assert!(labels.iter().any(|label| label == expected), "{labels:?}");
    }
    for absent in ["map", "isSome", "push", "keys", "toString", "length"] {
      assert!(
        !labels.iter().any(|label| label == absent),
        "blanket {absent} filtered out: {labels:?}"
      );
    }
  }

  #[test]
  fn inferred_receiver_offers_fields_and_own_methods_only() {
    // `let q = p` binds no annotation: inference must carry the
    // Point type to the `q.` completion (G12 shape 2).
    let source = "struct Point { x: Int, y: Int }\n\
                  fn Point::dist(self) -> Int = self.x + self.y\n\
                  fn useIt(p: Point) {\n  let q = p\n  q.\n}\n";
    let (server, uri) = server_with(source);
    let doc = &server.docs[&uri];
    let labels = labels_at(&server, doc, "  q.");
    for expected in ["x", "y", "dist"] {
      assert!(labels.iter().any(|label| label == expected), "{labels:?}");
    }
    for absent in ["map", "isSome", "push", "keys", "toString"] {
      assert!(
        !labels.iter().any(|label| label == absent),
        "blanket {absent} filtered out: {labels:?}"
      );
    }
  }

  #[test]
  fn blanket_methods_follow_the_receiver_shape() {
    let source = "fn useIt(o: Option<Int>, a: Array<Int>) {\n  o.\n  a.\n}\n";
    let (server, uri) = server_with(source);
    let doc = &server.docs[&uri];
    let option = labels_at(&server, doc, "  o.");
    for expected in ["map", "isSome", "isNone", "unwrapOr", "unwrap"] {
      assert!(option.iter().any(|label| label == expected), "{option:?}");
    }
    for absent in ["push", "keys", "isOk", "filter"] {
      assert!(
        !option.iter().any(|label| label == absent),
        "Option must not offer {absent}: {option:?}"
      );
    }
    let array = labels_at(&server, doc, "  a.");
    for expected in ["map", "filter", "length", "push"] {
      assert!(array.iter().any(|label| label == expected), "{array:?}");
    }
    for absent in ["isSome", "isOk", "unwrapOr", "get"] {
      assert!(
        !array.iter().any(|label| label == absent),
        "Array must not offer {absent}: {array:?}"
      );
    }
  }

  #[test]
  fn extern_receiver_stays_permissive() {
    let source = "import { thing } from 'libpkg'\n\
                  fn useIt() {\n  let e = thing\n  e.\n}\n";
    let (server, uri) = server_with(source);
    let doc = &server.docs[&uri];
    let labels = labels_at(&server, doc, "  e.");
    for expected in ["map", "push", "keys", "toString"] {
      assert!(
        labels.iter().any(|label| label == expected),
        "Extern receiver keeps the blanket list: {labels:?}"
      );
    }
  }

  #[test]
  fn cross_file_type_offers_defining_module_items() {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-completion-xfile-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("fixture root");
    std::fs::write(
      root.join("lib.tg"),
      "export struct Point { x: Int, y: Int }\n\
       export fn Point::origin() -> Point = Point { x: 0, y: 0 }\n\
       export fn Point::dist(self) -> Int = self.x + self.y\n",
    )
    .expect("write lib");
    let main = "import { Point } from './lib.tg'\n\
                fn Point::local(self) -> Int = self.x\n\
                fn useIt(p: Point) {\n  let q = p\n  p.\n  q.\n  Point::\n}\n";
    std::fs::write(root.join("main.tg"), main).expect("write main");

    let mut server = Server::new();
    server.set_workspace_roots(vec![root.clone()]);
    let uri = format!("file://{}/main.tg", root.display());
    server.open_document(uri.clone(), main.to_owned());
    let doc = server.docs.get(&uri).expect("open main");

    for needle in ["  p.", "  q."] {
      let labels = labels_at(&server, doc, needle);
      for expected in ["x", "y", "dist", "local"] {
        assert!(
          labels.iter().any(|label| label == expected),
          "{needle} offers {expected}: {labels:?}"
        );
      }
      assert!(
        !labels.iter().any(|label| label == "map"),
        "{needle} filters the blanket list: {labels:?}"
      );
    }
    let associated = labels_at(&server, doc, "  Point::");
    for expected in ["origin", "dist", "local"] {
      assert!(
        associated.iter().any(|label| label == expected),
        "Point:: offers defining-module {expected}: {associated:?}"
      );
    }
    for absent in ["decode", "encode", "inspect", "new"] {
      assert!(
        !associated.iter().any(|label| label == absent),
        "Point derives no {absent}: {associated:?}"
      );
    }
    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn generic_dot_completion_offers_substituted_fields_and_plain_methods() {
    fn find<'a>(items: &'a [Json], label: &str) -> Option<&'a Json> {
      items
        .iter()
        .find(|item| item.get("label").and_then(|value| value.as_str()) == Some(label))
    }

    // Regression: after `b.` on a `Bag<UserId>` receiver, the
    // struct field and its methods must complete — the method under
    // its plain name (never `Bag::describe`), the field with its
    // substituted type — while the associated-only `Bag::empty`
    // stays out of dot completion (it belongs to `Bag::`).
    let source = "struct Bag<T> { item: T }\n\
                  struct UserId(String)\n\
                  fn Bag<T: Inspect>::describe(self) -> String = 'x'\n\
                  fn Bag<T>::empty() -> Bag<T> = Bag { item: fake }\n\
                  fn useBag2(b: Bag<UserId>) {\n  b.\n  b.des\n}\n\
                  fn useAssoc(b: Bag<UserId>) -> String = Bag::\n";
    let (server, uri) = server_with(source);
    let doc = &server.docs[&uri];
    let items_at = |needle: &str| {
      let offset = source.find(needle).expect("fixture needle") + needle.len();
      server.completion_items(doc, offset)
    };

    for (label, needle) in [("end of line", "  b."), ("after the newline", "  b.\n")] {
      let items = items_at(needle);
      let field =
        find(&items, "item").unwrap_or_else(|| panic!("{label}: field completes: {items:?}"));
      assert_eq!(
        field.get("kind").and_then(Json::as_i64),
        Some(5),
        "{label}: {field:?}"
      );
      assert_eq!(
        field.get("detail").and_then(|value| value.as_str()),
        Some("UserId"),
        "{label}: substituted field type: {field:?}"
      );
      let method =
        find(&items, "describe").unwrap_or_else(|| panic!("{label}: method completes: {items:?}"));
      assert_eq!(
        method.get("kind").and_then(Json::as_i64),
        Some(2),
        "{label}: {method:?}"
      );
      assert!(
        find(&items, "empty").is_none(),
        "{label}: associated-only `empty` must not complete after a dot: {items:?}"
      );
      assert!(
        find(&items, "Bag::describe").is_none(),
        "{label}: no Type:: prefix after a dot: {items:?}"
      );
    }

    // A partially typed selector still completes the method.
    let items = items_at("  b.des");
    assert!(
      find(&items, "describe").is_some(),
      "prefix completion: {items:?}"
    );
    assert!(
      find(&items, "item").is_none(),
      "prefix filters the field: {items:?}"
    );

    // The associated-only function remains available after `Bag::`.
    let items = items_at("Bag::");
    assert!(
      find(&items, "empty").is_some(),
      "Bag:: completes associated functions: {items:?}"
    );
    assert!(
      find(&items, "describe").is_some(),
      "Bag:: completes methods: {items:?}"
    );
  }

  #[test]
  fn effect_completion_offers_operations_not_struct_helpers() {
    let source = "effect Log { fn info(s: String) ctl fetch(n: Int) -> String }\n\
                  fn f() {\n  let _x = Log::\n}\n";
    let (server, uri) = server_with(source);
    let doc = &server.docs[&uri];
    let items = {
      let offset = source.find("Log::").expect("Log::") + "Log::".len();
      server.completion_items(doc, offset)
    };
    let labels: Vec<&str> = items
      .iter()
      .filter_map(|item| item.get("label").and_then(Json::as_str))
      .collect();
    assert_eq!(labels, ["info", "fetch"], "{items:?}");
    for helper in ["decode", "encode", "inspect", "new"] {
      assert!(!labels.contains(&helper), "no {helper}: {items:?}");
    }
    let info = items
      .iter()
      .find(|item| item.get("label").and_then(Json::as_str) == Some("info"))
      .expect("info completes");
    assert!(
      matches!(info.get("kind").and_then(Json::as_i64), Some(2 | 3)),
      "{info:?}"
    );
    assert_eq!(
      info.get("detail").and_then(Json::as_str),
      Some("fn info(String) -> ()"),
      "{info:?}"
    );
    let fetch = items
      .iter()
      .find(|item| item.get("label").and_then(Json::as_str) == Some("fetch"))
      .expect("fetch completes");
    assert_eq!(
      fetch.get("detail").and_then(Json::as_str),
      Some("ctl fetch(Int) -> String"),
      "{fetch:?}"
    );
  }

  #[test]
  fn imported_effect_completion_offers_operations() {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-completion-effect-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("fixture root");
    std::fs::write(
      root.join("lib.tg"),
      "export effect Log { fn info(s: String) ctl fetch(n: Int) -> String }\n",
    )
    .expect("write lib");
    let main = "import { Log } from './lib.tg'\nfn f() {\n  let _x = Log::\n}\n";
    std::fs::write(root.join("main.tg"), main).expect("write main");
    let mut server = Server::new();
    server.set_workspace_roots(vec![root.clone()]);
    let uri = format!("file://{}/main.tg", root.display());
    server.open_document(uri.clone(), main.to_owned());
    let doc = server.docs.get(&uri).expect("open main");
    let labels = labels_at(&server, doc, "Log::");
    assert_eq!(labels, ["info", "fetch"], "{labels:?}");
    for helper in ["decode", "encode", "inspect", "new"] {
      assert!(
        !labels.iter().any(|label| label == helper),
        "no {helper}: {labels:?}"
      );
    }
    let _ = std::fs::remove_dir_all(&root);
  }
}
