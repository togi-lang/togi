//! Syntax-kind sets used by the formatter's spacing and break rules.

use togi_syntax::TogiSyntaxKind;

pub const STRUCTURAL_KINDS: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::TOGI_IMPORT_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION,
  TogiSyntaxKind::TOGI_FN_DECLARATION,
  TogiSyntaxKind::TOGI_STRUCT_DECLARATION,
  TogiSyntaxKind::TOGI_ENUM_DECLARATION,
  TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION,
  TogiSyntaxKind::TOGI_LET_STATEMENT,
  TogiSyntaxKind::TOGI_FOR_STATEMENT,
  TogiSyntaxKind::TOGI_WHILE_STATEMENT,
  TogiSyntaxKind::TOGI_RETURN_STATEMENT,
  TogiSyntaxKind::TOGI_BREAK_STATEMENT,
  TogiSyntaxKind::TOGI_CONTINUE_STATEMENT,
  TogiSyntaxKind::TOGI_ASSIGNMENT_STATEMENT,
  TogiSyntaxKind::TOGI_EXPRESSION_STATEMENT,
  TogiSyntaxKind::TOGI_EFFECT_DECLARATION,
  TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION,
  TogiSyntaxKind::TOGI_MATCH_ARM,
  TogiSyntaxKind::TOGI_OPERATION_CLAUSE,
  TogiSyntaxKind::TOGI_RETURN_CLAUSE,
  TogiSyntaxKind::TOGI_ENUM_VARIANT,
  TogiSyntaxKind::TOGI_EFFECT_FN_OPERATION,
  TogiSyntaxKind::TOGI_EFFECT_CTL_OPERATION,
];

pub const BREAK_LIST_KINDS: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::TOGI_ITEM_LIST,
  TogiSyntaxKind::TOGI_STATEMENT_LIST,
  TogiSyntaxKind::TOGI_MATCH_ARM_LIST,
  TogiSyntaxKind::TOGI_HANDLER_CLAUSE_LIST,
  TogiSyntaxKind::TOGI_VARIANT_LIST,
  TogiSyntaxKind::TOGI_EFFECT_OPERATION_LIST,
  TogiSyntaxKind::TOGI_ATTRIBUTE_LIST,
];

pub const COMMA_LIST_KINDS: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::TOGI_PARAMETER_LIST,
  TogiSyntaxKind::TOGI_ARGUMENT_LIST,
  TogiSyntaxKind::TOGI_ARRAY_ELEMENT_LIST,
  TogiSyntaxKind::TOGI_ARRAY_PATTERN_ELEMENT_LIST,
  TogiSyntaxKind::TOGI_RECORD_MEMBER_LIST,
  TogiSyntaxKind::TOGI_RECORD_PATTERN_FIELD_LIST,
  TogiSyntaxKind::TOGI_VARIANT_PATTERN_FIELD_LIST,
  TogiSyntaxKind::TOGI_PATTERN_LIST,
  TogiSyntaxKind::TOGI_TUPLE_ELEMENT_LIST,
  TogiSyntaxKind::TOGI_TUPLE_TYPE_ELEMENT_LIST,
  TogiSyntaxKind::TOGI_FUNCTION_TYPE_PARAMETER_LIST,
  TogiSyntaxKind::TOGI_ATTRIBUTE_ARGUMENT_LIST,
  TogiSyntaxKind::TOGI_IMPORT_SPECIFIER_LIST,
  TogiSyntaxKind::TOGI_EXPORT_SPECIFIER_LIST,
  TogiSyntaxKind::TOGI_FIELD_LIST,
  TogiSyntaxKind::TOGI_PIPE_PARAMETER_LIST,
];

