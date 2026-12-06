//! Lower attribute-scope commands to explicit prefix / declarative form.
//!
//! Registered declaratives and prefix wrappers come from `data.yaml`. An
//! attribute whose canonical target has a prefix is carried by that wrapper
//! (`{\bf x}` becomes `\mathbf{x}`). An attribute that still has only a
//! declarative command stays inside a real local group, so it cannot affect
//! siblings outside the original group or prefix argument. Following siblings
//! resume the attribute state from before that scope. The phase does not
//! invent `\textstyle`, `\displaystyle`, or `\normalsize` to close a scope.
//!
//! Nested math arguments, subscripts, superscripts, infix operands, and
//! environment bodies can change style implicitly. This phase does not derive
//! that style, so a recorded parent style is not proof that an explicit style
//! declaration inside those slots is redundant. A script base stays in the
//! surrounding style; subscripts and superscripts inherit `math_font` but reset
//! `math_style` and `math_size`. Environment bodies reset all attributes for
//! their mode. Command arguments are fail-closed: only commands verified to
//! inherit attributes identically in both MathJax 4 and XeTeX are whitelisted
//! to propagate `math_font` (math mode) or text attributes (text mode); all
//! other commands reset the child mode's attributes so inner wrappers are never
//! dropped as redundant. Infix operands inherit only the math font, and the
//! font declared at the end of the left operand carries into the right one
//! (`{\rm a \over b}` sets `b` upright too). FlattenGroups' declarative-scope
//! guard keeps the groups retained here.
//!
//! Each math list is classified from its local shape: the root, brace groups,
//! and inline math are plain lists, `\left...\right` content is delimited, and
//! an implicit group is an environment body or a command argument by its slot.
//! `&` and `\cr` end a declarative scope in every list, `\\` and row-start
//! `\hline` / `\hdashline` in an environment body, and `\middle` in a
//! delimited list: `\rm a & b` affects only `a`. Other separators are
//! uncertain: `\\` and row-start rules in a command argument, which may or may
//! not be an alignment, `\newline` in an environment body or command argument,
//! and the active `|` (and `\|` for `\Braket`) inside a `braket` package
//! `\Braket`, `\Set`, or `\set` argument. A list whose declarative scope
//! crosses an uncertain boundary keeps its source form, and nothing is moved
//! into or out of a wrapper across one.
//!
//! Prefix wrappers and brace groups holding a declarative are kept as source
//! units during collection. The emitter decides outside-in whether to splice
//! each unit into its list: a unit stays local when its declarative-only values
//! would otherwise leak onto following content. Output is emitted in a fixed
//! axis order from the resulting attributes, so one invocation reaches its own
//! fixed point.

use std::collections::HashMap;
use std::sync::OnceLock;

use rustc_hash::FxHashMap;

use crate::argument_capture::{AfterEnd, environment_captures_in, sequence_boundary_hazard};
use crate::ast::{Argument, ArgumentValue, Ast, ContentMode, GroupKind, Node, NodeId, Slot};
use crate::helpers::{SymbolIndex, is_unknown_command};
use crate::parse::ParseContext;
use crate::report::ReportRecorder;
use crate::rewrite::helpers::mandatory_content_slot;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/lower_attributes_generated.rs"));
}

use generated::{CommandRef, DeclarativeEntry, ModeTarget, PrefixEntry};

// ---------------------------------------------------------------------------
// Public diagnostic surface
// ---------------------------------------------------------------------------

/// Statistics accumulated across every LowerAttributes invocation in one
/// transform run.
///
/// Counters aggregate all invocations across the scheduling rounds. Every
/// rebuilt source wrapper or declarative counts as consumed and its canonical
/// form as emitted, so an unchanged `\mathbf{x}` counts once in each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LowerAttributesReport {
    /// Per-attribute counters for consumed inputs and emitted canonical forms.
    pub attributes: HashMap<AttributeSet, AttributeStat>,
    /// Trailing changepoints whose segment ended up empty (e.g. `{x \bf}` or
    /// `\sqrt{\bf}`).
    pub eliminated_empty_segments: usize,
}

/// Per-attribute breakdown of forms consumed, found redundant, and emitted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttributeStat {
    /// Declarative and prefix forms removed from the AST.
    pub consumed: AttributeFormCounts,
    /// Consumed forms whose attribute effect did not produce emitted output.
    ///
    /// For prefixes this includes both already-active outer prefixes and
    /// prefixes whose body overrides or otherwise carries the effect.
    pub redundant: AttributeFormCounts,
    /// Canonical declarative and prefix forms emitted for the attribute.
    pub emitted: AttributeFormCounts,
}

/// Declarative/prefix split for a single attribute statistic bucket.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttributeFormCounts {
    /// Count for declarative-scope forms (e.g. `\bf`).
    pub declaratives: usize,
    /// Count for prefix-wrapper forms (e.g. `\mathbf{...}`).
    pub prefixes: usize,
}

/// One of the attribute axes recognised by the phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attr {
    /// Math-mode font family (e.g. `\mathbf`, `\mathbb`).
    MathFont,
    /// Math-mode size (e.g. `\large`, `\scriptsize`).
    MathSize,
    /// Math-mode style (e.g. `\displaystyle`, `\scriptstyle`).
    MathStyle,
    /// Text-mode font family (roman, sans-serif, typewriter, ...).
    TextFamily,
    /// Text-mode weight (medium or bold).
    TextSeries,
    /// Text-mode shape (upright, italic, slanted, small caps).
    TextShape,
    /// Text-mode size (e.g. `\large` in text mode).
    TextSize,
}

impl Attr {
    const fn mode(self) -> ContentMode {
        match self {
            Attr::MathFont | Attr::MathSize | Attr::MathStyle => ContentMode::Math,
            Attr::TextFamily | Attr::TextSeries | Attr::TextShape | Attr::TextSize => {
                ContentMode::Text
            }
        }
    }
}

