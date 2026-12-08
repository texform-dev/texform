//! WebAssembly `Document` binding for tree queries, construction, and editing.

use std::cell::RefCell;
use std::rc::Rc;

use texform::{ContentMode, SyntaxNode};
use wasm_bindgen::prelude::*;

use crate::config::serialize_options_from_js;
use crate::dto::{
    binding_dto_to_js, binding_error_to_js, edit_message_to_js, internal_message_to_js,
    parse_message_to_js, to_js_value,
};
use crate::handles::{
    SharedDocument, borrow_document, borrow_document_mut, construct, edit_error_to_js, js_arg,
    js_args, js_optional_arg, nodes_to_js_array, parse_content_mode, parse_optional_mode,
};
use crate::knowledge::KnowledgeBase;
use crate::node::Node;

#[wasm_bindgen]
pub struct Document {
    pub(crate) inner: SharedDocument,
}

impl Document {
    pub(crate) fn from_core(document: texform::Document) -> Self {
        Self {
            inner: Rc::new(RefCell::new(document)),
        }
    }

    fn ensure_same_document(&self, node: &Node) -> Result<(), JsValue> {
        if Rc::ptr_eq(&self.inner, &node.document) {
            Ok(())
        } else {
            Err(edit_message_to_js("node belongs to a different document"))
        }
    }

    fn read<T>(&self, op: impl FnOnce(&texform::Document) -> T) -> Result<T, JsValue> {
        Ok(op(&*borrow_document(&self.inner)?))
    }

    fn read_nodes(
        &self,
        op: impl FnOnce(&texform::Document) -> Vec<texform::NodeId>,
    ) -> Result<js_sys::Array, JsValue> {
        let ids = self.read(op)?;
        Ok(nodes_to_js_array(&self.inner, ids))
    }

    fn edit<T>(
        &self,
        nodes: &[&Node],
        op: impl FnOnce(&mut texform::Document) -> Result<T, texform::EditError>,
    ) -> Result<T, JsValue> {
        for node in nodes {
            self.ensure_same_document(node)?;
        }
        op(&mut *borrow_document_mut(&self.inner)?).map_err(edit_error_to_js)
    }

    fn edit_node(
        &self,
        nodes: &[&Node],
        op: impl FnOnce(&mut texform::Document) -> Result<texform::NodeId, texform::EditError>,
    ) -> Result<Node, JsValue> {
        let id = self.edit(nodes, op)?;
        Ok(Node::from_parts(Rc::clone(&self.inner), id))
    }

    fn construct(
        &self,
        mode: Option<String>,
        op: impl FnOnce(
            &mut texform::Document,
            Option<ContentMode>,
        ) -> Result<texform::NodeId, texform::EditError>,
    ) -> Result<Node, JsValue> {
        let mode = parse_optional_mode(mode)?;
        self.edit_node(&[], |doc| op(doc, mode))
    }

    #[cfg(test)]
    pub(crate) fn create_command_with_args(
        &self,
        name: &str,
        args: Vec<texform::Arg>,
    ) -> Result<Node, JsValue> {
        self.edit_node(&[], |doc| doc.create_command(name, args))
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::from_core(texform::Document::new())
    }
}

#[wasm_bindgen]
impl Document {
    #[wasm_bindgen(constructor)]
    pub fn new(kb: Option<KnowledgeBase>, mode: Option<String>) -> Result<Document, JsValue> {
        let kb = kb.map(|kb| kb.inner.clone()).unwrap_or_default();
        Ok(Self::from_core(texform::Document::with_knowledge_base(
            &kb,
            parse_content_mode(mode.as_deref().unwrap_or("math"))?,
        )))
    }

    #[wasm_bindgen(js_name = knowledgeBase)]
    pub fn knowledge_base(&self) -> Result<KnowledgeBase, JsValue> {
        Ok(KnowledgeBase {
            inner: self.read(|document| document.knowledge_base().clone())?,
        })
    }

    #[wasm_bindgen(js_name = clone)]
    pub fn clone_document(&self) -> Result<Document, JsValue> {
        Ok(Self::from_core(self.read(Clone::clone)?))
    }

    #[wasm_bindgen(js_name = fromSyntax)]
    pub fn from_syntax(node: JsValue, kb: Option<KnowledgeBase>) -> Result<Document, JsValue> {
        let node = serde_wasm_bindgen::from_value::<SyntaxNode>(node)
            .map_err(|error| parse_message_to_js(format!("invalid syntax node: {error}")))?;
        texform::Document::from_syntax_with(
            &kb.map(|kb| kb.inner.clone()).unwrap_or_default(),
            &node,
        )
        .map(Self::from_core)
        .map_err(|error| binding_error_to_js(texform::bindings::from_syntax_error_to_dto(error)))
    }

