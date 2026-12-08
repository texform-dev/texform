//! AST traversal, list planning, in-place visiting, and list rebuilding.

use super::Pass;
use super::collect::{collect, covered_axes, is_frozen_unit, record_trailing_empty_segment};
use super::emit::emit_items;
use super::helpers::{
    axis_bit, content_slot_mode, empty_implicit_group, inherited_for_content_slot, is_brace_group,
    is_direct_attribute_node, is_empty_body, is_empty_brace_group, is_plain_whitespace_node,
    next_after_unknown,
};
use super::list_cx::{
    Boundary, BraketBars, ListCx, ListEdges, ListKind, braket_bars, classify_list, classify_step,
    infix_of, list_kind,
};
use super::model::{Attr, AttrValue, AttributeSet, AttributeState};
use super::table::{lookup_declarative_at, lookup_prefix_at, lookup_target, new_declarative_node};
use crate::ast::{ArgumentKind, ArgumentValue, Ast, ContentMode, GroupKind, Node, NodeId, Slot};

/// Normalize the subtree at `node`, a list child, under `state`. `cx` is the
/// context of the list holding `node`.
pub(super) fn visit_node(
    ast: &mut Ast,
    node: NodeId,
    state: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    pass: &mut Pass<'_>,
) {
    if !pass.is_relevant(node) {
        return;
    }
    if let Some(infix) = infix_of(ast, node) {
        // A segment container is transparent: its `Infix` belongs to the
        // enclosing list.
        process_infix(ast, infix, state, cx, pass);
        return;
    }
    match ast.node(node) {
        Node::Root { mode, .. } | Node::Group { mode, .. } => {
            let mode = *mode;
            let kind = list_kind(ast, node, None, cx.kind);
            process_container(ast, node, state, mode, cx.with_kind(kind), pass);
        }
        _ => canonicalize_content_slots(ast, node, state, mode, cx.bars, pass),
    }
}

fn canonicalize_content_slots(
    ast: &mut Ast,
    parent: NodeId,
    inherited: AttributeState,
    parent_mode: ContentMode,
    bars: BraketBars,
    pass: &mut Pass<'_>,
) {
    let base = pass.edges_buf.len();
    ast.push_edges(parent, pass.edges_buf);
    let end = pass.edges_buf.len();
    let bars = bars.max(braket_bars(ast, parent, pass.parse_ctx));
    for i in base..end {
        let (child, slot) = pass.edges_buf[i];
        if matches!(slot, Slot::InfixLeft | Slot::InfixRight) {
            continue;
        }
        let Some(child_mode) = content_slot_mode(ast, parent, slot) else {
            continue;
        };
        let child_inherited =
            inherited_for_content_slot(ast, parent, inherited, parent_mode, child_mode, slot);
        let kind = match slot {
            Slot::Argument(_) => ListKind::CommandArg,
            Slot::EnvBody => ListKind::EnvBody,
            _ => ListKind::Plain,
        };
        let cx = ListCx {
            kind,
            bars,
            row_start: true,
        };
        let edges = ListEdges {
            env: matches!(slot, Slot::EnvBody).then_some(parent),
            ..ListEdges::default()
        };
        process_slot(ast, child, child_inherited, child_mode, cx, edges, pass);
    }
    pass.edges_buf.truncate(base);
}

/// Normalize both operands of `infix`, which sits in a list with context `cx`
/// and running state `state`.
///
/// Only the math font flows from the enclosing list into the operands, and
/// from the left operand into the right one: `{\rm a \over b}` sets both `a`
/// and `b` upright. Style and size reset in both operands, because the
/// numerator and denominator change style implicitly.
fn process_infix(
    ast: &mut Ast,
    infix: NodeId,
    state: AttributeState,
    cx: ListCx,
    pass: &mut Pass<'_>,
) {
    // The infix's own content arguments, if any, are fail-closed.
    canonicalize_content_slots(ast, infix, state, ContentMode::Math, cx.bars, pass);
    let base = AttributeState {
        math_font: state.math_font,
        ..state.with_mode_reset(ContentMode::Math)
    };
    let operand_cx = ListCx {
        row_start: false,
        ..cx
    };
    let Node::Infix { left, .. } = ast.node(infix) else {
        unreachable!("infix_of returns infix nodes");
    };
    let left = *left;
    // The source font at the end of the left operand's own list carries into
    // the right operand, whatever form the left operand takes after lowering.
    let end_font = operand_end_font(ast, left, state.math_font);
    let edges = ListEdges::default();
    process_slot(ast, left, base, ContentMode::Math, operand_cx, edges, pass);
    let Node::Infix { right, .. } = ast.node(infix) else {
        unreachable!("infix_of returns infix nodes");
    };
    let right = *right;
    let edges = ListEdges {
        lead: end_font.filter(|_| end_font != state.math_font),
        ..edges
    };
    process_slot(ast, right, base, ContentMode::Math, operand_cx, edges, pass);
}