/// Canonical value carried by an attribute slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttrValue {
    /// Math font family identifier, for the `MathFont` axis.
    MathFont(MathFontValue),
    /// Scaled size factor, shared by the `MathSize` and `TextSize` axes.
    Size(SizeValue),
    /// Math style (cramped/display flags and nesting level), for `MathStyle`.
    Style(StyleValue),
    /// Text font family, for the `TextFamily` axis.
    TextFamily(TextFamily),
    /// Text weight, for the `TextSeries` axis.
    TextSeries(TextSeries),
    /// Text shape, for the `TextShape` axis.
    TextShape(TextShape),
}

/// Math font family name carried by the `MathFont` attribute axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MathFontValue(pub &'static str);

/// Stable scaled-integer representation of a size factor (value × 100 rounded).
/// Avoids using a bare `f64` as a `Eq + Hash` key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SizeValue(pub i32);

/// Canonical math style: which `\...style` command and its rendering effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StyleValue {
    /// Style letter (`D`, `T`, `S`, `SS`) identifying the canonical command.
    pub letter: &'static str,
    /// Whether the style renders in display layout.
    pub display: bool,
    /// Script nesting level (0 = display/text, increasing when cramped).
    pub level: u8,
}

/// Canonical text font family for the `TextFamily` axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextFamily {
    /// Roman / serif (`\textrm`).
    Roman,
    /// Sans-serif (`\textsf`).
    SansSerif,
    /// Monospace / typewriter (`\texttt`).
    Typewriter,
    /// Calligraphic.
    Calligraphic,
    /// Italic family.
    Italic,
    /// Oldstyle figures.
    Oldstyle,
}

/// Canonical text weight for the `TextSeries` axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextSeries {
    /// Normal weight (`\textmd`).
    Medium,
    /// Bold weight (`\textbf`).
    Bold,
}

/// Canonical text shape for the `TextShape` axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextShape {
    /// Upright (`\textup`).
    Upright,
    /// Italic (`\textit`).
    Italic,
    /// Slanted (`\textsl`).
    Slanted,
    /// Small caps (`\textsc`).
    SmallCaps,
}

/// One canonical attribute axis paired with its value (e.g. `MathFont` =
/// `mathbf`); the key used to bucket [`AttributeStat`] entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttributeSet {
    attr: Attr,
    value: AttrValue,
}

impl AttributeSet {
    pub const fn new(attr: Attr, value: AttrValue) -> Self {
        Self { attr, value }
    }

    pub const fn attr(self) -> Attr {
        self.attr
    }

    pub const fn value(self) -> AttrValue {
        self.value
    }
}

impl LowerAttributesReport {
    fn stat_mut(&mut self, set: AttributeSet) -> &mut AttributeStat {
        self.attributes.entry(set).or_default()
    }

    fn record_consumed_declarative(&mut self, set: AttributeSet) {
        self.stat_mut(set).consumed.declaratives += 1;
    }

    fn record_consumed_prefix(&mut self, set: AttributeSet) {
        self.stat_mut(set).consumed.prefixes += 1;
    }

    fn record_redundant_declarative(&mut self, set: AttributeSet) {
        self.stat_mut(set).redundant.declaratives += 1;
    }

    fn record_redundant_prefix(&mut self, set: AttributeSet) {
        self.stat_mut(set).redundant.prefixes += 1;
    }

    fn record_emitted_declarative(&mut self, set: AttributeSet) {
        self.stat_mut(set).emitted.declaratives += 1;
    }

    fn record_emitted_prefix(&mut self, set: AttributeSet) {
        self.stat_mut(set).emitted.prefixes += 1;
    }
}

