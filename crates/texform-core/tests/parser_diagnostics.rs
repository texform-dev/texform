mod support;

use std::time::{Duration, Instant};

use support::{
    assert_first_diagnostic_span_eq, collect_messages, command_item, contains_command_named,
    contains_error_node, parse_with_items,
};
use texform_core::parse::{
    AllowedMode, CommandKind, ContextItem, ParseConfig, ParseContext, ParseDiagnosticKind,
    ParseResult,
};
use texform_interface::syntax_node::{ArgumentValue, GroupKind, SyntaxNode};

fn parse_shared(src: &str, config: &ParseConfig) -> ParseResult {
    ParseContext::shared().parse(src, config)
}

fn text_command_item() -> ContextItem {
    command_item("text", CommandKind::Prefix, AllowedMode::Math, "m:T")
}

fn frac_command_item() -> ContextItem {
    command_item("frac", CommandKind::Prefix, AllowedMode::Math, "m m")
}

fn assert_first_diagnostic_expected_found(
    output: &ParseResult,
    expected: &[&str],
    found: Option<&str>,
) {
    let diagnostic = output
        .diagnostics
        .first()
        .expect("expected at least one diagnostic");
    assert_eq!(diagnostic.expected, expected);
    assert_eq!(diagnostic.found.as_deref(), found);
}

#[test]
fn content_argument_partial_result_keeps_outer_text_command() {
    let output = parse_with_items(
        &[text_command_item(), frac_command_item()],
        r"\text{\frac{a}{b}}",
        false,
    );

    assert_eq!(
        collect_messages(&output),
        vec![r"Command \frac is not allowed in text mode"]
    );

    let result = output.document().expect("should produce a partial result");

    let syntax = result.to_syntax();
    let root_children = match &syntax {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {:?}", other),
    };

    let text_args = match root_children.first() {
        Some(SyntaxNode::Command { name, args, .. }) => {
            assert_eq!(name, "text");
            args
        }
        other => panic!("expected first child to be \\text, got {:?}", other),
    };

    let text_arg = text_args[0]
        .as_ref()
        .expect("text should keep its argument slot");
    let content = match &text_arg.value {
        ArgumentValue::TextContent(node) => node,
        other => panic!("expected text content argument, got {:?}", other),
    };

    assert!(
        contains_error_node(content),
        "recoverable content subparse should keep an Error placeholder"
    );
}

#[test]
fn nested_recoverable_content_keeps_inner_diagnostics() {
    let output = parse_with_items(
        &[text_command_item(), frac_command_item()],
        r"\frac{\text{\frac{a}{b}}}{c}",
        false,
    );

    assert!(
        output.document().is_some(),
        "should produce a partial result"
    );
    assert!(
        collect_messages(&output).contains(&r"Command \frac is not allowed in text mode"),
        "nested recoverable content should keep the inner mode diagnostic"
    );
}

#[test]
fn text_scripted_content_reports_only_direct_error() {
    let output = parse_with_items(
        &[
            text_command_item(),
            command_item("underline", CommandKind::Prefix, AllowedMode::Math, "m"),
            command_item("underline", CommandKind::Prefix, AllowedMode::Text, "m:T"),
        ],
        r"\text{\underline{a^2}}",
        false,
    );

    assert_eq!(
        collect_messages(&output),
        vec!["Scripted syntax is not allowed in Text mode"]
    );

    let result = output
        .document()
        .expect("scripted text should still keep a partial result");

    let syntax = result.to_syntax();
    let root_children = match &syntax {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {:?}", other),
    };

    let text_args = match root_children.first() {
        Some(SyntaxNode::Command { name, args, .. }) => {
            assert_eq!(name, "text");
            args
        }
        other => panic!("expected first child to be \\text, got {:?}", other),
    };

    let text_arg = text_args[0]
        .as_ref()
        .expect("text should keep its argument slot");
    let underline_args = match &text_arg.value {
        ArgumentValue::TextContent(SyntaxNode::Command { name, args, .. }) => {
            assert_eq!(name, "underline");
            args
        }
        other => panic!("expected recoverable underline command, got {:?}", other),
    };

    let underline_arg = underline_args[0]
        .as_ref()
        .expect("underline should keep its text argument");
    let underline_content = match &underline_arg.value {
        ArgumentValue::TextContent(node) => node,
        other => panic!("expected underline text content, got {:?}", other),
    };
    assert!(contains_error_node(underline_content));
}

#[test]
fn nonstrict_direct_error_survives_trailing_outer_generic() {
    let output = parse_with_items(
        &[
            text_command_item(),
            command_item("underline", CommandKind::Prefix, AllowedMode::Math, "m"),
            command_item("underline", CommandKind::Prefix, AllowedMode::Text, "m:T"),
        ],
        r"\text{\underline{a^2}$}",
        false,
    );

    assert_eq!(
        diagnostic_kinds(&output),
        vec![
            ParseDiagnosticKind::TextScriptError,
            ParseDiagnosticKind::UnclosedInlineMath,
        ]
    );
    assert_eq!(
        collect_messages(&output),
        vec![
            "Scripted syntax is not allowed in Text mode",
            "Unclosed inline math: missing closing '$'",
        ]
    );
    assert!(output.document().is_some(), "should keep a partial result");

    let result = output
        .document()
        .expect("mixed direct/generic error should keep a partial result");
    assert!(contains_command_named(&result.to_syntax(), "underline"));
    assert!(contains_error_node(&result.to_syntax()));
}

#[test]
fn nonstrict_command_direct_error_survives_trailing_outer_generic() {
    let output = parse_with_items(
        &[text_command_item(), frac_command_item()],
        r"\text{\frac{a}{b}$}",
        false,
    );

    assert_eq!(
        diagnostic_kinds(&output),
        vec![
            ParseDiagnosticKind::CommandModeError,
            ParseDiagnosticKind::UnclosedInlineMath,
        ]
    );
    assert_eq!(
        collect_messages(&output),
        vec![
            r"Command \frac is not allowed in text mode",
            "Unclosed inline math: missing closing '$'",
        ]
    );
    assert!(output.document().is_some(), "should keep a partial result");

    let result = output
        .document()
        .expect("command mixed error should keep a partial result");
    assert!(contains_command_named(&result.to_syntax(), "text"));

    let syntax = result.to_syntax();
    let root_children = match &syntax {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {:?}", other),
    };
    let text_args = match root_children.first() {
        Some(SyntaxNode::Command { name, args, .. }) => {
            assert_eq!(name, "text");
            args
        }
        other => panic!("expected first child to be \\text, got {:?}", other),
    };
    let text_arg = text_args[0]
        .as_ref()
        .expect("text should keep its argument slot");
    let text_content = match &text_arg.value {
        ArgumentValue::TextContent(node) => node,
        other => panic!("expected text content, got {:?}", other),
    };
    assert!(contains_error_node(text_content));
}

