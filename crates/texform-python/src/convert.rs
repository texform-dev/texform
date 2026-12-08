//! Shared Python <-> Rust conversions, error mapping, and handle helpers.

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use pythonize::{depythonize, pythonize};
use texform::bindings::BindingErrorDto;
use texform::{Arg, ContentMode};

use crate::document::PyDocument;
use crate::node::PyNode;
use crate::{ConfigError, ConformanceError, EditError, ParseError, TexformError, TransformError};

/// Call a constructor in an explicit context mode, or in its default context.
macro_rules! construct {
    ($doc:expr, $mode:expr, $method:ident($($arg:expr),*)) => {
        match $mode {
            Some(mode) => $doc.in_mode(mode).$method($($arg),*),
            None => $doc.$method($($arg),*),
        }
    };
}

pub(crate) use construct;

pub(crate) fn profile_from_name(name: &str) -> PyResult<texform::Profile> {
    match name {
        "authoring" => Ok(texform::Profile::Authoring),
        "faithful" => Ok(texform::Profile::Faithful),
        "corpus" => Ok(texform::Profile::Corpus),
        "equiv" => Ok(texform::Profile::Equiv),
        other => Err(ConfigError::new_err(format!(
            "unknown transform profile: {other}"
        ))),
    }
}

pub(crate) fn py_content_mode(value: &str) -> PyResult<ContentMode> {
    match value {
        "math" => Ok(ContentMode::Math),
        "text" => Ok(ContentMode::Text),
        other => Err(ConfigError::new_err(format!(
            "unsupported content mode: {other}"
        ))),
    }
}

pub(crate) fn py_optional_mode(mode: Option<&str>) -> PyResult<Option<ContentMode>> {
    mode.map(py_content_mode).transpose()
}

/// Negative counts reach the core as zero, so it reports `invalid_prime_count`.
pub(crate) fn prime_count(count: i128) -> usize {
    usize::try_from(count.max(0)).unwrap_or(usize::MAX)
}

pub(crate) fn borrow_error(error: impl std::fmt::Display) -> PyErr {
    EditError::new_err(format!("document borrow conflict: {error}"))
}

pub(crate) fn edit_error(error: texform::EditError) -> PyErr {
    binding_error_to_py(texform::bindings::edit_error_to_dto(error), None)
}

pub(crate) fn normalize_error(error: texform::NormalizeError) -> PyErr {
    let parts = texform::bindings::normalize_error_to_parts(error);
    binding_error_to_py(parts.error, parts.document)
}

/// Raise the exception class for `error.kind` with its structured attributes.
pub(crate) fn binding_error_to_py(
    error: BindingErrorDto,
    document: Option<texform::Document>,
) -> PyErr {
    Python::attach(|py| {
        let exception = match error.kind {
            "parse" => ParseError::new_err(error.message),
            "conformance" => ConformanceError::new_err(error.message),
            "edit" => EditError::new_err(error.message),
            "config" => ConfigError::new_err(error.message),
            "transform" => TransformError::new_err(error.message),
            _ => TexformError::new_err(error.message),
        };
        let value = exception.value(py);
        let attached = (|| {
            if error.kind == "parse" {
                value.setattr("diagnostics", pythonize(py, &error.diagnostics)?)?;
                let document = document.map(|inner| Py::new(py, PyDocument { inner }));
                value.setattr("document", document.transpose()?)?;
            }
            if let Some(conformance) = error.conformance {
                value.setattr("path", conformance.path)?;
                value.setattr("rule", conformance.rule)?;
            }
            PyResult::Ok(())
        })();
        attached.err().unwrap_or(exception)
    })
}

pub(crate) fn syntax_node(node: &Bound<'_, PyAny>) -> PyResult<texform::SyntaxNode> {
    depythonize(node).map_err(|error| {
        binding_error_to_py(
            BindingErrorDto::new("parse", format!("invalid syntax node: {error}")),
            None,
        )
    })
}

