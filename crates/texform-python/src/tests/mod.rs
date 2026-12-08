//! Shared helpers for embedded Python binding tests.

use pyo3::prelude::*;
use pyo3::types::PyDict;

mod config_and_kb;
mod document;
mod engine;

pub(super) fn with_native<T>(f: impl FnOnce(Python<'_>, &Bound<'_, PyModule>) -> T) -> T {
    Python::attach(|py| {
        let module = PyModule::new(py, "_native").expect("module");
        crate::_native(&module).expect("init module");
        f(py, &module)
    })
}

pub(super) fn run_python_test(source: &std::ffi::CStr) {
    with_native(|py, module| {
        let globals = PyDict::new(py);
        globals.set_item("texform", module).unwrap();
        py.run(source, Some(&globals), None).unwrap();
    });
}

pub(super) fn make_kb<'py>(module: &Bound<'py, PyModule>, packages: &[&str]) -> Bound<'py, PyAny> {
    module
        .getattr("KnowledgeBase")
        .unwrap()
        .call1((packages.to_vec(),))
        .unwrap()
}

pub(super) fn make_engine<'py>(
    module: &Bound<'py, PyModule>,
    profile: &str,
    packages: Option<&[&str]>,
) -> Bound<'py, PyAny> {
    let py = module.py();
    let kwargs = PyDict::new(py);
    kwargs.set_item("profile", profile).unwrap();
    if let Some(packages) = packages {
        kwargs
            .set_item("knowledge_base", make_kb(module, packages))
            .unwrap();
    }
    module
        .getattr("TransformEngine")
        .unwrap()
        .call((), Some(&kwargs))
        .unwrap()
}

pub(super) fn parse_doc<'py>(parser_or_engine: &Bound<'py, PyAny>, src: &str) -> Bound<'py, PyAny> {
    let parsed = parser_or_engine.call_method1("parse", (src,)).unwrap();
    dict_item(parsed.cast::<PyDict>().unwrap(), "document")
}

pub(super) fn to_latex(document: &Bound<'_, PyAny>) -> String {
    document
        .call_method0("to_latex")
        .unwrap()
        .extract::<String>()
        .unwrap()
}

pub(super) fn dict_item<'py>(dict: &Bound<'py, PyDict>, key: &str) -> Bound<'py, PyAny> {
    dict.get_item(key).unwrap().unwrap()
}

pub(super) fn dict_extract<T>(dict: &Bound<'_, PyDict>, key: &str) -> T
where
    T: for<'a, 'py> pyo3::FromPyObject<'a, 'py>,
    for<'a, 'py> <T as pyo3::FromPyObject<'a, 'py>>::Error: std::fmt::Debug,
{
    dict_item(dict, key).extract::<T>().unwrap()
}

pub(super) fn stage_enabled<'py>(py: Python<'py>, enabled: bool) -> Bound<'py, PyDict> {
    let stage = PyDict::new(py);
    stage.set_item("enabled", enabled).unwrap();
    stage
}

pub(super) fn disabled_stage<'py>(py: Python<'py>) -> Bound<'py, PyDict> {
    stage_enabled(py, false)
}
