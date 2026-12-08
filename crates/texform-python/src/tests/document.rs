//! Document, node, editing, construction, and serialization tests.

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use super::{dict_extract, dict_item, parse_doc, run_python_test, to_latex, with_native};
use crate::document::PyDocument;
use crate::{ConfigError, EditError};

#[test]
fn python_parse_returns_document_and_diagnostics() {
    with_native(|py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        let result = parser.call_method1("parse", (r"\frac{a}{b}",)).unwrap();
        let dict = result.cast::<PyDict>().unwrap();
        let document = dict_item(dict, "document");
        let diagnostics = dict_item(dict, "diagnostics");

        assert!(document.is_instance_of::<PyDocument>());
        assert_eq!(diagnostics.len().unwrap(), 0);
        assert_eq!(to_latex(&document), r"\frac { a } { b }");

        let fragmented = document.call_method0("to_latex_fragments").unwrap();
        let fragmented = fragmented.cast::<PyDict>().unwrap();
        assert_eq!(
            dict_extract::<String>(fragmented, "latex"),
            r"\frac { a } { b }"
        );
        let fragments = dict_item(fragmented, "fragments")
            .cast_into::<PyList>()
            .unwrap();
        let first = fragments
            .get_item(0)
            .unwrap()
            .cast_into::<PyDict>()
            .unwrap();
        assert!(first.get_item("start_byte").unwrap().is_some());
        assert_eq!(dict_extract::<String>(&first, "role"), "head");
        assert!(dict_item(&first, "slot").is_none());
        let first_path = dict_extract::<String>(&first, "node_path");
        assert_eq!(first_path, "root.child.0");
        assert_eq!(
            document
                .call_method1("node_at", (first_path,))
                .unwrap()
                .call_method0("kind")
                .unwrap()
                .extract::<String>()
                .unwrap(),
            "Command"
        );
        let open_brace = fragments
            .get_item(1)
            .unwrap()
            .cast_into::<PyDict>()
            .unwrap();
        let open_slot = dict_item(&open_brace, "slot")
            .cast_into::<PyDict>()
            .unwrap();
        assert_eq!(dict_extract::<String>(&open_slot, "kind"), "arg");
        assert_eq!(dict_extract::<usize>(&open_slot, "index"), 0);
        let arg0_node = document
            .call_method1("node_at", ("root.child.0.arg.0.content",))
            .unwrap();
        let arg0_slot = arg0_node.call_method0("slot").unwrap();
        assert!(open_slot.as_any().eq(&arg0_slot).unwrap());

        for item in fragments.iter() {
            let fragment = item.cast_into::<PyDict>().unwrap();
            let path = dict_extract::<String>(&fragment, "node_path");
            assert!(document.call_method1("node_at", (path,)).is_ok());
        }

        // Verify real argspec slot attribution across sqrt, genfrac, and scripts.
        let check_slot =
            |src: &str, fragment_text: &str, expected_kind: &str, expected_idx: Option<usize>| {
                let doc = parse_doc(&parser, src);
                let frag_dict = doc
                    .call_method0("to_latex_fragments")
                    .unwrap()
                    .cast_into::<PyDict>()
                    .unwrap();
                let frag_list = dict_item(&frag_dict, "fragments")
                    .cast_into::<PyList>()
                    .unwrap();
                let found = frag_list
                    .iter()
                    .find_map(|item| {
                        let d = item.cast_into::<PyDict>().unwrap();
                        (dict_extract::<String>(&d, "text") == fragment_text).then_some(d)
                    })
                    .unwrap_or_else(|| panic!("fragment `{fragment_text}` not found in `{src}`"));
                let slot = dict_item(&found, "slot").cast_into::<PyDict>().unwrap();
                assert_eq!(
                    dict_extract::<String>(&slot, "kind"),
                    expected_kind,
                    "slot.kind mismatch for `{fragment_text}` in `{src}`"
                );
                assert_eq!(
                    dict_extract::<Option<usize>>(&slot, "index"),
                    expected_idx,
                    "slot.index mismatch for `{fragment_text}` in `{src}`"
                );
            };
        check_slot(r"\sqrt{x}", "{", "arg", Some(1));
        check_slot(r"\genfrac(]{0pt}{1}{a}{b}", "0pt", "arg", Some(2));
        check_slot(r"x_{ab}^{c}", "_", "subscript", None);
        check_slot(r"x_{ab}^{c}", "{", "subscript", None);
        check_slot(r"x_{ab}^{c}", "}", "subscript", None);
        check_slot(r"x_{ab}^{c}", "^", "superscript", None);
        assert_eq!(
            document
                .call_method0("root")
                .unwrap()
                .call_method0("kind")
                .unwrap()
                .extract::<String>()
                .unwrap(),
            "Root"
        );

        let kwargs = PyDict::new(py);
        kwargs.set_item("reject_unknown", true).unwrap();
        let result = parser
            .call_method("parse", (r"\unknowncmd",), Some(&kwargs))
            .expect("diagnostics should be returned instead of raised");
        let dict = result.cast::<PyDict>().unwrap();
        let document = dict_item(dict, "document");
        let diagnostics = dict_item(dict, "diagnostics");

        assert!(document.is_instance_of::<PyDocument>());
        assert!(
            document
                .call_method0("has_errors")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );
        assert_eq!(diagnostics.len().unwrap(), 1);
    });
}

