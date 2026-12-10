//! Generation-checked arena storage, compact parent links, and buffer pooling for [`Ast`].

use super::SymbolSet;
use std::num::NonZeroU32;

use super::types::{
    ArgumentSlot, AstStr, ContentMode, GroupKind, Node, NodeId, NodeKind, ParentLink, Slot,
    node_summary_flags,
};

pub(super) const FREE_LIST_END: u32 = u32::MAX;
pub(super) const DETACHED_ROOT_FLAG: u32 = 1;

pub(super) const AST_FLAG_DECLARATIVE: u16 = 1 << 0;
pub(super) const AST_FLAG_TEXT: u16 = 1 << 1;
pub(super) const AST_FLAG_PRIME: u16 = 1 << 2;
pub(super) const AST_FLAG_BRACE_GROUP: u16 = 1 << 3;
pub(super) const AST_FLAG_COMMAND_LIKE: u16 = 1 << 4;
pub(super) const AST_FLAG_OMITTED_SLOT: u16 = 1 << 5;
pub(super) const AST_FLAG_DELIMITED_GROUP: u16 = 1 << 6;

#[cold]
#[inline(never)]
fn invalid_node_id() -> ! {
    panic!("Invalid NodeId");
}

/// Generation-checked side table indexed by [`NodeId`] without extra hashing
/// overhead.
#[derive(Clone, Debug)]
pub(crate) struct NodeMap<T> {
    slots: Vec<Option<(NonZeroU32, T)>>,
}

impl<T> NodeMap<T> {
    #[inline]
    pub(crate) fn new() -> Self {
        Self { slots: Vec::new() }
    }

    #[inline]
    pub(crate) fn from_raw_slots(slots: Vec<Option<(NonZeroU32, T)>>) -> Self {
        Self { slots }
    }

