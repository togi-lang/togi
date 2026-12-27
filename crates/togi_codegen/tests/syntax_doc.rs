//! The syntax reference (`docs/syntax.md`) and the cheatsheet
//! (`docs/cheatsheet.md`) are checked against the compiler with the
//! same harness and the same fence kinds, so neither doc can drift:
//! every fenced `togi` block must parse without diagnostics, every
//! `togi build` block must also compile with `emit_js` without
//! diagnostics, and every `togi error` block must produce at least
//! one diagnostic. `docs/syntax.md` is a `.tg` reference; the
//! cheatsheet covers `.tgx` too (§11 is JSX), so its blocks parse
//! with the `.tgx` grammar, a superset of `.tg`.

use std::{fs, path::Path};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::{FileKind, parse};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockKind {
  Parse,
  Build,
  Error,
}

struct Block {
  kind: BlockKind,
  source: String,
  start_line: usize,
}

/// Extracts the `togi` fenced blocks from the reference, in order.
/// Any other fence is skipped; an unknown `togi` tag or an unclosed
/// fence is a test failure, so a typo cannot silently drop a block.
fn blocks(markdown: &str, label: &str) -> Vec<Block> {
  let mut found = Vec::new();
  let mut current: Option<Block> = None;
  let mut in_other_fence = false;
  for (index, line) in markdown.lines().enumerate() {
    let trimmed = line.trim();
    if let Some(block) = &mut current {
      if trimmed == "```" {
        let done = current.take().expect("current block taken once");
        found.push(done);
      } else {
        block.source.push_str(line);
        block.source.push('\n');
      }
      continue;
    }
    if in_other_fence {
      if trimmed == "```" {
        in_other_fence = false;
      }
      continue;
    }
    let Some(info) = trimmed.strip_prefix("```") else {
      continue;
    };
    let info = info.trim();
    if info == "togi" || info.starts_with("togi ") {
      let kind = match info {
        "togi" => BlockKind::Parse,
        "togi build" => BlockKind::Build,
        "togi error" => BlockKind::Error,
        other => panic!("{label}:{}: unknown togi fence tag {other:?}", index + 1),
      };
      current = Some(Block {
        kind,
        source: String::new(),
        start_line: index + 1,
      });
    } else {
      in_other_fence = true;
    }
  }
  assert!(
    current.is_none(),
    "{label}: unclosed togi fence at end of file"
  );
  found
}

fn rendered(diagnostics: &[togi_db::Diagnostic], source: &str, label: &str) -> String {
  diagnostics
    .iter()
    .map(|diagnostic| diagnostic.render(label, source))
    .collect()
}

fn module(source: &str, label: &str, kind: FileKind) -> (Database, Package, SourceFile) {
  let db = Database::default();
  let file = SourceFile::new(&db, label.to_owned(), source.to_owned(), kind);
  let package = Package::new(&db, String::new(), vec![file]);
  (db, package, file)
}

fn check_doc(relative: &str, kind: FileKind, require_errors: bool) {
  let path = Path::new(env!("CARGO_MANIFEST_DIR"))
    .join("../..")
    .join(relative);
  let label = Path::new(relative)
    .file_name()
    .expect("doc path has a file name")
    .to_string_lossy()
    .into_owned();
  let markdown =
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
  let found = blocks(&markdown, &label);
  assert!(!found.is_empty(), "{relative} has no togi blocks");
  let mut builds = 0_usize;
  let mut errors = 0_usize;
  let mut failures: Vec<String> = Vec::new();
  for (number, block) in found.iter().enumerate() {
    let block_label = format!(
      "{relative} block {} (line {})",
      number + 1,
      block.start_line
    );
    let parsed = parse(&block.source, kind);
    let (db, package, file) = module(&block.source, &label, kind);
    let diagnostics = togi_types::module_diagnostics(&db, package, file);
    match block.kind {
      BlockKind::Error => {
        errors += 1;
        if !parsed.has_errors() && diagnostics.is_empty() {
          failures.push(format!(
            "{block_label} is marked `togi error` but produces no diagnostic:\n{}",
            block.source
          ));
        }
      },
      BlockKind::Parse | BlockKind::Build => {
        if parsed.has_errors() {
          failures.push(format!(
            "{block_label} must parse without diagnostics, got:\n{}\nblock:\n{}",
            parsed
              .diagnostics()
              .iter()
              .map(|diagnostic| diagnostic.render(&label, &block.source))
              .collect::<String>(),
            block.source
          ));
          continue;
        }
        if block.kind == BlockKind::Build {
          builds += 1;
          if !diagnostics.is_empty() {
            failures.push(format!(
              "{block_label} is marked `togi build` but does not compile cleanly, got:\n{}\nblock:\n{}",
              rendered(&diagnostics, &block.source, &label),
              block.source
            ));
          } else if togi_codegen::emit_js(&db, package, file).code.is_none() {
            failures.push(format!(
              "{block_label} is marked `togi build` but emits no code:\n{}",
              block.source
            ));
          }
        }
      },
    }
  }
  assert!(
    failures.is_empty(),
    "{} doc block failure(s):\n{}",
    failures.len(),
    failures.join("\n---\n")
  );
  assert!(builds > 0, "{relative} has no `togi build` blocks");
  if require_errors {
    assert!(errors > 0, "{relative} has no `togi error` blocks");
  }
}

#[test]
fn syntax_doc_blocks_match_the_compiler() {
  check_doc("docs/syntax.md", FileKind::Tg, true);
}

#[test]
fn cheatsheet_doc_blocks_match_the_compiler() {
  check_doc("docs/cheatsheet.md", FileKind::Tgx, false);
}