#[test]
fn python_rejects_cross_document_nodes() {
    with_native(|py, module| {
        let document_cls = module.getattr("Document").unwrap();
        let first = document_cls.call0().unwrap();
        let second = document_cls.call0().unwrap();
        let root = first.call_method0("root").unwrap();
        let local = first.call_method1("create_char", ("a",)).unwrap();
        first
            .call_method1("append_child", (&root, &local))
            .expect("same-document child should attach");
        let foreign = second.call_method1("create_char", ("x",)).unwrap();
        let first_latex = to_latex(&first);
        let second_latex = to_latex(&second);

        let error = first
            .call_method1("append_child", (&root, &foreign))
            .expect_err("foreign child should be rejected");
        assert!(error.is_instance_of::<EditError>(py));
        assert!(error.to_string().contains("different document"));
        assert_eq!(to_latex(&first), first_latex);
        assert_eq!(to_latex(&second), second_latex);

        let error = first
            .call_method1("replace_with", (&local, &foreign))
            .expect_err("foreign replacement should be rejected");
        assert!(error.is_instance_of::<EditError>(py));
        assert!(error.to_string().contains("different document"));
        assert_eq!(to_latex(&first), first_latex);
        assert_eq!(to_latex(&second), second_latex);
    });
}

#[test]
fn python_create_command_with_arg_roundtrips_latex() {
    with_native(|_py, module| {
        let document = module.getattr("Document").unwrap().call0().unwrap();
        let arg_value = document.call_method1("create_char", ("x",)).unwrap();

        let command = document
            .call_method1("create_command", ("sqrt", vec![arg_value]))
            .unwrap();
        let root = document.call_method0("root").unwrap();
        document
            .call_method1("append_child", (root, &command))
            .unwrap();

        let read_arg_value = command.call_method1("arg", (1usize,)).unwrap();
        let read_arg = read_arg_value.cast::<PyDict>().unwrap();
        assert_eq!(dict_extract::<String>(read_arg, "kind"), "Math");
        assert_eq!(to_latex(&document), r"\sqrt { x }");
    });
}

#[test]
fn python_alignment_tab_is_distinct_from_literal_ampersand() {
    with_native(|_py, module| {
        let document = module.getattr("Document").unwrap().call0().unwrap();
        let root = document.call_method0("root").unwrap();
        let tab = document.call_method0("create_alignment_tab").unwrap();
        assert_eq!(
            tab.call_method0("kind")
                .unwrap()
                .extract::<String>()
                .unwrap(),
            "AlignmentTab"
        );
        let literal = document.call_method1("create_char", ("&",)).unwrap();
        for node in [&tab, &literal] {
            document
                .call_method1("append_child", (&root, node))
                .unwrap();
        }
        assert_eq!(to_latex(&document), r"& \&");
    });
}

