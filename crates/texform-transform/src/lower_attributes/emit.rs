//! Unit flattening and canonical wrapper / declarative emission.

use super::Pass;
use super::collect::{Item, Leaf, covered_axes, group_structures_wrapper_body};
use super::helpers::{
    attribute_needs_local_declarative, axis_bit, capture_hazard, has_direct_declarative_marker,
    is_brace_group, is_empty_brace_group, is_plain_whitespace_node,
    push_split_text_boundary_whitespace,
};
use super::model::{Attr, AttributeSet, AttributeState};
use super::table::{
    CommandRef, lookup_declarative_at, lookup_target, new_declarative_node, new_wrapper_node,
};
use crate::ast::{Ast, ContentMode, GroupKind, Node, NodeId};

pub(super) fn emit_items(
    ast: &mut Ast,
    items: Vec<Item>,
    base: AttributeState,
    mode: ContentMode,
    pass: &mut Pass<'_>,
) -> Vec<NodeId> {
    let mut leaves = Vec::with_capacity(items.len());
    flatten(ast, items, mode, pass, &mut leaves);
    emit(ast, leaves, base, mode, pass)
}

/// Decide outside-in which units are spliced into the enclosing list.
///
/// A unit is spliced unless a value without a prefix form inside it differs
/// from the state before it: such a value can only be emitted as a declarative,
/// which would escape the unit's brace scope and can alter spacing even at the
/// end of a list. A unit that stays is emitted on its own; a single resulting
/// wrapper replaces it (`x{\rm\Large a}y` becomes `x\mathrm{\Large a}y`), and
/// anything else is enclosed in an explicit group (`{\Large a}`).
fn flatten(
    ast: &mut Ast,
    items: Vec<Item>,
    mode: ContentMode,
    pass: &mut Pass<'_>,
    out: &mut Vec<Leaf>,
) {
    for item in items {
        match item {
            Item::Leaf(leaf) => out.push(leaf),
            Item::Unit(unit) => {
                if !unit.leaks {
                    flatten(ast, unit.items, mode, pass, out);
                    continue;
                }
                let outer = unit.outer;
                let mut nodes = emit_items(ast, unit.items, outer, mode, pass);
                if nodes.is_empty() {
                    continue;
                }
                if nodes
                    .iter()
                    .any(|&node| lookup_declarative_at(ast, node, mode).is_some())
                {
                    nodes.shrink_to_fit();
                    let group = ast.new_node(Node::Group {
                        children: nodes,
                        kind: GroupKind::Explicit,
                        mode,
                    });
                    out.push(Leaf::new(group, outer, covered_axes(ast, group, mode)));
                } else {
                    for node in nodes {
                        out.push(Leaf::new(node, outer, covered_axes(ast, node, mode)));
                    }
                }
            }
        }
    }
}

/// Axes with prefix forms, outermost first. Text wrappers nest family, then
/// series, then shape (`\textbf{\textit{x}}`).
fn prefix_axes(mode: ContentMode) -> &'static [Attr] {
    match mode {
        ContentMode::Math => &[Attr::MathFont],
        ContentMode::Text => &[Attr::TextFamily, Attr::TextSeries, Attr::TextShape],
    }
}

/// Emit flat leaves against `base`.
///
/// Prefix axes are emitted first, in fixed order, as maximal runs of equal
/// values: a run whose value differs from the state in effect becomes a
/// canonical wrapper, unless every leaf of the run already covers that axis.
/// Values without a prefix form are then emitted as declaratives, tracking the
/// state each declarative establishes in its list. A value that a top-level
/// run's first leaf and every later leaf share is declared once before that
/// run (`\scriptstyle \mathbf{x} \mathrm{y}`), unless the run is a single
/// trailing wrapper (`\mathrm{\Large a}`). Any other value is declared right
/// before its leaf, inside the innermost new wrapper
/// (`\mathbf{x} \mathrm{a \Large b} \mathbf{\Large c}`).
fn emit(
    ast: &mut Ast,
    leaves: Vec<Leaf>,
    base: AttributeState,
    mode: ContentMode,
    pass: &mut Pass<'_>,
) -> Vec<NodeId> {
    let mut leaves = if mode == ContentMode::Math && ast.may_have_text() {
        split_math_whitespace(ast, leaves, pass)
    } else {
        leaves
    };
    cover_empty_groups(ast, &mut leaves);
    let mut out = Vec::with_capacity(leaves.len());
    let mut established = base;
    emit_runs(
        ast,
        &leaves,
        &mut established,
        prefix_axes(mode),
        mode,
        true,
        pass,
        &mut out,
    );
    out
}

/// An empty brace group shows no attribute, so it covers every axis: it is
/// emitted bare rather than as the only content of a new wrapper, which would
/// drop it.
fn cover_empty_groups(ast: &Ast, leaves: &mut [Leaf]) {
    for leaf in leaves {
        if !leaf.barrier && is_empty_brace_group(ast, leaf.node) {
            leaf.covered = u8::MAX;
        }
    }
}