    pub fn root(&self) -> Result<Node, JsValue> {
        let id = self.read(|document| document.root().id())?;
        Ok(Node::from_parts(Rc::clone(&self.inner), id))
    }

    #[wasm_bindgen(js_name = hasErrors)]
    pub fn has_errors(&self) -> Result<bool, JsValue> {
        self.read(texform::Document::has_errors)
    }

    #[wasm_bindgen(js_name = isReadOnly)]
    pub fn is_read_only(&self) -> Result<bool, JsValue> {
        self.read(texform::Document::is_read_only)
    }

    pub fn errors(&self) -> Result<js_sys::Array, JsValue> {
        self.read_nodes(|document| document.errors().map(|node| node.id()).collect())
    }

    #[wasm_bindgen(js_name = findCommands)]
    pub fn find_commands(&self, name: &str) -> Result<js_sys::Array, JsValue> {
        self.read_nodes(|document| document.find_commands(name).map(|node| node.id()).collect())
    }

    #[wasm_bindgen(js_name = findEnvironments)]
    pub fn find_environments(&self, name: &str) -> Result<js_sys::Array, JsValue> {
        self.read_nodes(|document| {
            document
                .find_environments(name)
                .map(|node| node.id())
                .collect()
        })
    }

    #[wasm_bindgen(js_name = toSyntax)]
    pub fn to_syntax(&self) -> Result<JsValue, JsValue> {
        let syntax = self.read(texform::Document::to_syntax)?;
        serde_wasm_bindgen::to_value(&syntax)
            .map_err(|error| internal_message_to_js(error.to_string()))
    }

    /// Flatten the tree into columns for bulk structural analysis with Arrow or DataFrame tools.
    #[wasm_bindgen(js_name = toColumnar)]
    pub fn to_columnar(&self) -> Result<JsValue, JsValue> {
        let tables: texform::bindings::ColumnarTree = self.read(texform::Document::to_columnar)?;
        // Tables share their snake_case wire shape across language bindings.
        to_js_value(&tables)
    }

    #[wasm_bindgen(js_name = nodeSpans)]
    pub fn node_spans(&self) -> Result<JsValue, JsValue> {
        let entries = self.read(texform::bindings::node_spans_to_dto)?;
        binding_dto_to_js(&entries)
    }

    #[wasm_bindgen(js_name = toLatex)]
    pub fn to_latex(&self, options: Option<JsValue>) -> Result<String, JsValue> {
        let options = serialize_options_from_js(options)?;
        self.read(|document| document.to_latex_with(&options))?
            .map_err(|error| internal_message_to_js(error.to_string()))
    }

    #[wasm_bindgen(js_name = toLatexFragments)]
    pub fn to_latex_fragments(&self, options: Option<JsValue>) -> Result<JsValue, JsValue> {
        let options = serialize_options_from_js(options)?;
        let result = self
            .read(|document| document.to_latex_fragments_with(&options))?
            .map_err(|error| internal_message_to_js(error.to_string()))?;
        binding_dto_to_js(&texform::bindings::fragmented_latex_to_dto(result))
    }

    #[wasm_bindgen(js_name = createChar)]
    pub fn create_char(&self, value: &str, mode: Option<String>) -> Result<Node, JsValue> {
        let ch = texform::bindings::parse_char(value).map_err(edit_error_to_js)?;
        self.construct(mode, |doc, mode| construct!(doc, mode, create_char(ch)))
    }

    #[wasm_bindgen(js_name = createText)]
    pub fn create_text(&self, value: &str, mode: Option<String>) -> Result<Node, JsValue> {
        self.construct(mode, |doc, mode| construct!(doc, mode, create_text(value)))
    }

