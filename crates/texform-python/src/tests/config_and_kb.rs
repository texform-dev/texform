//! Config, KnowledgeBase, Parser defaults, and top-level helper tests.

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use super::{
    dict_extract, dict_item, make_engine, make_kb, parse_doc, run_python_test, to_latex,
    with_native,
};
use crate::ConfigError;
use crate::document::PyDocument;

#[test]
fn python_validate_argspec_returns_snake_case_contract() {
    with_native(|_py, module| {
        let result = module
            .getattr("validate_argspec")
            .unwrap()
            .call1(("m",))
            .unwrap()
            .cast_into::<PyDict>()
            .unwrap();

        assert!(dict_extract::<bool>(&result, "valid"));
        assert_eq!(dict_extract::<usize>(&result, "arg_count"), 1);
        assert!(dict_item(&result, "parsed").cast::<PyList>().is_ok());
    });
}

#[test]
fn python_parser_empty_packages_means_empty_knowledge() {
    with_native(|py, module| {
        let kwargs = PyDict::new(py);
        kwargs
            .set_item("knowledge_base", make_kb(module, &[]))
            .unwrap();
        let parser = module
            .getattr("Parser")
            .unwrap()
            .call((), Some(&kwargs))
            .unwrap();

        let knows_frac = parser
            .call_method0("knowledge_base")
            .unwrap()
            .call_method1("knows_command_name", ("frac",))
            .unwrap()
            .extract::<bool>()
            .unwrap();
        assert!(!knows_frac);
    });
}

#[test]
fn python_parser_accepts_context_items() {
    with_native(|py, module| {
        let item = PyDict::new(py);
        item.set_item("target", "command").unwrap();
        item.set_item("name", "probe").unwrap();
        item.set_item("kind", "prefix").unwrap();
        item.set_item("allowed_mode", "math").unwrap();
        item.set_item("argspec", "m").unwrap();

        let kb_kwargs = PyDict::new(py);
        kb_kwargs.set_item("items", vec![item]).unwrap();
        let kb = module
            .getattr("KnowledgeBase")
            .unwrap()
            .call((Vec::<String>::new(),), Some(&kb_kwargs))
            .unwrap();

        let kwargs = PyDict::new(py);
        kwargs.set_item("knowledge_base", kb).unwrap();
        let parser = module
            .getattr("Parser")
            .unwrap()
            .call((), Some(&kwargs))
            .unwrap();

        let config_kwargs = PyDict::new(py);
        config_kwargs.set_item("reject_unknown", true).unwrap();
        config_kwargs.set_item("abort_on_error", true).unwrap();
        let config = module
            .getattr("ParseConfig")
            .unwrap()
            .call((), Some(&config_kwargs))
            .unwrap();

        parser
            .call_method1("parse", (r"\probe{x}", config))
            .expect("custom command should parse");
    });
}

#[test]
fn python_parser_none_config_uses_facade_default() {
    with_native(|_py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        parser
            .call_method1("parse", (r"\unknowncmd",))
            .expect("non-strict facade default should preserve unknown commands");
    });
}

#[test]
fn python_parser_supports_kwarg_overrides_and_rejects_dict_config() {
    with_native(|py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();

        let kwargs = PyDict::new(py);
        kwargs.set_item("reject_unknown", true).unwrap();
        let result = parser
            .call_method("parse", (r"\unknowncmd",), Some(&kwargs))
            .expect("reject_unknown override should return diagnostics");
        let dict = result.cast::<PyDict>().unwrap();
        assert!(dict_item(dict, "document").is_instance_of::<PyDocument>());
        assert_eq!(dict_item(dict, "diagnostics").len().unwrap(), 1);

        let config_kwargs = PyDict::new(py);
        config_kwargs.set_item("reject_unknown", true).unwrap();
        let config = module
            .getattr("ParseConfig")
            .unwrap()
            .call((), Some(&config_kwargs))
            .unwrap();
        let kwargs = PyDict::new(py);
        kwargs.set_item("config", config).unwrap();
        kwargs.set_item("reject_unknown", false).unwrap();
        parser
            .call_method("parse", (r"\unknowncmd",), Some(&kwargs))
            .expect("kwargs should overlay a complete ParseConfig");

        let dict = PyDict::new(py);
        dict.set_item("reject_unknown", true).unwrap();
        let error = parser
            .call_method1("parse", (r"\unknowncmd", dict))
            .expect_err("dict as config should fail");
        assert!(error.is_instance_of::<ConfigError>(py));
        assert!(error.to_string().contains("**overrides"));
    });
}