#[test]
fn generic_only_content_error_is_not_filtered_out() {
    let output = parse_with_items(&[text_command_item()], r"\text{$x}", false);

    assert_eq!(
        collect_messages(&output),
        vec!["Unclosed inline math: missing closing '$'"]
    );
    assert!(
        output.document().is_some(),
        "generic-only content error should still keep outer text shell"
    );

    let result = output
        .document()
        .expect("generic-only content error should keep a partial result");
    let syntax = result.to_syntax();
    let root_children = match &syntax {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {:?}", other),
    };
    let text_args = match root_children.first() {
        Some(SyntaxNode::Command { name, args, .. }) => {
            assert_eq!(name, "text");
            args
        }
        other => panic!("expected first child to be \\text, got {:?}", other),
    };
    let text_arg = text_args[0]
        .as_ref()
        .expect("text should keep its argument slot");
    let text_content = match &text_arg.value {
        ArgumentValue::TextContent(node) => node,
        other => panic!("expected text content argument, got {:?}", other),
    };
    match text_content {
        SyntaxNode::Error { message, .. } => {
            assert_eq!(message, "Unclosed inline math: missing closing '$'");
        }
        other => panic!("expected recovered Error node, got {:?}", other),
    }
}

#[test]
fn recover_false_keeps_nonstrict_unknowns_without_partial_recovery() {
    let config = ParseConfig {
        abort_on_error: true,
        ..Default::default()
    };
    let output = parse_shared(r"\unknowncmd {", &config);

    assert!(
        output.document().is_none(),
        "recover=false should not keep a partial tree for malformed input"
    );
    assert_eq!(
        diagnostic_kinds(&output),
        [ParseDiagnosticKind::UnclosedGroup]
    );
    let span = &output.diagnostics[0].span;
    assert_eq!((span.start, span.end), (13, 13));
    assert!(
        output.diagnostics[0].expected.iter().any(|e| e == "'}'"),
        "{:?}",
        output.diagnostics
    );
}

#[test]
fn nonstrict_recover_handles_unclosed_nested_groups_without_exponential_retry() {
    let src = format!("{}x", "{".repeat(18));

    let started = Instant::now();
    let output = parse_shared(&src, &ParseConfig::LENIENT);
    let elapsed = started.elapsed();

    assert!(
        output.document().is_some(),
        "recovery should keep a partial tree"
    );
    assert!(
        !output.diagnostics.is_empty(),
        "unclosed groups should report diagnostics"
    );
    assert!(
        elapsed < Duration::from_millis(250),
        "recover=true should not retry exponentially for unclosed nested groups; elapsed={elapsed:?}"
    );
}

#[test]
fn max_group_depth_exceeded_reports_public_kind() {
    let config = ParseConfig {
        max_group_depth: 1,
        ..ParseConfig::LENIENT
    };
    let output = parse_shared("{{x}}", &config);

    assert!(
        output
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == ParseDiagnosticKind::MaxGroupDepthExceeded),
        "expected max depth diagnostic, got {:?}",
        output.diagnostics
    );
    let result = output
        .document()
        .expect("max depth should keep an error node");
    assert!(
        contains_error_node(&result.to_syntax()),
        "max depth should produce an Error node"
    );
}

#[test]
fn max_group_depth_restored_between_sibling_groups() {
    // Sequential sibling groups each enter and exit a fresh scope; the depth
    // counter must be restored on group exit so that with max_group_depth = 2
    // a string of single-level groups parses cleanly.  Regression guard for
    // ParserState::enter_group's RAII drop.
    let config = ParseConfig {
        max_group_depth: 2,
        ..ParseConfig::LENIENT
    };
    let output = parse_shared("{a}{b}{c}", &config);
    assert!(
        output.diagnostics.is_empty(),
        "depth must be restored between sibling groups, got {:?}",
        output.diagnostics
    );
}

#[test]
fn nested_content_arguments_merge_inner_direct_error_once() {
    let output = parse_with_items(
        &[
            text_command_item(),
            command_item("fbox", CommandKind::Prefix, AllowedMode::Text, "m:T"),
            command_item("underline", CommandKind::Prefix, AllowedMode::Math, "m"),
            command_item("underline", CommandKind::Prefix, AllowedMode::Text, "m:T"),
        ],
        r"\text{\fbox{\underline{a^2}}}",
        false,
    );

    assert_eq!(
        collect_messages(&output),
        vec!["Scripted syntax is not allowed in Text mode"]
    );

    let result = output
        .document()
        .expect("nested content arguments should still keep a partial result");

    assert!(contains_command_named(&result.to_syntax(), "text"));
    assert!(contains_command_named(&result.to_syntax(), "fbox"));
    assert!(contains_error_node(&result.to_syntax()));
}

#[test]
fn empty_text_content_argument_stays_on_success_path() {
    let output = parse_with_items(&[text_command_item()], r"\text{}", false);

    assert!(output.diagnostics.is_empty());

    let result = output
        .document()
        .expect("empty text content should stay on the success path");

    let syntax = result.to_syntax();
    let root_children = match &syntax {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {:?}", other),
    };
    let text_args = match root_children.first() {
        Some(SyntaxNode::Command { name, args, .. }) => {
            assert_eq!(name, "text");
            args
        }
        other => panic!("expected first child to be \\text, got {:?}", other),
    };
    let text_arg = text_args[0]
        .as_ref()
        .expect("text should keep its argument slot");
    match &text_arg.value {
        ArgumentValue::TextContent(SyntaxNode::Group { children, .. }) => {
            assert!(children.is_empty(), "expected an empty content group");
        }
        other => panic!("expected empty text content group, got {:?}", other),
    }
}

#[test]
fn strict_content_scripted_error_keeps_inner_span() {
    let output = parse_with_items(
        &[
            text_command_item(),
            command_item("underline", CommandKind::Prefix, AllowedMode::Math, "m"),
            command_item("underline", CommandKind::Prefix, AllowedMode::Text, "m:T"),
        ],
        r"\text{\underline{a^2}}",
        true,
    );

    assert_first_diagnostic_span_eq(&output, r"\text{\underline{a^2}}", "^");
}

#[test]
fn nonstrict_content_command_error_keeps_original_inner_span() {
    let src = r"\text{\frac{\frac}{b}}";
    let output = parse_with_items(&[text_command_item(), frac_command_item()], src, false);

    assert_eq!(
        collect_messages(&output),
        vec![r"Command \frac is not allowed in text mode"]
    );
    assert_first_diagnostic_span_eq(&output, src, r"\frac");

    let outer_frac_start = src.find(r"\frac{").expect("should find outer frac");
    assert_eq!(output.diagnostics[0].span.start, outer_frac_start);
}

#[test]
fn diagnostics_serialize_includes_contexts_field() {
    let output = parse_shared(r"\unknowncmd", &texform_core::parse::ParseConfig::STRICT);
    let json = serde_json::to_value(output.diagnostics()).unwrap();
    let diagnostics = json.as_array().unwrap();
    assert!(!diagnostics.is_empty());
    let diagnostic = &diagnostics[0];
    assert!(diagnostic.get("message").is_some());
    assert!(diagnostic.get("span").is_some());
    assert!(diagnostic.get("expected").is_some());
    assert!(diagnostic.get("contexts").is_some());
    assert!(diagnostic.get("kind").is_some());
}

#[test]
fn invalid_left_delimiter_reports_root_cause_and_contexts() {
    let output = parse_shared(
        r"\begin{aligned}\left\foo x \right)\end{aligned}",
        &texform_core::parse::ParseConfig::default(),
    );
    assert!(!output.diagnostics.is_empty(), "should have diagnostics");

    let diagnostic = &output.diagnostics[0];
    assert_eq!(diagnostic.message, "invalid \\left delimiter");

    let labels: Vec<&str> = diagnostic
        .contexts
        .iter()
        .map(|context| context.label.as_str())
        .collect();
    assert!(labels.contains(&"left-delimited group"));
    assert!(labels.contains(&"environment body"));
}