// ---------------------------------------------------------------------------
// Per-container attribute snapshot
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AttributeState {
    math_font: Option<AttrValue>,
    math_size: Option<AttrValue>,
    math_style: Option<AttrValue>,
    text_family: Option<AttrValue>,
    text_series: Option<AttrValue>,
    text_shape: Option<AttrValue>,
    text_size: Option<AttrValue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AxisList {
    axes: [Attr; 4],
    len: usize,
}

impl AxisList {
    const fn new() -> Self {
        Self {
            axes: [Attr::MathFont; 4],
            len: 0,
        }
    }

    fn push(&mut self, attr: Attr) {
        self.axes[self.len] = attr;
        self.len += 1;
    }

    #[cfg(test)]
    fn as_slice(&self) -> &[Attr] {
        &self.axes[..self.len]
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl AttributeState {
    fn get(self, attr: Attr) -> Option<AttrValue> {
        match attr {
            Attr::MathFont => self.math_font,
            Attr::MathSize => self.math_size,
            Attr::MathStyle => self.math_style,
            Attr::TextFamily => self.text_family,
            Attr::TextSeries => self.text_series,
            Attr::TextShape => self.text_shape,
            Attr::TextSize => self.text_size,
        }
    }

    /// Sets the selected slot. Returns true when the previous value differed,
    /// which means the call should be recorded as a changepoint by the caller.
    fn set(&mut self, set: AttributeSet) -> bool {
        let slot = self.slot_mut(set.attr);
        if *slot == Some(set.value) {
            return false;
        }
        *slot = Some(set.value);
        true
    }

    fn diff_axes(self, inherited: Self, mode: ContentMode) -> AxisList {
        let mut list = AxisList::new();
        for &attr in Self::axis_order(mode) {
            if self.get(attr) != inherited.get(attr) {
                list.push(attr);
            }
        }
        list
    }

    /// The values on `attrs` that `self` sets and `established` lacks.
    fn missing_from<'a>(
        self,
        established: Self,
        attrs: impl IntoIterator<Item = &'a Attr>,
    ) -> impl Iterator<Item = AttributeSet> {
        attrs.into_iter().filter_map(move |&attr| {
            let value = self.get(attr)?;
            (established.get(attr) != Some(value)).then_some(AttributeSet::new(attr, value))
        })
    }

    fn with_mode_reset(mut self, mode: ContentMode) -> Self {
        for &attr in Self::axis_order(mode) {
            *self.slot_mut(attr) = None;
        }
        self
    }

    fn slot_mut(&mut self, attr: Attr) -> &mut Option<AttrValue> {
        match attr {
            Attr::MathFont => &mut self.math_font,
            Attr::MathSize => &mut self.math_size,
            Attr::MathStyle => &mut self.math_style,
            Attr::TextFamily => &mut self.text_family,
            Attr::TextSeries => &mut self.text_series,
            Attr::TextShape => &mut self.text_shape,
            Attr::TextSize => &mut self.text_size,
        }
    }

    fn axis_order(mode: ContentMode) -> &'static [Attr] {
        match mode {
            ContentMode::Math => &[Attr::MathFont, Attr::MathSize, Attr::MathStyle],
            ContentMode::Text => &[
                Attr::TextShape,
                Attr::TextSeries,
                Attr::TextFamily,
                Attr::TextSize,
            ],
        }
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Enablement carrier for the LowerAttributes phase.
///
/// The engine reads [`Self::enabled`] to decide whether to call [`run`].
/// [`run`] itself does not consult this flag; it always processes the subtree
/// it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LowerAttributesConfig {
    /// Whether the engine runs the LowerAttributes phase. [`run`] does not
    /// read this flag.
    pub enabled: bool,
}

impl LowerAttributesConfig {
    pub const ENABLED: Self = Self { enabled: true };
    pub const DISABLED: Self = Self { enabled: false };
    pub const DEFAULTS: Self = Self::ENABLED;
}

/// Reports whether the AST was modified during attribute lowering.
///
/// Unrelated trees return `false`; subtrees containing attributes that go
/// through rebuild may conservatively return `true` when regenerating an
/// equivalent shape.
pub fn run(
    ast: &mut Ast,
    parse_ctx: &ParseContext,
    config: &LowerAttributesConfig,
    recorder: &mut ReportRecorder,
) -> bool {
    let mut scratch = crate::engine::TransformScratch::default();
    run_with_scratch(ast, parse_ctx, config, recorder, &mut scratch).0
}

/// Runs LowerAttributes reusing caller-owned scratch buffers.
///
/// Returns `(changed, no_candidates)` where `no_candidates` is `true` only
/// when the full-tree scan proved that the AST contains no declarative,
/// prefix command, or boundary-whitespace text node.
pub(crate) fn run_with_scratch(
    ast: &mut Ast,
    parse_ctx: &ParseContext,
    _config: &LowerAttributesConfig,
    recorder: &mut ReportRecorder,
    scratch: &mut crate::engine::TransformScratch,
) -> (bool, bool) {
    let (mut changed, mut unsettled, no_candidates) = run_once(ast, parse_ctx, recorder, scratch);
    if no_candidates {
        return (false, true);
    }
    // Rare placements of enclosed units settle on a repeated pass. Only the
    // first pass reports: the repeats restate attributes it already lowered.
    let mut dummy = ReportRecorder::disabled();
    for _ in 0..MAX_SETTLE_PASSES {
        if !unsettled {
            break;
        }
        let before = ast.to_syntax_root();
        let again;
        (again, unsettled, _) = run_once(ast, parse_ctx, &mut dummy, scratch);
        if !again || ast.to_syntax_root() == before {
            break;
        }
        changed = true;
    }
    (changed, false)
}

const MAX_SETTLE_PASSES: usize = 4;

/// One lowering pass; returns `(changed, unsettled, no_candidates)`.
fn run_once(
    ast: &mut Ast,
    parse_ctx: &ParseContext,
    recorder: &mut ReportRecorder,
    scratch: &mut crate::engine::TransformScratch,
) -> (bool, bool, bool) {
    let tables = lookup_tables();
    if !ast.may_have_declarative() && !ast.may_have_text() && !tables.prefixes.may_match(ast) {
        return (false, false, true);
    }
    let root = ast.root();
    let root_mode = ast.node(root).content_mode().unwrap_or(ContentMode::Math);
    let mut has_declaratives = false;

    // Single scan over reachable nodes: collect candidate nodes and mark
    // only their ancestor chains via O(1) parent links instead of a full
    // DFS over the tree.
    scratch.nodes_buf.clear();
    let _ = ast.try_for_each_candidate(crate::ast::CandidateKind::NamedOrText, |id, node| {
        match node {
            Node::Declarative { name, args }
                if args.is_empty() && tables.declaratives.get(name).is_some() =>
            {
                has_declaratives = true;
                scratch.nodes_buf.push(id);
            }
            Node::Command { name, .. } if tables.prefixes.get(name).is_some() => {
                scratch.nodes_buf.push(id);
            }
            Node::Text(text) if text_has_boundary_whitespace(text) => {
                scratch.nodes_buf.push(id);
            }
            _ => {}
        }
        std::ops::ControlFlow::<()>::Continue(())
    });
    if scratch.nodes_buf.is_empty() {
        return (false, false, true);
    }
    scratch.relevant_buf.clear();
    scratch.relevant_buf.resize(ast.slot_capacity(), 0);
    for &cand in &scratch.nodes_buf {
        scratch.relevant_buf[cand.index()] |= REL_SELF_OR_DESC;
        let mut cur = cand;
        while let Some(link) = ast.parent(cur) {
            let p = link.parent;
            let prev = scratch.relevant_buf[p.index()];
            scratch.relevant_buf[p.index()] = prev | REL_SELF_OR_DESC | REL_DESC_ONLY;
            if (prev & REL_DESC_ONLY) != 0 {
                break;
            }
            cur = p;
        }
    }
    scratch.nodes_buf.clear();
    scratch.edges_buf.clear();
    let mut pass = Pass {
        relevant: Some(&scratch.relevant_buf),
        has_declaratives,
        parse_ctx,
        recorder,
        edges_buf: &mut scratch.edges_buf,
        nodes_buf: &mut scratch.nodes_buf,
        changed: false,
        unsettled: false,
    };
    let state = AttributeState::default();
    visit_node(ast, root, state, root_mode, ListCx::ROOT, &mut pass);
    (pass.changed, pass.unsettled, false)
}

const REL_SELF_OR_DESC: u8 = 1;
const REL_DESC_ONLY: u8 = 2;

struct Pass<'a> {
    // Dense slot-indexed bitset (`Some(slice)` skips subtrees outside `slice`; `None` visits all in tests).
    relevant: Option<&'a [u8]>,
    /// Whether the AST contains any registered declarative node (or `true` when
    /// running the full-traversal test path without pre-marking).
    has_declaratives: bool,
    parse_ctx: &'a ParseContext,
    recorder: &'a mut ReportRecorder,
    edges_buf: &'a mut Vec<(NodeId, Slot)>,
    nodes_buf: &'a mut Vec<NodeId>,
    changed: bool,
    /// The pass emitted a shape that the next pass may still normalize, so
    /// `run` repeats it.
    unsettled: bool,
}

impl Pass<'_> {
    #[inline]
    fn is_relevant(&self, node: NodeId) -> bool {
        self.relevant.is_none_or(|relevant| {
            relevant.get(node.index()).copied().unwrap_or(0) & REL_SELF_OR_DESC != 0
        })
    }

    #[inline]
    fn has_relevant_descendant(&self, node: NodeId) -> bool {
        self.relevant.is_none_or(|relevant| {
            relevant.get(node.index()).copied().unwrap_or(0) & REL_DESC_ONLY != 0
        })
    }

    #[inline]
    fn mark_changed(&mut self) {
        self.changed = true;
    }

    fn lower_attributes(&mut self, record: impl FnOnce(&mut LowerAttributesReport)) {
        self.recorder.lower_attributes(record);
    }
}

