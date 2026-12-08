//! Python `KnowledgeBase` binding and record serialization helpers.

use std::hash::{Hash, Hasher};

use pyo3::prelude::*;
use pythonize::pythonize;
use serde::Serialize;

use crate::ConfigError;
use crate::config::from_python;
use crate::convert::py_content_mode;

pub(crate) fn knowledge_base_value(
    value: Option<PyRef<'_, PyKnowledgeBase>>,
) -> texform::KnowledgeBase {
    value.map(|kb| kb.inner.clone()).unwrap_or_default()
}

fn pythonize_records<T, D: Serialize>(
    py: Python<'_>,
    records: impl IntoIterator<Item = T>,
    to_dto: fn(T) -> D,
) -> PyResult<Py<PyAny>> {
    let records = records.into_iter().map(to_dto).collect::<Vec<_>>();
    Ok(pythonize(py, &records)?.unbind())
}

fn pythonize_optional_record<T, D: Serialize>(
    py: Python<'_>,
    record: Option<T>,
    to_dto: fn(T) -> D,
) -> PyResult<Py<PyAny>> {
    Ok(match record {
        Some(record) => pythonize(py, &to_dto(record))?.unbind(),
        None => py.None(),
    })
}

#[pyclass(name = "KnowledgeBase", frozen)]
pub(crate) struct PyKnowledgeBase {
    pub(crate) inner: texform::KnowledgeBase,
}

#[pymethods]
impl PyKnowledgeBase {
    #[new]
    #[pyo3(signature = (packages = None, *, items = None, remove_commands = None, remove_environments = None, remove_delimiter_controls = None))]
    fn new(
        packages: Option<Vec<String>>,
        items: Option<&Bound<'_, PyAny>>,
        remove_commands: Option<Vec<String>>,
        remove_environments: Option<Vec<String>>,
        remove_delimiter_controls: Option<Vec<String>>,
    ) -> PyResult<Self> {
        let input = texform::bindings::KnowledgeBaseInput {
            packages,
            items: items.map(|items| from_python(items, "items")).transpose()?,
            remove_commands,
            remove_environments,
            remove_delimiter_controls,
        };
        Ok(Self {
            inner: input.build().map_err(ConfigError::new_err)?,
        })
    }

    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.inner.ptr_eq(&other.inner)
    }

    fn __hash__(&self) -> u64 {
        let mut state = std::collections::hash_map::DefaultHasher::new();
        self.inner.identity().hash(&mut state);
        state.finish()
    }

    fn packages(&self) -> Vec<&'static str> {
        self.inner.packages()
    }

    fn commands(&self, py: Python<'_>, mode: &str) -> PyResult<Py<PyAny>> {
        pythonize_records(
            py,
            self.inner.commands(py_content_mode(mode)?),
            texform::bindings::command_info_to_dto,
        )
    }

    fn environments(&self, py: Python<'_>, mode: &str) -> PyResult<Py<PyAny>> {
        pythonize_records(
            py,
            self.inner.environments(py_content_mode(mode)?),
            texform::bindings::env_info_to_dto,
        )
    }

    fn characters(&self, py: Python<'_>, mode: &str) -> PyResult<Py<PyAny>> {
        pythonize_records(
            py,
            self.inner.characters(py_content_mode(mode)?),
            texform::bindings::character_info_to_dto,
        )
    }

    fn delimiters(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        pythonize_records(
            py,
            self.inner.delimiters(),
            texform::bindings::delimiter_info_to_dto,
        )
    }

    fn lookup_command(&self, py: Python<'_>, name: &str, mode: &str) -> PyResult<Py<PyAny>> {
        pythonize_optional_record(
            py,
            self.inner.lookup_command(name, py_content_mode(mode)?),
            texform::bindings::command_info_to_dto,
        )
    }

    fn lookup_explicit_command(
        &self,
        py: Python<'_>,
        name: &str,
        mode: &str,
    ) -> PyResult<Py<PyAny>> {
        pythonize_optional_record(
            py,
            self.inner
                .lookup_explicit_command(name, py_content_mode(mode)?),
            texform::bindings::command_info_to_dto,
        )
    }

    fn lookup_character(&self, py: Python<'_>, name: &str, mode: &str) -> PyResult<Py<PyAny>> {
        pythonize_optional_record(
            py,
            self.inner.lookup_character(name, py_content_mode(mode)?),
            texform::bindings::character_info_to_dto,
        )
    }

    fn lookup_env(&self, py: Python<'_>, name: &str, mode: &str) -> PyResult<Py<PyAny>> {
        pythonize_optional_record(
            py,
            self.inner.lookup_env(name, py_content_mode(mode)?),
            texform::bindings::env_info_to_dto,
        )
    }

    fn is_delimiter_control(&self, name: &str) -> bool {
        self.inner.is_delimiter_control(name)
    }

    fn knows_command_name(&self, name: &str) -> bool {
        self.inner.knows_command_name(name)
    }

    fn knows_env_name(&self, name: &str) -> bool {
        self.inner.knows_env_name(name)
    }

    fn knows_character_name(&self, name: &str) -> bool {
        self.inner.knows_character_name(name)
    }
}
