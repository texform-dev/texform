//! TransformEngine, normalization, report, and research overlay tests.

use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use super::{
    dict_extract, dict_item, disabled_stage, make_engine, make_kb, parse_doc, run_python_test,
    stage_enabled, to_latex, with_native,
};
use crate::{ConfigError, ParseError, TexformError, TransformError};

#[test]
fn python_invalid_character_raises_ordinary_parse_error() {
    with_native(|py, module| {
        let engine = module
            .getattr("TransformEngine")
            .unwrap()
            .call1(("corpus",))
            .unwrap();
        let error = engine
            .call_method1("normalize", ("\u{1b}",))
            .expect_err("invalid input should raise a parse error");
        // A lexer panic would surface as `PanicException`, which `except Exception` misses.
        assert!(error.is_instance_of::<ParseError>(py));
        assert!(error.is_instance_of::<PyException>(py));
        assert!(error.value(py).getattr("document").unwrap().is_none());
    });
}

#[test]
fn python_normalize_parse_error_has_error_base_and_payload() {
    with_native(|py, module| {
        let engine = make_engine(module, "authoring", None);
        let error = engine
            .call_method1("normalize", ("{",))
            .expect_err("normalize should raise a parse error");

        assert!(error.is_instance_of::<ParseError>(py));
        assert!(error.is_instance_of::<TexformError>(py));
        let value = error.value(py);
        assert!(
            value
                .getattr("diagnostics")
                .unwrap()
                .cast::<PyList>()
                .is_ok()
        );
        assert!(!value.getattr("document").unwrap().is_none());
    });
}

#[test]
fn python_normalize_incomplete_input_with_abort_off_is_parse_error() {
    with_native(|py, module| {
        let engine = make_engine(module, "corpus", Some(&["base"]));
        let overrides = PyDict::new(py);
        overrides.set_item("abort_on_error", false).unwrap();
        let error = engine
            .call_method("normalize", (r"\sqrt[",), Some(&overrides))
            .expect_err("normalize should raise a parse error");

        assert!(error.is_instance_of::<ParseError>(py));
        assert!(error.is_instance_of::<TexformError>(py));
        let value = error.value(py);
        let diagnostics = value.getattr("diagnostics").unwrap();
        assert!(diagnostics.cast::<PyList>().is_ok());
        assert!(diagnostics.len().unwrap() > 0);
        assert!(!value.getattr("document").unwrap().is_none());
    });
}

#[test]
fn python_engine_normalizes_with_profile_and_packages() {
    with_native(|_py, module| {
        let engine = make_engine(module, "authoring", Some(&["base", "physics"]));
        let result = engine
            .call_method1("normalize", (r"\quantity{x}",))
            .unwrap();

        assert_eq!(result.extract::<String>().unwrap(), r"\qty { x }");
    });
}

#[test]
fn python_engine_parse_and_normalize_use_facade_defaults_without_config() {
    with_native(|_py, module| {
        let engine = make_engine(module, "authoring", Some(&["base", "physics"]));

        let result = engine
            .call_method1("parse", (r"\unknowncmd",))
            .expect("engine parse should preserve unknown commands");
        let dict = result.cast::<PyDict>().unwrap();
        assert_eq!(dict_item(dict, "diagnostics").len().unwrap(), 0);
        let result = engine
            .call_method1("normalize", (r"\quantity{x}",))
            .expect("normalize should use facade default");
        assert_eq!(result.extract::<String>().unwrap(), r"\qty { x }");
    });
}

#[test]
fn python_engine_normalize_kwargs_disable_pipeline() {
    with_native(|py, module| {
        let engine = make_engine(module, "authoring", Some(&["base", "physics"]));

        let call_kwargs = PyDict::new(py);
        for stage in [
            "rewrite",
            "lower_attributes",
            "finalize_ast",
            "flatten_groups",
        ] {
            call_kwargs.set_item(stage, disabled_stage(py)).unwrap();
        }

        let result = engine
            .call_method("normalize", (r"\quantity{x}",), Some(&call_kwargs))
            .expect("normalize should accept kwargs");
        assert_eq!(result.extract::<String>().unwrap(), r"\quantity { x }");
    });
}

