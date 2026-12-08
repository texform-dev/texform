//! Python `Node` handle binding.

use std::hash::{Hash, Hasher};

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use pythonize::pythonize;
use texform::ContentMode;

use crate::convert::{borrow_error, edit_error, py_node, py_nodes_list, py_optional_node};
use crate::document::PyDocument;

#[pyclass(name = "Node")]
pub(crate) struct PyNode {
    pub(crate) doc: Py<PyDocument>,
    pub(crate) id: texform::NodeId,
}

impl PyNode {
    fn with_ref<T>(
        &self,
        py: Python<'_>,
        read: impl FnOnce(texform::NodeRef<'_>) -> T,
    ) -> PyResult<T> {
        let document = self.doc.try_borrow(py).map_err(borrow_error)?;
        Ok(read(document.inner.node(self.id).map_err(edit_error)?))
    }

    /// A handle to the node selected by `read`, or `None`.
    fn related(
        &self,
        py: Python<'_>,
        read: impl FnOnce(texform::NodeRef<'_>) -> Option<texform::NodeRef<'_>>,
    ) -> PyResult<Py<PyAny>> {
        let id = self.with_ref(py, |node| read(node).map(|node| node.id()))?;
        py_optional_node(py, self.doc.clone_ref(py), id)
    }

    /// Handles to the nodes selected by `read`.
    fn related_list(
        &self,
        py: Python<'_>,
        read: impl FnOnce(texform::NodeRef<'_>) -> Vec<texform::NodeId>,
    ) -> PyResult<Py<PyAny>> {
        let ids = self.with_ref(py, read)?;
        py_nodes_list(py, &self.doc, ids)
    }

    /// Expose an argument, attaching a live handle for content arguments.
    fn arg_to_py(
        &self,
        py: Python<'_>,
        arg: Option<texform::bindings::ArgRefDto>,
    ) -> PyResult<Py<PyAny>> {
        let Some(arg) = arg else {
            return Ok(py.None());
        };
        let value = pythonize(py, &arg)?;
        if let Some(id) = arg.node {
            value.set_item("node", py_node(py, self.doc.clone_ref(py), id)?)?;
        }
        Ok(value.unbind())
    }
}

#[pymethods]
impl PyNode {
    fn __eq__(&self, py: Python<'_>, other: PyRef<'_, Self>) -> bool {
        self.id == other.id && self.doc.bind(py).is(other.doc.bind(py))
    }

    fn __hash__(&self) -> u64 {
        let mut state = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut state);
        (self.doc.as_ptr() as usize).hash(&mut state);
        state.finish()
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        match self.doc.try_borrow(py).ok().and_then(|doc| {
            doc.inner.node(self.id).ok().map(|node| {
                let name = node
                    .command_name()
                    .or_else(|| node.env_name())
                    .unwrap_or("");
                format!(
                    "<Node {:?} {name} at {}>",
                    node.kind(),
                    node.path().as_deref().unwrap_or("detached")
                )
            })
        }) {
            Some(value) => value,
            None => format!("<Node unavailable {:?}>", self.id),
        }
    }

    fn path(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.with_ref(py, |node| node.path())
    }

    fn slot(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let slot = self.with_ref(py, |node| {
            node.slot().map(texform::bindings::NodeSlotDto::from)
        })?;
        Ok(pythonize(py, &slot)?.unbind())
    }

    fn is_known(&self, py: Python<'_>) -> PyResult<Option<bool>> {
        self.with_ref(py, |node| node.is_known())
    }

    fn document(&self, py: Python<'_>) -> Py<PyDocument> {
        self.doc.clone_ref(py)
    }

    #[pyo3(signature = (name = None))]
    fn is_command(&self, py: Python<'_>, name: Option<&str>) -> PyResult<bool> {
        self.with_ref(py, |node| match name {
            Some(name) => node.is_command(name),
            None => node.kind() == texform::NodeKind::Command,
        })
    }

    #[pyo3(signature = (value = None))]
    fn is_char(&self, py: Python<'_>, value: Option<&str>) -> PyResult<bool> {
        let value = value
            .map(texform::bindings::parse_char)
            .transpose()
            .map_err(edit_error)?;
        self.with_ref(py, |node| match value {
            Some(value) => node.is_char(value),
            None => node.kind() == texform::NodeKind::Char,
        })
    }

    fn is_error(&self, py: Python<'_>) -> PyResult<bool> {
        self.with_ref(py, |node| node.is_error())
    }

    fn kind(&self, py: Python<'_>) -> PyResult<String> {
        self.with_ref(py, |node| format!("{:?}", node.kind()))
    }

    fn parent(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.parent())
    }

    fn children(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related_list(py, |node| node.children().map(|node| node.id()).collect())
    }

    fn next_sibling(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.next_sibling())
    }

