//! Shared document handle storage, borrow guards, and JS argument conversion.

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::HashMap;
use std::rc::Rc;

use texform::{Arg, ContentMode};
use wasm_bindgen::prelude::*;

use crate::dto::{binding_error_to_js, config_error_to_js, edit_message_to_js};
use crate::node::Node;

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

pub(crate) type SharedDocument = Rc<RefCell<texform::Document>>;
type NodeHandleEntry = (SharedDocument, texform::NodeId);

thread_local! {
    static NEXT_NODE_HANDLE: Cell<u32> = const { Cell::new(1) };
    static NODE_HANDLES: RefCell<HashMap<u32, NodeHandleEntry>> = RefCell::new(HashMap::new());
}

pub(crate) fn borrow_document(
    document: &SharedDocument,
) -> Result<Ref<'_, texform::Document>, JsValue> {
    document
        .try_borrow()
        .map_err(|_| edit_message_to_js("document is already mutably borrowed"))
}

pub(crate) fn borrow_document_mut(
    document: &SharedDocument,
) -> Result<RefMut<'_, texform::Document>, JsValue> {
    document
        .try_borrow_mut()
        .map_err(|_| edit_message_to_js("document is already borrowed"))
}

pub(crate) fn edit_error_to_js(error: texform::EditError) -> JsValue {
    binding_error_to_js(texform::bindings::edit_error_to_dto(error))
}

pub(crate) fn nodes_to_js_array(
    document: &SharedDocument,
    ids: Vec<texform::NodeId>,
) -> js_sys::Array {
    let out = js_sys::Array::new();
    for id in ids {
        out.push(&Node::from_parts(Rc::clone(document), id).into());
    }
    out
}

pub(crate) fn optional_node_to_js(
    document: &SharedDocument,
    id: Option<texform::NodeId>,
) -> JsValue {
    match id {
        Some(id) => Node::from_parts(Rc::clone(document), id).into(),
        None => JsValue::NULL,
    }
}

pub(crate) fn optional_string_to_js(value: Option<&str>) -> JsValue {
    value.map(JsValue::from).unwrap_or(JsValue::NULL)
}

pub(crate) fn register_node_handle(document: &SharedDocument, id: texform::NodeId) -> u32 {
    let handle = NEXT_NODE_HANDLE.with(|next| {
        let handle = next.get();
        next.set(handle.wrapping_add(1).max(1));
        handle
    });
    NODE_HANDLES.with(|handles| {
        handles
            .borrow_mut()
            .insert(handle, (Rc::clone(document), id));
    });
    handle
}

pub(crate) fn unregister_node_handle(handle: u32) {
    NODE_HANDLES.with(|handles| {
        handles.borrow_mut().remove(&handle);
    });
}

pub(crate) fn node_kind_to_string(kind: texform::NodeKind) -> &'static str {
    match kind {
        texform::NodeKind::Root => "root",
        texform::NodeKind::Group => "group",
        texform::NodeKind::Command => "command",
        texform::NodeKind::Infix => "infix",
        texform::NodeKind::Declarative => "declarative",
        texform::NodeKind::Environment => "environment",
        texform::NodeKind::Scripted => "scripted",
        texform::NodeKind::Prime => "prime",
        texform::NodeKind::Text => "text",
        texform::NodeKind::Char => "char",
        texform::NodeKind::ActiveSpace => "activeSpace",
        texform::NodeKind::AlignmentTab => "alignmentTab",
        texform::NodeKind::Error => "error",
    }
}

pub(crate) fn js_args(
    document: &SharedDocument,
    value: Option<JsValue>,
) -> Result<Vec<Arg>, JsValue> {
    match value {
        Some(value) if js_sys::Array::is_array(&value) => js_sys::Array::from(&value)
            .iter()
            .map(|arg| js_arg(document, arg))
            .collect(),
        Some(value) if !value.is_null() && !value.is_undefined() => {
            Err(edit_message_to_js("arguments must be an array"))
        }
        _ => Ok(Vec::new()),
    }
}

/// Read an optional script: `null` and `undefined` leave the slot empty.
pub(crate) fn js_optional_arg(
    document: &SharedDocument,
    value: JsValue,
) -> Result<Option<Arg>, JsValue> {
    if value.is_null() || value.is_undefined() {
        Ok(None)
    } else {
        js_arg(document, value).map(Some)
    }
}

pub(crate) fn js_arg(document: &SharedDocument, value: JsValue) -> Result<Arg, JsValue> {
    if value.is_null() || value.is_undefined() {
        return Ok(Arg::Absent);
    }
    if let Some(source) = value.as_string() {
        return Ok(Arg::Source(source));
    }
    if let Some(star) = value.as_bool() {
        return Ok(Arg::Star(star));
    }
    if !value.is_object() {
        return Err(edit_message_to_js(
            "argument must be a Node, source string, boolean, null, or paired value",
        ));
    }
    let property = |key: &str| {
        js_sys::Reflect::get(&value, &key.into())
            .map_err(|_| edit_message_to_js(format!("{key} is not readable")))
    };
    if let Some(handle) = property("__texformBindingHandle")?.as_f64() {
        return node_id(document, handle as u32).map(Arg::Node);
    }
    let (Some(open), Some(close)) = (
        property("open")?.as_string(),
        property("close")?.as_string(),
    ) else {
        return Err(edit_message_to_js("paired open and close must be strings"));
    };
    Arg::paired(js_arg(document, property("value")?)?, open, close).map_err(edit_error_to_js)
}

fn node_id(document: &SharedDocument, handle: u32) -> Result<texform::NodeId, JsValue> {
    NODE_HANDLES.with(|handles| {
        let handles = handles.borrow();
        let (owner, id) = handles
            .get(&handle)
            .ok_or_else(|| edit_message_to_js("argument node must be a live Node"))?;
        if Rc::ptr_eq(document, owner) {
            Ok(*id)
        } else {
            Err(edit_message_to_js("node belongs to a different document"))
        }
    })
}

pub(crate) fn parse_content_mode(value: &str) -> Result<ContentMode, JsValue> {
    match value {
        "math" => Ok(ContentMode::Math),
        "text" => Ok(ContentMode::Text),
        _ => Err(config_error_to_js(format!(
            "unsupported content mode: {value}"
        ))),
    }
}

pub(crate) fn parse_optional_mode(mode: Option<String>) -> Result<Option<ContentMode>, JsValue> {
    mode.as_deref().map(parse_content_mode).transpose()
}