    #[inline]
    pub(crate) fn get(&self, id: NodeId) -> Option<&T> {
        match self.slots.get(id.index()) {
            Some(Some((ver, val))) if *ver == id.version() => Some(val),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn insert(&mut self, id: NodeId, value: T) -> Option<T> {
        let idx = id.index();
        if idx >= self.slots.len() {
            self.slots.resize_with(idx + 1, || None);
        }
        let prev = self.slots[idx].replace((id.version(), value));
        prev.and_then(|(ver, val)| (ver == id.version()).then_some(val))
    }

    #[inline]
    pub(crate) fn remove(&mut self, id: NodeId) -> Option<T> {
        let slot = self.slots.get_mut(id.index())?;
        if slot.as_ref().is_some_and(|(ver, _)| *ver == id.version()) {
            slot.take().map(|(_, val)| val)
        } else {
            None
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (NodeId, &T)> {
        self.slots.iter().enumerate().filter_map(|(idx, entry)| {
            let (version, value) = entry.as_ref()?;
            Some((
                NodeId {
                    index: idx as u32,
                    version: *version,
                },
                value,
            ))
        })
    }
}

impl<T> Default for NodeMap<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
pub(super) struct ArenaSlot {
    /// Odd generation = occupied, even generation = vacant.
    pub(super) version: NonZeroU32,
    /// When occupied: bit 0 indicates a tracked detached root.
    /// When vacant: next index in the freelist (or `FREE_LIST_END`).
    pub(super) meta: u32,
    /// Live node when occupied, or `Node::ActiveSpace` when vacant.
    pub(super) node: Node,
}

impl ArenaSlot {
    #[inline]
    pub(super) fn is_occupied(&self) -> bool {
        (self.version.get() & 1) == 1
    }

    #[inline]
    pub(super) fn is_detached_root(&self) -> bool {
        (self.meta & DETACHED_ROOT_FLAG) != 0
    }
}

const _: () = assert!(std::mem::size_of::<ArenaSlot>() <= 56);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompactSlot {
    GroupChild(u32),
    Argument(u32),
    ScriptBase,
    ScriptSub,
    ScriptSup,
    InfixLeft,
    InfixRight,
    EnvBody,
}

/// Compact 16-byte internal representation of [`ParentLink`] (8B `NodeId` +
/// 8B [`CompactSlot`]), so `Option<CompactParentLink>` stays 16 bytes via
/// niche optimization (down from 24 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CompactParentLink {
    pub(super) parent: NodeId,
    slot: CompactSlot,
}

impl CompactParentLink {
    #[inline(always)]
    pub(super) fn new(parent: NodeId, slot: Slot) -> Self {
        let slot = match slot {
            Slot::GroupChild(i) => CompactSlot::GroupChild(
                u32::try_from(i).expect("group child index exceeds u32::MAX"),
            ),
            Slot::Argument(i) => {
                CompactSlot::Argument(u32::try_from(i).expect("argument index exceeds u32::MAX"))
            }
            Slot::ScriptBase => CompactSlot::ScriptBase,
            Slot::ScriptSub => CompactSlot::ScriptSub,
            Slot::ScriptSup => CompactSlot::ScriptSup,
            Slot::InfixLeft => CompactSlot::InfixLeft,
            Slot::InfixRight => CompactSlot::InfixRight,
            Slot::EnvBody => CompactSlot::EnvBody,
        };
        Self { parent, slot }
    }

    #[inline(always)]
    pub(super) fn unpack(self) -> ParentLink {
        let slot = match self.slot {
            CompactSlot::GroupChild(i) => Slot::GroupChild(i as usize),
            CompactSlot::Argument(i) => Slot::Argument(i as usize),
            CompactSlot::ScriptBase => Slot::ScriptBase,
            CompactSlot::ScriptSub => Slot::ScriptSub,
            CompactSlot::ScriptSup => Slot::ScriptSup,
            CompactSlot::InfixLeft => Slot::InfixLeft,
            CompactSlot::InfixRight => Slot::InfixRight,
            CompactSlot::EnvBody => Slot::EnvBody,
        };
        ParentLink {
            parent: self.parent,
            slot,
        }
    }
}

const _: () = {
    assert!(std::mem::size_of::<CompactParentLink>() == 16);
    assert!(std::mem::size_of::<Option<CompactParentLink>>() == 16);
};

/// Bounded free-list of reusable `Vec<T>` buffers owned by an [`Ast`].
///
/// Cloning an [`Ast`] starts with an empty pool so callers cloning documents do
/// not duplicate idle scratch allocations.
#[derive(Debug)]
pub(super) struct VecPool<T>(Vec<Vec<T>>);

impl<T> Default for VecPool<T> {
    #[inline]
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Clone for VecPool<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Vec::new())
    }
}

impl<T> VecPool<T> {
    #[inline]
    fn take(&mut self, min_cap: usize) -> Vec<T> {
        if let Some(mut v) = self.0.pop() {
            v.clear();
            if v.capacity() < min_cap {
                v.reserve(min_cap);
            }
            v
        } else {
            Vec::with_capacity(min_cap)
        }
    }

    #[inline]
    fn put(&mut self, mut v: Vec<T>, max_vec_cap: usize, max_pool_len: usize) {
        let cap = v.capacity();
        if cap > 0 && cap <= max_vec_cap && self.0.len() < max_pool_len {
            v.clear();
            self.0.push(v);
        }
    }
}

#[inline]
fn recycle_node_vecs(
    node: Node,
    child_pool: &mut VecPool<NodeId>,
    arg_pool: &mut VecPool<ArgumentSlot>,
) {
    match node {
        Node::Root { children, .. } | Node::Group { children, .. } => {
            child_pool.put(children, 64, 64);
        }
        Node::Command { args, .. } | Node::Declarative { args, .. } => {
            arg_pool.put(args, 16, 64);
        }
        _ => {}
    }
}

/// Slot classes used by transforms that only inspect a subset of the arena.
#[derive(Clone, Copy)]
pub enum CandidateKind {
    /// Commands, declaratives, infix operators, and environments.
    Named,
    /// Named nodes and text chunks.
    NamedOrText,
    /// Explicit and implicit brace groups.
    BraceGroup,
}

#[derive(Clone, Copy, Debug, Default)]
struct SlotMasks {
    named: u64,
    text: u64,
    braces: u64,
}

impl SlotMasks {
    fn mask(&self, kind: CandidateKind) -> u64 {
        match kind {
            CandidateKind::Named => self.named,
            CandidateKind::NamedOrText => self.named | self.text,
            CandidateKind::BraceGroup => self.braces,
        }
    }
}

/// Arena-backed mutable AST used by transform-oriented code.
///
/// Public mutation APIs intentionally avoid exposing `&mut Node` so parent links
/// and detached subtree tracking cannot be bypassed accidentally.
#[derive(Debug, Clone)]
pub struct Ast {
    pub(super) slots: Vec<ArenaSlot>,
    pub(super) parents: Vec<Option<CompactParentLink>>,
    pub(super) free_head: u32,
    pub(super) live_count: usize,
    pub(super) detached_count: usize,
    /// Monotonic bitmask of node kinds ever inserted into this AST. Used for
    /// O(1) negative phase skipping in the transform pipeline.
    pub(super) summary_flags: u16,
    /// Monotonic membership for 64 adjacent slots per block.
    masks: Vec<SlotMasks>,
    symbols: SymbolSet,
    custom_names: bool,
    pub(super) root: NodeId,
    pub(super) child_vec_pool: VecPool<NodeId>,
    pub(super) arg_vec_pool: VecPool<ArgumentSlot>,
}

impl Ast {
    /// Create an empty AST with a math-mode root node.
    pub fn new() -> Self {
        Self::with_root_mode(ContentMode::Math)
    }

