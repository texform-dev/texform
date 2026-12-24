//! Boundary hazards and the boundary separation step.
//!
//! A boundary hazard is an adjacency that serialization and reparsing would
//! change. A parsed tree never has one, but deleting, replacing, or inserting
//! nodes can create three kinds:
//!
//! - Command capture: a known command reads a following sibling as an omitted
//!   trailing argument, as in `\sin{}[2]` → `\sin[2]` when the `physics`
//!   `\sin` takes `o`.
//! - Environment capture: an environment reads the first token of its body as
//!   an omitted trailing optional argument, as in
//!   `\begin{aligned}{}[a]\end{aligned}` → `\begin{aligned}[a]\end{aligned}`.
//! - Text-mode space swallowing: in text mode, a control word drops the space
//!   that starts a following text node, as in `\ldots{} and` → `\ldots and`.
//!
//! Once the enabled phases converge on a changed tree, the engine removes
//! these hazards with [`separate_boundaries`] and re-converges the enabled
//! phases on the separated tree inside the same round budget, so the result
//! is a fixed point. FlattenGroups uses the same predicates so that a single
//! unwrap creates no hazard at the adjacencies it changes. Across several
//! unwraps it can still create one: in `{\MoveEqLeft{[1.5}}]`, the inner
//! group's `[` is left unclosed before the outer `}`, so that group is
//! unwrapped, and unwrapping the outer group then meets the `]`, which that
//! unwrap does not check. Boundary separation removes such hazards, giving
//! `\MoveEqLeft{}[1.5]`.

use crate::ast::{
    ArgumentSlot, Ast, ContentMode, GroupKind, Node, NodeId, Slot, arg_slot_is_omitted,
};
use crate::knowledge::{ArgForm, Catalog, DelimiterToken};
use crate::parse::{is_backtracking_optional_scalar, optional_scalar_reads, row_break_rejects};
use texform_core::lexer::is_whitespace_char;
use texform_knowledge::specs::ParsedArgSpec;

/// Whether the nearest node of `before`, walked backwards from a boundary, is
/// a known command that would read the first token of `after` as an omitted
/// trailing argument. Whitespace text between them counts as a leading space.
///
/// `catalog` resolves the active records of `mode`, the mode of the sequence
/// holding both sides. `after_end` tells whether `after` runs to the end of
/// its sequence; see [`AfterEnd`].
pub(crate) fn boundary_captures<'a, 'r>(
    ast: &Ast,
    catalog: impl Fn(ContentMode) -> &'r Catalog,
    mode: ContentMode,
    before: impl Iterator<Item = &'a NodeId>,
    after: impl Iterator<Item = &'a NodeId>,
    after_end: AfterEnd,
) -> bool {
    let mut after_space = false;
    let mut before = before.copied().skip_while(|&node| {
        let space = is_whitespace_text(ast, node);
        after_space |= space;
        space
    });
    // A command carrying scripts has already stopped reading arguments.
    let Some((name, args)) = before.next().and_then(|node| match ast.node(node) {
        Node::Command {
            name,
            args,
            known: true,
        }
        | Node::Declarative { name, args } => Some((name, args)),
        _ => None,
    }) else {
        return false;
    };
    // Only a command with at least one omitted trailing slot can capture a
    // following sibling; skip catalog lookup for zero-arg and fully-supplied
    // commands.
    if !has_omitted_trailing_slot(args) {
        return false;
    }
    let cat = catalog(mode);
    if !cat.may_capture_trailing(name) {
        return false;
    }
    let Some(record) = cat.lookup_command(name) else {
        return false;
    };
    trailing_slots_capture(
        ast,
        catalog(ContentMode::Math),
        &record.argspec,
        args,
        after,
        CaptureContext {
            unclosed_rejected: after_end.rejects_unclosed_bracket(ast),
            after_space,
            serialized_space: mode == ContentMode::Math,
            row_break: name.as_str() == "\\",
        },
    )
}

/// Whether the known environment `env` would read the first token of its body
/// as an omitted trailing argument. `body` iterates the body's children, up to
/// `body_end` as in [`boundary_captures`].
pub(crate) fn environment_captures<'a, 'r>(
    ast: &Ast,
    catalog: impl Fn(ContentMode) -> &'r Catalog,
    env: NodeId,
    body: impl Iterator<Item = &'a NodeId>,
    body_end: AfterEnd,
) -> bool {
    sequence_mode_of(ast, env)
        .is_some_and(|mode| environment_captures_in(ast, catalog, mode, env, body, body_end))
}

/// [`environment_captures`] for an environment in a sequence of `mode`, which
/// may be detached.
pub(crate) fn environment_captures_in<'a, 'r>(
    ast: &Ast,
    catalog: impl Fn(ContentMode) -> &'r Catalog,
    mode: ContentMode,
    env: NodeId,
    body: impl Iterator<Item = &'a NodeId>,
    body_end: AfterEnd,
) -> bool {
    let Node::Environment {
        name,
        args,
        known: true,
        ..
    } = ast.node(env)
    else {
        return false;
    };
    if !has_omitted_trailing_slot(args) {
        return false;
    }
    let Some(record) = catalog(mode).lookup_env(name) else {
        return false;
    };
    trailing_slots_capture(
        ast,
        catalog(ContentMode::Math),
        &record.argspec,
        args,
        body,
        CaptureContext {
            unclosed_rejected: body_end.rejects_unclosed_bracket(ast),
            // The body follows `\begin{name}`'s closing brace, not a control
            // sequence, so the serializer adds no space before it.
            ..CaptureContext::default()
        },
    )
}

/// Whether, in text mode, the last node of `before` is a control word that
/// ends its serialization and the first node of `after` is text starting with
/// whitespace. The lexer drops spaces after a control word, so reparsing
/// would lose that space.
pub(crate) fn swallows_leading_space<'a>(
    ast: &Ast,
    mode: ContentMode,
    mut before: impl Iterator<Item = &'a NodeId>,
    mut after: impl Iterator<Item = &'a NodeId>,
) -> bool {
    mode == ContentMode::Text
        && before
            .next()
            .is_some_and(|&node| ends_with_control_word(ast, node))
        && after.next().is_some_and(
            |&node| matches!(ast.node(node), Node::Text(text) if text.starts_with(is_whitespace_char)),
        )
}

/// Whether a sequence boundary is a command capture or a text-mode space
/// swallow.
pub(crate) fn sequence_boundary_hazard<'a, 'r, B, A>(
    ast: &Ast,
    catalog: impl Fn(ContentMode) -> &'r Catalog,
    mode: ContentMode,
    before: B,
    after: A,
    after_end: AfterEnd,
) -> bool
where
    B: Iterator<Item = &'a NodeId> + Clone,
    A: Iterator<Item = &'a NodeId> + Clone,
{
    boundary_captures(ast, catalog, mode, before.clone(), after.clone(), after_end)
        || swallows_leading_space(ast, mode, before, after)
}

/// What follows the last node of an `after` iterator in the serialization.
///
/// A backtracking optional scalar slot (`:L`, `:I`, `:R`, `:CS`, `:D`) reads
/// `[`, a scalar, and then requires `]`, or rewinds and stays absent. When the
/// `[` after a command has no `]` among the remaining nodes of its sequence,
/// the slot can still take it only if a scalar can continue past the end of
/// the sequence and meet a `]` there, so the decision depends on what closes
/// the sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterEnd {
    /// `after` reaches the last child of this root or group.
    Sequence(NodeId),
    /// More nodes may follow `after`, as for a group spliced in front of the
    /// scripts it carried.
    Open,
}