#[test]
fn invalid_left_delimiter_reports_bare_left_context_only() {
    let output = parse_shared(
        r"\left\foo x \right)",
        &texform_core::parse::ParseConfig::default(),
    );
    assert!(!output.diagnostics.is_empty(), "should have diagnostics");

    let diagnostic = &output.diagnostics[0];
    assert_eq!(diagnostic.message, "invalid \\left delimiter");

    let labels: Vec<&str> = diagnostic
        .contexts
        .iter()
        .map(|context| context.label.as_str())
        .collect();
    assert!(labels.contains(&"left-delimited group"));
    assert!(!labels.contains(&"environment body"));
}

#[test]
fn partial_result_keeps_outer_delimited_group_and_following_siblings() {
    let output = parse_shared(
        r"\left( \begin{matrix} a \end{align} \right) + z",
        &texform_core::parse::ParseConfig::default(),
    );
    assert!(!output.diagnostics.is_empty(), "should have diagnostics");

    let result = output.document().expect("should produce a partial result");

    let syntax = result.to_syntax();
    let root_children = match &syntax {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {:?}", other),
    };

    let delimited_children = match root_children.first() {
        Some(SyntaxNode::Group {
            kind: texform_interface::syntax_node::GroupKind::Delimited { .. },
            children,
            ..
        }) => children,
        other => panic!(
            "expected first child to be a delimited group, got {:?}",
            other
        ),
    };

    assert!(
        delimited_children
            .iter()
            .any(|child| matches!(child, SyntaxNode::Error { .. })),
        "delimited group should keep an error placeholder"
    );
    assert!(
        root_children
            .iter()
            .any(|child| matches!(child, SyntaxNode::Char('+'))),
        "following siblings should still contain '+'"
    );
    assert!(
        root_children
            .iter()
            .any(|child| matches!(child, SyntaxNode::Char('z'))),
        "following siblings should still contain 'z'"
    );
}

#[test]
fn partial_result_json_contains_error_node() {
    let output = parse_shared(
        r"\left( \begin{matrix} a \end{align} \right) + z",
        &texform_core::parse::ParseConfig::default(),
    );
    assert!(!output.diagnostics.is_empty(), "should have diagnostics");

    let node_json = serde_json::to_value(
        output
            .document()
            .expect("partial result should contain a document")
            .to_syntax(),
    )
    .expect("partial document should serialize to JSON");
    let node_text =
        serde_json::to_string(&node_json).expect("result.to_syntax() JSON should stringify");

    assert!(
        node_text.contains("\"Error\""),
        "result.to_syntax() JSON should expose the recovered Error node: {node_text}"
    );
    assert!(
        node_text.contains("Environment name mismatch")
            && node_text.contains("\\end{matrix}")
            && node_text.contains("\\end{align}"),
        "result.to_syntax() JSON should preserve the normalized recovered environment mismatch message: {node_text}"
    );
}

#[test]
fn partial_result_keeps_outer_environment_on_inner_environment_error() {
    let src = r"\begin{matrix} \begin{align} x \end{matrix}";
    let output = parse_shared(src, &texform_core::parse::ParseConfig::default());
    assert!(!output.diagnostics.is_empty(), "should have diagnostics");
    assert_eq!(
        output.diagnostics[0].message,
        "Environment name mismatch: expected \\end{align}, found \\end{matrix}",
        "inner environment mismatch should stay more specific than an outer missing-end error"
    );
    assert_first_diagnostic_span_eq(&output, src, r"\end{matrix}");
    assert_first_diagnostic_expected_found(&output, &[r"\end{align}"], Some(r"\end{matrix}"));

    let result = output.document().expect("should produce a partial result");

    let syntax = result.to_syntax();
    let root_children = match &syntax {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {:?}", other),
    };

    let body_children = match root_children.first() {
        Some(SyntaxNode::Environment { name, body, .. }) => {
            assert_eq!(name, "matrix");
            match body.as_ref() {
                SyntaxNode::Group { children, .. } => children,
                other => panic!("expected matrix body group, got {:?}", other),
            }
        }
        other => panic!("expected first child to be an environment, got {:?}", other),
    };

    assert!(
        body_children
            .iter()
            .any(|child| matches!(child, SyntaxNode::Error { .. })),
        "matrix body should keep an error placeholder for the broken inner environment"
    );
}

#[test]
fn partial_result_keeps_following_siblings_after_environment_mismatch() {
    let src = r"\begin{matrix} x \end{align} + z";
    let output = parse_shared(src, &texform_core::parse::ParseConfig::default());
    assert!(!output.diagnostics.is_empty(), "should have diagnostics");
    assert_eq!(
        output.diagnostics[0].message,
        "Environment name mismatch: expected \\end{matrix}, found \\end{align}"
    );
    assert_first_diagnostic_span_eq(&output, src, r"\end{align}");
    assert_first_diagnostic_expected_found(&output, &[r"\end{matrix}"], Some(r"\end{align}"));

    let result = output.document().expect("should produce a partial result");

    let syntax = result.to_syntax();
    let root_children = match &syntax {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {:?}", other),
    };

    assert!(
        root_children
            .iter()
            .any(|child| matches!(child, SyntaxNode::Error { .. })),
        "root should keep an error placeholder for the broken environment"
    );
    assert!(
        root_children
            .iter()
            .any(|child| matches!(child, SyntaxNode::Char('+'))),
        "following siblings should still contain '+'"
    );
    assert!(
        root_children
            .iter()
            .any(|child| matches!(child, SyntaxNode::Char('z'))),
        "following siblings should still contain 'z'"
    );
}

#[test]
fn environment_mismatch_rewrite_does_not_capture_later_generic_errors() {
    let src = r"\begin{matrix} x \end{align}}";
    let output = parse_shared(src, &texform_core::parse::ParseConfig::default());
    assert_eq!(
        output.diagnostics.len(),
        2,
        "should keep two distinct diagnostics"
    );

    let mismatch = &output.diagnostics[0];
    assert_eq!(
        mismatch.message,
        "Environment name mismatch: expected \\end{matrix}, found \\end{align}"
    );
    assert_eq!(&src[mismatch.span.start..mismatch.span.end], r"\end{align}");

    let trailing_brace = &output.diagnostics[1];
    assert_eq!(trailing_brace.message, "found '}' expected end of input");
    assert_eq!(
        &src[trailing_brace.span.start..trailing_brace.span.end],
        "}"
    );
    assert_eq!(trailing_brace.expected, ["end of input"]);
    assert_eq!(trailing_brace.found.as_deref(), Some("}"));
}

mod parser_diagnostic_regressions {
    use super::support::parser::*;
    use texform_core::parse::{
        AllowedMode, CommandKind, ContextItem, ParseConfig, ParseContext, ParseDiagnosticKind,
    };
    use texform_interface::syntax_node::ContentMode;

    #[test]
    fn test_bare_left_reports_invalid_left_delimiter() {
        let diagnostics = parse(r"\left\foo x \right)", false).unwrap_err();
        assert_eq!(diagnostics[0], "invalid \\left delimiter");
    }