pub(crate) fn parse_result_to_python(
    py: Python<'_>,
    result: texform::ParseResult,
) -> PyResult<Py<PyAny>> {
    let (document, diagnostics) = result.into_parts();
    let out = PyDict::new(py);
    let document = match document {
        Some(inner) => Py::new(py, PyDocument { inner })?.into_any(),
        None => py.None(),
    };
    out.set_item("document", document)?;
    out.set_item("diagnostics", pythonize(py, &diagnostics)?)?;
    Ok(out.unbind().into_any())
}

pub(crate) fn py_node(
    py: Python<'_>,
    doc: Py<PyDocument>,
    id: texform::NodeId,
) -> PyResult<Py<PyNode>> {
    Py::new(py, PyNode { doc, id })
}

pub(crate) fn py_optional_node(
    py: Python<'_>,
    doc: Py<PyDocument>,
    id: Option<texform::NodeId>,
) -> PyResult<Py<PyAny>> {
    match id {
        Some(id) => Ok(py_node(py, doc, id)?.into_any()),
        None => Ok(py.None()),
    }
}

pub(crate) fn py_nodes_list(
    py: Python<'_>,
    doc: &Py<PyDocument>,
    ids: Vec<texform::NodeId>,
) -> PyResult<Py<PyAny>> {
    let out = PyList::empty(py);
    for id in ids {
        out.append(py_node(py, doc.clone_ref(py), id)?)?;
    }
    Ok(out.unbind().into_any())
}

pub(crate) fn ensure_node_owner(owner: &Bound<'_, PyDocument>, node: &PyNode) -> PyResult<()> {
    if node.doc.bind(owner.py()).is(owner) {
        Ok(())
    } else {
        Err(EditError::new_err("node belongs to a different document"))
    }
}

#[pyclass(name = "Paired", frozen, get_all, module = "texform._native")]
pub(crate) struct PyPaired {
    value: Py<PyAny>,
    open: String,
    close: String,
}

#[pymethods]
impl PyPaired {
    #[new]
    fn new(value: Py<PyAny>, open: String, close: String) -> Self {
        Self { value, open, close }
    }

    fn __eq__(&self, py: Python<'_>, other: PyRef<'_, Self>) -> PyResult<bool> {
        Ok(self.open == other.open
            && self.close == other.close
            && self.value.bind(py).eq(&other.value)?)
    }

    fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
        (&self.value, &self.open, &self.close)
            .into_pyobject(py)?
            .hash()
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let fields = (&self.value, &self.open, &self.close).into_pyobject(py)?;
        Ok(format!("Paired{}", fields.repr()?))
    }
}

pub(crate) fn py_args(
    owner: &Bound<'_, PyDocument>,
    args: Option<Vec<Bound<'_, PyAny>>>,
) -> PyResult<Vec<Arg>> {
    args.unwrap_or_default()
        .iter()
        .map(|arg| py_arg(owner, arg))
        .collect()
}

pub(crate) fn py_arg(owner: &Bound<'_, PyDocument>, value: &Bound<'_, PyAny>) -> PyResult<Arg> {
    if value.is_none() {
        return Ok(Arg::Absent);
    }
    if let Ok(node) = value.extract::<PyRef<'_, PyNode>>() {
        ensure_node_owner(owner, &node)?;
        return Ok(Arg::Node(node.id));
    }
    if let Ok(value) = value.extract::<String>() {
        return Ok(Arg::Source(value));
    }
    if let Ok(value) = value.extract::<bool>() {
        return Ok(Arg::Star(value));
    }
    if let Ok(pair) = value.extract::<PyRef<'_, PyPaired>>() {
        let value = py_arg(owner, pair.value.bind(value.py()))?;
        return Arg::paired(value, &pair.open, &pair.close).map_err(edit_error);
    }
    Err(PyTypeError::new_err(
        "argument must be a Node, source string, bool, None, or Paired",
    ))
}