#[inline]
fn text_has_boundary_whitespace(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && trimmed.len() != text.len()
}

#[inline]
fn has_boundary_whitespace(ast: &Ast, node: NodeId) -> bool {
    matches!(ast.node(node), Node::Text(text) if text_has_boundary_whitespace(text))
}

fn content_slot_mode(ast: &Ast, parent: NodeId, slot: Slot) -> Option<ContentMode> {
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
fn is_direct_attribute_node(ast: &Ast, node: NodeId, mode: ContentMode) -> bool {
    lookup_declarative_at(ast, node, mode).is_some()
        || is_same_mode_prefix(ast, node, mode)
        || lookup_prefix_for_content_mode(ast, node, mode).is_some()
        || (mode == ContentMode::Math && has_boundary_whitespace(ast, node))
        || (is_brace_group(ast, node) && has_direct_declarative_marker(ast, node, mode))
}

// ---------------------------------------------------------------------------
// List context
// ---------------------------------------------------------------------------

/// Position of a math list, classified from the local AST shape: node kind
/// first, then the slot of an implicit group. It decides which direct children
/// end a declarative scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListKind {
    /// Root, brace groups, inline math, and scripts: only `&` and `\cr` end a
    /// scope.
    Plain,
    /// `\left...\right` content: `\middle` also ends a scope.
    Delimited,
    /// Environment body, an alignment: `\\` and row-start rules also end a
    /// scope, and `\newline` may or may not (TeX and MathJax disagree).
    EnvBody,
    /// Implicit command content argument, which may or may not be an
    /// alignment: `\\`, row-start rules, and `\newline` are uncertain.
    CommandArg,
}

/// Braket delimiters that are active at any depth inside a braket-package
/// `\Braket`, `\Set`, or `\set` argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum BraketBars {
    None,
    /// `|` is active (`\Set`, `\set`).
    Bar,
    /// `|` and `\|` are active (`\Braket`).
    BarAndDouble,
}

#[derive(Clone, Copy, Debug)]
struct ListCx {
    kind: ListKind,
    bars: BraketBars,
    /// Whether the list starts an alignment row. Infix operands never do: the
    /// parser keeps a row-start rule in the enclosing list.
    row_start: bool,
}

impl ListCx {
    const ROOT: Self = Self {
        kind: ListKind::Plain,
        bars: BraketBars::None,
        row_start: true,
    };

    const fn with_kind(self, kind: ListKind) -> Self {
        Self {
            kind,
            bars: self.bars,
            row_start: true,
        }
    }
}

/// What surrounds a slot or container list, beyond its [`ListCx`].
#[derive(Clone, Copy, Debug, Default)]
struct ListEdges {
    /// The environment whose body is the list, which may read its first nodes.
    env: Option<NodeId>,
    /// For a right infix operand, the font set at the end of the left
    /// operand, which acts as a declarative opening the list.
    lead: Option<AttrValue>,
}

