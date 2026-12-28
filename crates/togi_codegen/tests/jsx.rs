//! JSX (`.tgx`, ADR-0018): elements lower to HIR, type as `Jsx`, and
//! emit standard automatic-runtime calls (`_jsx`/`_jsxs`/`_Fragment`
//! from `react/jsx-runtime`) — never a custom helper.

use std::{env, fs, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn module(name: &str, source: &str) -> (Database, Package, SourceFile) {
  let db = Database::default();
  let file = SourceFile::new(&db, name.to_owned(), source.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, String::new(), vec![file]);
  (db, package, file)
}

fn emit(name: &str, source: &str) -> String {
  let (db, package, file) = module(name, source);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "{name} must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render(name, source))
      .collect::<String>()
  );
  togi_codegen::emit_js(&db, package, file)
    .code
    .unwrap_or_else(|| panic!("{name} must emit code"))
}

#[test]
fn jsx_import_source_comes_from_the_nearest_tsconfig() {
  let dir = env::temp_dir().join(format!("togi-jsx-import-source-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  // JSONC: comments and a trailing comma are tolerated.
  fs::write(
    dir.join("tsconfig.json"),
    "{\n  // project config\n  \"compilerOptions\": {\n    \"jsxImportSource\": \"preact\",\n  },\n}\n",
  )
  .unwrap();
  let name = dir.join("main.tgx").to_string_lossy().into_owned();
  let source = "export fn Badge() -> Jsx = <span>hi</span>\n";
  let db = togi_db::Database::default();
  let file = togi_db::SourceFile::new(&db, name.clone(), source.to_owned(), FileKind::Tgx);
  let package = togi_db::Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render(&name, source))
      .collect::<String>()
  );
  let code = togi_codegen::emit_js(&db, package, file)
    .code
    .unwrap_or_else(|| panic!("must emit code"));
  assert!(
    code.contains("from 'preact/jsx-runtime';"),
    "jsxImportSource must drive the runtime import:\n{code}"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn jsx_elements_use_the_automatic_runtime() {
  let code = emit(
    "badge.tgx",
    "\
export struct Props { title: String, count: Int }

export fn Badge({ title, count }: Props) -> Jsx {
  <div className=\"badge\">
    <h1>{title}</h1>
    <span>{count}</span>
  </div>
}
",
  );
  assert!(
    code.contains("import { jsx as _jsx, jsxs as _jsxs } from 'react/jsx-runtime';"),
    "only the used helpers are imported:\n{code}"
  );
  assert!(
    !code.contains("_Fragment") && !code.contains("Fragment as"),
    "no fragment helper without a fragment:\n{code}"
  );
  assert!(
    code.contains("_jsxs('div'") && code.contains("className: 'badge'"),
    "the root element is a jsxs call with its attribute prop:\n{code}"
  );
  assert!(
    code.contains("children: [_jsx('h1', { children: title }), _jsx('span', { children: count })]"),
    "two children become an array under jsxs; one child each under jsx:\n{code}"
  );
  // No custom runtime helpers are invented.
  assert!(
    !code.contains("function _jsx") && !code.contains("createElement"),
    "emission must not define its own JSX helper:\n{code}"
  );
}

#[test]
fn jsx_components_fragments_key_spread_and_boolean_attrs() {
  let code = emit(
    "page.tgx",
    "\
export struct Props { title: String }

fn Badge({ title }: Props) -> Jsx = <span>{title}</span>

let UI = { Card: Badge }

export fn Page(title: String, rest: Props) -> Jsx {
  <>
    <Badge title={title} key=\"b\" />
    <UI.Card title={title} />
    <input disabled />
    <section {...rest}>
      hello
      brave {title}
    </section>
  </>
}
",
  );
  assert!(
    code.contains(
      "import { jsx as _jsx, jsxs as _jsxs, Fragment as _Fragment } from 'react/jsx-runtime';"
    ),
    "all three helpers are used here:\n{code}"
  );
  assert!(
    code.contains("_jsxs(_Fragment, { children: ["),
    "the fragment prefixes the tree:\n{code}"
  );
  assert!(
    code.contains("_jsx(Badge, { title }, 'b')"),
    "key is the third argument, not a prop:\n{code}"
  );
  assert!(
    !code.contains("key: 'b'"),
    "key must not appear in props:\n{code}"
  );
  assert!(
    code.contains("_jsx(UI.Card, { title })"),
    "a member tag is a component reference:\n{code}"
  );
  assert!(
    code.contains("_jsx('input', { disabled: true })"),
    "a shorthand boolean attribute is true:\n{code}"
  );
  assert!(
    code.contains("...rest"),
    "a spread attribute spreads into props:\n{code}"
  );
  assert!(
    code.contains("children: ['hello brave ', title]"),
    "collapsed JSX text (trailing space kept) and the expression child:\n{code}"
  );
}

#[test]
fn jsx_text_whitespace_and_single_child() {
  let code = emit(
    "text.tgx",
    "\
export fn Note() -> Jsx {
  <p>
    hello
    brave new
    world
  </p>
}
",
  );
  assert!(
    code.contains("_jsx('p', { children: 'hello brave new world' })"),
    "indentation whitespace collapses to single spaces:\n{code}"
  );
  assert!(
    code.contains("import { jsx as _jsx } from 'react/jsx-runtime';"),
    "a one-child element needs only _jsx:\n{code}"
  );
}

#[test]
fn jsx_child_effects_propagate() {
  let source = "\
export effect Log { fn log(message: String) -> () }

fn shout(message: String) -> String with Log {
  log(message)
  message
}

export fn Badge(title: String) -> Jsx with Log {
  <h1>{shout(title)}</h1>
}
";
  emit("effect.tgx", source);

  // Without the declared row the same body is a type error: the effect
  // inside the JSX child is checked, not skipped.
  let undeclared = source.replace(") -> Jsx with Log {", ") -> Jsx {");
  let (db, package, file) = module("effect.tgx", &undeclared);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    !diagnostics.is_empty(),
    "an undeclared effect inside a JSX child must be reported"
  );
}

