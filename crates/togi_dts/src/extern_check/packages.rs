use std::path::{Path, PathBuf};

use togi_types::{Type, TypeData};

/// Whether `ty` has no opaque hole (no `Extern`/`Unknown`/free
/// variable/parameter anywhere), so a cast through it is exact.
pub(super) fn is_concrete(ty: &Type) -> bool {
  is_concrete_depth(ty, 0)
}

pub(super) fn is_concrete_depth(ty: &Type, depth: usize) -> bool {
  if depth > 64 {
    return false;
  }
  match ty.data() {
    TypeData::Unknown | TypeData::Extern | TypeData::Var(_) | TypeData::Param { .. } => false,
    TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "Ref" => args
      .first()
      .is_some_and(|a| is_concrete_depth(a, depth + 1)),
    // `Jsx` is concrete: its shadow spelling is the `ReactNode`
    // union over the global `JSX` namespace (see `ts_type`), so
    // boundaries against it are checkable; with no JSX types
    // installed the namespace diagnostics are filtered in mapping.
    TypeData::Nominal { args, .. } => args.iter().all(|a| is_concrete_depth(a, depth + 1)),
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
      is_concrete_depth(elem, depth + 1),
    TypeData::Map(key, value) =>
      is_concrete_depth(key, depth + 1) && is_concrete_depth(value, depth + 1),
    TypeData::Tuple(elems) | TypeData::Union(elems) =>
      elems.iter().all(|e| is_concrete_depth(e, depth + 1)),
    TypeData::Function { params, ret, .. } =>
      params.iter().all(|p| is_concrete_depth(p, depth + 1)) && is_concrete_depth(ret, depth + 1),
    TypeData::Record { fields, .. } => fields.iter().all(|(_, f)| is_concrete_depth(f, depth + 1)),
    _ => true,
  }
}

/// Whether the shadow program can say everything togi knows about
/// `ty`: `Unknown` and type parameters are TypeScript's `unknown`,
/// but an `Extern` or an unsolved variable has no spelling.
pub(super) fn is_spellable(ty: &Type) -> bool {
  spellable_depth(ty, 0)
}

/// Whether `ty` is the unit type.
pub(super) fn is_unit(ty: &Type) -> bool {
  matches!(ty.data(), TypeData::Unit)
}

/// `ty` with a unit type discarded: a `-> ()` tail/branch discards
/// its trailing value (S5), so no shadow boundary may check that
/// value against `void`. Explicit `return <expr>` positions keep
/// their unit type (callers there do not use this helper).
pub(super) fn discard_unit(ty: Option<Type>) -> Option<Type> {
  ty.filter(|ty| !is_unit(ty))
}

/// Whether a boundary against `ty` can reject anything.
pub(super) fn is_checkable(ty: &Type) -> bool {
  !matches!(ty.data(), TypeData::Unknown | TypeData::Param { .. }) && is_spellable(ty)
}

fn spellable_depth(ty: &Type, depth: usize) -> bool {
  let all = |types: &[Type]| types.iter().all(|ty| spellable_depth(ty, depth + 1));
  if depth > 64 {
    return false;
  }
  match ty.data() {
    TypeData::Extern | TypeData::Var(_) => false,
    TypeData::Nominal { args, .. } => all(args),
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
      spellable_depth(elem, depth + 1),
    TypeData::Map(key, value) =>
      spellable_depth(key, depth + 1) && spellable_depth(value, depth + 1),
    TypeData::Tuple(elems) | TypeData::Union(elems) => all(elems),
    TypeData::Function { params, ret, .. } => all(params) && spellable_depth(ret, depth + 1),
    TypeData::Record { fields, .. } => fields
      .iter()
      .all(|(_, field)| spellable_depth(field, depth + 1)),
    _ => true,
  }
}

/// Whether the package of a bare `spec` is installed in a
/// `node_modules` on the way up from `containing_file`.
pub(super) fn is_installed(containing_file: &Path, spec: &str) -> bool {
  let bare = spec.strip_prefix("node:").unwrap_or(spec);
  if is_node_builtin(bare.split('/').next().unwrap_or(bare)) {
    return false;
  }
  let Some((package, _)) = togi_types::split_bare(spec) else {
    return false;
  };
  containing_file
    .ancestors()
    .skip(1)
    .any(|dir| dir.join("node_modules").join(&package).is_dir())
}

/// Exports of a `.d.ts` text that are type declarations
/// (`export interface X`, `export type X`).
pub(super) fn exported_type_names(dts: &str) -> Vec<String> {
  let mut names = Vec::new();
  for line in dts.lines() {
    let trimmed = line.trim();
    for prefix in ["export interface ", "export type "] {
      if let Some(rest) = trimmed.strip_prefix(prefix) {
        let name: String = rest
          .chars()
          .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
          .collect();
        if !name.is_empty() && !names.contains(&name) {
          names.push(name);
        }
      }
    }
  }
  names
}

/// Whether `spec` (bare or `node:`) resolves to declaration files
/// from `containing_file`, decided by `oxc_resolver`'s DTS resolution
/// (TypeScript bundler-mode semantics: `types` conditions, the
/// `types`/`typings` fields, `@types` fallback with scoped-name
/// mangling, and `typesVersions`). Node built-ins are typed by
/// `@types/node` when it is installed on the way up from the file.
pub(super) fn specifier_has_types(
  resolver: &oxc_resolver::Resolver,
  containing_file: &Path,
  spec: &str,
) -> bool {
  let bare = spec.strip_prefix("node:").unwrap_or(spec);
  let head = bare.split('/').next().unwrap_or(bare);
  if is_node_builtin(head) && has_types_node(containing_file) {
    return true;
  }
  // `resolve_dts` also succeeds through its JavaScript pass for
  // type-less packages; only a declaration (or TypeScript source)
  // counts as installed types.
  resolver
    .resolve_dts(containing_file, spec)
    .is_ok_and(|resolution| {
      resolution
        .path()
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext, "ts" | "tsx" | "mts" | "cts"))
    })
}