#[test]
fn python_rejects_read_only_error_document_editing() {
    with_native(|py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        let kwargs = PyDict::new(py);
        kwargs.set_item("reject_unknown", true).unwrap();
        let result = parser
            .call_method("parse", (r"\unknowncmd",), Some(&kwargs))
            .unwrap();
        let document = dict_item(result.cast::<PyDict>().unwrap(), "document");

        assert!(
            document
                .call_method0("is_read_only")
                .unwrap()
                .extract::<bool>()
                .unwrap()
        );
        let error = document
            .call_method1("create_char", ("x",))
            .expect_err("read-only document edits should fail");
        assert!(error.to_string().contains("read-only"));
    });
}

#[test]
fn python_node_exposes_prime_count() {
    with_native(|_py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        let document = parse_doc(&parser, "f''");
        let prime = document
            .call_method0("root")
            .unwrap()
            .call_method0("children")
            .unwrap()
            .get_item(0)
            .unwrap()
            .call_method0("superscript")
            .unwrap();

        assert_eq!(
            prime
                .call_method0("kind")
                .unwrap()
                .extract::<String>()
                .unwrap(),
            "Prime"
        );
        assert_eq!(
            prime
                .call_method0("prime_count")
                .unwrap()
                .extract::<usize>()
                .unwrap(),
            2
        );
    });
}

#[test]
fn python_module_serializes_parsed_node() {
    with_native(|_py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        let document = parse_doc(&parser, r"\frac{a}{b}");
        let node = document.call_method0("to_syntax").unwrap();
        let text = module
            .getattr("serialize")
            .unwrap()
            .call1((node,))
            .unwrap()
            .extract::<String>()
            .unwrap();
        assert_eq!(text, r"\frac { a } { b }");
    });
}

#[test]
fn python_serialize_options_accept_flat_kwargs_and_reject_nested_keys() {
    with_native(|py, module| {
        let parser = module.getattr("Parser").unwrap().call0().unwrap();
        let document = parse_doc(&parser, "x_i^2");

        let default = to_latex(&document);
        assert_eq!(default, "x _ { i } ^ { 2 }");

        let kwargs = PyDict::new(py);
        kwargs.set_item("style", "compact").unwrap();
        let compact = document
            .call_method("to_latex", (), Some(&kwargs))
            .unwrap()
            .extract::<String>()
            .unwrap();
        assert_eq!(compact, "x_i^2");
        let fragmented = document
            .call_method("to_latex_fragments", (), Some(&kwargs))
            .unwrap();
        assert_eq!(
            fragmented
                .get_item("latex")
                .unwrap()
                .extract::<String>()
                .unwrap(),
            compact
        );
        for key in [
            "command_spacing",
            "group_inner_spacing",
            "adjacent_char_spacing",
            "script_spacing",
            "script_order",
            "infix_operand_grouping",
            "environment_name_spacing",
        ] {
            let removed = PyDict::new(py);
            removed.set_item(key, "compact").unwrap();
            let error = document
                .call_method("to_latex", (), Some(&removed))
                .unwrap_err();
            assert!(error.is_instance_of::<ConfigError>(py));
            assert!(error.to_string().contains("style"));
        }
        let invalid = PyDict::new(py);
        invalid.set_item("style", "pretty").unwrap();
        let error = document
            .call_method("to_latex", (), Some(&invalid))
            .unwrap_err();
        assert!(error.is_instance_of::<ConfigError>(py));
        assert!(error.to_string().contains("spaced") && error.to_string().contains("compact"));

        let none_kwargs = PyDict::new(py);
        none_kwargs.set_item("style", py.None()).unwrap();
        let omitted = document
            .call_method("to_latex", (), Some(&none_kwargs))
            .unwrap()
            .extract::<String>()
            .unwrap();
        assert_eq!(omitted, default);

        let nested = PyDict::new(py);
        let math = PyDict::new(py);
        math.set_item("scripts", PyDict::new(py)).unwrap();
        nested.set_item("math", math).unwrap();
        let error = document
            .call_method("to_latex", (), Some(&nested))
            .expect_err("legacy nested keys should fail");
        assert!(error.is_instance_of::<ConfigError>(py));
        let message = error.to_string();
        assert!(message.contains("unknown field `math`"), "{message}");
        assert!(message.contains("style"), "{message}");

        let misspelled = PyDict::new(py);
        misspelled.set_item("script_ordre", "sup_first").unwrap();
        let error = document
            .call_method("to_latex", (), Some(&misspelled))
            .expect_err("unknown field should fail");
        assert!(error.is_instance_of::<ConfigError>(py));
        assert!(error.to_string().contains("script_ordre"), "{}", error);

        let camel = PyDict::new(py);
        camel.set_item("scriptOrder", "sup_first").unwrap();
        let error = document
            .call_method("to_latex", (), Some(&camel))
            .expect_err("camelCase keys should fail in Python");
        assert!(error.is_instance_of::<ConfigError>(py));

        let syntax = document.call_method0("to_syntax").unwrap();
        let serialize_kwargs = PyDict::new(py);
        serialize_kwargs.set_item("style", "compact").unwrap();
        let serialized = module
            .getattr("serialize")
            .unwrap()
            .call((syntax,), Some(&serialize_kwargs))
            .unwrap()
            .extract::<String>()
            .unwrap();
        assert_eq!(serialized, "x_i^2");
    });
}

