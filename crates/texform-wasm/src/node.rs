//! WebAssembly `Node` handle binding.

use std::rc::Rc;

use texform::ContentMode;
use wasm_bindgen::prelude::*;

use crate::document::Document;
use crate::dto::{binding_dto_to_js, internal_message_to_js, js_set};
use crate::handles::{
    SharedDocument, borrow_document, edit_error_to_js, node_kind_to_string, nodes_to_js_array,
    optional_node_to_js, optional_string_to_js, register_node_handle, unregister_node_handle,
};

#[wasm_bindgen]
pub struct Node {
    pub(crate) document: SharedDocument,
    pub(crate) id: texform::NodeId,
    handle: u32,
}

impl Node {
    pub(crate) fn from_parts(document: SharedDocument, id: texform::NodeId) -> Self {
        let handle = register_node_handle(&document, id);
        Self {
            document,
            id,
            handle,
        }
    }

    pub(crate) fn with_ref<T>(
        &self,
        f: impl FnOnce(texform::NodeRef<'_>) -> T,
    ) -> Result<T, JsValue> {
        let document = borrow_document(&self.document)?;
        let node = document.node(self.id).map_err(edit_error_to_js)?;
        Ok(f(node))
    }

    /// A handle to the node selected by `read`, or `null`.
    fn related(
        &self,
        read: impl FnOnce(texform::NodeRef<'_>) -> Option<texform::NodeRef<'_>>,
    ) -> Result<JsValue, JsValue> {
        let id = self.with_ref(|node| read(node).map(|node| node.id()))?;
        Ok(optional_node_to_js(&self.document, id))
    }

    /// Handles to the nodes selected by `read`.
    fn related_list(
        &self,
        read: impl FnOnce(texform::NodeRef<'_>) -> Vec<texform::NodeId>,
    ) -> Result<js_sys::Array, JsValue> {
        let ids = self.with_ref(read)?;
        Ok(nodes_to_js_array(&self.document, ids))
    }

    /// Expose an argument, attaching a live handle for content arguments.
    fn arg_to_js(&self, arg: Option<texform::bindings::ArgRefDto>) -> Result<JsValue, JsValue> {
        let Some(arg) = arg else {
            return Ok(JsValue::NULL);
        };
        let value = binding_dto_to_js(&arg)?;
        if let Some(id) = arg.node {
            js_set(
                &value,
                "node",
                &Node::from_parts(Rc::clone(&self.document), id).into(),
            )?;
        }
        Ok(value)
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        unregister_node_handle(self.handle);
    }
}

#[wasm_bindgen]
impl Node {
    #[wasm_bindgen(js_name = isSameNode)]
    pub fn is_same_node(&self, other: &Node) -> bool {
        Rc::ptr_eq(&self.document, &other.document) && self.id == other.id
    }

    pub fn document(&self) -> Document {
        Document {
            inner: Rc::clone(&self.document),
        }
    }

    #[wasm_bindgen(getter, js_name = __texformBindingHandle)]
    pub fn binding_handle(&self) -> u32 {
        self.handle
    }

    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> Result<String, JsValue> {
        self.with_ref(|node| node_kind_to_string(node.kind()).to_string())
    }

    #[wasm_bindgen(js_name = isCommand)]
    pub fn is_command(&self, name: Option<String>) -> Result<bool, JsValue> {
        self.with_ref(|node| {
            if let Some(name) = name.as_deref() {
                node.is_command(name)
            } else {
                node.kind() == texform::NodeKind::Command
            }
        })
    }

    #[wasm_bindgen(js_name = isChar)]
    pub fn is_char(&self, value: Option<String>) -> Result<bool, JsValue> {
        let ch = value
            .as_deref()
            .map(texform::bindings::parse_char)
            .transpose()
            .map_err(edit_error_to_js)?;
        self.with_ref(|node| match ch {
            Some(ch) => node.is_char(ch),
            None => node.kind() == texform::NodeKind::Char,
        })
    }

    #[wasm_bindgen(js_name = isError)]
    pub fn is_error(&self) -> Result<bool, JsValue> {
        self.with_ref(|node| node.is_error())
    }

    pub fn parent(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.parent())
    }

    #[wasm_bindgen(getter, js_name = commandName)]
    pub fn command_name(&self) -> Result<JsValue, JsValue> {
        self.with_ref(|node| optional_string_to_js(node.command_name()))
    }

    #[wasm_bindgen(getter, js_name = envName)]
    pub fn env_name(&self) -> Result<JsValue, JsValue> {
        self.with_ref(|node| optional_string_to_js(node.env_name()))
    }

    #[wasm_bindgen(getter)]
    pub fn text(&self) -> Result<JsValue, JsValue> {
        self.with_ref(|node| optional_string_to_js(node.text()))
    }

    #[wasm_bindgen(getter, js_name = char)]
    pub fn char_value(&self) -> Result<JsValue, JsValue> {
        self.with_ref(|node| {
            node.char()
                .map(|ch| JsValue::from(ch.to_string()))
                .unwrap_or(JsValue::NULL)
        })
    }

    #[wasm_bindgen(js_name = primeCount)]
    pub fn prime_count(&self) -> Result<JsValue, JsValue> {
        self.with_ref(|node| {
            node.prime_count()
                .map(|count| JsValue::from_f64(count as f64))
                .unwrap_or(JsValue::NULL)
        })
    }

    #[wasm_bindgen(js_name = errorParts)]
    pub fn error_parts(&self) -> Result<JsValue, JsValue> {
        let parts = self.with_ref(|node| {
            node.error_parts()
                .map(|(message, snippet)| (message.to_string(), snippet.to_string()))
        })?;
        Ok(match parts {
            Some((message, snippet)) => {
                let value = js_sys::Object::new();
                js_set(value.as_ref(), "message", &message.into())?;
                js_set(value.as_ref(), "snippet", &snippet.into())?;
                value.into()
            }
            None => JsValue::NULL,
        })
    }

    #[wasm_bindgen(js_name = contentMode)]
    pub fn content_mode(&self) -> Result<JsValue, JsValue> {
        self.with_ref(|node| {
            node.content_mode()
                .map(ContentMode::as_str)
                .map(JsValue::from)
                .unwrap_or(JsValue::NULL)
        })
    }

    #[wasm_bindgen(js_name = groupKind)]
    pub fn group_kind(&self) -> Result<JsValue, JsValue> {
        let kind =
            self.with_ref(|node| node.group_kind().map(texform::bindings::GroupKindDto::from))?;
        binding_dto_to_js(&kind)
    }

    pub fn path(&self) -> Result<JsValue, JsValue> {
        self.with_ref(|node| node.path().map(JsValue::from).unwrap_or(JsValue::NULL))
    }

    pub fn slot(&self) -> Result<JsValue, JsValue> {
        let slot = self.with_ref(|node| node.slot().map(texform::bindings::NodeSlotDto::from))?;
        binding_dto_to_js(&slot)
    }

    #[wasm_bindgen(js_name = isKnown)]
    pub fn is_known(&self) -> Result<JsValue, JsValue> {
        self.with_ref(|node| node.is_known().map(JsValue::from).unwrap_or(JsValue::NULL))
    }

    #[wasm_bindgen(js_name = argKind)]
    pub fn arg_kind(&self, index: usize) -> Result<JsValue, JsValue> {
        let form = self.with_ref(|node| {
            node.arg_kind(index)
                .map(texform::bindings::ArgKindDto::from)
        })?;
        binding_dto_to_js(&form)
    }

    #[wasm_bindgen(js_name = argCount)]
    pub fn arg_count(&self) -> Result<usize, JsValue> {
        self.with_ref(|node| node.arg_count())
    }

    pub fn arg(&self, index: usize) -> Result<JsValue, JsValue> {
        let arg = self.with_ref(|node| texform::bindings::arg_ref_to_dto(node, index))?;
        self.arg_to_js(arg)
    }

    #[wasm_bindgen(js_name = argSlots)]
    pub fn arg_slots(&self) -> Result<js_sys::Array, JsValue> {
        let args = self.with_ref(|node| {
            (0..node.arg_count())
                .map(|index| texform::bindings::arg_ref_to_dto(node, index))
                .collect::<Vec<_>>()
        })?;
        args.into_iter().map(|arg| self.arg_to_js(arg)).collect()
    }

    #[wasm_bindgen(js_name = scriptBase)]
    pub fn script_base(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.script_base())
    }

    pub fn subscript(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.subscript())
    }

