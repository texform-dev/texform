//! Transform-ready mutable AST for tree editing.
//!
//! The parser still exposes [`texform_interface::syntax_node::SyntaxNode`] as the public parse
//! result. This module defines a separate arena-backed IR that keeps the same
//! semantics while supporting:
//!
//! - fast node kind checks
//! - bidirectional navigation through parent links
//! - safe structural edits without exposing raw mutable node access
//!
//! The AST owns all nodes in a dense generation-checked arena. Tree edits must go
//! through [`Ast`] methods so slots, parent links, and detached subtree tracking
//! stay consistent.
//!
//! # Detached Roots
//!
//! A node with no parent is valid only when it is either:
//!
//! - the main [`Ast::root`], or
//! - a tracked detached subtree root
//!
//! Detached roots let transforms stage or preserve subtrees without silently
//! creating invisible orphans in the arena.
//!
//! # Structural Invariants Only
//!
//! [`Ast`] validates tree ownership, parent links, detached roots, and slot
//! shape. It does not validate command signatures or argument semantics such as
//! whether an [`ArgumentKind`] matches a particular [`ArgumentValue`].

mod arena;
mod convert;
mod symbols;
mod types;
pub use symbols::{NodeName, SymbolId, SymbolSet};

use std::num::NonZeroU32;

use rustc_hash::FxHashSet;

use arena::{CompactParentLink, DETACHED_ROOT_FLAG};
use types::node_summary_flags;

pub(crate) use arena::NodeMap;
pub use arena::{Ast, CandidateKind};
pub use types::{
    Argument, ArgumentKind, ArgumentSlot, ArgumentValue, AstStr, ContentMode, Delimiter, GroupKind,
    Node, NodeId, NodeKind, ParentLink, Slot, ThinArgs, arg_slot_is_omitted,
};

impl Ast {
    /// Fast in-place splice of a direct group child `group_id` at `parent[index]`,
    /// replacing `group_id` with its own children and removing `group_id`.
    ///
    /// Returns the number of children that were spliced in (0, 1, or N).
    /// For singleton groups (the overwhelmingly common `{x}` case), this is O(1)
    /// with zero heap allocations and no sibling reindexing.
    pub fn splice_group_child(&mut self, parent: NodeId, index: usize, group_id: NodeId) -> usize {
        assert!(self.contains(parent), "Invalid parent NodeId");
        assert!(self.contains(group_id), "Invalid group NodeId");
        assert_eq!(
            self.parent(group_id),
            Some(ParentLink {
                parent,
                slot: Slot::GroupChild(index),
            }),
            "group_id must be attached at parent[index]"
        );
        match &self.slots[parent.index()].node {
            Node::Root { children, .. } | Node::Group { children, .. } => {
                assert_eq!(
                    children.get(index),
                    Some(&group_id),
                    "group child index must match parent link"
                );
            }
            _ => panic!("Parent is not a root/group node"),
        }

        let group_children = match &mut self.slots[group_id.index()].node {
            Node::Group { children, .. } => std::mem::take(children),
            _ => panic!("splice_group_child expects a Group node"),
        };
        let count = group_children.len();

        let parent_children = match &mut self.slots[parent.index()].node {
            Node::Root { children, .. } | Node::Group { children, .. } => children,
            _ => unreachable!("verified parent is root/group"),
        };
        match count {
            1 => {
                // O(1) singleton replacement: swap the single child into `parent[index]`
                // without shifting or reindexing any sibling.
                let only_child = group_children[0];
                parent_children[index] = only_child;
                self.parents[only_child.index()] =
                    Some(CompactParentLink::new(parent, Slot::GroupChild(index)));
            }
            0 => {
                parent_children.remove(index);
            }
            _ => {
                parent_children.splice(index..index + 1, group_children.iter().copied());
            }
        }

        self.recycle_child_vec(group_children);
        self.free_raw(group_id);
        if count != 1 {
            self.reindex_group_children(parent, index);
        }

        count
    }

    /// Fast in-place unwrap of a single-child group occupying a non-`GroupChild`
    /// content slot (`Argument`, `Script*`, `Infix*`), returning the promoted child.
    pub fn unwrap_single_child_slot(&mut self, group_id: NodeId) -> NodeId {
        let ParentLink { parent, slot } = self
            .parent(group_id)
            .expect("group must be attached to a parent");
        assert!(self.contains(parent), "Invalid parent NodeId");
        let only_child = match &self.slots[group_id.index()].node {
            Node::Group { children, .. } => {
                assert_eq!(
                    children.len(),
                    1,
                    "single-child slot unwrap requires one child"
                );
                children[0]
            }
            _ => panic!("unwrap_single_child_slot expects a Group node"),
        };
        self.assert_slot_shape(slot, only_child);
        let group_children = match &mut self.slots[group_id.index()].node {
            Node::Group { children, .. } => std::mem::take(children),
            _ => unreachable!("verified Group node"),
        };
        *self.node_mut(parent).child_mut(slot) = only_child;
        self.parents[only_child.index()] = Some(CompactParentLink::new(parent, slot));
        self.recycle_child_vec(group_children);
        self.free_raw(group_id);
        only_child
    }

    /// Whether `target` lies in the subtree rooted at `root`, inclusive.
    pub fn subtree_contains_node(&self, root: NodeId, target: NodeId) -> bool {
        self.subtree_contains(root, target)
    }

    /// Return every direct tree edge of `id` as `(child, slot)` pairs.
    ///
    /// Returned order matches the AST's direct traversal order. Only
    /// Content argument entries are exposed as argument edges.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    // See `contains`: keep the per-node edge list in the FlattenGroups walk.
    #[inline]
    pub fn edges(&self, id: NodeId) -> Vec<(NodeId, Slot)> {
        Self::node_edges(self.node(id))
    }

    /// Visit every direct tree edge of `id` as `(child, slot)` pairs in
    /// direct traversal order without allocating.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    #[inline]
    pub fn for_each_edge(&self, id: NodeId, f: impl FnMut(NodeId, Slot)) {
        Self::for_each_node_edge(self.node(id), f);
    }

    /// Append every direct tree edge of `id` as `(child, slot)` pairs into `out`
    /// in direct traversal order.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    #[inline]
    pub fn push_edges(&self, id: NodeId, out: &mut Vec<(NodeId, Slot)>) {
        self.for_each_edge(id, |child, slot| out.push((child, slot)));
    }

    /// Visit every direct child of `id` in direct traversal order without
    /// allocating.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    #[inline]
    pub fn for_each_child(&self, id: NodeId, mut f: impl FnMut(NodeId)) {
        self.for_each_edge(id, |child, _| f(child));
    }

    /// Visit every node reachable from `start` in depth-first preorder without
    /// per-node allocations.
    ///
    /// # Panics
    ///
    /// Panics if `start` is invalid.
    #[inline]
    pub fn visit_preorder(&self, start: NodeId, mut f: impl FnMut(NodeId)) {
        self.visit_preorder_impl(start, &mut f);
    }

    /// Visit nodes reachable from `start` in depth-first preorder without
    /// per-node allocations, stopping early on [`std::ops::ControlFlow::Break`].
    ///
    /// # Panics
    ///
    /// Panics if `start` is invalid.
    pub fn try_visit_preorder<B>(
        &self,
        start: NodeId,
        f: &mut impl FnMut(NodeId) -> std::ops::ControlFlow<B>,
    ) -> std::ops::ControlFlow<B> {
        f(start)?;
        match Self::try_for_each_node_edge(self.node(start), |child, _| {
            match self.try_visit_preorder(child, f) {
                std::ops::ControlFlow::Continue(()) => None,
                std::ops::ControlFlow::Break(value) => Some(value),
            }
        }) {
            Some(value) => std::ops::ControlFlow::Break(value),
            None => std::ops::ControlFlow::Continue(()),
        }
    }