/// The math font in effect after the top-level declaratives of an infix
/// operand. Brace groups in the operand keep their declaratives local.
fn operand_end_font(ast: &Ast, operand: NodeId, start: Option<AttrValue>) -> Option<AttrValue> {
    let nodes: &[NodeId] = match ast.node(operand) {
        Node::Group {
            kind: GroupKind::Implicit,
            children,
            ..
        } => children,
        _ => std::slice::from_ref(&operand),
    };
    nodes.iter().fold(start, |font, &node| {
        match lookup_declarative_at(ast, node, ContentMode::Math) {
            Some(entry) if entry.set.attr() == Attr::MathFont => Some(entry.set.value()),
            _ => font,
        }
    })
}

/// Normalize `child`, the content of a slot, under `base`.
///
/// An implicit group in an argument, environment body, or infix operand slot
/// is the slot's own list; any other content is a one-node list.
pub(super) fn process_slot(
    ast: &mut Ast,
    child: NodeId,
    base: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    edges: ListEdges,
    pass: &mut Pass<'_>,
) {
    let lead = edges.lead;
    if lead.is_none() && !pass.is_relevant(child) {
        return;
    }
    let slot = ast.slot(child).expect("slot content is attached");
    // An explicit group that fills an argument slot directly prints as the
    // slot's own braces, so it reparses as the slot's list.
    let owner = (matches!(slot, Slot::EnvBody)
        || match ast.node(child) {
            Node::Group {
                kind: GroupKind::Implicit,
                ..
            } => matches!(slot, Slot::Argument(_) | Slot::InfixLeft | Slot::InfixRight),
            Node::Group {
                kind: GroupKind::Explicit,
                ..
            } => matches!(slot, Slot::Argument(_)),
            _ => false,
        })
    .then_some(child);

    let source = match owner {
        Some(group) => InPlaceSource::Children(group),
        None => InPlaceSource::Single(child),
    };
    let nodes = source.as_slice(ast);
    // Single-child explicit/implicit slot groups (outside EnvBody) are
    // unwrapped by `Plan::Rebuild`, so disallow the in-place fast path there.
    let allow_canonical_prefix_fast_path =
        owner.is_none() || matches!(slot, Slot::EnvBody) || nodes.len() != 1;
    let plan = plan_list(
        ast,
        nodes,
        base,
        mode,
        cx,
        lead.is_some(),
        allow_canonical_prefix_fast_path,
        pass,
    );

    match plan {
        Plan::InPlace { fallback } => {
            let start = edges.start(base);
            visit_in_place_nodes(ast, source, start, mode, cx, fallback, pass);
            if fallback && let Some(font) = lead {
                materialize_lead_font(ast, child, font, pass);
            }
        }
        Plan::Rebuild => {
            let nodes = match owner {
                Some(group) => ast.children(group).to_vec(),
                None => vec![child],
            };
            let (current, detached) = match owner {
                Some(group) => (group, ast.detach_children_range(group, 0..nodes.len())),
                None => {
                    let placeholder = empty_implicit_group(ast, mode);
                    ast.replace_content_child(child, placeholder);
                    (placeholder, nodes.clone())
                }
            };
            let rebuilt = rebuild_list(ast, detached, base, mode, cx, edges, pass);
            if rebuilt != nodes {
                pass.mark_changed();
            }
            let replacement = match owner {
                // A lone brace group stays inside the slot's own group: the
                // serializer prints the slot braces only once, so dropping the
                // slot group would also drop the inner scope.
                Some(group)
                    if matches!(slot, Slot::EnvBody)
                        || rebuilt.len() != 1
                        || is_brace_group(ast, rebuilt[0]) =>
                {
                    let removed = ast.replace_children(group, rebuilt);
                    debug_assert!(removed.is_empty());
                    return;
                }
                _ => slot_replacement(ast, rebuilt, slot, mode, pass),
            };
            if replacement != child {
                pass.mark_changed();
            }
            ast.replace_content_child(current, replacement);
            ast.remove_detached(current);
        }
    }
}