    #[test]
    fn invalid_left_delimiter_reports_root_cause_and_contexts() {
        let src = r"\begin{aligned}\probe[\left\foo x]\end{aligned}";
        let output = test_context_with_items([
            ContextItem::from(environment_item(
                "aligned",
                AllowedMode::Math,
                ContentMode::Math,
                "",
            )),
            ContextItem::from(command_item(
                "probe",
                CommandKind::Prefix,
                AllowedMode::Math,
                "o",
            )),
        ])
        .parse(src, &ParseConfig::LENIENT);

        assert!(
            output.document().is_some(),
            "recoverable subparse should keep a partial result"
        );

        let diagnostic = output
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message == "invalid \\left delimiter")
            .unwrap_or_else(|| panic!("diagnostics: {:?}", output.diagnostics));
        assert_eq!(diagnostic.contexts.len(), 3);

        let environment_context = diagnostic
            .contexts
            .iter()
            .find(|context| context.label == "environment body")
            .expect("missing environment body context");

        let argument_context = diagnostic
            .contexts
            .iter()
            .find(|context| context.label == "command argument")
            .expect("missing command argument context");

        let left_context = diagnostic
            .contexts
            .iter()
            .find(|context| context.label == "left-delimited group")
            .expect("missing left-delimited group context");

        assert_eq!(
            &src[argument_context.span.start..argument_context.span.end],
            r"[\left\foo x]"
        );
        assert_eq!(
            &src[environment_context.span.start..environment_context.span.end],
            r"\probe[\left\foo"
        );

        assert_eq!(
            &src[left_context.span.start..left_context.span.end],
            r"\left\foo"
        );
    }

    #[test]
    fn test_later_left_item_reports_invalid_left_delimiter() {
        let diagnostics = parse(r"\left( x \right) + \left\foo y \right)", false).unwrap_err();
        assert_eq!(diagnostics[0], "invalid \\left delimiter");
    }

    #[test]
    fn test_comment_truncated_argument_reports_specific_kind() {
        let output = test_context().parse(
            r"\frac{%\ change \ in \ x}{%\ change \ in \ y}",
            &ParseConfig::LENIENT,
        );

        let diagnostic = output
            .diagnostics
            .first()
            .unwrap_or_else(|| panic!("expected diagnostic, got output: {:?}", output.document()));
        assert_eq!(
            diagnostic.kind,
            ParseDiagnosticKind::CommentTruncatedArgument
        );
        assert_eq!(
            diagnostic.message,
            "Unescaped % starts a comment inside this argument"
        );
    }

    #[test]
    fn test_math_shift_inside_formula_reports_specific_kind() {
        let output = test_context_with_items([environment_item(
            "cases",
            AllowedMode::Math,
            ContentMode::Math,
            "",
        )])
        .parse(
            r"f_X(x) = \begin{cases}$1000 & 0.01\\$0 & 0.99\end{cases}",
            &ParseConfig::LENIENT,
        );

        let diagnostic = output
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.kind == ParseDiagnosticKind::UnexpectedMathShift)
            .unwrap_or_else(|| panic!("diagnostics: {:?}", output.diagnostics));
        assert_eq!(
            diagnostic.message,
            "Unexpected $ inside a math formula; it looks like a currency marker"
        );
    }

    #[test]
    fn test_unknown_command_strict() {
        // "\unknown{x}" in strict mode should error
        let result = parse(r"\unknown{x}", true);
        assert!(result.is_err());
    }

    #[test]
    fn test_unknown_environment_strict() {
        let result = parse(r"\begin{foo}a\end{foo}", true);
        assert_eq!(result.unwrap_err(), vec!["Unknown environment: foo"]);
    }

    #[test]
    fn test_ambiguous_over_reports_diagnostic() {
        let output = super::parse_shared(r"a \over b + 1 \over c", &ParseConfig::STRICT);
        assert!(
            output.document().is_none(),
            "ambiguous repeated top-level infix should fail"
        );
        let diagnostic = output
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.kind == ParseDiagnosticKind::AmbiguousInfix)
            .unwrap_or_else(|| panic!("diagnostics: {:?}", output.diagnostics));
        assert_eq!(diagnostic.message, r"Ambiguous use of \over");
    }

    #[test]
    fn test_repeated_over_still_reports_ambiguous_infix_kind() {
        let output = test_context().parse(r"a \over b + 1 \over c", &ParseConfig::LENIENT);

        let diagnostic = output
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message == "Ambiguous use of \\over")
            .unwrap_or_else(|| panic!("diagnostics: {:?}", output.diagnostics));
        assert_eq!(diagnostic.kind, ParseDiagnosticKind::AmbiguousInfix);
    }

    #[test]
    fn test_environment_name_mismatch() {
        let result = parse(r"\begin{matrix}a\end{align}", false);
        assert!(result.is_err());
    }

    #[test]
    fn test_environment_missing_end_errors() {
        let errors = parse(r"\begin{matrix}", false).expect_err("expected missing end error");
        let debug = format!("{errors:?}");
        assert!(
            debug.contains("\\end{matrix}"),
            "Unexpected errors: {debug}"
        );
    }

    #[test]
    fn test_bare_prime_cannot_be_a_script_operand() {
        for source in ["f^'", "f_'", "f'^'"] {
            assert!(parse(source, false).is_err(), "{source}");
            let output = ParseContext::shared().parse(source, &ParseConfig::default());
            assert!(output.try_into_document().is_err(), "{source}");
        }
    }

    #[test]
    fn test_prime_runs_split_by_subscript_error() {
        for source in ["f'_a'", "' _a '"] {
            assert!(parse(source, false).is_err(), "{source}");
        }
    }

    #[test]
    fn test_double_superscript_error() {
        assert!(parse(r"x^2^3", false).is_err());
    }

    #[test]
    fn test_double_subscript_error() {
        assert!(parse(r"x_2_3", false).is_err());
    }

    #[test]
    fn test_prime_after_superscript_error() {
        assert!(parse(r"x^a'", false).is_err());
    }
}

fn reject_recover_config() -> ParseConfig {
    ParseConfig {
        reject_unknown: true,
        abort_on_error: false,
        ..Default::default()
    }
}

fn root_child_nodes(output: &ParseResult) -> Vec<SyntaxNode> {
    match output
        .document()
        .unwrap_or_else(|| panic!("expected a document, diagnostics={:?}", output.diagnostics))
        .to_syntax()
    {
        SyntaxNode::Root { children, .. } => children,
        other => panic!("expected root node, got {other:?}"),
    }
}

fn assert_error_snippet(node: &SyntaxNode, snippet: &str) {
    match node {
        SyntaxNode::Error {
            snippet: actual, ..
        } => assert_eq!(actual, snippet),
        other => panic!("expected Error({snippet:?}), got {other:?}"),
    }
}

fn assert_explicit_group_chars(node: &SyntaxNode, chars: &[char]) {
    match node {
        SyntaxNode::Group {
            kind: GroupKind::Explicit,
            children,
            ..
        } => {
            let actual: Vec<char> = children
                .iter()
                .map(|child| match child {
                    SyntaxNode::Char(c) => *c,
                    other => panic!("expected char child, got {other:?}"),
                })
                .collect();
            assert_eq!(actual, chars);
        }
        other => panic!("expected explicit group, got {other:?}"),
    }
}

fn diagnostic_kinds(output: &ParseResult) -> Vec<ParseDiagnosticKind> {
    output.diagnostics.iter().map(|d| d.kind).collect()
}