    /// Deep-copy the subtree rooted at `id` and return the copied detached root.
    ///
    /// The cloned tree preserves node shape and scalar argument values, but every
    /// copied node receives a fresh [`NodeId`]. The returned root is detached, so
    /// callers can attach it with [`Ast::new_node`], [`Ast::replace_node`], or
    /// group insertion helpers. Copying the main root yields an implicit group.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    pub fn clone_subtree(&mut self, id: NodeId) -> NodeId {
        self.copy_subtree_impl(None, id, true)
    }

    /// Deep-copy the subtree of `source` rooted at `id` into this arena.
    ///
    /// The copy is a detached root; copying a main root yields an implicit group.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid in `source`.
    pub fn copy_subtree_from(&mut self, source: &Ast, id: NodeId) -> NodeId {
        self.copy_subtree_impl(Some(source), id, true)
    }

    /// Unified deep-copy for both self-cloning (`source = None`) and
    /// cross-arena copying (`source = Some(src)`), using pooled child/arg
    /// vectors and wiring freshly allocated children directly.
    fn copy_subtree_impl(&mut self, source: Option<&Ast>, id: NodeId, detached: bool) -> NodeId {
        let node = match source.unwrap_or(self).node(id) {
            Node::Char(ch) => return self.alloc_raw(Node::Char(*ch), detached),
            Node::Prime { count } => {
                return self.alloc_raw(Node::Prime { count: *count }, detached);
            }
            Node::ActiveSpace => return self.alloc_raw(Node::ActiveSpace, detached),
            Node::AlignmentTab => return self.alloc_raw(Node::AlignmentTab, detached),
            Node::Text(text) => {
                let text = text.clone();
                return self.alloc_raw(Node::Text(text), detached);
            }
            Node::Error { message, snippet } => {
                let node = Node::Error {
                    message: message.clone(),
                    snippet: snippet.clone(),
                };
                return self.alloc_raw(node, detached);
            }
            Node::Root { children, mode } => {
                let (len, mode) = (children.len(), *mode);
                let new_children = self.copy_children(source, id, len);
                Node::Group {
                    children: new_children,
                    mode,
                    kind: GroupKind::Implicit,
                }
            }
            Node::Group {
                children,
                kind,
                mode,
            } => {
                let (len, kind, mode) = (children.len(), kind.clone(), *mode);
                let new_children = self.copy_children(source, id, len);
                Node::Group {
                    children: new_children,
                    kind,
                    mode,
                }
            }
            Node::Scripted {
                base,
                subscript,
                superscript,
            } => {
                let (base, subscript, superscript) = (*base, *subscript, *superscript);
                Node::Scripted {
                    base: self.copy_subtree_impl(source, base, false),
                    subscript: subscript.map(|sub| self.copy_subtree_impl(source, sub, false)),
                    superscript: superscript.map(|sup| self.copy_subtree_impl(source, sup, false)),
                }
            }
            Node::Command { name, args, known } => {
                let (name, len, known) = (name.clone(), args.len(), *known);
                let new_args = self.copy_arg_slots(source, id, len, true);
                Node::Command {
                    name,
                    args: new_args,
                    known,
                }
            }
            Node::Declarative { name, args } => {
                let (name, len) = (name.clone(), args.len());
                let new_args = self.copy_arg_slots(source, id, len, true);
                Node::Declarative {
                    name,
                    args: new_args,
                }
            }
            Node::Environment {
                name,
                args,
                known,
                body,
            } => {
                let (name, len, known, body) = (name.clone(), args.len(), *known, *body);
                let new_args = self
                    .copy_arg_slots(source, id, len, false)
                    .into_boxed_slice();
                let new_body = self.copy_subtree_impl(source, body, false);
                Node::Environment {
                    name,
                    args: new_args,
                    known,
                    body: new_body,
                }
            }
            Node::Infix {
                name,
                args,
                left,
                right,
            } => {
                let (name, len, left, right) = (name.clone(), args.len(), *left, *right);
                let new_left = self.copy_subtree_impl(source, left, false);
                let new_args = ThinArgs::from_vec(self.copy_arg_slots(source, id, len, false));
                let new_right = self.copy_subtree_impl(source, right, false);
                Node::Infix {
                    name,
                    args: new_args,
                    left: new_left,
                    right: new_right,
                }
            }
        };
        let new_id = self.alloc_raw(node, detached);
        self.wire_children_parents(new_id);
        new_id
    }

    fn copy_children(&mut self, source: Option<&Ast>, parent: NodeId, len: usize) -> Vec<NodeId> {
        if len == 0 {
            return Vec::new();
        }
        let mut out = self.take_child_vec(len);
        for i in 0..len {
            let child = match source.unwrap_or(self).node(parent) {
                Node::Root { children, .. } | Node::Group { children, .. } => children[i],
                _ => unreachable!(),
            };
            out.push(self.copy_subtree_impl(source, child, false));
        }
        out
    }

    fn copy_arg_slots(
        &mut self,
        source: Option<&Ast>,
        parent: NodeId,
        len: usize,
        pooled: bool,
    ) -> Vec<ArgumentSlot> {
        if len == 0 {
            return Vec::new();
        }
        let mut out = if pooled {
            self.take_arg_vec(len)
        } else {
            Vec::with_capacity(len)
        };
        for i in 0..len {
            let slot = match source.unwrap_or(self).node(parent) {
                Node::Command { args, .. } | Node::Declarative { args, .. } => args[i].clone(),
                Node::Environment { args, .. } => args[i].clone(),
                Node::Infix { args, .. } => args[i].clone(),
                _ => unreachable!(),
            };
            out.push(slot.map(|mut arg| {
                match &mut arg.value {
                    ArgumentValue::MathContent(child)
                    | ArgumentValue::TextContent(child)
                    | ArgumentValue::OperatorNameContent(child) => {
                        *child = self.copy_subtree_impl(source, *child, false);
                    }
                    _ => {}
                }
                arg
            }));
        }
        out
    }

    /// Return the next sibling of `id` when it is attached as a group child.
    ///
    /// Nodes in non-`GroupChild` slots and invalid or removed IDs return
    /// `None`.
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        let parent_link = self.parent(id)?;
        let Slot::GroupChild(index) = parent_link.slot else {
            return None;
        };

        self.children(parent_link.parent).get(index + 1).copied()
    }

    /// Return the previous sibling of `id` when it is attached as a group child.
    ///
    /// Nodes in non-`GroupChild` slots and invalid or removed IDs return
    /// `None`.
    pub fn prev_sibling(&self, id: NodeId) -> Option<NodeId> {
        let parent_link = self.parent(id)?;
        let Slot::GroupChild(index) = parent_link.slot else {
            return None;
        };

        index
            .checked_sub(1)
            .and_then(|prev| self.children(parent_link.parent).get(prev).copied())
    }

    /// Depth-first search starting at `start`, returning the first matching node.
    ///
    /// # Panics
    ///
    /// Panics if `start` is invalid.
    pub fn find<F>(&self, start: NodeId, predicate: F) -> Option<NodeId>
    where
        F: Fn(&Node) -> bool,
    {
        self.find_impl(start, &predicate)
    }

    /// Collect all matching nodes reachable from `start` in depth-first order.
    ///
    /// The returned vector is a snapshot of `NodeId`s at collection time.
    /// Later mutations may delete or move those nodes, so callers should use
    /// [`Ast::contains`] and, when necessary, re-check parent / slot state
    /// before mutating.
    ///
    /// # Panics
    ///
    /// Panics if `start` is invalid.
    pub fn find_all<F>(&self, start: NodeId, predicate: F) -> Vec<NodeId>
    where
        F: Fn(&Node) -> bool,
    {
        let mut result = Vec::new();
        self.visit_preorder(start, |id| {
            if predicate(self.node(id)) {
                result.push(id);
            }
        });
        result
    }

    /// Insert a new detached node into the arena and return its [`NodeId`].
    ///
    /// If `node` references child IDs, those children must already exist as
    /// detached roots. They are adopted by the new node immediately.
    ///
    /// # Panics
    ///
    /// These panics indicate a caller-side structural invariant violation. The
    /// AST is not guaranteed to be reusable after such a panic.
    ///
    /// Panics if:
    ///
    /// - the same child is referenced more than once
    /// - a referenced child does not exist
    /// - a referenced child is not a detached root
    /// - adopting a child would introduce a cycle
    /// - an environment body is not a group
    pub fn new_node(&mut self, node: Node) -> NodeId {
        if matches!(node, Node::Root { .. }) {
            panic!("Cannot create detached root node");
        }

        // Fast path for leaf nodes and childless containers: zero edge checks
        // or allocations needed.
        if Self::has_no_direct_children(&node) {
            return self.alloc_raw(node, true);
        }

        Self::assert_unique_direct_children(&node);
        // Validate every direct child before mutating arena state so panics
        // leave invariants intact, without allocating a Vec for common small arities.
        Self::for_each_node_edge(&node, |child, slot| {
            self.assert_child_is_detached_root(child);
            self.assert_slot_shape(slot, child);
        });

        let id = self.alloc_raw(node, true);
        self.adopt_direct_children(id);
        id
    }

    /// Adopt every direct child of `id` into its slot without allocating for
    /// small arities (up to 8 direct edges).
    fn adopt_direct_children(&mut self, id: NodeId) {
        let mut stack_buf: [(NodeId, Slot); 8] = [(id, Slot::ScriptBase); 8];
        let mut stack_len = 0usize;
        let mut heap_buf: Vec<(NodeId, Slot)> = Vec::new();
        Self::for_each_node_edge(&self.slots[id.index()].node, |child, slot| {
            if stack_len < stack_buf.len() {
                stack_buf[stack_len] = (child, slot);
                stack_len += 1;
            } else {
                if heap_buf.is_empty() {
                    heap_buf.extend_from_slice(&stack_buf);
                }
                heap_buf.push((child, slot));
            }
        });
        let edges: &[(NodeId, Slot)] = if heap_buf.is_empty() {
            &stack_buf[..stack_len]
        } else {
            &heap_buf
        };
        for &(child, slot) in edges {
            self.adopt_child(id, child, slot);
        }
    }

    /// Append `child` to the end of a root/group child list.
    ///
    /// `child` must currently be a detached root.
    ///
    /// # Panics
    ///
    /// Panics if:
    ///
    /// - `parent` is not a root/group node
    /// - `child` is invalid
    /// - `child` is already attached
    /// - `child` is not tracked as a detached root
    /// - attaching `child` would introduce a cycle
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) {
        self.assert_child_is_detached_root(child);
        self.assert_no_cycle(child, parent);

        let index = match self.node_mut(parent) {
            Node::Root { children, .. } | Node::Group { children, .. } => {
                let index = children.len();
                children.push(child);
                index
            }
            _ => panic!("Parent is not a root/group node"),
        };

        self.adopt_child(parent, child, Slot::GroupChild(index));
    }

    /// Insert `child` at `index` within a root/group child list.
    ///
    /// `child` must currently be a detached root.
    ///
    /// # Panics
    ///
    /// Panics if:
    ///
    /// - `parent` is not a root/group node
    /// - `index` is out of bounds for `Vec::insert`
    /// - `child` is invalid
    /// - `child` is already attached
    /// - `child` is not tracked as a detached root
    /// - attaching `child` would introduce a cycle
    pub fn insert_child(&mut self, parent: NodeId, index: usize, child: NodeId) {
        self.assert_child_is_detached_root(child);
        self.assert_no_cycle(child, parent);

        match self.node_mut(parent) {
            Node::Root { children, .. } | Node::Group { children, .. } => {
                children.insert(index, child);
            }
            _ => panic!("Parent is not a root/group node"),
        }

        self.clear_detached_root(child);
        self.reindex_group_children(parent, index);
    }

    /// Detach `id` from its parent and return the same node ID.
    ///
    /// This version only supports detaching nodes that occupy [`Slot::GroupChild`].
    /// Detached nodes remain in the arena and become detached roots until they
    /// are reattached or explicitly removed with [`Ast::remove_detached`].
    ///
    /// # Panics
    ///
    /// Panics if:
    ///
    /// - `id` is the main root
    /// - `id` is already detached
    /// - `id` is attached through a non-`GroupChild` slot
    pub fn detach(&mut self, id: NodeId) -> NodeId {
        if id == self.root {
            panic!("Cannot detach root node");
        }

        let parent_link = self
            .parent(id)
            .unwrap_or_else(|| panic!("Cannot detach node without a parent"));
        let Slot::GroupChild(index) = parent_link.slot else {
            panic!("Can only detach GroupChild nodes");
        };

        match self.node_mut(parent_link.parent) {
            Node::Root { children, .. } | Node::Group { children, .. } => {
                assert_eq!(
                    children.get(index).copied(),
                    Some(id),
                    "Group child index must match detached node"
                );
                children.remove(index);
            }
            _ => panic!("Parent is not a root/group node"),
        }

        self.release_child_as_detached_root(id);
        self.reindex_group_children(parent_link.parent, index);
        id
    }

    /// Replace all direct children of a root/group node.
    ///
    /// New children may be detached roots or existing direct children of the
    /// same parent. Removed children are preserved as detached roots.
    pub fn replace_children(&mut self, parent: NodeId, children: Vec<NodeId>) -> Vec<NodeId> {
        if !matches!(self.node(parent), Node::Root { .. } | Node::Group { .. }) {
            panic!("Parent is not a root/group node");
        }

        Self::assert_unique_node_ids(children.len(), |check| {
            for &child in &children {
                check(child);
            }
        });

        for &child in &children {
            assert!(self.contains(child), "Invalid child NodeId");
            assert!(child != self.root, "Cannot attach the AST root as a child");

            match self.parents[child.index()].map(CompactParentLink::unpack) {
                Some(ParentLink {
                    parent: current_parent,
                    slot: Slot::GroupChild(_),
                }) if current_parent == parent => {
                    // Existing direct child of `parent`: cannot create a cycle.
                }
                Some(_) => {
                    panic!("Can only reuse direct children of the replaced parent");
                }
                None => {
                    self.assert_child_is_detached_root(child);
                    self.assert_no_cycle(child, parent);
                }
            }
        }

        let old_children = match self.node_mut(parent) {
            Node::Root {
                children: slot_children,
                ..
            }
            | Node::Group {
                children: slot_children,
                ..
            } => std::mem::replace(slot_children, children),
            _ => unreachable!("verified parent is root/group"),
        };

        for &child in &old_children {
            self.release_child_as_detached_root(child);
        }

        // Adopt all new children directly from the installed slice (zero clone).
        let slots = &mut self.slots;
        let parents = &mut self.parents;
        let detached_count = &mut self.detached_count;
        let new_len = match &slots[parent.index()].node {
            Node::Root { children, .. } | Node::Group { children, .. } => children.len(),
            _ => unreachable!(),
        };
        for index in 0..new_len {
            let child = match &slots[parent.index()].node {
                Node::Root { children, .. } | Node::Group { children, .. } => children[index],
                _ => unreachable!(),
            };
            let child_idx = child.index();
            if slots[child_idx].is_detached_root() {
                slots[child_idx].meta &= !DETACHED_ROOT_FLAG;
                *detached_count -= 1;
            }
            parents[child_idx] = Some(CompactParentLink::new(parent, Slot::GroupChild(index)));
        }

        if old_children.is_empty() {
            return Vec::new();
        }
        let mut removed = Vec::new();
        for child in old_children {
            if self.slots[child.index()].is_detached_root() {
                removed.push(child);
            }
        }
        removed
    }

    /// Detach a contiguous range of direct children from a root/group node.
    ///
    /// # Panics
    ///
    /// Panics if `parent` is not a root/group node or `range` is out of bounds
    /// for `Vec::drain`.
    pub fn detach_children_range(
        &mut self,
        parent: NodeId,
        range: std::ops::Range<usize>,
    ) -> Vec<NodeId> {
        let removed = match self.node_mut(parent) {
            Node::Root { children, .. } | Node::Group { children, .. } => {
                children.drain(range.clone()).collect::<Vec<_>>()
            }
            _ => panic!("Parent is not a root/group node"),
        };

        for child in &removed {
            self.release_child_as_detached_root(*child);
        }
        self.reindex_group_children(parent, range.start);
        removed
    }

    /// Replace the child occupying `old`'s slot, in any slot kind.
    ///
    /// The replacement must be a detached root. The old child becomes detached.
    pub fn replace_content_child(&mut self, old: NodeId, replacement: NodeId) {
        if old == self.root {
            panic!("Cannot replace root node");
        }
        let ParentLink { parent, slot } = self
            .parent(old)
            .unwrap_or_else(|| panic!("Cannot replace node without a parent"));
        self.assert_child_is_detached_root(replacement);
        self.assert_no_cycle(replacement, parent);
        self.assert_slot_shape(slot, replacement);

        let child = self.node_mut(parent).child_mut(slot);
        assert_eq!(*child, old, "Slot child must match old node");
        *child = replacement;

        self.release_child_as_detached_root(old);
        self.adopt_child(parent, replacement, slot);
    }

    /// Put `wrap(id)` in `id`'s position, with `id` as a child of the wrapper.
    ///
    /// `id` may occupy any slot or be a detached root. The wrapper may also
    /// adopt other detached roots.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`Ast::new_node`], if `id` is invalid or
    /// the main root, if the wrapper does not adopt `id` as a direct child, if
    /// attaching the wrapper would introduce a cycle, or if the wrapper cannot
    /// occupy `id`'s slot.
    pub fn wrap_node(&mut self, id: NodeId, wrap: impl FnOnce(NodeId) -> Node) -> NodeId {
        assert!(id != self.root, "Cannot wrap root node");
        assert!(self.contains(id), "Invalid NodeId");
        let link = self.parent(id);
        if link.is_none() {
            assert!(
                self.is_detached_root(id),
                "Can only wrap attached nodes or detached roots"
            );
        }

        let wrapper_node = wrap(id);
        if matches!(wrapper_node, Node::Root { .. }) {
            panic!("Cannot create detached root node");
        }
        if let Some(ParentLink { slot, .. }) = link
            && matches!(slot, Slot::EnvBody)
        {
            assert!(
                matches!(wrapper_node, Node::Group { .. }),
                "Environment body must be a Group node"
            );
        }

        Self::assert_unique_direct_children(&wrapper_node);
        let mut wraps_id = false;
        Self::for_each_node_edge(&wrapper_node, |child, slot| {
            if child == id {
                wraps_id = true;
                self.assert_slot_shape(slot, child);
            } else {
                self.assert_child_is_detached_root(child);
                self.assert_slot_shape(slot, child);
                if let Some(ParentLink { parent, .. }) = link {
                    self.assert_no_cycle(child, parent);
                }
            }
        });
        assert!(wraps_id, "Wrapper node must adopt the wrapped node");

        if link.is_some() {
            self.release_child_as_detached_root(id);
        }
        let wrapper = self.new_node(wrapper_node);
        if let Some(ParentLink { parent, slot }) = link {
            *self.node_mut(parent).child_mut(slot) = wrapper;
            self.adopt_child(parent, wrapper, slot);
        }
        wrapper
    }

    /// Put `child`, a direct child of `id`, in `id`'s position and remove `id`
    /// with its other subtrees.
    ///
    /// # Panics
    ///
    /// Panics if `child` is not a direct child of `id`, or if `child` cannot
    /// occupy `id`'s slot.
    pub fn replace_with_child(&mut self, id: NodeId, child: NodeId) {
        assert!(id != self.root, "Cannot replace root node");
        assert_eq!(
            self.parent_id(child),
            Some(id),
            "Replacement must be a direct child"
        );
        let link = self.parent(id);
        if let Some(ParentLink { slot, .. }) = link {
            self.assert_slot_shape(slot, child);
        }
        let node = self.free_raw(id).expect("Invalid NodeId");
        Self::for_each_node_edge(&node, |other, _| {
            self.release_child_as_detached_root(other);
            if other != child {
                self.remove_detached(other);
            }
        });
        if let Some(ParentLink { parent, slot }) = link {
            *self.node_mut(parent).child_mut(slot) = child;
            self.adopt_child(parent, child, slot);
        }
    }

    /// Remove an attached node and its entire subtree from the arena.
    ///
    /// This is implemented as [`Ast::detach`] followed by
    /// [`Ast::remove_detached`].
    ///
    /// # Panics
    ///
    /// Panics under the same conditions as [`Ast::detach`] or
    /// [`Ast::remove_detached`].
    pub fn remove_node(&mut self, id: NodeId) {
        let detached = self.detach(id);
        let removed = self.remove_detached(detached);
        self.recycle_discarded_node(removed);
    }

    /// Replace the node data stored at `id` while preserving the same [`NodeId`].
    ///
    /// The new node may:
    ///
    /// - reuse direct children already owned by `id`
    /// - adopt detached roots
    ///
    /// Direct children removed by the replacement are not deleted. They become
    /// detached roots so transforms can keep or inspect them explicitly.
    ///
    /// # Panics
    ///
    /// These panics indicate a caller-side structural invariant violation. The
    /// AST is not guaranteed to be reusable after such a panic.
    ///
    /// Panics if:
    ///
    /// - `id` is the main root or invalid
    /// - the new node references the same child more than once
    /// - the new node is a root variant
    /// - a reused child is not a direct child of `id`
    /// - a newly introduced child is not a detached root
    /// - adopting a child would introduce a cycle
    /// - an environment body is not a group (either an outgoing `EnvBody` child
    ///   or `id`'s incoming `EnvBody` slot)
    pub fn replace_node(&mut self, id: NodeId, new_node: Node) -> Node {
        if id == self.root {
            panic!("Cannot replace root node");
        }
        if !self.contains(id) {
            panic!("Invalid NodeId");
        }
        if matches!(new_node, Node::Root { .. }) {
            panic!("Cannot replace node with root variant");
        }
        if let Some(link) = self.parent(id)
            && matches!(link.slot, Slot::EnvBody)
        {
            assert!(
                matches!(new_node, Node::Group { .. }),
                "Environment body must be a Group node"
            );
        }

        Self::assert_unique_direct_children(&new_node);

        // Validate every edge of `new_node` against current ownership without
        // allocating HashSets.
        Self::for_each_node_edge(&new_node, |child, slot| {
            self.assert_slot_shape(slot, child);
            match self.parent(child) {
                Some(link) if link.parent == id => {}
                Some(_) => panic!("Can only reuse direct children of the replaced node"),
                None => {
                    self.assert_child_is_detached_root(child);
                    self.assert_no_cycle(child, id);
                }
            }
        });

        self.record_node(id.index(), &new_node);
        let was_detached = self.slots[id.index()].is_detached_root();
        let old_node = std::mem::replace(&mut self.slots[id.index()].node, new_node);

        // Release all old direct children as detached roots, then re-adopt the
        // new direct children. Any old child not reused stays a detached root.
        Self::for_each_node_edge(&old_node, |child, _| {
            self.release_child_as_detached_root(child);
        });

        self.adopt_direct_children(id);

        if was_detached {
            self.mark_detached_root(id);
        } else {
            self.clear_detached_root(id);
        }

        old_node
    }

    /// Appends cloned math content into `out`, flattening implicit math groups.
    ///
    /// Parser-created content arguments often wrap multiple items in an
    /// implicit math group. Flattening that wrapper lets transforms compose
    /// output such as `\partial f` without introducing extra braces around `f`.
    pub fn append_cloned_math_content(&mut self, out: &mut Vec<NodeId>, source: NodeId) {
        match self.node(source) {
            Node::Group {
                children,
                kind: GroupKind::Implicit,
                mode: ContentMode::Math,
            } => {
                let children = children.clone();
                out.extend(children.into_iter().map(|child| self.clone_subtree(child)));
            }
            _ => out.push(self.clone_subtree(source)),
        }
    }

    /// Creates an implicit math group containing `children`.
    pub fn implicit_math_group(&mut self, children: Vec<NodeId>) -> NodeId {
        self.new_node(Node::Group {
            children,
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        })
    }

    /// Creates a scripted node with only a superscript.
    pub fn superscript(&mut self, base: NodeId, superscript: NodeId) -> NodeId {
        self.new_node(Node::Scripted {
            base,
            subscript: None,
            superscript: Some(superscript),
        })
    }

    /// Replaces `id` and removes any old child subtrees detached by the replacement.
    pub fn replace_node_drop_detached_children(&mut self, id: NodeId, replacement: Node) {
        let old_children: Vec<NodeId> =
            self.edges(id).into_iter().map(|(child, _)| child).collect();
        self.replace_node(id, replacement);
        for child in old_children {
            if self.parent(child).is_none() {
                self.remove_detached(child);
            }
        }
    }

    /// Replaces a node with a math-mode sequence.
    ///
    /// Every node in `before`, `replacement`, and `after` must be a unique
    /// detached root. If `id` is a group child, `before` and `after` are
    /// inserted as real siblings around the replacement payload, and
    /// `replacement` is consumed into `id`. In single-child slots, the sequence
    /// is wrapped in an implicit math group because those slots cannot hold
    /// siblings.
    pub fn replace_with_math_sequence(
        &mut self,
        id: NodeId,
        before: Vec<NodeId>,
        replacement: NodeId,
        after: Vec<NodeId>,
    ) {
        assert!(id != self.root, "Cannot replace root node");
        assert!(self.contains(id), "Invalid NodeId");
        self.assert_detached_root_sequence(
            before
                .iter()
                .copied()
                .chain(std::iter::once(replacement))
                .chain(after.iter().copied()),
        );

        match self.parent(id).map(|link| link.slot) {
            Some(Slot::GroupChild(index)) => {
                let parent = self
                    .parent_id(id)
                    .expect("group child should have a parent");
                for node in before
                    .iter()
                    .copied()
                    .chain(std::iter::once(replacement))
                    .chain(after.iter().copied())
                {
                    self.assert_no_cycle(node, parent);
                }
                let before_len = before.len();
                let replacement_node = self.take_detached_root_node(replacement);

                self.replace_node_drop_detached_children(id, replacement_node);
                for (offset, child) in before.into_iter().enumerate() {
                    self.insert_child(parent, index + offset, child);
                }
                for (offset, child) in after.into_iter().enumerate() {
                    self.insert_child(parent, index + before_len + 1 + offset, child);
                }
            }
            _ => {
                let mut children = before;
                children.push(replacement);
                children.extend(after);
                self.replace_node_drop_detached_children(
                    id,
                    Node::Group {
                        children,
                        kind: GroupKind::Implicit,
                        mode: ContentMode::Math,
                    },
                );
            }
        }
    }

    /// Replaces a node with a math-mode sequence, moving scripts from a
    /// parent [`Node::Scripted`] onto the final emitted node when `id` is the
    /// scripted base.
    ///
    /// Every node in `before`, `first`, and `after` must be a unique detached
    /// root.
    pub fn replace_with_math_sequence_preserving_scripts(
        &mut self,
        id: NodeId,
        before: Vec<NodeId>,
        first: NodeId,
        mut after: Vec<NodeId>,
    ) {
        self.assert_detached_root_sequence(
            before
                .iter()
                .copied()
                .chain(std::iter::once(first))
                .chain(after.iter().copied()),
        );

        if self.slot(id) != Some(Slot::ScriptBase) {
            self.replace_with_math_sequence(id, before, first, after);
            return;
        }

        let Some(parent) = self.parent_id(id) else {
            self.replace_with_math_sequence(id, before, first, after);
            return;
        };
        let Node::Scripted {
            subscript,
            superscript,
            ..
        } = self.node(parent)
        else {
            self.replace_with_math_sequence(id, before, first, after);
            return;
        };
        let subscript = *subscript;
        let superscript = *superscript;
        let subscript = subscript.map(|node_id| self.clone_subtree(node_id));
        let superscript = superscript.map(|node_id| self.clone_subtree(node_id));

        // Fixed fences carry scripts on the closing token, which is the final
        // node of these replacement sequences.
        let last = after.pop().unwrap_or(first);
        let scripted_last = self.new_node(Node::Scripted {
            base: last,
            subscript,
            superscript,
        });
        if after.is_empty() && last == first {
            self.replace_with_math_sequence(parent, before, scripted_last, after);
        } else {
            after.push(scripted_last);
            self.replace_with_math_sequence(parent, before, first, after);
        }
    }

    /// Destroy a detached subtree and return the removed root node value.
    ///
    /// The subtree must already be detached from the main tree. All descendants
    /// are removed from the arena as well.
    ///
    /// # Panics
    ///
    /// Panics if:
    ///
    /// - `id` is the main root or invalid
    /// - `id` is still attached
    /// - `id` is not tracked as a detached root
    pub fn remove_detached(&mut self, id: NodeId) -> Node {
        if id == self.root {
            panic!("Cannot remove root node");
        }
        if !self.contains(id) {
            panic!("Invalid NodeId");
        }
        if self.parents[id.index()].is_some() {
            panic!("Can only remove detached roots");
        }
        if !self.slots[id.index()].is_detached_root() {
            panic!("Node is not a detached root");
        }

        // Fast path for leaf nodes and empty containers: avoid allocating a Vec.
        if Self::has_no_direct_children(&self.slots[id.index()].node) {
            return self.free_raw(id).expect("Detached root must exist");
        }

        let mut postorder = self.take_child_vec(8);
        self.collect_postorder(id, &mut postorder);

        for node_id in postorder
            .iter()
            .copied()
            .take(postorder.len().saturating_sub(1))
        {
            if let Some(removed) = self.free_raw(node_id) {
                self.recycle_discarded_node(removed);
            }
        }
        self.recycle_child_vec(postorder);

        self.free_raw(id).expect("Detached root must exist")
    }

    /// Assert all structural invariants of the AST.
    ///
    /// Checked conditions include:
    ///
    /// - the main root exists and has no parent
    /// - every parent link corresponds to a real direct edge
    /// - every node is reachable from either the root or a detached root
    /// - every parentless non-root node is tracked in detached roots
    /// - environment bodies are always groups
    ///
    /// This method is intended for tests and debug-time validation.
    ///
    /// # Panics
    ///
    /// Panics with a descriptive message when any invariant is violated.
    pub fn assert_invariants(&self) {
        assert!(self.contains(self.root), "Root node must exist");
        assert!(
            matches!(self.node(self.root), Node::Root { .. }),
            "ast.root() must be Node::Root"
        );
        assert!(
            self.parent(self.root).is_none(),
            "Root node must not have a parent"
        );
        assert!(
            !self.is_detached_root(self.root),
            "Root node cannot be a detached root"
        );

        let mut occupied_count = 0usize;
        let mut detached_roots_list = Vec::new();
        for (idx, slot) in self.slots.iter().enumerate() {
            if !slot.is_occupied() {
                assert!(
                    self.parents[idx].is_none(),
                    "Vacant slot must not retain a parent link"
                );
                continue;
            }
            occupied_count += 1;
            let id = NodeId {
                index: idx as u32,
                version: slot.version,
            };
            if matches!(slot.node, Node::Root { .. }) {
                assert_eq!(id, self.root, "Only ast.root() may be Node::Root");
            }
            self.assert_slot_summary(idx, &slot.node);
            let required_flags = node_summary_flags(&slot.node);
            assert_eq!(
                self.summary_flags & required_flags,
                required_flags,
                "summary_flags missing bits for live node {id:?}"
            );
            if slot.is_detached_root() {
                detached_roots_list.push(id);
            }
            if let Some(raw_link) = self.parents[idx] {
                let link = raw_link.unpack();
                assert!(
                    self.contains(link.parent),
                    "Parent map points to non-existent parent"
                );
                let has_edge = self
                    .edges(link.parent)
                    .into_iter()
                    .any(|(child, s)| child == id && s == link.slot);
                assert!(has_edge, "Parent link must match a direct edge");
            }
        }
        assert_eq!(occupied_count, self.live_count, "live_count mismatch");
        assert_eq!(
            detached_roots_list.len(),
            self.detached_count,
            "detached_count mismatch"
        );

        let mut visited = FxHashSet::default();
        self.assert_subtree(self.root, None, &mut visited);

        for detached_root in &detached_roots_list {
            assert!(*detached_root != self.root, "Root cannot be detached");
            assert!(self.contains(*detached_root), "Detached root must exist");
            assert!(
                self.parent(*detached_root).is_none(),
                "Detached root must not have a parent"
            );
            self.assert_subtree(*detached_root, None, &mut visited);
        }

        for (idx, slot) in self.slots.iter().enumerate() {
            if !slot.is_occupied() {
                continue;
            }
            let id = NodeId {
                index: idx as u32,
                version: slot.version,
            };
            assert!(visited.contains(&id), "Node is orphaned or unreachable");
            if id != self.root && self.parent(id).is_none() {
                assert!(
                    self.is_detached_root(id),
                    "Rootless nodes must be tracked as detached roots"
                );
            }
        }
    }

    #[inline]
    fn has_no_direct_children(node: &Node) -> bool {
        match node {
            Node::Prime { .. }
            | Node::Text(_)
            | Node::Char(_)
            | Node::ActiveSpace
            | Node::AlignmentTab
            | Node::Error { .. } => true,
            Node::Root { children, .. } | Node::Group { children, .. } => children.is_empty(),
            Node::Command { args, .. } | Node::Declarative { args, .. } => args.is_empty(),
            Node::Infix { .. } | Node::Environment { .. } | Node::Scripted { .. } => false,
        }
    }

    #[inline]
    fn assert_child_is_detached_root(&self, child: NodeId) {
        assert!(self.contains(child), "Invalid child NodeId");
        assert!(child != self.root, "Cannot attach the AST root as a child");
        assert!(
            self.parents[child.index()].is_none(),
            "Cannot attach child that already has a parent"
        );
        assert!(
            self.slots[child.index()].is_detached_root(),
            "Can only attach detached roots"
        );
    }

    fn assert_no_cycle(&self, child: NodeId, new_parent: NodeId) {
        let mut current = Some(new_parent);
        while let Some(id) = current {
            assert_ne!(id, child, "Cannot create an ancestor cycle");
            current = self.parent_id(id);
        }
    }

    #[inline]
    fn assert_slot_shape(&self, slot: Slot, child: NodeId) {
        if matches!(slot, Slot::EnvBody) {
            assert!(
                matches!(self.node(child), Node::Group { .. }),
                "Environment body must be a Group node"
            );
        }
    }

    fn assert_detached_root_sequence(&self, nodes: impl IntoIterator<Item = NodeId>) {
        let mut seen = FxHashSet::default();
        for node in nodes {
            assert!(
                seen.insert(node),
                "Node cannot appear in a replacement sequence twice"
            );
            self.assert_child_is_detached_root(node);
        }
    }

    fn take_detached_root_node(&mut self, id: NodeId) -> Node {
        if id == self.root {
            panic!("Cannot consume root node as detached replacement");
        }
        if !self.contains(id) {
            panic!("Invalid NodeId");
        }
        if self.parents[id.index()].is_some() {
            panic!("Can only consume detached roots");
        }
        if !self.slots[id.index()].is_detached_root() {
            panic!("Node is not a detached root");
        }

        let node = self.free_raw(id).expect("Detached root must exist");
        Self::for_each_node_edge(&node, |child, _| {
            let link = self.parents[child.index()]
                .take()
                .expect("Detached root child should have a parent link");
            assert_eq!(
                link.parent, id,
                "Detached replacement child must point at the consumed root"
            );
            self.mark_detached_root(child);
        });
        node
    }

    fn visit_preorder_impl(&self, id: NodeId, f: &mut impl FnMut(NodeId)) {
        f(id);
        self.for_each_child(id, |child| self.visit_preorder_impl(child, f));
    }

    fn collect_postorder(&self, id: NodeId, out: &mut Vec<NodeId>) {
        self.for_each_child(id, |child| self.collect_postorder(child, out));
        out.push(id);
    }

    fn assert_subtree(
        &self,
        id: NodeId,
        expected_parent: Option<ParentLink>,
        visited: &mut FxHashSet<NodeId>,
    ) {
        if let Node::Prime { count } = self.node(id) {
            assert!(*count > 0, "Prime count must be greater than zero");
        }

        assert!(visited.insert(id), "Node is reachable from multiple roots");
        assert_eq!(
            self.parent(id),
            expected_parent,
            "Parent link must match traversal path"
        );

        for (child, slot) in self.edges(id) {
            assert!(self.contains(child), "Direct edge points to invalid child");
            self.assert_slot_shape(slot, child);
            self.assert_subtree(child, Some(ParentLink { parent: id, slot }), visited);
        }
    }

    fn subtree_contains(&self, root: NodeId, target: NodeId) -> bool {
        if root == target {
            return true;
        }

        Self::try_for_each_node_edge(self.node(root), |child, _| {
            self.subtree_contains(child, target).then_some(())
        })
        .is_some()
    }

    fn find_impl(&self, start: NodeId, predicate: &dyn Fn(&Node) -> bool) -> Option<NodeId> {
        if predicate(self.node(start)) {
            return Some(start);
        }

        Self::try_for_each_node_edge(self.node(start), |child, _| {
            self.find_impl(child, predicate)
        })
    }

    fn assert_unique_node_ids(hint: usize, visit: impl FnOnce(&mut dyn FnMut(NodeId))) {
        let mut stack_buf: [NodeId; 8] = [NodeId {
            index: 0,
            version: NonZeroU32::MIN,
        }; 8];
        let mut stack_len = 0usize;
        let mut overflow: Option<FxHashSet<NodeId>> = None;

        visit(&mut |child| {
            if let Some(set) = overflow.as_mut() {
                assert!(
                    set.insert(child),
                    "Node cannot reference the same child twice"
                );
            } else if stack_len < stack_buf.len() {
                for &existing in &stack_buf[..stack_len] {
                    assert!(
                        existing != child,
                        "Node cannot reference the same child twice"
                    );
                }
                stack_buf[stack_len] = child;
                stack_len += 1;
            } else {
                let mut set = FxHashSet::with_capacity_and_hasher(
                    hint.max(stack_buf.len() + 1),
                    Default::default(),
                );
                for &existing in &stack_buf {
                    set.insert(existing);
                }
                assert!(
                    set.insert(child),
                    "Node cannot reference the same child twice"
                );
                overflow = Some(set);
            }
        });
    }

    fn assert_unique_direct_children(node: &Node) {
        let hint = match node {
            Node::Root { children, .. } | Node::Group { children, .. } => children.len(),
            _ => 0,
        };
        Self::assert_unique_node_ids(hint, |check| {
            Self::for_each_node_edge(node, |child, _| check(child));
        });
    }

    pub(crate) fn node_edges(node: &Node) -> Vec<(NodeId, Slot)> {
        let mut edges = Vec::new();
        Self::for_each_node_edge(node, |child, slot| edges.push((child, slot)));
        edges
    }

    #[doc(hidden)]
    #[inline]
    pub fn for_each_node_edge(node: &Node, mut f: impl FnMut(NodeId, Slot)) {
        let _ = Self::try_for_each_node_edge::<std::convert::Infallible>(node, |child, slot| {
            f(child, slot);
            None
        });
    }

    // This function is the single source of truth for direct traversal
    // order. Public `edges()`, `for_each_edge()`, and internal mutation helpers
    // all rely on it so read and write paths stay aligned.
    #[inline]
    fn try_for_each_node_edge<R>(
        node: &Node,
        mut f: impl FnMut(NodeId, Slot) -> Option<R>,
    ) -> Option<R> {
        match node {
            Node::Root { children, .. } | Node::Group { children, .. } => {
                for (index, &child) in children.iter().enumerate() {
                    if let Some(res) = f(child, Slot::GroupChild(index)) {
                        return Some(res);
                    }
                }
            }
            Node::Command { args, .. } | Node::Declarative { args, .. } => {
                return Self::try_for_each_argument_edge(args, &mut f);
            }
            Node::Infix {
                args, left, right, ..
            } => {
                if let Some(res) = f(*left, Slot::InfixLeft) {
                    return Some(res);
                }
                if let Some(res) = Self::try_for_each_argument_edge(args, &mut f) {
                    return Some(res);
                }
                return f(*right, Slot::InfixRight);
            }
            Node::Environment { args, body, .. } => {
                if let Some(res) = Self::try_for_each_argument_edge(args, &mut f) {
                    return Some(res);
                }
                return f(*body, Slot::EnvBody);
            }
            Node::Scripted {
                base,
                subscript,
                superscript,
            } => {
                if let Some(res) = f(*base, Slot::ScriptBase) {
                    return Some(res);
                }
                if let Some(subscript) = subscript
                    && let Some(res) = f(*subscript, Slot::ScriptSub)
                {
                    return Some(res);
                }
                if let Some(superscript) = superscript {
                    return f(*superscript, Slot::ScriptSup);
                }
            }
            Node::Prime { .. }
            | Node::Text(_)
            | Node::Char(_)
            | Node::ActiveSpace
            | Node::AlignmentTab
            | Node::Error { .. } => {}
        }

        None
    }

    #[inline]
    fn try_for_each_argument_edge<R>(
        args: &[ArgumentSlot],
        f: &mut impl FnMut(NodeId, Slot) -> Option<R>,
    ) -> Option<R> {
        for (index, slot) in args.iter().enumerate() {
            let Some(argument) = slot else {
                continue;
            };
            // Only content arguments participate in tree traversal. Scalar
            // values still live on the node, but they do not become AST edges.
            match &argument.value {
                ArgumentValue::MathContent(child)
                | ArgumentValue::TextContent(child)
                | ArgumentValue::OperatorNameContent(child) => {
                    if let Some(res) = f(*child, Slot::Argument(index)) {
                        return Some(res);
                    }
                }
                _ => {}
            }
        }
        None
    }
}

