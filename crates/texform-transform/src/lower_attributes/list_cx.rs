//! List context and boundary classification for declarative-scope lowering.

use super::helpers::is_plain_whitespace_node;
use super::model::{AttrValue, AttributeState};
use crate::ast::{Ast, ContentMode, GroupKind, Node, NodeId, Slot};
use crate::parse::ParseContext;

/// Position of a math list, classified from the local AST shape: node kind
/// first, then the slot of an implicit group. It decides which direct children
/// end a declarative scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListKind {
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
pub(super) enum BraketBars {
    None,
    /// `|` is active (`\Set`, `\set`).
    Bar,
    /// `|` and `\|` are active (`\Braket`).
    BarAndDouble,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ListCx {
    pub(super) kind: ListKind,
    pub(super) bars: BraketBars,
    /// Whether the list starts an alignment row. Infix operands never do: the
    /// parser keeps a row-start rule in the enclosing list.
    pub(super) row_start: bool,
}

impl ListCx {
    pub(super) const ROOT: Self = Self {
        kind: ListKind::Plain,
        bars: BraketBars::None,
        row_start: true,
    };

    pub(super) const fn with_kind(self, kind: ListKind) -> Self {
        Self {
            kind,
            bars: self.bars,
            row_start: true,
        }
    }
}

/// What surrounds a slot or container list, beyond its [`ListCx`].
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ListEdges {
    /// The environment whose body is the list, which may read its first nodes.
    pub(super) env: Option<NodeId>,
    /// For a right infix operand, the font set at the end of the left
    /// operand, which acts as a declarative opening the list.
    pub(super) lead: Option<AttrValue>,
}

impl ListEdges {
    /// The state at the start of a list whose baseline is `base`.
    pub(super) fn start(self, base: AttributeState) -> AttributeState {
        AttributeState {
            math_font: self.lead.or(base.math_font),
            ..base
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Boundary {
    /// Ends the segment and restores the list baseline.
    Hard,
    /// May or may not end a scope, depending on the renderer or the enclosing
    /// command. No declarative scope is lowered across it, and no wrapper
    /// spans it.
    Uncertain,
}

pub(super) fn list_kind(ast: &Ast, node: NodeId, slot: Option<Slot>, outer: ListKind) -> ListKind {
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

/// Classify `node` in a math list and advance `row_start`.
#[inline]
pub(super) fn classify_step(
    ast: &Ast,
    node: NodeId,
    cx: ListCx,
    row_start: &mut bool,
) -> Option<Boundary> {
    let (boundary, starts_row) = classify_node(ast, node, cx.kind, cx.bars, *row_start);
    if boundary.is_some() {
        *row_start = starts_row;
    } else if !is_plain_whitespace_node(ast, node) {
        *row_start = false;
    }
    boundary
}

/// Classify every direct child of a list. Only math lists have boundaries.
pub(super) fn classify_list(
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
        .map(|&node| classify_step(ast, node, cx, &mut row_start))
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
pub(super) fn is_separator_like(ast: &Ast, node: NodeId) -> bool {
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

pub(super) fn subtree_has_bar(ast: &Ast, node: NodeId, bars: BraketBars) -> bool {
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
pub(super) fn infix_of(ast: &Ast, node: NodeId) -> Option<NodeId> {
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

pub(super) fn braket_bars(ast: &Ast, node: NodeId, parse_ctx: &ParseContext) -> BraketBars {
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