#[test]
fn unknown_command_alone_is_recovered_under_reject() {
    let src = r"\mycmd";
    let output = parse_shared(src, &reject_recover_config());
    let children = root_child_nodes(&output);
    assert_eq!(children.len(), 1);
    assert_error_snippet(&children[0], r"\mycmd");
    assert!(output.document().unwrap().has_errors());
    assert!(output.document().unwrap().errors().next().is_some());
    assert_eq!(
        diagnostic_kinds(&output),
        vec![ParseDiagnosticKind::UnknownCommand]
    );
    assert_eq!(output.diagnostics[0].span.start, 0);
    assert_eq!(output.diagnostics[0].span.end, 6);
}

#[test]
fn unknown_command_before_balanced_group_keeps_the_group() {
    let src = r"\mycmd{x}";
    let output = parse_shared(src, &reject_recover_config());
    let children = root_child_nodes(&output);
    assert_eq!(children.len(), 2, "{children:?}");
    assert_error_snippet(&children[0], r"\mycmd");
    assert_explicit_group_chars(&children[1], &['x']);
    assert_eq!(
        output.document().unwrap().to_latex().expect("serialize"),
        r"\mycmd { x }"
    );
    assert!(output.document().unwrap().has_errors());
    assert!(output.document().unwrap().errors().next().is_some());
    assert_eq!(output.diagnostics.len(), 1, "{:?}", output.diagnostics);
    assert_eq!(
        output.diagnostics[0].kind,
        ParseDiagnosticKind::UnknownCommand
    );
    assert_eq!(output.diagnostics[0].span.start, 0);
    assert_eq!(output.diagnostics[0].span.end, 6);
}

#[test]
fn unknown_command_before_group_keeps_following_siblings() {
    let src = r"\mycmd{x}+y";
    let output = parse_shared(src, &reject_recover_config());
    let children = root_child_nodes(&output);
    assert_eq!(children.len(), 4, "{children:?}");
    assert_error_snippet(&children[0], r"\mycmd");
    assert_explicit_group_chars(&children[1], &['x']);
    assert_eq!(children[2], SyntaxNode::Char('+'));
    assert_eq!(children[3], SyntaxNode::Char('y'));
    assert_eq!(
        diagnostic_kinds(&output),
        vec![ParseDiagnosticKind::UnknownCommand]
    );
}

#[test]
fn unknown_command_before_nested_group_keeps_inner_group() {
    let src = r"\mycmd{{x}}";
    let output = parse_shared(src, &reject_recover_config());
    let children = root_child_nodes(&output);
    assert_eq!(children.len(), 2, "{children:?}");
    assert_error_snippet(&children[0], r"\mycmd");
    match &children[1] {
        SyntaxNode::Group {
            kind: GroupKind::Explicit,
            children: outer,
            ..
        } => {
            assert_eq!(outer.len(), 1);
            assert_explicit_group_chars(&outer[0], &['x']);
        }
        other => panic!("expected outer group, got {other:?}"),
    }
}

#[test]
fn unknown_command_inside_outer_group_recovers_locally() {
    let src = r"{\mycmd{x}}";
    let output = parse_shared(src, &reject_recover_config());
    let children = root_child_nodes(&output);
    assert_eq!(children.len(), 1, "{children:?}");
    match &children[0] {
        SyntaxNode::Group {
            kind: GroupKind::Explicit,
            children: inner,
            ..
        } => {
            assert_eq!(inner.len(), 2, "{inner:?}");
            assert_error_snippet(&inner[0], r"\mycmd");
            assert_explicit_group_chars(&inner[1], &['x']);
        }
        other => panic!("expected group, got {other:?}"),
    }
    assert_eq!(
        diagnostic_kinds(&output),
        vec![ParseDiagnosticKind::UnknownCommand]
    );
}

#[test]
fn adjacent_unknown_commands_before_group_keep_both_diagnostics() {
    let src = r"\mycmd\other{x}";
    let output = parse_shared(src, &reject_recover_config());
    let children = root_child_nodes(&output);
    assert_eq!(children.len(), 3, "{children:?}");
    assert_error_snippet(&children[0], r"\mycmd");
    assert_error_snippet(&children[1], r"\other");
    assert_explicit_group_chars(&children[2], &['x']);
    assert_eq!(output.diagnostics.len(), 2, "{:?}", output.diagnostics);
    assert_eq!(
        output.diagnostics[0].kind,
        ParseDiagnosticKind::UnknownCommand
    );
    assert_eq!(output.diagnostics[0].span.start, 0);
    assert_eq!(output.diagnostics[0].span.end, 6);
    assert_eq!(
        output.diagnostics[1].kind,
        ParseDiagnosticKind::UnknownCommand
    );
    assert_eq!(output.diagnostics[1].span.start, 6);
    assert_eq!(output.diagnostics[1].span.end, 12);
}

#[test]
fn unknown_command_group_spans_use_utf8_bytes() {
    let src = r"\mycmd{é}";
    let output = parse_shared(src, &reject_recover_config());
    let children = root_child_nodes(&output);
    assert_eq!(children.len(), 2, "{children:?}");
    assert_error_snippet(&children[0], r"\mycmd");
    match &children[1] {
        SyntaxNode::Group {
            kind: GroupKind::Explicit,
            children: inner,
            ..
        } => {
            assert_eq!(inner, &vec![SyntaxNode::Char('é')]);
        }
        other => panic!("expected group, got {other:?}"),
    }
    assert_eq!(src.len(), 10);
    assert_eq!(&src[6..10], "{é}");
    assert_eq!(
        output.diagnostics[0].kind,
        ParseDiagnosticKind::UnknownCommand
    );
    assert_eq!(output.diagnostics[0].span.start, 0);
    assert_eq!(output.diagnostics[0].span.end, 6);
}

fn sqrt_arg_children(node: &SyntaxNode) -> Vec<SyntaxNode> {
    match node {
        SyntaxNode::Command { name, args, .. } => {
            assert_eq!(name, "sqrt");
            let content = args.iter().find_map(|slot| match slot.as_ref()?.value {
                ArgumentValue::MathContent(ref node) => Some(node.clone()),
                _ => None,
            });
            match content {
                Some(SyntaxNode::Group { children, .. }) => children,
                Some(other) => panic!("expected math group content, got {other:?}"),
                None => panic!("expected sqrt math argument, got {args:?}"),
            }
        }
        other => panic!("expected \\sqrt, got {other:?}"),
    }
}

#[test]
fn unknown_command_inside_sqrt_argument_recovers_locally() {
    let src = r"\sqrt{\mycmd{x}}";
    let output = parse_shared(src, &reject_recover_config());
    let children = root_child_nodes(&output);
    assert_eq!(children.len(), 1, "{children:?}");
    let arg_children = sqrt_arg_children(&children[0]);
    assert_eq!(arg_children.len(), 2, "{arg_children:?}");
    assert_error_snippet(&arg_children[0], r"\mycmd");
    assert_explicit_group_chars(&arg_children[1], &['x']);
    assert_eq!(output.diagnostics.len(), 1, "{:?}", output.diagnostics);
    assert_eq!(
        output.diagnostics[0].kind,
        ParseDiagnosticKind::UnknownCommand
    );
    assert!(output.document().unwrap().has_errors());
}

