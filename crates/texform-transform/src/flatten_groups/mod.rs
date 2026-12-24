//! FlattenGroups removes structurally redundant explicit and implicit groups.

use serde::{Deserialize, Deserializer};

use texform_core::lexer::is_whitespace_char;

use crate::argument_capture::{AfterEnd, environment_captures, sequence_boundary_hazard};
use crate::ast::{ArgumentValue, Ast, ContentMode, GroupKind, Node, NodeId, ParentLink, Slot};
use crate::helpers::is_unknown_command;
use crate::parse::ParseContext;
use crate::report::ReportRecorder;

/// Public per-run switches for FlattenGroups: whether the phase runs, and
/// whether rendered-spacing groups are kept.
///
/// Structural guards always stay on for this public config. Fine-grained
/// per-guard control is not part of the stable API.
/// `preserve_rendered_spacing` does not control serializer source spacing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlattenGroupsConfig {
    /// Run the phase when `true`; skip it entirely when `false`.
    pub enabled: bool,
    /// Keep groups whose only public-facing effect is rendered math spacing.
    ///
    /// This does not control serializer source whitespace (`SerializeOptions`
    /// `*_spacing` fields). Structural guards stay on even when this is `false`.
    pub preserve_rendered_spacing: bool,
}

impl FlattenGroupsConfig {
    /// Phase off. `preserve_rendered_spacing` is unused while disabled.
    pub const DISABLED: Self = Self {
        enabled: false,
        preserve_rendered_spacing: true,
    };
}

/// Configurable FlattenGroups protection set for one run. Possible arguments
/// following unknown commands, groups whose removal would let a command
/// capture a following token as an omitted argument, and the comma of a number
/// such as `1{,}000` are always protected when the phase runs.
///
/// This type is an unstable research/internal surface. Field names, layout, and
/// the run-with-guards entry may change without notice. Doc comments describe
/// the actual trigger, not every overlapping case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlattenGroupsGuards {
    /// Keep a group when its subtree contains a declarative command such as
    /// `\cal` or `\bf`, so flattening would leak that scope into following siblings.
    pub declarative_scope: bool,
    /// Keep a group occupying a `ScriptBase` slot when its child is not an
    /// atomic base, so flattening would change which atom a script attaches to.
    pub script_base: bool,
    /// Keep a group inside an environment body, except a lone `Prime` in a
    /// superscript slot, so cell boundaries and intra-cell spacing stay intact.
    pub env_body: bool,
    /// Keep a `GroupChild` whose subtree contains an `\over`-style infix, so
    /// flattening would change the infix scope.
    pub infix_scope: bool,
    /// Keep a `GroupChild` when its preceding sibling, first child, or last
    /// child is command-like (`group_child_touches_command` / `CommandContact`).
    /// The last child counts only when an atom follows the group.
    pub command_contact: bool,
    /// Refines [`Self::command_contact`]: also treat a `Scripted` node as
    /// command-like when that classification walks through its base. Has no
    /// independent effect when `command_contact` is `false`.
    pub command_like_includes_scripted_base: bool,
    /// Keep an empty `GroupChild` (`{}`) for its spacing / kerning effect.
    pub empty_group: bool,
    /// Keep a singleton group whose only child is one math atom-spacing
    /// character (`= < > + - , : ; . / * ! ? | ·`).
    pub lone_atom_spacing_char: bool,
    /// Keep a multi-child `GroupChild` whose first child is a math atom-spacing
    /// character.
    pub leading_atom_spacing_char: bool,
    /// Keep a multi-child `GroupChild` whose last child is a math atom-spacing
    /// character, when an atom follows the group (a next sibling or the
    /// closing `\right`).
    pub trailing_atom_spacing_char: bool,
    /// Keep a `GroupChild` whose subtree contains a `\left...\right` delimited pair.
    pub delimited_pair: bool,
}

impl FlattenGroupsGuards {
    /// Expand a public FlattenGroups strategy into the complete guard set.
    ///
    /// Unstable research/internal helper. The four structural guards are always
    /// `true`. The seven spacing-related switches follow
    /// [`FlattenGroupsConfig::preserve_rendered_spacing`].
    pub const fn from_config(config: FlattenGroupsConfig) -> Self {
        Self {
            declarative_scope: true,
            script_base: true,
            env_body: true,
            infix_scope: true,
            command_contact: config.preserve_rendered_spacing,
            command_like_includes_scripted_base: config.preserve_rendered_spacing,
            empty_group: config.preserve_rendered_spacing,
            lone_atom_spacing_char: config.preserve_rendered_spacing,
            leading_atom_spacing_char: config.preserve_rendered_spacing,
            trailing_atom_spacing_char: config.preserve_rendered_spacing,
            delimited_pair: config.preserve_rendered_spacing,
        }
    }

