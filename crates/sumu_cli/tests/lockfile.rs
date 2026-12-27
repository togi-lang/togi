//! `togi.lock` (ADR-0033) is enforced by every command that runs or
//! verifies a program, not only by `build` and `check`.

use std::{env, fs, path::Path, process::Command};

fn write(root: &Path, rel: &str, text: &str) {
  let path = root.join(rel);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

fn sumu(dir: &Path, args: &[&str]) -> (i32, String) {
  let output = Command::new(env!("CARGO_BIN_EXE_sumu"))
    .current_dir(dir)
    .env("TOGI_Z3_BIN", "/nonexistent-togi-z3-for-tests")
    .args(args)
    .output()
    .unwrap();
  (
    output.status.code().unwrap_or(-1),
    format!(
      "{}{}",
      String::from_utf8_lossy(&output.stdout),
      String::from_utf8_lossy(&output.stderr)
    ),
  )
}

#[test]
fn drifted_dependency_stops_run_test_and_verify() {
  let dts = "/** @togi-interface 1 */\n\n\
    /** @togi fn double(x: Int) -> Int */\n\
    export function double(x: number): number;\n";
  let app = env::temp_dir().join(format!("sumu-cli-lockfile-{}", std::process::id()));
  let _ = fs::remove_dir_all(&app);
  write(
    &app,
    "package.json",
    "{ \"name\": \"app\", \"type\": \"module\" }\n",
  );
  write(
    &app,
    "node_modules/dep/package.json",
    "{ \"name\": \"dep\", \"version\": \"1.0.0\", \"type\": \"module\", \
     \"types\": \"./index.d.ts\", \"main\": \"./index.js\" }\n",
  );
  write(&app, "node_modules/dep/index.d.ts", dts);
  write(
    &app,
    "node_modules/dep/index.js",
    "export function double(x) { return x * 2; }\n",
  );
  write(
    &app,
    "src/main.tg",
    "import { double } from 'dep'\n\nconsole.log(double(21))\n",
  );
  let (status, output) = sumu(&app, &["build", "."]);
  assert_eq!(status, 0, "{output}");
  assert!(app.join("togi.lock").is_file());

  let commands: &[&[&str]] = &[
    &["run", "src/main.tg"],
    &["run", "--record", "t.jsonl", "src/main.tg"],
    &["test", "src/main.tg"],
    &["test", "."],
    &["verify", "src/main.tg"],
    &["verify", "."],
  ];
  for args in commands {
    let (_status, output) = sumu(&app, args);
    assert!(!output.contains("togi.lock"), "{args:?}: {output}");
  }
  write(
    &app,
    "node_modules/dep/index.d.ts",
    &dts.replace("double(x: Int)", "double(x: Int) "),
  );
  for args in commands {
    let (status, output) = sumu(&app, args);
    assert_eq!(status, 2, "{args:?}: {output}");
    assert!(output.contains("togi.lock drift"), "{args:?}: {output}");
  }
  let _ = fs::remove_dir_all(&app);
}