#[test]
fn python_parser_and_engine_expose_metadata_queries() {
    with_native(|_py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        let kb = parser.call_method0("knowledge_base").unwrap();
        for (method, name) in [
            ("lookup_command", "frac"),
            ("lookup_explicit_command", "frac"),
            ("lookup_character", "le"),
            ("lookup_env", "array"),
        ] {
            assert!(
                kb.call_method1(method, (name, "math"))
                    .unwrap()
                    .cast::<PyDict>()
                    .is_ok()
            );
        }
        for (method, name) in [
            ("is_delimiter_control", "lbrace"),
            ("knows_env_name", "array"),
            ("knows_character_name", "le"),
        ] {
            assert!(
                kb.call_method1(method, (name,))
                    .unwrap()
                    .extract::<bool>()
                    .unwrap()
            );
        }

        let engine = make_engine(module, "authoring", None);
        let engine_kb = engine.call_method0("knowledge_base").unwrap();
        assert!(
            engine_kb
                .call_method1("lookup_command", ("frac", "math"))
                .unwrap()
                .cast::<PyDict>()
                .is_ok()
        );
        assert!(
            engine_kb
                .call_method1("knows_command_name", ("frac",))
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );
    });
}

#[test]
fn python_module_profile_names_use_faithful_and_reject_corpus_drop() {
    with_native(|_py, module| {
        let config_cls = module.getattr("TransformConfig").unwrap();
        assert!(config_cls.call_method0("corpus_drop").is_err());

        let standalone = module
            .getattr("FlattenGroupsConfig")
            .unwrap()
            .call0()
            .unwrap();
        assert!(
            standalone
                .getattr("enabled")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );
        assert!(
            standalone
                .getattr("preserve_rendered_spacing")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );

        let faithful = config_cls.call_method0("faithful").unwrap();
        assert!(
            faithful
                .getattr("flatten_groups")
                .unwrap()
                .getattr("preserve_rendered_spacing")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );

        let corpus = config_cls.call_method0("corpus").unwrap();
        assert!(
            !corpus
                .getattr("flatten_groups")
                .unwrap()
                .getattr("preserve_rendered_spacing")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );
    });
}

#[test]
fn python_knowledge_identity_copy_and_node_handles() {
    run_python_test(
        cr#"
import copy
kb = texform.KnowledgeBase(["base", "ams"])
parser = texform.Parser(kb)
engine = texform.TransformEngine("equiv", kb)
assert kb == parser.knowledge_base() == engine.knowledge_base()
assert hash(kb) == hash(parser.knowledge_base())
assert kb != texform.KnowledgeBase(["base", "ams"])
assert kb != object() and kb.__eq__(object()) is NotImplemented
try:
    kb.packages = []
except AttributeError:
    pass
else:
    raise AssertionError("knowledge must be immutable")
for method in (kb.commands, kb.environments, kb.characters):
    records = method("math")
    assert records
    assert [r["name"] for r in records] == sorted(r["name"] for r in records)
    records.clear()
    assert method("math")
assert kb.delimiters()
packages = kb.packages()
packages.clear()
assert kb.packages() == ["base", "ams"]
default = texform.Parser().knowledge_base()
assert default == texform.TransformEngine("equiv").knowledge_base()
assert default == texform.Document().knowledge_base()
assert default != texform.KnowledgeBase()
document = parser.parse("x")["document"]
root = document.root()
assert root == document.root()
assert hash(root) == hash(document.root())
assert root.document() is document
assert root != object()
assert "Node" in repr(root)
for duplicate in (document.copy(), copy.copy(document), copy.deepcopy(document)):
    assert duplicate.knowledge_base() == kb
    assert duplicate.to_syntax() == document.to_syntax()
    assert duplicate.root() != root
    child = duplicate.root().children()[0]
    duplicate.set_char(child, "y")
    assert document.to_latex() == "x"
    engine.transform(duplicate)
rebuilt = texform.Document.from_syntax(document.to_syntax(), kb)
engine.transform(rebuilt)
engine.transform(texform.Document(kb))
try:
    engine.transform(texform.Document(texform.KnowledgeBase(["base", "ams"])))
except texform.TransformError:
    pass
else:
    raise AssertionError("separate knowledge instances must mismatch")
assert texform.Document(mode="text").root().content_mode() == "text"
assert texform.count_targets(r"\frac{x}{y}", knowledge_base=kb)["cmd:frac"] == 1
for make in (texform.Parser, lambda **kw: texform.TransformEngine("equiv", **kw)):
    try:
        make(packages=["base"])
    except TypeError:
        pass
    else:
        raise AssertionError("knowledge options belong to KnowledgeBase")
"#,
    );
}

