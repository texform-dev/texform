//! Segment collection into leaves and structured source units.

use super::Pass;
use super::helpers::{
    attribute_needs_local_declarative, axis_bit, capture_hazard, empty_implicit_group,
    has_direct_declarative_marker, inherited_for_child_mode, is_brace_group, is_empty_body,
    is_plain_whitespace_node, is_same_mode_prefix, mandatory_content_arg, next_after_unknown,
    vanishes,
};
use super::list_cx::{
    Boundary, BraketBars, ListCx, ListEdges, ListKind, is_separator_like, subtree_has_bar,
};
use super::model::AttributeState;
use super::table::{
    AttributeEntry, lookup_declarative_at, lookup_prefix_at, lookup_prefix_for_content_mode,
};
use super::traverse::{process_container, process_slot, visit_node};
use crate::ast::{Ast, ContentMode, GroupKind, Node, NodeId};

/// A normalized node in a list, with the state of the list at that node.
#[derive(Clone, Copy, Debug)]
pub(super) struct Leaf {
    pub(super) node: NodeId,
    pub(super) state: AttributeState,
    /// Bits of the prefix axes that explicit attributes inside the node set for
    /// every visible atom, so an outer wrapper on that axis has no effect.
    pub(super) covered: u8,
    /// An uncertain boundary or math whitespace: emitted in place, never inside
    /// a new wrapper.
    pub(super) barrier: bool,
}

impl Leaf {
    pub(super) const fn new(node: NodeId, state: AttributeState, covered: u8) -> Self {
        Self {
            node,
            state,
            covered,
            barrier: false,
        }
    }
}

/// A source unit: a same-mode prefix wrapper or a brace group holding a
/// declarative. Its body stays structured until the emitter decides whether
/// to splice it into the enclosing list.
#[derive(Debug)]
pub(super) struct Unit {
    /// State of the enclosing list before the unit.
    pub(super) outer: AttributeState,
    pub(super) items: Vec<Item>,
    /// Whether splicing the unit before more content would leak a value
    /// without a prefix form (see [`Unit::new`]).
    pub(super) leaks: bool,
}

impl Unit {
    /// A unit leaks when a value without a prefix form, exposed at its top
    /// level once it is spliced before more content, differs from `outer`.
    /// Spliced before more content, a nested unit is followed by more content
    /// too: a leaking one stays enclosed and only exposes its own outer state,
    /// as the next pass reads it.
    fn new(outer: AttributeState, items: Vec<Item>, mode: ContentMode) -> Self {
        let leaks = exposes_leak(&items, outer, mode);
        Self {
            outer,
            items,
            leaks,
        }
    }
}

fn state_leaks(state: AttributeState, reference: AttributeState, mode: ContentMode) -> bool {
    AttributeState::axis_order(mode).iter().any(|&attr| {
        let value = state.get(attr);
        value != reference.get(attr)
            && value.is_none_or(|value| attribute_needs_local_declarative(attr, value, mode))
    })
}

fn exposes_leak(items: &[Item], reference: AttributeState, mode: ContentMode) -> bool {
    items.iter().any(|item| match item {
        Item::Leaf(leaf) => state_leaks(leaf.state, reference, mode),
        Item::Unit(unit) if unit.leaks => state_leaks(unit.outer, reference, mode),
        Item::Unit(unit) => exposes_leak(&unit.items, reference, mode),
    })
}

#[derive(Debug)]
pub(super) enum Item {
    Leaf(Leaf),
    Unit(Unit),
}

impl Item {
    fn state(&self) -> AttributeState {
        match self {
            Item::Leaf(leaf) => leaf.state,
            Item::Unit(unit) => unit.outer,
        }
    }
}

fn for_each_leaf(items: &[Item], f: &mut impl FnMut(&Leaf) -> bool) -> bool {
    items.iter().any(|item| match item {
        Item::Leaf(leaf) => f(leaf),
        Item::Unit(unit) => for_each_leaf(&unit.items, f),
    })
}

fn last_leaf(items: &[Item]) -> Option<&Leaf> {
    match items.last()? {
        Item::Leaf(leaf) => Some(leaf),
        Item::Unit(unit) => last_leaf(&unit.items),
    }
}

