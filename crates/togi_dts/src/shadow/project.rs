use std::path::Path;

use rustc_hash::FxHashMap;
use tsrs_ast::Node;
use tsrs_checker::{Checker, ObjectFlags, Type, TypeFlags};
use tsrs_core::P;

use super::{CollectionOrigin, ProjectedType, ShadowDiagnostic};

/// `project_root` as a forward-slash path string, canonicalized when
/// it exists so symlinked roots match the paths tsrs resolves.
pub(super) fn normalized_root(root: &Path) -> String {
  let path = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
  path.to_string_lossy().replace('\\', "/")
}

/// `name` (relative, or absolute) joined under `root`, forward slashes.
pub(super) fn join_virtual(root: &str, name: &str) -> String {
  let name = name.replace('\\', "/");
  if name.starts_with('/') || name.contains("://") {
    return name;
  }
  let name = name.strip_prefix("./").unwrap_or(&name);
  format!("{root}/{name}")
}

/// Line/column (1-based, in characters) of byte `start` in `source`.
pub(super) fn line_column(source: &str, start: usize) -> (u32, u32) {
  let mut start = start.min(source.len());
  while start > 0 && !source.is_char_boundary(start) {
    start -= 1;
  }
  let upto = &source[.. start];
  let (mut line, mut column) = (1_u32, 1_u32);
  for character in upto.chars() {
    if character == '\n' {
      line += 1;
      column = 1;
    } else {
      column += 1;
    }
  }
  (line, column)
}

pub(super) fn shadow_diagnostic(
  diagnostic: &tsrs_ast::Diagnostic,
  source: &str,
) -> ShadowDiagnostic {
  let start = diagnostic.pos().map_or(0, |pos| pos as usize);
  let end = diagnostic.end().map_or(start, |end| end as usize);
  let (line, column) = line_column(source, start);
  let mut message = diagnostic.localize();
  flatten_message_chain(diagnostic.message_chain(), &mut message, 0);
  ShadowDiagnostic {
    code: u32::try_from(diagnostic.code()).unwrap_or(0),
    message,
    start,
    end,
    line,
    column,
  }
}

/// Appends every nested message in `chain` to `message`, recursing
/// into each entry's own chain: an overload failure (TS2769) nests
/// the per-overload reasons several levels deep, and stopping at
/// the first level left only "The last overload gave the following
/// error.", hiding which property clashed. Depth-capped so a
/// malformed chain cannot loop the formatter.
fn flatten_message_chain(chain: &[P<tsrs_ast::Diagnostic>], message: &mut String, depth: usize) {
  if depth > MAX_DEPTH {
    return;
  }
  for chained in chain {
    message.push_str(": ");
    message.push_str(&chained.localize());
    flatten_message_chain(chained.message_chain(), message, depth + 1);
  }
}

/// Records the name node of each variable declaration whose name is a
/// requested probe, recursing into nested statements.
pub(super) fn collect_probes(
  node: P<Node>,
  probes: &[String],
  out: &mut FxHashMap<String, P<Node>>,
) {
  if tsrs_ast::generated::is_variable_declaration(node) {
    let name = node.as_variable_declaration().name;
    let text = tsrs_scanner::get_text_of_node(name);
    if probes.iter().any(|probe| probe == &text) {
      out.entry(text).or_insert(name);
    }
  }
  node.for_each_child(&mut |child| {
    collect_probes(child, probes, out);
    false
  });
}

const MAX_DEPTH: usize = 16;

/// Projects a tsrs type to [`ProjectedType`]; see that enum for the
/// mapping. Depth-capped so recursive types terminate as `Extern`.
pub(super) fn project_type(
  checker: &mut Checker,
  ty: P<Type>,
  depth: usize,
  origin: CollectionOrigin,
) -> ProjectedType {
  if depth > MAX_DEPTH {
    return ProjectedType::Extern;
  }
  let flags = ty.flags();
  if flags.intersects(TypeFlags::Any) {
    return ProjectedType::Any;
  }
  if flags.intersects(TypeFlags::Unknown) {
    return ProjectedType::Unknown;
  }
  if flags.intersects(TypeFlags::Never) {
    return ProjectedType::Never;
  }
  if flags.intersects(TypeFlags::StringLike) {
    return ProjectedType::String;
  }
  if flags.intersects(TypeFlags::NumberLike) {
    return ProjectedType::Number;
  }
  if flags.intersects(TypeFlags::BigIntLike) {
    return ProjectedType::BigInt;
  }
  if flags.intersects(TypeFlags::BooleanLike) {
    return ProjectedType::Bool;
  }
  if flags.intersects(TypeFlags::Union) {
    return project_union(checker, ty, depth);
  }
  if flags.intersects(TypeFlags::Void | TypeFlags::Undefined | TypeFlags::Null) {
    return ProjectedType::Void;
  }
  if flags.intersects(TypeFlags::TypeParameter) {
    return checker
      .get_constraint_of_type_parameter_exported(ty)
      .map_or(ProjectedType::Unknown, |constraint| {
        project_type(checker, constraint, depth + 1, origin)
      });
  }
  if flags.intersects(TypeFlags::Object) {
    return project_object(checker, ty, depth, origin);
  }
  ProjectedType::Extern
}