    /// Apply a sparse research overlay. Omitted fields keep the expanded values.
    pub fn apply_overlay(&mut self, overlay: FlattenGroupsGuardsOverlay) {
        if let Some(value) = overlay.declarative_scope {
            self.declarative_scope = value;
        }
        if let Some(value) = overlay.script_base {
            self.script_base = value;
        }
        if let Some(value) = overlay.env_body {
            self.env_body = value;
        }
        if let Some(value) = overlay.infix_scope {
            self.infix_scope = value;
        }
        if let Some(value) = overlay.command_contact {
            self.command_contact = value;
        }
        if let Some(value) = overlay.command_like_includes_scripted_base {
            self.command_like_includes_scripted_base = value;
        }
        if let Some(value) = overlay.empty_group {
            self.empty_group = value;
        }
        if let Some(value) = overlay.lone_atom_spacing_char {
            self.lone_atom_spacing_char = value;
        }
        if let Some(value) = overlay.leading_atom_spacing_char {
            self.leading_atom_spacing_char = value;
        }
        if let Some(value) = overlay.trailing_atom_spacing_char {
            self.trailing_atom_spacing_char = value;
        }
        if let Some(value) = overlay.delimited_pair {
            self.delimited_pair = value;
        }
    }
}

/// Sparse overlay over [`FlattenGroupsGuards`].
///
/// Unstable research/internal input. Present keys must be booleans; JSON `null`
/// and implicit conversions are rejected. Omitted keys keep the expanded value.
/// This type is not a public compatibility surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields, expecting = "an object")]
pub struct FlattenGroupsGuardsOverlay {
    #[serde(deserialize_with = "require_present_bool")]
    pub declarative_scope: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub script_base: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub env_body: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub infix_scope: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub command_contact: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub command_like_includes_scripted_base: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub empty_group: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub lone_atom_spacing_char: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub leading_atom_spacing_char: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub trailing_atom_spacing_char: Option<bool>,
    #[serde(deserialize_with = "require_present_bool")]
    pub delimited_pair: Option<bool>,
}

fn require_present_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    bool::deserialize(deserializer).map(Some)
}

/// What the FlattenGroups phase did: how many groups it flattened, and how
/// often each preserve guard blocked a flattening.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlattenGroupsReport {
    /// Counts of the flattenings actually performed, by action kind.
    pub actions: FlattenGroupsActionCounts,
    /// Per-guard counts of flattenings that were prevented. Counters are
    /// short-circuit: when several guards match the same group, only the first
    /// one in evaluation order is incremented.
    pub guard_hits: FlattenGroupsGuardCounts,
}

/// How many groups FlattenGroups removed, split by the action taken.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlattenGroupsActionCounts {
    /// Empty `GroupChild` (`{}`) dropped.
    pub removed_empty: usize,
    /// Single-child `GroupChild` replaced by its child.
    pub replaced_single_child: usize,
    /// Multi-child `GroupChild` spliced into its parent's child sequence.
    pub inlined_multi_child: usize,
    /// Single-child group in an `Argument` / `Script*` / `Infix*` slot
    /// unwrapped in place.
    pub unwrapped_slot: usize,
}

/// How often each preserve guard prevented a group from being flattened.
///
/// Names describe the hit, not the configuration switch that enabled the
/// check. Counters still record the first matching situation in evaluation
/// order. `command_contact_via_scripted_base` is also included in
/// `command_contact` and must not be added to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlattenGroupsGuardCounts {
    /// Group kept as a possible argument in a brace-group sequence following
    /// an unknown command, independently of rendered-spacing guards.
    pub unknown_command_arguments: usize,
    /// Group kept because removing its braces would let a command before or
    /// inside it read the next token as an omitted trailing optional or
    /// delimited argument, independently of rendered-spacing guards.
    pub argument_capture: usize,
    /// Group kept because its subtree holds a declarative command, so
    /// flattening would leak declarative scope into following siblings.
    pub declarative_scope: usize,
    /// Group kept because it occupies a `ScriptBase` slot, so flattening would
    /// change which atom a sub/superscript attaches to.
    pub script_base: usize,
    /// Group kept because it sits inside an environment body, where flattening
    /// would blur cell boundaries or intra-cell spacing.
    pub env_body: usize,
    /// Group kept because its subtree holds an `\over`-style infix, so
    /// flattening would change the infix scope.
    pub infix_scope: usize,
    /// Group kept because its preceding sibling, first child, or last child is
    /// command-like, where flattening would change atom spacing.
    pub command_contact: usize,
    /// Adjacency check above matched only after recursing through a `Scripted`
    /// base; counted in addition to `command_contact`.
    pub command_contact_via_scripted_base: usize,
    /// Empty group kept for its spacing / kerning effect.
    pub empty_group: usize,
    /// Singleton group kept because it holds a single math atom-spacing
    /// character. Includes the comma of a number such as `1{,}000`, which is
    /// kept independently of rendered-spacing guards.
    pub lone_atom_spacing_char: usize,
    /// Multi-child group kept because its first child is a math atom-spacing
    /// character.
    pub leading_atom_spacing_char: usize,
    /// Multi-child group kept because its last child is a math atom-spacing
    /// character and an atom follows the group.
    pub trailing_atom_spacing_char: usize,
    /// Group kept because its subtree holds a `\left...\right` delimited pair.
    pub delimited_pair: usize,
}