    /// Create an empty AST whose root uses the given content mode.
    pub fn with_root_mode(mode: ContentMode) -> Self {
        Self::with_capacity_and_mode(1, mode)
    }

    /// Create an empty AST with pre-allocated slot capacity and root mode.
    pub(crate) fn with_capacity_and_mode(capacity: usize, mode: ContentMode) -> Self {
        let cap = capacity.max(1);
        let mut slots = Vec::with_capacity(cap);
        let mut parents = Vec::with_capacity(cap);
        let version = NonZeroU32::MIN;
        slots.push(ArenaSlot {
            version,
            meta: 0,
            node: Node::Root {
                children: Vec::new(),
                mode,
            },
        });
        parents.push(None);

        Ast {
            slots,
            parents,
            free_head: FREE_LIST_END,
            live_count: 1,
            detached_count: 0,
            summary_flags: 0,
            masks: Vec::new(),
            symbols: Default::default(),
            custom_names: false,
            root: NodeId { index: 0, version },
            child_vec_pool: VecPool::default(),
            arg_vec_pool: VecPool::default(),
        }
    }

    /// Borrow a reusable `Vec<NodeId>` with at least `min_cap` capacity from
    /// this AST's internal free-list, allocating only on a pool miss.
    #[inline]
    pub(crate) fn take_child_vec(&mut self, min_cap: usize) -> Vec<NodeId> {
        self.child_vec_pool.take(min_cap)
    }

    /// Borrow a reusable `Vec<NodeId>` populated from `slice`.
    #[inline]
    pub(crate) fn take_child_vec_from_slice(&mut self, slice: &[NodeId]) -> Vec<NodeId> {
        if slice.is_empty() {
            return Vec::new();
        }
        let mut out = self.child_vec_pool.take(slice.len());
        out.extend_from_slice(slice);
        out
    }

    /// Borrow a reusable `Vec<ArgumentSlot>` with at least `min_cap` capacity
    /// from this AST's internal free-list.
    #[inline]
    pub(crate) fn take_arg_vec(&mut self, min_cap: usize) -> Vec<ArgumentSlot> {
        self.arg_vec_pool.take(min_cap)
    }

    #[inline]
    pub(super) fn recycle_child_vec(&mut self, v: Vec<NodeId>) {
        self.child_vec_pool.put(v, 64, 64);
    }

    #[inline]
    pub(super) fn recycle_discarded_node(&mut self, node: Node) {
        recycle_node_vecs(node, &mut self.child_vec_pool, &mut self.arg_vec_pool);
    }