pub(super) fn project_union(checker: &mut Checker, ty: P<Type>, depth: usize) -> ProjectedType {
  let members: Vec<P<Type>> = ty.types().to_vec();
  let non_nullish: Vec<P<Type>> = members
    .iter()
    .copied()
    .filter(|member| {
      !member
        .flags()
        .intersects(TypeFlags::Undefined | TypeFlags::Null | TypeFlags::Void)
    })
    .collect();
  if non_nullish.is_empty() {
    return ProjectedType::Void;
  }
  if non_nullish.len() == 1 && non_nullish.len() < members.len() {
    return ProjectedType::Option(Box::new(project_type(
      checker,
      non_nullish[0],
      depth + 1,
      CollectionOrigin::Fresh,
    )));
  }
  if non_nullish.iter().all(|member| {
    member
      .flags()
      .intersects(TypeFlags::BooleanLiteral | TypeFlags::Boolean)
  }) {
    return ProjectedType::Bool;
  }
  // Any other union (literal unions, untagged object unions, ...) has
  // no single `ProjectedType`; it stays an extern type this slice.
  ProjectedType::Extern
}

pub(super) fn project_object(
  checker: &mut Checker,
  ty: P<Type>,
  depth: usize,
  origin: CollectionOrigin,
) -> ProjectedType {
  let object_flags = ty.object_flags();
  if !object_flags.intersects(ObjectFlags::Reference) {
    return ProjectedType::Extern;
  }
  if ty
    .target()
    .is_some_and(|target| target.object_flags().intersects(ObjectFlags::Tuple))
  {
    let elements: Vec<P<Type>> = checker.get_type_arguments(ty).to_vec();
    return ProjectedType::Tuple(
      elements
        .iter()
        .map(|&element| project_type(checker, element, depth + 1, CollectionOrigin::Fresh))
        .collect(),
    );
  }
  let Some(name) = type_symbol_name(ty) else {
    return ProjectedType::Extern;
  };
  let arguments: Vec<P<Type>> = checker.get_type_arguments(ty).to_vec();
  let mut argument = |index: usize| {
    arguments.get(index).map_or(ProjectedType::Unknown, |&arg| {
      project_type(checker, arg, depth + 1, CollectionOrigin::Fresh)
    })
  };
  // ADR-0024: only the probed value's own origin decides fresh vs
  // live; nested collections (type arguments) stay plain.
  let live = depth == 0 && origin == CollectionOrigin::Live;
  match name.as_str() {
    "Array" | "ReadonlyArray" =>
      if live {
        ProjectedType::JsArray(Box::new(argument(0)))
      } else {
        ProjectedType::Array(Box::new(argument(0)))
      },
    "Promise" | "PromiseLike" => ProjectedType::Promise(Box::new(argument(0))),
    "Map" | "ReadonlyMap" =>
      if live {
        ProjectedType::JsMap(Box::new(argument(0)), Box::new(argument(1)))
      } else {
        ProjectedType::Map(Box::new(argument(0)), Box::new(argument(1)))
      },
    "Set" | "ReadonlySet" => ProjectedType::Set(Box::new(argument(0))),
    _ => ProjectedType::Extern,
  }
}

/// The name of the type `ty` refers to (through its reference target,
/// or its alias), if any.
pub(super) fn type_symbol_name(ty: P<Type>) -> Option<String> {
  if let Some(alias) = ty.alias()
    && let Some(symbol) = alias.symbol()
  {
    return Some(symbol.name().to_owned());
  }
  let target = if ty.object_flags().intersects(ObjectFlags::Reference) {
    ty.target().unwrap_or(ty)
  } else {
    ty
  };
  target
    .symbol()
    .or_else(|| ty.symbol())
    .map(|symbol| symbol.name().to_owned())
}