/// Split boundary whitespace off math text leaves; whitespace stays outside
/// new wrappers.
fn split_math_whitespace(ast: &mut Ast, leaves: Vec<Leaf>, pass: &mut Pass<'_>) -> Vec<Leaf> {
    let mut out = Vec::with_capacity(leaves.len());
    let mut parts = Vec::with_capacity(3);
    for leaf in leaves {
        if leaf.barrier {
            out.push(leaf);
            continue;
        }
        parts.clear();
        push_split_text_boundary_whitespace(ast, leaf.node, pass, &mut parts);
        for &part in &parts {
            out.push(Leaf {
                node: part,
                barrier: is_plain_whitespace_node(ast, part),
                ..leaf
            });
        }
    }
    out
}

/// How a run of leaves sharing one prefix-axis value is emitted.
#[derive(Clone, Copy)]
enum RunForm {
    /// In place: the value is already in effect, has no prefix form, or every
    /// leaf covers the axis.
    Bare,
    /// After the canonical declarative, kept to avoid a boundary capture.
    Declarative(CommandRef, AttributeSet),
    /// Inside a new canonical wrapper.
    Wrapped(CommandRef, AttributeSet),
}

#[allow(clippy::too_many_arguments)]
fn emit_runs(
    ast: &mut Ast,
    leaves: &[Leaf],
    established: &mut AttributeState,
    axes: &[Attr],
    mode: ContentMode,
    hoist: bool,
    pass: &mut Pass<'_>,
    out: &mut Vec<NodeId>,
) {
    let Some((&attr, inner_axes)) = axes.split_first() else {
        for leaf in leaves {
            if !leaf.barrier {
                emit_declaratives(
                    ast,
                    leaf,
                    std::slice::from_ref(leaf),
                    established,
                    mode,
                    pass,
                    out,
                );
            }
            out.push(leaf.node);
        }
        return;
    };
    let mut index = 0;
    while index < leaves.len() {
        let first = leaves[index];
        if first.barrier {
            out.push(first.node);
            index += 1;
            continue;
        }
        let value = first.state.get(attr);
        let end = leaves[index..]
            .iter()
            .position(|leaf| leaf.barrier || leaf.state.get(attr) != value)
            .map_or(leaves.len(), |offset| index + offset);
        let suffix = &leaves[index..];
        let run = &leaves[index..end];
        index = end;
        let form = run_form(
            ast,
            run,
            &leaves[end..],
            attr,
            *established,
            out.last(),
            pass,
        );
        if matches!(form, RunForm::Bare) && value != established.get(attr) {
            pass.unsettled = true;
        }
        // A declarative that the rest of the list shares is emitted once before
        // the run, unless the run is a single trailing math wrapper, which
        // keeps it inside (`\mathrm{\Large a}`). Text size always sits outside
        // text wrappers (`\scriptsize\textrm{\textbf{Z}}`).
        let more = leaves[end..].iter().any(|leaf| !leaf.barrier);
        if hoist && (more || mode == ContentMode::Text || !matches!(form, RunForm::Wrapped(..))) {
            emit_declaratives(ast, &first, suffix, established, mode, pass, out);
        }
        match form {
            RunForm::Bare => emit_runs(ast, run, established, inner_axes, mode, false, pass, out),
            RunForm::Declarative(declarative, set) => {
                out.push(new_declarative_node(ast, declarative));
                established.set(set);
                pass.mark_changed();
                pass.lower_attributes(|report| report.record_emitted_declarative(set));
                emit_runs(ast, run, established, inner_axes, mode, false, pass, out);
            }
            RunForm::Wrapped(prefix, set) => {
                let mut inner = *established;
                inner.set(set);
                let mut children = Vec::with_capacity(run.len());
                emit_runs(
                    ast,
                    run,
                    &mut inner,
                    inner_axes,
                    mode,
                    false,
                    pass,
                    &mut children,
                );
                push_wrapper(ast, prefix, children, set, mode, more, pass, out);
            }
        }
    }
}

