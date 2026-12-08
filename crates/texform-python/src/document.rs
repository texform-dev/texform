//! Python `Document` binding for tree queries, construction, and editing.

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use pythonize::pythonize;
use texform::{Arg, ContentMode};

use crate::TexformError;
use crate::config::serialize_options_from_python;
use crate::convert::{
    binding_error_to_py, borrow_error, construct, edit_error, ensure_node_owner, prime_count,
    py_arg, py_args, py_content_mode, py_node, py_nodes_list, py_optional_mode, syntax_node,
};
use crate::knowledge::{PyKnowledgeBase, knowledge_base_value};
use crate::node::PyNode;

#[pyclass(name = "Document")]
pub(crate) struct PyDocument {
    pub(crate) inner: texform::Document,
}

impl PyDocument {
    /// Run a read operation on the document under a shared borrow.
    fn read<T>(slf: &Bound<'_, Self>, op: impl FnOnce(&texform::Document) -> T) -> PyResult<T> {
        Ok(op(&slf.try_borrow().map_err(borrow_error)?.inner))
    }

    /// Run a fallible operation on the document after checking node ownership.
    fn edit<T>(
        slf: &Bound<'_, Self>,
        nodes: &[&PyNode],
        op: impl FnOnce(&mut texform::Document) -> Result<T, texform::EditError>,
    ) -> PyResult<T> {
        for node in nodes {
            ensure_node_owner(slf, node)?;
        }
        op(&mut slf.try_borrow_mut().map_err(borrow_error)?.inner).map_err(edit_error)
    }

    /// Like [`Self::edit`], returning a handle to the resulting node.
    fn edit_node(
        slf: &Bound<'_, Self>,
        nodes: &[&PyNode],
        op: impl FnOnce(&mut texform::Document) -> Result<texform::NodeId, texform::EditError>,
    ) -> PyResult<Py<PyNode>> {
        let id = Self::edit(slf, nodes, op)?;
        py_node(slf.py(), slf.clone().unbind(), id)
    }

    /// Parse an optional context mode and run a node constructor on the document.
    fn construct(
        slf: &Bound<'_, Self>,
        mode: Option<&str>,
        op: impl FnOnce(
            &mut texform::Document,
            Option<ContentMode>,
        ) -> Result<texform::NodeId, texform::EditError>,
    ) -> PyResult<Py<PyNode>> {
        let mode = py_optional_mode(mode)?;
        Self::edit_node(slf, &[], |doc| op(doc, mode))
    }

    /// Collect node ids from a read of the document into a list of handles.
    fn read_nodes(
        slf: &Bound<'_, Self>,
        read: impl FnOnce(&texform::Document) -> Vec<texform::NodeId>,
    ) -> PyResult<Py<PyAny>> {
        let ids = Self::read(slf, read)?;
        py_nodes_list(slf.py(), &slf.clone().unbind(), ids)
    }
}

#[pymethods]
impl PyDocument {
    #[new]
    #[pyo3(signature = (knowledge_base = None, *, mode = "math"))]
    fn new(knowledge_base: Option<PyRef<'_, PyKnowledgeBase>>, mode: &str) -> PyResult<Self> {
        Ok(Self {
            inner: texform::Document::with_knowledge_base(
                &knowledge_base_value(knowledge_base),
                py_content_mode(mode)?,
            ),
        })
    }

    fn knowledge_base(&self) -> PyKnowledgeBase {
        PyKnowledgeBase {
            inner: self.inner.knowledge_base().clone(),
        }
    }

    fn copy(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }

    fn __copy__(&self) -> Self {
        self.copy()
    }

    fn __deepcopy__(&self, _memo: &Bound<'_, PyAny>) -> Self {
        self.copy()
    }

    #[staticmethod]
    #[pyo3(signature = (node, knowledge_base = None))]
    fn from_syntax(
        node: &Bound<'_, PyAny>,
        knowledge_base: Option<PyRef<'_, PyKnowledgeBase>>,
    ) -> PyResult<Self> {
        let node = syntax_node(node)?;
        let inner =
            texform::Document::from_syntax_with(&knowledge_base_value(knowledge_base), &node)
                .map_err(|error| {
                    binding_error_to_py(texform::bindings::from_syntax_error_to_dto(error), None)
                })?;
        Ok(Self { inner })
    }

    fn root(slf: &Bound<'_, Self>) -> PyResult<Py<PyNode>> {
        let id = Self::read(slf, |document| document.root().id())?;
        py_node(slf.py(), slf.clone().unbind(), id)
    }

    fn has_errors(slf: &Bound<'_, Self>) -> PyResult<bool> {
        Self::read(slf, texform::Document::has_errors)
    }

    fn is_read_only(slf: &Bound<'_, Self>) -> PyResult<bool> {
        Self::read(slf, texform::Document::is_read_only)
    }