impl FlattenGroupsActionCounts {
    fn add_from(&mut self, other: &Self) {
        self.removed_empty += other.removed_empty;
        self.replaced_single_child += other.replaced_single_child;
        self.inlined_multi_child += other.inlined_multi_child;
        self.unwrapped_slot += other.unwrapped_slot;
    }
}

impl FlattenGroupsGuardCounts {
    fn add_from(&mut self, other: &Self) {
        self.unknown_command_arguments += other.unknown_command_arguments;
        self.argument_capture += other.argument_capture;
        self.declarative_scope += other.declarative_scope;
        self.script_base += other.script_base;
        self.env_body += other.env_body;
        self.infix_scope += other.infix_scope;
        self.command_contact += other.command_contact;
        self.command_contact_via_scripted_base += other.command_contact_via_scripted_base;
        self.empty_group += other.empty_group;
        self.lone_atom_spacing_char += other.lone_atom_spacing_char;
        self.leading_atom_spacing_char += other.leading_atom_spacing_char;
        self.trailing_atom_spacing_char += other.trailing_atom_spacing_char;
        self.delimited_pair += other.delimited_pair;
    }
}

/// Returns whether a group was spliced or a content slot was redirected.
///
/// `parse_ctx` supplies the argument signatures used to decide whether a
/// command could capture a token that splicing a group places after it.
///
/// Guards can depend on both preceding and following siblings (for example,
/// `{\var}{x}` without `preserve_rendered_spacing` keeps `{\var}` while `{x}`
/// is still a brace group, then unwraps `{x}` and makes `{\var}` eligible on
/// the next pass). Because every mutating pass strictly removes at least one group,
/// iterating to a local fixed point always terminates.
pub fn run(
    ast: &mut Ast,
    parse_ctx: &ParseContext,
    guards: &FlattenGroupsGuards,
    recorder: &mut ReportRecorder,
) -> bool {
    let mut children_buf = Vec::new();
    run_with_scratch(ast, parse_ctx, guards, recorder, &mut children_buf)
}

pub(crate) fn run_with_scratch(
    ast: &mut Ast,
    parse_ctx: &ParseContext,
    guards: &FlattenGroupsGuards,
    recorder: &mut ReportRecorder,
    children_buf: &mut Vec<NodeId>,
) -> bool {
    // Only explicit and implicit brace groups can ever be unwrapped or record
    // guard hits. When not collecting guard-hit reports, skip the full DFS if
    // no brace group occupies an unwrappable slot shape (e.g. a formula whose
    // only brace groups are multi-child `\frac` / script / env-body containers).
    let collecting = recorder.is_collecting();
    if !ast.may_have_brace_group() || !has_any_candidate_brace_group(ast, collecting) {
        return false;
    }

    children_buf.clear();
    let mut any_changed = false;
    loop {
        if !collecting {
            let res = visit(
                ast,
                ast.root(),
                false,
                parse_ctx,
                guards,
                recorder,
                children_buf,
            );
            if !res.changed {
                return any_changed;
            }
            any_changed = true;
            if !res.has_remaining_brace_group {
                return true;
            }
            continue;
        }

        // Accumulate every flattening action across passes, but record
        // `guard_hits` only from the final stable pass so retained groups are
        // counted once and temporarily deferred groups are not counted at all.
        let mut round_recorder = ReportRecorder::collecting();
        let res = visit(
            ast,
            ast.root(),
            false,
            parse_ctx,
            guards,
            &mut round_recorder,
            children_buf,
        );
        let round_report = round_recorder.into_report().flatten_groups;
        recorder.flatten_groups(|report| {
            report.actions.add_from(&round_report.actions);
            if !res.changed {
                report.guard_hits.add_from(&round_report.guard_hits);
            }
        });
        if !res.changed {
            return any_changed;
        }
        any_changed = true;
    }
}