    #[wasm_bindgen(js_name = createActiveSpace)]
    pub fn create_active_space(&self, mode: Option<String>) -> Result<Node, JsValue> {
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_active_space())
        })
    }

    #[wasm_bindgen(js_name = createAlignmentTab)]
    pub fn create_alignment_tab(&self, mode: Option<String>) -> Result<Node, JsValue> {
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_alignment_tab())
        })
    }

    #[wasm_bindgen(js_name = createPrime)]
    pub fn create_prime(&self, count: usize, mode: Option<String>) -> Result<Node, JsValue> {
        self.construct(mode, |doc, mode| construct!(doc, mode, create_prime(count)))
    }

    #[wasm_bindgen(js_name = createGroup)]
    pub fn create_group(
        &self,
        group_mode: &str,
        children: Option<JsValue>,
        mode: Option<String>,
    ) -> Result<Node, JsValue> {
        let group_mode = parse_content_mode(group_mode)?;
        let children = js_args(&self.inner, children)?;
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_group(group_mode, children))
        })
    }

    #[wasm_bindgen(js_name = createDelimitedGroup)]
    pub fn create_delimited_group(
        &self,
        left: &str,
        right: &str,
        children: Option<JsValue>,
        mode: Option<String>,
    ) -> Result<Node, JsValue> {
        let left = left.parse().map_err(edit_error_to_js)?;
        let right = right.parse().map_err(edit_error_to_js)?;
        let children = js_args(&self.inner, children)?;
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_delimited_group(left, right, children))
        })
    }

    #[wasm_bindgen(js_name = createInlineMath)]
    pub fn create_inline_math(
        &self,
        children: Option<JsValue>,
        mode: Option<String>,
    ) -> Result<Node, JsValue> {
        let children = js_args(&self.inner, children)?;
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_inline_math(children))
        })
    }

    #[wasm_bindgen(js_name = createCommand)]
    pub fn create_command(
        &self,
        name: &str,
        args: Option<JsValue>,
        mode: Option<String>,
    ) -> Result<Node, JsValue> {
        let args = js_args(&self.inner, args)?;
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_command(name, args))
        })
    }

    #[wasm_bindgen(js_name = createDeclarative)]
    pub fn create_declarative(
        &self,
        name: &str,
        args: Option<JsValue>,
        mode: Option<String>,
    ) -> Result<Node, JsValue> {
        let args = js_args(&self.inner, args)?;
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_declarative(name, args))
        })
    }

    #[wasm_bindgen(js_name = createScripted)]
    pub fn create_scripted(
        &self,
        base: JsValue,
        sub: JsValue,
        sup: JsValue,
        mode: Option<String>,
    ) -> Result<Node, JsValue> {
        let base = js_arg(&self.inner, base)?;
        let sub = js_optional_arg(&self.inner, sub)?;
        let sup = js_optional_arg(&self.inner, sup)?;
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_scripted(base, sub, sup))
        })
    }

    #[wasm_bindgen(js_name = createInfix)]
    pub fn create_infix(
        &self,
        name: &str,
        left: JsValue,
        right: JsValue,
        args: Option<JsValue>,
        mode: Option<String>,
    ) -> Result<Node, JsValue> {
        let left = js_arg(&self.inner, left)?;
        let right = js_arg(&self.inner, right)?;
        let args = js_args(&self.inner, args)?;
        self.construct(mode, |doc, mode| {
            construct!(doc, mode, create_infix(name, left, right, args))
        })
    }

    /// An array body becomes the children of the implicit body group.
    #[wasm_bindgen(js_name = createEnvironment)]
    pub fn create_environment(
        &self,
        name: &str,
        args: Option<JsValue>,
        body: JsValue,
        mode: Option<String>,
    ) -> Result<Node, JsValue> {
        let args = js_args(&self.inner, args)?;
        if js_sys::Array::is_array(&body) {
            let children = js_args(&self.inner, Some(body))?;
            self.construct(mode, |doc, mode| {
                construct!(
                    doc,
                    mode,
                    create_environment_with_children(name, args, children)
                )
            })
        } else {
            let body = js_arg(&self.inner, body)?;
            self.construct(mode, |doc, mode| {
                construct!(doc, mode, create_environment(name, args, body))
            })
        }
    }

    #[wasm_bindgen(js_name = parseFragment)]
    pub fn parse_fragment(&self, source: &str, mode: Option<String>) -> Result<Node, JsValue> {
        self.construct(mode, |doc, mode| doc.parse_fragment(source, mode))
    }

    #[wasm_bindgen(js_name = setEnvName)]
    pub fn set_env_name(&self, node: &Node, name: &str) -> Result<(), JsValue> {
        self.edit(&[node], |doc| doc.set_env_name(node.id, name))
    }

    #[wasm_bindgen(js_name = appendChild)]
    pub fn append_child(&self, parent: &Node, child: &Node) -> Result<(), JsValue> {
        self.edit(&[parent, child], |doc| {
            doc.append_child(parent.id, child.id)
        })
    }

    #[wasm_bindgen(js_name = insertBefore)]
    pub fn insert_before(&self, anchor: &Node, new: &Node) -> Result<(), JsValue> {
        self.edit(&[anchor, new], |doc| doc.insert_before(anchor.id, new.id))
    }

    #[wasm_bindgen(js_name = insertAfter)]
    pub fn insert_after(&self, anchor: &Node, new: &Node) -> Result<(), JsValue> {
        self.edit(&[anchor, new], |doc| doc.insert_after(anchor.id, new.id))
    }

    #[wasm_bindgen(js_name = insertChild)]
    pub fn insert_child(&self, parent: &Node, index: usize, child: &Node) -> Result<(), JsValue> {
        self.edit(&[parent, child], |doc| {
            doc.insert_child(parent.id, index, child.id)
        })
    }

    #[wasm_bindgen(js_name = replaceWith)]
    pub fn replace_with(&self, target: &Node, replacement: &Node) -> Result<(), JsValue> {
        self.edit(&[target, replacement], |doc| {
            doc.replace_with(target.id, replacement.id)
        })
    }

    pub fn wrap(&self, target: &Node, wrapper: &Node) -> Result<Node, JsValue> {
        self.edit_node(&[target, wrapper], |doc| doc.wrap(target.id, wrapper.id))
    }

    pub fn unwrap(&self, group: &Node) -> Result<js_sys::Array, JsValue> {
        let ids = self.edit(&[group], |doc| doc.unwrap(group.id))?;
        Ok(nodes_to_js_array(&self.inner, ids))
    }

    pub fn extract(&self, node: &Node) -> Result<Node, JsValue> {
        self.edit_node(&[node], |doc| doc.extract(node.id))
    }

    pub fn remove(&self, node: &Node) -> Result<(), JsValue> {
        self.edit(&[node], |doc| doc.remove(node.id))
    }

    pub fn clear(&self, container: &Node) -> Result<(), JsValue> {
        self.edit(&[container], |doc| doc.clear(container.id))
    }

    #[wasm_bindgen(js_name = setCommandName)]
    pub fn set_command_name(&self, node: &Node, name: &str) -> Result<(), JsValue> {
        self.edit(&[node], |doc| doc.set_command_name(node.id, name))
    }

    #[wasm_bindgen(js_name = setText)]
    pub fn set_text(&self, node: &Node, value: &str) -> Result<(), JsValue> {
        self.edit(&[node], |doc| doc.set_text(node.id, value))
    }

    #[wasm_bindgen(js_name = setChar)]
    pub fn set_char(&self, node: &Node, value: &str) -> Result<(), JsValue> {
        let ch = texform::bindings::parse_char(value).map_err(edit_error_to_js)?;
        self.edit(&[node], |doc| doc.set_char(node.id, ch))
    }

    #[wasm_bindgen(js_name = nodeAt)]
    pub fn node_at(&self, path: &str) -> Result<Node, JsValue> {
        let id = self
            .read(|document| document.node_at(path).map(|node| node.id()))?
            .map_err(edit_error_to_js)?;
        Ok(Node::from_parts(Rc::clone(&self.inner), id))
    }

    #[wasm_bindgen(js_name = cloneNode)]
    pub fn clone_node(&self, node: &Node) -> Result<Node, JsValue> {
        self.edit_node(&[node], |doc| doc.clone_node(node.id))
    }

    #[wasm_bindgen(js_name = importNode)]
    pub fn import_node(&self, node: &Node) -> Result<Node, JsValue> {
        if Rc::ptr_eq(&self.inner, &node.document) {
            return self.clone_node(node);
        }
        let source = borrow_document(&node.document)?;
        self.edit_node(&[], |doc| doc.import_node(&source, node.id))
    }

    #[wasm_bindgen(js_name = setSubscript)]
    pub fn set_subscript(&self, node: &Node, value: JsValue) -> Result<Node, JsValue> {
        self.ensure_same_document(node)?;
        let value = js_optional_arg(&self.inner, value)?;
        self.edit_node(&[node], |doc| doc.set_subscript(node.id, value))
    }

    #[wasm_bindgen(js_name = setSuperscript)]
    pub fn set_superscript(&self, node: &Node, value: JsValue) -> Result<Node, JsValue> {
        self.ensure_same_document(node)?;
        let value = js_optional_arg(&self.inner, value)?;
        self.edit_node(&[node], |doc| doc.set_superscript(node.id, value))
    }

    #[wasm_bindgen(js_name = setArgDelimiters)]
    pub fn set_arg_delimiters(
        &self,
        node: &Node,
        index: usize,
        open: &str,
        close: &str,
    ) -> Result<(), JsValue> {
        self.edit(&[node], |doc| {
            doc.set_arg_delimiters(node.id, index, open, close)
        })
    }

    #[wasm_bindgen(js_name = setDelimiters)]
    pub fn set_delimiters(&self, node: &Node, left: &str, right: &str) -> Result<(), JsValue> {
        self.edit(&[node], |doc| doc.set_delimiters(node.id, left, right))
    }

    #[wasm_bindgen(js_name = setPrimeCount)]
    pub fn set_prime_count(&self, node: &Node, count: usize) -> Result<(), JsValue> {
        self.edit(&[node], |doc| doc.set_prime_count(node.id, count))
    }

    #[wasm_bindgen(js_name = setArg)]
    pub fn set_arg(&self, node: &Node, index: usize, value: JsValue) -> Result<(), JsValue> {
        self.ensure_same_document(node)?;
        let value = js_arg(&self.inner, value)?;
        self.edit(&[node], |doc| doc.set_arg(node.id, index, value))
    }
}