    /// Reset this AST to an empty tree with `mode`, retaining allocated arena
    /// buffers and recycling inner node vectors up to a bounded capacity.
    #[doc(hidden)]
    pub fn reset_for_reuse(&mut self, mode: ContentMode, min_capacity: usize) {
        self.clear_for_pool();
        let target = min_capacity.max(1);
        if self.slots.capacity() < target {
            self.slots.reserve(target);
            self.parents.reserve(target);
        }
        let version = NonZeroU32::MIN;
        self.slots.push(ArenaSlot {
            version,
            meta: 0,
            node: Node::Root {
                children: Vec::new(),
                mode,
            },
        });
        self.parents.push(None);
        self.live_count = 1;
        self.root = NodeId { index: 0, version };
    }

    /// Zero-allocation empty placeholder used only while temporarily moving an
    /// `Ast` out of a reusable scratch pool.
    #[inline]
    pub(crate) fn empty_placeholder() -> Self {
        Ast {
            slots: Vec::new(),
            parents: Vec::new(),
            free_head: FREE_LIST_END,
            live_count: 0,
            detached_count: 0,
            summary_flags: 0,
            masks: Vec::new(),
            symbols: Default::default(),
            custom_names: false,
            root: NodeId {
                index: 0,
                version: NonZeroU32::MIN,
            },
            child_vec_pool: VecPool::default(),
            arg_vec_pool: VecPool::default(),
        }
    }

    /// Release node payloads (recycling small inner Vecs) and trim backing
    /// storage above the retained cap.
    #[doc(hidden)]
    pub fn clear_for_pool(&mut self) {
        const MAX_RETAINED_SLOTS: usize = 4096;
        for slot in self.slots.drain(..) {
            recycle_node_vecs(slot.node, &mut self.child_vec_pool, &mut self.arg_vec_pool);
        }
        self.parents.clear();
        if self.slots.capacity() > MAX_RETAINED_SLOTS {
            self.slots.shrink_to(MAX_RETAINED_SLOTS);
            self.parents.shrink_to(MAX_RETAINED_SLOTS);
        }
        self.free_head = FREE_LIST_END;
        self.live_count = 0;
        self.detached_count = 0;
        self.summary_flags = 0;
        self.masks.clear();
        self.masks.shrink_to(MAX_RETAINED_SLOTS / 64);
        self.symbols = Default::default();
        self.custom_names = false;
    }

    #[inline]
    pub(super) fn record_node(&mut self, index: usize, node: &Node) {
        let flags = node_summary_flags(node);
        self.summary_flags |= flags;
        if flags & (AST_FLAG_COMMAND_LIKE | AST_FLAG_BRACE_GROUP | AST_FLAG_TEXT) == 0 {
            return;
        }
        let block = index / 64;
        if block >= self.masks.len() {
            self.masks.resize(block + 1, SlotMasks::default());
        }
        let bit = 1 << (index % 64);
        let masks = &mut self.masks[block];
        if flags & AST_FLAG_BRACE_GROUP != 0 {
            masks.braces |= bit;
            return;
        }
        if flags & AST_FLAG_TEXT != 0 {
            masks.text |= bit;
            return;
        }
        masks.named |= bit;
        let name = match node {
            Node::Command { name, .. }
            | Node::Declarative { name, .. }
            | Node::Environment { name, .. }
            | Node::Infix { name, .. } => name,
            _ => return,
        };
        match name.symbol() {
            Some(id) => self.symbols.insert(id),
            None => self.custom_names = true,
        }
    }

    pub(super) fn assert_slot_summary(&self, index: usize, node: &Node) {
        let flags = node_summary_flags(node);
        let block = self.masks.get(index / 64).copied().unwrap_or_default();
        let bit = 1 << (index % 64);
        for (flag, mask) in [
            (AST_FLAG_COMMAND_LIKE, block.named),
            (AST_FLAG_BRACE_GROUP, block.braces),
            (AST_FLAG_TEXT, block.text),
        ] {
            assert!(
                flags & flag == 0 || mask & bit != 0,
                "missing candidate at slot {index}"
            );
        }
    }

    /// A negative result rules out a match even after detach, replace, or slot reuse.
    pub fn may_contain_symbols(&self, symbols: &SymbolSet, custom: bool) -> bool {
        self.symbols.intersects(symbols) || custom && self.custom_names
    }