impl ListEdges {
    /// The state at the start of a list whose baseline is `base`.
    fn start(self, base: AttributeState) -> AttributeState {
        AttributeState {
            math_font: self.lead.or(base.math_font),
            ..base
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Boundary {
    /// Ends the segment and restores the list baseline.
    Hard,
    /// May or may not end a scope, depending on the renderer or the enclosing
    /// command. No declarative scope is lowered across it, and no wrapper
    /// spans it.
    Uncertain,
}

fn list_kind(ast: &Ast, node: NodeId, slot: Option<Slot>, outer: ListKind) -> ListKind {
    match ast.node(node) {
        Node::Group {
            kind: GroupKind::Delimited { .. },
            ..
        } => ListKind::Delimited,
        Node::Group {
            kind: GroupKind::Implicit,
            ..
        } => match slot {
            Some(Slot::EnvBody) => ListKind::EnvBody,
            Some(Slot::Argument(_)) => ListKind::CommandArg,
            Some(Slot::InfixLeft | Slot::InfixRight) => outer,
            _ => ListKind::Plain,
        },
        _ => ListKind::Plain,
    }
}

/// Classify every direct child of a list. Only math lists have boundaries.
fn classify_list(
    ast: &Ast,
    nodes: &[NodeId],
    mode: ContentMode,
    cx: ListCx,
) -> Vec<Option<Boundary>> {
    if mode != ContentMode::Math {
        return vec![None; nodes.len()];
    }
    let mut row_start = cx.row_start;
    nodes
        .iter()
        .map(|&node| {
            let (boundary, starts_row) = classify_node(ast, node, cx.kind, cx.bars, row_start);
            if boundary.is_some() {
                row_start = starts_row;
            } else if !is_plain_whitespace_node(ast, node) {
                row_start = false;
            }
            boundary
        })
        .collect()
}

/// The boundary class of `node` in a `kind` list, and whether a rule right
/// after it starts a row.
fn classify_node(
    ast: &Ast,
    node: NodeId,
    kind: ListKind,
    bars: BraketBars,
    row_start: bool,
) -> (Option<Boundary>, bool) {
    let row_break = match kind {
        ListKind::EnvBody => Some(Boundary::Hard),
        ListKind::CommandArg => Some(Boundary::Uncertain),
        ListKind::Plain | ListKind::Delimited => None,
    };
    match ast.node(node) {
        Node::AlignmentTab => (Some(Boundary::Hard), false),
        Node::Char('|') if bars != BraketBars::None => (Some(Boundary::Uncertain), false),
        Node::Command {
            name, known: true, ..
        } => match name.as_str() {
            "cr" => (Some(Boundary::Hard), true),
            "\\" => (row_break, row_break.is_some()),
            "hline" | "hdashline" if row_start => (row_break, row_break.is_some()),
            "newline" if matches!(kind, ListKind::EnvBody | ListKind::CommandArg) => {
                (Some(Boundary::Uncertain), false)
            }
            "middle" if kind == ListKind::Delimited => (Some(Boundary::Hard), false),
            "|" if bars == BraketBars::BarAndDouble => (Some(Boundary::Uncertain), false),
            _ => (None, false),
        },
        _ => (None, false),
    }
}

/// Whether `node` could separate cells, rows, or segments in some list kind,
/// or is an infix. A source unit holding one at its top level is never split.
fn is_separator_like(ast: &Ast, node: NodeId) -> bool {
    match ast.node(node) {
        Node::AlignmentTab | Node::Infix { .. } => true,
        Node::Command {
            name, known: true, ..
        } => matches!(
            name.as_str(),
            "cr" | "\\" | "newline" | "hline" | "hdashline" | "middle"
        ),
        _ => segment_infix(ast, node).is_some(),
    }
}

fn subtree_has_bar(ast: &Ast, node: NodeId, bars: BraketBars) -> bool {
    if bars == BraketBars::None {
        return false;
    }
    ast.find(node, |found| match found {
        Node::Char('|') => true,
        Node::Command { name, .. } => bars == BraketBars::BarAndDouble && name == "|",
        _ => false,
    })
    .is_some()
}

/// The `Infix` of an infix node or of a parser segment container (an implicit
/// math group holding only an `Infix`).
fn infix_of(ast: &Ast, node: NodeId) -> Option<NodeId> {
    match ast.node(node) {
        Node::Infix { .. } => Some(node),
        _ => segment_infix(ast, node),
    }
}

fn segment_infix(ast: &Ast, node: NodeId) -> Option<NodeId> {
    match ast.node(node) {
        Node::Group {
            kind: GroupKind::Implicit,
            mode: ContentMode::Math,
            children,
        } => match children.as_slice() {
            [child] if matches!(ast.node(*child), Node::Infix { .. }) => Some(*child),
            _ => None,
        },
        _ => None,
    }
}

fn braket_bars(ast: &Ast, node: NodeId, parse_ctx: &ParseContext) -> BraketBars {
    let Node::Command {
        name, known: true, ..
    } = ast.node(node)
    else {
        return BraketBars::None;
    };
    let bars = match name.as_str() {
        "Braket" => BraketBars::BarAndDouble,
        "Set" | "set" => BraketBars::Bar,
        _ => return BraketBars::None,
    };
    let from_braket = parse_ctx
        .lookup_command(name, ContentMode::Math)
        .is_some_and(|record| record.from_packages.contains(&"braket"));
    if from_braket { bars } else { BraketBars::None }
}

// ---------------------------------------------------------------------------
// Traversal
// ---------------------------------------------------------------------------

/// Normalize the subtree at `node`, a list child, under `state`. `cx` is the
/// context of the list holding `node`.
fn visit_node(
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
            Some(entry) if entry.set.attr == Attr::MathFont => Some(entry.set.value),
            _ => font,
        }
    })
}

