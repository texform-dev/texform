use texform::bindings::{ParseConfigInput, TransformConfigInput};
use texform::{AllowedMode, Arg, ArgRef, CommandItem, CommandKind, ContentMode, ParseConfig};

use crate::config::ParserOptions;
use crate::engine::parse_result_parts;
use crate::{Document, KnowledgeBase, Parser};

#[cfg(target_arch = "wasm32")]
fn equiv_engine() -> crate::TransformEngine {
    crate::TransformEngine::new(
        Some(
            serde_wasm_bindgen::to_value(&serde_json::json!({
                "profile": "equiv",
            }))
            .expect("options should serialize"),
        ),
        None,
    )
    .expect("engine should build")
}

#[cfg(target_arch = "wasm32")]
fn parse_document(parser: &texform::Parser, src: &str) -> Document {
    Document::from_core(
        parser
            .parse(src)
            .try_into_document()
            .expect("parse should succeed")
            .0,
    )
}

#[test]
fn package_load_build_errors_use_facade_error_text() {
    let error = texform::KnowledgeBase::builder()
        .packages(&["missing"])
        .build()
        .expect_err("missing package should fail");

    assert_eq!(error.to_string(), "unknown package: missing");
}

#[test]
fn invalid_context_item_build_errors_include_item_name() {
    let error = texform::KnowledgeBase::builder()
        .packages(&[])
        .item(CommandItem::new(
            "foo",
            CommandKind::Prefix,
            AllowedMode::Math,
            "s:T",
        ))
        .build()
        .expect_err("invalid item should fail");
    let error = error.to_string();

    assert!(error.contains("foo"));
    assert!(error.contains("invalid argspec"));
}

#[test]
fn knowledge_base_packages_are_explicit() {
    let empty = texform::KnowledgeBase::builder()
        .packages(&[])
        .build()
        .unwrap();
    assert!(empty.lookup_command("frac", ContentMode::Math).is_none());
    assert!(
        texform::KnowledgeBase::default()
            .lookup_command("frac", ContentMode::Math)
            .is_some()
    );
}

#[test]
fn parser_none_config_uses_facade_default() {
    let parser =
        Parser::from_options(ParserOptions::default()).expect("default parser should build");

    let output = parser.inner.parse(r"\unknowncmd");
    assert!(output.document().is_some());
    assert!(output.diagnostics().is_empty());
}

#[test]
fn parse_config_input_uses_supplied_base_config() {
    let config = ParseConfigInput::default().into_config(ParseConfig::STRICT);

    assert!(config.reject_unknown);
    assert!(config.abort_on_error);
}

#[test]
fn transform_config_input_accepts_finalize_ast() {
    let input = TransformConfigInput {
        finalize_ast: Some(texform::bindings::FinalizeAstConfigInput {
            enabled: Some(false),
        }),
        ..Default::default()
    };
    let config = input.into_config(texform::Profile::Authoring.default_transform_config());

    assert!(!config.finalize_ast.enabled);
}

#[test]
#[cfg(target_arch = "wasm32")]
fn wasm_engine_transform_updates_own_document_in_place() {
    use wasm_bindgen::JsValue;

    let engine = equiv_engine();
    let document = parse_document(engine.inner.parser(), "{{x}}");

    let config = Some(
        serde_wasm_bindgen::to_value(&serde_json::json!({
            "rewrite": { "enabled": false },
            "lowerAttributes": { "enabled": false },
            "flattenGroups": { "enabled": true },
        }))
        .expect("config should serialize"),
    );
    engine
        .transform(&document, config.clone())
        .expect("transform should succeed");

    assert_eq!(document.to_latex(None).unwrap(), "x");

    let reported = parse_document(engine.inner.parser(), "{{x}}");
    let report = engine
        .transform_with_report(&reported, config)
        .expect("transform with report should succeed");
    let flatten_groups =
        js_sys::Reflect::get(&report, &JsValue::from_str("flattenGroups")).unwrap();
    assert!(js_sys::Reflect::has(&report, &JsValue::from_str("flattenGroups")).unwrap());
    assert!(js_sys::Reflect::has(&flatten_groups, &JsValue::from_str("guardHits")).unwrap());
    assert!(!js_sys::Reflect::has(&report, &JsValue::from_str("iterations")).unwrap());
    assert_eq!(reported.to_latex(None).unwrap(), "x");
}

#[test]
#[cfg(target_arch = "wasm32")]
fn wasm_engine_transform_rejects_different_knowledge_base() {
    use wasm_bindgen::JsValue;

    let engine = equiv_engine();
    let parsed_document = parse_document(engine.inner.parser(), "x");
    let syntax = parsed_document.to_syntax().expect("syntax should export");
    let document = Document::from_syntax(
        syntax,
        Some(KnowledgeBase {
            inner: texform::KnowledgeBase::builder().build().unwrap(),
        }),
    )
    .expect("syntax should rebuild document");

    let error = engine
        .transform(&document, None)
        .expect_err("different knowledge bases must not be transformed");

    assert_eq!(
        js_sys::Reflect::get(&error, &JsValue::from_str("kind"))
            .expect("kind should exist")
            .as_string()
            .as_deref(),
        Some("transform")
    );
}