/// The form of `run`, a maximal run of leaves sharing one value on `attr`,
/// between the node emitted before it, `previous`, and the `later` leaves.
fn run_form(
    ast: &Ast,
    run: &[Leaf],
    later: &[Leaf],
    attr: Attr,
    established: AttributeState,
    previous: Option<&NodeId>,
    pass: &Pass<'_>,
) -> RunForm {
    let mode = attr.mode();
    let value = run[0].state.get(attr);
    let Some(value) = value.filter(|&value| established.get(attr) != Some(value)) else {
        return RunForm::Bare;
    };
    let Some(target) = lookup_target(attr, value, mode) else {
        return RunForm::Bare;
    };
    let Some(prefix) = target.prefix else {
        return RunForm::Bare;
    };
    let set = AttributeSet::new(attr, value);
    if !run.iter().all(|leaf| leaf.covered & axis_bit(attr) != 0) {
        return RunForm::Wrapped(prefix, set);
    }
    // Leaving a covered run unwrapped could let the preceding node read it,
    // as `\Im` would read `{\mathit{x}}` once `\bf` is gone in the `physics`
    // `\Im\bf{\mathit x}`.
    let nodes = run.iter().map(|leaf| &leaf.node);
    if !capture_hazard(ast, pass, mode, previous.into_iter(), None, nodes) {
        return RunForm::Bare;
    }
    // A covered run that the preceding node would read keeps the source
    // declarative in place (`\Im\bf{\mathit{x}}`), as long as every later leaf
    // of this math list has a value it can be emitted against.
    let later_known = later
        .iter()
        .all(|leaf| leaf.barrier || leaf.state.get(attr).is_some());
    if mode == ContentMode::Math && later_known {
        RunForm::Declarative(target.declarative, set)
    } else {
        RunForm::Wrapped(prefix, set)
    }
}

/// Emit, before `leaf`, the declaratives for values without a prefix form
/// that differ from the established state and that every leaf of `shared`
/// has. Style precedes size, which precedes a font without a prefix
/// (`\scriptstyle \large \oldstyle 1`).
fn emit_declaratives(
    ast: &mut Ast,
    leaf: &Leaf,
    shared: &[Leaf],
    established: &mut AttributeState,
    mode: ContentMode,
    pass: &mut Pass<'_>,
    out: &mut Vec<NodeId>,
) {
    let axes = AttributeState::axis_order(mode).iter().rev();
    for set in leaf.state.missing_from(*established, axes) {
        if !attribute_needs_local_declarative(set.attr(), set.value(), mode)
            || shared
                .iter()
                .any(|other| !other.barrier && other.state.get(set.attr()) != Some(set.value()))
        {
            continue;
        }
        let Some(target) = lookup_target(set.attr(), set.value(), mode) else {
            continue;
        };
        out.push(new_declarative_node(ast, target.declarative));
        established.set(set);
        pass.mark_changed();
        pass.lower_attributes(|report| report.record_emitted_declarative(set));
    }
}

#[allow(clippy::too_many_arguments)]
fn push_wrapper(
    ast: &mut Ast,
    prefix: CommandRef,
    children: Vec<NodeId>,
    set: AttributeSet,
    mode: ContentMode,
    more: bool,
    pass: &mut Pass<'_>,
    out: &mut Vec<NodeId>,
) {
    let children = absorb_groups(ast, children, mode, pass, group_structures_wrapper_body);
    let structured = matches!(children[..], [group] if is_brace_group(ast, group)
        && ast.node(group).content_mode() == Some(mode)
        && group_structures_wrapper_body(ast, group));
    // A kept group that declares a value is a unit closing the wrapper, and a
    // wrapper whose body (after absorbing a lone brace group) declares a value
    // directly is read on the next pass as a leaking unit (or hoists a text
    // size outside the wrapper).
    let body_nodes: &[NodeId] = match children[..] {
        [group]
            if matches!(
                ast.node(group),
                Node::Group {
                    kind: GroupKind::Implicit,
                    ..
                }
            ) =>
        {
            ast.children(group)
        }
        _ => &children,
    };
    if (structured && has_direct_declarative_marker(ast, children[0], mode))
        || ((more || mode == ContentMode::Text)
            && body_nodes
                .iter()
                .any(|&child| lookup_declarative_at(ast, child, mode).is_some()))
    {
        pass.unsettled = true;
    }
    let body = match children[..] {
        [] => return,
        // An implicit slot group keeps a kept group's own braces in print.
        [only] if !structured => only,
        _ => ast.new_node(Node::Group {
            children,
            kind: GroupKind::Implicit,
            mode,
        }),
    };
    pass.mark_changed();
    let command = new_wrapper_node(ast, prefix, body, mode);
    pass.lower_attributes(|report| report.record_emitted_prefix(set));
    out.push(command);
}

/// Fold a lone same-mode brace group in `children`, the content of a new
/// wrapper, into the wrapper's body. A rebuilt argument owns its container,
/// so that container is normalized now rather than on the next pass: a group
/// holding several nodes becomes the body as an implicit group, and one
/// holding at most one node gives way to its content. A group that `keep`
/// selects is left as it is.
fn absorb_groups(
    ast: &mut Ast,
    mut children: Vec<NodeId>,
    mode: ContentMode,
    pass: &mut Pass<'_>,
    keep: impl Fn(&Ast, NodeId) -> bool,
) -> Vec<NodeId> {
    while let [group] = children[..]
        && is_brace_group(ast, group)
        && ast.node(group).content_mode() == Some(mode)
        && !keep(ast, group)
    {
        pass.mark_changed();
        let len = ast.children(group).len();
        if len > 1 {
            ast.set_brace_group_kind(group, GroupKind::Implicit);
            break;
        }
        children = ast.detach_children_range(group, 0..len);
        ast.remove_detached(group);
    }
    children
}