pub const BOUNDARY_KINDS: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::TOGI_IMPORT_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION,
  TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION,
  TogiSyntaxKind::TOGI_FN_DECLARATION,
  TogiSyntaxKind::TOGI_STRUCT_DECLARATION,
  TogiSyntaxKind::TOGI_ENUM_DECLARATION,
  TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION,
  TogiSyntaxKind::TOGI_EFFECT_DECLARATION,
  TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION,
  TogiSyntaxKind::TOGI_LET_STATEMENT,
  TogiSyntaxKind::TOGI_FOR_STATEMENT,
  TogiSyntaxKind::TOGI_WHILE_STATEMENT,
  TogiSyntaxKind::TOGI_RETURN_STATEMENT,
  TogiSyntaxKind::TOGI_ASSIGNMENT_STATEMENT,
  TogiSyntaxKind::TOGI_EXPRESSION_STATEMENT,
  TogiSyntaxKind::TOGI_MATCH_ARM,
  TogiSyntaxKind::TOGI_OPERATION_CLAUSE,
  TogiSyntaxKind::TOGI_RETURN_CLAUSE,
  TogiSyntaxKind::TOGI_ENUM_VARIANT,
  TogiSyntaxKind::TOGI_EFFECT_FN_OPERATION,
  TogiSyntaxKind::TOGI_EFFECT_CTL_OPERATION,
  TogiSyntaxKind::TOGI_FIELD,
  TogiSyntaxKind::TOGI_RECORD_FIELD,
  TogiSyntaxKind::TOGI_PARAMETER,
  TogiSyntaxKind::TOGI_IMPORT_SPECIFIER,
  TogiSyntaxKind::TOGI_EXPORT_SPECIFIER,
  TogiSyntaxKind::TOGI_JSX_ATTRIBUTE,
  TogiSyntaxKind::TOGI_NAMED_ARGUMENT,
];

pub const TYPE_KINDS: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::TOGI_REFERENCE_TYPE,
  TogiSyntaxKind::TOGI_RECORD_TYPE,
  TogiSyntaxKind::TOGI_LITERAL_TYPE,
  TogiSyntaxKind::TOGI_TUPLE_TYPE,
  TogiSyntaxKind::TOGI_PARENTHESIZED_TYPE,
  TogiSyntaxKind::TOGI_FUNCTION_TYPE,
  TogiSyntaxKind::TOGI_FUNCTION_TYPE_PARAMETERS,
  TogiSyntaxKind::TOGI_FUNCTION_TYPE_PARAMETER_LIST,
  TogiSyntaxKind::TOGI_UNION_TYPE,
  TogiSyntaxKind::TOGI_UNION_TYPE_LIST,
  TogiSyntaxKind::TOGI_REFINEMENT_TYPE,
  TogiSyntaxKind::TOGI_TYPE_ARGUMENTS,
  TogiSyntaxKind::TOGI_TYPE_ARGUMENT_LIST,
  TogiSyntaxKind::TOGI_TURBOFISH,
  TogiSyntaxKind::TOGI_TYPE_PARAMETERS,
  TogiSyntaxKind::TOGI_GENERIC_PARAMETER_LIST,
  TogiSyntaxKind::TOGI_GENERIC_PARAMETER,
  TogiSyntaxKind::TOGI_TYPE_ANNOTATION,
  TogiSyntaxKind::TOGI_RETURN_TYPE,
  TogiSyntaxKind::TOGI_TYPE_NAME_LIST,
  TogiSyntaxKind::TOGI_METHOD_RECEIVER,
  TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE,
  TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS,
  TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE_ARGUMENT_LIST,
];

pub const JSX_KINDS: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::TOGI_JSX_ELEMENT_EXPRESSION,
  TogiSyntaxKind::TOGI_JSX_FRAGMENT_EXPRESSION,
  TogiSyntaxKind::TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION,
  TogiSyntaxKind::TOGI_JSX_OPENING_ELEMENT,
  TogiSyntaxKind::TOGI_JSX_OPENING_FRAGMENT,
  TogiSyntaxKind::TOGI_JSX_CLOSING_ELEMENT,
  TogiSyntaxKind::TOGI_JSX_CLOSING_FRAGMENT,
  TogiSyntaxKind::TOGI_JSX_NAME,
  TogiSyntaxKind::TOGI_JSX_MEMBER_NAME,
  TogiSyntaxKind::TOGI_JSX_NAMESPACE_NAME,
  TogiSyntaxKind::TOGI_JSX_TEXT,
  TogiSyntaxKind::TOGI_JSX_EXPRESSION_CHILD,
  TogiSyntaxKind::TOGI_JSX_ATTRIBUTE,
  TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE,
  TogiSyntaxKind::TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE,
  TogiSyntaxKind::TOGI_JSX_SPREAD_ATTRIBUTE,
  TogiSyntaxKind::TOGI_JSX_STRING,
  TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_LIST,
  TogiSyntaxKind::TOGI_JSX_CHILD_LIST,
];