/// Collect a detached segment starting from `start`. `classes` marks the
/// uncertain boundaries of a list; unit bodies have none.
#[allow(clippy::too_many_arguments)]
pub(super) fn collect(
    ast: &mut Ast,
    nodes: &[NodeId],
    classes: Option<&[Option<Boundary>]>,
    start: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    env: Option<NodeId>,
    pass: &mut Pass<'_>,
) -> (Vec<Item>, AttributeState) {
    let mut items = Vec::with_capacity(nodes.len());
    let mut state = start;
    let mut after_unknown = false;
    for (index, &node) in nodes.iter().enumerate() {
        if classes.is_some_and(|classes| classes[index] == Some(Boundary::Uncertain)) {
            items.push(Item::Leaf(Leaf {
                barrier: true,
                ..Leaf::new(node, state, 0)
            }));
            after_unknown = false;
            continue;
        }
        if vanishes(ast, node, state, mode)
            && removal_creates_hazard(
                ast,
                state,
                mode,
                last_leaf(&items),
                &nodes[index + 1..],
                env,
                pass,
            )
        {
            after_unknown = false;
            items.push(Item::Leaf(Leaf::new(node, state, 0)));
            continue;
        }
        // Brace groups immediately following an unknown command may be its
        // unattached arguments; keep their braces and reset inherited
        // attributes fail-closed inside them.
        if after_unknown && is_brace_group(ast, node) {
            visit_node(ast, node, state.with_mode_reset(mode), mode, cx, pass);
            items.push(Item::Leaf(Leaf::new(node, state, 0)));
            continue;
        }
        after_unknown = next_after_unknown(ast, node, after_unknown);
        collect_node(ast, node, &mut state, mode, cx, env, pass, &mut items);
    }
    (items, state)
}

#[allow(clippy::too_many_arguments)]
fn collect_node(
    ast: &mut Ast,
    node: NodeId,
    state: &mut AttributeState,
    mode: ContentMode,
    cx: ListCx,
    env: Option<NodeId>,
    pass: &mut Pass<'_>,
    items: &mut Vec<Item>,
) {
    if !pass.is_relevant(node) {
        items.push(Item::Leaf(Leaf::new(
            node,
            *state,
            covered_axes(ast, node, mode),
        )));
        return;
    }
    if let Some(entry) = lookup_declarative_at(ast, node, mode) {
        consume_declarative(ast, node, state, entry, pass);
        return;
    }
    if let Some(entry) = lookup_prefix_at(ast, node, mode)
        && mandatory_content_arg(ast, node).is_some()
    {
        items.push(prefix_unit(ast, node, entry, *state, mode, cx, pass));
        return;
    }
    if let Some(found) = lookup_prefix_for_content_mode(ast, node, mode) {
        let entry = found.0;
        if lower_cross_mode_prefix(ast, node, found, *state, mode, cx, pass) {
            pass.mark_changed();
            pass.lower_attributes(|report| {
                report.record_consumed_prefix(entry.set);
                report.record_redundant_prefix(entry.set);
            });
            ast.remove_detached(node);
        } else {
            items.push(Item::Leaf(Leaf::new(node, *state, 0)));
        }
        return;
    }
    if is_brace_group(ast, node) && has_direct_declarative_marker(ast, node, mode) {
        let last = last_leaf(items).map(|leaf| leaf.node);
        let unit = group_unit(ast, node, *state, mode, cx, last, env, pass);
        items.push(unit);
        return;
    }
    visit_node(ast, node, *state, mode, cx, pass);
    items.push(Item::Leaf(Leaf::new(
        node,
        *state,
        covered_axes(ast, node, mode),
    )));
}

