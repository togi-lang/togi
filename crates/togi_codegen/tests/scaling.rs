//! Compile time grows with the size of a module, not with its square.

use std::{
  fmt::Write as _,
  time::{Duration, Instant},
};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn source(functions: usize) -> String {
  let mut source =
    "struct P { x: Int, tags: Array<String> }\nenum Shape { Circle { r: Int }, Square { w: Int } }\n"
      .to_owned();
  for index in 0 .. functions {
    write!(
      source,
      "fn area{index}(s: Shape, ps: Array<P>) -> Int {{
  let base = match s {{ Shape::Circle {{ r }} => r, Shape::Square {{ w }} => w * w }}
  let mut out = ps.filter(p => p.x > {index})
  if out.length > 1 {{ out[0].x += base }}
  out.reduce((sum, p) => sum + p.x, 0)
}}\n"
    )
    .expect("writing to a string");
  }
  source
}

fn compile_time(functions: usize) -> Duration {
  let source = source(functions);
  let started = Instant::now();
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source, FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert_eq!(diagnostics.len(), 0, "{diagnostics:?}");
  assert!(togi_codegen::emit_js(&db, package, file).code.is_some());
  assert!(togi_dts::emit_dts(&db, package, file).is_some());
  started.elapsed()
}

#[test]
fn compile_time_is_not_quadratic() {
  // Eight times the code: 8 when linear, 64 when quadratic. Load on the
  // machine changes over time, so small and large runs alternate, and one
  // quiet moment for each is enough.
  let (mut small, mut large) = (Duration::MAX, Duration::MAX);
  for _ in 0 .. 5 {
    small = small.min(compile_time(40));
    large = large.min(compile_time(320));
    if large < small * 20 {
      break;
    }
  }
  println!("40 functions: {small:?}, 320: {large:?}");
  assert!(
    large < small * 36,
    "40 functions took {small:?}, 320 took {large:?}"
  );
}
