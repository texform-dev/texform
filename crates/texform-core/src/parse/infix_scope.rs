//! Whole-tree audit that no infix operand crosses a list boundary.
//!
//! Local document conformance only checks that an `Infix` is the sole child of
//! its container, so an operand that directly holds a boundary of the list the
//! `Infix` belongs to is invisible to it. This audit recovers each list's kind
//! from node kinds and slots, mirroring the parser's syntactic positions: math
//! roots, explicit groups, and inline math are plain lists, `\left...\right`
//! groups are delimited lists, and environment bodies and content arguments
//! are row-breaking lists. A segment container (an implicit group whose sole
//! child is an `Infix`) is transparent, and its left operand starts where the
//! segment starts.
//!
//! The audit shares the boundary classification table
//! ([`MathBoundaryKind::for_command`]) with the parser, so it guards operand
//! placement and slot-derived list kinds, not the table itself.

use std::fmt::Write;

use texform_interface::syntax_node::{
    ArgumentSlot, ArgumentValue, ContentMode, GroupKind, SyntaxNode,
};

use super::grammar::{MathBoundaryKind, MathListKind};

/// An infix operand that directly holds a boundary of its list.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfixScopeViolation {
    /// Document node path of the boundary inside the operand.
    pub path: String,
    pub message: String,
}

/// Check that no `Infix` operand directly contains a boundary of the math
/// list holding the `Infix`. Intended for tests and corpus audits.
#[doc(hidden)]
pub fn check_no_crossing_infix_boundaries(
    root: &SyntaxNode,
) -> Result<(), Vec<InfixScopeViolation>> {
    let mut audit = Audit::default();
    audit.visit(root);
    if audit.violations.is_empty() {
        Ok(())
    } else {
        Err(audit.violations)
    }
}

/// One step of a document node path (`child.N`, `arg.N.content`, or a named
/// slot such as `body` or `left`).
#[derive(Clone, Copy)]
enum Slot {
    Child(usize),
    Arg(usize),
    Named(&'static str),
}

#[derive(Default)]
struct Audit {
    path: Vec<Slot>,
    violations: Vec<InfixScopeViolation>,
}

impl Audit {
    fn within(&mut self, slot: Slot, f: impl FnOnce(&mut Self)) {
        self.path.push(slot);
        f(self);
        self.path.pop();
    }

    fn visit(&mut self, node: &SyntaxNode) {
        match node {
            SyntaxNode::Root { children, .. } | SyntaxNode::Group { children, .. } => {
                let list_kind = match node {
                    SyntaxNode::Group {
                        kind: GroupKind::Delimited { .. },
                        ..
                    } => MathListKind::Delimited,
                    _ => MathListKind::Plain,
                };
                self.scan(children, list_kind, true, None);
            }
            SyntaxNode::Command { args, .. } | SyntaxNode::Declarative { args, .. } => {
                self.args(args);
            }
            SyntaxNode::Environment { args, body, .. } => {
                self.args(args);
                self.within(Slot::Named("body"), |a| {
                    a.slot(body, MathListKind::RowBreaking, true, None)
                });
            }
            // Conforming trees reach an `Infix` only as a list member; keep a
            // stray one checked as the sole member of a plain list.
            SyntaxNode::Infix { .. } => self.infix(node, MathListKind::Plain, true),
            SyntaxNode::Scripted {
                base,
                subscript,
                superscript,
            } => {
                self.within(Slot::Named("base"), |a| a.visit(base));
                for (slot, script) in [
                    (Slot::Named("sub"), subscript),
                    (Slot::Named("sup"), superscript),
                ] {
                    if let Some(script) = script {
                        self.within(slot, |a| a.visit(script));
                    }
                }
            }
            _ => {}
        }
    }

    fn args(&mut self, args: &[ArgumentSlot]) {
        for (index, arg) in args.iter().enumerate() {
            if let Some(
                ArgumentValue::MathContent(content)
                | ArgumentValue::TextContent(content)
                | ArgumentValue::OperatorNameContent(content),
            ) = arg.as_ref().map(|arg| &arg.value)
            {
                self.within(Slot::Arg(index), |a| {
                    a.slot(content, MathListKind::RowBreaking, true, None)
                });
            }
        }
    }