#[test]
fn wasm_parse_result_parts_keep_document_and_diagnostics() {
    let parser =
        Parser::from_options(ParserOptions::default()).expect("default parser should build");
    let config = ParseConfigInput {
        reject_unknown: Some(true),
        abort_on_error: Some(false),
        max_group_depth: None,
    }
    .into_config(parser.inner.default_parse_config().clone());

    let (document, diagnostics) =
        parse_result_parts(parser.inner.parse_with(r"\unknowncmd", &config));

    let document = document.expect("partial document should be retained");
    assert!(document.has_errors());
    assert!(!diagnostics.is_empty());
}

#[test]
fn wasm_rejects_cross_document_nodes() {
    let first = Document::default();
    let second = Document::default();
    let root = first.root().expect("root should be available");
    let foreign = second
        .create_char("x", None)
        .expect("char should be created");

    assert!(
        first.append_child(&root, &foreign).is_err(),
        "foreign child should be rejected"
    );
}

#[test]
fn wasm_create_command_with_arg_roundtrips_latex() {
    let document = Document::default();
    let arg = document
        .create_char("x", None)
        .expect("arg should be created");
    let command = document
        .create_command_with_args("sqrt", vec![Arg::Absent, Arg::Node(arg.id)])
        .expect("command should be created");

    document
        .append_child(
            &document.root().expect("root should be available"),
            &command,
        )
        .expect("command should be appended");

    let arg_kind = command
        .with_ref(|node| match node.arg(1).expect("arg should be present") {
            ArgRef::Math(node) => {
                assert!(node.is_char('x'));
                "Math"
            }
            _ => "Other",
        })
        .expect("arg should be readable");

    assert_eq!(arg_kind, "Math");
    assert_eq!(document.to_latex(None).unwrap(), r"\sqrt { x }");
}

#[test]
#[cfg(target_arch = "wasm32")]
fn wasm_node_exposes_prime_count() {
    use std::rc::Rc;

    use crate::Node;

    let parser = texform::Parser::builder()
        .knowledge_base(
            texform::KnowledgeBase::builder()
                .packages(&["base"])
                .build()
                .unwrap(),
        )
        .build();
    let document = parse_document(&parser, "f''");
    let root = document.root().expect("root should be available");
    let scripted_id = root
        .with_ref(|node| node.children().next().expect("scripted child").id())
        .expect("scripted child should be readable");
    let scripted = Node::from_parts(Rc::clone(&document.inner), scripted_id);
    let prime_id = scripted
        .with_ref(|node| node.superscript().expect("prime superscript").id())
        .expect("prime should be readable");
    let prime = Node::from_parts(Rc::clone(&document.inner), prime_id);

    assert_eq!(prime.kind().unwrap(), "prime");
    assert_eq!(prime.prime_count().unwrap().as_f64(), Some(2.0));
}

#[test]
fn normalize_config_input_can_disable_finalize_ast() {
    let base = texform::NormalizeConfig {
        parse: ParseConfig::LENIENT,
        transform: texform::Profile::Corpus.default_transform_config(),
    };
    let input = texform::bindings::NormalizeConfigInput {
        finalize_ast: Some(texform::bindings::FinalizeAstConfigInput {
            enabled: Some(false),
        }),
        ..Default::default()
    };
    let config = input.into_config(base);

    assert!(!config.transform.finalize_ast.enabled);
}

#[test]
fn wasm_rejects_read_only_error_document_editing() {
    let parser =
        Parser::from_options(ParserOptions::default()).expect("default parser should build");
    let config = ParseConfigInput {
        reject_unknown: Some(true),
        abort_on_error: Some(false),
        max_group_depth: None,
    }
    .into_config(parser.inner.default_parse_config().clone());
    let (document, diagnostics) =
        parse_result_parts(parser.inner.parse_with(r"\unknowncmd", &config));
    assert!(!diagnostics.is_empty());

    let document = Document::from_core(document.expect("partial document should exist"));
    assert!(document.is_read_only().unwrap());

    assert!(
        document.create_char("x", None).is_err(),
        "read-only document edits should fail"
    );
}

#[test]
fn lookup_command_is_mode_specific() {
    let ctx = KnowledgeBase {
        inner: texform::KnowledgeBase::builder()
            .packages(&["base", "textmacros"])
            .build()
            .unwrap(),
    };

    let math = ctx
        .lookup_command_meta("underline", "math")
        .expect("math lookup should succeed")
        .expect("underline should be known in math mode");
    let text = ctx
        .lookup_command_meta("underline", "text")
        .expect("text lookup should succeed")
        .expect("underline should be known in text mode");

    assert_eq!(math.argspec.source, "m");
    assert_eq!(text.argspec.source, "m:T");
    assert!(ctx.knows_command_name("underline"));
}