    /// Allocate a raw arena slot without wiring parent links or detached flags.
    #[inline]
    pub(super) fn alloc_raw(&mut self, node: Node, detached: bool) -> NodeId {
        let meta = if detached { DETACHED_ROOT_FLAG } else { 0 };
        if detached {
            self.detached_count += 1;
        }
        self.live_count += 1;
        if self.free_head != FREE_LIST_END {
            let idx = self.free_head;
            self.record_node(idx as usize, &node);
            let slot = &mut self.slots[idx as usize];
            self.free_head = slot.meta;
            // Even vacant version -> next odd occupied version.
            let next_ver = NonZeroU32::new(slot.version.get() + 1)
                .expect("odd generation counter must be non-zero");
            slot.version = next_ver;
            slot.meta = meta;
            slot.node = node;
            self.parents[idx as usize] = None;
            NodeId {
                index: idx,
                version: next_ver,
            }
        } else {
            assert!(
                self.slots.len() < FREE_LIST_END as usize,
                "AST node count exceeds u32::MAX - 1"
            );
            let idx = self.slots.len() as u32;
            self.record_node(idx as usize, &node);
            let version = NonZeroU32::MIN;
            self.slots.push(ArenaSlot {
                version,
                meta,
                node,
            });
            self.parents.push(None);
            NodeId {
                index: idx,
                version,
            }
        }
    }

    /// Remove an occupied slot and return its node. Caller must have cleared
    /// detached state and parent links as needed.
    #[inline]
    pub(super) fn free_raw(&mut self, id: NodeId) -> Option<Node> {
        let idx = id.index();
        let slot = self.slots.get_mut(idx)?;
        if slot.version != id.version {
            return None;
        }
        if slot.is_detached_root() {
            self.detached_count -= 1;
        }
        self.live_count -= 1;
        self.parents[idx] = None;
        let node = std::mem::replace(&mut slot.node, Node::ActiveSpace);
        if let Some(even_ver) = slot.version.get().checked_add(1).and_then(NonZeroU32::new) {
            slot.version = even_ver;
            slot.meta = self.free_head;
            self.free_head = id.index;
        } else {
            // Exhausted u32 generation space: permanently retire this slot with
            // an even version so it can never alias any live NodeId.
            slot.version = NonZeroU32::new(2).unwrap();
            slot.meta = FREE_LIST_END;
        }
        Some(node)
    }