const EFFECTFUL_COMPONENT: &str = "\
export effect Log { fn log(message: String) -> () }\n\
export struct Props { title: String }\n\
export fn LoggerBadge({ title }: Props) -> Jsx with Log {\n\
  log(title)\n\
  <span>{title}</span>\n\
}\n\
";

#[test]
fn jsx_component_effects_propagate() {
  // Rendering an effectful component is an implicit call: without the
  // declared row on the enclosing function it is a compile error,
  // exactly like calling the component directly.
  let source =
    format!("{EFFECTFUL_COMPONENT}export fn App() -> Jsx {{\n  <LoggerBadge title='hi' />\n}}\n");
  let (db, package, file) = module("effectful.tgx", &source);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  let rendered: String = diagnostics
    .iter()
    .map(|d| d.render("effectful.tgx", &source))
    .collect();
  assert!(
    rendered.contains("missing-effects") && rendered.contains("performs effects Log"),
    "a JSX component's Log row must propagate to App:\n{rendered}"
  );
  // Declaring the row makes the same body compile.
  let declared = source.replace(") -> Jsx {", ") -> Jsx with Log {");
  emit("effectful.tgx", &declared);
  // A native row (`Js`) propagates the same way.
  let js_source = "\
export struct Props { title: String }\n\
export fn JsBadge({ title }: Props) -> Jsx with Js {\n\
  console.log(title)\n\
  <span>{title}</span>\n\
}\n\
export fn App() -> Jsx {\n\
  <JsBadge title='hi' />\n\
}\n\
";
  let (db, package, file) = module("js-badge.tgx", js_source);
  let rendered: String = togi_types::module_diagnostics(&db, package, file)
    .iter()
    .map(|d| d.render("js-badge.tgx", js_source))
    .collect();
  assert!(
    rendered.contains("missing-effects") && rendered.contains("performs effects Js"),
    "a JSX component's Js row must propagate to App:\n{rendered}"
  );
}

