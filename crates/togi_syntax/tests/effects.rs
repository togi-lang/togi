//! Effect declarations, aliases and handlers are reachable through typed
//! accessors, and lowercase effect variables parse in `with` rows (ADR-0016,
//! ADR-0007).

use biome_rowan::{AstNodeList, AstSeparatedList};
use togi_syntax::{
  AnyTogiArmBody,
  AnyTogiEffectOperation,
  AnyTogiEffectTerm,
  AnyTogiExpression,
  AnyTogiFunctionBody,
  AnyTogiHandlerClause,
  AnyTogiItem,
  FileKind,
  TogiEffect,
  TogiName,
  TogiParameters,
  parse,
};

fn name_text(name: &TogiName) -> String {
  name
    .value_token()
    .expect("the name token")
    .text_trimmed()
    .to_owned()
}

fn effect_name(effect: &TogiEffect) -> String {
  name_text(&effect.name().expect("an effect name"))
}

fn sum_names(term: &AnyTogiEffectTerm, names: &mut Vec<String>) {
  match term {
    AnyTogiEffectTerm::TogiEffect(effect) => names.push(effect_name(effect)),
    AnyTogiEffectTerm::TogiEffectSum(sum) => {
      sum_names(&sum.left().expect("the left effect"), names);
      sum_names(&sum.right().expect("the right effect"), names);
    },
  }
}

fn parameter_names(parameters: &TogiParameters) -> Vec<String> {
  parameters
    .items()
    .iter()
    .map(|parameter| {
      let pattern = parameter
        .expect("a parameter")
        .pattern()
        .expect("the parameter pattern");
      let Some(identifier) = pattern.as_togi_identifier_pattern() else {
        panic!("expected an identifier parameter pattern, got {pattern:?}");
      };
      name_text(&identifier.name().expect("the parameter name"))
    })
    .collect()
}

#[test]
fn effect_declarations_and_aliases_are_typed() {
  let source = "/** Logs. */\n\
                export effect Log {\n\
                  fn log(message: String) -> ()\n\
                  ctl flush() -> Never\n\
                }\n\
                export effect App = Async + Js + Log\n\
                effect Only = Js\n\
                fn f() with e + Async = 1\n";
  let parse = parse(source, FileKind::Tg);
  assert!(!parse.has_errors(), "{:?}", parse.diagnostics());

  let items: Vec<_> = parse.tree().items().iter().collect();
  let [
    AnyTogiItem::TogiEffectDeclaration(log),
    AnyTogiItem::TogiEffectAliasDeclaration(app),
    AnyTogiItem::TogiEffectAliasDeclaration(only),
    AnyTogiItem::TogiFnDeclaration(function),
  ] = items.as_slice()
  else {
    panic!("expected effect declarations, got {items:?}");
  };

  assert!(log.export_token().is_some(), "export is present");
  assert_eq!(name_text(&log.name().expect("the effect name")), "Log");
  let docs = log.doc_comments();
  assert_eq!(docs.len(), 1);
  assert_eq!(docs[0].text(), "/** Logs. */");

  let operations: Vec<_> = log.operations().iter().collect();
  let [
    AnyTogiEffectOperation::TogiEffectFnOperation(log_operation),
    AnyTogiEffectOperation::TogiEffectCtlOperation(flush),
  ] = operations.as_slice()
  else {
    panic!("expected an fn and a ctl operation, got {operations:?}");
  };
  assert_eq!(
    name_text(&log_operation.name().expect("the operation name")),
    "log"
  );
  assert_eq!(
    parameter_names(&log_operation.parameters().expect("parameters")),
    ["message"]
  );
  assert_eq!(
    log_operation
      .return_type()
      .expect("a return type")
      .ty()
      .expect("the return type")
      .to_string(),
    "()"
  );
  assert_eq!(
    name_text(&flush.name().expect("the operation name")),
    "flush"
  );
  assert_eq!(
    flush
      .return_type()
      .expect("a return type")
      .ty()
      .expect("the return type")
      .to_string(),
    "Never"
  );

  assert!(app.export_token().is_some(), "export is present");
  assert_eq!(name_text(&app.name().expect("the alias name")), "App");
  let mut names = Vec::new();
  sum_names(&app.effects().expect("the alias effects"), &mut names);
  assert_eq!(names, ["Async", "Js", "Log"]);
  let mut names = Vec::new();
  sum_names(&only.effects().expect("the alias effects"), &mut names);
  assert_eq!(names, ["Js"]);

  let mut row_names = Vec::new();
  sum_names(
    &function
      .effects()
      .expect("effects")
      .effects()
      .expect("the effect row"),
    &mut row_names,
  );
  assert_eq!(
    row_names,
    ["e", "Async"],
    "lowercase effect variables parse in rows"
  );
}