/// The declaration path `spec` resolves to, when it resolves to
/// TypeScript at all. The shadow program imports this path
/// directly: TypeScript's own resolution ignores a top-level
/// `types` field beside an `exports` map, so the bare specifier
/// would report TS7016 for a package togi could resolve.
pub(super) fn resolved_declaration(
  resolver: &oxc_resolver::Resolver,
  containing_file: &Path,
  spec: &str,
) -> Option<PathBuf> {
  let resolution = resolver.resolve_dts(containing_file, spec).ok()?;
  let path = resolution.path();
  let is_types = path
    .extension()
    .and_then(|ext| ext.to_str())
    .is_some_and(|ext| matches!(ext, "ts" | "tsx" | "mts" | "cts"));
  is_types.then(|| path.to_path_buf())
}

fn has_types_node(containing_file: &Path) -> bool {
  let mut current = containing_file.parent();
  while let Some(dir) = current {
    if dir.join("node_modules/@types/node").is_dir() {
      return true;
    }
    current = dir.parent();
  }
  false
}

pub(super) fn is_node_builtin(name: &str) -> bool {
  matches!(
    name,
    "assert"
      | "buffer"
      | "child_process"
      | "cluster"
      | "console"
      | "constants"
      | "crypto"
      | "dgram"
      | "dns"
      | "domain"
      | "events"
      | "fs"
      | "http"
      | "http2"
      | "https"
      | "inspector"
      | "module"
      | "net"
      | "os"
      | "path"
      | "perf_hooks"
      | "process"
      | "punycode"
      | "querystring"
      | "readline"
      | "repl"
      | "stream"
      | "string_decoder"
      | "sys"
      | "timers"
      | "tls"
      | "trace_events"
      | "tty"
      | "url"
      | "util"
      | "v8"
      | "vm"
      | "wasi"
      | "worker_threads"
      | "zlib"
  )
}

#[cfg(test)]
mod tests {
  use std::path::{Path, PathBuf};

  use super::specifier_has_types;

  fn resolver() -> oxc_resolver::Resolver {
    oxc_resolver::Resolver::new(oxc_resolver::ResolveOptions {
      condition_names: vec!["import".to_owned(), "default".to_owned()],
      ..oxc_resolver::ResolveOptions::default()
    })
  }

  fn project(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "togi-dts-packages-test-{tag}-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).expect("create project");
    std::fs::write(root.join("src/main.tg"), "fn main() = 1\n").expect("write main");
    root
  }

  fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
    std::fs::write(path, text).expect("write fixture");
  }

  #[test]
  fn exports_types_condition_resolves() {
    let root = project("exports");
    write(
      &root,
      "node_modules/pkg/package.json",
      "{\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"default\":\"./index.js\"}}}",
    );
    write(
      &root,
      "node_modules/pkg/index.d.ts",
      "export declare const x: number;\n",
    );
    write(&root, "node_modules/pkg/index.js", "export const x = 1;\n");
    let containing = root.join("src/main.tg");
    assert!(specifier_has_types(&resolver(), &containing, "pkg"));
    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn description_mentioning_dts_is_not_types() {
    // The old heuristic grepped package.json for ".d.ts"; a description
    // mentioning it must not count as installed types.
    let root = project("false-positive");
    write(
      &root,
      "node_modules/pkg/package.json",
      "{\"description\":\"ships no .d.ts files\",\"main\":\"index.js\"}",
    );
    write(&root, "node_modules/pkg/index.js", "export const x = 1;\n");
    let containing = root.join("src/main.tg");
    assert!(!specifier_has_types(&resolver(), &containing, "pkg"));
    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn scoped_at_types_and_subpath_exports_resolve() {
    let root = project("scoped");
    write(
      &root,
      "node_modules/@types/scope__pkg/index.d.ts",
      "export declare const x: number;\n",
    );
    write(
      &root,
      "node_modules/pkg/package.json",
      "{\"exports\":{\".\":\"./index.js\",\"./sub\":\"./lib/sub.d.ts\"}}",
    );
    write(&root, "node_modules/pkg/index.js", "export const x = 1;\n");
    write(
      &root,
      "node_modules/pkg/lib/sub.d.ts",
      "export declare const y: number;\n",
    );
    let containing = root.join("src/main.tg");
    assert!(specifier_has_types(&resolver(), &containing, "@scope/pkg"));
    assert!(specifier_has_types(&resolver(), &containing, "pkg/sub"));
    assert!(!specifier_has_types(&resolver(), &containing, "pkg/other"));
    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn node_builtin_needs_types_node() {
    let root = project("builtin");
    let containing = root.join("src/main.tg");
    assert!(!specifier_has_types(&resolver(), &containing, "node:fs"));
    write(
      &root,
      "node_modules/@types/node/package.json",
      "{\"name\":\"@types/node\",\"types\":\"index.d.ts\"}",
    );
    write(
      &root,
      "node_modules/@types/node/index.d.ts",
      "declare module \"fs\" {}\n",
    );
    assert!(specifier_has_types(&resolver(), &containing, "node:fs"));
    assert!(specifier_has_types(&resolver(), &containing, "fs/promises"));
    let _ = std::fs::remove_dir_all(&root);
  }
}