/// Normalize the body of the cross-mode prefix `node`, which is opaque to its
/// list: the body is read in its own mode from that mode's reset baseline.
/// Returns whether the body ended up empty, so the prefix vanishes.
fn lower_cross_mode_prefix(
    ast: &mut Ast,
    node: NodeId,
    (entry, child_mode): (&'static AttributeEntry, ContentMode),
    state: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    pass: &mut Pass<'_>,
) -> bool {
    let body = collapse_prefix_body(ast, node, pass);
    let mut inner = inherited_for_child_mode(state, mode, child_mode);
    inner.set(entry.set);
    let body_cx = cx.with_kind(ListKind::CommandArg);
    process_slot(
        ast,
        body,
        inner,
        child_mode,
        body_cx,
        ListEdges::default(),
        pass,
    );
    let (body, _) = mandatory_content_arg(ast, node).expect("prefix body is attached");
    is_empty_body(ast, body)
}

fn consume_declarative(
    ast: &mut Ast,
    node: NodeId,
    state: &mut AttributeState,
    entry: &'static AttributeEntry,
    pass: &mut Pass<'_>,
) {
    pass.mark_changed();
    pass.lower_attributes(|report| report.record_consumed_declarative(entry.set));
    if !state.set(entry.set) {
        pass.lower_attributes(|report| report.record_redundant_declarative(entry.set));
    }
    ast.remove_detached(node);
}

/// A unit whose body would be unsafe to splice: it holds a separator or an
/// infix at its top level, or an active braket delimiter at any depth. Such a
/// unit keeps its wrapper or braces and is only normalized inside.
pub(super) fn is_frozen_unit(
    ast: &Ast,
    node: NodeId,
    body: &[NodeId],
    mode: ContentMode,
    bars: BraketBars,
) -> bool {
    mode == ContentMode::Math
        && (body.iter().any(|&child| is_separator_like(ast, child))
            || subtree_has_bar(ast, node, bars))
}

/// Collapse the brace layers directly nested in a prefix argument, which the
/// argument's own scope already encloses, and return the body.
///
/// A layer that [`group_structures_wrapper_body`] keeps stays. In particular,
/// lifting a separator to the argument's top level would freeze the prefix,
/// while the next pass would no longer see the separator once the layer is
/// normalized into a nested wrapper.
fn collapse_prefix_body(ast: &mut Ast, prefix: NodeId, pass: &mut Pass<'_>) -> NodeId {
    let (mut body, _) =
        mandatory_content_arg(ast, prefix).expect("registered prefix should have a body");
    while is_brace_group(ast, body) {
        let [child] = ast.children(body) else {
            break;
        };
        let child = *child;
        if !is_brace_group(ast, child) || group_structures_wrapper_body(ast, child) {
            break;
        }
        pass.mark_changed();
        ast.detach_children_range(body, 0..1);
        ast.replace_content_child(body, child);
        ast.remove_detached(body);
        body = child;
    }
    body
}

/// Whether the brace group `group`, as the whole body of a prefix wrapper,
/// keeps its braces: its children hold a separator, or, beside other content,
/// a same-mode prefix wrapper or a brace group holding a declarative.
/// A separator lifted to the wrapper's top level would freeze the wrapper.
/// The other children, read as the wrapper's own list, would split the
/// wrapper or end up last in it and splice, so the group stays a unit of its
/// own (`\rm{\mathsf x .}` becomes `\mathrm{{\mathsf{x} .}}`). A group whose
/// own declaratives would then reach the end of the wrapper reads the same
/// either way (`\mathbf{{\Large b}}` becomes `\mathbf{\Large b}`).
pub(super) fn group_structures_wrapper_body(ast: &Ast, group: NodeId) -> bool {
    let Node::Group { mode, .. } = *ast.node(group) else {
        return false;
    };
    let children = ast.children(group);
    children.iter().any(|&child| {
        is_separator_like(ast, child)
            || (children.len() > 1
                && (is_same_mode_prefix(ast, child, mode)
                    || (is_brace_group(ast, child)
                        && has_direct_declarative_marker(ast, child, mode))))
    })
}

/// Turn the detached same-mode prefix `prefix`, read under `outer`, into a
/// unit, or into a leaf when its body must stay in place.
fn prefix_unit(
    ast: &mut Ast,
    prefix: NodeId,
    entry: &'static AttributeEntry,
    outer: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    pass: &mut Pass<'_>,
) -> Item {
    let mut inner = outer;
    inner.set(entry.set);
    let body = collapse_prefix_body(ast, prefix, pass);
    let body_nodes = if is_brace_group(ast, body) {
        ast.children(body).to_vec()
    } else {
        vec![body]
    };
    if is_frozen_unit(ast, body, &body_nodes, mode, cx.bars) {
        let body_cx = cx.with_kind(ListKind::CommandArg);
        process_slot(ast, body, inner, mode, body_cx, ListEdges::default(), pass);
        return Item::Leaf(Leaf::new(prefix, outer, covered_axes(ast, prefix, mode)));
    }

    pass.mark_changed();
    pass.lower_attributes(|report| report.record_consumed_prefix(entry.set));
    let nodes = take_body(ast, prefix, body_nodes, mode);
    let body_cx = cx.with_kind(ListKind::Plain);
    let (items, final_state) = collect(ast, &nodes, None, inner, mode, body_cx, None, pass);
    record_trailing_empty_segment(&items, final_state, inner, mode, pass);
    let set = entry.set;
    let carried = outer.get(set.attr()) != Some(set.value())
        && for_each_leaf(&items, &mut |leaf| {
            leaf.state.get(set.attr()) == Some(set.value())
        });
    if !carried {
        pass.lower_attributes(|report| report.record_redundant_prefix(set));
    }
    Item::Unit(Unit::new(outer, items, mode))
}

/// Detach `exposed`, the nodes that the body of the detached wrapper
/// `wrapper` exposes (the body's children, or the body itself), and remove
/// the wrapper.
fn take_body(
    ast: &mut Ast,
    wrapper: NodeId,
    exposed: Vec<NodeId>,
    mode: ContentMode,
) -> Vec<NodeId> {
    let (body, _) = mandatory_content_arg(ast, wrapper).expect("wrapper body");
    let placeholder = empty_implicit_group(ast, mode);
    ast.replace_content_child(body, placeholder);
    let nodes = if exposed == [body] {
        exposed
    } else {
        let nodes = ast.detach_children_range(body, 0..exposed.len());
        ast.remove_detached(body);
        nodes
    };
    ast.remove_detached(wrapper);
    nodes
}

/// Turn the detached brace group `group` holding a declarative, read under
/// `outer`, into a unit, or into a leaf when it must stay in place.
#[allow(clippy::too_many_arguments)]
fn group_unit(
    ast: &mut Ast,
    group: NodeId,
    outer: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    prev: Option<NodeId>,
    env: Option<NodeId>,
    pass: &mut Pass<'_>,
) -> Item {
    let children = ast.children(group).to_vec();
    let group_cx = cx.with_kind(ListKind::Plain);
    let frozen = is_frozen_unit(ast, group, &children, mode, cx.bars)
        || capture_hazard(ast, pass, mode, prev.iter(), env, children.iter());
    if frozen {
        process_container(ast, group, outer, mode, group_cx, pass);
        // An ordinary group holding a single same-mode prefix wrapper renders
        // as that wrapper.
        if let [only] = *ast.children(group)
            && is_same_mode_prefix(ast, only, mode)
            && !capture_hazard(ast, pass, mode, prev.iter(), env, std::iter::once(&only))
        {
            pass.mark_changed();
            ast.detach_children_range(group, 0..1);
            ast.remove_detached(group);
            return Item::Leaf(Leaf::new(only, outer, covered_axes(ast, only, mode)));
        }
        return Item::Leaf(Leaf::new(group, outer, covered_axes(ast, group, mode)));
    }

    pass.mark_changed();
    let nodes = ast.detach_children_range(group, 0..children.len());
    let (items, final_state) = collect(ast, &nodes, None, outer, mode, group_cx, None, pass);
    record_trailing_empty_segment(&items, final_state, outer, mode, pass);
    if items.is_empty() {
        // A group left empty keeps its braces: `{\bf}` stays `{}`.
        return Item::Leaf(Leaf::new(group, outer, 0));
    }
    ast.remove_detached(group);
    Item::Unit(Unit::new(outer, items, mode))
}

pub(super) fn record_trailing_empty_segment(
    items: &[Item],
    final_state: AttributeState,
    start: AttributeState,
    mode: ContentMode,
    pass: &mut Pass<'_>,
) {
    let segment_state = items.last().map_or(start, Item::state);
    if !final_state.diff_axes(segment_state, mode).is_empty() {
        pass.lower_attributes(|report| report.eliminated_empty_segments += 1);
    }
}

/// Whether removing a vanishing node between `last` and `after` would create
/// a boundary hazard. At the start of an environment body, the environment
/// is the reader. A neighbor with another state is emitted in another segment
/// and its wrapper separates the two. `after` is checked as an open-ended
/// list: the rebuilt children may regroup it into segments, so what follows
/// its last node is not known here.
fn removal_creates_hazard(
    ast: &Ast,
    state: AttributeState,
    mode: ContentMode,
    last: Option<&Leaf>,
    after: &[NodeId],
    env: Option<NodeId>,
    pass: &Pass<'_>,
) -> bool {
    match last {
        Some(last) if last.state != state => false,
        _ => {
            let before = last.map(|leaf| &leaf.node).into_iter();
            capture_hazard(ast, pass, mode, before, env, after.iter())
        }
    }
}

/// Prefix axes on which explicit attributes inside `node` govern every
/// visible atom. Subtrees with an unknown or reset baseline and empty
/// subtrees cover nothing.
pub(super) fn covered_axes(ast: &Ast, node: NodeId, mode: ContentMode) -> u8 {
    match ast.node(node) {
        Node::Command { .. } => {
            let Some(entry) = lookup_prefix_at(ast, node, mode) else {
                return 0;
            };
            match mandatory_content_arg(ast, node) {
                Some((body, _)) if !is_empty_body(ast, body) => {
                    axis_bit(entry.set.attr()) | covered_axes(ast, body, mode)
                }
                _ => 0,
            }
        }
        Node::Group {
            kind: GroupKind::Explicit | GroupKind::Implicit,
            mode: group_mode,
            children,
        } if *group_mode == mode => {
            let mut covered = u8::MAX;
            let mut visible = false;
            for &child in children {
                if lookup_declarative_at(ast, child, mode).is_some()
                    || is_plain_whitespace_node(ast, child)
                {
                    continue;
                }
                visible = true;
                covered &= covered_axes(ast, child, mode);
            }
            if visible { covered } else { 0 }
        }
        Node::Scripted {
            base,
            subscript,
            superscript,
        } => [Some(*base), *subscript, *superscript]
            .into_iter()
            .flatten()
            .fold(u8::MAX, |covered, part| {
                covered & covered_axes(ast, part, mode)
            }),
        _ => 0,
    }
}