#[test]
fn python_default_packages_match_an_unconfigured_knowledge_base() {
    run_python_test(
        cr#"
defaults = texform.default_packages()
assert defaults == texform.KnowledgeBase().packages()
assert "physics" not in defaults
"#,
    );
}

#[test]
fn python_list_rules_returns_snake_case_rule_infos() {
    run_python_test(
        cr#"
rules = texform.list_rules()
keys = [rule["key"] for rule in rules]
assert keys == sorted(keys) and len(set(keys)) == len(keys)
over = next(rule for rule in rules if rule["key"] == "base/over-to-frac")
assert over["level"] == "authoring"
assert over["enabled_by_packages"] == ["base"]
texform.TransformEngine("corpus", disable_rules=keys)
"#,
    );
}

#[test]
fn python_module_transform_config_repr_is_python_literal() {
    with_native(|_py, module| {
        let config = module
            .getattr("TransformConfig")
            .unwrap()
            .call_method0("authoring")
            .unwrap();
        let repr = config
            .call_method0("__repr__")
            .unwrap()
            .extract::<String>()
            .unwrap();

        assert!(repr.starts_with("TransformConfig("), "{repr}");
        assert!(
            repr.contains("LowerAttributesConfig(enabled=True)"),
            "{repr}"
        );
        assert!(
            repr.contains("RewriteConfig(enabled=True, max_iterations=100)"),
            "{repr}"
        );
        assert!(!repr.contains("Py"), "{repr}");
    });
}

#[test]
fn python_nested_rewrite_assignment_persists() {
    with_native(|_py, module| {
        let engine = make_engine(module, "corpus", None);
        let cfg = engine.call_method0("default_transform_config").unwrap();
        cfg.getattr("rewrite")
            .unwrap()
            .setattr("enabled", false)
            .unwrap();
        assert!(
            !cfg.getattr("rewrite")
                .unwrap()
                .getattr("enabled")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );

        let document = parse_doc(&engine, r"a \over b");
        engine
            .call_method1("transform", (&document, &cfg))
            .expect("complete config should replace the baseline");
        let latex = to_latex(&document);
        assert!(latex.contains(r"\over"), "{latex}");
    });
}

#[test]
fn python_default_parse_config_is_lenient_and_replaceable() {
    with_native(|py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        let default = parser.call_method0("default_parse_config").unwrap();
        assert!(
            !default
                .getattr("reject_unknown")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );

        let config_kwargs = PyDict::new(py);
        config_kwargs.set_item("reject_unknown", true).unwrap();
        let strict = module
            .getattr("ParseConfig")
            .unwrap()
            .call((), Some(&config_kwargs))
            .unwrap();
        let ctor = PyDict::new(py);
        ctor.set_item("default_parse_config", strict).unwrap();
        let strict_parser = module
            .getattr("Parser")
            .unwrap()
            .call((), Some(&ctor))
            .unwrap();
        let document = parse_doc(&strict_parser, r"\notknown");
        assert!(
            document
                .call_method0("has_errors")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );
    });
}

#[test]
fn python_module_counts_targets() {
    with_native(|_py, module| {
        let result = module
            .getattr("count_targets")
            .unwrap()
            .call1((r"\frac{a}{b} \le c",))
            .unwrap();
        let dict = result.cast::<PyDict>().unwrap();

        assert_eq!(dict_extract::<u32>(dict, "cmd:frac"), 1);
        assert_eq!(dict_extract::<u32>(dict, "char:le"), 1);
    });
}