#[test]
fn jsx_handled_component_effect_runs_on_node() {
  if env::var_os("PATH").is_none() {
    eprintln!("skipping jsx handled-component node test: no PATH");
    return;
  }
  let node = env::var_os("PATH")
    .and_then(|paths| {
      env::split_paths(&paths)
        .map(|dir| dir.join("node"))
        .find(|candidate| candidate.is_file())
    })
    .expect("node must be on PATH (the codegen fixture harness needs it too)");
  let source = format!(
    "{EFFECTFUL_COMPONENT}let UI = {{ Card: LoggerBadge }}\n\
     export fn App() -> Jsx with Js {{\n\
       handle <>\n\
         <LoggerBadge title='hi' />\n\
         <UI.Card title='hi' />\n\
       </> {{\n\
         log(message) => console.log(message)\n\
       }}\n\
     }}\n"
  );
  let code = emit("handled.tgx", &source);
  // Both tag shapes keep a stable component reference and carry the
  // handle's evidence as a `$h` prop (no wrapper arrow).
  assert!(
    code.contains("_jsx(LoggerBadge,") && code.contains("_jsx(UI.Card,"),
    "effectful JSX tags must be bare component references:\n{code}"
  );
  assert!(
    code.contains("$h") && !code.contains("=> LoggerBadge(") && !code.contains("=> UI.Card("),
    "evidence must travel in props, not a wrapper arrow:\n{code}"
  );
  assert!(
    code.contains("'$h' in $param0") || code.contains("\"$h\" in"),
    "the callee must unpack $h from props when called by a runtime:\n{code}"
  );
  let dir = env::temp_dir().join(format!("togi-jsx-handled-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  let react = dir.join("node_modules/react");
  fs::create_dir_all(&react).unwrap();
  fs::write(
    react.join("package.json"),
    "{\"name\":\"react\",\"version\":\"0.0.0\",\"private\":true,\"type\":\"module\",\
     \"exports\":{\".\":\"./index.js\",\"./jsx-runtime\":\"./jsx-runtime.js\"}}\n",
  )
  .unwrap();
  fs::write(
    react.join("index.js"),
    "export const Fragment = 'fragment'\n",
  )
  .unwrap();
  fs::write(
    react.join("jsx-runtime.js"),
    "\
export function jsx(type, props, key) {\n\
  return { type, props: props ?? {}, key: key ?? null }\n\
}\n\
export function jsxs(type, props, key) {\n\
  return jsx(type, props, key)\n\
}\n\
export const Fragment = 'fragment'\n",
  )
  .unwrap();
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  fs::write(dir.join("main.js"), &code).unwrap();
  fs::write(
    dir.join("driver.mjs"),
    "\
import { App } from './main.js'\n\
const el = App()\n\
for (const child of el.props.children) {\n\
  const inner = child.type(child.props)\n\
  console.log(inner.type, inner.props.children)\n\
}\n",
  )
  .unwrap();
  let output = Command::new(node)
    .arg("driver.mjs")
    .current_dir(&dir)
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  assert_eq!(
    output.status.code(),
    Some(0),
    "the handled component must run cleanly on node:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    stdout, "hi\nspan hi\nhi\nspan hi\n",
    "both components must perform Log through the handler"
  );
}

#[test]
fn jsx_emitted_js_renders_with_node() {
  let node = env::var_os("PATH")
    .and_then(|paths| {
      env::split_paths(&paths)
        .map(|dir| dir.join("node"))
        .find(|candidate| candidate.is_file())
    })
    .expect("node must be on PATH (the codegen fixture harness needs it too)");
  let code = emit(
    "main.tgx",
    "\
export struct Props { title: String, count: Int }

export fn Badge({ title, count }: Props) -> Jsx {
  <div className=\"badge\">
    <h1>{title}</h1>
    <span>{count}</span>
  </div>
}
",
  );
  let dir = env::temp_dir().join(format!("togi-jsx-node-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  let react = dir.join("node_modules/react");
  fs::create_dir_all(&react).unwrap();
  fs::write(
    react.join("package.json"),
    "{\"name\":\"react\",\"version\":\"0.0.0\",\"private\":true,\"type\":\"module\",\
     \"exports\":{\".\":\"./index.js\",\"./jsx-runtime\":\"./jsx-runtime.js\"}}\n",
  )
  .unwrap();
  fs::write(
    react.join("index.js"),
    "export const Fragment = 'fragment'\n",
  )
  .unwrap();
  fs::write(
    react.join("jsx-runtime.js"),
    "\
export function jsx(type, props, key) {
  return { type, props: props ?? {}, key: key ?? null }
}
export function jsxs(type, props, key) {
  return jsx(type, props, key)
}
export const Fragment = 'fragment'
",
  )
  .unwrap();
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  fs::write(dir.join("main.js"), &code).unwrap();
  fs::write(
    dir.join("driver.mjs"),
    "\
import { Badge } from './main.js'
function render(node) {
  if (node === null || typeof node !== 'object') return String(node)
  const children = node.props?.children
  const inner = Array.isArray(children)
    ? children.map(render).join('')
    : children === undefined ? '' : render(children)
  const attrs = node.props?.className !== undefined ? ` class=\"${node.props.className}\"` : ''
  return `<${node.type}${attrs}>${inner}</${node.type}>`
}
console.log(render(Badge({ title: 'Hi', count: 3 })))
",
  )
  .unwrap();
  let output = Command::new(node)
    .arg("driver.mjs")
    .current_dir(&dir)
    .output()
    .unwrap();
  assert_eq!(
    output.status.code(),
    Some(0),
    "node must run the emitted module:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    String::from_utf8_lossy(&output.stdout).trim(),
    "<div class=\"badge\"><h1>Hi</h1><span>3</span></div>",
    "the fixture tree renders its golden markup"
  );
}

#[test]
fn jsx_effectful_component_uses_stable_reference_with_h_prop() {
  let source = format!(
    "{EFFECTFUL_COMPONENT}export fn App() -> Jsx with Log {{\n  <LoggerBadge title='hi' />\n}}\n"
  );
  let code = emit("stable.tgx", &source);
  assert!(
    code.contains("_jsx(LoggerBadge,") && code.contains("$h"),
    "effectful tag must be a bare reference carrying $h in props:\n{code}"
  );
  assert!(
    !code.contains("=> LoggerBadge("),
    "no inline wrapper arrow may break reconciliation:\n{code}"
  );
  assert!(
    code.contains("'$h' in $param0") && code.contains("...$param0"),
    "callee must unpack and strip $h from props:\n{code}"
  );
}

#[test]
fn jsx_preserve_emits_native_jsx_without_runtime() {
  let dir = env::temp_dir().join(format!("togi-jsx-preserve-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(
    dir.join("tsconfig.json"),
    "{ \"compilerOptions\": { \"jsx\": \"preserve\", \"jsxImportSource\": \"solid-js\" } }\n",
  )
  .unwrap();
  let name = dir.join("main.tgx").to_string_lossy().into_owned();
  let source = format!(
    "{EFFECTFUL_COMPONENT}export fn App() -> Jsx with Log {{\n  <LoggerBadge title='hi' />\n}}\n"
  );
  let db = Database::default();
  let file = SourceFile::new(&db, name, source, FileKind::Tgx);
  let package = Package::new(&db, String::new(), vec![file]);
  let out = togi_codegen::emit_js(&db, package, file);
  assert!(out.jsx_preserved, "preserve output must flag jsx_preserved");
  assert_eq!(out.extension(), "jsx");
  let code = out.code.unwrap_or_else(|| panic!("must emit code"));
  assert!(
    code.contains("<LoggerBadge") && code.contains("$h={$h}"),
    "preserve must emit native JSX with $h attribute:\n{code}"
  );
  assert!(
    !code.contains("jsx-runtime") && !code.contains("_jsx("),
    "preserve must not use the automatic runtime:\n{code}"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn jsx_preserve_escapes_text_and_string_attributes_losslessly() {
  let dir = env::temp_dir().join(format!("togi-jsx-preserve-escape-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(
    dir.join("tsconfig.json"),
    "{ \"compilerOptions\": { \"jsx\": \"preserve\" } }\n",
  )
  .unwrap();
  let name = dir.join("main.tgx").to_string_lossy().into_owned();
  let source =
    "export fn App() -> Jsx = <div title=\"say &quot;hi&quot;\">&lt;x&gt; &#123;y&#125;</div>\n";
  let db = Database::default();
  let file = SourceFile::new(&db, name.clone(), source.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render(&name, source))
      .collect::<String>()
  );
  let code = togi_codegen::emit_js(&db, package, file)
    .code
    .unwrap_or_else(|| panic!("must emit code"));
  // Decoded characters must travel as JS string literals in expression
  // containers, never as raw JSX text/attribute content that a
  // downstream parser would reinterpret (`<x>` element, `{y}` container).
  assert!(
    code.contains("title={'say \"hi\"'}") || code.contains("title={\"say \\\"hi\\\"\"}"),
    "attribute with quotes must use an expression container:\n{code}"
  );
  assert!(
    code.contains("{'<x> {y}'}") || code.contains("{\"<x> {y}\"}"),
    "text with angle/brace chars must use an expression container:\n{code}"
  );
  assert!(
    !code.contains("title='say \"hi\"'") && !code.contains("title=\"say \"hi\"\""),
    "attribute must not be emitted as a raw string literal:\n{code}"
  );
  assert!(
    !code.contains("><x>") && !code.contains(">{y}<"),
    "text must not appear as raw JSX markup:\n{code}"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn jsx_stable_evidence_runs_and_strips_on_node() {
  if env::var_os("PATH").is_none() {
    eprintln!("skipping jsx stable-evidence node test: no PATH");
    return;
  }
  let node = env::var_os("PATH")
    .and_then(|paths| {
      env::split_paths(&paths)
        .map(|dir| dir.join("node"))
        .find(|candidate| candidate.is_file())
    })
    .expect("node must be on PATH (the codegen fixture harness needs it too)");
  let source = "\
export effect Log { fn log(message: String) -> () }\n\
export struct Props { title: String }\n\
export fn LoggerBadge({ title }: Props) -> Jsx with Log {\n\
  log(title)\n\
  <span>{title}</span>\n\
}\n\
export fn Wrapper(props: Props) -> Jsx with Log {\n\
  log(props.title)\n\
  <div {...props} />\n\
}\n\
export fn App() -> Jsx with Js {\n\
  handle <>\n\
    <LoggerBadge title='hi' />\n\
    <Wrapper title='yo' />\n\
  </> {\n\
    log(message) => console.log(message)\n\
  }\n\
}\n";
  let code = emit("stable-node.tgx", source);
  let dir = env::temp_dir().join(format!("togi-jsx-stable-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  let react = dir.join("node_modules/react");
  fs::create_dir_all(&react).unwrap();
  fs::write(
    react.join("package.json"),
    "{\"name\":\"react\",\"version\":\"0.0.0\",\"private\":true,\"type\":\"module\",\
     \"exports\":{\".\":\"./index.js\",\"./jsx-runtime\":\"./jsx-runtime.js\"}}\n",
  )
  .unwrap();
  fs::write(
    react.join("index.js"),
    "export const Fragment = 'fragment'\n",
  )
  .unwrap();
  fs::write(
    react.join("jsx-runtime.js"),
    "export function jsx(type, props, key) { return { type, props: props ?? {}, key: key ?? null } }\n\
     export function jsxs(type, props, key) { return jsx(type, props, key) }\n\
     export const Fragment = 'fragment'\n",
  )
  .unwrap();
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  fs::write(dir.join("main.js"), &code).unwrap();
  fs::write(
    dir.join("driver.mjs"),
    "\
import { App, LoggerBadge } from './main.js'\n\
const el = App()\n\
for (const child of el.props.children) {\n\
  const inner = child.type(child.props)\n\
  console.log(inner.type, JSON.stringify(inner.props))\n\
}\n\
const direct = LoggerBadge({ title: 'direct' }, { Log: { log: (m) => console.log('handled:' + m) } })\n\
console.log(direct.type, direct.props.children)\n",
  )
  .unwrap();
  let output = Command::new(node)
    .arg("driver.mjs")
    .current_dir(&dir)
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  assert_eq!(
    output.status.code(),
    Some(0),
    "stable-evidence module must run cleanly on node:\n{}\n{code}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(
    stdout.contains("span {\"children\":\"hi\"}"),
    "runtime ($h-in-props) call must work:\n{stdout}\n{code}"
  );
  assert!(
    stdout.contains("handled:direct") && stdout.contains("span direct"),
    "direct Tag(props, $h) call must keep working:\n{stdout}\n{code}"
  );
  assert!(
    stdout.contains("div {\"title\":\"yo\"}"),
    "{{...props}} must not leak $h onto the DOM element:\n{stdout}\n{code}"
  );
}

fn emit_tg(name: &str, source: &str) -> togi_codegen::EmitOutput {
  let db = Database::default();
  let file = SourceFile::new(&db, name.to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "{name} must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render(name, source))
      .collect::<String>()
  );
  togi_codegen::emit_js(&db, package, file)
}

#[test]
fn directive_prologue_precedes_synthesized_jsx_import() {
  let code = emit(
    "view.tgx",
    "'use client'\nexport fn Badge(title: String) -> Jsx = <span>{title}</span>\n",
  );
  let lines: Vec<&str> = code.lines().collect();
  assert_eq!(
    lines.first(),
    Some(&"'use client';"),
    "the directive must be line 1, before the synthesized import:\n{code}"
  );
  assert!(
    lines
      .get(1)
      .is_some_and(|line| line.starts_with("import { jsx as _jsx }")),
    "the jsx-runtime import follows the directive:\n{code}"
  );
}

#[test]
fn directive_prologue_emits_bare_in_tg() {
  let output = emit_tg(
    "main.tg",
    "'use client'\nexport fn add(a: Int, b: Int) -> Int = a + b\n",
  );
  let code = output.code.expect("must emit code");
  assert_eq!(
    code.lines().next(),
    Some("'use client';"),
    "the .tg directive must be a bare line-1 directive, not parenthesized:\n{code}"
  );
  assert!(
    !code.contains("('use client')"),
    "a parenthesized string is not a directive:\n{code}"
  );
}

#[test]
fn parenthesized_directive_source_emits_bare() {
  let output = emit_tg(
    "main.tg",
    "('use client')\nexport fn add(a: Int, b: Int) -> Int = a + b\n",
  );
  let code = output.code.expect("must emit code");
  assert_eq!(
    code.lines().next(),
    Some("'use client';"),
    "a parenthesized leading string must emit as a bare directive:\n{code}"
  );
}

#[test]
fn maximal_leading_strings_lift_and_stray_string_stays() {
  let output = emit_tg(
    "main.tg",
    "'use client'\n'say \"hi\"'\nexport fn add(a: Int, b: Int) -> Int = a + b\n'after'\n",
  );
  let code = output.code.expect("must emit code");
  let lines: Vec<&str> = code.lines().collect();
  assert_eq!(lines.first(), Some(&"'use client';"), "{code}");
  assert_eq!(lines.get(1), Some(&"'say \"hi\"';"), "{code}");
  let fn_at = code.find("export function add").expect("fn emitted");
  let stray_at = code
    .find("'after';")
    .expect("stray string stays a statement");
  assert!(
    fn_at < stray_at,
    "a non-leading string must not be lifted ahead of the function:\n{code}"
  );
  assert!(
    !code.contains("('after')") && !code.contains("('use client')"),
    "no directive candidate may be parenthesized:\n{code}"
  );
}

#[test]
fn directive_source_map_points_at_the_source_string() {
  let output = emit_tg(
    "main.tg",
    "'use client'\nexport fn add(a: Int, b: Int) -> Int = a + b\n",
  );
  let map: serde_json::Value =
    serde_json::from_str(&output.source_map.expect("source map present"))
      .expect("source map is JSON");
  let mappings = map["mappings"].as_str().expect("mappings field");
  let first_segment = mappings
    .split(';')
    .next()
    .and_then(|line| line.split(',').next())
    .expect("first generated line has a segment");
  assert_eq!(
    decode_vlq_segment(first_segment),
    vec![0, 0, 0, 0],
    "generated (0, 0) must map to the source string at (0, 0); mappings: {mappings}"
  );
}

/// HTML entities in JSX text decode to their characters (standard
/// JSX): the emitted children string, run under Node against a stub
/// jsx runtime, is the decoded text — not the literal `&nbsp;…`.
#[test]
fn jsx_text_entities_decode_under_node() {
  let code = emit(
    "entities.tgx",
    "fn view() = <p>&nbsp;&copy;&amp;</p>\nconsole.log(view())\n",
  );
  let dir = env::temp_dir().join(format!("togi-jsx-entities-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  let react = dir.join("node_modules/react");
  fs::create_dir_all(&react).unwrap();
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  fs::write(
    react.join("package.json"),
    "{\"type\":\"module\",\"exports\":{\".\":\"./index.js\",\"./jsx-runtime\":\"./jsx-runtime.js\"}}\n",
  )
  .unwrap();
  fs::write(react.join("index.js"), "export {};\n").unwrap();
  fs::write(
    react.join("jsx-runtime.js"),
    "export const jsx = (type, props) => props?.children;\nexport const jsxs = jsx;\nexport const Fragment = 'Fragment';\n",
  )
  .unwrap();
  let js_path = dir.join("entities.js");
  fs::write(&js_path, &code).unwrap();
  let output = Command::new("node").arg(&js_path).output().unwrap();
  let _ = fs::remove_dir_all(&dir);
  assert_eq!(
    output.status.code(),
    Some(0),
    "node failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    String::from_utf8(output.stdout).expect("node stdout is UTF-8"),
    "\u{a0}©&\n"
  );
}

/// One source-map segment: base64-VLQ signed fields.
fn decode_vlq_segment(segment: &str) -> Vec<i64> {
  const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  let mut values = Vec::new();
  let mut pending: i64 = 0;
  let mut shift = 0_u32;
  for &byte in segment.as_bytes() {
    let digit = i64::try_from(B64.iter().position(|&c| c == byte).expect("base64 digit"))
      .expect("digit fits i64");
    pending += (digit & 31) << shift;
    if digit & 32 == 0 {
      let magnitude = pending >> 1;
      values.push(if pending & 1 == 1 {
        -magnitude
      } else {
        magnitude
      });
      pending = 0;
      shift = 0;
    } else {
      shift += 5;
    }
  }
  values
}

#[test]
fn jsx_attribute_callback_binds_evidence_on_node() {
  // Issue 09 / ADR-0016: a closure in a JSX attribute is handed
  // to JavaScript, so it is bound to the handlers in scope where
  // the element is created — the runtime's event argument must
  // never land in its evidence slot.
  if env::var_os("PATH").is_none() {
    eprintln!("skipping jsx attribute-evidence node test: no PATH");
    return;
  }
  let node = env::var_os("PATH")
    .and_then(|paths| {
      env::split_paths(&paths)
        .map(|dir| dir.join("node"))
        .find(|candidate| candidate.is_file())
    })
    .expect("node must be on PATH (the codegen fixture harness needs it too)");
  let source = "\
export effect Clock2 { fn now2() -> Int }\n\
export fn App() -> Jsx with Js {\n\
  handle <button onClick={() => { console.log(now2()) }}>x</button> {\n\
    now2() => 999\n\
  }\n\
}\n";
  let code = emit("attr-evidence.tgx", source);
  let dir = env::temp_dir().join(format!("togi-jsx-attr-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  let react = dir.join("node_modules/react");
  fs::create_dir_all(&react).unwrap();
  fs::write(
    react.join("package.json"),
    "{\"name\":\"react\",\"version\":\"0.0.0\",\"private\":true,\"type\":\"module\",\
     \"exports\":{\".\":\"./index.js\",\"./jsx-runtime\":\"./jsx-runtime.js\"}}\n",
  )
  .unwrap();
  fs::write(
    react.join("index.js"),
    "export const Fragment = 'fragment'\n",
  )
  .unwrap();
  fs::write(
    react.join("jsx-runtime.js"),
    "export function jsx(type, props, key) { return { type, props: props ?? {}, key: key ?? null } }\n\
     export function jsxs(type, props, key) { return jsx(type, props, key) }\n\
     export const Fragment = 'fragment'\n",
  )
  .unwrap();
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  fs::write(dir.join("main.js"), &code).unwrap();
  fs::write(
    dir.join("driver.mjs"),
    "\
import { App } from './main.js'\n\
const el = App()\n\
el.props.onClick({ type: 'click' })\n",
  )
  .unwrap();
  let output = Command::new(node)
    .arg("driver.mjs")
    .current_dir(&dir)
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  assert_eq!(
    output.status.code(),
    Some(0),
    "attribute callback must run cleanly on node:\n{}\n{code}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    stdout, "999\n",
    "callback keeps its handle's handler:\n{code}"
  );
  let _ = fs::remove_dir_all(&dir);
}