fn command_is_unknown(node: &SyntaxNode, name: &str) -> bool {
    match node {
        SyntaxNode::Command {
            name: node_name,
            known,
            ..
        } if node_name == name => !*known,
        SyntaxNode::Root { children, .. } | SyntaxNode::Group { children, .. } => {
            children.iter().any(|child| command_is_unknown(child, name))
        }
        SyntaxNode::Command { args, .. } => args.iter().any(|slot| {
            slot.as_ref().is_some_and(|arg| match &arg.value {
                ArgumentValue::MathContent(node)
                | ArgumentValue::TextContent(node)
                | ArgumentValue::OperatorNameContent(node) => command_is_unknown(node, name),
                _ => false,
            })
        }),
        _ => false,
    }
}

fn assert_lenient_unknown_command(src: &str, names: &[&str]) {
    let output = parse_shared(src, &ParseConfig::LENIENT);
    assert!(
        output.diagnostics.is_empty(),
        "{src}: {:?}",
        output.diagnostics
    );
    assert!(!output.document().unwrap().has_errors());
    let syntax = output.document().unwrap().to_syntax();
    assert!(
        !contains_error_node(&syntax),
        "{src} should not produce Error nodes: {syntax:?}"
    );
    for name in names {
        assert!(
            contains_command_named(&syntax, name),
            "{src} should keep unknown command \\{name}: {syntax:?}"
        );
        assert!(
            command_is_unknown(&syntax, name),
            "{src} should keep \\{name} as known: false: {syntax:?}"
        );
    }
}

fn assert_abort_unknown_command_only(src: &str) {
    let output = parse_shared(src, &ParseConfig::STRICT);
    assert!(
        output.document().is_none(),
        "{src} abort mode should not recover a document: {:?}",
        output.document().map(|d| d.to_syntax())
    );
    assert!(!output.diagnostics.is_empty(), "{src}");
    assert!(
        output
            .diagnostics
            .iter()
            .all(|d| d.kind == ParseDiagnosticKind::UnknownCommand),
        "{src}: {:?}",
        output.diagnostics
    );
}

#[test]
fn unknown_command_inputs_stay_lenient_and_abort_unchanged() {
    let cases: &[(&str, &[&str])] = &[
        (r"\mycmd", &["mycmd"]),
        (r"\mycmd{x}", &["mycmd"]),
        (r"\mycmd{x}+y", &["mycmd"]),
        (r"\mycmd{{x}}", &["mycmd"]),
        (r"{\mycmd{x}}", &["mycmd"]),
        (r"\mycmd\other{x}", &["mycmd", "other"]),
        (r"\mycmd{é}", &["mycmd"]),
        (r"\sqrt{\mycmd{x}}", &["mycmd"]),
    ];
    for (src, names) in cases {
        assert_lenient_unknown_command(src, names);
        assert_abort_unknown_command_only(src);
    }
}

#[test]
fn unclosed_frac_does_not_report_environment_name_mismatch() {
    let src = r"\frac{a}{b";
    for config in [reject_recover_config(), ParseConfig::LENIENT] {
        let output = parse_shared(src, &config);
        assert_error_snippet(&root_child_nodes(&output)[0], src);
        assert_eq!(output.diagnostics.len(), 1, "{:?}", output.diagnostics);
        assert_eq!(
            output.diagnostics[0].kind,
            ParseDiagnosticKind::ArgumentValidation
        );
        assert!(
            output.diagnostics[0]
                .message
                .contains("unclosed brace argument"),
            "{config:?}: {:?}",
            output.diagnostics
        );
    }
}

#[test]
fn environment_name_mismatch_still_reported_for_begin_end() {
    let src = r"\begin{matrix}a\end{pmatrix}";
    for config in [reject_recover_config(), ParseConfig::LENIENT] {
        let output = parse_shared(src, &config);
        assert!(output.document().is_some(), "{config:?}");
        assert!(output.document().unwrap().has_errors());
        assert!(
            output
                .diagnostics
                .iter()
                .any(|d| d.kind == ParseDiagnosticKind::EnvironmentNameMismatch
                    && d.message.contains("expected \\end{matrix}")
                    && d.message.contains("found \\end{pmatrix}")),
            "{config:?}: {:?}",
            output.diagnostics
        );
    }
}

fn assert_missing_script(
    src: &str,
    config: &ParseConfig,
    message: &str,
    expect_document: bool,
    found: Option<&str>,
) {
    let output = parse_shared(src, config);
    if expect_document {
        let document = output.document().expect(src);
        assert!(document.has_errors(), "{src}");
        assert!(contains_error_node(&document.to_syntax()), "{src}");
    } else {
        assert!(output.document().is_none(), "{src}");
    }
    let diagnostic = output
        .diagnostics
        .iter()
        .find(|d| d.message == message)
        .unwrap_or_else(|| panic!("{src}: {:?}", output.diagnostics));
    assert_eq!(
        diagnostic.kind,
        ParseDiagnosticKind::MissingScriptOperand,
        "{src}: {diagnostic:?}"
    );
    assert!(
        !diagnostic.expected.is_empty(),
        "{src}: expected must be non-empty"
    );
    assert_eq!(diagnostic.found.as_deref(), found, "{src}");
}

#[test]
fn missing_script_content_reports_missing_script_operand() {
    for config in [reject_recover_config(), ParseConfig::LENIENT] {
        assert_missing_script("x^", &config, "Missing superscript content", true, None);
        assert_missing_script("x_", &config, "Missing subscript content", true, None);
        assert_missing_script(
            "{x^}",
            &config,
            "Missing superscript content",
            true,
            Some("}"),
        );
    }
    assert_missing_script(
        "x^",
        &ParseConfig::STRICT,
        "Missing superscript content",
        false,
        None,
    );
}

#[test]
fn valid_scripts_remain_diagnostic_free() {
    for src in [r"x^{a}", r"x_{a}", r"x^{}", r"x^2_i", r"f'^2"] {
        for config in [
            reject_recover_config(),
            ParseConfig::LENIENT,
            ParseConfig::STRICT,
        ] {
            let output = parse_shared(src, &config);
            assert!(
                output.diagnostics.is_empty(),
                "{src} {config:?}: {:?}",
                output.diagnostics
            );
            let document = output.document().unwrap_or_else(|| panic!("{src}"));
            assert!(!document.has_errors(), "{src}");
        }
    }
}

#[test]
fn text_mode_script_stays_text_script_error() {
    let output = parse_shared(r"\text{x^2}", &reject_recover_config());
    assert_eq!(output.diagnostics.len(), 1, "{:?}", output.diagnostics);
    assert_eq!(
        output.diagnostics[0].kind,
        ParseDiagnosticKind::TextScriptError
    );
    assert_eq!(
        output.diagnostics[0].message,
        "Scripted syntax is not allowed in Text mode"
    );
}

#[test]
fn deep_unclosed_groups_and_empty_input_finish_quickly() {
    let empty = parse_shared("", &ParseConfig::LENIENT);
    assert!(empty.document().is_some());
    assert!(empty.diagnostics.is_empty());
    assert!(!empty.document().unwrap().has_errors());

    for src in ["{{{{x".to_string(), "{".repeat(18) + "x"] {
        let started = Instant::now();
        let output = parse_shared(&src, &ParseConfig::LENIENT);
        let elapsed = started.elapsed();
        assert!(
            output.document().is_some(),
            "{src}: recovery should keep a partial tree"
        );
        assert!(
            !output.diagnostics.is_empty(),
            "{src}: unclosed groups should report diagnostics"
        );
        assert!(
            elapsed < Duration::from_millis(250),
            "{src}: elapsed={elapsed:?}"
        );
    }
}

