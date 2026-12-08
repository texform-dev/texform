use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use pythonize::pythonize;

mod config;
mod convert;
mod document;
mod engine;
mod knowledge;
mod node;
#[cfg(test)]
mod tests;

use config::{
    PyFinalizeAstConfig, PyFlattenGroupsConfig, PyLowerAttributesConfig, PyParseConfig,
    PyRewriteConfig, PyTransformConfig, serialize_options_from_python,
};
use convert::{PyPaired, binding_error_to_py, syntax_node};
use document::PyDocument;
use engine::{PyParser, PyTransformEngine};
use knowledge::{PyKnowledgeBase, knowledge_base_value};
use node::PyNode;

pyo3::create_exception!(texform, TexformError, PyException);
pyo3::create_exception!(texform, ParseError, TexformError);
pyo3::create_exception!(texform, EditError, TexformError);
pyo3::create_exception!(texform, ConformanceError, EditError);
pyo3::create_exception!(texform, ConfigError, TexformError);
pyo3::create_exception!(texform, TransformError, TexformError);

#[pyfunction]
#[pyo3(signature = (node, **options))]
fn serialize(node: &Bound<'_, PyAny>, options: Option<&Bound<'_, PyDict>>) -> PyResult<String> {
    let node = syntax_node(node)?;
    let options = serialize_options_from_python(options)?;
    texform::bindings::serialize_syntax(&node, &options)
        .map_err(|error| binding_error_to_py(error, None))
}

#[pyfunction]
fn validate_argspec(py: Python<'_>, spec: &str) -> PyResult<Py<PyAny>> {
    Ok(pythonize(py, &texform::validate_argspec(spec))?.unbind())
}

#[pyfunction]
fn list_packages(py: Python<'_>) -> PyResult<Py<PyAny>> {
    Ok(pythonize(py, &texform::bindings::list_packages_to_dto())?.unbind())
}

#[pyfunction]
fn default_packages() -> Vec<&'static str> {
    texform::default_packages()
}

#[pyfunction]
fn list_rules(py: Python<'_>) -> PyResult<Py<PyAny>> {
    Ok(pythonize(py, &texform::bindings::list_rules_to_dto())?.unbind())
}

#[pyfunction]
#[pyo3(signature = (src, config = None, *, knowledge_base = None))]
fn count_targets(
    py: Python<'_>,
    src: &str,
    config: Option<PyRef<'_, PyParseConfig>>,
    knowledge_base: Option<PyRef<'_, PyKnowledgeBase>>,
) -> PyResult<Py<PyAny>> {
    let ctx = texform::Parser::builder()
        .knowledge_base(knowledge_base_value(knowledge_base))
        .build();
    let counts = match config {
        Some(config) => texform::analysis::count_targets_with(&ctx, src, &config.to_core()),
        None => texform::analysis::count_targets(&ctx, src),
    }
    .map_err(|error| ParseError::new_err(error.to_string()))?;
    Ok(pythonize(py, &counts)?.unbind())
}

/// Run the command-line tool with `argv`, whose first item is the program
/// name, and return its exit status. Backs the `texform` console script.
#[pyfunction]
fn _run_cli(py: Python<'_>, argv: Vec<std::ffi::OsString>) -> u8 {
    // The tool owns stdin and stdout for its whole run and never touches
    // Python objects, so other Python threads may proceed meanwhile.
    py.detach(|| texform_cli::run(argv))
}

/// Native extension module loaded as `texform._native`.
/// Symbols are re-exported from the Python package's `__init__.py`.
#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyKnowledgeBase>()?;
    m.add_function(wrap_pyfunction!(count_targets, m)?)?;
    m.add_function(wrap_pyfunction!(serialize, m)?)?;
    m.add_function(wrap_pyfunction!(validate_argspec, m)?)?;
    m.add_function(wrap_pyfunction!(list_packages, m)?)?;
    m.add_function(wrap_pyfunction!(default_packages, m)?)?;
    m.add_function(wrap_pyfunction!(list_rules, m)?)?;
    m.add_function(wrap_pyfunction!(_run_cli, m)?)?;
    m.add_class::<PyParseConfig>()?;
    m.add_class::<PyLowerAttributesConfig>()?;
    m.add_class::<PyRewriteConfig>()?;
    m.add_class::<PyFinalizeAstConfig>()?;
    m.add_class::<PyFlattenGroupsConfig>()?;
    m.add_class::<PyTransformConfig>()?;
    m.add_class::<PyDocument>()?;
    m.add_class::<PyNode>()?;
    m.add_class::<PyParser>()?;
    m.add_class::<PyTransformEngine>()?;
    m.add("TexformError", m.py().get_type::<TexformError>())?;
    m.add("ParseError", m.py().get_type::<ParseError>())?;
    m.add("EditError", m.py().get_type::<EditError>())?;
    m.add("ConformanceError", m.py().get_type::<ConformanceError>())?;
    m.add_class::<PyPaired>()?;
    m.add("ConfigError", m.py().get_type::<ConfigError>())?;
    m.add("TransformError", m.py().get_type::<TransformError>())?;
    Ok(())
}