#[test]
fn python_engine_transform_updates_own_document_in_place() {
    with_native(|py, module| {
        let engine = make_engine(module, "equiv", Some(&["base"]));

        let document = parse_doc(&engine, "{{x}}");
        let overrides = PyDict::new(py);
        overrides.set_item("rewrite", disabled_stage(py)).unwrap();
        overrides
            .set_item("lower_attributes", disabled_stage(py))
            .unwrap();
        overrides
            .set_item("flatten_groups", stage_enabled(py, true))
            .unwrap();

        let transformed = engine
            .call_method("transform", (&document,), Some(&overrides))
            .expect("transform should succeed");
        assert!(transformed.is_none());
        assert_eq!(to_latex(&document), "x");

        let reported = parse_doc(&engine, "{{x}}");
        let report = engine
            .call_method("transform_with_report", (&reported,), Some(&overrides))
            .expect("transform with report should succeed");
        let report = report.cast::<PyDict>().unwrap();
        assert!(report.get_item("flatten_groups").unwrap().is_some());
        assert!(report.get_item("iterations").unwrap().is_none());
        assert_eq!(to_latex(&reported), "x");
    });
}

#[test]
fn python_engine_transform_rejects_document_with_default_knowledge_when_customized() {
    with_native(|py, module| {
        let engine = make_engine(module, "equiv", Some(&["base"]));

        let parsed_document = parse_doc(&engine, "x");
        let syntax = parsed_document.call_method0("to_syntax").unwrap();
        let document = module
            .getattr("Document")
            .unwrap()
            .call_method1("from_syntax", (syntax,))
            .expect("syntax should rebuild document");

        let error = engine
            .call_method1("transform", (document,))
            .expect_err("documents with different knowledge must not be transformed");

        assert!(error.is_instance_of::<TransformError>(py));
    });
}

#[test]
fn python_engine_transform_accepts_document_from_another_engine_sharing_knowledge() {
    with_native(|py, module| {
        let kwargs = PyDict::new(py);
        kwargs.set_item("profile", "equiv").unwrap();
        kwargs
            .set_item("knowledge_base", make_kb(module, &["base"]))
            .unwrap();
        let engine_cls = module.getattr("TransformEngine").unwrap();
        let first_engine = engine_cls.call((), Some(&kwargs)).unwrap();
        let second_engine = engine_cls.call((), Some(&kwargs)).unwrap();

        let document = parse_doc(&first_engine, "x");
        second_engine
            .call_method1("transform", (document,))
            .expect("shared knowledge permits transformation");
    });
}

#[test]
fn python_engine_transform_rejects_document_with_parse_errors() {
    with_native(|py, module| {
        let engine = make_engine(module, "corpus", Some(&["base"]));

        let parse_kwargs = PyDict::new(py);
        parse_kwargs.set_item("abort_on_error", false).unwrap();
        let parsed = engine
            .call_method("parse", (r"\frac{a}{b}\sqrt[",), Some(&parse_kwargs))
            .unwrap();
        let document = dict_item(parsed.cast::<PyDict>().unwrap(), "document");
        assert!(
            document
                .call_method0("has_errors")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );
        let latex_before = to_latex(&document);

        let error = engine
            .call_method1("transform", (document.clone(),))
            .expect_err("documents with parse errors must not be transformed");

        assert!(error.is_instance_of::<TransformError>(py));
        assert!(error.is_instance_of::<TexformError>(py));
        assert_eq!(to_latex(&document), latex_before);
    });
}

#[test]
fn python_engine_transform_invalid_config_raises_config_error() {
    with_native(|py, module| {
        let engine = make_engine(module, "equiv", Some(&["base"]));
        let document = parse_doc(&engine, "x");

        let transformed = engine
            .call_method1("transform", (document.clone(), py.None()))
            .expect("None config should be accepted");
        assert!(transformed.is_none());

        let reported = parse_doc(&engine, "x");
        let report = engine
            .call_method1("transform_with_report", (reported.clone(), py.None()))
            .expect("None config should be accepted by the report path");
        assert!(report.cast::<PyDict>().is_ok());

        let error = engine
            .call_method1("transform", (document, "not a config"))
            .expect_err("invalid config object should fail");
        assert!(error.is_instance_of::<ConfigError>(py));

        let error = engine
            .call_method1("transform_with_report", (reported, "not a config"))
            .expect_err("invalid report config object should fail");
        assert!(error.is_instance_of::<ConfigError>(py));
    });
}