/// The content of a slot that receives `nodes`.
///
/// A script base never holds a bare `Scripted` node or a sequence, so they are
/// wrapped in an explicit group (`{x_0}^s`); FlattenGroups keeps that group.
/// Other slots take a single node directly and an implicit group otherwise.
fn slot_replacement(
    ast: &mut Ast,
    nodes: Vec<NodeId>,
    slot: Slot,
    mode: ContentMode,
    pass: &mut Pass<'_>,
) -> NodeId {
    let explicit = matches!(slot, Slot::ScriptBase)
        && (nodes.len() > 1
            || nodes
                .first()
                .is_some_and(|&node| matches!(ast.node(node), Node::Scripted { .. })));
    if !explicit && nodes.len() == 1 {
        return nodes[0];
    }
    pass.mark_changed();
    ast.new_node(Node::Group {
        children: nodes,
        kind: if explicit {
            GroupKind::Explicit
        } else {
            GroupKind::Implicit
        },
        mode,
    })
}

/// Restate `font` at the start of a right infix operand that kept its source
/// form, so the declaration from the left operand still governs it when a
/// later rewrite splits the infix (`{\rm a \over b \newline c}` keeps `\rm b`).
fn materialize_lead_font(ast: &mut Ast, operand: NodeId, font: AttrValue, pass: &mut Pass<'_>) {
    let set = AttributeSet::new(Attr::MathFont, font);
    let Some(target) = lookup_target(Attr::MathFont, font, ContentMode::Math) else {
        return;
    };
    // A fallback needs an uncertain boundary and content after it, so the
    // operand is a group.
    if !matches!(ast.node(operand), Node::Group { .. }) {
        return;
    }
    let restated = ast.children(operand).first().is_some_and(|&first| {
        lookup_declarative_at(ast, first, ContentMode::Math).is_some_and(|entry| entry.set == set)
    });
    if restated {
        return;
    }
    let declarative = new_declarative_node(ast, target.declarative);
    ast.insert_child(operand, 0, declarative);
    pass.lower_attributes(|report| report.record_emitted_declarative(set));
    pass.mark_changed();
}