#[test]
fn operation_rows_are_typed() {
  // ADR-0016: an operation may declare a native-effect row after its
  // return type (`with Async`, `with Js`), on `fn` and `ctl` alike.
  let source = "effect Http {\n\
                  fn get(url: String) -> String with Async\n\
                  fn send(url: String) -> () with Async + Js\n\
                  ctl flush() -> Never with Async\n\
                }\n";
  let parse = parse(source, FileKind::Tg);
  assert!(!parse.has_errors(), "{:?}", parse.diagnostics());

  let items: Vec<_> = parse.tree().items().iter().collect();
  let [AnyTogiItem::TogiEffectDeclaration(http)] = items.as_slice() else {
    panic!("expected an effect declaration, got {items:?}");
  };
  let operations: Vec<_> = http.operations().iter().collect();
  let [
    AnyTogiEffectOperation::TogiEffectFnOperation(get),
    AnyTogiEffectOperation::TogiEffectFnOperation(send),
    AnyTogiEffectOperation::TogiEffectCtlOperation(flush),
  ] = operations.as_slice()
  else {
    panic!("expected three operations, got {operations:?}");
  };
  let row_names = |row: &togi_syntax::TogiEffectRow| {
    let mut names = Vec::new();
    sum_names(&row.effects().expect("the row"), &mut names);
    names
  };
  assert_eq!(row_names(&get.effects().expect("get's row")), ["Async"]);
  assert_eq!(row_names(&send.effects().expect("send's row")), [
    "Async", "Js"
  ]);
  assert_eq!(row_names(&flush.effects().expect("flush's row")), ["Async"]);
}

#[test]
fn handler_clauses_are_typed() {
  let source = "fn run() =\n\
                  handle work() {\n\
                    return(value) => Ok(value)\n\
                    abort(reason) => {\n\
                      Err(reason)\n\
                    }\n\
                  }\n";
  let parse = parse(source, FileKind::Tg);
  assert!(!parse.has_errors(), "{:?}", parse.diagnostics());

  let items: Vec<_> = parse.tree().items().iter().collect();
  let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
    panic!("expected one function, got {items:?}");
  };
  let AnyTogiFunctionBody::TogiExpressionBody(body) = function.body().expect("the function body")
  else {
    panic!("expected an expression body");
  };
  let expression = body.expression().expect("the body expression");
  let Some(handle) = expression.as_togi_handle_expression() else {
    panic!("expected a handle expression");
  };
  assert!(
    handle
      .expression()
      .expect("the handled expression")
      .to_string()
      .contains("work()"),
    "the handled expression is the call"
  );

  let clauses: Vec<_> = handle.clauses().iter().collect();
  let [
    AnyTogiHandlerClause::TogiReturnClause(return_clause),
    AnyTogiHandlerClause::TogiOperationClause(abort),
  ] = clauses.as_slice()
  else {
    panic!("expected a return and an operation clause, got {clauses:?}");
  };
  assert_eq!(
    parameter_names(&return_clause.parameters().expect("parameters")),
    ["value"]
  );
  assert!(
    matches!(
      return_clause.body().expect("the clause body"),
      AnyTogiArmBody::AnyTogiExpression(AnyTogiExpression::TogiCallExpression(_))
    ),
    "an expression clause body"
  );
  assert_eq!(
    name_text(&abort.name().expect("the operation name")),
    "abort"
  );
  assert_eq!(parameter_names(&abort.parameters().expect("parameters")), [
    "reason"
  ]);
  assert!(
    abort
      .body()
      .expect("the clause body")
      .as_togi_block_expression()
      .is_some(),
    "a block clause body"
  );
}