/// Normalize `child`, the content of a slot, under `base`.
///
/// An implicit group in an argument, environment body, or infix operand slot
/// is the slot's own list; any other content is a one-node list.
fn process_slot(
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

fn process_container(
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
        (crate::ast::ArgumentKind::Mandatory, ArgumentValue::MathContent(b), ContentMode::Math)
        | (crate::ast::ArgumentKind::Mandatory, ArgumentValue::TextContent(b), ContentMode::Text) => {
            *b
        }
        _ => return false,
    };
    let Some(entry) = lookup_prefix_at(ast, node, mode) else {
        return false;
    };
    let Some(target) = lookup_target(entry.set.attr, entry.set.value, mode) else {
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
    let bit = axis_bit(entry.set.attr);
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
        let (class, starts_row) = classify_node(ast, node, cx.kind, cx.bars, row_start);
        if class.is_some() {
            row_start = starts_row;
        } else if !is_plain_whitespace_node(ast, node) {
            row_start = false;
        }
        match class {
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
            let (class, starts_row) = classify_node(ast, node, cx.kind, cx.bars, row_start);
            if class.is_some() {
                row_start = starts_row;
            } else if !is_plain_whitespace_node(ast, node) {
                row_start = false;
            }
            match class {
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

// ---------------------------------------------------------------------------
// Collection
// ---------------------------------------------------------------------------

/// A normalized node in a list, with the state of the list at that node.
#[derive(Clone, Copy, Debug)]
struct Leaf {
    node: NodeId,
    state: AttributeState,
    /// Bits of the prefix axes that explicit attributes inside the node set for
    /// every visible atom, so an outer wrapper on that axis has no effect.
    covered: u8,
    /// An uncertain boundary or math whitespace: emitted in place, never inside
    /// a new wrapper.
    barrier: bool,
}

impl Leaf {
    const fn new(node: NodeId, state: AttributeState, covered: u8) -> Self {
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
struct Unit {
    /// State of the enclosing list before the unit.
    outer: AttributeState,
    items: Vec<Item>,
    /// Whether splicing the unit before more content would leak a value
    /// without a prefix form (see [`Unit::new`]).
    leaks: bool,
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

fn is_empty_brace_group(ast: &Ast, node: NodeId) -> bool {
    is_brace_group(ast, node) && ast.children(node).is_empty()
}

#[derive(Debug)]
enum Item {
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
fn collect(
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
        && mandatory_content_child(ast, node).is_some()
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
    (entry, child_mode): (&'static PrefixEntry, ContentMode),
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
    let body = mandatory_content_child(ast, node).expect("prefix body is attached");
    is_empty_body(ast, body)
}

fn consume_declarative(
    ast: &mut Ast,
    node: NodeId,
    state: &mut AttributeState,
    entry: &'static DeclarativeEntry,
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
fn is_frozen_unit(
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
    let mut body =
        mandatory_content_child(ast, prefix).expect("registered prefix should have a body");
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
fn group_structures_wrapper_body(ast: &Ast, group: NodeId) -> bool {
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
    entry: &'static PrefixEntry,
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
    let carried = outer.get(set.attr) != Some(set.value)
        && for_each_leaf(&items, &mut |leaf| {
            leaf.state.get(set.attr) == Some(set.value)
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
    let body = mandatory_content_child(ast, wrapper).expect("wrapper body");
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

fn record_trailing_empty_segment(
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

fn is_same_mode_prefix(ast: &Ast, node: NodeId, mode: ContentMode) -> bool {
    lookup_prefix_at(ast, node, mode).is_some() && mandatory_content_child(ast, node).is_some()
}

const fn axis_bit(attr: Attr) -> u8 {
    1 << attr as u8
}

/// Prefix axes on which explicit attributes inside `node` govern every
/// visible atom. Subtrees with an unknown or reset baseline and empty
/// subtrees cover nothing.
fn covered_axes(ast: &Ast, node: NodeId, mode: ContentMode) -> u8 {
    match ast.node(node) {
        Node::Command { .. } => {
            let Some(entry) = lookup_prefix_at(ast, node, mode) else {
                return 0;
            };
            match mandatory_content_child(ast, node) {
                Some(body) if !is_empty_body(ast, body) => {
                    axis_bit(entry.set.attr) | covered_axes(ast, body, mode)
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

// ---------------------------------------------------------------------------
// Flattening and emission
// ---------------------------------------------------------------------------

fn emit_items(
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
        if !attribute_needs_local_declarative(set.attr, set.value, mode)
            || shared
                .iter()
                .any(|other| !other.barrier && other.state.get(set.attr) != Some(set.value))
        {
            continue;
        }
        let Some(target) = lookup_target(set.attr, set.value, mode) else {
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

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn inherited_for_child_mode(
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
fn inherited_for_content_slot(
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
fn vanishes(ast: &Ast, child: NodeId, state: AttributeState, mode: ContentMode) -> bool {
    if let Some(entry) = lookup_declarative_at(ast, child, mode) {
        state.get(entry.set.attr) == Some(entry.set.value)
    } else {
        (lookup_prefix_at(ast, child, mode).is_some()
            || lookup_prefix_for_content_mode(ast, child, mode).is_some())
            && mandatory_content_child(ast, child).is_some_and(|body| is_empty_body(ast, body))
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

/// Whether the nodes before a boundary (`before`, nearest first) would read
/// the nodes after it (`after`) as arguments, or `env` would read them when
/// nothing precedes. What follows `after` is not known.
fn capture_hazard<'a>(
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
fn is_empty_body(ast: &Ast, body: NodeId) -> bool {
    is_brace_group(ast, body)
        && match ast.children(body) {
            [] => true,
            [child] => is_empty_body(ast, *child),
            _ => false,
        }
}

fn has_direct_declarative_marker(ast: &Ast, group: NodeId, mode: ContentMode) -> bool {
    ast.children(group)
        .iter()
        .any(|child| lookup_declarative_at(ast, *child, mode).is_some())
}

fn is_brace_group(ast: &Ast, node: NodeId) -> bool {
    matches!(
        ast.node(node),
        Node::Group {
            kind: GroupKind::Explicit | GroupKind::Implicit,
            ..
        }
    )
}

fn next_after_unknown(ast: &Ast, node: NodeId, after_unknown: bool) -> bool {
    is_unknown_command(ast, node)
        || (after_unknown && (is_brace_group(ast, node) || is_plain_whitespace_node(ast, node)))
}

fn mandatory_content_child(ast: &Ast, node: NodeId) -> Option<NodeId> {
    let mut found = None;
    for argument in ast.arg_slots(node).iter().flatten() {
        if !matches!(argument.kind, crate::ast::ArgumentKind::Mandatory) {
            continue;
        }
        let child = match argument.value {
            ArgumentValue::MathContent(child)
            | ArgumentValue::TextContent(child)
            | ArgumentValue::OperatorNameContent(child) => child,
            _ => continue,
        };
        if found.replace(child).is_some() {
            return None;
        }
    }
    found
}

fn empty_implicit_group(ast: &mut Ast, mode: ContentMode) -> NodeId {
    ast.new_node(Node::Group {
        children: Vec::new(),
        kind: GroupKind::Implicit,
        mode,
    })
}

/// True when the canonical target for this value has no prefix wrapper.
///
/// The decision comes from `data.yaml` via [`lookup_target`]. A missing target
/// also keeps the scope: the value cannot be handed to a self-contained wrapper.
fn attribute_needs_local_declarative(attr: Attr, value: AttrValue, mode: ContentMode) -> bool {
    match lookup_target(attr, value, mode) {
        Some(target) => target.prefix.is_none(),
        None => true,
    }
}

fn is_plain_whitespace_node(ast: &Ast, node: NodeId) -> bool {
    matches!(ast.node(node), Node::Text(text) if text.chars().all(char::is_whitespace))
}

fn push_split_text_boundary_whitespace(
    ast: &mut Ast,
    node: NodeId,
    pass: &mut Pass<'_>,
    out: &mut Vec<NodeId>,
) {
    let Node::Text(text) = ast.node(node) else {
        out.push(node);
        return;
    };
    let leading_len = text.len() - text.trim_start_matches(char::is_whitespace).len();
    let trailing_start = text.trim_end_matches(char::is_whitespace).len();
    let has_middle = leading_len < trailing_start;
    let has_leading = leading_len > 0;
    let has_trailing = trailing_start < text.len();

    if !has_middle || (!has_leading && !has_trailing) {
        out.push(node);
        return;
    }

    let leading = has_leading.then(|| crate::ast::AstStr::from(&text[..leading_len]));
    let middle = crate::ast::AstStr::from(&text[leading_len..trailing_start]);
    let trailing = has_trailing.then(|| crate::ast::AstStr::from(&text[trailing_start..]));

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
// ---------------------------------------------------------------------------
// Lookups
// ---------------------------------------------------------------------------

struct ModeIndexedEntry<T: 'static> {
    math: Option<&'static T>,
    text: Option<&'static T>,
}

impl<T: 'static> Default for ModeIndexedEntry<T> {
    fn default() -> Self {
        Self {
            math: None,
            text: None,
        }
    }
}

impl<T: 'static> ModeIndexedEntry<T> {
    fn get(&self, mode: ContentMode) -> Option<&'static T> {
        match mode {
            ContentMode::Math => self.math,
            ContentMode::Text => self.text,
        }
    }

    fn set(&mut self, mode: ContentMode, entry: &'static T) {
        let slot = match mode {
            ContentMode::Math => &mut self.math,
            ContentMode::Text => &mut self.text,
        };
        debug_assert!(slot.is_none());
        *slot = Some(entry);
    }
}

struct LookupTables {
    declaratives: SymbolIndex<ModeIndexedEntry<DeclarativeEntry>>,
    prefixes: SymbolIndex<ModeIndexedEntry<PrefixEntry>>,
    targets: FxHashMap<AttributeSet, &'static generated::AttributeTargetEntry>,
}

fn lookup_tables() -> &'static LookupTables {
    static TABLES: OnceLock<LookupTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut declaratives: FxHashMap<&'static str, ModeIndexedEntry<DeclarativeEntry>> =
            FxHashMap::default();
        for entry in generated::DECLARATIVES {
            declaratives
                .entry(entry.name)
                .or_default()
                .set(entry.allowed_mode, entry);
        }

        let mut prefixes: FxHashMap<&'static str, ModeIndexedEntry<PrefixEntry>> =
            FxHashMap::default();
        for entry in generated::PREFIXES {
            prefixes
                .entry(entry.name)
                .or_default()
                .set(entry.allowed_mode, entry);
        }

        let mut targets: FxHashMap<AttributeSet, &'static generated::AttributeTargetEntry> =
            FxHashMap::default();
        for entry in generated::ATTRIBUTE_TARGETS {
            let prev = targets.insert(AttributeSet::new(entry.attr, entry.value), entry);
            debug_assert!(prev.is_none());
        }

        LookupTables {
            declaratives: SymbolIndex::from_map(declaratives),
            prefixes: SymbolIndex::from_map(prefixes),
            targets,
        }
    })
}

fn lookup_declarative_at(
    ast: &Ast,
    node_id: NodeId,
    mode: ContentMode,
) -> Option<&'static DeclarativeEntry> {
    let Node::Declarative { name, args } = ast.node(node_id) else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    lookup_declarative(mode, name)
}

/// Names of the math-mode declaratives this phase consumes, such as `Large`.
pub(crate) fn declarative_names() -> impl Iterator<Item = &'static str> {
    generated::DECLARATIVES
        .iter()
        .filter(|entry| entry.allowed_mode == ContentMode::Math)
        .map(|entry| entry.name)
}

/// Names of the math-mode prefix wrappers this phase consumes, such as
/// `mathbf`.
pub(crate) fn prefix_names() -> impl Iterator<Item = &'static str> {
    generated::PREFIXES
        .iter()
        .filter(|entry| entry.allowed_mode == ContentMode::Math)
        .map(|entry| entry.name)
}

#[inline]
fn lookup_declarative(
    mode: ContentMode,
    name: &crate::ast::NodeName,
) -> Option<&'static DeclarativeEntry> {
    lookup_tables()
        .declaratives
        .get(name)
        .and_then(|slot| slot.get(mode))
}

#[inline]
fn lookup_prefix_at(ast: &Ast, node_id: NodeId, mode: ContentMode) -> Option<&'static PrefixEntry> {
    let Node::Command { name, .. } = ast.node(node_id) else {
        return None;
    };
    lookup_tables()
        .prefixes
        .get(name)
        .and_then(|slot| slot.get(mode))
}

fn lookup_prefix_for_content_mode(
    ast: &Ast,
    node_id: NodeId,
    parent_mode: ContentMode,
) -> Option<(&'static PrefixEntry, ContentMode)> {
    let child_mode = mandatory_content_child_mode(ast, node_id)?;
    if child_mode == parent_mode {
        return None;
    }
    lookup_prefix_at(ast, node_id, child_mode).map(|entry| (entry, child_mode))
}

fn mandatory_content_child_mode(ast: &Ast, node: NodeId) -> Option<ContentMode> {
    let mut found = None;
    for argument in ast.arg_slots(node).iter().flatten() {
        if !matches!(argument.kind, crate::ast::ArgumentKind::Mandatory) {
            continue;
        }
        let child_mode = match argument.value {
            ArgumentValue::MathContent(_) | ArgumentValue::OperatorNameContent(_) => {
                ContentMode::Math
            }
            ArgumentValue::TextContent(_) => ContentMode::Text,
            _ => continue,
        };
        if found.replace(child_mode).is_some() {
            return None;
        }
    }
    found
}

fn lookup_target(attr: Attr, value: AttrValue, mode: ContentMode) -> Option<&'static ModeTarget> {
    lookup_tables()
        .targets
        .get(&AttributeSet::new(attr, value))
        .and_then(|entry| match mode {
            ContentMode::Math => entry.math.as_ref(),
            ContentMode::Text => entry.text.as_ref(),
        })
}

fn new_declarative_node(ast: &mut Ast, command: CommandRef) -> NodeId {
    ast.new_node(Node::Declarative {
        name: command.name.into(),
        args: Vec::new(),
    })
}

fn new_wrapper_node(ast: &mut Ast, command: CommandRef, body: NodeId, mode: ContentMode) -> NodeId {
    ast.new_node(Node::Command {
        name: command.name.into(),
        args: vec![mandatory_content_slot(body, mode)],
        known: true,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        Attr, AttrValue, AttributeSet, AttributeState, MathFontValue, SizeValue, TextFamily,
        TextSeries, TextShape,
    };
    use crate::ast::ContentMode;

    #[test]
    fn skipping_irrelevant_subtrees_matches_full_traversal() {
        use super::*;
        let parser =
            crate::parse::ParseContext::from_packages(&texform_knowledge::packages::IMPORT_ORDER);
        for source in phase_cases::combinations() {
            let Ok((document, _)) = parser
                .parse(&source, &crate::parse::ParseConfig::default())
                .try_into_document()
            else {
                continue;
            };
            let mut fast = Ast::from_syntax_root(&document.to_syntax());
            let mut full = fast.clone();
            let before = fast.to_syntax_root();
            let mut fast_recorder = ReportRecorder::collecting();
            let changed = run(
                &mut fast,
                &parser,
                &LowerAttributesConfig::ENABLED,
                &mut fast_recorder,
            );
            let root = full.root();
            let mut full_recorder = ReportRecorder::collecting();
            let mut edges_buf = Vec::new();
            let mut nodes_buf = Vec::new();
            visit_node(
                &mut full,
                root,
                AttributeState::default(),
                ContentMode::Math,
                ListCx::ROOT,
                &mut Pass {
                    relevant: None,
                    has_declaratives: true,
                    parse_ctx: &parser,
                    recorder: &mut full_recorder,
                    edges_buf: &mut edges_buf,
                    nodes_buf: &mut nodes_buf,
                    changed: false,
                    unsettled: false,
                },
            );
            let fast_after = fast.to_syntax_root();
            assert_eq!(fast_after, full.to_syntax_root(), "{source}");
            assert_eq!(
                fast_recorder.into_report().lower_attributes,
                full_recorder.into_report().lower_attributes,
                "report mismatch for {source}"
            );
            assert!(
                changed || before == fast_after,
                "returned false despite mutating AST for {source}"
            );
        }
    }

    #[test]
    fn run_returns_false_on_unrelated_trees() {
        use super::*;
        let parser =
            crate::parse::ParseContext::from_packages(&["base", "ams", "physics", "textmacros"]);
        for source in [
            r"x + y",
            r"\frac{a}{b}",
            r"x_i^2 + e^k",
            r"\sum_{i=1}^n x_i",
            r"\text{ and }",
            r"\begin{array}{cc} a & b \end{array}",
        ] {
            let (document, _) = parser
                .parse(source, &crate::parse::ParseConfig::default())
                .try_into_document()
                .unwrap_or_else(|_| panic!("should parse: {source}"));
            let mut ast = Ast::from_syntax_root(&document.to_syntax());
            let before = ast.to_syntax_root();
            let changed = run(
                &mut ast,
                &parser,
                &LowerAttributesConfig::ENABLED,
                &mut ReportRecorder::disabled(),
            );
            assert!(!changed, "expected no change for unrelated {source}");
            assert_eq!(ast.to_syntax_root(), before, "{source}");
        }
    }

    #[test]
    fn attribute_state_set_returns_false_on_repeat() {
        let mut state = AttributeState::default();
        let bold = AttributeSet {
            attr: Attr::MathFont,
            value: AttrValue::MathFont(MathFontValue("VARIANT.BOLD")),
        };

        assert!(state.set(bold));
        assert!(!state.set(bold));
        assert_eq!(state.get(Attr::MathFont), Some(bold.value));
    }

    #[test]
    fn attribute_state_diff_axes_uses_mode_specific_order() {
        let inherited = AttributeState::default();
        let mut state = AttributeState::default();
        state.set(AttributeSet {
            attr: Attr::MathStyle,
            value: AttrValue::Style(super::StyleValue {
                letter: "D",
                display: true,
                level: 0,
            }),
        });
        state.set(AttributeSet {
            attr: Attr::MathFont,
            value: AttrValue::MathFont(MathFontValue("VARIANT.BOLD")),
        });
        state.set(AttributeSet {
            attr: Attr::TextFamily,
            value: AttrValue::TextFamily(TextFamily::Roman),
        });
        state.set(AttributeSet {
            attr: Attr::TextShape,
            value: AttrValue::TextShape(TextShape::Italic),
        });
        state.set(AttributeSet {
            attr: Attr::TextSeries,
            value: AttrValue::TextSeries(TextSeries::Bold),
        });

        assert_eq!(
            state.diff_axes(inherited, ContentMode::Math).as_slice(),
            &[Attr::MathFont, Attr::MathStyle]
        );
        assert_eq!(
            state.diff_axes(inherited, ContentMode::Text).as_slice(),
            &[Attr::TextShape, Attr::TextSeries, Attr::TextFamily]
        );
    }

    #[test]
    fn attribute_state_mode_reset_preserves_other_mode() {
        let mut state = AttributeState::default();
        state.set(AttributeSet {
            attr: Attr::MathSize,
            value: AttrValue::Size(SizeValue(120)),
        });
        state.set(AttributeSet {
            attr: Attr::TextSize,
            value: AttrValue::Size(SizeValue(85)),
        });
        state.set(AttributeSet {
            attr: Attr::TextShape,
            value: AttrValue::TextShape(TextShape::Italic),
        });

        let math_reset = state.with_mode_reset(ContentMode::Math);
        assert_eq!(math_reset.get(Attr::MathSize), None);
        assert_eq!(
            math_reset.get(Attr::TextSize),
            Some(AttrValue::Size(SizeValue(85)))
        );
        assert_eq!(
            math_reset.get(Attr::TextShape),
            Some(AttrValue::TextShape(TextShape::Italic))
        );

        let text_reset = state.with_mode_reset(ContentMode::Text);
        assert_eq!(
            text_reset.get(Attr::MathSize),
            Some(AttrValue::Size(SizeValue(120)))
        );
        assert_eq!(text_reset.get(Attr::TextSize), None);
        assert_eq!(text_reset.get(Attr::TextShape), None);
    }
}

#[cfg(test)]
#[path = "../../tests/support/phase_cases.rs"]
mod phase_cases;