fn has_any_candidate_brace_group(ast: &Ast, collecting: bool) -> bool {
    ast.try_for_each_candidate(crate::ast::CandidateKind::BraceGroup, |id, node| {
        if let Node::Group {
            kind: GroupKind::Explicit | GroupKind::Implicit,
            children,
            ..
        } = node
            && (collecting
                || ast
                    .parent(id)
                    .is_some_and(|link| slot_can_unwrap(link.slot, children.len())))
        {
            return std::ops::ControlFlow::Break(());
        }
        std::ops::ControlFlow::Continue(())
    })
    .is_break()
}

#[derive(Clone, Copy, Debug, Default)]
struct SubtreeFlags {
    changed: bool,
    has_declarative: bool,
    has_infix: bool,
    has_delimited: bool,
    has_remaining_brace_group: bool,
}

impl SubtreeFlags {
    #[inline]
    fn merge(&mut self, other: Self) {
        self.changed |= other.changed;
        self.has_declarative |= other.has_declarative;
        self.has_infix |= other.has_infix;
        self.has_delimited |= other.has_delimited;
        self.has_remaining_brace_group |= other.has_remaining_brace_group;
    }
}

/// Handles pure leaf nodes and argument-free commands/declaratives without
/// recursing. Returns `true` when `node` has no children to visit.
#[inline(always)]
fn visit_leaf(node: &Node, flags: &mut SubtreeFlags) -> bool {
    match node {
        Node::Char(_)
        | Node::Prime { .. }
        | Node::Text(_)
        | Node::ActiveSpace
        | Node::AlignmentTab
        | Node::Error { .. } => true,
        Node::Command { args, .. } if args.is_empty() => true,
        Node::Declarative { args, .. } if args.is_empty() => {
            flags.has_declarative = true;
            true
        }
        _ => false,
    }
}