#[test]
fn invalid_character_reports_source_bytes_without_a_document() {
    // The non-ASCII prefix checks byte offsets; the environment and `\left`
    // exercise diagnostic rescans that must not lex past the invalid byte.
    for (src, offset, character) in [
        ("é\u{0}x", 2, "\u{0}"),
        ("\\begin{matrix}\u{1b}\\left x", 14, "\u{1b}"),
    ] {
        let output = parse_shared(src, &ParseConfig::default());
        assert!(output.document().is_none(), "{src:?}");
        assert_eq!(output.diagnostics.len(), 1, "{src:?}");
        let diagnostic = &output.diagnostics[0];
        assert_eq!(diagnostic.kind, ParseDiagnosticKind::InvalidCharacter);
        assert_eq!(diagnostic.span.start, offset);
        assert_eq!(diagnostic.span.end, offset + 1);
        assert_eq!(diagnostic.found.as_deref(), Some(character));
        assert!(
            diagnostic.message.contains(&format!("{character:?}")),
            "{diagnostic:?}"
        );
    }
}

#[test]
fn only_unsupported_control_characters_are_invalid() {
    for character in (0u8..32).chain([127]).map(char::from) {
        let src = format!("x{character}y");
        let output = parse_shared(&src, &ParseConfig::STRICT);
        if matches!(character, '\t' | '\n' | '\r' | '\u{c}') {
            assert!(output.diagnostics.is_empty(), "{src:?}");
        } else {
            assert_eq!(
                diagnostic_kinds(&output),
                [ParseDiagnosticKind::InvalidCharacter],
                "{src:?}"
            );
        }
    }

    let commented = parse_shared("x%\u{1b}\ny", &ParseConfig::STRICT);
    assert!(commented.diagnostics.is_empty());
}

#[test]
fn malformed_input_never_reports_parser_branch_failures() {
    for src in [
        "}",
        "{",
        "{x$",
        "$",
        r"\left(x",
        r"\begin{matrix}x",
        r"\frac{a}{b",
        r"\sqrt[x",
    ] {
        let reject_unknown = ParseConfig {
            reject_unknown: true,
            ..ParseConfig::LENIENT
        };
        for config in [reject_unknown, ParseConfig::LENIENT] {
            let output = parse_shared(src, &config);
            assert!(!output.diagnostics.is_empty(), "{src}");
            for diagnostic in &output.diagnostics {
                assert_ne!(diagnostic.message, "not a command", "{src}");
            }
        }
    }
}

#[test]
fn unclosed_explicit_group_reports_closing_brace_at_end_of_input() {
    let src = "{é";
    let output = parse_shared(src, &ParseConfig::STRICT);
    let diagnostic = &output.diagnostics[0];
    assert_eq!(diagnostic.kind, ParseDiagnosticKind::UnclosedGroup);
    assert!(
        diagnostic.expected.iter().any(|e| e == "'}'"),
        "{diagnostic:?}"
    );
    assert_eq!(diagnostic.found, None);
    let span = &diagnostic.span;
    assert_eq!((span.start, span.end), (src.len(), src.len()));
}

#[test]
fn missing_environment_end_reports_unclosed_environment() {
    // A missing `\end` is reported at end of input; an incomplete `\end`
    // header is reported over the header itself.
    for (src, start, found) in [
        (r"\begin{align}é", 15, None),
        (r"\begin{matrix}x\end", 15, Some(r"\end")),
        (r"\begin{matrix}x\end{matrix", 15, Some(r"\end{matrix")),
    ] {
        let reject_unknown = ParseConfig {
            reject_unknown: true,
            ..ParseConfig::LENIENT
        };
        for config in [reject_unknown, ParseConfig::LENIENT] {
            let output = parse_shared(src, &config);
            let diagnostic = output
                .diagnostics
                .iter()
                .find(|d| d.kind == ParseDiagnosticKind::UnclosedEnvironment)
                .unwrap_or_else(|| panic!("{src}: {:?}", output.diagnostics));
            let name = if src.contains("align") {
                "align"
            } else {
                "matrix"
            };
            assert_eq!(diagnostic.expected, [format!("\\end{{{name}}}")]);
            assert_eq!(diagnostic.found.as_deref(), found, "{src}");
            assert_eq!(diagnostic.span.start, start, "{src}");
            assert_eq!(diagnostic.span.end, src.len(), "{src}");
        }
    }
}

#[test]
fn argument_subparse_diagnostics_point_at_original_source() {
    // Argument content is re-parsed from a reconstruction that drops comments
    // and collapses whitespace; reported spans must still index the input.
    for src in [
        "\\root a%comment\n+\\bad\\of x",
        r"\root a  +  \bad\of x",
        "\\root {a%c\n+\\bad}\\of x",
        "\\buildrel a %c\n \\bad\\over x",
        "\\frac{a%comment\n+\\bad}{x}",
        r"\frac{a  +  \bad}{x}",
        "\\sqrt[a%comment\n+\\bad]{x}",
        "\\sqrt[{a %c\n]\\bad}]{x}",
        "\\frac{\\sqrt{a  %c\n+\\bad}}{x}",
        "\\frac{\\sqrt[a %c\n]{\\frac{b}{%c\n  \\bad}}}{x}",
    ] {
        let reject_unknown = ParseConfig {
            reject_unknown: true,
            ..ParseConfig::LENIENT
        };
        for config in [reject_unknown, ParseConfig::LENIENT] {
            let output = parse_shared(src, &config);
            if config.reject_unknown {
                let spans: Vec<_> = output
                    .diagnostics
                    .iter()
                    .map(|diagnostic| &src[diagnostic.span.start..diagnostic.span.end])
                    .collect();
                assert_eq!(spans, [r"\bad"], "{src}: {:?}", output.diagnostics);
            } else {
                assert!(
                    output.diagnostics.is_empty(),
                    "{src}: {:?}",
                    output.diagnostics
                );
            }
        }
    }
}

#[test]
fn unclosed_environment_at_eof_reports_unclosed_environment_kind() {
    // The unclosed brace group makes the parser fail with a raw end-of-input
    // error, which the diagnostic layer attributes to the open environment.
    for config in [ParseConfig::STRICT, ParseConfig::LENIENT] {
        let output = parse_shared(r"\begin{matrix} {a", &config);
        assert_eq!(
            diagnostic_kinds(&output),
            vec![ParseDiagnosticKind::UnclosedEnvironment],
            "abort_on_error={}: {:?}",
            config.abort_on_error,
            output.diagnostics
        );
        let diagnostic = &output.diagnostics[0];
        assert_eq!(
            diagnostic.message,
            r"Environment matrix missing closing \end{matrix}"
        );
        assert_eq!(diagnostic.expected, vec![r"\end{matrix}".to_string()]);
        assert_eq!(diagnostic.found, None);
    }
}

#[test]
fn environment_in_wrong_mode_reports_mode_error_kind_in_both_modes() {
    for config in [ParseConfig::STRICT, ParseConfig::LENIENT] {
        let output = parse_shared(r"\text{\begin{matrix}a\end{matrix}}", &config);
        assert_eq!(
            diagnostic_kinds(&output),
            vec![ParseDiagnosticKind::EnvironmentModeError],
            "abort_on_error={}: {:?}",
            config.abort_on_error,
            output.diagnostics
        );
        assert_eq!(
            output.diagnostics[0].message,
            "Environment matrix is not allowed in text mode"
        );
    }
}

