//! Inheritance rules, boundary hazards, and AST / whitespace helpers.

use texform_core::lexer::is_whitespace_char;

use super::Pass;
use super::model::{Attr, AttrValue, AttributeState};
use super::table::{
    lookup_declarative_at, lookup_prefix_at, lookup_prefix_for_content_mode, lookup_target,
};
use crate::argument_capture::{AfterEnd, environment_captures_in, sequence_boundary_hazard};
use crate::ast::{
    Argument, ArgumentKind, ArgumentValue, Ast, AstStr, ContentMode, GroupKind, Node, NodeId, Slot,
};
use crate::helpers::is_unknown_command;

#[inline]
pub(super) fn text_has_boundary_whitespace(text: &str) -> bool {
    let trimmed = text.trim_matches(is_whitespace_char);
    !trimmed.is_empty() && trimmed.len() != text.len()
}

#[inline]
pub(super) fn has_boundary_whitespace(ast: &Ast, node: NodeId) -> bool {
    matches!(ast.node(node), Node::Text(text) if text_has_boundary_whitespace(text))
}

pub(super) fn content_slot_mode(ast: &Ast, parent: NodeId, slot: Slot) -> Option<ContentMode> {
    match slot {
        Slot::GroupChild(_) => ast.node(parent).content_mode(),
        Slot::Argument(index) => ast.arg_slots(parent)[index]
            .as_ref()
            .and_then(|arg| arg.value.content())
            .map(|(_, mode)| mode),
        Slot::EnvBody => match ast.node(parent) {
            Node::Environment { body, .. } => {
                ast.node(*body).content_mode().or(Some(ContentMode::Math))
            }
            _ => Some(ContentMode::Math),
        },
        Slot::ScriptBase
        | Slot::ScriptSub
        | Slot::ScriptSup
        | Slot::InfixLeft
        | Slot::InfixRight => Some(ContentMode::Math),
    }
}

/// Whether `node` can be rewritten, unwrapped, or split at its own container/slot
/// level in `mode`. Nodes for which this is `false` only need subtree recursion.
pub(super) fn is_direct_attribute_node(ast: &Ast, node: NodeId, mode: ContentMode) -> bool {
    lookup_declarative_at(ast, node, mode).is_some()
        || is_same_mode_prefix(ast, node, mode)
        || lookup_prefix_for_content_mode(ast, node, mode).is_some()
        || (mode == ContentMode::Math && has_boundary_whitespace(ast, node))
        || (is_brace_group(ast, node) && has_direct_declarative_marker(ast, node, mode))
}

pub(super) fn is_same_mode_prefix(ast: &Ast, node: NodeId, mode: ContentMode) -> bool {
    lookup_prefix_at(ast, node, mode).is_some() && mandatory_content_arg(ast, node).is_some()
}

pub(super) const fn axis_bit(attr: Attr) -> u8 {
    1 << attr as u8
}

pub(super) fn inherited_for_child_mode(
    inherited: AttributeState,
    parent_mode: ContentMode,
    child_mode: ContentMode,
) -> AttributeState {
    if child_mode == parent_mode {
        inherited
    } else {
        inherited.with_mode_reset(child_mode)
    }
}

/// Attribute baseline for one nested content slot.
///
/// Command arguments are fail-closed: only commands verified to inherit
/// attributes identically in both MathJax 4 and XeTeX are whitelisted.
/// Commands whose XeTeX implementation boxes or restarts math mode (such as
/// `\sqrt[n]{a}` via amsmath's `\r@@t`, `\overbrace`, `\underbrace`, `\boxed`,
/// `\smash`, `\phantom`) and all unknown or alignment commands reset attributes
/// so inner wrappers are never dropped as redundant.
pub(super) fn inherited_for_content_slot(
    ast: &Ast,
    parent: NodeId,
    inherited: AttributeState,
    parent_mode: ContentMode,
    child_mode: ContentMode,
    slot: Slot,
) -> AttributeState {
    let mut state = inherited_for_child_mode(inherited, parent_mode, child_mode);
    match slot {
        Slot::EnvBody | Slot::InfixLeft | Slot::InfixRight => state.with_mode_reset(child_mode),
        Slot::ScriptBase | Slot::GroupChild(_) => state,
        Slot::ScriptSub | Slot::ScriptSup => {
            if child_mode == ContentMode::Math {
                state.math_style = None;
                state.math_size = None;
            }
            state
        }
        Slot::Argument(_) => {
            if let Node::Command { name, args, .. } = ast.node(parent) {
                match child_mode {
                    ContentMode::Math if command_inherits_math_font(name, args) => {
                        state.math_style = None;
                        state.math_size = None;
                        return state;
                    }
                    ContentMode::Text if command_inherits_text_attributes(name) => {
                        return state;
                    }
                    _ => {}
                }
            }
            state.with_mode_reset(child_mode)
        }
    }
}