#[test]
fn python_matches_shared_binding_cases() {
    with_native(|py, module| {
        let globals = PyDict::new(py);
        globals.set_item("texform", module).unwrap();
        globals
            .set_item(
                "CASES",
                include_str!("../../../texform/tests/binding_cases.json"),
            )
            .unwrap();
        py.run(
            cr#"
import json
errors = {
    "conformance": texform.ConformanceError,
    "edit": texform.EditError,
    "parse": texform.ParseError,
}
def value(arg):
    if isinstance(arg, list):
        return [value(item) for item in arg]
    if isinstance(arg, dict):
        return texform.Paired(value(arg["value"]), arg["open"], arg["close"])
    return arg
for case in json.loads(CASES):
    kb = texform.KnowledgeBase(case["packages"]) if "packages" in case else None
    doc = texform.Document(kb, mode=case.get("root", "math"))
    latex = None
    try:
        if case["call"] == "serialize":
            latex = texform.serialize(*case["args"])
        elif case["call"] == "from_syntax":
            latex = texform.Document.from_syntax(case["args"][0], kb).to_latex()
        else:
            options = {"mode": case["mode"]} if "mode" in case else {}
            node = getattr(doc, case["call"])(*map(value, case["args"]), **options)
            if "latex" in case:
                doc.append_child(doc.root(), node)
                latex = doc.to_latex()
    except texform.TexformError as error:
        assert type(error) is errors[case.get("error")], (case["name"], error)
        assert "rule" not in case or error.rule == case["rule"], case["name"]
        continue
    assert "error" not in case, case["name"]
    assert latex == case.get("latex"), (case["name"], latex)
"#,
            Some(&globals),
            None,
        )
        .unwrap();
    });
}

