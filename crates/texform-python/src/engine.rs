//! Python `Parser` and `TransformEngine` bindings.

use pyo3::prelude::*;
use pyo3::types::PyDict;
use pythonize::pythonize;

use crate::ConfigError;
use crate::config::{
    PyParseConfig, PyTransformConfig, from_python, normalize_config_from_python,
    parse_config_from_python, python_type_name, transform_config_from_python,
};
use crate::convert::{borrow_error, normalize_error, parse_result_to_python, profile_from_name};
use crate::document::PyDocument;
use crate::knowledge::{PyKnowledgeBase, knowledge_base_value};

fn parse_with_python(
    py: Python<'_>,
    parser: &texform::Parser,
    src: &str,
    config: Option<&Bound<'_, PyAny>>,
    overrides: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    let config =
        parse_config_from_python(config, overrides, parser.default_parse_config().clone())?;
    parse_result_to_python(py, parser.parse_with(src, &config))
}

#[pyclass(name = "Parser")]
pub(crate) struct PyParser {
    inner: texform::Parser,
}

#[pymethods]
impl PyParser {
    #[new]
    #[pyo3(signature = (knowledge_base = None, *, default_parse_config = None))]
    fn new(
        knowledge_base: Option<PyRef<'_, PyKnowledgeBase>>,
        default_parse_config: Option<PyRef<'_, PyParseConfig>>,
    ) -> Self {
        let mut builder =
            texform::Parser::builder().knowledge_base(knowledge_base_value(knowledge_base));
        if let Some(config) = default_parse_config {
            builder = builder.default_parse_config(config.to_core());
        }
        Self {
            inner: builder.build(),
        }
    }

    #[pyo3(signature = (src, config = None, **overrides))]
    fn parse(
        &self,
        py: Python<'_>,
        src: &str,
        config: Option<&Bound<'_, PyAny>>,
        overrides: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        parse_with_python(py, &self.inner, src, config, overrides)
    }

    fn default_parse_config(&self) -> PyParseConfig {
        PyParseConfig::from_core(self.inner.default_parse_config().clone())
    }

    fn knowledge_base(&self) -> PyKnowledgeBase {
        PyKnowledgeBase {
            inner: self.inner.knowledge_base().clone(),
        }
    }
}

#[pyclass(name = "TransformEngine")]
pub(crate) struct PyTransformEngine {
    inner: texform::TransformEngine,
}

impl PyTransformEngine {
    fn run_transform<T>(
        &self,
        document: &Bound<'_, PyDocument>,
        config: Option<&Bound<'_, PyAny>>,
        overrides: Option<&Bound<'_, PyDict>>,
        op: impl FnOnce(
            &texform::TransformEngine,
            &mut texform::Document,
            &texform::TransformConfig,
        ) -> Result<T, texform::NormalizeError>,
    ) -> PyResult<T> {
        let config = transform_config_from_python(
            config,
            overrides,
            *self.inner.default_transform_config(),
        )?;
        let result = {
            let mut document = document.try_borrow_mut().map_err(borrow_error)?;
            op(&self.inner, &mut document.inner, &config)
        };
        result.map_err(normalize_error)
    }
}

#[pymethods]
impl PyTransformEngine {
    #[new]
    #[pyo3(signature = (profile, knowledge_base = None, *, disable_rules = None, default_parse_config = None))]
    fn new(
        profile: &str,
        knowledge_base: Option<PyRef<'_, PyKnowledgeBase>>,
        disable_rules: Option<Vec<String>>,
        default_parse_config: Option<PyRef<'_, PyParseConfig>>,
    ) -> PyResult<Self> {
        let mut builder = texform::TransformEngine::builder()
            .profile(profile_from_name(profile)?)
            .knowledge_base(knowledge_base_value(knowledge_base));
        if let Some(config) = default_parse_config {
            builder = builder.default_parse_config(config.to_core());
        }
        for rule in disable_rules.unwrap_or_default() {
            builder = builder
                .disable_rule_by_name(&rule)
                .map_err(|error| ConfigError::new_err(error.to_string()))?;
        }
        Ok(Self {
            inner: builder
                .build()
                .map_err(|error| ConfigError::new_err(error.to_string()))?,
        })
    }

