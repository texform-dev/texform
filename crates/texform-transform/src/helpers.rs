//! Shared crate-internal lookup and AST helper primitives.

use rustc_hash::FxHashMap;

use crate::ast::{Ast, Node, NodeId, NodeName, SymbolId, SymbolSet};

/// Dense builtin dispatch with a sparse fallback for runtime names.
#[derive(Clone, Debug)]
pub(crate) struct SymbolIndex<V> {
    symbols: SymbolSet,
    by_id: Vec<Option<std::num::NonZeroU16>>,
    entries: Vec<V>,
    custom: FxHashMap<&'static str, V>,
}

impl<V> SymbolIndex<V> {
    pub(crate) fn from_map(map: FxHashMap<&'static str, V>) -> Self {
        let mut symbols = SymbolSet::default();
        let mut by_id = vec![None; SymbolId::COUNT];
        let mut custom = FxHashMap::default();
        let mut entries = Vec::with_capacity(map.len());
        for (name, value) in map {
            if let Some(id) = SymbolId::lookup(name) {
                symbols.insert(id);
                entries.push(value);
                by_id[id.index()] = std::num::NonZeroU16::new(
                    u16::try_from(entries.len()).expect("builtin count fits u16"),
                );
            } else {
                custom.insert(name, value);
            }
        }
        Self {
            symbols,
            by_id,
            entries,
            custom,
        }
    }

    pub(crate) fn may_match(&self, ast: &Ast) -> bool {
        ast.may_contain_symbols(&self.symbols, !self.custom.is_empty())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.custom.is_empty()
    }

    #[inline]
    pub(crate) fn get(&self, name: &NodeName) -> Option<&V> {
        match name.symbol() {
            Some(id) => Some(&self.entries[usize::from(self.by_id[id.index()]?.get()) - 1]),
            None => self.custom.get(name.as_str()),
        }
    }
}

/// Returns the command or environment name a rewrite rule or contract check
/// can match on, or `None` for non-targetable node kinds.
#[inline]
pub(crate) fn node_target_name(node: &Node) -> Option<&NodeName> {
    match node {
        Node::Command { name, .. }
        | Node::Infix { name, .. }
        | Node::Declarative { name, .. }
        | Node::Environment { name, .. } => Some(name),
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
