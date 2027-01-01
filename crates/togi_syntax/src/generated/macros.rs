/// Reconstruct an AstNode from a SyntaxNode
///
/// This macros performs a match over the [kind](biome_rowan::SyntaxNode::kind)
/// of the provided [biome_rowan::SyntaxNode] and constructs the appropriate
/// AstNode type for it, then execute the provided expression over it.
///
/// # Examples
///
/// ```ignore
/// map_syntax_node!(syntax_node, node => node.format())
/// ```
#[macro_export]
macro_rules! map_syntax_node {
  ($ node : expr , $ pattern : pat => $ body : expr) => {
    match $node {
      node => match $crate::TogiSyntaxNode::kind(&node) {
        $crate::TogiSyntaxKind::TOGI_ARRAY_EXPRESSION => {
          let $pattern = $crate::TogiArrayExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ARRAY_PATTERN => {
          let $pattern = $crate::TogiArrayPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ARRAY_REST_PATTERN => {
          let $pattern = $crate::TogiArrayRestPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ASSIGNMENT_STATEMENT => {
          let $pattern = $crate::TogiAssignmentStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ATTRIBUTE => {
          let $pattern = $crate::TogiAttribute::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ATTRIBUTE_ARGUMENTS => {
          let $pattern = $crate::TogiAttributeArguments::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ATTRIBUTE_ASSIGNMENT => {
          let $pattern = $crate::TogiAttributeAssignment::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ATTRIBUTES => {
          let $pattern = $crate::TogiAttributes::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_AWAIT_EXPRESSION => {
          let $pattern = $crate::TogiAwaitExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BINARY_EXPRESSION => {
          let $pattern = $crate::TogiBinaryExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BLOCK_EXPRESSION => {
          let $pattern = $crate::TogiBlockExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BOOLEAN_LITERAL_EXPRESSION => {
          let $pattern = $crate::TogiBooleanLiteralExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BREAK_EXPRESSION => {
          let $pattern = $crate::TogiBreakExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BREAK_STATEMENT => {
          let $pattern = $crate::TogiBreakStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_CALL_ARGUMENTS => {
          let $pattern = $crate::TogiCallArguments::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_CALL_EXPRESSION => {
          let $pattern = $crate::TogiCallExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_CAST_EXPRESSION => {
          let $pattern = $crate::TogiCastExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_CLOSURE_EXPRESSION => {
          let $pattern = $crate::TogiClosureExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_COMPOSE_EXPRESSION => {
          let $pattern = $crate::TogiComposeExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_CONTINUE_EXPRESSION => {
          let $pattern = $crate::TogiContinueExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_CONTINUE_STATEMENT => {
          let $pattern = $crate::TogiContinueStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EFFECT => {
          let $pattern = $crate::TogiEffect::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION => {
          let $pattern = $crate::TogiEffectAliasDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EFFECT_CTL_OPERATION => {
          let $pattern = $crate::TogiEffectCtlOperation::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EFFECT_DECLARATION => {
          let $pattern = $crate::TogiEffectDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EFFECT_FN_OPERATION => {
          let $pattern = $crate::TogiEffectFnOperation::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EFFECT_ROW => {
          let $pattern = $crate::TogiEffectRow::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EFFECT_SUM => {
          let $pattern = $crate::TogiEffectSum::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ELSE_CLAUSE => {
          let $pattern = $crate::TogiElseClause::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ENUM_DECLARATION => {
          let $pattern = $crate::TogiEnumDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ENUM_VARIANT => {
          let $pattern = $crate::TogiEnumVariant::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION => {
          let $pattern = $crate::TogiExportAllDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION => {
          let $pattern = $crate::TogiExportDefaultDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION => {
          let $pattern = $crate::TogiExportNamedDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EXPORT_SPECIFIER => {
          let $pattern = $crate::TogiExportSpecifier::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EXPRESSION_BODY => {
          let $pattern = $crate::TogiExpressionBody::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EXPRESSION_CONDITION => {
          let $pattern = $crate::TogiExpressionCondition::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EXPRESSION_STATEMENT => {
          let $pattern = $crate::TogiExpressionStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_FIELD => {
          let $pattern = $crate::TogiField::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_FN_CLOSURE_EXPRESSION => {
          let $pattern = $crate::TogiFnClosureExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_FN_DECLARATION => {
          let $pattern = $crate::TogiFnDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_FOR_STATEMENT => {
          let $pattern = $crate::TogiForStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_FUNCTION_TYPE => {
          let $pattern = $crate::TogiFunctionType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_FUNCTION_TYPE_PARAMETERS => {
          let $pattern = $crate::TogiFunctionTypeParameters::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_GENERIC_PARAMETER => {
          let $pattern = $crate::TogiGenericParameter::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_HANDLE_EXPRESSION => {
          let $pattern = $crate::TogiHandleExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN => {
          let $pattern = $crate::TogiIdentifierPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_IF_EXPRESSION => {
          let $pattern = $crate::TogiIfExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_IMPORT_DECLARATION => {
          let $pattern = $crate::TogiImportDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_IMPORT_DEFAULT_SPECIFIER => {
          let $pattern = $crate::TogiImportDefaultSpecifier::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_IMPORT_META_EXPRESSION => {
          let $pattern = $crate::TogiImportMetaExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_IMPORT_SPECIFIER => {
          let $pattern = $crate::TogiImportSpecifier::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_INDEX_EXPRESSION => {
          let $pattern = $crate::TogiIndexExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_ATTRIBUTE => {
          let $pattern = $crate::TogiJsxAttribute::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_INITIALIZER_CLAUSE => {
          let $pattern = $crate::TogiJsxAttributeInitializerClause::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_CLOSING_ELEMENT => {
          let $pattern = $crate::TogiJsxClosingElement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_CLOSING_FRAGMENT => {
          let $pattern = $crate::TogiJsxClosingFragment::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_ELEMENT_EXPRESSION => {
          let $pattern = $crate::TogiJsxElementExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_EXPRESSION_ATTRIBUTE_VALUE => {
          let $pattern = $crate::TogiJsxExpressionAttributeValue::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_EXPRESSION_CHILD => {
          let $pattern = $crate::TogiJsxExpressionChild::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_FRAGMENT_EXPRESSION => {
          let $pattern = $crate::TogiJsxFragmentExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_MEMBER_NAME => {
          let $pattern = $crate::TogiJsxMemberName::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_NAME => {
          let $pattern = $crate::TogiJsxName::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_NAMESPACE_NAME => {
          let $pattern = $crate::TogiJsxNamespaceName::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_OPENING_ELEMENT => {
          let $pattern = $crate::TogiJsxOpeningElement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_OPENING_FRAGMENT => {
          let $pattern = $crate::TogiJsxOpeningFragment::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_SELF_CLOSING_ELEMENT_EXPRESSION => {
          let $pattern = $crate::TogiJsxSelfClosingElementExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_SPREAD_ATTRIBUTE => {
          let $pattern = $crate::TogiJsxSpreadAttribute::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_STRING => {
          let $pattern = $crate::TogiJsxString::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_TEXT => {
          let $pattern = $crate::TogiJsxText::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_LET_CONDITION => {
          let $pattern = $crate::TogiLetCondition::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_LET_ELSE_CLAUSE => {
          let $pattern = $crate::TogiLetElseClause::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_LET_STATEMENT => {
          let $pattern = $crate::TogiLetStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_LITERAL_PATTERN => {
          let $pattern = $crate::TogiLiteralPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_LITERAL_TYPE => {
          let $pattern = $crate::TogiLiteralType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_MATCH_ARM => {
          let $pattern = $crate::TogiMatchArm::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_MATCH_EXPRESSION => {
          let $pattern = $crate::TogiMatchExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_MATCH_GUARD => {
          let $pattern = $crate::TogiMatchGuard::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_MEMBER_EXPRESSION => {
          let $pattern = $crate::TogiMemberExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_METHOD_RECEIVER => {
          let $pattern = $crate::TogiMethodReceiver::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE => {
          let $pattern = $crate::TogiMethodReceiverType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE_ARGUMENTS => {
          let $pattern = $crate::TogiMethodReceiverTypeArguments::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_MODULE => {
          let $pattern = $crate::TogiModule::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_MODULE_SOURCE_CLAUSE => {
          let $pattern = $crate::TogiModuleSourceClause::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_NAME => {
          let $pattern = $crate::TogiName::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_NAMED_ARGUMENT => {
          let $pattern = $crate::TogiNamedArgument::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_NAMED_IMPORTS => {
          let $pattern = $crate::TogiNamedImports::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_NAMESPACE_SPECIFIER => {
          let $pattern = $crate::TogiNamespaceSpecifier::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_NEW_EXPRESSION => {
          let $pattern = $crate::TogiNewExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_NUMBER_LITERAL_EXPRESSION => {
          let $pattern = $crate::TogiNumberLiteralExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_OPERATION_CLAUSE => {
          let $pattern = $crate::TogiOperationClause::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_OR_PATTERN => {
          let $pattern = $crate::TogiOrPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PARAMETER => {
          let $pattern = $crate::TogiParameter::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PARAMETERS => {
          let $pattern = $crate::TogiParameters::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PARENTHESIZED_EXPRESSION => {
          let $pattern = $crate::TogiParenthesizedExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PARENTHESIZED_TYPE => {
          let $pattern = $crate::TogiParenthesizedType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PATH_EXPRESSION => {
          let $pattern = $crate::TogiPathExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PIPE_CLOSURE_EXPRESSION => {
          let $pattern = $crate::TogiPipeClosureExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PIPE_EXPRESSION => {
          let $pattern = $crate::TogiPipeExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PIPE_PARAMETER => {
          let $pattern = $crate::TogiPipeParameter::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PROPAGATE_EXPRESSION => {
          let $pattern = $crate::TogiPropagateExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RANGE_EXPRESSION => {
          let $pattern = $crate::TogiRangeExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RANGE_PATTERN => {
          let $pattern = $crate::TogiRangePattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RECORD_EXPRESSION => {
          let $pattern = $crate::TogiRecordExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RECORD_FIELD => {
          let $pattern = $crate::TogiRecordField::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RECORD_PATTERN => {
          let $pattern = $crate::TogiRecordPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RECORD_PATTERN_FIELD => {
          let $pattern = $crate::TogiRecordPatternField::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RECORD_TYPE => {
          let $pattern = $crate::TogiRecordType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_REFERENCE_TYPE => {
          let $pattern = $crate::TogiReferenceType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_REFINEMENT_TYPE => {
          let $pattern = $crate::TogiRefinementType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_REST_PATTERN => {
          let $pattern = $crate::TogiRestPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RETURN_CLAUSE => {
          let $pattern = $crate::TogiReturnClause::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RETURN_EXPRESSION => {
          let $pattern = $crate::TogiReturnExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RETURN_STATEMENT => {
          let $pattern = $crate::TogiReturnStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RETURN_TYPE => {
          let $pattern = $crate::TogiReturnType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_SELF => {
          let $pattern = $crate::TogiSelf::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_SHORTHAND_RECORD_FIELD => {
          let $pattern = $crate::TogiShorthandRecordField::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_SPREAD_EXPRESSION => {
          let $pattern = $crate::TogiSpreadExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_STRING_LITERAL_EXPRESSION => {
          let $pattern = $crate::TogiStringLiteralExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_STRUCT_DECLARATION => {
          let $pattern = $crate::TogiStructDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_STRUCT_FIELDS => {
          let $pattern = $crate::TogiStructFields::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TAGGED_TEMPLATE_EXPRESSION => {
          let $pattern = $crate::TogiTaggedTemplateExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TEMPLATE_ELEMENT => {
          let $pattern = $crate::TogiTemplateElement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TEMPLATE_EXPRESSION => {
          let $pattern = $crate::TogiTemplateExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TRY_EXPRESSION => {
          let $pattern = $crate::TogiTryExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TUPLE_EXPRESSION => {
          let $pattern = $crate::TogiTupleExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TUPLE_PATTERN => {
          let $pattern = $crate::TogiTuplePattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TUPLE_TYPE => {
          let $pattern = $crate::TogiTupleType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TURBOFISH => {
          let $pattern = $crate::TogiTurbofish::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION => {
          let $pattern = $crate::TogiTypeAliasDeclaration::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TYPE_ANNOTATION => {
          let $pattern = $crate::TogiTypeAnnotation::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TYPE_ARGUMENTS => {
          let $pattern = $crate::TogiTypeArguments::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TYPE_BOUNDS => {
          let $pattern = $crate::TogiTypeBounds::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TYPE_PARAMETERS => {
          let $pattern = $crate::TogiTypeParameters::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_UNARY_EXPRESSION => {
          let $pattern = $crate::TogiUnaryExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_UNION_TYPE => {
          let $pattern = $crate::TogiUnionType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_UNSAFE_EXPRESSION => {
          let $pattern = $crate::TogiUnsafeExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_VARIANT_FIELDS => {
          let $pattern = $crate::TogiVariantFields::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_VARIANT_PATTERN => {
          let $pattern = $crate::TogiVariantPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_VARIANT_PATTERN_ARGUMENTS => {
          let $pattern = $crate::TogiVariantPatternArguments::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_VARIANT_PATTERN_FIELD => {
          let $pattern = $crate::TogiVariantPatternField::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_WHILE_STATEMENT => {
          let $pattern = $crate::TogiWhileStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_WILDCARD_PATTERN => {
          let $pattern = $crate::TogiWildcardPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BOGUS => {
          let $pattern = $crate::TogiBogus::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BOGUS_EXPRESSION => {
          let $pattern = $crate::TogiBogusExpression::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BOGUS_ITEM => {
          let $pattern = $crate::TogiBogusItem::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BOGUS_MATCH_ARM => {
          let $pattern = $crate::TogiBogusMatchArm::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BOGUS_PATTERN => {
          let $pattern = $crate::TogiBogusPattern::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BOGUS_STATEMENT => {
          let $pattern = $crate::TogiBogusStatement::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_BOGUS_TYPE => {
          let $pattern = $crate::TogiBogusType::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ARGUMENT_LIST => {
          let $pattern = $crate::TogiArgumentList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ARRAY_ELEMENT_LIST => {
          let $pattern = $crate::TogiArrayElementList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ARRAY_PATTERN_ELEMENT_LIST => {
          let $pattern = $crate::TogiArrayPatternElementList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ATTRIBUTE_ARGUMENT_LIST => {
          let $pattern = $crate::TogiAttributeArgumentList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ATTRIBUTE_LIST => {
          let $pattern = $crate::TogiAttributeList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EFFECT_OPERATION_LIST => {
          let $pattern = $crate::TogiEffectOperationList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_EXPORT_SPECIFIER_LIST => {
          let $pattern = $crate::TogiExportSpecifierList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_FIELD_LIST => {
          let $pattern = $crate::TogiFieldList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_FUNCTION_TYPE_PARAMETER_LIST => {
          let $pattern = $crate::TogiFunctionTypeParameterList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_GENERIC_PARAMETER_LIST => {
          let $pattern = $crate::TogiGenericParameterList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_HANDLER_CLAUSE_LIST => {
          let $pattern = $crate::TogiHandlerClauseList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_IMPORT_SPECIFIER_LIST => {
          let $pattern = $crate::TogiImportSpecifierList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_ITEM_LIST => {
          let $pattern = $crate::TogiItemList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_ATTRIBUTE_LIST => {
          let $pattern = $crate::TogiJsxAttributeList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_JSX_CHILD_LIST => {
          let $pattern = $crate::TogiJsxChildList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_MATCH_ARM_LIST => {
          let $pattern = $crate::TogiMatchArmList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_METHOD_RECEIVER_TYPE_ARGUMENT_LIST => {
          let $pattern = $crate::TogiMethodReceiverTypeArgumentList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PARAMETER_LIST => {
          let $pattern = $crate::TogiParameterList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PATH_SEGMENT_LIST => {
          let $pattern = $crate::TogiPathSegmentList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PATTERN_LIST => {
          let $pattern = $crate::TogiPatternList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_PIPE_PARAMETER_LIST => {
          let $pattern = $crate::TogiPipeParameterList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RECORD_MEMBER_LIST => {
          let $pattern = $crate::TogiRecordMemberList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_RECORD_PATTERN_FIELD_LIST => {
          let $pattern = $crate::TogiRecordPatternFieldList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_STATEMENT_LIST => {
          let $pattern = $crate::TogiStatementList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TEMPLATE_ELEMENT_LIST => {
          let $pattern = $crate::TogiTemplateElementList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TUPLE_ELEMENT_LIST => {
          let $pattern = $crate::TogiTupleElementList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TUPLE_TYPE_ELEMENT_LIST => {
          let $pattern = $crate::TogiTupleTypeElementList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TYPE_ARGUMENT_LIST => {
          let $pattern = $crate::TogiTypeArgumentList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TYPE_BOUND_LIST => {
          let $pattern = $crate::TogiTypeBoundList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_TYPE_NAME_LIST => {
          let $pattern = $crate::TogiTypeNameList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_UNION_TYPE_LIST => {
          let $pattern = $crate::TogiUnionTypeList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_VARIANT_LIST => {
          let $pattern = $crate::TogiVariantList::new_unchecked(node);
          $body
        },
        $crate::TogiSyntaxKind::TOGI_VARIANT_PATTERN_FIELD_LIST => {
          let $pattern = $crate::TogiVariantPatternFieldList::new_unchecked(node);
          $body
        },
        _ => unreachable!(),
      },
    }
  };
}
pub(crate) use map_syntax_node;
