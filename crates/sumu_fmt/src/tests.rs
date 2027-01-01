use super::{FileKind, NAME, format_source, name, togi_db_name, togi_syntax_name};

#[test]
fn import_meta_formats_without_spaces() {
  let formatted = format_source("fn f() -> String = import . meta . url\n", FileKind::Tg).unwrap();
  assert_eq!(formatted, "fn f() -> String = import.meta.url\n");
}

#[test]
fn name_is_stable() {
  assert_eq!(name(), "sumu_fmt");
  assert_eq!(NAME, "sumu_fmt");
  assert_eq!(togi_syntax_name(), "togi_syntax");
  assert_eq!(togi_db_name(), "togi_db");
}
