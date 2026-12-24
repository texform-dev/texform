//! Profile-neutral AST representation canonicalization.
//!
//! Rewrite turns surface forms into semantic AST nodes. FinalizeAst then
//! converges semantically equivalent AST shapes into a canonical representation:
//! adjacent `Prime` merges, text-sequence merges, ordinary whitespace collapse,
//! empty-text cleanup, and removal of ignored spaces in column specifications.
//! Steps here do not depend on rewrite metadata, packages, or profile rule sets.

use std::ops::ControlFlow;

use texform_core::lexer::is_whitespace_char;

use crate::ast::{
    ArgumentSlot, ArgumentValue, Ast, CandidateKind, ContentMode, GroupKind, Node, NodeId,
    ParentLink, Slot,
};
use crate::report::ReportRecorder;

/// Per-run switch for the FinalizeAst phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinalizeAstConfig {
    /// Run the phase when `true`; skip it entirely when `false`. Enabled by
    /// default in every public profile.
    pub enabled: bool,
}

impl FinalizeAstConfig {
    pub const ENABLED: Self = Self { enabled: true };
    pub const DISABLED: Self = Self { enabled: false };
    pub const DEFAULTS: Self = Self::ENABLED;
}

/// What the FinalizeAst phase changed in the tree.
///
/// Counts accumulate across every invocation in a transform call.
/// Already-canonical nodes are not counted again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinalizeAstReport {
    /// Each contiguous run of adjacent `Prime` nodes merged into one node.
    pub prime_run_merges: usize,
    /// Each text sequence, text-argument slot, or column specification whose
    /// content changed.
    pub text_normalizations: usize,
}

/// Returns whether this invocation changed the tree.
pub fn run(ast: &mut Ast, config: &FinalizeAstConfig, recorder: &mut ReportRecorder) -> bool {
    let mut edges_buf = Vec::new();
    run_with_scratch(ast, config, recorder, &mut edges_buf)
}

pub(crate) fn run_with_scratch(
    ast: &mut Ast,
    config: &FinalizeAstConfig,
    recorder: &mut ReportRecorder,
    edges_buf: &mut Vec<(NodeId, Slot)>,
) -> bool {
    if !config.enabled {
        return false;
    }
    let mut changed = normalize_column_specs(ast, recorder);

    // The walk only merges adjacent `Prime` nodes in math sequences and
    // normalizes `Text` nodes. Skip it when neither can fire.
    if ast.may_have_text_or_prime() && needs_finalize(ast) {
        edges_buf.clear();
        changed |= visit(ast, ast.root(), recorder, edges_buf);
    }
    if !changed {
        return false;
    }
    // Debug-only structural contract check. `assert_invariants` is an
    // O(n * branching) full-tree sweep, so running it on every transform made
    // long, wide formulas quadratic in release. The rewrite scheduler gates its
    // own per-rule check the same way.
    #[cfg(debug_assertions)]
    ast.assert_invariants();
    true
}

/// Remove the spaces that LaTeX and MathJax ignore in column specifications,
/// so that `{c | c}` and `{c|c}` converge.
fn normalize_column_specs(ast: &mut Ast, recorder: &mut ReportRecorder) -> bool {
    if !ast.may_have_command_like() {
        return false;
    }
    let mut pending = Vec::new();
    let _ = ast.try_for_each_candidate(CandidateKind::Named, |id, node| {
        for (index, slot) in node.arg_slots().iter().enumerate() {
            if let Some(argument) = slot
                && let ArgumentValue::Column(spec) = &argument.value
                && let Some(normalized) = strip_column_spaces(spec.as_str())
            {
                pending.push((id, index, normalized));
            }
        }
        ControlFlow::<()>::Continue(())
    });

    let changed = !pending.is_empty();
    for (id, index, normalized) in pending {
        let mut node = ast.node(id).clone();
        let slots: &mut [ArgumentSlot] = match &mut node {
            Node::Command { args, .. } | Node::Declarative { args, .. } => args,
            Node::Infix { args, .. } => args,
            Node::Environment { args, .. } => args,
            _ => unreachable!("only named nodes have argument slots"),
        };
        slots[index].as_mut().expect("column slot is present").value =
            ArgumentValue::Column(normalized.into());
        ast.replace_node(id, node);
        recorder.record_text_normalization();
    }
    changed
}