#[test]
fn python_invalid_per_call_config_raises_config_error() {
    with_native(|py, module| {
        let engine = make_engine(module, "equiv", Some(&["base"]));

        for method in ["parse", "normalize", "normalize_with_report"] {
            let error = engine
                .call_method1(method, ("x", "not a config"))
                .err()
                .unwrap_or_else(|| panic!("invalid {method} config should fail"));
            assert!(error.is_instance_of::<ConfigError>(py));
        }

        let finalize_kwargs = PyDict::new(py);
        finalize_kwargs.set_item("finalize_ast", 42).unwrap();
        let error = engine
            .call_method("normalize", ("x",), Some(&finalize_kwargs))
            .expect_err("invalid finalize_ast should fail");
        assert!(error.is_instance_of::<ConfigError>(py));

        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        let error = parser
            .call_method1("parse", ("x", "not a config"))
            .expect_err("invalid parser config should fail");
        assert!(error.is_instance_of::<ConfigError>(py));
    });
}

#[test]
fn python_engine_reports_finalize_ast_and_can_disable_it() {
    with_native(|py, module| {
        let engine = make_engine(module, "corpus", Some(&["base"]));

        let plain = engine
            .call_method1("normalize", (r"f^{\prime\prime}",))
            .expect("normalize should use default FinalizeAst");
        assert_eq!(plain.extract::<String>().unwrap(), "f''");

        let result = engine
            .call_method1("normalize_with_report", (r"f^{\prime\prime}",))
            .expect("normalize with report should use default FinalizeAst");
        let dict = result.cast::<PyDict>().unwrap();
        assert_eq!(
            dict_extract::<String>(dict, "normalized"),
            plain.extract::<String>().unwrap()
        );
        let report_value = dict_item(dict, "report");
        let report = report_value.cast::<PyDict>().unwrap();
        let finalize_ast = dict_item(report, "finalize_ast");
        let finalize_ast = finalize_ast.cast::<PyDict>().unwrap();
        assert!(finalize_ast.get_item("prime_run_merges").unwrap().is_some());
        assert!(
            finalize_ast
                .get_item("text_normalizations")
                .unwrap()
                .is_some()
        );
        assert!(finalize_ast.get_item("steps").unwrap().is_none());
        assert!(report.get_item("finalizeAst").unwrap().is_none());
        assert!(report.get_item("iterations").unwrap().is_none());

        let call_kwargs = PyDict::new(py);
        call_kwargs
            .set_item("finalize_ast", disabled_stage(py))
            .unwrap();
        let disabled = engine
            .call_method("normalize", (r"f^{\prime\prime}",), Some(&call_kwargs))
            .expect("normalize should accept finalize_ast kwargs");
        assert_eq!(
            disabled.extract::<String>().unwrap(),
            r"f ^ { \prime \prime }"
        );
        let disabled_report = engine
            .call_method(
                "normalize_with_report",
                (r"f^{\prime\prime}",),
                Some(&call_kwargs),
            )
            .expect("report path should accept the same finalize_ast kwargs");
        assert_eq!(
            dict_extract::<String>(disabled_report.cast::<PyDict>().unwrap(), "normalized"),
            r"f ^ { \prime \prime }"
        );
    });
}

#[test]
fn python_research_overlays_preserve_defaults_and_reports() {
    run_python_test(
        cr#"
for profile in ("authoring", "faithful", "corpus", "equiv"):
    engine = texform.TransformEngine(profile, knowledge_base=texform.KnowledgeBase(["base"]))
    source = r"a{} + {+}"
    baseline = engine.normalize(source)
    reported = engine.normalize_with_report(source)
    research = engine._normalize_with_flatten_groups_guards
    assert isinstance(baseline, str)
    assert research(source, guards={}) == reported
    assert reported["normalized"] == baseline
    kept = research(source, guards={"empty_group": True})
    removed = research(source, guards={"empty_group": False})
    assert kept["normalized"] != removed["normalized"]
    assert "guard_hits" in kept["report"]["flatten_groups"]
    assert "guards" not in kept["report"]["flatten_groups"]
    assert engine.normalize(source) == baseline
"#,
    );
}