    /// Upper bound on dense `NodeId::index()` values currently allocated.
    #[inline]
    pub fn slot_capacity(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` when any detached root currently exists in the arena.
    #[inline]
    pub fn has_detached_roots(&self) -> bool {
        self.detached_count > 0
    }

    /// Conservative O(1) hint: `false` guarantees the AST contains no `Node::Declarative`.
    #[inline(always)]
    pub fn may_have_declarative(&self) -> bool {
        (self.summary_flags & AST_FLAG_DECLARATIVE) != 0
    }

    /// Conservative O(1) hint: `false` guarantees the AST contains no `Node::Text`.
    #[inline(always)]
    pub fn may_have_text(&self) -> bool {
        (self.summary_flags & AST_FLAG_TEXT) != 0
    }

    /// Conservative O(1) hint: `false` guarantees the AST contains neither `Node::Text` nor `Node::Prime`.
    #[inline(always)]
    pub fn may_have_text_or_prime(&self) -> bool {
        (self.summary_flags & (AST_FLAG_TEXT | AST_FLAG_PRIME)) != 0
    }

    /// Conservative O(1) hint: `false` guarantees the AST contains no explicit/implicit brace group.
    #[inline(always)]
    pub fn may_have_brace_group(&self) -> bool {
        (self.summary_flags & AST_FLAG_BRACE_GROUP) != 0
    }

    /// Conservative O(1) hint: `false` guarantees the AST contains no Command/Infix/Declarative/Environment.
    #[inline(always)]
    pub fn may_have_command_like(&self) -> bool {
        (self.summary_flags & AST_FLAG_COMMAND_LIKE) != 0
    }

    /// Conservative O(1) hint: `false` guarantees the AST contains no `\left ... \right` delimited group.
    #[inline(always)]
    pub fn may_have_delimited_group(&self) -> bool {
        (self.summary_flags & AST_FLAG_DELIMITED_GROUP) != 0
    }

    /// Conservative O(1) hint: `false` guarantees no command/declarative/environment has an omitted trailing slot.
    #[inline(always)]
    pub fn may_have_omitted_arg_slot(&self) -> bool {
        (self.summary_flags & AST_FLAG_OMITTED_SLOT) != 0
    }

    /// Fast linear scan over all occupied `(NodeId, &Node)` entries, stopping early on `Break`.
    #[inline(always)]
    pub fn try_for_each_live_node<B>(
        &self,
        mut f: impl FnMut(NodeId, &Node) -> std::ops::ControlFlow<B>,
    ) -> std::ops::ControlFlow<B> {
        for (idx, slot) in self.slots.iter().enumerate() {
            if slot.is_occupied() {
                let id = NodeId {
                    index: idx as u32,
                    version: slot.version,
                };
                f(id, &slot.node)?;
            }
        }
        std::ops::ControlFlow::Continue(())
    }

    /// Visits a conservative superset of the requested class. Replacing or removing
    /// nodes can leave extra set bits; consumers must still check the node kind.
    pub fn try_for_each_candidate<B>(
        &self,
        kind: CandidateKind,
        mut f: impl FnMut(NodeId, &Node) -> std::ops::ControlFlow<B>,
    ) -> std::ops::ControlFlow<B> {
        if self.has_detached_roots() {
            return self.try_for_each_reachable_node_slow(&mut f);
        }
        for (block, masks) in self.masks.iter().enumerate() {
            let mut bits = masks.mask(kind);
            while bits != 0 {
                let index = block * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if let Some(slot) = self.slots.get(index)
                    && slot.is_occupied()
                {
                    f(
                        NodeId {
                            index: index as u32,
                            version: slot.version,
                        },
                        &slot.node,
                    )?;
                }
            }
        }
        std::ops::ControlFlow::Continue(())
    }

    /// Visit every node reachable from [`Self::root`], stopping early on `Break`.
    ///
    /// Uses a flat linear scan over occupied arena slots when there are no
    /// detached roots, falling back to a preorder traversal from the root
    /// otherwise.
    #[inline]
    pub fn try_for_each_reachable_node<B>(
        &self,
        mut f: impl FnMut(NodeId, &Node) -> std::ops::ControlFlow<B>,
    ) -> std::ops::ControlFlow<B> {
        if !self.has_detached_roots() {
            self.try_for_each_live_node(f)
        } else {
            self.try_for_each_reachable_node_slow(&mut f)
        }
    }

    #[cold]
    #[inline(never)]
    fn try_for_each_reachable_node_slow<B>(
        &self,
        f: &mut impl FnMut(NodeId, &Node) -> std::ops::ControlFlow<B>,
    ) -> std::ops::ControlFlow<B> {
        self.try_visit_preorder(self.root, &mut |id| f(id, self.node(id)))
    }

    /// Parser fast path: append a childless node directly to the dense arena.
    #[inline]
    pub(crate) fn parser_alloc_leaf(&mut self, node: Node) -> NodeId {
        self.record_node(self.slots.len(), &node);
        assert!(
            self.slots.len() < FREE_LIST_END as usize,
            "AST node count exceeds u32::MAX - 1"
        );
        let idx = self.slots.len() as u32;
        let version = NonZeroU32::MIN;
        self.slots.push(ArenaSlot {
            version,
            meta: 0,
            node,
        });
        self.parents.push(None);
        self.live_count += 1;
        NodeId {
            index: idx,
            version,
        }
    }

    /// Parser fast path: append a node and wire parent links for its direct children.
    #[inline]
    pub(crate) fn parser_alloc_node(&mut self, node: Node) -> NodeId {
        let id = self.parser_alloc_leaf(node);
        self.wire_children_parents(id);
        id
    }

    #[inline]
    pub(super) fn wire_children_parents(&mut self, id: NodeId) {
        let slots = &self.slots;
        let parents = &mut self.parents;
        Self::for_each_node_edge(&slots[id.index()].node, |child, slot| {
            parents[child.index()] = Some(CompactParentLink::new(id, slot));
        });
    }

    /// Parser fast path: install top-level children into the root slot (index 0).
    #[inline]
    pub(crate) fn parser_finish_root(&mut self, children: Vec<NodeId>) {
        let root = self.root;
        if let Node::Root { children: dst, .. } = &mut self.slots[root.index()].node {
            *dst = children;
        } else {
            unreachable!("slot 0 must be Node::Root");
        }
        self.wire_children_parents(root);
    }

    /// Parser fast path: discard all nodes allocated since `watermark`.
    #[inline]
    pub(crate) fn parser_truncate(&mut self, watermark: usize) {
        debug_assert!(watermark >= 1 && watermark <= self.slots.len());
        debug_assert_eq!(self.free_head, FREE_LIST_END);
        #[cfg(debug_assertions)]
        {
            for (idx, link) in self.parents[..watermark].iter().enumerate() {
                if let Some(raw_link) = link {
                    let parent_idx = raw_link.unpack().parent.index();
                    assert!(
                        parent_idx < watermark,
                        "parser_truncate({watermark}) would leave node {idx} pointing to truncated parent {parent_idx}"
                    );
                }
            }
        }
        self.masks.truncate(watermark.div_ceil(64));
        self.slots.truncate(watermark);
        self.parents.truncate(watermark);
        self.live_count = watermark;
    }

    /// Return the main root node of the AST.
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// `true` when any node in the arena is an `Error` placeholder.
    ///
    /// Scans the flat node storage directly, so this is a single allocation-free
    /// pass — unlike a tree walk through [`find`](Self::find), which allocates a
    /// child-edge vector at every visited node.
    pub fn contains_error(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.is_occupied() && matches!(slot.node, Node::Error { .. }))
    }

    /// Return the number of nodes currently stored in the arena.
    #[inline]
    pub(crate) fn node_count(&self) -> usize {
        self.live_count
    }

    /// Check whether `id` still exists in the arena.
    // FlattenGroups calls these accessors once per node. Keep them inline so the
    // Python cdylib leaves the call inside that walk.
    #[inline]
    pub fn contains(&self, id: NodeId) -> bool {
        self.slots
            .get(id.index())
            .is_some_and(|slot| slot.version == id.version)
    }

    /// Return the lightweight node kind for `id`.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    #[inline]
    pub fn kind(&self, id: NodeId) -> NodeKind {
        self.node(id).kind()
    }

    /// Borrow the full node data for `id`.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    // See `contains`: keep the per-node borrow in the FlattenGroups walk.
    #[inline(always)]
    pub fn node(&self, id: NodeId) -> &Node {
        match self.slots.get(id.index()) {
            Some(slot) if slot.version == id.version => &slot.node,
            _ => invalid_node_id(),
        }
    }

    /// Non-panicking node borrow; returns `None` if `id` is invalid.
    #[inline]
    pub fn node_opt(&self, id: NodeId) -> Option<&Node> {
        let slot = self.slots.get(id.index())?;
        (slot.version == id.version).then_some(&slot.node)
    }

    /// Non-panicking mutable borrow of a [`Node::Text`] payload.
    ///
    /// Returns `None` if `id` is invalid or does not refer to a [`Node::Text`].
    #[inline]
    pub fn text_mut(&mut self, id: NodeId) -> Option<&mut AstStr> {
        let slot = self.slots.get_mut(id.index())?;
        if slot.version != id.version {
            return None;
        }
        match &mut slot.node {
            Node::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Switch an existing brace group between [`GroupKind::Explicit`] and
    /// [`GroupKind::Implicit`] in place without changing edges or summary flags.
    ///
    /// # Panics
    ///
    /// Panics if `kind` is not `Explicit` or `Implicit`, if `id` is invalid, or
    /// if `id` does not refer to an `Explicit` or `Implicit` [`Node::Group`].
    #[inline]
    pub fn set_brace_group_kind(&mut self, id: NodeId, kind: GroupKind) {
        assert!(
            matches!(kind, GroupKind::Explicit | GroupKind::Implicit),
            "set_brace_group_kind requires GroupKind::Explicit or GroupKind::Implicit"
        );
        match self.node_mut(id) {
            Node::Group {
                kind: current @ (GroupKind::Explicit | GroupKind::Implicit),
                ..
            } => *current = kind,
            _ => panic!("set_brace_group_kind expects an Explicit or Implicit Group node"),
        }
    }

    /// Whether `id` is currently tracked as a detached root.
    #[inline]
    pub fn is_detached_root(&self, id: NodeId) -> bool {
        self.slots
            .get(id.index())
            .is_some_and(|slot| slot.version == id.version && slot.is_detached_root())
    }

    /// Return the parent link for `id`, if the node is attached.
    ///
    /// Root, detached roots, and invalid or removed IDs return `None`. Callers
    /// that need to distinguish a valid detached root from an invalid ID should
    /// check [`Ast::contains`] first.
    // See `contains`: keep the per-node parent lookup in the FlattenGroups walk.
    #[inline(always)]
    pub fn parent(&self, id: NodeId) -> Option<ParentLink> {
        let idx = id.index();
        if self
            .slots
            .get(idx)
            .is_some_and(|slot| slot.version == id.version)
        {
            self.parents[idx].map(CompactParentLink::unpack)
        } else {
            None
        }
    }

    /// Return the parent node ID for `id`, if attached.
    ///
    /// See [`Ast::parent`] for the `None` cases.
    pub fn parent_id(&self, id: NodeId) -> Option<NodeId> {
        self.parent(id).map(|link| link.parent)
    }

    /// Return the slot occupied by `id` in its parent, if attached.
    ///
    /// See [`Ast::parent`] for the `None` cases.
    pub fn slot(&self, id: NodeId) -> Option<Slot> {
        self.parent(id).map(|link| link.slot)
    }

    /// Return the direct children of a root/group node.
    ///
    /// Other node kinds return an empty slice.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    // See `contains`: keep the per-node child slice in the FlattenGroups walk.
    #[inline]
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        match self.node(id) {
            Node::Root { children, .. } | Node::Group { children, .. } => children,
            _ => &[],
        }
    }

    /// Return the argument slots owned by a command-like node.
    ///
    /// Non-command-like nodes return an empty slice.
    ///
    /// # Panics
    ///
    /// Panics if `id` is invalid.
    pub fn arg_slots(&self, id: NodeId) -> &[ArgumentSlot] {
        self.node(id).arg_slots()
    }

    #[inline]
    pub(super) fn node_mut(&mut self, id: NodeId) -> &mut Node {
        let slot = self.slots.get_mut(id.index()).expect("Invalid NodeId");
        assert!(slot.version == id.version, "Invalid NodeId");
        &mut slot.node
    }

    #[inline]
    pub(super) fn mark_detached_root(&mut self, id: NodeId) {
        let slot = &mut self.slots[id.index()];
        if !slot.is_detached_root() {
            slot.meta |= DETACHED_ROOT_FLAG;
            self.detached_count += 1;
        }
    }

    #[inline]
    pub(super) fn clear_detached_root(&mut self, id: NodeId) {
        let slot = &mut self.slots[id.index()];
        if slot.is_detached_root() {
            slot.meta &= !DETACHED_ROOT_FLAG;
            self.detached_count -= 1;
        }
    }

    #[inline]
    pub(super) fn adopt_child(&mut self, parent: NodeId, child: NodeId, slot: Slot) {
        self.clear_detached_root(child);
        self.parents[child.index()] = Some(CompactParentLink::new(parent, slot));
    }

    #[inline]
    pub(super) fn release_child_as_detached_root(&mut self, child: NodeId) {
        self.parents[child.index()] = None;
        self.mark_detached_root(child);
    }

    pub(super) fn reindex_group_children(&mut self, parent: NodeId, start: usize) {
        let slots = &self.slots;
        let parents = &mut self.parents;
        let children = match &slots[parent.index()].node {
            Node::Root { children, .. } | Node::Group { children, .. } => children,
            _ => panic!("Parent is not a root/group node"),
        };

        // Group child slots store indices, so every insertion / removal requires
        // rewriting the suffix of the parent link table.
        for (offset, &child) in children[start..].iter().enumerate() {
            parents[child.index()] = Some(CompactParentLink::new(
                parent,
                Slot::GroupChild(start + offset),
            ));
        }
    }
}
