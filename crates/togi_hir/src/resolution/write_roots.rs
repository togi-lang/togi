//! The bindings write paths start at (ADR-0006): resolution has the
//! exact scopes, so it records them here for the write check in
//! `togi_types`, which knows the types.

use super::{
  BTreeMap,
  Db,
  Expr,
  ExprId,
  ItemId,
  Package,
  Param,
  PatternId,
  Resolver,
  SourceFile,
  TextRange,
  WriteCapture,
  WriteRoot,
  WriteRootKind,
  bodies::resolve_with_root_ranges,
  index_of_expr,
};

/// Where the binding of each write root in `item`'s body is declared.
///
/// Keyed like [`crate::ResolvedBody::write_roots`]. A `fn` or an import
/// has no entry. This resolves the body again, so call it only to build
/// a diagnostic.
#[must_use]
pub fn write_root_ranges(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> BTreeMap<ExprId, TextRange> {
  resolve_with_root_ranges(db, package, file, item).1
}

impl Resolver<'_> {
  /// Binds a pattern whose names are bound as `root`.
  pub(super) fn bind_pattern_as(&mut self, pattern: PatternId, test: bool, root: WriteRootKind) {
    self.pattern_root = root;
    self.bind_pattern(pattern, test);
  }

  pub(super) fn bind_param(&mut self, param: &Param, range: Option<TextRange>) {
    let root = if param.name == "self" {
      WriteRootKind::SelfParam
    } else {
      WriteRootKind::Param
    };
    self.bind_with_range(&param.name, param.mutable, range, root);
  }

  /// Records the binding that the path `id` (fields and indexes only)
  /// starts at. A path that starts at anything but a bound name records
  /// nothing.
  pub(super) fn record_write_root(&mut self, id: ExprId) {
    let mut root = id;
    // Every step goes to a sub-expression, so the walk ends.
    while let Some(Expr::Member { object, .. } | Expr::Index { object, .. }) =
      self.body.exprs.get(index_of_expr(root))
    {
      root = *object;
    }
    let Some(Expr::Name(name)) = self.body.exprs.get(index_of_expr(root)) else {
      return;
    };
    let Some(binding) = self.lookup(name) else {
      return;
    };
    let captured = if binding.closure_depth < self.closure_depth {
      Some(
        self
          .capture_boundaries
          .last()
          .copied()
          .unwrap_or(WriteCapture::Closure),
      )
    } else if binding.top_level && self.in_function {
      Some(WriteCapture::Function)
    } else {
      None
    };
    if let Some(range) = binding.range {
      self.write_root_ranges.insert(root, range);
    }
    self.write_roots.push((root, WriteRoot {
      name: name.clone(),
      kind: binding.root,
      mutable: binding.mutable,
      captured,
    }));
  }
}