pub(super) fn process_container(
    ast: &mut Ast,
    container: NodeId,
    base: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    pass: &mut Pass<'_>,
) {
    if ast.children(container).is_empty() {
        return;
    }
    match plan_list(
        ast,
        ast.children(container),
        base,
        mode,
        cx,
        false,
        true,
        pass,
    ) {
        Plan::InPlace { fallback } => {
            visit_in_place_nodes(
                ast,
                InPlaceSource::Children(container),
                base,
                mode,
                cx,
                fallback,
                pass,
            );
        }
        Plan::Rebuild => {
            let children = ast.children(container).to_vec();
            let detached = ast.detach_children_range(container, 0..children.len());
            let rebuilt = rebuild_list(ast, detached, base, mode, cx, ListEdges::default(), pass);
            if rebuilt != children {
                pass.mark_changed();
            }
            let removed = ast.replace_children(container, rebuilt);
            debug_assert!(removed.is_empty());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    /// Keep the list's own children; only normalize inside them. `fallback`
    /// means a declarative scope crosses an uncertain boundary.
    InPlace { fallback: bool },
    /// Collect and re-emit the list.
    Rebuild,
}

#[derive(Clone, Copy)]
enum InPlaceSource {
    Children(NodeId),
    Single(NodeId),
}

impl InPlaceSource {
    fn as_slice<'a>(&'a self, ast: &'a Ast) -> &'a [NodeId] {
        match self {
            Self::Children(container) => ast.children(*container),
            Self::Single(node) => std::slice::from_ref(node),
        }
    }
}

fn visit_in_place_nodes(
    ast: &mut Ast,
    source: InPlaceSource,
    start: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    fallback: bool,
    pass: &mut Pass<'_>,
) {
    let buf_base = pass.nodes_buf.len();
    if !fallback && !pass.has_declaratives && base_is_clear_for_mode(start, mode) {
        for &c in source.as_slice(ast) {
            if pass.has_relevant_descendant(c) {
                pass.nodes_buf.push(c);
            }
        }
        let end = pass.nodes_buf.len();
        for i in buf_base..end {
            let n = pass.nodes_buf[i];
            visit_node(ast, n, start, mode, cx, pass);
        }
    } else {
        pass.nodes_buf.extend_from_slice(source.as_slice(ast));
        visit_in_place_buf(ast, buf_base, start, mode, cx, fallback, pass);
    }
    pass.nodes_buf.truncate(buf_base);
}

fn base_is_clear_for_mode(base: AttributeState, mode: ContentMode) -> bool {
    AttributeState::axis_order(mode)
        .iter()
        .all(|&attr| base.get(attr).is_none())
}

#[allow(clippy::too_many_arguments)]
fn plan_list(
    ast: &Ast,
    nodes: &[NodeId],
    base: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    lead: bool,
    allow_canonical_prefix_fast_path: bool,
    pass: &Pass<'_>,
) -> Plan {
    if (lead || pass.has_declaratives) && crosses_uncertain_boundary(ast, nodes, mode, cx, lead) {
        return Plan::InPlace { fallback: true };
    }
    if lead {
        return Plan::Rebuild;
    }
    let mut has_direct = false;
    for &node in nodes {
        if pass.is_relevant(node) && is_direct_attribute_node(ast, node, mode) {
            has_direct = true;
            break;
        }
    }
    if !has_direct {
        return Plan::InPlace { fallback: false };
    }
    if allow_canonical_prefix_fast_path
        && !pass.recorder.is_collecting()
        && base_is_clear_for_mode(base, mode)
        && list_is_already_canonical_prefixes(ast, nodes, mode, cx, pass)
    {
        return Plan::InPlace { fallback: false };
    }
    Plan::Rebuild
}

/// Returns `true` when every direct attribute node in `nodes` is an isolated,
/// already-canonical same-mode prefix wrapper whose rebuild would produce an
/// isomorphic subtree.
fn list_is_already_canonical_prefixes(
    ast: &Ast,
    nodes: &[NodeId],
    mode: ContentMode,
    cx: ListCx,
    pass: &Pass<'_>,
) -> bool {
    let mut prev_was_prefix = false;
    let mut after_unknown = false;
    for &node in nodes {
        if !pass.is_relevant(node) || !is_direct_attribute_node(ast, node, mode) {
            if !is_empty_brace_group(ast, node) && !is_plain_whitespace_node(ast, node) {
                prev_was_prefix = false;
            }
            after_unknown = next_after_unknown(ast, node, after_unknown);
            continue;
        }
        if prev_was_prefix || after_unknown {
            return false;
        }
        if !is_already_canonical_prefix(ast, node, mode, cx, pass) {
            return false;
        }
        prev_was_prefix = true;
        after_unknown = false;
    }
    true
}

fn is_already_canonical_prefix(
    ast: &Ast,
    node: NodeId,
    mode: ContentMode,
    cx: ListCx,
    pass: &Pass<'_>,
) -> bool {
    let Node::Command {
        name,
        args,
        known: true,
    } = ast.node(node)
    else {
        return false;
    };
    let [Some(arg)] = args.as_slice() else {
        return false;
    };
    if arg.no_leading_space {
        return false;
    }
    let body = match (&arg.kind, &arg.value, mode) {
        (ArgumentKind::Mandatory, ArgumentValue::MathContent(b), ContentMode::Math)
        | (ArgumentKind::Mandatory, ArgumentValue::TextContent(b), ContentMode::Text) => *b,
        _ => return false,
    };
    let Some(entry) = lookup_prefix_at(ast, node, mode) else {
        return false;
    };
    let Some(target) = lookup_target(entry.set.attr(), entry.set.value(), mode) else {
        return false;
    };
    if target.prefix.is_none_or(|c| c.name != name.as_str()) {
        return false;
    }
    if pass.has_relevant_descendant(node) {
        return false;
    }
    if is_empty_body(ast, body) || is_plain_whitespace_node(ast, body) {
        return false;
    }
    let bit = axis_bit(entry.set.attr());
    match ast.node(body) {
        Node::Group {
            kind: GroupKind::Explicit,
            ..
        } => false,
        Node::Group {
            kind: GroupKind::Implicit,
            mode: body_mode,
            children,
        } => {
            *body_mode == mode
                && children.len() > 1
                && !is_frozen_unit(ast, body, children, mode, cx.bars)
                && children
                    .iter()
                    .all(|&c| !is_empty_brace_group(ast, c) && !is_plain_whitespace_node(ast, c))
                && children
                    .iter()
                    .any(|&c| (covered_axes(ast, c, mode) & bit) == 0)
        }
        _ => {
            !is_frozen_unit(ast, body, std::slice::from_ref(&body), mode, cx.bars)
                && (covered_axes(ast, body, mode) & bit) == 0
        }
    }
}

/// Whether a declarative opened in a segment (or `lead`) is still open at an
/// uncertain boundary that more content follows.
fn crosses_uncertain_boundary(
    ast: &Ast,
    nodes: &[NodeId],
    mode: ContentMode,
    cx: ListCx,
    lead: bool,
) -> bool {
    if mode != ContentMode::Math {
        return false;
    }
    let mut row_start = cx.row_start;
    let mut open = lead;
    let mut crossed = false;
    for &node in nodes {
        match classify_step(ast, node, cx, &mut row_start) {
            Some(Boundary::Hard) => {
                open = false;
                crossed = false;
            }
            Some(Boundary::Uncertain) => crossed |= open,
            None if lookup_declarative_at(ast, node, mode).is_some() => open = true,
            None if crossed && !is_plain_whitespace_node(ast, node) => return true,
            None => {}
        }
    }
    false
}

/// Normalize inside each child of a list stored in `pass.nodes_buf[buf_base..]`
/// that keeps its own children, without allocating per-list boundary vectors.
fn visit_in_place_buf(
    ast: &mut Ast,
    buf_base: usize,
    start: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    fallback: bool,
    pass: &mut Pass<'_>,
) {
    let end = pass.nodes_buf.len();
    let mut state = start;
    let mut row_start = cx.row_start;
    let mut isolated = false;
    let mut after_unknown = false;
    for i in buf_base..end {
        let node = pass.nodes_buf[i];
        if mode == ContentMode::Math {
            match classify_step(ast, node, cx, &mut row_start) {
                Some(Boundary::Hard) => state = start,
                Some(Boundary::Uncertain) => isolated |= fallback,
                None => {}
            }
        }
        if let Some(entry) = lookup_declarative_at(ast, node, mode) {
            state.set(entry.set);
        }
        let mut child_state = state;
        if isolated || (after_unknown && is_brace_group(ast, node)) {
            child_state = child_state.with_mode_reset(mode);
        }
        after_unknown = next_after_unknown(ast, node, after_unknown);
        if !pass.has_relevant_descendant(node) {
            continue;
        }
        visit_node(ast, node, child_state, mode, cx, pass);
    }
}

/// Re-emit the detached `nodes` of a list, segment by segment.
fn rebuild_list(
    ast: &mut Ast,
    nodes: Vec<NodeId>,
    base: AttributeState,
    mode: ContentMode,
    cx: ListCx,
    edges: ListEdges,
    pass: &mut Pass<'_>,
) -> Vec<NodeId> {
    let classes = classify_list(ast, &nodes, mode, cx);
    let mut out = Vec::with_capacity(nodes.len());
    let mut segment_start = 0;
    let mut state = edges.start(base);
    let mut env = edges.env;
    for index in 0..=nodes.len() {
        let hard = classes.get(index) == Some(&Some(Boundary::Hard));
        if index < nodes.len() && !hard {
            continue;
        }
        let range = segment_start..index;
        let next = nodes.get(index).copied();
        let segment = &nodes[range.clone()];
        let classes = Some(&classes[range]);
        let (items, final_state) = collect(ast, segment, classes, state, mode, cx, env, pass);
        record_trailing_empty_segment(&items, final_state, state, mode, pass);
        out.extend(emit_items(ast, items, base, mode, pass));
        out.extend(next);
        segment_start = index + 1;
        state = base;
        env = None;
    }
    out
}