#[test]
fn python_research_rejects_invalid_guards_even_when_disabled() {
    run_python_test(
        cr#"
engine = texform.TransformEngine("authoring", knowledge_base=texform.KnowledgeBase(["base"]))
for enabled in (True, False):
    for guards, field in (
        ({"preserve_empty_group": False}, "preserve_empty_group"),
        ({"empty_group": None}, "empty_group"),
        ({"empty_group": 1}, "empty_group"),
        ({"empty_group": "false"}, "empty_group"),
        (["not", "a", "dict"], "guards"),
        (None, "guards"),
    ):
        try:
            engine._normalize_with_flatten_groups_guards(
                "x", guards=guards, flatten_groups={"enabled": enabled}
            )
        except texform.ConfigError as error:
            assert "guards" in str(error) and field in str(error), str(error)
        else:
            raise AssertionError((enabled, guards))
"#,
    );
}

#[test]
fn python_normalize_rejects_all_old_flatten_groups_keys() {
    run_python_test(
        cr#"
engine = texform.TransformEngine("authoring", knowledge_base=texform.KnowledgeBase(["base"]))
for key in (
    "preserve_group_containing_declarative_command",
    "preserve_group_in_script_base_slot",
    "preserve_group_inside_env_body",
    "preserve_group_containing_infix",
    "preserve_group_adjacent_to_command_like",
    "preserve_group_after_scripted_command_like",
    "preserve_group_as_argument_of_command",
    "preserve_empty_group",
    "preserve_group_with_lone_atom_spacing_char",
    "preserve_group_starting_with_atom_spacing_char",
    "preserve_group_containing_delimited_pair",
):
    try:
        engine.normalize("x", flatten_groups={key: False})
    except texform.ConfigError as error:
        assert key in str(error), str(error)
    else:
        raise AssertionError(key)
"#,
    );
}

#[test]
fn python_zero_rewrite_iterations_raise_config_error() {
    run_python_test(
        cr#"
def expect_config_error(call):
    try:
        call()
    except texform.ConfigError as error:
        assert "max_iterations" in str(error), str(error)
    else:
        raise AssertionError("expected ConfigError")

expect_config_error(lambda: texform.RewriteConfig(max_iterations=0))
cfg = texform.RewriteConfig(max_iterations=3)
expect_config_error(lambda: setattr(cfg, "max_iterations", 0))
assert cfg.max_iterations == 3

engine = texform.TransformEngine("corpus", knowledge_base=texform.KnowledgeBase(["base"]))
expect_config_error(lambda: engine.normalize(r"a \over b", rewrite={"max_iterations": 0}))
expect_config_error(
    lambda: engine.transform(engine.parse(r"a \over b")["document"], rewrite={"max_iterations": 0})
)
"#,
    );
}

#[test]
fn python_flatten_groups_null_overlays_do_not_override() {
    run_python_test(
        cr#"
for profile in ("authoring", "corpus"):
    engine = texform.TransformEngine(profile, knowledge_base=texform.KnowledgeBase(["base"]))
    source = r"a{} + \cos{A}"
    baseline = engine.normalize(source)
    for overlay in (None, {"enabled": None, "preserve_rendered_spacing": None}):
        assert engine.normalize(source, flatten_groups=overlay) == baseline
"#,
    );
}

#[test]
fn python_research_respects_complete_config_then_kwargs() {
    run_python_test(
        cr#"
engine = texform.TransformEngine("authoring", knowledge_base=texform.KnowledgeBase(["base"]))
source = r"\cos{A} + a{}"
research = engine._normalize_with_flatten_groups_guards
for profile, spacing, expected in (
    ("authoring", False, r"\cos A + a"),
    ("corpus", True, engine.normalize(source)),
):
    config = getattr(texform.TransformConfig, profile)()
    assert research(source, config, guards={})["normalized"] == engine.normalize(source, config)
    assert research(source, config, guards={}) == engine.normalize_with_report(source, config)
    result = research(
        source, config, guards={}, flatten_groups={"preserve_rendered_spacing": spacing}
    )
    assert result["normalized"] == expected
"#,
    );
}

