//! Shared crate-internal lookup and AST helper primitives.

use rustc_hash::FxHashMap;

use crate::ast::{Ast, Node, NodeId};
use crate::knowledge::NameBloom;

/// Name-keyed lookup map fronted by a [`NameBloom`] filter to reject absent
/// names without hashing.
#[derive(Clone, Debug)]
pub(crate) struct BloomIndex<V> {
    bloom: NameBloom,
    map: FxHashMap<&'static str, V>,
}

impl<V> BloomIndex<V> {
    pub(crate) fn from_map(map: FxHashMap<&'static str, V>) -> Self {
        let mut bloom = NameBloom::new();
        for &name in map.keys() {
            bloom.insert(name);
        }
        Self { bloom, map }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    #[inline]
    pub(crate) fn get(&self, name: &str) -> Option<&V> {
        if !self.bloom.may_contain(name) {
            return None;
        }
        self.map.get(name)
    }

    #[inline]
    pub(crate) fn contains(&self, name: &str) -> bool {
        self.bloom.may_contain(name) && self.map.contains_key(name)
    }

    #[inline]
    pub(crate) fn keys(&self) -> impl Iterator<Item = &&'static str> {
        self.map.keys()
    }
}

/// Returns the command or environment name a rewrite rule or contract check
/// can match on, or `None` for non-targetable node kinds.
#[inline]
pub(crate) fn node_target_name(node: &Node) -> Option<&str> {
    match node {
        Node::Command { name, .. }
        | Node::Infix { name, .. }
        | Node::Declarative { name, .. }
        | Node::Environment { name, .. } => Some(name.as_str()),
        _ => None,
    }
}

/// Whether `node` is an unknown command or a scripted node whose base chain
/// resolves to an unknown command.
pub(crate) fn is_unknown_command(ast: &Ast, node: NodeId) -> bool {
    match ast.node(node) {
        Node::Command { known: false, .. } => true,
        Node::Scripted { base, .. } => is_unknown_command(ast, *base),
        _ => false,
    }
}