#[test]
fn strict_semantic_errors_keep_inner_source_span() {
    // Strict parsing propagates the inner failure out of item and argument
    // parsers; it must not take the span of the enclosing item list.
    for src in [
        r"a+\bad",
        r"\sqrt{x}\bad",
        r"\frac{\bad}{x}",
        r"a+\frac{\bad}{x}",
        r"a+\frac{x}{\bad}",
        r"a+\sqrt[\bad]{x}",
        r"a+\frac{x}{\text{$\bad$}}",
        "\\frac{a%comment\n+\\bad}{x}",
        "\\frac{\\sqrt[a %c\n]{\\frac{b}{%c\n  \\bad}}}{x}",
    ] {
        let output = parse_shared(src, &ParseConfig::STRICT);
        let spans: Vec<_> = output
            .diagnostics
            .iter()
            .map(|diagnostic| &src[diagnostic.span.start..diagnostic.span.end])
            .collect();
        assert_eq!(spans, [r"\bad"], "{src}: {:?}", output.diagnostics);
        assert_eq!(
            diagnostic_kinds(&output),
            vec![ParseDiagnosticKind::UnknownCommand],
            "{src}"
        );
    }
}

#[test]
fn strict_expected_found_errors_keep_inner_source_span() {
    // Generic expected-token failures inside an argument must not merge into
    // the expectations of the enclosing list's first item.
    for (src, at, kind) in [
        (r"a+\frac{1}", "", ParseDiagnosticKind::ArgumentValidation),
        (r"a+\frac 1 }", "}", ParseDiagnosticKind::ArgumentValidation),
        (
            r"a+\frac 1 \over 2",
            r"\over",
            ParseDiagnosticKind::ArgumentValidation,
        ),
        (
            r"a+\frac 1 $",
            "$",
            ParseDiagnosticKind::UnexpectedMathShift,
        ),
        (
            r"a+\frac 1 \bad",
            r"\bad",
            ParseDiagnosticKind::UnknownCommand,
        ),
        (r"a+\text", "", ParseDiagnosticKind::ArgumentValidation),
        (r"a+\text }", "}", ParseDiagnosticKind::ArgumentValidation),
        (r"a+\text &", "&", ParseDiagnosticKind::ArgumentValidation),
        (r"a+\text ^", "^", ParseDiagnosticKind::TextScriptError),
        (
            r"a+\text \bad",
            r"\bad",
            ParseDiagnosticKind::UnknownCommand,
        ),
        (
            r"a+\hspace{x}",
            "x",
            ParseDiagnosticKind::ArgumentValidation,
        ),
        (
            r"a+\frac{\right)}{2}",
            r"\right",
            ParseDiagnosticKind::UnexpectedToken,
        ),
        (
            r"a+\text{a$x}",
            "$",
            ParseDiagnosticKind::UnclosedInlineMath,
        ),
        (
            r"a+\text{\begin{matrix}a\end{matrix}}",
            r"\begin{matrix}",
            ParseDiagnosticKind::EnvironmentModeError,
        ),
    ] {
        let output = parse_shared(src, &ParseConfig::STRICT);
        assert_eq!(
            diagnostic_kinds(&output),
            vec![kind],
            "{src}: {:?}",
            output.diagnostics
        );
        let span = &output.diagnostics[0].span;
        assert_eq!(
            &src[span.start..span.end],
            at,
            "{src}: {:?}",
            output.diagnostics
        );
        if at.is_empty() {
            assert_eq!(span.start, src.len(), "{src}");
        }
    }
}

#[test]
fn content_subwindow_recovery_depends_only_on_abort_on_error() {
    let abort_permissive = ParseConfig {
        reject_unknown: false,
        abort_on_error: true,
        ..Default::default()
    };

    for src in [r"\frac{a$}{b}", r"\frac{\right)}{2}", r"\text{$x}"] {
        for cfg in [ParseConfig::LENIENT, reject_recover_config()] {
            let output = parse_shared(src, &cfg);
            assert!(
                output.document().is_some(),
                "{src} ({cfg:?}) should recover the enclosing command shell"
            );
            assert!(
                output.document().unwrap().has_errors(),
                "{src} ({cfg:?}) should retain an Error node"
            );
            assert!(!output.diagnostics.is_empty(), "{src} ({cfg:?})");
        }
        for cfg in [ParseConfig::STRICT, abort_permissive.clone()] {
            let output = parse_shared(src, &cfg);
            assert!(
                output.document().is_none(),
                "{src} ({cfg:?}) should abort without a partial document"
            );
            assert!(!output.diagnostics.is_empty(), "{src} ({cfg:?})");
        }
    }
}

#[test]
fn unclosed_inline_math_points_at_its_own_opener() {
    // Closed inner formulas, including those nested in `\text`, must not be
    // mistaken for the unclosed opener.
    for (src, opener) in [
        (r"\text{$x}", 6),
        (r"\text{$a$ b $c}", 12),
        (r"\text{$x+\text{$y$}}", 6),
        (r"\frac{x}{\text{$a$ b $c}}", 21),
    ] {
        for config in [ParseConfig::STRICT, ParseConfig::LENIENT] {
            let output = parse_shared(src, &config);
            let diagnostic = &output.diagnostics[0];
            assert_eq!(
                diagnostic.kind,
                ParseDiagnosticKind::UnclosedInlineMath,
                "{src}: {:?}",
                output.diagnostics
            );
            assert_eq!(
                diagnostic.message, "Unclosed inline math: missing closing '$'",
                "{src}: {:?}",
                output.diagnostics
            );
            assert_eq!(
                diagnostic.expected,
                vec!["'$'"],
                "{src}: {:?}",
                output.diagnostics
            );
            assert_eq!(diagnostic.found, None, "{src}: {:?}", output.diagnostics);
            assert_eq!(
                (diagnostic.span.start, diagnostic.span.end),
                (opener, opener + 1),
                "{src} (abort_on_error={})",
                config.abort_on_error
            );
        }
    }
}

#[test]
fn failed_arguments_report_once_and_keep_later_errors() {
    for (src, expected) in [
        (r"a+\frac{1}", 1),
        (r"\hspace{\foo bar}", 1),
        (r"\begin{array}{@}a\end{array}", 1),
        (r"\text{a \hspace{x} b}", 1),
        (r"x^{2}^{3}", 1),
        (r"\left(\frac{1}\right)", 1),
        (r"\frac{a}{\sqrt{b}+c", 1),
        (r"{{a\over x\'}}", 1),
        (r"\hspace{\foo bar} + \badcmd", 2),
        (r"{\hspace{x} + \badcmd}", 2),
        (r"\hspace{x}{\hspace{y}}", 2),
        // The unread text argument is skipped rather than parsed as math.
        (r"\raisebox{1pt + 2pt}[1pt]{a_b_c}", 1),
        (r"\raisebox{1pt + 2pt}{a} + \badcmd", 2),
        (r"\begin{matrix}a&\hspace{x}b\\\badcmd\end{matrix}", 2),
        (r"\begin{array}{@}a\end{array}+\badcmd", 2),
    ] {
        let output = parse_shared(src, &reject_recover_config());
        assert_eq!(
            output.diagnostics.len(),
            expected,
            "{src}: {:?}",
            output.diagnostics
        );
        assert!(output.document().is_some(), "{src}");
    }
}
