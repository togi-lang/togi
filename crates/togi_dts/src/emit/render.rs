use togi_hir::Item;
use togi_types::{DeclKey, Type};

use super::{
  Ctx,
  util::{doc_comments, escape_togi_tags, generics_str, param_name, togi_doc_block},
};

impl Ctx<'_> {
  /// Renders the whole module: type imports first, then one block per
  /// exported declaration in source order.
  pub(super) fn render(&mut self) -> String {
    let docs = doc_comments(self.db, self.file);
    // ADR-0028: the interface-format version header comes first.
    let mut blocks: Vec<String> = vec!["/** @togi-interface 1 */".to_owned()];
    // Render items first: type rendering records whether `Jsx` was
    // used, which decides the JSX runtime import line below.
    let items: Vec<Item> = self.tree.items.clone();
    for (index, item) in items.iter().enumerate() {
      let doc = docs.get(index).cloned().unwrap_or_default();
      blocks.extend(self.render_item(item, &doc));
    }
    // Audit #58/M-I: a non-exported type named by an exported
    // signature was previously emitted nowhere, leaving a dangling
    // name in the output. Declare such types unexported (only
    // those actually named, transitively).
    blocks.extend(self.private_type_blocks(&items, &blocks));
    let imports = self.import_lines();
    if !imports.is_empty() {
      blocks.insert(1, imports.join("\n"));
    }
    if blocks.len() == 1 {
      // No exported declarations: still a module, not a global script.
      format!("{}\nexport {{}};\n", blocks[0])
    } else {
      format!("{}\n", blocks.join("\n\n"))
    }
  }

  /// Renders one item, prefixing its doc comments to the first block.
  pub(super) fn render_item(&mut self, item: &Item, doc: &str) -> Vec<String> {
    let mut blocks = match item {
      Item::Function(item) => self.fn_blocks(item),
      Item::Struct(item) =>
        if self.type_exported(item.exported, &item.name) {
          self.struct_blocks(item)
        } else {
          Vec::new()
        },
      Item::Enum(item) =>
        if self.type_exported(item.exported, &item.name) {
          self.enum_blocks(item)
        } else {
          Vec::new()
        },
      Item::TypeAlias(item) =>
        if self.type_exported(item.exported, &item.name) {
          self.alias_blocks(item)
        } else {
          Vec::new()
        },
      Item::Effect(item) => self.effect_blocks(item),
      Item::ExportNamed(item) =>
        if item.source.is_none() {
          self.export_named_local(item)
        } else {
          self.export_named_from(item)
        },
      Item::ExportAll(item) => Self::export_all_block(item).into_iter().collect(),
      Item::ExportDefault(item) => {
        let ty = self.default_type(item.id);
        vec![format!(
          "declare const _default: {};\nexport default _default;",
          self.ty(&ty, false)
        )]
      },
      _ => Vec::new(),
    };
    // ADR-0028: end the first block's TSDoc with its `@togi` tag.
    let doc = escape_togi_tags(doc);
    let doc = match self.togi_tag(item) {
      Some(tag) if !blocks.is_empty() => togi_doc_block(&doc, &self.with_exported_name(item, tag)),
      _ => doc,
    };
    if !doc.is_empty()
      && let Some(first) = blocks.first_mut()
    {
      *first = format!("{doc}\n{first}");
    }
    blocks
  }

  /// Declarations for a type's derived functions (ADR-0009):
  /// `Type$encode` / `Type$decode` / `Type$inspect` / `Type$default` /
  /// `Type$hash` / `Type$cmp` / `Type$eq` for each trait the type
  /// derives (`$eq` included, matching the emitted JavaScript).
  pub(super) fn derived_blocks(
    &self,
    name: &str,
    generic_params: &[String],
    derives: togi_hir::DeriveFlags,
  ) -> Vec<String> {
    use std::fmt::Write as _;
    let owner = format!("{}#{name}", self.module);
    let args: Vec<Type> = generic_params
      .iter()
      .enumerate()
      .map(|(index, generic)| {
        Type::param(
          owner.clone(),
          u32::try_from(index).unwrap_or(u32::MAX),
          generic.clone(),
        )
      })
      .collect();
    let nominal = Type::nominal(DeclKey::new(self.module.clone(), name.to_owned()), args);
    let generics = generics_str(generic_params);
    let nominal_text = self.ty(&nominal, false);
    let mut blocks = Vec::new();
    if derives.encode {
      blocks.push(format!(
        "export function {name}$encode{generics}(value: {nominal_text}): unknown;"
      ));
    }
    if derives.decode {
      let result = self.ty(&Type::result(nominal, Type::string()), false);
      blocks.push(format!(
        "export function {name}$decode{generics}(raw: unknown): {result};"
      ));
    }
    if derives.inspect {
      blocks.push(format!(
        "export function {name}$inspect{generics}(value: {nominal_text}): string;"
      ));
    }
    if derives.default {
      blocks.push(format!(
        "export function {name}$default{generics}(): {nominal_text};"
      ));
    }
    if derives.hash {
      let int_text = self.ty(&Type::int(), false);
      blocks.push(format!(
        "export function {name}$hash{generics}(value: {nominal_text}): {int_text};"
      ));
    }
    if derives.ord {
      let int_text = self.ty(&Type::int(), false);
      let mut params = format!("a: {nominal_text}, b: {nominal_text}");
      for (index, generic) in generic_params.iter().enumerate() {
        let arg = Type::param(
          owner.clone(),
          u32::try_from(index).unwrap_or(u32::MAX),
          generic.clone(),
        );
        let text = self.ty(&arg, false);
        let _ = write!(
          params,
          ", $ord_{generic}: (a: {text}, b: {text}) => {int_text}"
        );
      }
      blocks.push(format!(
        "export function {name}$cmp{generics}({params}): {int_text};"
      ));
    }
    if derives.eq {
      let bool_text = self.ty(&Type::bool_(), false);
      let mut params = format!("a: {nominal_text}, b: {nominal_text}");
      for (index, generic) in generic_params.iter().enumerate() {
        let arg = Type::param(
          owner.clone(),
          u32::try_from(index).unwrap_or(u32::MAX),
          generic.clone(),
        );
        let text = self.ty(&arg, false);
        let _ = write!(
          params,
          ", $eq_{generic}: (a: {text}, b: {text}) => {bool_text}"
        );
      }
      blocks.push(format!(
        "export function {name}$eq{generics}({params}): {bool_text};"
      ));
    }
    blocks
  }

  /// Renders an exported `fn` (plain name, or `Type$name` for a method).
  pub(super) fn fn_blocks(&self, item: &togi_hir::FnItem) -> Vec<String> {
    // `#[test]` functions are omitted from declarations (ADR-0032).
    if item.is_test {
      return Vec::new();
    }
    let exported = item.is_exported_value(self.tree)
      || self.is_listed(&item.js_name())
      || self.is_listed(&item.name);
    if !exported {
      return Vec::new();
    }
    let exported_name = self
      .fn_alias(item)
      .map_or_else(|| item.js_name(), str::to_owned);
    // A reserved exported name cannot be a declaration name
    // (`export function delete(…)` is invalid); declare the
    // renamed internal name and alias the public name back,
    // mirroring the emitted JavaScript.
    let internal = self
      .module_js_names
      .get(&item.js_name())
      .cloned()
      .unwrap_or_else(|| togi_hir::js_binding_base(&item.js_name()));
    if internal != exported_name && togi_hir::is_js_reserved_word(&exported_name) {
      vec![
        self.fn_decl(item, &internal, false),
        format!("export {{ {internal} as {exported_name} }};"),
      ]
    } else {
      vec![self.fn_decl(item, &exported_name, true)]
    }
  }

  /// The name `export { … as name }` gives a function.
  fn fn_alias(&self, item: &togi_hir::FnItem) -> Option<&str> {
    self
      .listed_alias(&item.js_name())
      .or_else(|| self.listed_alias(&item.name))
  }

  /// `tag` under the name its declaration has: a consumer of
  /// `export { add as plus }` looks for `fn plus`.
  fn with_exported_name(&self, item: &Item, tag: String) -> String {
    let Item::Function(function) = item else {
      return tag;
    };
    let Some(alias) = self.fn_alias(function) else {
      return tag;
    };
    match tag.strip_prefix(&format!("fn {}", function.name)) {
      Some(rest) if alias != function.js_name() => format!("fn {alias}{rest}"),
      _ => tag,
    }
  }

  /// Declarations for non-exported local types named (transitively)
  /// by the already-rendered blocks, rendered without `export`.
  fn private_type_blocks(&self, items: &[Item], rendered: &[String]) -> Vec<String> {
    let mut text = rendered.join("\n");
    let mut done: Vec<String> = Vec::new();
    let mut blocks: Vec<String> = Vec::new();
    loop {
      let mut progressed = false;
      for item in items {
        let (name, item_blocks): (String, Vec<String>) = match item {
          Item::Struct(item) if !self.type_exported(item.exported, &item.name) =>
            (item.name.clone(), self.struct_blocks(item)),
          Item::Enum(item) if !self.type_exported(item.exported, &item.name) =>
            (item.name.clone(), self.enum_blocks(item)),
          Item::TypeAlias(item) if !self.type_exported(item.exported, &item.name) =>
            (item.name.clone(), self.alias_blocks(item)),
          _ => continue,
        };
        if done.contains(&name) || !contains_word(&text, &name) {
          continue;
        }
        done.push(name);
        progressed = true;
        if let Some(first) = item_blocks.into_iter().next() {
          let decl = first
            .strip_prefix("export ")
            .map_or_else(|| first.clone(), str::to_owned);
          text.push('\n');
          text.push_str(&decl);
          blocks.push(decl);
        }
      }
      if !progressed {
        break;
      }
    }
    blocks
  }

  /// The bound-evidence parameter texts for `signature` (see
  /// `fn_decl`): one per `(generic parameter, bound)` pair, the
  /// receiver type's parameters first, then the function's own,
  /// named `$eq_T` and so on, disambiguated against every user
  /// name exactly as codegen names them.
  fn bound_param_texts(&self, signature: &togi_types::FnSignature) -> Vec<String> {
    let mut param_text: Vec<String> = Vec::new();
    // Built-in bound evidence parameters (before `handlers`):
    // one per `(generic parameter, bound)` pair — the receiver
    // type's parameters first, then the function's own — named
    // `$eq_T` and so on, disambiguated against every user name
    // exactly as codegen names them.
    {
      let int_text = self.ty(&Type::int(), false);
      let mut taken: std::collections::BTreeSet<String> = self.all_user_names.clone();
      let mut seen: std::collections::BTreeSet<(String, &'static str)> =
        std::collections::BTreeSet::new();
      for (names, all_bounds, owner) in [
        (
          &signature.type_generic_params,
          &signature.type_generic_bounds,
          &signature.type_owner,
        ),
        (
          &signature.generic_params,
          &signature.generic_bounds,
          &signature.owner,
        ),
      ] {
        for (index, generic) in names.iter().enumerate() {
          let Some(bounds) = all_bounds.get(index) else {
            continue;
          };
          let param_ty = Type::param(
            owner.clone(),
            u32::try_from(index).unwrap_or(u32::MAX),
            generic.clone(),
          );
          let text = self.ty(&param_ty, false);
          for bound in bounds {
            if !seen.insert((generic.clone(), bound.as_str())) {
              continue;
            }
            let base = format!("${}_{generic}", bound.as_str().to_ascii_lowercase());
            let mut candidate = base.clone();
            let mut suffix = 2_u32;
            while taken.contains(&candidate) {
              candidate = format!("{base}${suffix}");
              suffix += 1;
            }
            taken.insert(candidate.clone());
            let fn_text = match bound {
              togi_hir::BuiltinBound::Eq => format!("(a: {text}, b: {text}) => boolean"),
              togi_hir::BuiltinBound::Ord => {
                format!("(a: {text}, b: {text}) => {int_text}")
              },
              togi_hir::BuiltinBound::Hash => format!("(a: {text}) => {int_text}"),
              togi_hir::BuiltinBound::Inspect => format!("(a: {text}) => string"),
            };
            param_text.push(format!("{candidate}: {fn_text}"));
          }
        }
      }
    }
    param_text
  }

  /// One exported function/method declaration (`exported` is false
  /// for the internal-name declaration behind a reserved-word alias).
  pub(super) fn fn_decl(
    &self,
    item: &togi_hir::FnItem,
    exported_name: &str,
    exported: bool,
  ) -> String {
    let signature = togi_types::item_signature(self.db, self.package, self.file, item.id);
    let inferred = togi_types::infer_body(self.db, self.package, self.file, item.id);
    let mut generics: Vec<String> = Vec::new();
    for name in signature
      .type_generic_params
      .iter()
      .chain(&signature.generic_params)
    {
      if !generics.contains(name) {
        generics.push(name.clone());
      }
    }
    // Parameter names follow the emitted JavaScript: a reserved
    // word is renamed (`package_`), avoiding the signature's other
    // written names.
    let source_names: std::collections::BTreeSet<String> = signature
      .params
      .iter()
      .enumerate()
      .map(|(index, param)| param_name(&param.name, index))
      .collect();
    let mut taken: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut param_text: Vec<String> = Vec::new();
    for (index, param) in signature.params.iter().enumerate() {
      let ty = param
        .ty
        .clone()
        .or_else(|| inferred.param_types.get(index).cloned())
        .unwrap_or_else(Type::unknown);
      let raw = param_name(&param.name, index);
      let name = togi_hir::js_binding_candidate(&raw, &taken, &source_names, false);
      taken.insert(name.clone());
      param_text.push(format!("{}: {}", name, self.ty(&ty, false)));
    }
    param_text.extend(self.bound_param_texts(signature));
    let row = togi_types::fn_effect_row(self.db, self.package, self.file, item.id);
    if let Some(handlers) = self.handlers_type(&row) {
      let handlers_name = if param_text.iter().any(|text| text.starts_with("handlers:")) {
        "$handlers"
      } else {
        "handlers"
      };
      // An effect-polymorphic function's unsuffixed variant is
      // the plain calling convention: a JavaScript caller that
      // instantiates no effects passes no handlers (ADR-0007).
      let optional = if row.vars.is_empty() { "" } else { "?" };
      param_text.push(format!("{handlers_name}{optional}: {handlers}"));
    }
    let ret = signature
      .return_type
      .clone()
      .or_else(|| togi_types::fn_return_type(self.db, self.package, self.file, item.id))
      .or_else(|| inferred.return_type.clone())
      .unwrap_or_else(Type::unknown);
    // Audit #58/M-H: a function whose row contains a `ctl`
    // operation is emitted by codegen as a generator, so the
    // declaration must be one too — a plain `(): R` signature
    // types the runtime `Generator` object as `R`. (A row
    // variable may instantiate to a `ctl` effect at some call
    // sites; that case is not decidable here and stays plain.)
    let has_ctl = row
      .effects
      .iter()
      .any(|app| togi_types::effect_has_ctl(self.db, self.package, &app.decl));
    let is_async = row
      .effects
      .iter()
      .any(|app| app.decl.module == "core" && app.decl.name == "Async");
    let ret = if has_ctl {
      let inner = self.ty(&ret, true);
      if is_async {
        format!("AsyncGenerator<unknown, {inner}, unknown>")
      } else {
        format!("Generator<unknown, {inner}, unknown>")
      }
    } else {
      self.promise_ret(&ret, &row)
    };
    // ADR-0016 emission consequence: an exported function whose row
    // performs nothing carries `/* @__NO_SIDE_EFFECTS__ */` in the
    // emitted declaration, mirroring the emitted JavaScript.
    let pure_prefix = if row.effects.is_empty() && row.vars.is_empty() {
      "/* @__NO_SIDE_EFFECTS__ */\n"
    } else {
      ""
    };
    let generator_star = if has_ctl { "*" } else { "" };
    let export_prefix = if exported { "export " } else { "" };
    format!(
      "{pure_prefix}{export_prefix}function{generator_star} {exported_name}{}({}): {ret};",
      generics_str(&generics),
      param_text.join(", ")
    )
  }
}

/// Whether `text` contains `word` as a whole identifier.
fn contains_word(text: &str, word: &str) -> bool {
  let mut from = 0_usize;
  while let Some(found) = text[from ..].find(word) {
    let start = from + found;
    let end = start + word.len();
    let before_ok = start == 0 || {
      let ch = text[.. start]
        .chars()
        .next_back()
        .expect("non-empty prefix");
      !(ch.is_alphanumeric() || ch == '_' || ch == '$')
    };
    let after_ok = end >= text.len() || {
      let ch = text[end ..].chars().next().expect("non-empty suffix");
      !(ch.is_alphanumeric() || ch == '_' || ch == '$')
    };
    if before_ok && after_ok {
      return true;
    }
    from = start + 1;
  }
  false
}