/// Drop the whitespace outside braces, or return `None` when nothing changes.
///
/// Braced content such as `@{ }` or `p{1 cm}` is kept verbatim. A backslash
/// outside braces is an unbraced argument (`@\,`), where a following space can
/// end a control word, so such a specification is left alone.
fn strip_column_spaces(spec: &str) -> Option<String> {
    if !spec.contains(is_whitespace_char) {
        return None;
    }
    let mut out = String::with_capacity(spec.len());
    let mut depth = 0usize;
    let mut chars = spec.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if depth == 0 => return None,
            '\\' => {
                out.push(ch);
                out.extend(chars.next());
                continue;
            }
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 && is_whitespace_char(ch) => continue,
            _ => {}
        }
        out.push(ch);
    }
    (out.len() != spec.len()).then_some(out)
}

fn needs_finalize(ast: &Ast) -> bool {
    ast.try_for_each_reachable_node(|_, node| match node {
        Node::Text(_) => ControlFlow::Break(()),
        Node::Root {
            mode: ContentMode::Math,
            children,
        }
        | Node::Group {
            mode: ContentMode::Math,
            children,
            ..
        } if children.len() >= 2 && has_adjacent_primes(ast, children) => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    })
    .is_break()
}

fn has_adjacent_primes(ast: &Ast, children: &[NodeId]) -> bool {
    let mut prev_prime = false;
    for &child in children {
        let is_prime = matches!(ast.node(child), Node::Prime { .. });
        if prev_prime && is_prime {
            return true;
        }
        prev_prime = is_prime;
    }
    false
}

fn visit(
    ast: &mut Ast,
    node: NodeId,
    recorder: &mut ReportRecorder,
    edges_buf: &mut Vec<(NodeId, Slot)>,
) -> bool {
    let mut changed = false;
    if is_math_sequence_container(ast, node) {
        changed |= merge_adjacent_primes(ast, node, recorder);
    }
    let skip_text_children = if is_text_sequence_container(ast, node) {
        changed |= normalize_text_sequences(ast, node, recorder);
        true
    } else {
        false
    };

    if matches!(ast.node(node), Node::Text(_)) && is_text_content_argument(ast, node) {
        return normalize_text_content_slot(ast, node, recorder);
    }

    let base = edges_buf.len();
    ast.push_edges(node, edges_buf);
    let end = edges_buf.len();
    for i in base..end {
        let (child, _) = edges_buf[i];
        if ast.contains(child) && !(skip_text_children && matches!(ast.node(child), Node::Text(_)))
        {
            changed |= visit(ast, child, recorder, edges_buf);
        }
    }
    edges_buf.truncate(base);
    changed
}

fn is_math_sequence_container(ast: &Ast, node: NodeId) -> bool {
    matches!(
        ast.node(node),
        Node::Root {
            mode: ContentMode::Math,
            ..
        } | Node::Group {
            mode: ContentMode::Math,
            ..
        }
    )
}

fn is_text_sequence_container(ast: &Ast, node: NodeId) -> bool {
    matches!(
        ast.node(node),
        Node::Root {
            mode: ContentMode::Text,
            ..
        } | Node::Group {
            mode: ContentMode::Text,
            ..
        }
    )
}

fn is_text_content_argument(ast: &Ast, node: NodeId) -> bool {
    let Some(ParentLink {
        parent,
        slot: Slot::Argument(index),
    }) = ast.parent(node)
    else {
        return false;
    };

    let args = ast.node(parent).arg_slots();

    matches!(
        args.get(index).and_then(|arg| arg.as_ref()),
        Some(arg) if matches!(arg.value, ArgumentValue::TextContent(_))
    )
}

fn merge_adjacent_primes(ast: &mut Ast, parent: NodeId, recorder: &mut ReportRecorder) -> bool {
    if !has_adjacent_primes(ast, ast.children(parent)) {
        return false;
    }
    let children = ast.children(parent).to_vec();
    let mut next_children = Vec::with_capacity(children.len());
    let mut index = 0;
    let mut changed = false;

    while index < children.len() {
        let Some((count, next_index)) = collect_prime_run(ast, &children, index) else {
            next_children.push(children[index]);
            index += 1;
            continue;
        };

        next_children.push(ast.new_node(Node::Prime { count }));
        recorder.record_prime_run_merge();
        changed = true;
        index = next_index;
    }

    if !changed {
        return false;
    }

    for removed in ast.replace_children(parent, next_children) {
        ast.remove_detached(removed);
    }
    true
}

