use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  ExportDefaultDeclarationKind,
  ExportSpecifier,
  ImportOrExportKind,
  ModuleDeclaration,
  Statement,
};
use togi_db::Db;
use togi_hir::{self, Body, BodySourceMap, Item, ModuleItemTreeSourceMap};

use crate::emitter::{Emitter, span_of};

/// The relative `.tg` specifier naming `module` from a module at
/// `from_path` (both package-relative): `../` per directory to climb
/// past the common prefix, `./` when none.
pub fn relative_method_specifier(from_path: &str, module: &str) -> String {
  let mut from_parts: Vec<&str> = from_path.split('/').collect();
  from_parts.pop();
  let module_parts: Vec<&str> = module.split('/').collect();
  let mut common = 0_usize;
  while common < from_parts.len()
    && common < module_parts.len()
    && from_parts[common] == module_parts[common]
  {
    common += 1;
  }
  let mut spec = String::new();
  for _ in common .. from_parts.len() {
    spec.push_str("../");
  }
  spec.push_str(&module_parts[common ..].join("/"));
  if spec.starts_with('.') {
    spec
  } else {
    format!("./{spec}")
  }
}

/// The import specifier naming `module`: a relative `.tg` module is
/// made relative to `from_path`; a bare-package module key
/// (`node_modules/<pkg>`) or a bare specifier (a cross-package
/// method's declaring specifier) is used as written.
pub fn method_module_specifier(from_path: &str, module: &str) -> String {
  if let Some(pkg) = module.strip_prefix("node_modules/") {
    return pkg.to_owned();
  }
  let is_togi_module = std::path::Path::new(module)
    .extension()
    .is_some_and(|ext| ext == "tg" || ext == "tgx");
  if is_togi_module {
    return relative_method_specifier(from_path, module);
  }
  module.to_owned()
}

/// The concrete convention and polymorphic flag of the function
/// `origin_name` in `origin_file`, when it is a function.
fn origin_variant_info(
  db: &dyn Db,
  package: togi_db::Package,
  origin_file: togi_db::SourceFile,
  origin_name: &str,
) -> Option<(togi_types::ConcreteMode, bool)> {
  let tree = togi_hir::module_item_tree(db, origin_file);
  for item in &tree.items {
    if let Item::Function(f) = item
      && !f.is_method()
      && f.name == origin_name
    {
      let row = togi_types::fn_effect_row(db, package, origin_file, f.id);
      let concrete = togi_types::FnConvention {
        is_async: row
          .effects
          .iter()
          .any(|app| app.is_native() && app.name == "Async"),
        is_ctl: row
          .effects
          .iter()
          .any(|app| togi_types::effect_has_ctl(db, package, &app.decl)),
        enclosing: false,
      }
      .concrete();
      return Some((
        concrete,
        crate::emitter::signature_is_poly(db, package, origin_file, f.id),
      ));
    }
  }
  None
}

/// The runtime companion names a named re-export of the type `name`
/// from the `.tg` module `source` (written in the module at
/// `from_path`) must carry along: the derived helpers
/// (`Type$eq`, `Type$cmp`, …) the declaring module exports for the
/// type's origin declaration, plus the exported methods on it
/// (`Type$label`, …). `Arbitrary` emits no JavaScript function, so
/// it contributes nothing. Empty for non-type names and for
/// specifiers this module cannot resolve to a package `.tg` file.
fn type_companion_names(
  db: &dyn Db,
  package: togi_db::Package,
  from_path: &str,
  source: &str,
  name: &str,
) -> Vec<String> {
  let Some(target_path) = togi_hir::resolve_togi_specifier(from_path, source) else {
    return Vec::new();
  };
  let Some(target) = togi_db::package_file(db, package, target_path) else {
    return Vec::new();
  };
  let Some((origin_file, origin_name)) = togi_types::signatures::export_origin(
    db,
    package,
    target,
    name,
    &mut std::collections::BTreeSet::new(),
  ) else {
    return Vec::new();
  };
  let tree = togi_hir::module_item_tree(db, origin_file);
  let mut out: Vec<String> = Vec::new();
  for item in &tree.items {
    let derives = match item {
      Item::Struct(item) if item.name == origin_name => item.derives,
      Item::Enum(item) if item.name == origin_name => item.derives,
      _ => continue,
    };
    for (kind, derives_kind) in [
      ("eq", derives.eq),
      ("cmp", derives.ord),
      ("hash", derives.hash),
      ("inspect", derives.inspect),
      ("decode", derives.decode),
      ("encode", derives.encode),
      ("default", derives.default),
    ] {
      if derives_kind {
        let companion = format!("{origin_name}${kind}");
        if !out.contains(&companion) {
          out.push(companion);
        }
      }
    }
  }
  for item in &tree.items {
    if let Item::Function(item) = item
      && !item.is_test
      && item
        .receiver
        .as_ref()
        .is_some_and(|receiver| receiver.base_name() == origin_name)
      && item.is_exported_value(tree)
    {
      let companion = item.js_name();
      if !out.contains(&companion) {
        out.push(companion);
      }
    }
  }
  out
}