    /// Visit the list held by a content slot: an implicit group holds the
    /// list, and any other node is the sole member of a collapsed list.
    fn slot(
        &mut self,
        node: &SyntaxNode,
        list_kind: MathListKind,
        at_row_start: bool,
        operand_of: Option<&str>,
    ) {
        match node {
            SyntaxNode::Group {
                kind: GroupKind::Implicit,
                children,
                ..
            } => self.scan(children, list_kind, at_row_start, operand_of),
            _ => {
                self.member(node, list_kind, at_row_start, operand_of);
            }
        }
    }

    /// Walk the members of a `list_kind` list, tracking row starts as the
    /// parser does. With `operand_of` set, the members form an operand of that
    /// infix and every boundary among them is a violation.
    fn scan(
        &mut self,
        items: &[SyntaxNode],
        list_kind: MathListKind,
        mut at_row_start: bool,
        operand_of: Option<&str>,
    ) {
        for (index, item) in items.iter().enumerate() {
            self.within(Slot::Child(index), |a| {
                at_row_start = a.member(item, list_kind, at_row_start, operand_of);
            });
        }
    }

    /// Visit one list member and return the row-start state after it.
    fn member(
        &mut self,
        item: &SyntaxNode,
        list_kind: MathListKind,
        at_row_start: bool,
        operand_of: Option<&str>,
    ) -> bool {
        let boundary = match item {
            SyntaxNode::AlignmentTab => Some(MathBoundaryKind::AlignmentTab),
            SyntaxNode::Command {
                name, known: true, ..
            } => MathBoundaryKind::for_command(name, list_kind, at_row_start),
            _ => None,
        };
        if let Some(boundary) = boundary {
            if let Some(infix) = operand_of {
                self.violation(format!("operand of `\\{infix}` contains a list boundary"));
            }
            self.visit(item);
            return boundary.starts_row();
        }
        match item {
            SyntaxNode::Infix { .. } if operand_of.is_none() => {
                self.infix(item, list_kind, at_row_start);
            }
            SyntaxNode::Group {
                mode: ContentMode::Math,
                kind: GroupKind::Implicit,
                children,
            } if operand_of.is_none()
                && matches!(children.as_slice(), [SyntaxNode::Infix { .. }]) =>
            {
                self.within(Slot::Child(0), |a| {
                    a.infix(&children[0], list_kind, at_row_start);
                });
            }
            _ => self.visit(item),
        }
        false
    }

    fn infix(&mut self, node: &SyntaxNode, list_kind: MathListKind, at_segment_start: bool) {
        let SyntaxNode::Infix {
            name,
            args,
            left,
            right,
        } = node
        else {
            unreachable!("callers pass Infix nodes")
        };
        self.args(args);
        for (slot, operand, at_row_start) in [
            (Slot::Named("left"), left, at_segment_start),
            (Slot::Named("right"), right, false),
        ] {
            self.within(slot, |a| {
                a.slot(operand, list_kind, at_row_start, Some(name))
            });
        }
    }

