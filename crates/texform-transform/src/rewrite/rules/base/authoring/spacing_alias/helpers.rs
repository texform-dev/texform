use crate::ast::{Ast, NodeId};

/// Consume one normalized ASCII separator after a text-mode source command.
pub(super) fn consume_following_text_separator(ast: &mut Ast, node_id: NodeId) {
    let Some(next_id) = ast.next_sibling(node_id) else {
        return;
    };
    let Some(text) = ast.text_mut(next_id) else {
        return;
    };
    if let Some(rest) = text.strip_prefix(' ') {
        *text = crate::ast::AstStr::from(rest);
    }
}