impl<'a> Emitter<'a> {
  /// `export { … }` (local) and `export { … } from '…'` (ADR-0018),
  /// dropping type-only specifiers and specifiers already exported by
  /// their declaration under the same name.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per export shape, with suffixed variants inline"
  )]
  pub fn lower_export_named(
    &mut self,
    db: &dyn Db,
    item: &togi_hir::ExportNamedItem,
    tree: &togi_hir::ModuleItemTree,
    tree_map: &ModuleItemTreeSourceMap,
  ) -> Option<Statement<'a>> {
    let item_map = tree_map.item(item.id);
    let span = span_of(item_map.range);
    let target_exports = item
      .source
      .as_deref()
      .and_then(|source| self.target_exports(db, source));
    let mut specifiers = ArenaVec::new_in(&self.builder);
    for (specifier, range) in item.specifiers.iter().zip(&item_map.specifiers) {
      let spec_span = span_of(*range);
      let mut skip_main = false;
      let local = if item.source.is_none() {
        if !self.local_is_value(db, tree, &specifier.name) {
          continue;
        }
        let already_exported = tree.items.iter().any(|decl| match decl {
          Item::Function(decl) =>
            decl.exported && decl.name == specifier.name && specifier.exported() == specifier.name,
          _ => false,
        });
        if already_exported {
          continue;
        }
        let js = self.lookup(&specifier.name);
        self.module_export_name(spec_span, &js)
      } else {
        if let Some(exports) = &target_exports
          && (!exports.exports_value(&specifier.name)
            || item
              .source
              .as_deref()
              .is_some_and(|source| self.export_is_operation(db, source, &specifier.name)))
        {
          // An erased type name carries no runtime export of its
          // own, but its companions (below) still re-export.
          skip_main = true;
        }
        if item
          .source
          .as_deref()
          .is_some_and(|source| self.bare_export_is_erased_type(db, source, &specifier.name))
        {
          skip_main = true;
        }
        self.module_export_name(spec_span, &specifier.name)
      };
      let exported_plain = specifier.exported().to_owned();
      if !skip_main {
        self.emitted_exports.insert(exported_plain.clone());
        specifiers.push(ExportSpecifier::new(
          spec_span,
          local.clone(),
          self.module_export_name(spec_span, &exported_plain),
          ImportOrExportKind::Value,
          &self.builder,
        ));
      }
      // Suffixed variants of a polymorphic function re-export
      // under the suffixed alias too, so an importer naming the
      // alias at another convention can import it (ADR-0007).
      let variant_source: Option<(togi_types::ConcreteMode, String)> = if item.source.is_none() {
        // `export { f as g }` (an alias): the suffixed exports of
        // the plain name itself are emitted by the function loop.
        (specifier.exported() != specifier.name)
          .then(|| {
            let tree_items = &tree.items;
            let found = tree_items.iter().find_map(|decl| {
              if let Item::Function(f) = decl
                && !f.is_method()
                && (f.name == specifier.name || f.js_name() == specifier.name)
              {
                origin_variant_info(
                  db,
                  self.package,
                  {
                    // `origin_variant_info` needs this module's file; the
                    // caller loop's `tree` belongs to it — resolved below
                    // via the package file for `from_path`.
                    togi_db::package_file(db, self.package, self.from_path.clone())
                      .expect("emitting module exists in its package")
                  },
                  &f.name,
                )
                .map(|(concrete, poly)| (concrete, poly, f.js_name()))
              } else {
                None
              }
            });
            found
              .filter(|(_, poly, _)| *poly)
              .map(|(concrete, _, js)| (concrete, js))
          })
          .flatten()
      } else if let Some(source) = item.source.as_deref()
        && let Some(target_path) = togi_hir::resolve_togi_specifier(&self.from_path, source)
        && let Some(target) = togi_db::package_file(db, self.package, target_path)
      {
        let origin_name = if specifier.name == "default" {
          togi_types::signatures::export_origin(
            db,
            self.package,
            target,
            "default",
            &mut std::collections::BTreeSet::new(),
          )
          .map(|(_, name)| name)
        } else {
          togi_types::signatures::export_origin(
            db,
            self.package,
            target,
            &specifier.name,
            &mut std::collections::BTreeSet::new(),
          )
          .map(|(_, name)| name)
        };
        origin_name.and_then(|origin_name| {
          origin_variant_info(db, self.package, target, &origin_name)
            .filter(|(_, poly)| *poly)
            .map(|(concrete, _)| (concrete, origin_name.clone()))
        })
      } else {
        None
      };
      if let Some((concrete, stem)) = variant_source {
        for mode in togi_types::ConcreteMode::ALL {
          if mode == concrete {
            continue;
          }
          let local_variant = crate::emitter::variant_name(&stem, mode, concrete);
          let exported_variant = crate::emitter::variant_name(&exported_plain, mode, concrete);
          specifiers.push(ExportSpecifier::new(
            spec_span,
            self.module_export_name(spec_span, &local_variant),
            self.module_export_name(spec_span, &exported_variant),
            ImportOrExportKind::Value,
            &self.builder,
          ));
        }
      }
      // A named type re-export also carries the type's runtime
      // companions (derived helpers and exported methods), which
      // the declaring module exports alongside the erased type
      // name; an importer through this barrel resolves them here.
      // Companion names keep the origin type's spelling when not
      // aliased (`Item$eq`); under an alias they take the exported
      // prefix (`Item as Renamed` re-exports `Item$eq as Renamed$eq`),
      // deduplicated module-wide by exported name so a second
      // specifier or statement never re-emits the same identifier.
      if let Some(source) = item.source.as_deref() {
        let aliased = exported_plain != specifier.name;
        for companion in
          type_companion_names(db, self.package, &self.from_path, source, &specifier.name)
        {
          let exported_companion = if aliased {
            companion.find('$').map_or_else(
              || companion.clone(),
              |at| format!("{exported_plain}{}", &companion[at ..]),
            )
          } else {
            companion.clone()
          };
          if exported_companion == exported_plain {
            continue;
          }
          if !self.emitted_exports.insert(exported_companion.clone()) {
            continue;
          }
          specifiers.push(ExportSpecifier::new(
            spec_span,
            self.module_export_name(spec_span, &companion),
            self.module_export_name(spec_span, &exported_companion),
            ImportOrExportKind::Value,
            &self.builder,
          ));
        }
      }
    }
    if specifiers.is_empty() {
      return None;
    }
    let declaration = match &item.source {
      Some(source) => {
        let source_span = item_map.source.map_or(span, span_of);
        ModuleDeclaration::new_export_from_declaration(
          span,
          specifiers,
          self.source_literal(source_span, source),
          ImportOrExportKind::Value,
          None,
          &self.builder,
        )
      },
      None => ModuleDeclaration::new_export_named_declaration(
        span,
        specifiers,
        ImportOrExportKind::Value,
        &self.builder,
      ),
    };
    Some(Statement::from(declaration))
  }

  /// `export * from '…'` / `export * as ns from '…'`: JavaScript repeats
  /// the re-export itself, so only the specifier is rewritten.
  pub fn lower_export_all(
    &self,
    item: &togi_hir::ExportAllItem,
    tree_map: &ModuleItemTreeSourceMap,
  ) -> Option<Statement<'a>> {
    let item_map = tree_map.item(item.id);
    let span = span_of(item_map.range);
    let source_span = item_map.source.map_or(span, span_of);
    let exported = item
      .name
      .as_deref()
      .map(|name| self.module_export_name(span, name));
    let declaration = ModuleDeclaration::new_export_all_declaration(
      span,
      exported,
      self.source_literal(source_span, item.source.as_ref()?),
      None,
      ImportOrExportKind::Value,
      &self.builder,
    );
    Some(Statement::from(declaration))
  }

  /// `export default expr`: flattening statements for a complex
  /// expression precede the export declaration.
  pub fn lower_export_default(
    &mut self,
    item: &togi_hir::ExportDefaultItem,
    body: &Body,
    map: &BodySourceMap,
    tree_map: &ModuleItemTreeSourceMap,
  ) -> Vec<Statement<'a>> {
    let Some(tail) = body.tail else {
      return Vec::new();
    };
    let span = span_of(tree_map.item(item.id).range);
    let mut sink = Vec::new();
    let expression = self.lower_expr(body, map, tail, &mut sink);
    sink.push(Statement::from(
      ModuleDeclaration::new_export_default_declaration(
        span,
        ExportDefaultDeclarationKind::from(expression),
        &self.builder,
      ),
    ));
    sink
  }
}