    #[pyo3(signature = (src, config = None, **overrides))]
    fn normalize(
        &self,
        src: &str,
        config: Option<&Bound<'_, PyAny>>,
        overrides: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<String> {
        // Plain path returns text only. It shares config parsing with
        // `normalize_with_report` and does not build a report DTO.
        let config =
            normalize_config_from_python(config, overrides, self.inner.default_normalize_config())?;
        self.inner
            .normalize_with(src, &config)
            .map_err(normalize_error)
    }

    #[pyo3(signature = (src, config = None, **overrides))]
    fn normalize_with_report(
        &self,
        py: Python<'_>,
        src: &str,
        config: Option<&Bound<'_, PyAny>>,
        overrides: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let config =
            normalize_config_from_python(config, overrides, self.inner.default_normalize_config())?;
        let result = self
            .inner
            .normalize_with_report(src, &config)
            .map_err(normalize_error)?;
        normalize_report_result_to_python(py, result.normalized, &result.report)
    }

    // Unstable research entry: omitted from the public stub. Always collects a
    // report and always validates `guards`, even when FlattenGroups is disabled.
    #[pyo3(signature = (source, config = None, *, guards, **overrides))]
    fn _normalize_with_flatten_groups_guards(
        &self,
        py: Python<'_>,
        source: &str,
        config: Option<&Bound<'_, PyAny>>,
        guards: &Bound<'_, PyAny>,
        overrides: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        if guards.cast::<PyDict>().is_err() {
            return Err(ConfigError::new_err(format!(
                "invalid guards: unsupported value of type `{}`; pass a dict",
                python_type_name(guards)
            )));
        }
        let overlay = from_python::<texform::FlattenGroupsGuardsOverlay>(guards, "guards")?;
        let config =
            normalize_config_from_python(config, overrides, self.inner.default_normalize_config())?;
        let result = self
            .inner
            .normalize_with_flatten_groups_guards(source, &config, &overlay)
            .map_err(normalize_error)?;
        normalize_report_result_to_python(py, result.normalized, &result.report)
    }

    #[pyo3(signature = (document, config = None, **overrides))]
    fn transform(
        &self,
        document: &Bound<'_, PyDocument>,
        config: Option<&Bound<'_, PyAny>>,
        overrides: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        // Plain path returns None. It shares config parsing with
        // `transform_with_report` and does not build a report DTO.
        self.run_transform(document, config, overrides, |engine, doc, cfg| {
            engine.transform_with(doc, cfg)
        })
    }

    #[pyo3(signature = (document, config = None, **overrides))]
    fn transform_with_report(
        &self,
        py: Python<'_>,
        document: &Bound<'_, PyDocument>,
        config: Option<&Bound<'_, PyAny>>,
        overrides: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let report = self.run_transform(document, config, overrides, |engine, doc, cfg| {
            engine.transform_with_report(doc, cfg)
        })?;
        transform_report_to_python(py, &report)
    }

    #[pyo3(signature = (src, config = None, **overrides))]
    fn parse(
        &self,
        py: Python<'_>,
        src: &str,
        config: Option<&Bound<'_, PyAny>>,
        overrides: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        parse_with_python(py, self.inner.parser(), src, config, overrides)
    }

    fn default_parse_config(&self) -> PyParseConfig {
        PyParseConfig::from_core(self.inner.parser().default_parse_config().clone())
    }

    fn default_transform_config(&self, py: Python<'_>) -> PyResult<PyTransformConfig> {
        PyTransformConfig::from_core(py, *self.inner.default_transform_config())
    }

    fn knowledge_base(&self) -> PyKnowledgeBase {
        PyKnowledgeBase {
            inner: self.inner.knowledge_base().clone(),
        }
    }
}

fn normalize_report_result_to_python(
    py: Python<'_>,
    normalized: String,
    report: &texform::diagnostics::TransformReport,
) -> PyResult<Py<PyAny>> {
    let out = PyDict::new(py);
    out.set_item("normalized", normalized)?;
    out.set_item("report", transform_report_to_python(py, report)?)?;
    Ok(out.unbind().into_any())
}

fn transform_report_to_python(
    py: Python<'_>,
    report: &texform::diagnostics::TransformReport,
) -> PyResult<Py<PyAny>> {
    Ok(pythonize(py, &texform::bindings::transform_report_to_dto(report))?.unbind())
}