#[test]
fn python_editing_paths_and_imports() {
    run_python_test(
        cr#"
doc = texform.Parser().parse("x_i")["document"]
scripted = doc.node_at("root.child.0")
base = scripted.script_base()
assert base.path() == "root.child.0.base"
assert base.slot() == {"kind": "script_base", "index": None}
assert scripted.slot() == {"kind": "child", "index": 0}
assert doc.root().slot() is None and doc.root().path() == "root"
assert base.is_known() is None
assert base.path() in repr(base)
assert doc.set_superscript(base, "2") == scripted
assert scripted.superscript() is not None
assert doc.set_subscript(base, None) == scripted
assert doc.set_superscript(base, None) == base
assert base.path() == "root.child.0"
variant = doc.copy()
variant.set_char(variant.node_at(base.path()), "y")
assert base.char() == "x"
for cloned in (doc.clone_node(base), doc.import_node(base)):
    assert cloned != base and cloned.char() == "x"
    assert cloned.path() is None and cloned.slot() is None
    doc.set_char(cloned, "z")
assert base.char() == "x"
imported = variant.import_node(base)
assert imported.document() is variant and imported.char() == "x"
try:
    doc.node_at("root.child.99")
except texform.EditError:
    pass
else:
    raise AssertionError("missing path must fail")
kb = texform.KnowledgeBase(["base", "ams", "physics"])
source = texform.Parser(kb).parse(r"\qty(x)")["document"]
qty = source.root().children()[0]
assert qty.is_known() is True
empty = texform.Document(texform.KnowledgeBase([]))
try:
    empty.import_node(qty)
except texform.ConformanceError as error:
    assert error.rule == "unknown_with_arguments"
else:
    raise AssertionError("cross-knowledge import must validate")
broken = texform.Parser().parse("{")["document"]
assert broken is not None and broken.has_errors()
try:
    empty.import_node(broken.root())
except texform.ConformanceError as error:
    assert error.rule == "error_node"
else:
    raise AssertionError("error subtree must fail")
empty.append_child(empty.root(), empty.create_char("x"))
assert empty.to_latex() == "x"
"#,
    );
}

#[test]
fn python_slot_and_scalar_edits_preserve_forms() {
    run_python_test(
        cr#"
doc = texform.Document(texform.KnowledgeBase(["base", "ams", "physics"]))
qty = doc.create_command("qty", [texform.Paired("x", "(", ")")])
doc.set_arg(qty, 0, "y")
assert qty.arg(0)["form"] == {"kind": "paired", "open": "(", "close": ")"}
doc.set_arg_delimiters(qty, 0, "[", "]")
assert qty.arg(0)["form"] == {"kind": "paired", "open": "[", "close": "]"}
sqrt = doc.create_command("sqrt", ["x"])
doc.set_arg(sqrt, 0, "3")
assert sqrt.arg(0)["form"]["kind"] == "optional"
doc.set_arg(sqrt, 0, None)
assert sqrt.arg(0) is None
operator = doc.create_command("operatorname", ["sn"])
doc.set_arg(operator, 0, True)
assert operator.arg(0)["value"] is True
doc.set_arg(operator, 0, None)
assert operator.arg(0)["value"] is False
assert operator.arg(1)["kind"] == "OperatorName"
group = doc.create_delimited_group("(", ")", ["x"])
doc.set_delimiters(group, r"\langle", r"\rangle")
assert group.group_kind()["left"] == r"\langle"
prime = doc.create_prime(1)
doc.set_prime_count(prime, 3)
assert prime.prime_count() == 3
for count in (0, -1):
    try:
        doc.set_prime_count(prime, count)
    except texform.ConformanceError as error:
        assert error.rule == "invalid_prime_count"
    else:
        raise AssertionError("non-positive primes must fail")
assert prime.prime_count() == 3
"#,
    );
}