fn collect_prime_run(ast: &Ast, children: &[NodeId], start: usize) -> Option<(usize, usize)> {
    let mut index = start;
    let mut count = 0;

    while let Some(child) = children.get(index) {
        match ast.node(*child) {
            Node::Prime { count: prime_count } => {
                count += prime_count;
                index += 1;
            }
            _ => break,
        }
    }

    (index > start + 1).then_some((count, index))
}

fn text_sequence_needs_normalization(ast: &Ast, children: &[NodeId]) -> bool {
    let mut prev_text = false;
    for &child in children {
        if let Node::Text(text) = ast.node(child) {
            if prev_text || !is_canonical_nonempty_text(text) {
                return true;
            }
            prev_text = true;
        } else {
            prev_text = false;
        }
    }
    false
}

fn is_canonical_nonempty_text(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut prev_space = false;
    for ch in text.chars() {
        if is_whitespace_char(ch) {
            if ch != ' ' || prev_space {
                return false;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
    }
    true
}

fn normalize_text_sequences(ast: &mut Ast, parent: NodeId, recorder: &mut ReportRecorder) -> bool {
    if !text_sequence_needs_normalization(ast, ast.children(parent)) {
        return false;
    }
    let children = ast.children(parent).to_vec();
    let mut next_children = Vec::with_capacity(children.len());
    let mut index = 0;
    let mut changed = false;

    while index < children.len() {
        let Some((run_end, normalized)) = collect_text_run(ast, &children, index) else {
            next_children.push(children[index]);
            index += 1;
            continue;
        };

        let run_len = run_end - index;
        let singleton = run_len == 1;
        let original = match ast.node(children[index]) {
            Node::Text(text) => text.as_str(),
            _ => unreachable!("text run collector only returns Text nodes"),
        };

        if normalized.is_empty() {
            // Drop the whole empty run from the sequence container.
            recorder.record_text_normalization();
            changed = true;
            index = run_end;
            continue;
        }

        if singleton && original == normalized.as_str() {
            // Already canonical non-empty singleton: keep the original node.
            next_children.push(children[index]);
            index = run_end;
            continue;
        }

        next_children.push(ast.new_node(Node::Text(normalized.into())));
        recorder.record_text_normalization();
        changed = true;
        index = run_end;
    }

    if !changed {
        return false;
    }

    for removed in ast.replace_children(parent, next_children) {
        ast.remove_detached(removed);
    }
    true
}

fn collect_text_run(ast: &Ast, children: &[NodeId], start: usize) -> Option<(usize, String)> {
    let Node::Text(first) = ast.node(children.get(start).copied()?) else {
        return None;
    };

    let mut end = start + 1;
    let mut joined = first.as_str().to_owned();
    while let Some(child) = children.get(end) {
        let Node::Text(text) = ast.node(*child) else {
            break;
        };
        joined.push_str(text);
        end += 1;
    }

    Some((end, normalize_whitespace(&joined)))
}

fn normalize_text_content_slot(ast: &mut Ast, node: NodeId, recorder: &mut ReportRecorder) -> bool {
    let text = match ast.node(node) {
        Node::Text(text) if is_canonical_nonempty_text(text) => return false,
        Node::Text(text) => text.clone(),
        _ => return false,
    };
    let normalized = normalize_whitespace(&text);

    if normalized.is_empty() {
        ast.replace_node_drop_detached_children(
            node,
            Node::Group {
                mode: ContentMode::Text,
                kind: GroupKind::Implicit,
                children: Vec::new(),
            },
        );
        recorder.record_text_normalization();
        return true;
    }

    if normalized == text {
        return false;
    }

    ast.replace_node(node, Node::Text(normalized.into()));
    recorder.record_text_normalization();
    true
}

fn normalize_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_ws = false;
    for ch in input.chars() {
        if is_whitespace_char(ch) {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(ch);
            in_ws = false;
        }
    }
    out
}