fn visit(
    ast: &mut Ast,
    node: NodeId,
    in_env_body: bool,
    parse_ctx: &ParseContext,
    guards: &FlattenGroupsGuards,
    recorder: &mut ReportRecorder,
    children_buf: &mut Vec<NodeId>,
) -> SubtreeFlags {
    let mut flags = SubtreeFlags::default();
    let cur = ast.node(node);
    let mut is_brace_group = false;
    let mut env_body = None;
    match cur {
        Node::Group {
            kind: GroupKind::Explicit | GroupKind::Implicit,
            ..
        } => is_brace_group = true,
        Node::Group {
            kind: GroupKind::Delimited(_),
            ..
        } => flags.has_delimited = true,
        Node::Declarative { .. } => flags.has_declarative = true,
        Node::Infix { .. } => flags.has_infix = true,
        Node::Environment { body, .. } => env_body = Some(*body),
        _ => {}
    }

    let base = children_buf.len();
    Ast::for_each_node_edge(cur, |child, _slot| {
        if !visit_leaf(ast.node(child), &mut flags) {
            children_buf.push(child);
        }
    });
    let end = children_buf.len();
    for i in base..end {
        let child = children_buf[i];
        flags.merge(visit(
            ast,
            child,
            in_env_body || env_body == Some(child),
            parse_ctx,
            guards,
            recorder,
            children_buf,
        ));
    }
    children_buf.truncate(base);

    if is_brace_group {
        match try_unwrap(
            ast,
            node,
            &mut flags,
            in_env_body,
            parse_ctx,
            guards,
            recorder,
        ) {
            UnwrapOutcome::Unwrapped => flags.changed = true,
            UnwrapOutcome::RetainedRetryable => flags.has_remaining_brace_group = true,
            UnwrapOutcome::RetainedPermanent => {}
        }
    }

    flags
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnwrapOutcome {
    /// The brace group was removed or unwrapped in place.
    Unwrapped,
    /// The brace group was preserved by a guard that could clear if sibling
    /// groups flatten later in the same pass.
    RetainedRetryable,
    /// The brace group cannot unwrap in its current slot shape (e.g. a
    /// multi-child or empty group occupying an `Argument` / `Script*` /
    /// `Infix*` / `EnvBody` slot) unless its own children change.
    RetainedPermanent,
}

fn try_unwrap(
    ast: &mut Ast,
    node: NodeId,
    flags: &mut SubtreeFlags,
    in_env_body: bool,
    parse_ctx: &ParseContext,
    guards: &FlattenGroupsGuards,
    recorder: &mut ReportRecorder,
) -> UnwrapOutcome {
    let (mode, child_count) = match ast.node(node) {
        Node::Group {
            kind: GroupKind::Explicit | GroupKind::Implicit,
            mode,
            children,
        } => (*mode, children.len()),
        _ => return UnwrapOutcome::RetainedPermanent,
    };
    let Some(link) = ast.parent(node) else {
        return UnwrapOutcome::RetainedPermanent;
    };
    // When report guard-hit counts are not requested, an incompatible slot
    // shape (e.g. multi-child `\frac{a+b}{c}`) can never unwrap regardless of
    // siblings; exit immediately without checking sibling/capture guards.
    let can_unwrap_slot = slot_can_unwrap(link.slot, child_count);
    if !can_unwrap_slot && !recorder.is_collecting() {
        return UnwrapOutcome::RetainedPermanent;
    }
    if is_possible_unknown_argument(ast, link) {
        recorder.flatten_groups(|report| report.guard_hits.unknown_command_arguments += 1);
        return UnwrapOutcome::RetainedRetryable;
    }
    if is_possible_argument_capture(ast, parse_ctx, node, link) {
        recorder.flatten_groups(|report| report.guard_hits.argument_capture += 1);
        return UnwrapOutcome::RetainedRetryable;
    }
    // The argument already owns its scope and cell boundary. Its direct
    // singleton container needs no additional preservation guard.
    let argument_slot = matches!(link.slot, Slot::Argument(_));
    if !argument_slot && guards.declarative_scope && flags.has_declarative {
        recorder.flatten_groups(|report| report.guard_hits.declarative_scope += 1);
        return UnwrapOutcome::RetainedRetryable;
    }
    if !argument_slot
        && guards.env_body
        && in_env_body
        && !is_lone_prime_superscript_group(ast, node, link)
    {
        recorder.flatten_groups(|report| report.guard_hits.env_body += 1);
        return UnwrapOutcome::RetainedRetryable;
    }
    if !can_unwrap_slot {
        return UnwrapOutcome::RetainedPermanent;
    }
    if matches!(link.slot, Slot::GroupChild(_)) && guards.infix_scope && flags.has_infix {
        recorder.flatten_groups(|report| report.guard_hits.infix_scope += 1);
        return UnwrapOutcome::RetainedRetryable;
    }
    if matches!(link.slot, Slot::GroupChild(_)) && guards.delimited_pair && flags.has_delimited {
        recorder.flatten_groups(|report| report.guard_hits.delimited_pair += 1);
        return UnwrapOutcome::RetainedRetryable;
    }
    if let Slot::GroupChild(index) = link.slot
        && guards.command_contact
    {
        let command_contact = group_child_touches_command(
            ast,
            node,
            link.parent,
            index,
            guards.command_like_includes_scripted_base,
        );
        if command_contact.touches_command {
            recorder.flatten_groups(|report| {
                report.guard_hits.command_contact += 1;
                if command_contact.used_scripted_base {
                    report.guard_hits.command_contact_via_scripted_base += 1;
                }
            });
            return UnwrapOutcome::RetainedRetryable;
        }
    }
    let children = ast.children(node);
    let first_is_atom = children
        .first()
        .is_some_and(|child| is_atom_spacing_char(ast, *child));
    let last_is_atom = children
        .last()
        .is_some_and(|child| is_atom_spacing_char(ast, *child))
        && matches!(link.slot, Slot::GroupChild(index) if is_followed_by_atom(ast, link.parent, index));
    if matches!(link.slot, Slot::GroupChild(_)) {
        if guards.empty_group && child_count == 0 {
            recorder.flatten_groups(|report| report.guard_hits.empty_group += 1);
            return UnwrapOutcome::RetainedRetryable;
        }
        if child_count == 1
            && first_is_atom
            && (guards.lone_atom_spacing_char || is_digit_group_separator(ast, node, link))
        {
            recorder.flatten_groups(|report| report.guard_hits.lone_atom_spacing_char += 1);
            return UnwrapOutcome::RetainedRetryable;
        }
        if guards.leading_atom_spacing_char && child_count > 1 && first_is_atom {
            recorder.flatten_groups(|report| report.guard_hits.leading_atom_spacing_char += 1);
            return UnwrapOutcome::RetainedRetryable;
        }
        if guards.trailing_atom_spacing_char && child_count > 1 && last_is_atom {
            recorder.flatten_groups(|report| report.guard_hits.trailing_atom_spacing_char += 1);
            return UnwrapOutcome::RetainedRetryable;
        }
    }
    if matches!(link.slot, Slot::ScriptBase)
        && guards.lone_atom_spacing_char
        && child_count == 1
        && first_is_atom
    {
        recorder.flatten_groups(|report| report.guard_hits.lone_atom_spacing_char += 1);
        return UnwrapOutcome::RetainedRetryable;
    }

    let Some(parent_mode) = context_mode(ast, link) else {
        return UnwrapOutcome::RetainedRetryable;
    };
    if mode != parent_mode {
        return UnwrapOutcome::RetainedPermanent;
    }

    if matches!(link.slot, Slot::ScriptBase)
        && guards.script_base
        && !is_atomic_base(ast, ast.children(node)[0])
    {
        recorder.flatten_groups(|report| report.guard_hits.script_base += 1);
        return UnwrapOutcome::RetainedRetryable;
    }

    match link.slot {
        Slot::GroupChild(index) => unwrap_group_child(ast, node, link.parent, index, recorder),
        Slot::Argument(_)
        | Slot::ScriptBase
        | Slot::ScriptSub
        | Slot::ScriptSup
        | Slot::InfixLeft
        | Slot::InfixRight => {
            let child = ast.children(node)[0];
            redirect_single_child_slot(ast, node, recorder);
            // Its slot changed: guards that preserved the nested group as a
            // sequence child must now be checked in the promoted slot.
            if try_unwrap(ast, child, flags, in_env_body, parse_ctx, guards, recorder)
                == UnwrapOutcome::RetainedRetryable
            {
                flags.has_remaining_brace_group = true;
            }
        }
        Slot::EnvBody => return UnwrapOutcome::RetainedPermanent,
    }
    UnwrapOutcome::Unwrapped
}

fn is_possible_unknown_argument(ast: &Ast, link: ParentLink) -> bool {
    let sequence_link = if link.slot == Slot::ScriptBase {
        ast.parent(link.parent)
    } else {
        Some(link)
    };
    let Some(ParentLink {
        parent,
        slot: Slot::GroupChild(index),
    }) = sequence_link
    else {
        return false;
    };
    // The parser cannot attach arguments without a signature. Keep every
    // adjacent brace group, including empty groups and scripted arguments.
    for &sibling in ast.children(parent)[..index].iter().rev() {
        match ast.node(sibling) {
            Node::Group {
                kind: GroupKind::Explicit | GroupKind::Implicit,
                ..
            } => continue,
            Node::Text(text) if text.chars().all(is_whitespace_char) => continue,
            _ => return is_unknown_command(ast, sibling),
        }
    }
    false
}

/// Whether removing this group's braces would create a boundary hazard
/// across one of the new adjacencies: a known command or environment reading
/// a token as an omitted trailing optional, delimited, or star argument, as in
/// `\sin{[2]}x`, `{\sin}[2]x`, or `\sin{}[2]x` → `\sin[2]x` when `\sin`
/// takes `o`, or a text-mode control word dropping the space that starts the
/// following text, as in `\ldots{} and` → `\ldots and`.
///
/// Splicing creates up to two adjacencies: the preceding sibling meets the
/// group's first child, and the group's last child meets the following
/// sibling. An empty group joins the preceding and following siblings
/// directly. A redirected script base keeps its scripts after the content, so
/// only its leading adjacency is new. Only the delimiters an argument signature
/// records are checked.
fn is_possible_argument_capture(
    ast: &Ast,
    parse_ctx: &ParseContext,
    node: NodeId,
    link: ParentLink,
) -> bool {
    let script_base = link.slot == Slot::ScriptBase;
    let sequence_link = if script_base {
        ast.parent(link.parent)
    } else {
        Some(link)
    };
    let Some(
        sequence_link @ ParentLink {
            parent,
            slot: Slot::GroupChild(index),
        },
    ) = sequence_link
    else {
        return false;
    };
    let Some(mode) = context_mode(ast, sequence_link) else {
        return false;
    };
    if !ast.may_have_omitted_arg_slot() && (mode == ContentMode::Math || !ast.may_have_text()) {
        return false;
    }
    let siblings = ast.children(parent);
    let (before, after) = (&siblings[..index], &siblings[index + 1..]);
    let children = ast.children(node);
    let catalog = |mode| parse_ctx.catalog(mode);
    let opens_body = index == 0
        && ast
            .parent(parent)
            .is_some_and(|body| body.slot == Slot::EnvBody);
    let env_captures = |after: &mut dyn Iterator<Item = &NodeId>, end| {
        opens_body
            && environment_captures(
                ast,
                catalog,
                ast.parent_id(parent).expect("body has a parent"),
                after,
                end,
            )
    };
    if script_base {
        // The spliced content is followed by the scripts it carried, which
        // the iterators below do not see.
        return !children.is_empty()
            && ((!before.is_empty()
                && sequence_boundary_hazard(
                    ast,
                    catalog,
                    mode,
                    before.iter().rev(),
                    children.iter(),
                    AfterEnd::Open,
                ))
                || env_captures(&mut children.iter(), AfterEnd::Open));
    }
    // Both adjacencies see every node up to the end of `parent`, which the
    // splice does not change.
    let end = AfterEnd::Sequence(parent);
    (!before.is_empty()
        && sequence_boundary_hazard(
            ast,
            catalog,
            mode,
            before.iter().rev(),
            children.iter().chain(after),
            end,
        ))
        || env_captures(&mut children.iter().chain(after), end)
        || (!after.is_empty()
            && sequence_boundary_hazard(
                ast,
                catalog,
                mode,
                children.iter().rev().chain(before.iter().rev()),
                after.iter(),
                end,
            ))
}

fn is_lone_prime_superscript_group(ast: &Ast, node: NodeId, link: ParentLink) -> bool {
    // A pure prime superscript's argument wrapper can be safely removed.
    if !matches!(link.slot, Slot::ScriptSup) {
        return false;
    }
    let [child] = ast.children(node) else {
        return false;
    };
    matches!(ast.node(*child), Node::Prime { .. })
}

fn slot_can_unwrap(slot: Slot, child_count: usize) -> bool {
    match slot {
        Slot::GroupChild(_) => true,
        Slot::Argument(_)
        | Slot::ScriptBase
        | Slot::ScriptSub
        | Slot::ScriptSup
        | Slot::InfixLeft
        | Slot::InfixRight => child_count == 1,
        Slot::EnvBody => false,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CommandContact {
    touches_command: bool,
    used_scripted_base: bool,
}

fn group_child_touches_command(
    ast: &Ast,
    node: NodeId,
    parent: NodeId,
    index: usize,
    include_scripted: bool,
) -> CommandContact {
    let previous = index
        .checked_sub(1)
        .and_then(|previous| ast.children(parent).get(previous).copied());
    // The group is one Ord atom. A command at either end of its content may be
    // a Bin or Rel that gets no spacing toward the outside (an edge Bin even
    // becomes Ord), and splicing would expose it to the neighboring atoms.
    let children = ast.children(node);
    let last_child = children
        .last()
        .copied()
        .filter(|_| is_followed_by_atom(ast, parent, index));
    [previous, children.first().copied(), last_child]
        .into_iter()
        .map(|node| command_contact_for_node(ast, node, include_scripted))
        .fold(CommandContact::default(), CommandContact::merge)
}

/// Whether an atom follows the group child at `index` in the same math list.
///
/// A trailing edge only matters when something follows it: the next sibling,
/// or the closing delimiter of a `\left...\right` group. At the end of any
/// other list, the last atom gets no following spacing either way.
fn is_followed_by_atom(ast: &Ast, parent: NodeId, index: usize) -> bool {
    index + 1 < ast.children(parent).len()
        || matches!(
            ast.node(parent),
            Node::Group {
                kind: GroupKind::Delimited { .. },
                ..
            }
        )
}

impl CommandContact {
    fn merge(self, other: Self) -> Self {
        Self {
            touches_command: self.touches_command || other.touches_command,
            used_scripted_base: self.used_scripted_base || other.used_scripted_base,
        }
    }
}

fn command_contact_for_node(
    ast: &Ast,
    node: Option<NodeId>,
    include_scripted: bool,
) -> CommandContact {
    let Some(node) = node else {
        return CommandContact::default();
    };
    if is_command_like(ast, node, false) {
        return CommandContact {
            touches_command: true,
            used_scripted_base: false,
        };
    }
    if include_scripted && is_command_like(ast, node, true) {
        return CommandContact {
            touches_command: true,
            used_scripted_base: true,
        };
    }
    CommandContact::default()
}

fn is_atom_spacing_char(ast: &Ast, node: NodeId) -> bool {
    matches!(
        ast.node(node),
        Node::Char(
            '=' | '<' | '>' | '+' | '-' | ',' | ':' | ';' | '.' | '/' | '*' | '!' | '?' | '|' | '·'
        )
    )
}

/// Whether this group is the comma of a number such as `1{,}000`: a lone `,`
/// directly between two digits, the second of which may carry scripts.
///
/// The braces turn the comma into part of the number. Without them it is
/// punctuation, and `1,000` reads as a list of two numbers, so this is not only
/// a spacing difference and the group is kept in every configuration.
fn is_digit_group_separator(ast: &Ast, node: NodeId, link: ParentLink) -> bool {
    let Slot::GroupChild(index) = link.slot else {
        return false;
    };
    let is_digit = |id: NodeId| matches!(ast.node(id), Node::Char(ch) if ch.is_ascii_digit());
    let siblings = ast.children(link.parent);
    matches!(ast.children(node), [child] if matches!(ast.node(*child), Node::Char(',')))
        && index > 0
        && is_digit(siblings[index - 1])
        && siblings
            .get(index + 1)
            .is_some_and(|&next| match ast.node(next) {
                Node::Scripted { base, .. } => is_digit(*base),
                _ => is_digit(next),
            })
}

fn is_command_like(ast: &Ast, node: NodeId, include_scripted: bool) -> bool {
    match ast.node(node) {
        Node::Command { .. } | Node::Declarative { .. } => true,
        Node::Scripted { base, .. } if include_scripted => is_command_like(ast, *base, true),
        _ => false,
    }
}

fn is_atomic_base(ast: &Ast, node: NodeId) -> bool {
    match ast.node(node) {
        Node::Char(_) | Node::Prime { .. } => true,
        Node::Command { name, args, .. } => {
            args.iter().all(Option::is_none)
                && !matches!(name.as_str(), "\\" | "cr" | "newline")
                && !subtree_has_scripted(ast, node)
                && !is_script_placement_sensitive_command(name)
        }
        _ => false,
    }
}

fn is_script_placement_sensitive_command(name: &str) -> bool {
    matches!(
        name,
        "arccos"
            | "arcsin"
            | "arctan"
            | "arg"
            | "bigcap"
            | "bigcup"
            | "bigodot"
            | "bigoplus"
            | "bigotimes"
            | "bigsqcup"
            | "bigtriangledown"
            | "bigtriangleup"
            | "biguplus"
            | "bigvee"
            | "bigwedge"
            | "cos"
            | "cosh"
            | "cot"
            | "coth"
            | "csc"
            | "deg"
            | "det"
            | "dim"
            | "exp"
            | "gcd"
            | "hom"
            | "inf"
            | "int"
            | "ker"
            | "lg"
            | "lim"
            | "liminf"
            | "limsup"
            | "ln"
            | "log"
            | "max"
            | "min"
            | "operatorname"
            | "Pr"
            | "prod"
            | "sec"
            | "sin"
            | "sinh"
            | "sup"
            | "sum"
            | "tan"
            | "tanh"
    )
}

fn subtree_has_scripted(ast: &Ast, node: NodeId) -> bool {
    if matches!(ast.node(node), Node::Scripted { .. }) {
        return true;
    }
    let mut found = false;
    ast.for_each_child(node, |child| {
        if !found && subtree_has_scripted(ast, child) {
            found = true;
        }
    });
    found
}

fn context_mode(ast: &Ast, link: ParentLink) -> Option<ContentMode> {
    match link.slot {
        Slot::GroupChild(_) => match ast.node(link.parent) {
            Node::Root { mode, .. } | Node::Group { mode, .. } => Some(*mode),
            _ => None,
        },
        Slot::Argument(index) => argument_slot_mode(ast, link.parent, index),
        Slot::ScriptBase
        | Slot::ScriptSub
        | Slot::ScriptSup
        | Slot::InfixLeft
        | Slot::InfixRight => Some(ContentMode::Math),
        Slot::EnvBody => None,
    }
}

fn argument_slot_mode(ast: &Ast, parent: NodeId, index: usize) -> Option<ContentMode> {
    let argument = ast.arg_slots(parent).get(index)?.as_ref()?;
    match argument.value {
        ArgumentValue::MathContent(_) | ArgumentValue::OperatorNameContent(_) => {
            Some(ContentMode::Math)
        }
        ArgumentValue::TextContent(_) => Some(ContentMode::Text),
        _ => None,
    }
}

fn unwrap_group_child(
    ast: &mut Ast,
    node: NodeId,
    parent: NodeId,
    index: usize,
    recorder: &mut ReportRecorder,
) {
    let child_count = ast.splice_group_child(parent, index, node);
    match child_count {
        0 => recorder.flatten_groups(|report| report.actions.removed_empty += 1),
        1 => recorder.flatten_groups(|report| report.actions.replaced_single_child += 1),
        _ => recorder.flatten_groups(|report| report.actions.inlined_multi_child += 1),
    }
}

fn redirect_single_child_slot(ast: &mut Ast, node: NodeId, recorder: &mut ReportRecorder) {
    ast.unwrap_single_child_slot(node);
    recorder.flatten_groups(|report| report.actions.unwrapped_slot += 1);
}