/// Dual-renderer-verified (MathJax 4 + XeTeX) math commands whose math
/// arguments inherit `math_font` (while still resetting `math_style` and
/// `math_size`).
///
/// Fail-closed by design: commands that box or restart math mode in XeTeX
/// (e.g. `\sqrt[n]{a}` with an optional root index via amsmath's `\r@@t`,
/// `\overbrace`, `\underbrace`, `\boxed`, `\smash`, `\phantom`), alignment
/// commands, font-changing commands, and unknown commands are excluded.
fn command_inherits_math_font(name: &str, args: &[Option<Argument>]) -> bool {
    if name == "sqrt" {
        // `\sqrt{a}` inherits `\fam` in both renderers, whereas `\sqrt[n]{a}`
        // invokes amsmath's `\r@@t` (`\hbox{$\m@th ...$}`) in XeTeX, resetting
        // `\fam` for both the root index and the radicand.
        return args.first().is_none_or(Option::is_none);
    }
    matches!(
        name,
        // Fractions and binomials
        "frac"
            | "dfrac"
            | "tfrac"
            | "cfrac"
            | "binom"
            | "dbinom"
            | "tbinom"
            | "genfrac"
            // Simple accents and line decorations
            | "hat"
            | "widehat"
            | "bar"
            | "overline"
            | "tilde"
            | "widetilde"
            | "vec"
            | "dot"
            | "ddot"
            | "dddot"
            | "ddddot"
            | "check"
            | "acute"
            | "grave"
            | "breve"
            | "mathring"
            | "underline"
            | "not"
            // Stacked wrappers
            | "overset"
            | "underset"
            | "stackrel"
            | "stackbin"
            // Math-class wrappers
            | "mathrel"
            | "mathop"
            | "mathbin"
            | "mathord"
            | "mathopen"
            | "mathclose"
            | "mathpunct"
            | "mathinner"
            // Color prefix
            | "textcolor"
    )
}

/// Dual-renderer-verified (MathJax 4 + XeTeX) text commands whose text
/// arguments inherit the enclosing NFSS text attributes.
fn command_inherits_text_attributes(name: &str) -> bool {
    matches!(name, "underline" | "textcolor")
}

/// Whether `child` would vanish without a trace: a redundant declarative or
/// a prefix with an empty body.
///
/// Such a node stays when removing it would create a boundary hazard, as in
/// the `physics` `\Im\mathbf{}{x}`: without the empty `\mathbf{}`, `\Im`
/// would read `{x}` as its argument. Keeping it preserves the rendering, which
/// this phase promises; boundary separation would turn the command into an
/// ordinary subformula instead.
pub(super) fn vanishes(ast: &Ast, child: NodeId, state: AttributeState, mode: ContentMode) -> bool {
    if let Some(entry) = lookup_declarative_at(ast, child, mode) {
        state.get(entry.set.attr()) == Some(entry.set.value())
    } else {
        (lookup_prefix_at(ast, child, mode).is_some()
            || lookup_prefix_for_content_mode(ast, child, mode).is_some())
            && mandatory_content_arg(ast, child).is_some_and(|(body, _)| is_empty_body(ast, body))
    }
}

/// Whether the nodes before a boundary (`before`, nearest first) would read
/// the nodes after it (`after`) as arguments, or `env` would read them when
/// nothing precedes. What follows `after` is not known.
pub(super) fn capture_hazard<'a>(
    ast: &Ast,
    pass: &Pass<'_>,
    mode: ContentMode,
    before: impl Iterator<Item = &'a NodeId> + Clone,
    env: Option<NodeId>,
    after: impl Iterator<Item = &'a NodeId> + Clone,
) -> bool {
    let parse_ctx = pass.parse_ctx;
    let catalog = |mode| parse_ctx.catalog(mode);
    if before.clone().next().is_none() {
        return env.is_some_and(|env| {
            environment_captures_in(ast, catalog, mode, env, after, AfterEnd::Open)
        });
    }
    sequence_boundary_hazard(ast, catalog, mode, before, after, AfterEnd::Open)
}