pub const BINARY_OP_KINDS: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::STAR,
  TogiSyntaxKind::STAR2,
  TogiSyntaxKind::SLASH,
  TogiSyntaxKind::PERCENT,
  TogiSyntaxKind::PLUS,
  TogiSyntaxKind::MINUS,
  TogiSyntaxKind::L_ANGLE,
  TogiSyntaxKind::R_ANGLE,
  TogiSyntaxKind::LTEQ,
  TogiSyntaxKind::GTEQ,
  TogiSyntaxKind::EQ2,
  TogiSyntaxKind::NEQ,
  TogiSyntaxKind::AMP2,
  TogiSyntaxKind::PIPE2,
];

pub const ASSIGN_OP_KINDS: &[TogiSyntaxKind] = &[
  TogiSyntaxKind::EQ,
  TogiSyntaxKind::PLUS_EQ,
  TogiSyntaxKind::MINUS_EQ,
  TogiSyntaxKind::STAR_EQ,
  TogiSyntaxKind::SLASH_EQ,
  TogiSyntaxKind::PERCENT_EQ,
];

pub const fn is_wordlike(kind: TogiSyntaxKind) -> bool {
  matches!(
    kind,
    TogiSyntaxKind::IDENT
      | TogiSyntaxKind::FN_KW
      | TogiSyntaxKind::LET_KW
      | TogiSyntaxKind::MUT_KW
      | TogiSyntaxKind::IF_KW
      | TogiSyntaxKind::ELSE_KW
      | TogiSyntaxKind::MATCH_KW
      | TogiSyntaxKind::FOR_KW
      | TogiSyntaxKind::WHILE_KW
      | TogiSyntaxKind::BREAK_KW
      | TogiSyntaxKind::CONTINUE_KW
      | TogiSyntaxKind::IN_KW
      | TogiSyntaxKind::RETURN_KW
      | TogiSyntaxKind::STRUCT_KW
      | TogiSyntaxKind::ENUM_KW
      | TogiSyntaxKind::TYPE_KW
      | TogiSyntaxKind::EFFECT_KW
      | TogiSyntaxKind::CTL_KW
      | TogiSyntaxKind::HANDLE_KW
      | TogiSyntaxKind::WITH_KW
      | TogiSyntaxKind::IMPORT_KW
      | TogiSyntaxKind::FROM_KW
      | TogiSyntaxKind::EXPORT_KW
      | TogiSyntaxKind::DEFAULT_KW
      | TogiSyntaxKind::NEW_KW
      | TogiSyntaxKind::UNSAFE_KW
      | TogiSyntaxKind::SELF_KW
      | TogiSyntaxKind::TRUE_KW
      | TogiSyntaxKind::FALSE_KW
      | TogiSyntaxKind::AWAIT_KW
      | TogiSyntaxKind::TRY_KW
      | TogiSyntaxKind::WHERE_KW
      | TogiSyntaxKind::PUB_KW
      | TogiSyntaxKind::CLASS_KW
      | TogiSyntaxKind::IMPL_KW
      | TogiSyntaxKind::AS_KW
      | TogiSyntaxKind::JSX_IDENT
  )
}

pub const fn is_literal(kind: TogiSyntaxKind) -> bool {
  matches!(
    kind,
    TogiSyntaxKind::TOGI_NUMBER_LITERAL
      | TogiSyntaxKind::TOGI_STRING_LITERAL
      | TogiSyntaxKind::TOGI_STRING_TAIL
      | TogiSyntaxKind::JSX_STRING_LITERAL
  )
}

pub const fn is_value_end(kind: TogiSyntaxKind) -> bool {
  is_wordlike(kind)
    || matches!(
      kind,
      TogiSyntaxKind::R_PAREN
        | TogiSyntaxKind::R_BRACK
        | TogiSyntaxKind::R_CURLY
        | TogiSyntaxKind::R_ANGLE
        | TogiSyntaxKind::RANGLE2
        | TogiSyntaxKind::QUESTION
    )
    || is_literal(kind)
}
