//! Lower attribute-scope commands to explicit prefix / declarative form.
//!
//! Registered declaratives and prefix wrappers come from `table.rs`. An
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

mod collect;
mod emit;
mod helpers;
mod list_cx;
mod model;
mod table;
mod traverse;

pub use model::{
    Attr, AttrValue, AttributeFormCounts, AttributeSet, AttributeStat, LowerAttributesReport,
    MathFontValue, SizeValue, StyleValue, TextFamily, TextSeries, TextShape,
};
pub(crate) use table::{declarative_names, prefix_names};

use crate::ast::{Ast, CandidateKind, ContentMode, Node, NodeId, Slot};
use crate::engine::TransformScratch;
use crate::parse::ParseContext;
use crate::report::ReportRecorder;

use helpers::text_has_boundary_whitespace;
use list_cx::ListCx;
use model::AttributeState;
use table::lookup_tables;
use traverse::visit_node;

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
    let mut scratch = TransformScratch::default();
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
    scratch: &mut TransformScratch,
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
    scratch: &mut TransformScratch,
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
    let _ = ast.try_for_each_candidate(CandidateKind::NamedOrText, |id, node| {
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

pub(super) struct Pass<'a> {
    // Dense slot-indexed bitset (`Some(slice)` skips subtrees outside `slice`; `None` visits all in tests).
    relevant: Option<&'a [u8]>,
    /// Whether the AST contains any registered declarative node (or `true` when
    /// running the full-traversal test path without pre-marking).
    pub(super) has_declaratives: bool,
    pub(super) parse_ctx: &'a ParseContext,
    pub(super) recorder: &'a mut ReportRecorder,
    pub(super) edges_buf: &'a mut Vec<(NodeId, Slot)>,
    pub(super) nodes_buf: &'a mut Vec<NodeId>,
    changed: bool,
    /// The pass emitted a shape that the next pass may still normalize, so
    /// `run` repeats it.
    pub(super) unsettled: bool,
}

impl Pass<'_> {
    #[inline]
    pub(super) fn is_relevant(&self, node: NodeId) -> bool {
        self.relevant.is_none_or(|relevant| {
            relevant.get(node.index()).copied().unwrap_or(0) & REL_SELF_OR_DESC != 0
        })
    }

    #[inline]
    pub(super) fn has_relevant_descendant(&self, node: NodeId) -> bool {
        self.relevant.is_none_or(|relevant| {
            relevant.get(node.index()).copied().unwrap_or(0) & REL_DESC_ONLY != 0
        })
    }

    #[inline]
    pub(super) fn mark_changed(&mut self) {
        self.changed = true;
    }

    pub(super) fn lower_attributes(&mut self, record: impl FnOnce(&mut LowerAttributesReport)) {
        self.recorder.lower_attributes(record);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipping_irrelevant_subtrees_matches_full_traversal() {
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
}

#[cfg(test)]
#[path = "../../tests/support/phase_cases.rs"]
mod phase_cases;