#[test]
fn python_report_paths_match_plain_results_without_residue() {
    run_python_test(
        cr#"
engine = texform.TransformEngine("corpus", knowledge_base=texform.KnowledgeBase(["base", "physics"]))
source = r"\quantity{{\bf x}} + a \over b"
plain = engine.normalize(source)
first = engine.normalize_with_report(source)
assert isinstance(plain, str) and first["normalized"] == plain
try:
    engine.normalize("{")
except texform.ParseError:
    pass
else:
    raise AssertionError("invalid source should fail")
assert engine.normalize(source) == plain
second = engine.normalize_with_report(source)
assert second == first

report = first["report"]
assert set(report) == {"warnings", "lower_attributes", "rewrite", "finalize_ast", "flatten_groups"}
assert report["warnings"] == []
unknown = engine.normalize_with_report(r"\unknown{a}{b}+\unknown{c}")
assert unknown["normalized"] == engine.normalize(r"\unknown{a}{b}+\unknown{c}")
assert len(unknown["report"]["warnings"]) == 1
warning = unknown["report"]["warnings"][0]
assert warning["kind"] == "unknown-command" and warning["name"] == "unknown"
assert warning["message"]
assert unknown["report"]["flatten_groups"]["guard_hits"]["unknown_command_arguments"] > 0
assert set(report["rewrite"]) == {"iterations", "rules"}
assert report["rewrite"]["iterations"] > 0
rules = report["rewrite"]["rules"]
assert rules == sorted(rules, key=lambda item: item["key"])
assert any(rule["applied_count"] > 0 for rule in rules)
for rule in rules:
    assert set(rule) == {"key", "applied_count", "skipped_count"}
assert set(report["finalize_ast"]) == {"prime_run_merges", "text_normalizations"}
assert "steps" not in report["finalize_ast"]
flatten = report["flatten_groups"]
assert set(flatten["actions"]) == {
    "removed_empty",
    "replaced_single_child",
    "inlined_multi_child",
    "unwrapped_slot",
}
assert set(flatten["guard_hits"]) == {
    "unknown_command_arguments",
    "argument_capture",
    "declarative_scope",
    "script_base",
    "env_body",
    "infix_scope",
    "command_contact",
    "command_contact_via_scripted_base",
    "empty_group",
    "lone_atom_spacing_char",
    "leading_atom_spacing_char",
    "trailing_atom_spacing_char",
    "delimited_pair",
}
attributes = report["lower_attributes"]["attributes"]
assert attributes == sorted(attributes, key=lambda item: (item["attr"], item["value"]))
assert attributes
for item in attributes:
    assert set(item) == {"attr", "value", "consumed", "redundant", "emitted"}
    for bucket in ("consumed", "redundant", "emitted"):
        assert set(item[bucket]) == {"declaratives", "prefixes"}

off = {"rewrite": {"enabled": False}}
disabled = engine.normalize(source, **off)
disabled_report = engine.normalize_with_report(source, **off)
assert disabled == disabled_report["normalized"]
assert disabled != plain
assert disabled_report["report"]["rewrite"]["iterations"] == 0
assert disabled_report["report"]["rewrite"]["rules"] == []
for method in (engine.normalize, engine.normalize_with_report):
    try:
        method(source, rewrite="no")
    except texform.ConfigError:
        pass
    else:
        raise AssertionError(method)

def fresh():
    return engine.parse(source)["document"]

document = fresh()
assert engine.transform(document) is None
assert document.to_latex() == plain
incomplete = engine.parse(r"\sqrt[", abort_on_error=False)["document"]
before = incomplete.to_latex()
try:
    engine.transform_with_report(incomplete)
except texform.TransformError:
    pass
else:
    raise AssertionError("incomplete document")
assert incomplete.to_latex() == before
foreign = texform.Document()
try:
    engine.transform_with_report(foreign)
except texform.TransformError:
    pass
else:
    raise AssertionError("foreign document")
again = fresh()
assert engine.transform_with_report(again) == report
assert again.to_latex() == plain
assert engine.transform_with_report(fresh()) == report
"#,
    );
}
