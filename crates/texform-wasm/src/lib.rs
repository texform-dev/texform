use texform::SyntaxNode;
use wasm_bindgen::prelude::*;

mod config;
mod document;
mod dto;
mod engine;
mod handles;
mod knowledge;
mod node;
#[cfg(test)]
mod tests;

pub use document::Document;
pub use engine::{Parser, TransformEngine};
pub use knowledge::KnowledgeBase;
pub use node::Node;

use config::serialize_options_from_js;
use dto::{binding_dto_to_js, binding_error_to_js, parse_message_to_js, to_js_value};

#[wasm_bindgen]
pub fn serialize(node: JsValue, options: Option<JsValue>) -> Result<String, JsValue> {
    let node = serde_wasm_bindgen::from_value::<SyntaxNode>(node)
        .map_err(|error| parse_message_to_js(format!("invalid syntax node: {error}")))?;
    let options = serialize_options_from_js(options)?;
    texform::bindings::serialize_syntax(&node, &options).map_err(binding_error_to_js)
}

#[wasm_bindgen]
pub fn validate_argspec(spec: &str) -> Result<JsValue, JsValue> {
    binding_dto_to_js(&texform::validate_argspec(spec))
}

#[wasm_bindgen(js_name = listPackages)]
pub fn list_packages() -> Result<JsValue, JsValue> {
    binding_dto_to_js(&texform::bindings::list_packages_to_dto())
}

#[wasm_bindgen(js_name = defaultPackages)]
pub fn default_packages() -> Result<JsValue, JsValue> {
    to_js_value(&texform::default_packages())
}

#[wasm_bindgen(js_name = listRules)]
pub fn list_rules() -> Result<JsValue, JsValue> {
    binding_dto_to_js(&texform::bindings::list_rules_to_dto())
}