    pub fn superscript(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.superscript())
    }

    #[wasm_bindgen(js_name = infixLeft)]
    pub fn infix_left(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.infix_left())
    }

    #[wasm_bindgen(js_name = infixRight)]
    pub fn infix_right(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.infix_right())
    }

    #[wasm_bindgen(js_name = envBody)]
    pub fn env_body(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.env_body())
    }

    pub fn span(&self) -> Result<JsValue, JsValue> {
        let span = self.with_ref(|node| node.span())?;
        match span {
            Some(span) => serde_wasm_bindgen::to_value(&span)
                .map_err(|error| internal_message_to_js(error.to_string())),
            None => Ok(JsValue::NULL),
        }
    }

    #[wasm_bindgen(getter)]
    pub fn children(&self) -> Result<js_sys::Array, JsValue> {
        self.related_list(|node| node.children().map(|child| child.id()).collect())
    }

    #[wasm_bindgen(js_name = nextSibling)]
    pub fn next_sibling(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.next_sibling())
    }

    #[wasm_bindgen(js_name = prevSibling)]
    pub fn prev_sibling(&self) -> Result<JsValue, JsValue> {
        self.related(|node| node.prev_sibling())
    }

    pub fn ancestors(&self) -> Result<js_sys::Array, JsValue> {
        self.related_list(|node| node.ancestors().map(|node| node.id()).collect())
    }

    pub fn descendants(&self) -> Result<js_sys::Array, JsValue> {
        self.related_list(|node| node.descendants().map(|node| node.id()).collect())
    }
}