#[test]
fn python_construction_sources_modes_pairs_and_errors() {
    run_python_test(
        cr#"
kb = texform.KnowledgeBase(["base", "ams", "physics"])
doc = texform.Document(kb)
frac = doc.create_command("frac", ["a+b", "c"])
doc.append_child(doc.root(), frac)
assert "\\frac" in doc.to_latex()
assert doc.create_command("sqrt", ["x"]).arg(0) is None
assert doc.create_command("operatorname", [True, "sn"]).arg(1)["node"].kind() == "Group"
pair = texform.Paired("x", "[", "]")
assert pair.value == "x" and pair.open == "[" and pair.close == "]"
assert pair == texform.Paired("x", "[", "]") and hash(pair) == hash(texform.Paired("x", "[", "]"))
assert pair != texform.Paired("x", "(", ")") and pair != ("x", "[", "]")
assert repr(pair) == "Paired('x', '[', ']')"
try:
    pair.open = "("
except AttributeError:
    pass
else:
    raise AssertionError("Paired must be immutable")
qty = doc.create_command("qty", [pair])
assert qty.arg(0)["node"] is not None
assert qty.arg(0)["form"] == {"kind": "paired", "open": "[", "close": "]"}
scripted = doc.create_scripted("x", sub="i", sup="2")
assert scripted.kind() == "Scripted"
assert doc.create_delimited_group("(", ")", [scripted]).kind() == "Group"
assert doc.create_group(children=["x", doc.create_prime(2)]).kind() == "Group"
assert doc.create_inline_math(["x"]).kind() == "Group"
assert doc.create_infix("over", "a", "b").kind() == "Infix"
assert doc.create_environment("matrix", body=["a", "b"]).kind() == "Environment"
assert doc.create_environment("matrix", body="a+b").kind() == "Environment"
assert doc.create_environment("matrix").kind() == "Environment"
assert doc.parse_fragment("a+b").kind() == "Group"
assert doc.create_text("hello", mode="text").kind() == "Text"
before = doc.to_syntax()
for operation in (
    lambda: doc.create_command("frac", []),
    lambda: doc.create_prime(0),
    lambda: doc.create_prime(-1),
    lambda: doc.create_char("ab"),
    lambda: doc.create_prime(1, mode="text"),
):
    try:
        operation()
    except texform.ConformanceError as error:
        assert isinstance(error, texform.EditError)
        assert isinstance(error.path, str) and error.rule
    else:
        raise AssertionError("invalid construction must fail")
    assert doc.to_syntax() == before
snapshot = doc.to_syntax()
snapshot["Root"]["children"][0]["Command"]["known"] = False
try:
    texform.Document.from_syntax(snapshot, kb)
except texform.ConformanceError as error:
    assert error.path.startswith("root")
    assert error.rule == "known_flag_mismatch"
else:
    raise AssertionError("strict import must reject inconsistent known flags")
try:
    doc.create_command("frac", ["{", "b"])
except texform.ParseError as error:
    assert error.diagnostics
else:
    raise AssertionError("invalid source must fail")
foreign = texform.Document().create_char("x")
try:
    doc.create_group(children=[foreign])
except texform.EditError:
    pass
else:
    raise AssertionError("foreign content must fail")
"#,
    );
}

#[test]
fn python_columnar_export_has_complete_columns_with_optional_and_error_values() {
    run_python_test(
        cr#"
doc = texform.Parser().parse(r"\sqrt{x}+\operatorname{sn}")["document"]
try:
    doc.create_command("bf")
except texform.ConformanceError as error:
    assert error.rule == "command_kind_mismatch"
    assert "declarative constructor" in str(error)
else:
    raise AssertionError("expected constructor guidance")
tables = doc.to_columnar()
assert set(tables) == {"nodes", "args"}
assert len(tables["nodes"]) == 12 and len(tables["args"]) == 9
for table in tables.values():
    assert all(isinstance(column, list) for column in table.values())
    assert len({len(column) for column in table.values()}) == 1
assert tables["nodes"]["parent"][0] == -1
assert tables["nodes"]["slot"][0] is None
assert tables["nodes"]["kind"][0] == "Root"
assert tables["args"]["form"][0] == "optional"
assert tables["args"]["present"][0] is False
assert tables["args"]["content"][0] == -1
assert "operator_name" in tables["args"]["value_kind"]
assert "false" in tables["args"]["value"]
error_doc = texform.Document.from_syntax({"Root": {"mode": "Math", "children": [
    {"Error": {"message": "invalid", "snippet": "?"}}
]}})
assert error_doc.to_columnar()["nodes"]["value"] == [None, "?"]
assert error_doc.to_columnar()["args"]["owner"] == []
"#,
    );
}
