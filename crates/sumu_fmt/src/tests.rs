use super::{FileKind, NAME, format_source, name, togi_db_name, togi_syntax_name};

#[test]
fn import_meta_formats_without_spaces() {
  let formatted = format_source("fn f() -> String = import . meta . url\n", FileKind::Tg).unwrap();
  assert_eq!(formatted, "fn f() -> String = import.meta.url\n");
}

#[test]
fn handle_block_subject_formats_idempotently() {
  let messy = "fn total() {\nlet total = handle {\nlet mut sum = 0\nfor i in 0..5 {\nEmit::emit(i)\nsum += i\n}\nsum\n} {\nemit(x) => resume(())\n}\ntotal\n}\n";
  let expected = "fn total() {\n  let total = handle {\n    let mut sum = 0\n    for i in 0..5 {\n      Emit::emit(i)\n      sum += i\n    }\n    sum\n  } {\n    emit(x) => resume(())\n  }\n  total\n}\n";
  let formatted = format_source(messy, FileKind::Tg).unwrap();
  assert_eq!(formatted, expected);
  let reformatted = format_source(&formatted, FileKind::Tg).unwrap();
  assert_eq!(reformatted, formatted);
}

#[test]
fn name_is_stable() {
  assert_eq!(name(), "sumu_fmt");
  assert_eq!(NAME, "sumu_fmt");
  assert_eq!(togi_syntax_name(), "togi_syntax");
  assert_eq!(togi_db_name(), "togi_db");
}