impl AfterEnd {
    /// Whether an unclosed `[` at the end of `after` stays a literal bracket
    /// for every backtracking optional scalar slot.
    ///
    /// What follows such a sequence on reparse is the end of input (the root,
    /// and argument contents, which the parser reads in a bounded window),
    /// `}` (a brace group), `\end{` (an environment body), or `$` (inline
    /// math). No scalar reads `}`, `{`, or `$`, and the only control sequence
    /// among them, `\end`, is followed by `{` rather than `]`. A
    /// `\left...\right` group ends with `\right` and an infix operand
    /// meets the infix command; a control-sequence slot reads either one and
    /// may then meet `]`, as in `\right]`, so those sequences stay
    /// conservative.
    fn rejects_unclosed_bracket(self, ast: &Ast) -> bool {
        let AfterEnd::Sequence(sequence) = self else {
            return false;
        };
        match ast.node(sequence) {
            Node::Root { .. } => true,
            Node::Group {
                kind: GroupKind::Explicit | GroupKind::Implicit | GroupKind::InlineMath,
                ..
            } => ast
                .parent(sequence)
                .is_some_and(|link| !matches!(link.slot, Slot::InfixLeft | Slot::InfixRight)),
            _ => false,
        }
    }
}

/// Removes every boundary hazard from the tree and returns the separators it
/// inserted: empty groups, or groups wrapping the capturing commands.
///
/// An environment capture gets an empty group at the start of the body. A
/// command capture or a swallowed space gets an empty group after the command,
/// unless the command would read that group too; then the command is wrapped
/// in a group, as in `{\grad}{}^2`. When the wrapped group is itself read by
/// a preceding command, the group grows left over that command, as in
/// `{\curl\div}[a]`, and stops before a declarative command so that its scope
/// is not cut. A hazard left at such a stop remains in the tree.
pub(crate) fn separate_boundaries<'r>(
    ast: &mut Ast,
    catalog: impl Fn(ContentMode) -> &'r Catalog + Copy,
) -> Vec<NodeId> {
    if !ast.may_have_omitted_arg_slot() && !ast.may_have_text() {
        return Vec::new();
    }

    // Fast pre-scan: avoid allocating candidate lists or walking the tree in
    // preorder when 0 or 1 environment/sequence can have a hazard.
    enum Scan {
        None,
        Env(NodeId),
        Seq(NodeId),
        Many,
    }
    let mut scan = Scan::None;
    let _ = ast.try_for_each_reachable_node(|id, node| {
        let hit = match node {
            Node::Environment {
                args, known: true, ..
            } if has_omitted_trailing_slot(args) => Some(Scan::Env(id)),
            Node::Root { children, mode } | Node::Group { children, mode, .. }
                if sequence_has_hazard_candidate(ast, children, *mode, catalog) =>
            {
                Some(Scan::Seq(id))
            }
            _ => None,
        };
        if let Some(next) = hit {
            if matches!(scan, Scan::None) {
                scan = next;
            } else {
                scan = Scan::Many;
                return std::ops::ControlFlow::Break(());
            }
        }
        std::ops::ControlFlow::Continue(())
    });
    let mut separated = Vec::new();
    match scan {
        Scan::None => return separated,
        Scan::Env(env) => {
            separate_env(ast, catalog, env, &mut separated);
            return separated;
        }
        Scan::Seq(seq) => {
            separate_sequence(ast, catalog, seq, &mut separated);
            return separated;
        }
        Scan::Many => {}
    }

    let mut envs = Vec::new();
    let mut sequences = Vec::new();

    // Single preorder walk collecting both environments and candidate sequences.
    ast.visit_preorder(ast.root(), |id| match ast.node(id) {
        Node::Environment {
            args, known: true, ..
        } if has_omitted_trailing_slot(args) => envs.push(id),
        Node::Root { children, mode } | Node::Group { children, mode, .. }
            if sequence_has_hazard_candidate(ast, children, *mode, catalog) =>
        {
            sequences.push(id);
        }
        _ => {}
    });

    for env in envs {
        separate_env(ast, catalog, env, &mut separated);
    }

    // If environment separation inserted a separator into a body that wasn't
    // previously in `sequences`, its children are `[empty_group, ...]` which
    // only adds a non-command prefix and cannot create a new command hazard
    // without an existing command sibling.
    for sequence in sequences {
        separate_sequence(ast, catalog, sequence, &mut separated);
    }
    separated
}

fn separate_env<'r>(
    ast: &mut Ast,
    catalog: impl Fn(ContentMode) -> &'r Catalog + Copy,
    env: NodeId,
    separated: &mut Vec<NodeId>,
) {
    let Node::Environment { body, .. } = ast.node(env) else {
        unreachable!("preorder scan collected only environments");
    };
    let body = *body;
    if environment_captures(
        ast,
        catalog,
        env,
        ast.children(body).iter(),
        AfterEnd::Sequence(body),
    ) {
        let mode = sequence_mode(ast, body).unwrap_or(ContentMode::Math);
        let separator = empty_group(ast, mode);
        ast.insert_child(body, 0, separator);
        separated.push(separator);
    }
}

fn separate_sequence<'r>(
    ast: &mut Ast,
    catalog: impl Fn(ContentMode) -> &'r Catalog + Copy,
    sequence: NodeId,
    separated: &mut Vec<NodeId>,
) {
    let Some(mode) = sequence_mode(ast, sequence) else {
        return;
    };
    let mut index = 0;
    while index < ast.children(sequence).len() {
        let children = ast.children(sequence);
        let candidate = match ast.node(children[index]) {
            Node::Command {
                name,
                args,
                known: true,
            }
            | Node::Declarative { name, args } => {
                (has_omitted_trailing_slot(args) && catalog(mode).may_capture_trailing(name))
                    || mode == ContentMode::Text
            }
            Node::Command { known: false, .. } => mode == ContentMode::Text,
            _ => false,
        };
        let (before, after) = children.split_at(index + 1);
        if !candidate
            || after.is_empty()
            || !sequence_boundary_hazard(
                ast,
                catalog,
                mode,
                before.iter().rev(),
                after.iter(),
                AfterEnd::Sequence(sequence),
            )
        {
            index += 1;
            continue;
        }
        match separate_after(ast, catalog, sequence, mode, index) {
            Some(separator) => {
                separated.push(separator);
                let Some(Slot::GroupChild(at)) = ast.slot(separator) else {
                    unreachable!("a separator is a sequence child");
                };
                index = at + 1;
            }
            None => index += 1,
        }
    }
}

/// Separates the command at `index` from what follows it. Returns the
/// separator, after which scanning resumes, or `None` when the hazard is left
/// in place.
fn separate_after<'r>(
    ast: &mut Ast,
    catalog: impl Fn(ContentMode) -> &'r Catalog + Copy,
    sequence: NodeId,
    mode: ContentMode,
    index: usize,
) -> Option<NodeId> {
    let probe = empty_group(ast, mode);
    let reads_group = |ast: &Ast, end: usize| {
        boundary_captures(
            ast,
            catalog,
            mode,
            ast.children(sequence)[..end].iter().rev(),
            std::iter::once(&probe),
            AfterEnd::Open,
        )
    };
    if !reads_group(ast, index + 1) {
        ast.insert_child(sequence, index + 1, probe);
        return Some(probe);
    }
    // Wrapping a declarative command would cut its scope at the group.
    if matches!(
        ast.node(ast.children(sequence)[index]),
        Node::Declarative { .. }
    ) {
        ast.remove_detached(probe);
        return None;
    }
    let mut start = index;
    loop {
        let children = ast.children(sequence);
        let Some(previous) = (0..start)
            .rev()
            .find(|&at| !is_whitespace_text(ast, children[at]))
        else {
            break;
        };
        if matches!(ast.node(children[previous]), Node::Declarative { .. })
            || !reads_group(ast, start)
        {
            break;
        }
        start = previous;
    }
    ast.remove_detached(probe);
    let wrapped = ast.detach_children_range(sequence, start..index + 1);
    let group = ast.new_node(Node::Group {
        children: wrapped,
        kind: GroupKind::Explicit,
        mode,
    });
    ast.insert_child(sequence, start, group);
    Some(group)
}

/// What surrounds the tokens that [`trailing_slots_capture`] checks.
#[derive(Clone, Copy, Default)]
struct CaptureContext {
    /// A `[` that nothing after the boundary closes stays a literal bracket for
    /// backtracking optional scalar slots; see
    /// [`AfterEnd::rejects_unclosed_bracket`].
    unclosed_rejected: bool,
    /// The source has a space at the boundary.
    after_space: bool,
    /// The serializer writes a space between the command and a following `[` or
    /// `*`, as it does after a control sequence in math mode (`\\ *`).
    serialized_space: bool,
    /// The arguments belong to `\\`, where the parser reports an unread `[`
    /// that follows directly instead of leaving it as content.
    row_break: bool,
}