    fn violation(&mut self, message: String) {
        let mut path = "root".to_owned();
        for slot in &self.path {
            let _ = match slot {
                Slot::Child(index) => write!(path, ".child.{index}"),
                Slot::Arg(index) => write!(path, ".arg.{index}.content"),
                Slot::Named(name) => write!(path, ".{name}"),
            };
        }
        self.violations.push(InfixScopeViolation { path, message });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(name: &str) -> SyntaxNode {
        SyntaxNode::Command {
            name: name.to_owned(),
            args: Vec::new(),
            known: true,
        }
    }

    fn group(kind: GroupKind, children: Vec<SyntaxNode>) -> SyntaxNode {
        SyntaxNode::Group {
            mode: ContentMode::Math,
            kind,
            children,
        }
    }

    fn over(left: SyntaxNode, right: SyntaxNode) -> SyntaxNode {
        SyntaxNode::Infix {
            name: "over".to_owned(),
            args: Vec::new(),
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    fn env(children: Vec<SyntaxNode>) -> SyntaxNode {
        SyntaxNode::Root {
            mode: ContentMode::Math,
            children: vec![SyntaxNode::Environment {
                name: "matrix".to_owned(),
                args: Vec::new(),
                known: true,
                body: Box::new(group(GroupKind::Implicit, children)),
            }],
        }
    }

    fn implicit(children: Vec<SyntaxNode>) -> SyntaxNode {
        group(GroupKind::Implicit, children)
    }

    fn violation_paths(root: &SyntaxNode) -> Vec<String> {
        check_no_crossing_infix_boundaries(root)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|violation| violation.path)
            .collect()
    }

    #[test]
    fn crossing_infixes_are_detected_in_both_shapes_but_pass_local_conformance() {
        let a = || SyntaxNode::Char('a');
        let b = || SyntaxNode::Char('b');
        let c = || SyntaxNode::Char('c');
        let delimited = |children| SyntaxNode::Root {
            mode: ContentMode::Math,
            children: vec![group(
                GroupKind::Delimited {
                    left: texform_interface::syntax_node::Delimiter::Char('('),
                    right: texform_interface::syntax_node::Delimiter::Char(')'),
                },
                children,
            )],
        };
        let cases = [
            // Boundary-free list shape: the operand swallowed the boundary.
            (
                env(vec![over(
                    a(),
                    implicit(vec![b(), SyntaxNode::AlignmentTab, c()]),
                )]),
                "root.child.0.body.child.0.right.child.1",
            ),
            (
                env(vec![over(a(), implicit(vec![b(), cmd("\\"), c()]))]),
                "root.child.0.body.child.0.right.child.1",
            ),
            (
                env(vec![over(implicit(vec![cmd("hline"), a()]), b())]),
                "root.child.0.body.child.0.left.child.0",
            ),
            (
                delimited(vec![over(a(), implicit(vec![b(), cmd("middle"), c()]))]),
                "root.child.0.child.0.right.child.1",
            ),
            // Segment container shape: a later segment swallowed the boundary.
            (
                env(vec![
                    a(),
                    SyntaxNode::AlignmentTab,
                    implicit(vec![over(
                        b(),
                        implicit(vec![c(), SyntaxNode::AlignmentTab]),
                    )]),
                ]),
                "root.child.0.body.child.2.child.0.right.child.1",
            ),
            (
                env(vec![
                    a(),
                    cmd("\\"),
                    implicit(vec![over(implicit(vec![cmd("hline"), b()]), c())]),
                ]),
                "root.child.0.body.child.2.child.0.left.child.0",
            ),
            (
                env(vec![
                    implicit(vec![over(a(), implicit(vec![b(), cmd("\\"), c()]))]),
                    SyntaxNode::AlignmentTab,
                ]),
                "root.child.0.body.child.0.child.0.right.child.1",
            ),
            (
                delimited(vec![
                    a(),
                    cmd("middle"),
                    implicit(vec![over(b(), implicit(vec![c(), cmd("middle"), a()]))]),
                ]),
                "root.child.0.child.2.child.0.right.child.1",
            ),
        ];
        for (index, (root, path)) in cases.iter().enumerate() {
            assert_eq!(violation_paths(root), [*path], "{root:?}");
            // Cell-only cases are complete documents: local conformance
            // still accepts them, which is why this audit exists.
            if matches!(index, 0 | 4) {
                crate::document::Document::from_syntax(root)
                    .expect("local conformance does not see crossing operands");
            }
        }
    }

    #[test]
    fn non_boundaries_inside_operands_are_accepted() {
        let a = || SyntaxNode::Char('a');
        let b = || SyntaxNode::Char('b');
        let plain_row_break = SyntaxNode::Root {
            mode: ContentMode::Math,
            children: vec![over(a(), implicit(vec![b(), cmd("\\"), a()]))],
        };
        let mid_cell_rule = env(vec![over(implicit(vec![a(), cmd("hline"), b()]), a())]);
        let newline = env(vec![over(a(), implicit(vec![b(), cmd("newline"), a()]))]);
        let unknown = env(vec![over(
            a(),
            implicit(vec![
                b(),
                SyntaxNode::Command {
                    name: "\\".to_owned(),
                    args: Vec::new(),
                    known: false,
                },
                a(),
            ]),
        )]);
        for root in [plain_row_break, mid_cell_rule, newline, unknown] {
            assert_eq!(
                check_no_crossing_infix_boundaries(&root),
                Ok(()),
                "{root:?}"
            );
        }
    }
}