/// Whether a prefix body holds nothing but nested empty brace groups.
pub(super) fn is_empty_body(ast: &Ast, body: NodeId) -> bool {
    is_brace_group(ast, body)
        && match ast.children(body) {
            [] => true,
            [child] => is_empty_body(ast, *child),
            _ => false,
        }
}

pub(super) fn is_empty_brace_group(ast: &Ast, node: NodeId) -> bool {
    is_brace_group(ast, node) && ast.children(node).is_empty()
}

pub(super) fn has_direct_declarative_marker(ast: &Ast, group: NodeId, mode: ContentMode) -> bool {
    ast.children(group)
        .iter()
        .any(|child| lookup_declarative_at(ast, *child, mode).is_some())
}

pub(super) fn is_brace_group(ast: &Ast, node: NodeId) -> bool {
    matches!(
        ast.node(node),
        Node::Group {
            kind: GroupKind::Explicit | GroupKind::Implicit,
            ..
        }
    )
}

pub(super) fn next_after_unknown(ast: &Ast, node: NodeId, after_unknown: bool) -> bool {
    is_unknown_command(ast, node)
        || (after_unknown && (is_brace_group(ast, node) || is_plain_whitespace_node(ast, node)))
}

pub(super) fn mandatory_content_arg(ast: &Ast, node: NodeId) -> Option<(NodeId, ContentMode)> {
    let mut found = None;
    for argument in ast.arg_slots(node).iter().flatten() {
        if !matches!(argument.kind, ArgumentKind::Mandatory) {
            continue;
        }
        let item = match argument.value {
            ArgumentValue::MathContent(child) | ArgumentValue::OperatorNameContent(child) => {
                (child, ContentMode::Math)
            }
            ArgumentValue::TextContent(child) => (child, ContentMode::Text),
            _ => continue,
        };
        if found.replace(item).is_some() {
            return None;
        }
    }
    found
}

pub(super) fn empty_implicit_group(ast: &mut Ast, mode: ContentMode) -> NodeId {
    ast.new_node(Node::Group {
        children: Vec::new(),
        kind: GroupKind::Implicit,
        mode,
    })
}

/// True when the canonical target for this value has no prefix wrapper.
///
/// The decision comes from `table.rs` via [`lookup_target`]. A missing target
/// also keeps the scope: the value cannot be handed to a self-contained wrapper.
pub(super) fn attribute_needs_local_declarative(
    attr: Attr,
    value: AttrValue,
    mode: ContentMode,
) -> bool {
    match lookup_target(attr, value, mode) {
        Some(target) => target.prefix.is_none(),
        None => true,
    }
}

pub(super) fn is_plain_whitespace_node(ast: &Ast, node: NodeId) -> bool {
    matches!(ast.node(node), Node::Text(text) if text.chars().all(is_whitespace_char))
}

pub(super) fn push_split_text_boundary_whitespace(
    ast: &mut Ast,
    node: NodeId,
    pass: &mut Pass<'_>,
    out: &mut Vec<NodeId>,
) {
    let Node::Text(text) = ast.node(node) else {
        out.push(node);
        return;
    };
    let leading_len = text.len() - text.trim_start_matches(is_whitespace_char).len();
    let trailing_start = text.trim_end_matches(is_whitespace_char).len();
    let has_middle = leading_len < trailing_start;
    let has_leading = leading_len > 0;
    let has_trailing = trailing_start < text.len();

    if !has_middle || (!has_leading && !has_trailing) {
        out.push(node);
        return;
    }

    let leading = has_leading.then(|| AstStr::from(&text[..leading_len]));
    let middle = AstStr::from(&text[leading_len..trailing_start]);
    let trailing = has_trailing.then(|| AstStr::from(&text[trailing_start..]));

    pass.mark_changed();
    if let Some(leading) = leading {
        out.push(ast.new_node(Node::Text(leading)));
    }
    out.push(ast.new_node(Node::Text(middle)));
    if let Some(trailing) = trailing {
        out.push(ast.new_node(Node::Text(trailing)));
    }
    ast.remove_detached(node);
}