/// Whether arguments after the last supplied slot in `args` could take the
/// first non-space token of `after`. A slot that rejects a leading space cannot
/// take a token after a space, written in the source or by the serializer.
fn trailing_slots_capture<'a>(
    ast: &Ast,
    math_catalog: &Catalog,
    spec: &ParsedArgSpec,
    args: &[ArgumentSlot],
    after: impl Iterator<Item = &'a NodeId>,
    context: CaptureContext,
) -> bool {
    let CaptureContext {
        unclosed_rejected,
        mut after_space,
        serialized_space,
        row_break,
    } = context;
    let mut after = after.copied();
    let Some(next) = after.find(|&node| {
        let space = is_whitespace_text(ast, node);
        after_space |= space;
        !space
    }) else {
        return false;
    };
    // Scan past `next` only when a backtracking optional scalar slot needs it.
    let mut bracket: Option<BracketContent> = None;
    if let Node::Text(text) = ast.node(next) {
        after_space |= text.starts_with(is_whitespace_char);
    }
    after_space |=
        serialized_space && (starts_with_char(ast, next, '[') || starts_with_char(ast, next, '*'));
    let spec = spec.args;
    if spec.len() != args.len() {
        return false;
    }
    // Arguments are read in order, so only slots after the last supplied one
    // can still take a following token.
    let start = args
        .iter()
        .rposition(is_supplied)
        .map_or(0, |last| last + 1);
    for slot in &spec[start..] {
        if slot.required {
            return false;
        }
        if after_space && slot.no_leading_space {
            continue;
        }
        if form_opens_with(ast, &slot.form, next) {
            // An optional backtracking scalar slot rejects bracket content of
            // the wrong type and stays absent, leaving the brackets to later
            // slots.
            let rejects = matches!(slot.form, ArgForm::Standard)
                && is_backtracking_optional_scalar(slot.kind)
                && match bracket.get_or_insert_with(|| bracket_content(ast, next, after.by_ref())) {
                    BracketContent::Text(text) => {
                        optional_scalar_reads(slot, text, math_catalog) == Some(false)
                            && !(row_break && row_break_rejects(text))
                    }
                    BracketContent::NonScalar => !row_break,
                    BracketContent::Unclosed => unclosed_rejected && !row_break,
                    BracketContent::Unknown => false,
                };
            if rejects {
                continue;
            }
            return true;
        }
    }
    false
}

/// Classification of the nodes between `[` and the first `]` after it for
/// backtracking optional scalar slots (`:L`, `:I`, `:R`, `:CS`, `:D`).
enum BracketContent {
    /// Compact LaTeX text inside `[...]`, ready for [`optional_scalar_reads`].
    Text(String),
    /// A node inside `[...]` (such as an explicit brace group, script, or
    /// command with arguments) that no backtracking scalar parser can accept.
    NonScalar,
    /// No scanned node closes the `[` or rules out a scalar. Whether a slot
    /// reads it depends on what follows the scanned nodes.
    Unclosed,
    /// Cannot determine safely (such as an infix or error node), so callers
    /// must treat the slot as potentially capturing.
    Unknown,
}

enum ScanStep {
    Continue,
    Closed,
    NonScalar,
    Unknown,
}

/// Appends `piece` up to a closing bracket; reports whether one was found.
fn push_until_close(text: &mut String, piece: &str) -> bool {
    match piece.find(']') {
        Some(end) => {
            text.push_str(&piece[..end]);
            true
        }
        None => {
            text.push_str(piece);
            false
        }
    }
}

fn scan_bracket_node(
    ast: &Ast,
    node: NodeId,
    text: &mut String,
    ends_control_word: &mut bool,
) -> ScanStep {
    match ast.node(node) {
        Node::Char(']') => ScanStep::Closed,
        Node::Char(c) => {
            if *ends_control_word && c.is_ascii_alphabetic() {
                text.push(' ');
            }
            text.push(*c);
            *ends_control_word = false;
            ScanStep::Continue
        }
        Node::Text(piece) => {
            if *ends_control_word && piece.starts_with(|c: char| c.is_ascii_alphabetic()) {
                text.push(' ');
            }
            *ends_control_word = false;
            if push_until_close(text, piece) {
                ScanStep::Closed
            } else {
                ScanStep::Continue
            }
        }
        Node::Command { name, args, .. } | Node::Declarative { name, args } => {
            if args.iter().any(is_supplied) {
                return ScanStep::NonScalar;
            }
            if name.is_empty() {
                return ScanStep::Unknown;
            }
            text.push('\\');
            text.push_str(name);
            *ends_control_word = name.chars().all(|c| c.is_ascii_alphabetic());
            ScanStep::Continue
        }
        Node::Group {
            kind: GroupKind::Implicit,
            children,
            ..
        } => {
            for &child in children {
                match scan_bracket_node(ast, child, text, ends_control_word) {
                    ScanStep::Continue => {}
                    stop => return stop,
                }
            }
            ScanStep::Continue
        }
        Node::Group { .. }
        | Node::Environment { .. }
        | Node::Prime { .. }
        | Node::ActiveSpace
        | Node::AlignmentTab => ScanStep::NonScalar,
        Node::Scripted {
            base,
            subscript,
            superscript,
        } => {
            // Scan `base` first so `[1.5]^2` (where `base` is `]`) closes the
            // bracket rather than being misclassified as non-scalar.
            match scan_bracket_node(ast, *base, text, ends_control_word) {
                ScanStep::Continue if subscript.is_some() || superscript.is_some() => {
                    ScanStep::NonScalar
                }
                step => step,
            }
        }
        Node::Infix { .. } | Node::Error { .. } | Node::Root { .. } => ScanStep::Unknown,
    }
}

/// Inspect the content between the `[` that `first` opens with and the first
/// `]` after it, formatted as the compact serializer writes it.
fn bracket_content(ast: &Ast, first: NodeId, rest: impl Iterator<Item = NodeId>) -> BracketContent {
    let mut text = String::new();
    match ast.node(first) {
        Node::Char('[') => {}
        Node::Text(piece) => {
            let Some(after_open) = piece
                .trim_start_matches(is_whitespace_char)
                .strip_prefix('[')
            else {
                return BracketContent::Unknown;
            };
            if push_until_close(&mut text, after_open) {
                return BracketContent::Text(text);
            }
        }
        Node::Scripted {
            base,
            subscript,
            superscript,
        } if (subscript.is_some() || superscript.is_some())
            && matches!(ast.node(first_token(ast, *base)), Node::Char('[')) =>
        {
            return BracketContent::NonScalar;
        }
        _ => return BracketContent::Unknown,
    }
    let mut ends_control_word = false;
    for node in rest {
        match scan_bracket_node(ast, node, &mut text, &mut ends_control_word) {
            ScanStep::Continue => {}
            ScanStep::Closed => return BracketContent::Text(text),
            ScanStep::NonScalar => return BracketContent::NonScalar,
            ScanStep::Unknown => return BracketContent::Unknown,
        }
    }
    BracketContent::Unclosed
}

/// An absent star is stored as `false` rather than as an empty slot.
#[inline]
fn is_supplied(slot: &ArgumentSlot) -> bool {
    !arg_slot_is_omitted(slot)
}

/// Whether `args` ends with an unsupplied slot (absent optional/delimited or
/// `Star(false)`). Only such commands or environments can capture a trailing
/// sibling.
#[inline]
fn has_omitted_trailing_slot(args: &[ArgumentSlot]) -> bool {
    args.last().is_some_and(arg_slot_is_omitted)
}