impl Default for Ast {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Argument, ArgumentKind, ArgumentValue, Ast, ContentMode, GroupKind, Node, NodeKind, Slot,
    };

    fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
        match payload.downcast::<String>() {
            Ok(message) => *message,
            Err(payload) => match payload.downcast::<&'static str>() {
                Ok(message) => message.to_string(),
                Err(_) => "non-string panic payload".to_string(),
            },
        }
    }

    #[test]
    fn error_node_reports_error_kind() {
        let node = Node::Error {
            message: "unexpected token".into(),
            snippet: r"\frac".into(),
        };

        assert_eq!(node.kind(), NodeKind::Error);
    }

    #[test]
    fn error_node_is_a_leaf() {
        let mut ast = Ast::new();
        let error = ast.new_node(Node::Error {
            message: "bad".into(),
            snippet: "x".into(),
        });
        ast.append_child(ast.root(), error);

        assert!(ast.edges(error).is_empty());
        ast.assert_invariants();
    }

    #[test]
    fn clone_subtree_clones_error_node() {
        let mut ast = Ast::new();
        let error = ast.new_node(Node::Error {
            message: "bad".into(),
            snippet: "x".into(),
        });

        let cloned = ast.clone_subtree(error);

        assert_ne!(cloned, error);
        assert_eq!(
            ast.node(cloned),
            &Node::Error {
                message: "bad".into(),
                snippet: "x".into(),
            }
        );
        ast.assert_invariants();
    }

    #[test]
    fn from_syntax_root_converts_error_nodes() {
        use texform_interface::syntax_node::{ContentMode as SynMode, SyntaxNode};

        let syntax = SyntaxNode::Root {
            mode: SynMode::Math,
            children: vec![
                SyntaxNode::Char('a'),
                SyntaxNode::Error {
                    message: "unexpected".to_string(),
                    snippet: r"\bad".to_string(),
                },
            ],
        };

        let ast = Ast::from_syntax_root(&syntax);
        let children = ast.children(ast.root());

        assert_eq!(children.len(), 2);
        assert_eq!(ast.node(children[0]), &Node::Char('a'));
        assert_eq!(
            ast.node(children[1]),
            &Node::Error {
                message: "unexpected".into(),
                snippet: r"\bad".into(),
            }
        );
        ast.assert_invariants();
    }

    #[test]
    #[should_panic(expected = "Only ast.root() may be Node::Root")]
    fn assert_invariants_rejects_additional_root_nodes() {
        let mut ast = Ast::new();
        let _extra_root = ast.alloc_raw(
            Node::Root {
                children: Vec::new(),
                mode: ContentMode::Math,
            },
            true,
        );

        ast.assert_invariants();
    }

    #[test]
    fn clone_subtree_creates_detached_copy_with_rewired_children() {
        let mut ast = Ast::new();
        let numerator_child = ast.new_node(Node::Char('x'));
        let numerator = ast.new_node(Node::Group {
            children: vec![numerator_child],
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });
        let denominator = ast.new_node(Node::Char('t'));
        let frac = ast.new_node(Node::Command {
            name: "frac".into(),
            args: vec![
                Some(Argument {
                    kind: ArgumentKind::Mandatory,
                    no_leading_space: false,
                    value: ArgumentValue::MathContent(numerator),
                }),
                Some(Argument {
                    kind: ArgumentKind::Mandatory,
                    no_leading_space: false,
                    value: ArgumentValue::MathContent(denominator),
                }),
            ],
            known: true,
        });

        let cloned = ast.clone_subtree(frac);

        assert_ne!(cloned, frac);
        assert_eq!(ast.parent(cloned), None);
        assert!(ast.is_detached_root(cloned));

        let Node::Command { args, .. } = ast.node(cloned) else {
            panic!("cloned root should be a command");
        };
        let ArgumentValue::MathContent(cloned_numerator) =
            args[0].as_ref().expect("first argument should exist").value
        else {
            panic!("first argument should be math content");
        };
        let ArgumentValue::MathContent(cloned_denominator) = args[1]
            .as_ref()
            .expect("second argument should exist")
            .value
        else {
            panic!("second argument should be math content");
        };

        assert_ne!(cloned_numerator, numerator);
        assert_ne!(cloned_denominator, denominator);
        assert_eq!(
            ast.parent(cloned_numerator),
            Some(super::ParentLink {
                parent: cloned,
                slot: Slot::Argument(0),
            })
        );
        assert_eq!(
            ast.parent(cloned_denominator),
            Some(super::ParentLink {
                parent: cloned,
                slot: Slot::Argument(1),
            })
        );

        let cloned_numerator_children = ast.children(cloned_numerator);
        assert_eq!(cloned_numerator_children.len(), 1);
        assert_ne!(cloned_numerator_children[0], numerator_child);
        assert_eq!(
            ast.parent(cloned_numerator_children[0]),
            Some(super::ParentLink {
                parent: cloned_numerator,
                slot: Slot::GroupChild(0),
            })
        );

        ast.assert_invariants();
    }

    #[test]
    fn append_cloned_math_content_flattens_implicit_groups() {
        let mut ast = Ast::new();
        let x = ast.new_node(Node::Char('x'));
        let y = ast.new_node(Node::Char('y'));
        let source = ast.new_node(Node::Group {
            children: vec![x, y],
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });
        let mut out = Vec::new();

        ast.append_cloned_math_content(&mut out, source);

        assert_eq!(out.len(), 2);
        assert_ne!(out[0], x);
        assert_ne!(out[1], y);
        assert_eq!(ast.node(out[0]), &Node::Char('x'));
        assert_eq!(ast.node(out[1]), &Node::Char('y'));
        assert_eq!(ast.parent(out[0]), None);
        assert_eq!(ast.parent(out[1]), None);
        ast.assert_invariants();
    }

    #[test]
    fn constructs_implicit_math_group() {
        let mut ast = Ast::new();
        let x = ast.new_node(Node::Char('x'));
        let y = ast.new_node(Node::Char('y'));

        let group = ast.implicit_math_group(vec![x, y]);

        assert_eq!(
            ast.node(group),
            &Node::Group {
                children: vec![x, y],
                kind: GroupKind::Implicit,
                mode: ContentMode::Math,
            }
        );
        assert_eq!(ast.parent_id(x), Some(group));
        assert_eq!(ast.parent_id(y), Some(group));
        ast.assert_invariants();
    }

    #[test]
    fn constructs_superscript_node() {
        let mut ast = Ast::new();
        let base = ast.new_node(Node::Char('a'));
        let power = ast.new_node(Node::Char('2'));

        let scripted = ast.superscript(base, power);

        assert_eq!(
            ast.node(scripted),
            &Node::Scripted {
                base,
                subscript: None,
                superscript: Some(power),
            }
        );
        assert_eq!(ast.parent_id(base), Some(scripted));
        assert_eq!(ast.parent_id(power), Some(scripted));
        ast.assert_invariants();
    }

    #[test]
    fn replace_children_detaches_removed_children_and_adopts_new_children() {
        let mut ast = Ast::new();
        let root = ast.root();
        let a = ast.new_node(Node::Char('a'));
        let b = ast.new_node(Node::Char('b'));
        let c = ast.new_node(Node::Char('c'));
        ast.append_child(root, a);
        ast.append_child(root, b);

        let removed = ast.replace_children(root, vec![b, c]);

        assert_eq!(removed, vec![a]);
        assert_eq!(ast.children(root), &[b, c]);
        assert_eq!(ast.parent(a), None);
        assert!(ast.is_detached_root(a));
        assert_eq!(
            ast.parent(b),
            Some(super::ParentLink {
                parent: root,
                slot: Slot::GroupChild(0),
            })
        );
        assert_eq!(
            ast.parent(c),
            Some(super::ParentLink {
                parent: root,
                slot: Slot::GroupChild(1),
            })
        );
        ast.assert_invariants();
    }

    #[test]
    fn detach_children_range_detaches_ordered_segment() {
        let mut ast = Ast::new();
        let root = ast.root();
        let a = ast.new_node(Node::Char('a'));
        let b = ast.new_node(Node::Char('b'));
        let c = ast.new_node(Node::Char('c'));
        let d = ast.new_node(Node::Char('d'));
        for child in [a, b, c, d] {
            ast.append_child(root, child);
        }

        let removed = ast.detach_children_range(root, 1..3);

        assert_eq!(removed, vec![b, c]);
        assert_eq!(ast.children(root), &[a, d]);
        assert_eq!(ast.parent(b), None);
        assert_eq!(ast.parent(c), None);
        assert!(ast.is_detached_root(b));
        assert!(ast.is_detached_root(c));
        assert_eq!(ast.slot(d), Some(Slot::GroupChild(1)));
        ast.assert_invariants();
    }

    #[test]
    fn detach_panics_without_removing_wrong_child_when_parent_link_index_is_stale() {
        let mut ast = Ast::new();
        let root = ast.root();
        let a = ast.new_node(Node::Char('a'));
        let b = ast.new_node(Node::Char('b'));
        ast.append_child(root, a);
        ast.append_child(root, b);
        ast.parents[b.index()] = Some(super::CompactParentLink::new(root, Slot::GroupChild(0)));

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ast.detach(b)));

        let message = panic_message(result.expect_err("detach should reject stale child index"));
        assert!(
            message.contains("Group child index must match detached node"),
            "unexpected panic: {message}"
        );
        assert_eq!(ast.children(root), &[a, b]);
    }

    #[test]
    fn replace_content_child_replaces_script_slot() {
        let mut ast = Ast::new();
        let base = ast.new_node(Node::Char('x'));
        let superscript = ast.new_node(Node::Char('y'));
        let scripted = ast.new_node(Node::Scripted {
            base,
            subscript: None,
            superscript: Some(superscript),
        });
        ast.append_child(ast.root(), scripted);
        let replacement = ast.new_node(Node::Group {
            children: Vec::new(),
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });

        ast.replace_content_child(superscript, replacement);

        assert_eq!(ast.parent(superscript), None);
        assert!(ast.is_detached_root(superscript));
        assert_eq!(
            ast.parent(replacement),
            Some(super::ParentLink {
                parent: scripted,
                slot: Slot::ScriptSup,
            })
        );
        assert!(matches!(
            ast.node(scripted),
            Node::Scripted {
                superscript: Some(child),
                ..
            } if *child == replacement
        ));
        ast.assert_invariants();
    }

    #[test]
    fn replace_content_child_replaces_infix_operand() {
        let mut ast = Ast::new();
        let left = ast.new_node(Node::Char('a'));
        let right = ast.new_node(Node::Char('b'));
        let infix = ast.new_node(Node::Infix {
            name: "over".into(),
            args: super::ThinArgs::new(),
            left,
            right,
        });
        ast.append_child(ast.root(), infix);
        let replacement = ast.new_node(Node::Char('x'));

        ast.replace_content_child(right, replacement);

        assert_eq!(ast.parent(right), None);
        assert!(ast.is_detached_root(right));
        assert_eq!(
            ast.parent(replacement),
            Some(super::ParentLink {
                parent: infix,
                slot: Slot::InfixRight,
            })
        );
        assert!(matches!(
            ast.node(infix),
            Node::Infix {
                right: child,
                ..
            } if *child == replacement
        ));
        ast.assert_invariants();
    }

    #[test]
    fn replace_node_drop_detached_children_removes_old_subtree() {
        let mut ast = Ast::new();
        let old_child = ast.new_node(Node::Char('x'));
        let old_grandchild = ast.new_node(Node::Char('y'));
        let old_child = ast.new_node(Node::Group {
            children: vec![old_child, old_grandchild],
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });
        let target = ast.new_node(Node::Group {
            children: vec![old_child],
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });
        ast.append_child(ast.root(), target);
        let new_child = ast.new_node(Node::Char('z'));

        ast.replace_node_drop_detached_children(
            target,
            Node::Group {
                children: vec![new_child],
                kind: GroupKind::Implicit,
                mode: ContentMode::Math,
            },
        );

        assert!(!ast.contains(old_child));
        assert!(!ast.contains(old_grandchild));
        assert_eq!(ast.parent_id(new_child), Some(target));
        assert_eq!(ast.children(target), &[new_child]);
        ast.assert_invariants();
    }

    #[test]
    fn replace_with_math_sequence_splices_group_children() {
        let mut ast = Ast::new();
        let target = ast.new_node(Node::Char('x'));
        let root = ast.root();
        ast.append_child(root, target);
        let before = ast.new_node(Node::Char('a'));
        let replacement = ast.new_node(Node::Char('b'));
        let after = ast.new_node(Node::Char('c'));

        ast.replace_with_math_sequence(target, vec![before], replacement, vec![after]);

        assert!(!ast.contains(replacement));
        assert_eq!(ast.children(root), &[before, target, after]);
        assert_eq!(ast.node(target), &Node::Char('b'));
        assert_eq!(ast.parent_id(before), Some(root));
        assert_eq!(ast.parent_id(after), Some(root));
        ast.assert_invariants();
    }

    #[test]
    fn replace_with_math_sequence_wraps_single_child_slots() {
        let mut ast = Ast::new();
        let target = ast.new_node(Node::Char('x'));
        let command = ast.new_node(Node::Command {
            name: "sqrt".into(),
            args: vec![Some(Argument {
                kind: ArgumentKind::Mandatory,
                no_leading_space: false,
                value: ArgumentValue::MathContent(target),
            })],
            known: true,
        });
        ast.append_child(ast.root(), command);
        let before = ast.new_node(Node::Char('a'));
        let replacement = ast.new_node(Node::Char('b'));
        let after = ast.new_node(Node::Char('c'));

        ast.replace_with_math_sequence(target, vec![before], replacement, vec![after]);

        assert_eq!(
            ast.node(target),
            &Node::Group {
                children: vec![before, replacement, after],
                kind: GroupKind::Implicit,
                mode: ContentMode::Math,
            }
        );
        assert_eq!(ast.parent_id(before), Some(target));
        assert_eq!(ast.parent_id(replacement), Some(target));
        assert_eq!(ast.parent_id(after), Some(target));
        ast.assert_invariants();
    }

    #[test]
    fn replace_with_math_sequence_rejects_duplicate_sequence_node_before_replacement() {
        let mut ast = Ast::new();
        let root = ast.root();
        let target = ast.new_node(Node::Char('x'));
        ast.append_child(root, target);
        let replacement = ast.new_node(Node::Char('y'));

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ast.replace_with_math_sequence(target, vec![replacement], replacement, Vec::new());
        }));

        let message = panic_message(result.expect_err("duplicate sequence node should panic"));
        assert!(
            message.contains("Node cannot appear in a replacement sequence twice"),
            "unexpected panic: {message}"
        );
        assert_eq!(ast.node(target), &Node::Char('x'));
        assert_eq!(ast.children(root), &[target]);
        assert!(ast.contains(replacement));
        assert_eq!(ast.parent(replacement), None);
        assert!(ast.is_detached_root(replacement));
    }

    #[test]
    fn replace_with_math_sequence_rejects_attached_before_node_before_replacement() {
        let mut ast = Ast::new();
        let root = ast.root();
        let target = ast.new_node(Node::Char('x'));
        let attached = ast.new_node(Node::Char('a'));
        ast.append_child(root, attached);
        ast.append_child(root, target);
        let replacement = ast.new_node(Node::Char('y'));

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ast.replace_with_math_sequence(target, vec![attached], replacement, Vec::new());
        }));

        let message = panic_message(result.expect_err("attached sequence node should panic"));
        assert!(
            message.contains("Cannot attach child that already has a parent"),
            "unexpected panic: {message}"
        );
        assert_eq!(ast.node(target), &Node::Char('x'));
        assert_eq!(ast.children(root), &[attached, target]);
        assert!(ast.contains(replacement));
        assert_eq!(ast.parent(replacement), None);
        assert!(ast.is_detached_root(replacement));
    }

    #[test]
    fn replace_with_math_sequence_preserving_scripts_rejects_duplicate_before_staging() {
        let mut ast = Ast::new();
        let base = ast.new_node(Node::Char('x'));
        let superscript = ast.new_node(Node::Char('2'));
        let scripted = ast.new_node(Node::Scripted {
            base,
            subscript: None,
            superscript: Some(superscript),
        });
        ast.append_child(ast.root(), scripted);
        let first = ast.new_node(Node::Char('['));

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ast.replace_with_math_sequence_preserving_scripts(base, vec![first], first, Vec::new());
        }));

        let message = panic_message(result.expect_err("duplicate sequence node should panic"));
        assert!(
            message.contains("Node cannot appear in a replacement sequence twice"),
            "unexpected panic: {message}"
        );
        assert_eq!(
            ast.node(scripted),
            &Node::Scripted {
                base,
                subscript: None,
                superscript: Some(superscript),
            }
        );
        assert_eq!(ast.parent(first), None);
        assert!(ast.is_detached_root(first));
    }

    #[test]
    fn replace_with_math_sequence_preserving_scripts_moves_scripts_to_last_node() {
        let mut ast = Ast::new();
        let base = ast.new_node(Node::Char('x'));
        let subscript = ast.new_node(Node::Char('i'));
        let superscript = ast.new_node(Node::Char('2'));
        let scripted = ast.new_node(Node::Scripted {
            base,
            subscript: Some(subscript),
            superscript: Some(superscript),
        });
        ast.append_child(ast.root(), scripted);
        let open = ast.new_node(Node::Char('['));
        let body = ast.new_node(Node::Char('y'));
        let close = ast.new_node(Node::Char(']'));

        ast.replace_with_math_sequence_preserving_scripts(
            base,
            Vec::new(),
            open,
            vec![body, close],
        );

        let root_children = ast.children(ast.root()).to_vec();
        assert_eq!(root_children.len(), 3);
        assert_eq!(root_children[0], scripted);
        assert_eq!(ast.node(scripted), &Node::Char('['));
        assert_eq!(root_children[1], body);
        let Node::Scripted {
            base: scripted_close,
            subscript: moved_subscript,
            superscript: moved_superscript,
        } = ast.node(root_children[2])
        else {
            panic!("expected scripts to move to the close token");
        };
        assert_eq!(ast.node(*scripted_close), &Node::Char(']'));
        assert_eq!(
            moved_subscript.map(|id| ast.node(id)),
            Some(&Node::Char('i'))
        );
        assert_eq!(
            moved_superscript.map(|id| ast.node(id)),
            Some(&Node::Char('2'))
        );
        ast.assert_invariants();
    }

    #[test]
    #[should_panic(expected = "Environment body must be a Group node")]
    fn replace_node_rejects_non_group_for_env_body() {
        let mut ast = Ast::new();
        let body = ast.new_node(Node::Group {
            children: Vec::new(),
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });
        let env = ast.new_node(Node::Environment {
            name: "matrix".into(),
            args: Vec::new().into_boxed_slice(),
            known: true,
            body,
        });
        ast.append_child(ast.root(), env);

        ast.replace_node(body, Node::Char('x'));
    }

    #[test]
    #[should_panic(expected = "Invalid group NodeId")]
    fn splice_group_child_rejects_stale_group_id() {
        let mut ast = Ast::new();
        let root = ast.root();
        let stale_group = ast.new_node(Node::Group {
            children: Vec::new(),
            kind: GroupKind::Explicit,
            mode: ContentMode::Math,
        });
        ast.append_child(root, stale_group);
        ast.remove_node(stale_group);

        let x = ast.new_node(Node::Char('x'));
        let fresh_group = ast.new_node(Node::Group {
            children: vec![x],
            kind: GroupKind::Explicit,
            mode: ContentMode::Math,
        });
        ast.append_child(root, fresh_group);

        ast.splice_group_child(root, 0, stale_group);
    }

    #[test]
    fn splice_group_child_stale_id_does_not_steal_reused_slot_children() {
        let mut ast = Ast::new();
        let root = ast.root();
        let stale_group = ast.new_node(Node::Group {
            children: Vec::new(),
            kind: GroupKind::Explicit,
            mode: ContentMode::Math,
        });
        ast.append_child(root, stale_group);
        ast.remove_node(stale_group);

        // Allocate `fresh_group` first so it reuses `stale_group`'s exact slot index.
        let fresh_group = ast.new_node(Node::Group {
            children: Vec::new(),
            kind: GroupKind::Explicit,
            mode: ContentMode::Math,
        });
        assert_eq!(fresh_group.index(), stale_group.index());
        let x = ast.new_node(Node::Char('x'));
        ast.append_child(fresh_group, x);
        ast.append_child(root, fresh_group);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ast.splice_group_child(root, 0, stale_group);
        }));
        let message = panic_message(result.expect_err("stale group_id should panic"));
        assert!(
            message.contains("Invalid group NodeId"),
            "unexpected panic: {message}"
        );
        assert_eq!(ast.children(fresh_group), &[x]);
        ast.assert_invariants();
    }

    #[test]
    fn unwrap_single_child_slot_rejects_non_group_env_body_without_corrupting_ast() {
        let mut ast = Ast::new();
        let x = ast.new_node(Node::Char('x'));
        let body = ast.new_node(Node::Group {
            children: vec![x],
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });
        let env = ast.new_node(Node::Environment {
            name: "matrix".into(),
            args: Vec::new().into_boxed_slice(),
            known: true,
            body,
        });
        ast.append_child(ast.root(), env);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ast.unwrap_single_child_slot(body);
        }));
        let message =
            panic_message(result.expect_err("unwrap into EnvBody with Char should panic"));
        assert!(
            message.contains("Environment body must be a Group node"),
            "unexpected panic: {message}"
        );
        assert_eq!(ast.children(body), &[x]);
        ast.assert_invariants();
    }

    #[test]
    fn replace_with_child_rejects_non_group_env_body_without_corrupting_ast() {
        let mut ast = Ast::new();
        let x = ast.new_node(Node::Char('x'));
        let y = ast.new_node(Node::Char('y'));
        let body = ast.new_node(Node::Group {
            children: vec![x, y],
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });
        let env = ast.new_node(Node::Environment {
            name: "matrix".into(),
            args: Vec::new().into_boxed_slice(),
            known: true,
            body,
        });
        ast.append_child(ast.root(), env);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ast.replace_with_child(body, x);
        }));
        let message =
            panic_message(result.expect_err("EnvBody replacement with Char should panic"));
        assert!(
            message.contains("Environment body must be a Group node"),
            "unexpected panic: {message}"
        );
        assert!(ast.contains(body));
        assert!(ast.contains(y));
        assert_eq!(ast.children(body), &[x, y]);
        ast.assert_invariants();
    }

    #[test]
    fn replace_with_math_sequence_rejects_ancestor_cycle_before_mutation() {
        let mut ast = Ast::new();
        let target = ast.new_node(Node::Char('x'));
        let inner = ast.new_node(Node::Group {
            children: vec![target],
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
        });
        let outer = ast.new_node(Node::Group {
            children: vec![inner],
            kind: GroupKind::Explicit,
            mode: ContentMode::Math,
        });
        let replacement = ast.new_node(Node::Char('y'));

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ast.replace_with_math_sequence(target, vec![outer], replacement, Vec::new());
        }));
        let message = panic_message(result.expect_err("ancestor cycle should panic"));
        assert!(
            message.contains("Cannot create an ancestor cycle"),
            "unexpected panic: {message}"
        );
        assert!(ast.contains(replacement));
        assert!(ast.is_detached_root(replacement));
        assert_eq!(ast.node(target), &Node::Char('x'));
        ast.assert_invariants();
    }

    #[test]
    fn wrap_node_validates_before_mutating_ast() {
        // 1. Wrapper omits wrapped node.
        {
            let mut ast = Ast::new();
            let x = ast.new_node(Node::Char('x'));
            let other = ast.new_node(Node::Char('y'));
            ast.append_child(ast.root(), x);

            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ast.wrap_node(x, |_| Node::Group {
                    children: vec![other],
                    kind: GroupKind::Explicit,
                    mode: ContentMode::Math,
                });
            }));
            let message = panic_message(result.expect_err("wrapper omitting id should panic"));
            assert!(
                message.contains("Wrapper node must adopt the wrapped node"),
                "unexpected panic: {message}"
            );
            assert_eq!(ast.children(ast.root()), &[x]);
            assert!(ast.is_detached_root(other));
            ast.assert_invariants();
        }

        // 2. Wrapper violates EnvBody slot shape.
        {
            let mut ast = Ast::new();
            let body = ast.new_node(Node::Group {
                children: Vec::new(),
                kind: GroupKind::Implicit,
                mode: ContentMode::Math,
            });
            let env = ast.new_node(Node::Environment {
                name: "matrix".into(),
                args: Vec::new().into_boxed_slice(),
                known: true,
                body,
            });
            ast.append_child(ast.root(), env);

            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ast.wrap_node(body, |id| Node::Scripted {
                    base: id,
                    subscript: None,
                    superscript: None,
                });
            }));
            let message =
                panic_message(result.expect_err("non-Group EnvBody wrapper should panic"));
            assert!(
                message.contains("Environment body must be a Group node"),
                "unexpected panic: {message}"
            );
            assert_eq!(
                ast.parent(body),
                Some(super::ParentLink {
                    parent: env,
                    slot: Slot::EnvBody,
                })
            );
            ast.assert_invariants();
        }

        // 3. Wrapper adopts an ancestor detached root, which would introduce a cycle.
        {
            let mut ast = Ast::new();
            let target = ast.new_node(Node::Char('x'));
            let outer = ast.new_node(Node::Group {
                children: vec![target],
                kind: GroupKind::Explicit,
                mode: ContentMode::Math,
            });

            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ast.wrap_node(target, |id| Node::Group {
                    children: vec![id, outer],
                    kind: GroupKind::Explicit,
                    mode: ContentMode::Math,
                });
            }));
            let message = panic_message(result.expect_err("cyclic wrapper should panic"));
            assert!(
                message.contains("Cannot create an ancestor cycle"),
                "unexpected panic: {message}"
            );
            assert_eq!(ast.children(outer), &[target]);
            ast.assert_invariants();
        }
    }

    #[test]
    #[should_panic(expected = "summary_flags missing bits")]
    fn assert_invariants_rejects_missing_summary_flags() {
        let mut ast = Ast::new();
        let text = ast.new_node(Node::Text("hi".into()));
        ast.append_child(ast.root(), text);
        ast.summary_flags = 0;

        ast.assert_invariants();
    }

    #[test]
    fn text_mut_and_set_brace_group_kind_preserve_invariants() {
        let mut ast = Ast::new();
        let text = ast.new_node(Node::Text(" hello".into()));
        let ch = ast.new_node(Node::Char('x'));
        let group = ast.new_node(Node::Group {
            children: vec![text, ch],
            kind: GroupKind::Explicit,
            mode: ContentMode::Text,
        });
        ast.append_child(ast.root(), group);

        assert!(ast.text_mut(ch).is_none());
        let payload = ast.text_mut(text).expect("Node::Text should be mutable");
        *payload = "hello".into();
        assert_eq!(ast.node(text), &Node::Text("hello".into()));

        ast.set_brace_group_kind(group, GroupKind::Implicit);
        assert!(matches!(
            ast.node(group),
            Node::Group {
                kind: GroupKind::Implicit,
                ..
            }
        ));
        assert!(ast.may_have_brace_group());
        assert!(ast.may_have_text());
        ast.assert_invariants();
    }

    #[test]
    #[should_panic(
        expected = "set_brace_group_kind requires GroupKind::Explicit or GroupKind::Implicit"
    )]
    fn set_brace_group_kind_rejects_non_brace_kind() {
        let mut ast = Ast::new();
        let group = ast.new_node(Node::Group {
            children: Vec::new(),
            kind: GroupKind::Explicit,
            mode: ContentMode::Math,
        });
        ast.set_brace_group_kind(group, GroupKind::InlineMath);
    }

    #[test]
    #[should_panic(expected = "set_brace_group_kind expects an Explicit or Implicit Group node")]
    fn set_brace_group_kind_rejects_inline_math_group() {
        let mut ast = Ast::new();
        let group = ast.new_node(Node::Group {
            children: Vec::new(),
            kind: GroupKind::InlineMath,
            mode: ContentMode::Math,
        });
        ast.set_brace_group_kind(group, GroupKind::Implicit);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "would leave node")]
    fn parser_truncate_rejects_dangling_parent_link() {
        let mut ast = Ast::new();
        let child = ast.parser_alloc_leaf(Node::Char('x'));
        let watermark = ast.slot_capacity();
        let parent = ast.parser_alloc_node(Node::Group {
            children: vec![child],
            kind: GroupKind::Explicit,
            mode: ContentMode::Math,
        });
        assert_eq!(ast.parent_id(child), Some(parent));

        ast.parser_truncate(watermark);
    }
}
