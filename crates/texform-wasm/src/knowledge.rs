//! WebAssembly `KnowledgeBase` binding and record serialization helpers.

use serde::Serialize;
use texform::ActiveCommandRecord;
use wasm_bindgen::prelude::*;

use crate::config;
use crate::dto::{binding_dto_to_js, config_error_to_js, to_js_value};
use crate::handles::parse_content_mode;

fn list_records<T, D: Serialize>(
    records: impl IntoIterator<Item = T>,
    to_dto: fn(T) -> D,
) -> Result<JsValue, JsValue> {
    let records = records.into_iter().map(to_dto).collect::<Vec<_>>();
    binding_dto_to_js(&records)
}

fn lookup_dto<T, D: Serialize>(record: Option<T>, to_dto: fn(T) -> D) -> Result<JsValue, JsValue> {
    match record {
        Some(record) => binding_dto_to_js(&to_dto(record)),
        None => Ok(JsValue::NULL),
    }
}

#[wasm_bindgen]
pub struct KnowledgeBase {
    pub(crate) inner: texform::KnowledgeBase,
}

impl KnowledgeBase {
    pub(crate) fn lookup_command_meta(
        &self,
        name: &str,
        mode: &str,
    ) -> Result<Option<&ActiveCommandRecord>, JsValue> {
        Ok(self.inner.lookup_command(name, parse_content_mode(mode)?))
    }
}

#[wasm_bindgen]
impl KnowledgeBase {
    #[wasm_bindgen(constructor)]
    pub fn new(options: Option<JsValue>) -> Result<KnowledgeBase, JsValue> {
        let input: texform::bindings::KnowledgeBaseInput = match options {
            Some(value) if !value.is_null() && !value.is_undefined() => {
                config::from_js(value, "knowledge base options")?
            }
            _ => Default::default(),
        };
        Ok(Self {
            inner: input.build().map_err(config_error_to_js)?,
        })
    }

    #[wasm_bindgen(js_name = isSame)]
    pub fn is_same(&self, other: &KnowledgeBase) -> bool {
        self.inner.ptr_eq(&other.inner)
    }

    #[wasm_bindgen(js_name = clone)]
    pub fn clone_handle(&self) -> KnowledgeBase {
        Self {
            inner: self.inner.clone(),
        }
    }

    pub fn packages(&self) -> Result<JsValue, JsValue> {
        to_js_value(&self.inner.packages())
    }

    pub fn characters(&self, mode: &str) -> Result<JsValue, JsValue> {
        list_records(
            self.inner.characters(parse_content_mode(mode)?),
            texform::bindings::character_info_to_dto,
        )
    }

    pub fn environments(&self, mode: &str) -> Result<JsValue, JsValue> {
        list_records(
            self.inner.environments(parse_content_mode(mode)?),
            texform::bindings::env_info_to_dto,
        )
    }

    pub fn commands(&self, mode: &str) -> Result<JsValue, JsValue> {
        list_records(
            self.inner.commands(parse_content_mode(mode)?),
            texform::bindings::command_info_to_dto,
        )
    }

    pub fn delimiters(&self) -> Result<JsValue, JsValue> {
        list_records(
            self.inner.delimiters(),
            texform::bindings::delimiter_info_to_dto,
        )
    }

    pub fn is_delimiter_control(&self, name: &str) -> bool {
        self.inner.is_delimiter_control(name)
    }

    pub fn lookup_command(&self, name: &str, mode: &str) -> Result<JsValue, JsValue> {
        lookup_dto(
            self.lookup_command_meta(name, mode)?,
            texform::bindings::command_info_to_dto,
        )
    }

    pub fn lookup_explicit_command(&self, name: &str, mode: &str) -> Result<JsValue, JsValue> {
        lookup_dto(
            self.inner
                .lookup_explicit_command(name, parse_content_mode(mode)?),
            texform::bindings::command_info_to_dto,
        )
    }

    pub fn lookup_character(&self, name: &str, mode: &str) -> Result<JsValue, JsValue> {
        lookup_dto(
            self.inner.lookup_character(name, parse_content_mode(mode)?),
            texform::bindings::character_info_to_dto,
        )
    }

    pub fn lookup_env(&self, name: &str, mode: &str) -> Result<JsValue, JsValue> {
        lookup_dto(
            self.inner.lookup_env(name, parse_content_mode(mode)?),
            texform::bindings::env_info_to_dto,
        )
    }

    pub fn knows_command_name(&self, name: &str) -> bool {
        self.inner.knows_command_name(name)
    }

    pub fn knows_env_name(&self, name: &str) -> bool {
        self.inner.knows_env_name(name)
    }

    pub fn knows_character_name(&self, name: &str) -> bool {
        self.inner.knows_character_name(name)
    }
}
