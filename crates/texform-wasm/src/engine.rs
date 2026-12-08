//! WebAssembly `Parser` and `TransformEngine` bindings.

use texform::bindings::{ParseConfigInput, TransformConfigInput, transform_report_to_dto};
use wasm_bindgen::prelude::*;

#[cfg(test)]
use crate::config::{ParserOptions, parser_from_options};
use crate::config::{
    engine_from_js, normalize_config_from_js, parse_config_from_js, parser_from_js,
    transform_config_from_js,
};
use crate::document::Document;
use crate::dto::{binding_dto_to_js, binding_error_parts_to_js, js_set, to_js_value};
use crate::handles::borrow_document_mut;
use crate::knowledge::KnowledgeBase;

fn normalize_error_to_js(error: texform::NormalizeError) -> JsValue {
    binding_error_parts_to_js(texform::bindings::normalize_error_to_parts(error))
}

fn parse_with_js(
    parser: &texform::Parser,
    src: &str,
    config: Option<JsValue>,
) -> Result<JsValue, JsValue> {
    let base = parser.default_parse_config().clone();
    let config = parse_config_from_js(config, base)?;
    parse_result_to_js(parser.parse_with(src, &config))
}

fn default_parse_config_to_js(parser: &texform::Parser) -> Result<JsValue, JsValue> {
    binding_dto_to_js(&ParseConfigInput::from_config(
        parser.default_parse_config().clone(),
    ))
}

pub(crate) fn parse_result_parts(
    result: texform::ParseResult,
) -> (Option<texform::Document>, Vec<texform::ParseDiagnostic>) {
    result.into_parts()
}

fn parse_result_to_js(result: texform::ParseResult) -> Result<JsValue, JsValue> {
    let (document, diagnostics) = parse_result_parts(result);
    let value = js_sys::Object::new();
    let document = match document {
        Some(document) => Document::from_core(document).into(),
        None => JsValue::NULL,
    };
    let diagnostics = to_js_value(&diagnostics)?;
    js_set(value.as_ref(), "document", &document)?;
    js_set(value.as_ref(), "diagnostics", &diagnostics)?;
    Ok(value.into())
}

fn transform_report_to_js(
    report: &texform::diagnostics::TransformReport,
) -> Result<JsValue, JsValue> {
    binding_dto_to_js(&transform_report_to_dto(report))
}

fn normalize_report_result_to_js(
    normalized: String,
    report: &texform::diagnostics::TransformReport,
) -> Result<JsValue, JsValue> {
    let value = js_sys::Object::new();
    js_set(value.as_ref(), "normalized", &normalized.into())?;
    js_set(value.as_ref(), "report", &transform_report_to_js(report)?)?;
    Ok(value.into())
}

#[wasm_bindgen]
pub struct Parser {
    pub(crate) inner: texform::Parser,
}

impl Parser {
    #[cfg(test)]
    pub(crate) fn from_options(input: ParserOptions) -> Result<Parser, JsValue> {
        Ok(Parser {
            inner: parser_from_options(input, None),
        })
    }
}

#[wasm_bindgen]
impl Parser {
    #[wasm_bindgen(js_name = knowledgeBase)]
    pub fn knowledge_base(&self) -> KnowledgeBase {
        KnowledgeBase {
            inner: self.inner.knowledge_base().clone(),
        }
    }

    #[wasm_bindgen(constructor)]
    pub fn new(args: Option<JsValue>, kb: Option<KnowledgeBase>) -> Result<Parser, JsValue> {
        Ok(Parser {
            inner: parser_from_js(args, kb.as_ref())?,
        })
    }

    pub fn parse(&self, src: &str, config: Option<JsValue>) -> Result<JsValue, JsValue> {
        parse_with_js(&self.inner, src, config)
    }

    #[wasm_bindgen(js_name = defaultParseConfig)]
    pub fn default_parse_config(&self) -> Result<JsValue, JsValue> {
        default_parse_config_to_js(&self.inner)
    }
}

#[wasm_bindgen]
pub struct TransformEngine {
    pub(crate) inner: texform::TransformEngine,
}

impl TransformEngine {
    fn run_transform<T>(
        &self,
        document: &Document,
        config: Option<JsValue>,
        op: impl FnOnce(
            &texform::TransformEngine,
            &mut texform::Document,
            &texform::TransformConfig,
        ) -> Result<T, texform::NormalizeError>,
    ) -> Result<T, JsValue> {
        let config = transform_config_from_js(config, *self.inner.default_transform_config())?;
        let mut document = borrow_document_mut(&document.inner)?;
        op(&self.inner, &mut document, &config).map_err(normalize_error_to_js)
    }
}

#[wasm_bindgen]
impl TransformEngine {
    #[wasm_bindgen(js_name = knowledgeBase)]
    pub fn knowledge_base(&self) -> KnowledgeBase {
        KnowledgeBase {
            inner: self.inner.knowledge_base().clone(),
        }
    }

    #[wasm_bindgen(constructor)]
    pub fn new(
        args: Option<JsValue>,
        kb: Option<KnowledgeBase>,
    ) -> Result<TransformEngine, JsValue> {
        Ok(Self {
            inner: engine_from_js(args, kb.as_ref())?,
        })
    }

    pub fn parse(&self, src: &str, config: Option<JsValue>) -> Result<JsValue, JsValue> {
        parse_with_js(self.inner.parser(), src, config)
    }

    #[wasm_bindgen(js_name = defaultParseConfig)]
    pub fn default_parse_config(&self) -> Result<JsValue, JsValue> {
        default_parse_config_to_js(self.inner.parser())
    }

    #[wasm_bindgen(js_name = defaultTransformConfig)]
    pub fn default_transform_config(&self) -> Result<JsValue, JsValue> {
        binding_dto_to_js(&TransformConfigInput::from_config(
            *self.inner.default_transform_config(),
        ))
    }

    pub fn normalize(&self, src: &str, options: Option<JsValue>) -> Result<String, JsValue> {
        // Plain path returns text only. It shares config parsing with
        // `normalizeWithReport` and does not build a report DTO.
        let config = normalize_config_from_js(options, self.inner.default_normalize_config())?;
        self.inner
            .normalize_with(src, &config)
            .map_err(normalize_error_to_js)
    }

    #[wasm_bindgen(js_name = normalizeWithReport)]
    pub fn normalize_with_report(
        &self,
        src: &str,
        options: Option<JsValue>,
    ) -> Result<JsValue, JsValue> {
        let config = normalize_config_from_js(options, self.inner.default_normalize_config())?;
        let result = self
            .inner
            .normalize_with_report(src, &config)
            .map_err(normalize_error_to_js)?;
        normalize_report_result_to_js(result.normalized, &result.report)
    }

    pub fn transform(&self, document: &Document, config: Option<JsValue>) -> Result<(), JsValue> {
        // Plain path returns undefined. It shares config parsing with
        // `transformWithReport` and does not build a report DTO.
        self.run_transform(document, config, |engine, doc, cfg| {
            engine.transform_with(doc, cfg)
        })
    }

    #[wasm_bindgen(js_name = transformWithReport)]
    pub fn transform_with_report(
        &self,
        document: &Document,
        config: Option<JsValue>,
    ) -> Result<JsValue, JsValue> {
        let report = self.run_transform(document, config, |engine, doc, cfg| {
            engine.transform_with_report(doc, cfg)
        })?;
        transform_report_to_js(&report)
    }
}