    fn errors(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        Self::read_nodes(slf, |document| {
            document.errors().map(|node| node.id()).collect()
        })
    }

    fn find_commands(slf: &Bound<'_, Self>, name: &str) -> PyResult<Py<PyAny>> {
        Self::read_nodes(slf, |document| {
            document.find_commands(name).map(|node| node.id()).collect()
        })
    }

    fn find_environments(slf: &Bound<'_, Self>, name: &str) -> PyResult<Py<PyAny>> {
        Self::read_nodes(slf, |document| {
            document
                .find_environments(name)
                .map(|node| node.id())
                .collect()
        })
    }

    fn to_syntax(slf: &Bound<'_, Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let syntax = Self::read(slf, texform::Document::to_syntax)?;
        Ok(pythonize(py, &syntax)?.unbind())
    }

    /// Flatten the tree into columns for bulk structural analysis with Arrow or DataFrame tools.
    fn to_columnar(slf: &Bound<'_, Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let tables = Self::read(slf, texform::Document::to_columnar)?;
        Ok(pythonize(py, &tables)?.unbind())
    }

    fn node_spans(slf: &Bound<'_, Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let entries = Self::read(slf, texform::bindings::node_spans_to_dto)?;
        Ok(pythonize(py, &entries)?.unbind())
    }

    #[pyo3(signature = (**options))]
    fn to_latex(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<String> {
        let options = serialize_options_from_python(options)?;
        Self::read(slf, |document| document.to_latex_with(&options))?
            .map_err(|error| TexformError::new_err(error.to_string()))
    }

    #[pyo3(signature = (**options))]
    fn to_latex_fragments(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        options: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let options = serialize_options_from_python(options)?;
        let result = Self::read(slf, |document| document.to_latex_fragments_with(&options))?
            .map_err(|error| TexformError::new_err(error.to_string()))?;
        let dto = texform::bindings::fragmented_latex_to_dto(result);
        Ok(pythonize(py, &dto)?.unbind())
    }

    #[pyo3(signature = (value, *, mode = None))]
    fn create_char(slf: &Bound<'_, Self>, value: &str, mode: Option<&str>) -> PyResult<Py<PyNode>> {
        let value = texform::bindings::parse_char(value).map_err(edit_error)?;
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_char(value))
        })
    }

    #[pyo3(signature = (value, *, mode = None))]
    fn create_text(slf: &Bound<'_, Self>, value: &str, mode: Option<&str>) -> PyResult<Py<PyNode>> {
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_text(value))
        })
    }

    #[pyo3(signature = (*, mode = None))]
    fn create_active_space(slf: &Bound<'_, Self>, mode: Option<&str>) -> PyResult<Py<PyNode>> {
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_active_space())
        })
    }

    #[pyo3(signature = (*, mode = None))]
    fn create_alignment_tab(slf: &Bound<'_, Self>, mode: Option<&str>) -> PyResult<Py<PyNode>> {
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_alignment_tab())
        })
    }

    #[pyo3(signature = (count, *, mode = None))]
    fn create_prime(
        slf: &Bound<'_, Self>,
        count: i128,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        let count = prime_count(count);
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_prime(count))
        })
    }

    /// The group's own `mode`, also its context, defaults to the root mode.
    #[pyo3(signature = (mode = None, children = None))]
    fn create_group(
        slf: &Bound<'_, Self>,
        mode: Option<&str>,
        children: Option<Vec<Bound<'_, PyAny>>>,
    ) -> PyResult<Py<PyNode>> {
        let children = py_args(slf, children)?;
        Self::construct(slf, mode, |doc, mode| {
            let mode =
                mode.unwrap_or_else(|| doc.root().content_mode().unwrap_or(ContentMode::Math));
            doc.create_group(mode, children)
        })
    }

    #[pyo3(signature = (left, right, children = None, *, mode = None))]
    fn create_delimited_group(
        slf: &Bound<'_, Self>,
        left: &str,
        right: &str,
        children: Option<Vec<Bound<'_, PyAny>>>,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        let left = left.parse().map_err(edit_error)?;
        let right = right.parse().map_err(edit_error)?;
        let children = py_args(slf, children)?;
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_delimited_group(left, right, children))
        })
    }

    #[pyo3(signature = (children = None, *, mode = None))]
    fn create_inline_math(
        slf: &Bound<'_, Self>,
        children: Option<Vec<Bound<'_, PyAny>>>,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        let children = py_args(slf, children)?;
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_inline_math(children))
        })
    }

    #[pyo3(signature = (base, sub = None, sup = None, *, mode = None))]
    fn create_scripted(
        slf: &Bound<'_, Self>,
        base: &Bound<'_, PyAny>,
        sub: Option<Bound<'_, PyAny>>,
        sup: Option<Bound<'_, PyAny>>,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        let base = py_arg(slf, base)?;
        let sub = sub.map(|sub| py_arg(slf, &sub)).transpose()?;
        let sup = sup.map(|sup| py_arg(slf, &sup)).transpose()?;
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_scripted(base, sub, sup))
        })
    }

    #[pyo3(signature = (name, args = None, *, mode = None))]
    fn create_command(
        slf: &Bound<'_, Self>,
        name: &str,
        args: Option<Vec<Bound<'_, PyAny>>>,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        let args = py_args(slf, args)?;
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_command(name, args))
        })
    }

    #[pyo3(signature = (name, args = None, *, mode = None))]
    fn create_declarative(
        slf: &Bound<'_, Self>,
        name: &str,
        args: Option<Vec<Bound<'_, PyAny>>>,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        let args = py_args(slf, args)?;
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_declarative(name, args))
        })
    }

    #[pyo3(signature = (name, left, right, args = None, *, mode = None))]
    fn create_infix(
        slf: &Bound<'_, Self>,
        name: &str,
        left: &Bound<'_, PyAny>,
        right: &Bound<'_, PyAny>,
        args: Option<Vec<Bound<'_, PyAny>>>,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        let left = py_arg(slf, left)?;
        let right = py_arg(slf, right)?;
        let args = py_args(slf, args)?;
        Self::construct(slf, mode, |doc, mode| {
            construct!(doc, mode, create_infix(name, left, right, args))
        })
    }

    /// A list body becomes the children of the implicit body group.
    #[pyo3(signature = (name, args = None, body = None, *, mode = None))]
    fn create_environment(
        slf: &Bound<'_, Self>,
        name: &str,
        args: Option<Vec<Bound<'_, PyAny>>>,
        body: Option<Bound<'_, PyAny>>,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        let args = py_args(slf, args)?;
        match body {
            Some(body) if body.is_instance_of::<PyList>() => {
                let children = py_args(slf, Some(body.extract()?))?;
                Self::construct(slf, mode, |doc, mode| {
                    construct!(
                        doc,
                        mode,
                        create_environment_with_children(name, args, children)
                    )
                })
            }
            body => {
                let body = body.map_or(Ok(Arg::Absent), |body| py_arg(slf, &body))?;
                Self::construct(slf, mode, |doc, mode| {
                    construct!(doc, mode, create_environment(name, args, body))
                })
            }
        }
    }

    #[pyo3(signature = (source, *, mode = None))]
    fn parse_fragment(
        slf: &Bound<'_, Self>,
        source: &str,
        mode: Option<&str>,
    ) -> PyResult<Py<PyNode>> {
        Self::construct(slf, mode, |doc, mode| doc.parse_fragment(source, mode))
    }

    fn append_child(
        slf: &Bound<'_, Self>,
        parent: PyRef<'_, PyNode>,
        child: PyRef<'_, PyNode>,
    ) -> PyResult<()> {
        Self::edit(slf, &[&parent, &child], |doc| {
            doc.append_child(parent.id, child.id)
        })
    }

    fn insert_before(
        slf: &Bound<'_, Self>,
        anchor: PyRef<'_, PyNode>,
        new: PyRef<'_, PyNode>,
    ) -> PyResult<()> {
        Self::edit(slf, &[&anchor, &new], |doc| {
            doc.insert_before(anchor.id, new.id)
        })
    }

    fn insert_after(
        slf: &Bound<'_, Self>,
        anchor: PyRef<'_, PyNode>,
        new: PyRef<'_, PyNode>,
    ) -> PyResult<()> {
        Self::edit(slf, &[&anchor, &new], |doc| {
            doc.insert_after(anchor.id, new.id)
        })
    }

    fn insert_child(
        slf: &Bound<'_, Self>,
        parent: PyRef<'_, PyNode>,
        index: usize,
        child: PyRef<'_, PyNode>,
    ) -> PyResult<()> {
        Self::edit(slf, &[&parent, &child], |doc| {
            doc.insert_child(parent.id, index, child.id)
        })
    }

    fn replace_with(
        slf: &Bound<'_, Self>,
        target: PyRef<'_, PyNode>,
        replacement: PyRef<'_, PyNode>,
    ) -> PyResult<()> {
        Self::edit(slf, &[&target, &replacement], |doc| {
            doc.replace_with(target.id, replacement.id)
        })
    }

    fn wrap(
        slf: &Bound<'_, Self>,
        target: PyRef<'_, PyNode>,
        wrapper: PyRef<'_, PyNode>,
    ) -> PyResult<Py<PyNode>> {
        Self::edit_node(slf, &[&target, &wrapper], |doc| {
            doc.wrap(target.id, wrapper.id)
        })
    }

    fn unwrap(slf: &Bound<'_, Self>, group: PyRef<'_, PyNode>) -> PyResult<Py<PyAny>> {
        let ids = Self::edit(slf, &[&group], |doc| doc.unwrap(group.id))?;
        py_nodes_list(slf.py(), &slf.clone().unbind(), ids)
    }

    fn extract(slf: &Bound<'_, Self>, node: PyRef<'_, PyNode>) -> PyResult<Py<PyNode>> {
        Self::edit_node(slf, &[&node], |doc| doc.extract(node.id))
    }

    fn remove(slf: &Bound<'_, Self>, node: PyRef<'_, PyNode>) -> PyResult<()> {
        Self::edit(slf, &[&node], |doc| doc.remove(node.id))
    }

    fn clear(slf: &Bound<'_, Self>, container: PyRef<'_, PyNode>) -> PyResult<()> {
        Self::edit(slf, &[&container], |doc| doc.clear(container.id))
    }

    fn set_command_name(
        slf: &Bound<'_, Self>,
        node: PyRef<'_, PyNode>,
        name: &str,
    ) -> PyResult<()> {
        Self::edit(slf, &[&node], |doc| doc.set_command_name(node.id, name))
    }

    fn set_env_name(slf: &Bound<'_, Self>, node: PyRef<'_, PyNode>, name: &str) -> PyResult<()> {
        Self::edit(slf, &[&node], |doc| doc.set_env_name(node.id, name))
    }

    fn set_text(slf: &Bound<'_, Self>, node: PyRef<'_, PyNode>, value: &str) -> PyResult<()> {
        Self::edit(slf, &[&node], |doc| doc.set_text(node.id, value))
    }

    fn set_char(slf: &Bound<'_, Self>, node: PyRef<'_, PyNode>, value: &str) -> PyResult<()> {
        let value = texform::bindings::parse_char(value).map_err(edit_error)?;
        Self::edit(slf, &[&node], |doc| doc.set_char(node.id, value))
    }

    fn set_subscript(
        slf: &Bound<'_, Self>,
        target: PyRef<'_, PyNode>,
        sub: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyNode>> {
        let sub = sub.map(|sub| py_arg(slf, &sub)).transpose()?;
        Self::edit_node(slf, &[&target], |doc| doc.set_subscript(target.id, sub))
    }

    fn set_superscript(
        slf: &Bound<'_, Self>,
        target: PyRef<'_, PyNode>,
        sup: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyNode>> {
        let sup = sup.map(|sup| py_arg(slf, &sup)).transpose()?;
        Self::edit_node(slf, &[&target], |doc| doc.set_superscript(target.id, sup))
    }

    fn set_arg_delimiters(
        slf: &Bound<'_, Self>,
        node: PyRef<'_, PyNode>,
        index: usize,
        open: &str,
        close: &str,
    ) -> PyResult<()> {
        Self::edit(slf, &[&node], |doc| {
            doc.set_arg_delimiters(node.id, index, open, close)
        })
    }

    fn set_delimiters(
        slf: &Bound<'_, Self>,
        node: PyRef<'_, PyNode>,
        left: &str,
        right: &str,
    ) -> PyResult<()> {
        Self::edit(slf, &[&node], |doc| {
            doc.set_delimiters(node.id, left, right)
        })
    }

    fn set_prime_count(
        slf: &Bound<'_, Self>,
        node: PyRef<'_, PyNode>,
        count: i128,
    ) -> PyResult<()> {
        Self::edit(slf, &[&node], |doc| {
            doc.set_prime_count(node.id, prime_count(count))
        })
    }

    fn clone_node(slf: &Bound<'_, Self>, node: PyRef<'_, PyNode>) -> PyResult<Py<PyNode>> {
        Self::edit_node(slf, &[&node], |doc| doc.clone_node(node.id))
    }

    fn import_node(slf: &Bound<'_, Self>, node: PyRef<'_, PyNode>) -> PyResult<Py<PyNode>> {
        if node.doc.bind(slf.py()).is(slf) {
            return Self::clone_node(slf, node);
        }
        let source = node.doc.try_borrow(slf.py()).map_err(borrow_error)?;
        Self::edit_node(slf, &[], |doc| doc.import_node(&source.inner, node.id))
    }

    fn node_at(slf: &Bound<'_, Self>, path: &str) -> PyResult<Py<PyNode>> {
        let id = Self::read(slf, |document| document.node_at(path).map(|node| node.id()))?
            .map_err(edit_error)?;
        py_node(slf.py(), slf.clone().unbind(), id)
    }

    fn set_arg(
        slf: &Bound<'_, Self>,
        node: PyRef<'_, PyNode>,
        index: usize,
        value: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let value = py_arg(slf, value)?;
        Self::edit(slf, &[&node], |doc| doc.set_arg(node.id, index, value))
    }
}