    fn prev_sibling(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.prev_sibling())
    }

    fn ancestors(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related_list(py, |node| node.ancestors().map(|node| node.id()).collect())
    }

    fn descendants(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related_list(py, |node| {
            node.descendants().map(|node| node.id()).collect()
        })
    }

    fn command_name(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.with_ref(py, |node| node.command_name().map(ToOwned::to_owned))
    }

    fn env_name(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.with_ref(py, |node| node.env_name().map(ToOwned::to_owned))
    }

    fn text(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.with_ref(py, |node| node.text().map(ToOwned::to_owned))
    }

    fn char(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.with_ref(py, |node| node.char().map(|ch| ch.to_string()))
    }

    fn prime_count(&self, py: Python<'_>) -> PyResult<Option<usize>> {
        self.with_ref(py, |node| node.prime_count())
    }

    fn error_parts(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let parts = self.with_ref(py, |node| {
            node.error_parts()
                .map(|(message, snippet)| (message.to_string(), snippet.to_string()))
        })?;
        match parts {
            Some((message, snippet)) => {
                let out = PyDict::new(py);
                out.set_item("message", message)?;
                out.set_item("snippet", snippet)?;
                Ok(out.unbind().into_any())
            }
            None => Ok(py.None()),
        }
    }

    fn content_mode(&self, py: Python<'_>) -> PyResult<Option<&'static str>> {
        self.with_ref(py, |node| node.content_mode().map(ContentMode::as_str))
    }

    fn group_kind(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let kind = self.with_ref(py, |node| {
            node.group_kind().map(texform::bindings::GroupKindDto::from)
        })?;
        Ok(pythonize(py, &kind)?.unbind())
    }

    fn arg_count(&self, py: Python<'_>) -> PyResult<usize> {
        self.with_ref(py, |node| node.arg_count())
    }

    fn arg(&self, py: Python<'_>, index: usize) -> PyResult<Py<PyAny>> {
        let arg = self.with_ref(py, |node| texform::bindings::arg_ref_to_dto(node, index))?;
        self.arg_to_py(py, arg)
    }

    fn arg_slots(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let args = self.with_ref(py, |node| {
            (0..node.arg_count())
                .map(|index| texform::bindings::arg_ref_to_dto(node, index))
                .collect::<Vec<_>>()
        })?;
        let args = args
            .into_iter()
            .map(|arg| self.arg_to_py(py, arg))
            .collect::<PyResult<Vec<_>>>()?;
        Ok(PyList::new(py, args)?.unbind().into_any())
    }

    fn script_base(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.script_base())
    }

    fn subscript(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.subscript())
    }

    fn superscript(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.superscript())
    }

    fn infix_left(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.infix_left())
    }

    fn infix_right(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.infix_right())
    }

    fn env_body(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.related(py, |node| node.env_body())
    }

    fn span(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let span = self.with_ref(py, |node| node.span())?;
        Ok(pythonize(py, &span)?.unbind())
    }
}