/// Fast check for whether a sequence of `children` in `mode` contains any node
/// that could trigger a command capture or text-mode space swallow.
#[inline]
fn sequence_has_hazard_candidate<'r>(
    ast: &Ast,
    children: &[NodeId],
    mode: ContentMode,
    catalog: impl Fn(ContentMode) -> &'r Catalog,
) -> bool {
    if children.len() < 2 {
        return false;
    }
    if mode == ContentMode::Math && !ast.may_have_omitted_arg_slot() {
        return false;
    }
    let cat = catalog(mode);
    let last_idx = children.len() - 1;
    for i in 0..last_idx {
        match ast.node(children[i]) {
            Node::Command {
                name,
                args,
                known: true,
            }
            | Node::Declarative { name, args } => {
                if has_omitted_trailing_slot(args) && cat.may_capture_trailing(name) {
                    return true;
                }
                if mode == ContentMode::Text
                    && matches!(
                        ast.node(children[i + 1]),
                        Node::Text(text) if text.starts_with(is_whitespace_char)
                    )
                {
                    return true;
                }
            }
            Node::Command { known: false, .. } if mode == ContentMode::Text => {
                if matches!(
                    ast.node(children[i + 1]),
                    Node::Text(text) if text.starts_with(is_whitespace_char)
                ) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether `node` serializes as a control word with nothing after it.
fn ends_with_control_word(ast: &Ast, node: NodeId) -> bool {
    match ast.node(node) {
        Node::Command { name, args, .. } | Node::Declarative { name, args } => {
            !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphabetic())
                && !args.iter().any(is_supplied)
        }
        _ => false,
    }
}

fn empty_group(ast: &mut Ast, mode: ContentMode) -> NodeId {
    ast.new_node(Node::Group {
        children: Vec::new(),
        kind: GroupKind::Explicit,
        mode,
    })
}

fn sequence_mode(ast: &Ast, sequence: NodeId) -> Option<ContentMode> {
    match ast.node(sequence) {
        Node::Root { mode, .. } | Node::Group { mode, .. } => Some(*mode),
        _ => None,
    }
}

/// The mode of the sequence holding `node`.
fn sequence_mode_of(ast: &Ast, node: NodeId) -> Option<ContentMode> {
    let parent = ast.parent_id(node)?;
    match ast.node(parent) {
        Node::Scripted { .. } => sequence_mode_of(ast, parent),
        _ => sequence_mode(ast, parent),
    }
}

fn is_whitespace_text(ast: &Ast, node: NodeId) -> bool {
    matches!(ast.node(node), Node::Text(text) if text.chars().all(is_whitespace_char))
}

/// Whether `node` begins with a token that opens an argument of `form`.
fn form_opens_with(ast: &Ast, form: &ArgForm, node: NodeId) -> bool {
    match form {
        ArgForm::Standard => starts_with_char(ast, node, '['),
        ArgForm::Star => starts_with_char(ast, node, '*'),
        ArgForm::Group => starts_with_brace_group(ast, node),
        ArgForm::Delimited { open, .. } => starts_with_token(ast, node, open),
        ArgForm::Paired { pairs } => pairs
            .iter()
            .any(|(open, _)| starts_with_token(ast, node, open)),
        ArgForm::Until { .. } => false,
    }
}

fn starts_with_token(ast: &Ast, node: NodeId, token: &DelimiterToken) -> bool {
    match token {
        // A brace delimiter is read as a brace group, which the AST keeps as
        // a group node rather than as characters.
        DelimiterToken::Char('{') => starts_with_brace_group(ast, node),
        DelimiterToken::Char(c) => starts_with_char(ast, node, *c),
        DelimiterToken::ControlSeq(control) => matches!(
            ast.node(first_token(ast, node)),
            Node::Command { name, .. } if name == control.as_ref()
        ),
    }
}

fn starts_with_brace_group(ast: &Ast, node: NodeId) -> bool {
    matches!(
        ast.node(first_token(ast, node)),
        Node::Group {
            kind: GroupKind::Explicit | GroupKind::Implicit,
            ..
        }
    )
}

fn starts_with_char(ast: &Ast, node: NodeId, c: char) -> bool {
    match ast.node(first_token(ast, node)) {
        Node::Char(value) => *value == c,
        Node::Text(text) => text.trim_start_matches(is_whitespace_char).starts_with(c),
        _ => false,
    }
}

/// The node that serializes first: scripts follow their base.
fn first_token(ast: &Ast, node: NodeId) -> NodeId {
    match ast.node(node) {
        Node::Scripted { base, .. } => first_token(ast, *base),
        _ => node,
    }
}

#[cfg(test)]
mod tests {
    use texform_knowledge::builtin::base;
    use texform_knowledge::specs::CommandKind;

    use super::*;
    use crate::parse::{ParseConfig, ParseContext};
    use crate::rewrite::rule_context::RuleContext;
    use crate::rewrite::{
        PackageName, Plan, RewriteRule, RuleConsumes, RuleEffect, RuleKey, RuleLevel, RuleMeta,
        RuleProduces, RuleTarget,
    };
    use crate::round_trip::{self, Check, Outcome};
    use crate::serialize::serialize;
    use crate::{
        BuildConfig, FinalizeAstConfig, FlattenGroupsConfig, LowerAttributesConfig, Profile,
        RewriteConfig, TransformConfig, TransformContext,
    };

    const PHYSICS: &[&str] = round_trip::PHYSICS_PACKAGES;
    const DEFAULT: &[&str] = round_trip::DEFAULT_PACKAGES;

    fn parse(parse_ctx: &ParseContext, source: &str) -> Ast {
        crate::parse_to_ast_for_test(parse_ctx, source, &ParseConfig::default())
    }

    fn engine(parse_ctx: &ParseContext, profile: Profile) -> TransformContext {
        TransformContext::from_build_config(BuildConfig::profile(profile), parse_ctx).unwrap()
    }

    fn assert_round_trip(parse_ctx: &ParseContext, engine: &TransformContext, ast: &Ast) {
        let failures = round_trip::check_transformed(parse_ctx, engine, ast);
        assert!(
            failures.is_empty(),
            "{}: {}",
            serialize(ast),
            failures
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        );
    }

    /// Each kind of boundary hazard is separated in the documented form, and
    /// the result passes every transformed-tree check.
    #[test]
    fn boundary_hazards_are_separated() {
        for (packages, profile, source, expected) in [
            (
                PHYSICS,
                Profile::Corpus,
                r"\ln\badbreak[2]x",
                r"\ln { } [ 2 ] x",
            ),
            (
                PHYSICS,
                Profile::Corpus,
                r"\cos\allowbreak[n]x",
                r"\cos { } [ n ] x",
            ),
            (
                PHYSICS,
                Profile::Corpus,
                r"\sin\mathstrut[2]x",
                r"\sin { } [ 2 ] x",
            ),
            (
                PHYSICS,
                Profile::Equiv,
                r"\sin\quad[2]x",
                r"\sin { } [ 2 ] x",
            ),
            (
                PHYSICS,
                Profile::Equiv,
                r"\log\enspace[2](n)",
                r"\log { } [ 2 ] ( n )",
            ),
            (
                PHYSICS,
                Profile::Corpus,
                r"\sin\nobreak(x)",
                r"\sin { } ( x )",
            ),
            (PHYSICS, Profile::Equiv, r"\sin\quad(x)", r"\sin { } ( x )"),
            (PHYSICS, Profile::Equiv, r"\dd\quad[x", r"{ \dd } [ x"),
            (
                PHYSICS,
                Profile::Equiv,
                r"\qty\enspace|x|",
                r"{ \qty } | x |",
            ),
            (
                PHYSICS,
                Profile::Corpus,
                r"\mqty\strut(a)",
                r"{ \mqty } ( a )",
            ),
            (PHYSICS, Profile::Authoring, r"\smqty\ast", r"{ \smqty } *"),
            (
                PHYSICS,
                Profile::Equiv,
                r"\curl\div\big[a]",
                r"{ \curl \div } [ a ]",
            ),
            (
                PHYSICS,
                Profile::Equiv,
                r"\grad\enspace'^2",
                r"{ \grad } { } ^ { \prime 2 }",
            ),
            (
                PHYSICS,
                Profile::Equiv,
                r"\ln\big[2\big]x",
                r"\ln { } [ 2 ] x",
            ),
            // An optional real slot would read `[1.5]` (including when `]`
            // carries a script, as in `[1.5]^2`), while rejected content stays
            // in place without a separator.
            (
                DEFAULT,
                Profile::Equiv,
                r"\MoveEqLeft\quad[1.5]x",
                r"\MoveEqLeft { } [ 1 . 5 ] x",
            ),
            (
                DEFAULT,
                Profile::Equiv,
                r"\MoveEqLeft\quad[1.5]^2",
                r"\MoveEqLeft { } [ 1 . 5 ] ^ { 2 }",
            ),
            (
                DEFAULT,
                Profile::Equiv,
                r"\begin{aligned}\big[a]\end{aligned}",
                r"\begin {aligned} { } [ a ] \end {aligned}",
            ),
            (
                DEFAULT,
                Profile::Equiv,
                r"\begin{aligned}\quad[a]\end{aligned}",
                r"\begin {aligned} { } [ a ] \end {aligned}",
            ),
            (
                DEFAULT,
                Profile::Corpus,
                r"\begin{aligned}\mathstrut[a]\end{aligned}",
                r"\begin {aligned} { } [ a ] \end {aligned}",
            ),
            (
                DEFAULT,
                Profile::Equiv,
                r"\begin{aligned}\big[a\end{aligned}",
                r"\begin {aligned} { } [ a \end {aligned}",
            ),
            (
                DEFAULT,
                Profile::Equiv,
                r"\text{\ldots\quad{} and}",
                r"\text {\ldots{} and}",
            ),
            // FlattenGroups keeps the braces that already separate them.
            (
                DEFAULT,
                Profile::Corpus,
                r"\text{{\ldots} and}",
                r"\text {{\ldots} and}",
            ),
            (
                DEFAULT,
                Profile::Corpus,
                r"\mbox{\S{} b}",
                r"\mbox {\S{} b}",
            ),
        ] {
            let parse_ctx = ParseContext::from_packages(packages);
            let engine = engine(&parse_ctx, profile);
            let mut ast = parse(&parse_ctx, source);
            let separated = engine
                .run_counting_separations(&mut ast, &parse_ctx, engine.default_config())
                .unwrap();
            assert_eq!(serialize(&ast), expected, "{source}");
            assert!(
                separated > 0 || source.contains("{\\ldots}") || source.contains("\\S{}"),
                "{source}"
            );
            assert_round_trip(&parse_ctx, &engine, &ast);
        }
    }

    #[test]
    fn backtracking_optional_scalars_skip_unneeded_separators_and_guard_matches() {
        use crate::parse::{AllowedMode, CommandItem, ParseContextBuilder};

        let parse_ctx = ParseContextBuilder::default()
            .packages(DEFAULT)
            .item(CommandItem::new(
                "csopt",
                CommandKind::Prefix,
                AllowedMode::Math,
                "o:CS",
            ))
            .item(CommandItem::new(
                "csoptn",
                CommandKind::Prefix,
                AllowedMode::Math,
                "o:CS?",
            ))
            .item(CommandItem::new(
                "dopt",
                CommandKind::Prefix,
                AllowedMode::Math,
                "o:D",
            ))
            .item(CommandItem::new(
                "doptn",
                CommandKind::Prefix,
                AllowedMode::Math,
                "o:D?",
            ))
            .build()
            .unwrap();
        let equiv = engine(&parse_ctx, Profile::Equiv);

        // Bracket content that the backtracking scalar slot rejects must not
        // get a redundant `{}` separator, and must still round-trip cleanly.
        for (source, expected) in [
            (r"\MoveEqLeft\quad[\alpha]x", r"\MoveEqLeft [ \alpha ] x"),
            (r"\MoveEqLeft\quad[x^2]x", r"\MoveEqLeft [ x ^ { 2 } ] x"),
            (
                r"\MoveEqLeft\quad[\left(1.5\right)]x",
                r"\MoveEqLeft [ \left ( 1 . 5 \right ) ] x",
            ),
            (
                r"\MoveEqLeft\quad[\frac{1}{2}]x",
                r"\MoveEqLeft [ \frac { 1 } { 2 } ] x",
            ),
            (r"\MoveEqLeft\quad[^2]x", r"\MoveEqLeft [ ^ { 2 } ] x"),
            (r"\MoveEqLeft\quad[x]^2", r"\MoveEqLeft [ x ] ^ { 2 }"),
            (r"\csopt\quad[x]x", r"\csopt [ x ] x"),
            (r"\csopt\quad[\alpha\beta]x", r"\csopt [ \alpha \beta ] x"),
            (r"\csopt\quad[\alpha x]x", r"\csopt [ \alpha x ] x"),
            (
                r"\csopt\quad[\frac{1}{2}]x",
                r"\csopt [ \frac { 1 } { 2 } ] x",
            ),
            (r"\csopt\quad[\alpha^2]x", r"\csopt [ \alpha ^ { 2 } ] x"),
            (r"\csoptn\quad[x]x", r"\csoptn [ x ] x"),
            (r"\dopt\quad[\alpha]x", r"\dopt [ \alpha ] x"),
            (r"\dopt\quad[x]x", r"\dopt [ x ] x"),
            (r"\dopt\quad[(\alpha)]x", r"\dopt [ ( \alpha ) ] x"),
            (r"\dopt\quad[(^2)]x", r"\dopt [ ( ^ { 2 } ) ] x"),
            (r"\doptn\quad[x]x", r"\doptn [ x ] x"),
        ] {
            let mut ast = parse(&parse_ctx, source);
            let separated = equiv
                .run_counting_separations(&mut ast, &parse_ctx, equiv.default_config())
                .unwrap();
            assert_eq!(separated, 0, "{source} should not insert a separator");
            assert_eq!(serialize(&ast), expected, "{source}");
            assert_round_trip(&parse_ctx, &equiv, &ast);
        }

        // An explicit brace group kept inside `[...]` is rejected by every
        // backtracking scalar slot; when FlattenGroups removes it, the inner
        // value becomes visible and does need a separator.
        let keep_groups = TransformConfig {
            flatten_groups: FlattenGroupsConfig::DISABLED,
            ..*equiv.default_config()
        };
        for (source, expected) in [
            (r"\MoveEqLeft\quad[{1.5}]x", r"\MoveEqLeft [ { 1 . 5 } ] x"),
            (r"\csopt\quad[{\alpha}]x", r"\csopt [ { \alpha } ] x"),
            (r"\dopt\quad[{(}]x", r"\dopt [ { ( } ] x"),
        ] {
            let mut ast = parse(&parse_ctx, source);
            let separated = equiv
                .run_counting_separations(&mut ast, &parse_ctx, &keep_groups)
                .unwrap();
            assert_eq!(separated, 0, "{source} with kept braces");
            assert_eq!(serialize(&ast), expected, "{source} with kept braces");
            let reparsed = round_trip::parse(&parse_ctx, &serialize(&ast)).unwrap();
            assert_eq!(round_trip::tree_difference(&ast, &reparsed), None);
        }

        // Bracket content that `:CS`, `:D`, or flattened `:R` would capture
        // must still receive a separator.
        for (source, expected) in [
            (r"\MoveEqLeft\quad[{1.5}]x", r"\MoveEqLeft { } [ 1 . 5 ] x"),
            (r"\csopt\quad[\alpha]x", r"\csopt { } [ \alpha ] x"),
            (r"\csopt\quad[{\alpha}]x", r"\csopt { } [ \alpha ] x"),
            (r"\csopt\quad[\alpha]^2", r"\csopt { } [ \alpha ] ^ { 2 }"),
            (r"\csoptn\quad[]x", r"\csoptn { } [ ] x"),
            (r"\dopt\quad[\langle]x", r"\dopt { } [ \langle ] x"),
            (r"\dopt\quad[(]x", r"\dopt { } [ ( ] x"),
            (r"\dopt\quad[[]x", r"\dopt { } [ [ ] x"),
            (r"\dopt\quad[.]x", r"\dopt { } [ . ] x"),
            (r"\doptn\quad[]x", r"\doptn { } [ ] x"),
        ] {
            let mut ast = parse(&parse_ctx, source);
            let separated = equiv
                .run_counting_separations(&mut ast, &parse_ctx, equiv.default_config())
                .unwrap();
            assert_eq!(separated, 1, "{source} should insert a separator");
            assert_eq!(serialize(&ast), expected, "{source}");
            assert_round_trip(&parse_ctx, &equiv, &ast);
        }
    }

    /// A backtracking optional scalar slot needs `]` after its scalar, so a
    /// `[` that nothing closes before the end of input, a `}`, `\end`, or `$`
    /// stays a literal bracket. A `\right` or an infix command after the
    /// sequence can complete a control-sequence slot, so those keep the
    /// separator, as do slots that are not backtracking scalars.
    #[test]
    fn unclosed_brackets_skip_separators_only_where_no_slot_can_close_them() {
        use crate::parse::{AllowedMode, CommandItem, ParseContextBuilder};

        let parse_ctx = ParseContextBuilder::default()
            .packages(DEFAULT)
            .item(CommandItem::new(
                "csopt",
                CommandKind::Prefix,
                AllowedMode::Math,
                "o:CS",
            ))
            .build()
            .unwrap();
        for (profile, source, expected) in [
            (
                Profile::Equiv,
                r"\MoveEqLeft\enspace[x|",
                r"\MoveEqLeft [ x |",
            ),
            (
                Profile::Corpus,
                r"\MoveEqLeft\allowbreak[x|",
                r"\MoveEqLeft [ x |",
            ),
            (
                Profile::Equiv,
                r"\MoveEqLeft\quad[1.5",
                r"\MoveEqLeft [ 1 . 5",
            ),
            (Profile::Equiv, r"\csopt\quad[", r"\csopt ["),
            (
                Profile::Equiv,
                r"x^{\MoveEqLeft\quad[1.5}]",
                r"x ^ { \MoveEqLeft [ 1 . 5 } ]",
            ),
            (
                Profile::Equiv,
                r"x^{\csopt\quad[\alpha}]",
                r"x ^ { \csopt [ \alpha } ]",
            ),
            (
                Profile::Equiv,
                r"\frac{\MoveEqLeft\quad[1.5}{2}",
                r"\frac { \MoveEqLeft [ 1 . 5 } { 2 }",
            ),
            (
                Profile::Equiv,
                r"\begin{aligned}\csopt\quad[\end{aligned}",
                r"\begin {aligned} \csopt [ \end {aligned}",
            ),
            (
                Profile::Equiv,
                r"\text{$\MoveEqLeft\quad[1.5$]}",
                r"\text {$\MoveEqLeft [ 1 . 5$]}",
            ),
        ] {
            let engine = engine(&parse_ctx, profile);
            let mut ast = parse(&parse_ctx, source);
            let separated = engine
                .run_counting_separations(&mut ast, &parse_ctx, engine.default_config())
                .unwrap();
            assert_eq!(separated, 0, "{source} should not insert a separator");
            assert_eq!(serialize(&ast), expected, "{source}");
            assert_round_trip(&parse_ctx, &engine, &ast);
        }

        // Profiles rewrite `\over`, so these remove `\quad` directly. Each
        // separator must be needed: without it, the tree reparses differently.
        for (source, expected) in [
            (
                r"\left(\csopt\quad[\right]",
                r"\left ( \csopt { } [ \right ]",
            ),
            (r"\csopt\quad[\over]x", r"\csopt { } [ \over ] x"),
            (
                r"\begin{aligned}\quad[\end{aligned}",
                r"\begin {aligned} { } [ \end {aligned}",
            ),
        ] {
            let mut ast = parse(&parse_ctx, source);
            let mut spaces = Vec::new();
            ast.visit_preorder(ast.root(), |id| {
                if matches!(ast.node(id), Node::Command { name, .. } if name == "quad") {
                    spaces.push(id);
                }
            });
            for space in spaces {
                ast.detach(space);
                ast.remove_detached(space);
            }
            let separators = separate_boundaries(&mut ast, |mode| parse_ctx.catalog(mode));
            assert_eq!(separators.len(), 1, "{source} should insert a separator");
            assert_eq!(serialize(&ast), expected, "{source}");
            assert!(reparses_to_itself(&parse_ctx, &ast), "{source}");
            let (removed, _) = without_separator(&ast, separators[0]);
            assert!(!reparses_to_itself(&parse_ctx, &removed), "{source}");
        }
    }

    /// Every separator is needed: on the stratified adversarial inputs,
    /// removing any one of them, or replacing a wrapping group with an empty
    /// group after the wrapped commands, makes some output style reparse to a
    /// different tree.
    #[test]
    fn every_separator_is_needed() {
        let mut checked = 0;
        let mut unneeded = Vec::new();
        for (lane, packages) in round_trip::PACKAGE_SETS {
            let parse_ctx = ParseContext::from_packages(packages);
            let engines: Vec<_> = round_trip::PROFILES
                .into_iter()
                .map(|profile| (profile, engine(&parse_ctx, profile)))
                .collect();
            for input in round_trip::adversarial::stratified(&parse_ctx) {
                let Some(original) = round_trip::parse(&parse_ctx, &input.source) else {
                    continue;
                };
                for (profile, engine) in &engines {
                    let mut ast = original.clone();
                    if crate::engine::execute_without_separation(engine, &mut ast, &parse_ctx)
                        .is_err()
                    {
                        continue;
                    }
                    for separator in separate_boundaries(&mut ast, |mode| parse_ctx.catalog(mode)) {
                        checked += 1;
                        let (removed, wrapped) = without_separator(&ast, separator);
                        let mut variants = vec![("removed", removed.clone())];
                        if let Some(end) = wrapped {
                            let mut instead = removed;
                            let parent = ast.parent_id(separator).unwrap();
                            let mode = sequence_mode(&ast, parent).unwrap();
                            let group = empty_group(&mut instead, mode);
                            instead.insert_child(parent, end, group);
                            variants.push(("replaced by an empty group", instead));
                        }
                        for (change, variant) in variants {
                            if reparses_to_itself(&parse_ctx, &variant) {
                                unneeded.push(format!(
                                    "[{lane} {}] {}: separator {change} in {}",
                                    round_trip::profile_name(*profile),
                                    input.source,
                                    serialize(&ast)
                                ));
                            }
                        }
                    }
                }
            }
        }
        assert!(checked > 0);
        assert!(
            unneeded.is_empty(),
            "{} unneeded separator(s):\n{}",
            unneeded.len(),
            unneeded.join("\n")
        );
    }

    /// `ast` without `separator`, and for a wrapping group the sequence index
    /// just after the commands it wrapped.
    fn without_separator(ast: &Ast, separator: NodeId) -> (Ast, Option<usize>) {
        let mut ast = ast.clone();
        let parent = ast.parent_id(separator).unwrap();
        let Some(Slot::GroupChild(index)) = ast.slot(separator) else {
            unreachable!("a separator is a sequence child");
        };
        let len = ast.children(separator).len();
        let wrapped = ast.detach_children_range(separator, 0..len);
        ast.detach(separator);
        ast.remove_detached(separator);
        for (offset, child) in wrapped.into_iter().enumerate() {
            ast.insert_child(parent, index + offset, child);
        }
        (ast, (len > 0).then_some(index + len))
    }

    fn reparses_to_itself(parse_ctx: &ParseContext, ast: &Ast) -> bool {
        round_trip::STYLES.into_iter().all(|style| {
            round_trip::parse(parse_ctx, &round_trip::print(ast, style))
                .is_some_and(|reparsed| round_trip::tree_difference(ast, &reparsed).is_none())
        })
    }

    #[test]
    fn wrapped_command_grows_left_over_capturing_commands_only() {
        let parse_ctx = ParseContext::from_packages(PHYSICS);
        let equiv = engine(&parse_ctx, Profile::Equiv);
        let mut ast = parse(&parse_ctx, r"\curl\grad\div\big[a]");
        equiv.run(&mut ast, &parse_ctx).unwrap();
        assert_eq!(serialize(&ast), r"{ \curl \grad \div } [ a ]");
        assert_eq!(ast.children(ast.root()).len(), 4);
        assert_round_trip(&parse_ctx, &equiv, &ast);

        // Moving `\rm` into the group would cut its scope.
        let lowering_off = TransformConfig {
            lower_attributes: LowerAttributesConfig::DISABLED,
            ..*equiv.default_config()
        };
        let mut ast = parse(&parse_ctx, r"\rm\curl\div\big[a]");
        equiv.run_with(&mut ast, &parse_ctx, &lowering_off).unwrap();
        assert_eq!(serialize(&ast), r"\rm { \curl \div } [ a ]");
        let reparsed = round_trip::parse(&parse_ctx, &serialize(&ast)).unwrap();
        assert_eq!(round_trip::tree_difference(&ast, &reparsed), None);
    }

    /// The separation strategy relies on these knowledge-base facts; a new
    /// record that breaks one fails here instead of being mishandled.
    #[test]
    fn separators_cannot_be_read_by_environments_or_declaratives() {
        let packages = texform_knowledge::builtin::all_package_names();
        let parse_ctx = ParseContext::from_packages(&packages);
        for mode in [ContentMode::Math, ContentMode::Text] {
            // An empty group at the start of a body never fills a trailing
            // optional environment argument.
            for record in parse_ctx.environments(mode) {
                let trailing = record
                    .argspec
                    .args
                    .iter()
                    .rev()
                    .take_while(|arg| !arg.required);
                for arg in trailing {
                    assert!(
                        !matches!(arg.form, ArgForm::Group)
                            && !matches!(&arg.form, ArgForm::Delimited { open, .. } if *open == DelimiterToken::Char('{')),
                        "environment {} takes a trailing optional brace group",
                        record.name
                    );
                }
            }
            // A group after a declarative is never its argument, so a wrapped
            // group can stop before one.
            for record in parse_ctx.commands(mode) {
                if record.kind != CommandKind::Declarative {
                    continue;
                }
                for arg in record
                    .argspec
                    .args
                    .iter()
                    .rev()
                    .take_while(|arg| !arg.required)
                {
                    assert!(
                        !matches!(
                            arg.form,
                            ArgForm::Group | ArgForm::Delimited { .. } | ArgForm::Paired { .. }
                        ),
                        "declarative {} takes a trailing optional group or delimited argument",
                        record.name
                    );
                }
            }
        }
    }

    /// Rules may see a hazard that a later deletion creates. Either order of
    /// renaming and deleting gives a different but valid form.
    #[test]
    fn rule_order_changes_form_but_not_the_round_trip() {
        let parse_ctx = ParseContext::from_packages(PHYSICS);
        let corpus = engine(&parse_ctx, Profile::Corpus);
        let single = |name: &'static str| {
            let package = if name == "sine-to-sin" {
                PackageName::Physics
            } else {
                PackageName::Base
            };
            TransformContext::from_build_config(
                BuildConfig::profile(Profile::Corpus)
                    .only_rule_for_tests(RuleKey { package, name }),
                &parse_ctx,
            )
            .unwrap()
        };
        let rename = single("sine-to-sin");
        let drop = single("nobreak-drop");
        let mut outputs = Vec::new();
        for order in [[&rename, &drop], [&drop, &rename]] {
            let mut ast = parse(&parse_ctx, r"\sine\nobreak(x)");
            for step in order {
                step.run(&mut ast, &parse_ctx).unwrap();
            }
            let reparsed = round_trip::parse(&parse_ctx, &serialize(&ast)).unwrap();
            assert_eq!(round_trip::tree_difference(&ast, &reparsed), None);
            let mut once = ast.clone();
            corpus.run(&mut once, &parse_ctx).unwrap();
            assert_round_trip(&parse_ctx, &corpus, &once);
            outputs.push(serialize(&ast));
        }
        assert_eq!(outputs[0], r"\sin { } ( x )");
        assert_ne!(outputs[0], outputs[1]);
        let mut full = parse(&parse_ctx, r"\sine\nobreak(x)");
        corpus.run(&mut full, &parse_ctx).unwrap();
        assert_round_trip(&parse_ctx, &corpus, &full);
    }

    #[test]
    fn separation_runs_only_after_a_change() {
        let parse_ctx = ParseContext::from_packages(PHYSICS);
        let corpus = engine(&parse_ctx, Profile::Corpus);
        let disabled = TransformConfig {
            lower_attributes: LowerAttributesConfig::DISABLED,
            rewrite: RewriteConfig {
                enabled: false,
                ..RewriteConfig::DEFAULT
            },
            finalize_ast: FinalizeAstConfig::DISABLED,
            flatten_groups: FlattenGroupsConfig::DISABLED,
        };
        let mut ast = parse(&parse_ctx, r"\ln\badbreak[2]x");
        let before = ast.to_syntax_root();
        assert_eq!(
            corpus.run_counting_separations(&mut ast, &parse_ctx, &disabled),
            Ok(0)
        );
        assert_eq!(ast.to_syntax_root(), before);

        // An unchanged parsed tree has no hazard to separate.
        let mut ast = parse(&parse_ctx, r"\ln[2]x");
        let before = ast.to_syntax_root();
        assert_eq!(
            corpus.run_counting_separations(&mut ast, &parse_ctx, corpus.default_config()),
            Ok(0)
        );
        assert_eq!(ast.to_syntax_root(), before);
    }

    #[test]
    fn separation_is_idempotent() {
        for (packages, profile, source) in [
            (PHYSICS, Profile::Corpus, r"\ln\badbreak[2]x"),
            (PHYSICS, Profile::Equiv, r"\curl\grad\div\big[a]"),
            (PHYSICS, Profile::Equiv, r"\grad\Large'^2"),
            (PHYSICS, Profile::Authoring, r"\smqty\ast"),
            (
                DEFAULT,
                Profile::Equiv,
                r"\begin{aligned}\big[a]\end{aligned}",
            ),
            (DEFAULT, Profile::Equiv, r"\text{\ldots\quad{} and}"),
        ] {
            let parse_ctx = ParseContext::from_packages(packages);
            let mut ast = parse(&parse_ctx, source);
            engine(&parse_ctx, profile)
                .run(&mut ast, &parse_ctx)
                .unwrap();
            let once = ast.to_syntax_root();
            assert_eq!(
                separate_boundaries(&mut ast, |mode| parse_ctx.catalog(mode)).len(),
                0,
                "{source}"
            );
            assert_eq!(ast.to_syntax_root(), once, "{source}");
        }
    }

    #[test]
    fn flatten_groups_keeps_separators() {
        let parse_ctx = ParseContext::from_packages(DEFAULT);
        let physics = ParseContext::from_packages(PHYSICS);
        let context = engine(&parse_ctx, Profile::Corpus);
        for flatten_groups in [
            crate::test_configs::FLATTEN_STRUCTURAL_ONLY,
            crate::test_configs::FLATTEN_STRICT,
        ] {
            let config = TransformConfig {
                lower_attributes: LowerAttributesConfig::DISABLED,
                rewrite: RewriteConfig {
                    enabled: false,
                    ..RewriteConfig::DEFAULT
                },
                finalize_ast: FinalizeAstConfig::DISABLED,
                flatten_groups,
            };
            for (parse_ctx, source) in [
                (&parse_ctx, r"\text{\ldots{} and}"),
                (&parse_ctx, r"\text{{\ldots} and}"),
                (&parse_ctx, r"\begin{aligned}{}[a]\end{aligned}"),
                (&parse_ctx, r"\text{a\\{}[b]}"),
                (&parse_ctx, r"\text{a\\{}[$x$]}"),
                (&physics, r"\ln{}[2]x"),
                (&physics, r"{\curl\div}[a]"),
                (&physics, r"{\grad}{}^{\prime 2}"),
            ] {
                let mut ast = parse(parse_ctx, source);
                let before = serialize(&ast);
                context.run_with(&mut ast, parse_ctx, &config).unwrap();
                assert_eq!(serialize(&ast), before, "{source}");
            }
        }
    }

    /// TeX and the lexer do not skip an ideographic space after a control word,
    /// so it needs no separator.
    #[test]
    fn ideographic_space_after_a_control_word_needs_no_separator() {
        let parse_ctx = ParseContext::from_packages(DEFAULT);
        let corpus = engine(&parse_ctx, Profile::Corpus);
        for (source, expected) in [
            ("\\text{\\ldots{}\u{3000}b}", "\\text {\\ldots\u{3000}b}"),
            ("\\text{\\small\u{3000}a}", "\\text {\\small\u{3000}a}"),
        ] {
            let mut ast = parse(&parse_ctx, source);
            corpus.run(&mut ast, &parse_ctx).unwrap();
            assert_eq!(serialize(&ast), expected, "{source}");
            assert_round_trip(&parse_ctx, &corpus, &ast);
        }
    }

    /// FlattenGroups unwraps a group holding an unclosed `[` when the
    /// enclosing sequence ends where no scalar slot can close it, and keeps
    /// the braces when a `]` or `\right` follows or the command is `\\`.
    #[test]
    fn flatten_groups_unwraps_unclosed_brackets_only_where_no_slot_can_close_them() {
        let parse_ctx = ParseContext::from_packages(DEFAULT);
        let corpus = engine(&parse_ctx, Profile::Corpus);
        for (source, expected) in [
            (r"\MoveEqLeft{[1.5}", r"\MoveEqLeft [ 1 . 5"),
            // `\\` followed directly by an unclosed `[` is a parse error.
            (r"\text{a\\{[1pt}}", r"\text {a\\{[1pt}}"),
            (r"\MoveEqLeft{[1.5}]", r"\MoveEqLeft { [ 1 . 5 } ]"),
            (r"\text{a\\{[1pt}]}", r"\text {a\\{[1pt}]}"),
            (
                r"\left(\MoveEqLeft{[1.5}\right]",
                r"\left ( \MoveEqLeft { [ 1 . 5 } \right ]",
            ),
        ] {
            let mut ast = parse(&parse_ctx, source);
            let separated = corpus
                .run_counting_separations(&mut ast, &parse_ctx, corpus.default_config())
                .unwrap();
            assert_eq!(separated, 0, "{source} should not insert a separator");
            assert_eq!(serialize(&ast), expected, "{source}");
            assert_round_trip(&parse_ctx, &corpus, &ast);
        }
    }

    /// A test rule that drops `\badbreak` even where that exposes a
    /// boundary hazard.
    struct DropBadbreak;
    static DROP_BADBREAK: DropBadbreak = DropBadbreak;

    impl RewriteRule for DropBadbreak {
        fn meta(&self) -> &'static RuleMeta {
            static META: RuleMeta = RuleMeta {
                key: RuleKey {
                    package: PackageName::Base,
                    name: "drop-badbreak-test",
                },
                enabled_by_packages: &[PackageName::Base],
                level: RuleLevel::Authoring,
                summary: "Drop badbreak.",
                triggers: &[RuleTarget::Command(&base::cmd::BADBREAK)],
                consumes: RuleConsumes {
                    eliminates: &[],
                    touches: &[RuleTarget::Command(&base::cmd::BADBREAK)],
                },
                produces: RuleProduces { targets: &[] },
            };
            &META
        }

        fn apply(
            &self,
            cx: &mut RuleContext<'_>,
            node: NodeId,
        ) -> Result<RuleEffect, crate::rewrite::RuleError> {
            if cx.match_command(node, &base::cmd::BADBREAK).is_none() {
                return Ok(RuleEffect::Skipped);
            }
            cx.ast.remove_node(node);
            Ok(RuleEffect::Applied)
        }
    }

    #[test]
    fn boundary_separation_reconverges_phases_to_a_fixed_point() {
        let parse_ctx = ParseContext::from_packages(PHYSICS);

        // Wrapping `\smqty` or `\mqty` inside a brace group leaves the outer
        // group starting with a group rather than a command, so strict
        // FlattenGroups unwraps it on the next round and reaches a fixed point.
        for profile in [Profile::Authoring, Profile::Faithful] {
            let engine = engine(&parse_ctx, profile);
            for (source, expected) in [
                (r"{\smqty\ast}", r"{ \smqty } *"),
                (r"{\mqty\ast}", r"{ \mqty } *"),
            ] {
                let mut ast = parse(&parse_ctx, source);
                let separated = engine
                    .run_counting_separations(&mut ast, &parse_ctx, engine.default_config())
                    .unwrap();
                assert_eq!(separated, 1, "{source}");
                assert_eq!(serialize(&ast), expected, "{source}");
                assert_round_trip(&parse_ctx, &engine, &ast);
            }
        }

        // Wrapping `\var` removes command contact before `{x}`, so strict
        // FlattenGroups unwraps `{x}` (and any enclosing group) in the next
        // round rather than leaving a non-fixed-point `{\var}{x}`.
        let strict_authoring = TransformConfig {
            lower_attributes: LowerAttributesConfig::ENABLED,
            rewrite: RewriteConfig::DEFAULT,
            finalize_ast: FinalizeAstConfig::ENABLED,
            flatten_groups: crate::test_configs::FLATTEN_STRICT,
        };
        let context = TransformContext::from_rewrite_plan_for_tests(
            strict_authoring,
            Plan::from_rules_for_tests(vec![&DROP_BADBREAK]),
        );
        for source in [r"\var\badbreak{x}", r"{\var\badbreak{x}}"] {
            let mut ast = parse(&parse_ctx, source);
            let separated = context
                .run_counting_separations(&mut ast, &parse_ctx, &strict_authoring)
                .unwrap();
            assert_eq!(separated, 1, "{source}");
            assert_eq!(serialize(&ast), r"{ \var } x", "{source}");
            assert_round_trip(&parse_ctx, &context, &ast);
        }
    }

    #[test]
    fn attribution_detects_render_rules_that_rely_on_separation() {
        let parse_ctx = ParseContext::from_packages(PHYSICS);
        let rewrite_only = TransformConfig {
            lower_attributes: LowerAttributesConfig::DISABLED,
            rewrite: RewriteConfig::DEFAULT,
            finalize_ast: FinalizeAstConfig::DISABLED,
            flatten_groups: FlattenGroupsConfig::DISABLED,
        };
        let context = TransformContext::from_rewrite_plan_for_tests(
            rewrite_only,
            Plan::from_rules_for_tests(vec![&DROP_BADBREAK]),
        );
        let mut ast = parse(&parse_ctx, r"\ln\badbreak[2]x");
        let separated = context
            .run_counting_separations(&mut ast, &parse_ctx, &rewrite_only)
            .unwrap();
        assert_eq!(separated, 1);
        assert_eq!(serialize(&ast), r"\ln { } [ 2 ] x");
    }

    /// Without separation, the reparse check catches the capture while the
    /// text-idempotency check passes; a failing transform is reported rather
    /// than skipped.
    #[test]
    fn round_trip_checks_detect_what_text_idempotency_misses() {
        let parse_ctx = ParseContext::from_packages(PHYSICS);
        let corpus = engine(&parse_ctx, Profile::Corpus);
        let mut ast = parse(&parse_ctx, r"\ln\badbreak[2]x");
        crate::engine::execute_without_separation(&corpus, &mut ast, &parse_ctx).unwrap();
        let output = serialize(&ast);
        assert_eq!(output, r"\ln [ 2 ] x");
        let failures = round_trip::check_transformed(&parse_ctx, &corpus, &ast);
        assert!(
            failures
                .iter()
                .any(|failure| failure.check == Check::Reparse)
        );
        let mut again = round_trip::parse(&parse_ctx, &output).unwrap();
        corpus.run(&mut again, &parse_ctx).unwrap();
        assert_eq!(serialize(&again), output);

        let looping = TransformContext::from_rewrite_plan_for_tests(
            TransformConfig {
                lower_attributes: LowerAttributesConfig::ENABLED,
                rewrite: RewriteConfig::DEFAULT,
                finalize_ast: FinalizeAstConfig::ENABLED,
                flatten_groups: crate::test_configs::FLATTEN_STRICT,
            },
            Plan::from_rules_for_tests(vec![&crate::engine::tests::WRAP_SINGLETON]),
        );
        let ast = parse(&parse_ctx, r"\mathbf{x}");
        assert!(matches!(
            round_trip::check_transform(&parse_ctx, &looping, &ast),
            Outcome::TransformFailed(_)
        ));
    }
}
