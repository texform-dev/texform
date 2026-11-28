//! Math-mode content loop, infix tails, scripts/primes, and math atom dispatch.

use std::ops::Range;

use texform_interface::syntax_node::{ContentMode, GroupKind, SyntaxNode};

use crate::knowledge::CommandKind;
use crate::lexer::Token;
use crate::parse::cursor::token_as_literal_char;
use crate::parse::diagnostics;
use crate::parse::parser::{MathStop, PResult, RecoveryHint, TokenParser, is_math_hard_stop};
use crate::parse::result::Span;
use crate::parse::tree::{self, ParsedNode, SpanTree};

/// Tracks how a math item's superscript was built to detect double-exponent errors.
///
/// Primes (`f'`) and an explicit caret (`^`) may be combined once (`f'^2`),
/// whereas a second explicit caret or a prime run after an explicit caret or
/// intervening subscript (`f'_a'`) is a double-exponent error.
enum SupState {
    Prime {
        node: ParsedNode,
        token_range: Range<usize>,
    },
    Explicit(ParsedNode),
    Mixed(ParsedNode),
}

/// Tokens that can never begin a script operand. `]` and `&` are valid math
/// atoms and therefore are not operand boundaries.
#[inline]
fn is_script_operand_boundary(token: Option<Token<'_>>) -> bool {
    is_math_hard_stop(token, MathStop::Default)
        || matches!(
            token,
            Some(Token::Superscript | Token::Subscript | Token::Prime(_))
        )
}

/// Returns `true` when `node` separates cells, rows, or delimited segments
/// (`&`, `\\`, `\cr`, `\newline`, and known `\middle`, `\hline`,
/// `\hdashline`). Separators never bind following scripts, wherever they
/// appear in a list, so a script after them starts an empty-base item.
#[inline]
fn is_cell_separator(node: &SyntaxNode) -> bool {
    match node {
        SyntaxNode::AlignmentTab => true,
        SyntaxNode::Command { name, known, .. } => match name.as_str() {
            "\\" | "cr" | "newline" => true,
            "middle" | "hline" | "hdashline" => *known,
            _ => false,
        },
        _ => false,
    }
}

/// Syntactic position of a math list, which decides the list boundaries that
/// end an infix scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MathListKind {
    /// Formula root, brace groups, and inline math: only `&` and `\cr` split
    /// the list, because `\\` outside an alignment is a line break penalty.
    Plain,
    /// Environment bodies and command content arguments, which may hold
    /// alignment rows: `\\` and row-start rules also split the list.
    RowBreaking,
    /// `\left...\right` content: `\middle` also splits the list.
    Delimited,
}

/// List boundary recognized by [`TokenParser::is_math_boundary`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MathBoundaryKind {
    AlignmentTab,
    Cr,
    RowBreak,
    RowRule,
    Middle,
}

impl MathBoundaryKind {
    /// Whether a rule command right after this boundary is a row-start rule.
    #[inline]
    pub(crate) fn starts_row(self) -> bool {
        matches!(self, Self::RowBreak | Self::Cr | Self::RowRule)
    }

    /// Classify a math command named `name` as a boundary of a `list_kind`
    /// list. Callers must also require the command to be known in math mode.
    pub(crate) fn for_command(
        name: &str,
        list_kind: MathListKind,
        at_row_start: bool,
    ) -> Option<Self> {
        Some(match (name, list_kind) {
            ("cr", _) => Self::Cr,
            ("\\", MathListKind::RowBreaking) => Self::RowBreak,
            ("hline" | "hdashline", MathListKind::RowBreaking) if at_row_start => Self::RowRule,
            ("middle", MathListKind::Delimited) => Self::Middle,
            _ => return None,
        })
    }
}

/// Wrap a segment's `Infix` in the segment container: an implicit math group
/// whose sole child is the `Infix`, spanning exactly the `Infix`.
fn wrap_segment_infix(infix: ParsedNode) -> ParsedNode {
    let span = infix.span;
    let (node, tree) = infix.into_span_tree();
    ParsedNode::with_kids(
        SyntaxNode::Group {
            mode: ContentMode::Math,
            kind: GroupKind::Implicit,
            children: vec![node],
        },
        span,
        vec![tree],
    )
}

/// Empty implicit group used as a synthetic script base at byte offset `pos`.
#[inline]
fn empty_script_base(pos: usize) -> ParsedNode {
    ParsedNode::leaf(SyntaxNode::empty_group(ContentMode::Math), Span::point(pos))
}

/// Assemble a [`SyntaxNode::Scripted`] node with `[base, subscript?, superscript?]`
/// child span ordering.
fn fold_scripted(
    base: ParsedNode,
    subscript: Option<ParsedNode>,
    superscript: Option<ParsedNode>,
    span: Span,
) -> ParsedNode {
    let mut span_kids = Vec::with_capacity(
        1 + usize::from(subscript.is_some()) + usize::from(superscript.is_some()),
    );
    let (base_node, base_tree) = base.into_span_tree();
    span_kids.push(base_tree);

    let sub_node = subscript.map(|sub| {
        let (node, tree) = sub.into_span_tree();
        span_kids.push(tree);
        Box::new(node)
    });
    let sup_node = superscript.map(|sup| {
        let (node, tree) = sup.into_span_tree();
        span_kids.push(tree);
        Box::new(node)
    });

    ParsedNode::with_kids(
        SyntaxNode::Scripted {
            base: Box::new(base_node),
            subscript: sub_node,
            superscript: sup_node,
        },
        span,
        span_kids,
    )
}

impl<'tok, 'src, 'ctx> TokenParser<'tok, 'src, 'ctx> {
    /// Returns `true` if `name` is registered as an infix command in either mode.
    #[inline]
    pub(super) fn is_infix_command(&self, name: &str) -> bool {
        self.is_math_infix_command(name)
            || self
                .ctx
                .lookup_command(name, ContentMode::Text)
                .is_some_and(|meta| meta.kind == CommandKind::Infix)
    }

    /// Returns `true` if `name` is registered as an infix command in math mode.
    ///
    /// Math content loops stop only on math-mode infix commands, so every stop
    /// they report is consumed by an infix tail; a text-only infix command is
    /// parsed as an ordinary item and reports a mode error.
    #[inline]
    fn is_math_infix_command(&self, name: &str) -> bool {
        self.ctx
            .lookup_command(name, ContentMode::Math)
            .is_some_and(|meta| meta.kind == CommandKind::Infix)
    }

    /// Single source of truth for math content loop stop boundaries.
    #[inline]
    pub(super) fn is_math_stop(&self, token: Option<Token<'_>>) -> bool {
        if is_math_hard_stop(token, self.math_stop()) {
            return true;
        }
        matches!(token, Some(Token::ControlSeq(name)) if self.is_math_infix_command(name))
    }

    /// Classify the next token as a list boundary of a `list_kind` list.
    ///
    /// Only known math commands are boundaries, so unknown commands under an
    /// empty context never split a list. `at_row_start` tells whether a rule
    /// command would start a row (list start or right after a row boundary);
    /// a rule in the middle of a cell is ordinary content.
    fn is_math_boundary(
        &self,
        list_kind: MathListKind,
        at_row_start: bool,
    ) -> Option<MathBoundaryKind> {
        let name = match self.cursor.peek()? {
            Token::Alignment => return Some(MathBoundaryKind::AlignmentTab),
            Token::ControlSeq(name) => name,
            _ => return None,
        };
        let kind = MathBoundaryKind::for_command(name, list_kind, at_row_start)?;
        self.ctx
            .lookup_command(name, ContentMode::Math)
            .is_some()
            .then_some(kind)
    }

    /// Parse a math list as segments separated by `list_kind` boundaries.
    ///
    /// Each segment holds at most one infix, whose scope is that segment. In a
    /// list with at least one boundary, a segment's `Infix` is wrapped in a
    /// segment container (an implicit math group holding only the `Infix`), so
    /// the `Infix` stays the sole child of its container; a list without
    /// boundaries returns `[Infix]` directly. Boundary nodes stay direct list
    /// children.
    ///
    /// Consumes leading and trailing insignificant whitespace so the enclosing
    /// span covers the full padded math sequence.
    pub(super) fn parse_math_content(
        &mut self,
        list_kind: MathListKind,
    ) -> PResult<Vec<ParsedNode>> {
        self.with_recursion(|p| {
            let mut out: Vec<ParsedNode> = Vec::new();
            let mut has_boundary = false;
            let mut at_row_start = true;

            loop {
                p.cursor.skip_ws();
                let round_start = p.cursor.pos();
                if is_math_hard_stop(p.cursor.peek(), p.math_stop()) {
                    break;
                }

                if let Some(boundary) = p.is_math_boundary(list_kind, at_row_start) {
                    if !has_boundary {
                        has_boundary = true;
                        // Only an infix tail produces an `Infix` item, and it
                        // consumes its whole segment, so a sole `Infix` is the
                        // first segment's infix.
                        if out.len() == 1 && matches!(out[0].node, SyntaxNode::Infix { .. }) {
                            let infix = out.pop().expect("checked len == 1");
                            out.push(wrap_segment_infix(infix));
                        }
                    }
                    let cp = p.checkpoint();
                    let node = match p.parse_math_item() {
                        Ok(node) => node,
                        Err(abort) => p.recover_item(cp, abort.hint, ContentMode::Math)?,
                    };
                    out.push(node);
                    at_row_start = boundary.starts_row();
                    debug_assert!(p.cursor.pos() > round_start);
                    continue;
                }

                let seg_start = out.len();
                let segment_start = p.cursor.byte_pos();
                loop {
                    p.cursor.skip_ws();
                    if p.is_math_stop(p.cursor.peek())
                        || p.is_math_boundary(list_kind, false).is_some()
                    {
                        break;
                    }
                    let cp = p.checkpoint();
                    let item = match p.parse_math_item() {
                        Ok(item) => item,
                        Err(abort) => p.recover_item(cp, abort.hint, ContentMode::Math)?,
                    };
                    out.push(item);
                }
                if out.len() > seg_start {
                    at_row_start = false;
                }

                if let Some(Token::ControlSeq(name)) = p.cursor.peek()
                    && let Some(meta) = p.ctx.lookup_command(name, ContentMode::Math)
                    && meta.kind == CommandKind::Infix
                {
                    let args_spec = meta.argspec.args;
                    let leading = out.split_off(seg_start);
                    let infix_node =
                        p.parse_infix_tail(list_kind, leading, segment_start, name, args_spec)?;
                    at_row_start = false;
                    out.push(if has_boundary {
                        wrap_segment_infix(infix_node)
                    } else {
                        infix_node
                    });
                }
                debug_assert!(p.cursor.pos() > round_start);
            }

            p.cursor.skip_ws();
            Ok(out)
        })
    }

    /// Parse the infix command head, its arguments, and its right-hand item list.
    ///
    /// The right operand ends at a hard stop or a `list_kind` boundary; a
    /// second math infix in the same segment is ambiguous.
    fn parse_infix_tail(
        &mut self,
        list_kind: MathListKind,
        leading: Vec<ParsedNode>,
        content_start: usize,
        name: &'src str,
        args_spec: &'static [crate::knowledge::ArgSpec],
    ) -> PResult<ParsedNode> {
        self.cursor.bump(); // consume infix control sequence

        let cmd_args = if args_spec.is_empty() {
            Vec::new()
        } else {
            self.parse_argument_slots(args_spec, "infix command argument", false)
                .map_err(super::command::downgrade_inner_arg_abort)?
        };

        let mut right_items = Vec::new();
        loop {
            let before_ws = self.cursor.pos();
            self.cursor.skip_ws();

            if is_math_hard_stop(self.cursor.peek(), self.math_stop())
                || self.is_math_boundary(list_kind, false).is_some()
            {
                self.cursor.set_pos(before_ws);
                break;
            }

            if let Some(Token::ControlSeq(second_name)) = self.cursor.peek()
                && self.is_math_infix_command(second_name)
            {
                let err_span = self.cursor.peek_span();
                return self.fail_err(
                    diagnostics::ambiguous_infix(second_name, err_span),
                    RecoveryHint::Skip,
                );
            }

            let cp = self.checkpoint();
            match self.parse_math_item() {
                Ok(item) => right_items.push(item),
                Err(abort) if abort.hint == RecoveryHint::MissingScriptContent => {
                    let recovered = self.recover_item(cp, abort.hint, ContentMode::Math)?;
                    right_items.push(recovered);
                }
                Err(abort) => return Err(abort),
            }
        }

        let content_end = self.cursor.prev_end_byte();
        let left_span = tree::items_span(&leading, content_start);
        let left = tree::fold_items(ContentMode::Math, leading, left_span);
        let right_span = tree::items_span(&right_items, content_end);
        let right = tree::fold_items(ContentMode::Math, right_items, right_span);

        let (args, args_kids) = tree::decompose_args(cmd_args);
        let (left_node, left_tree) = left.into_span_tree();
        let (right_node, right_tree) = right.into_span_tree();

        let infix_span = Span::new(left_tree.span.start, right_tree.span.end);
        // Infix span subtree order is [left, args..., right].
        let mut span_kids = Vec::with_capacity(args_kids.len() + 2);
        span_kids.push(left_tree);
        span_kids.extend(args_kids);
        span_kids.push(right_tree);

        Ok(ParsedNode::with_kids(
            SyntaxNode::Infix {
                name: name.to_owned(),
                args,
                left: Box::new(left_node),
                right: Box::new(right_node),
            },
            infix_span,
            span_kids,
        ))
    }

    /// Parse a single math item (base atom plus any attached `_`, `^`, and prime
    /// runs).
    pub(super) fn parse_math_item(&mut self) -> PResult<ParsedNode> {
        self.cursor.skip_ws();
        let item_start_pos = self.cursor.pos();
        let item_start_byte = self.cursor.byte_pos();

        let base = if matches!(
            self.cursor.peek(),
            Some(Token::Superscript | Token::Subscript | Token::Prime(_))
        ) {
            empty_script_base(item_start_byte)
        } else {
            self.parse_math_atom()?
        };

        // Separators and declarative commands do not produce a math atom;
        // following scripts start with an empty base instead of attaching to
        // them.
        if is_cell_separator(&base.node) || matches!(base.node, SyntaxNode::Declarative { .. }) {
            return Ok(base);
        }

        // Fast path (>80% of math atoms): no script or prime follows.
        let has_script = matches!(
            self.cursor.peek_non_ws(),
            Some((
                _,
                Token::Superscript | Token::Subscript | Token::Prime(_),
                _
            ))
        );
        if !has_script {
            return Ok(base);
        }

        self.parse_math_item_scripts(base, item_start_pos)
    }

    /// Parse trailing `_`, `^`, and prime runs attached to `base`.
    ///
    /// Kept out-of-line from [`Self::parse_math_item`] so recursive descent
    /// through nested atoms does not carry script-loop locals on the stack.
    #[inline(never)]
    fn parse_math_item_scripts(
        &mut self,
        base: ParsedNode,
        item_start_pos: usize,
    ) -> PResult<ParsedNode> {
        let mut sup_state: Option<SupState> = None;
        let mut subscript: Option<ParsedNode> = None;

        while let Some((
            marker_pos,
            marker_tok @ (Token::Superscript | Token::Subscript | Token::Prime(_)),
            _,
        )) = self.cursor.peek_non_ws()
        {
            self.cursor.set_pos(marker_pos);

            match marker_tok {
                Token::Superscript => {
                    self.cursor.bump();
                    let operand = self.parse_script_operand(true)?;
                    let script_span = self.cursor.span_of_range(marker_pos..self.cursor.pos());
                    match sup_state.take() {
                        None => {
                            sup_state = Some(SupState::Explicit(ParsedNode {
                                span: script_span,
                                ..operand
                            }));
                        }
                        Some(SupState::Prime {
                            node: existing,
                            token_range,
                        }) => {
                            let merged_span = Span::new(existing.span.start, script_span.end);
                            let SyntaxNode::Prime { count } = existing.node else {
                                unreachable!("prime script state must contain a prime run");
                            };
                            // Mixed superscripts serialize with explicit `\prime` commands
                            // (e.g. `f'^2` -> `f ^ { \prime 2 }`, see `ARCHITECTURE.md`).
                            // Emit individual `Command("prime")` nodes instead of `Prime` so
                            // parsing the printed braced form preserves the same content tree.
                            let prime_known = self
                                .ctx
                                .lookup_command("prime", ContentMode::Math)
                                .is_some();
                            let mut children = Vec::with_capacity(count + 1);
                            let mut span_kids = Vec::with_capacity(count + 1);
                            let tokens = self.cursor.tokens_slice();
                            let spans = self.cursor.spans_slice();
                            for (&tok, &tok_span) in
                                tokens[token_range.clone()].iter().zip(&spans[token_range])
                            {
                                if matches!(tok, Token::Prime(_)) {
                                    for (rel_offset, ch) in
                                        self.src[tok_span.start..tok_span.end].char_indices()
                                    {
                                        let start = tok_span.start + rel_offset;
                                        let end = start + ch.len_utf8();
                                        children.push(SyntaxNode::Command {
                                            name: "prime".to_owned(),
                                            args: Vec::new(),
                                            known: prime_known,
                                        });
                                        span_kids.push(SpanTree {
                                            span: Span::new(start, end),
                                            kids: Vec::new(),
                                        });
                                    }
                                }
                            }
                            debug_assert_eq!(children.len(), count);
                            let (operand_node, operand_tree) = operand.into_span_tree();
                            children.push(operand_node);
                            span_kids.push(operand_tree);
                            let merged = ParsedNode::with_kids(
                                SyntaxNode::Group {
                                    mode: ContentMode::Math,
                                    kind: GroupKind::Implicit,
                                    children,
                                },
                                merged_span,
                                span_kids,
                            );
                            sup_state = Some(SupState::Mixed(merged));
                        }
                        Some(SupState::Explicit(_)) | Some(SupState::Mixed(_)) => {
                            return self.fail_err(
                                diagnostics::duplicate_script(
                                    "Double exponent: use braces to clarify",
                                    script_span,
                                ),
                                RecoveryHint::Skip,
                            );
                        }
                    }
                }
                Token::Subscript => {
                    self.cursor.bump();
                    let tracked = self.parse_script_operand(false)?;
                    let span = self.cursor.span_of_range(marker_pos..self.cursor.pos());
                    let tracked = ParsedNode { span, ..tracked };
                    if subscript.is_some() {
                        return self.fail_err(
                            diagnostics::duplicate_script(
                                "Double subscripts: use braces to clarify",
                                span,
                            ),
                            RecoveryHint::Skip,
                        );
                    }
                    subscript = Some(tracked);
                }
                Token::Prime(first_count) => {
                    self.cursor.bump();
                    let mut count = first_count;
                    while let Some((next_pos, Token::Prime(next_count), _)) =
                        self.cursor.peek_non_ws()
                    {
                        self.cursor.set_pos(next_pos);
                        self.cursor.bump();
                        count += next_count;
                    }
                    let token_range = marker_pos..self.cursor.pos();
                    let prime_span = self.cursor.span_of_range(token_range.clone());
                    let tracked = ParsedNode::leaf(SyntaxNode::Prime { count }, prime_span);
                    match sup_state.take() {
                        None => {
                            sup_state = Some(SupState::Prime {
                                node: tracked,
                                token_range,
                            });
                        }
                        Some(SupState::Prime { .. })
                        | Some(SupState::Explicit(_))
                        | Some(SupState::Mixed(_)) => {
                            return self.fail_err(
                                diagnostics::duplicate_script(
                                    "Prime causes double exponent: use braces to clarify",
                                    prime_span,
                                ),
                                RecoveryHint::Skip,
                            );
                        }
                    }
                }
                _ => unreachable!("peek_non_ws matched script or prime marker"),
            }
        }

        let superscript = sup_state.map(|state| match state {
            SupState::Prime { node, .. } | SupState::Explicit(node) | SupState::Mixed(node) => node,
        });

        if subscript.is_none() && superscript.is_none() {
            return Ok(base);
        }

        let span = self.cursor.span_of_range(item_start_pos..self.cursor.pos());
        Ok(fold_scripted(base, subscript, superscript, span))
    }

    /// Parse the operand of a `^` or `_` marker, emitting `MissingScriptContent`
    /// before entering the atom parser when positioned at an operand boundary.
    fn parse_script_operand(&mut self, is_superscript: bool) -> PResult<ParsedNode> {
        self.cursor.skip_ws();
        let next = self.cursor.peek();
        if is_script_operand_boundary(next) {
            let err_span = self.cursor.peek_span();
            return self.fail_err(
                diagnostics::missing_script_content(is_superscript, err_span, next),
                RecoveryHint::MissingScriptContent,
            );
        }
        self.parse_math_atom()
    }

    /// Parse a single math atom without consuming trailing scripts.
    ///
    /// Hot-path ordinary math characters are dispatched first in a single
    /// `match` with no lookahead backtracking or hash lookups.
    pub(super) fn parse_math_atom(&mut self) -> PResult<ParsedNode> {
        if let Some((ch, span)) = self.cursor.eat_map(token_as_literal_char) {
            return Ok(ParsedNode::leaf(SyntaxNode::Char(ch), span));
        }
        if let Some(span) = self.cursor.eat(Token::Alignment) {
            return Ok(ParsedNode::leaf(SyntaxNode::AlignmentTab, span));
        }
        if let Some(span) = self.cursor.eat(Token::ActiveChar) {
            return Ok(ParsedNode::leaf(SyntaxNode::ActiveSpace, span));
        }
        match self.cursor.peek() {
            Some(Token::LBrace) => self.parse_braced_group(ContentMode::Math),
            Some(Token::ControlSeq(name)) => {
                let head_span = self.cursor.peek_span();
                self.parse_math_control_seq(name, head_span)
            }
            Some(Token::MathShift) => {
                let span = self.cursor.peek_span();
                self.fail_err(
                    diagnostics::unexpected_math_shift(self.src, span),
                    RecoveryHint::Skip,
                )
            }
            other => {
                let span = self.cursor.peek_span();
                Err(self.emit_expected(span, &["math atom"], other))
            }
        }
    }

    /// Parse an unbraced mandatory math argument (`\sqrt x^2`, `\frac 1 2`).
    ///
    /// Leaves trailing `_`, `^`, and prime tokens for the enclosing scripted
    /// parser. A leading `^`/`_` is parsed as an empty-base scripted atom, and
    /// a leading quote consumes only that single `Prime` token wrapped as an
    /// empty-base superscript.
    pub(super) fn parse_math_atom_argument(&mut self) -> PResult<ParsedNode> {
        self.cursor.skip_ws();
        if let Some((count, span)) = self.cursor.eat_map(|tok| match tok {
            Token::Prime(count) => Some(count),
            _ => None,
        }) {
            let prime = ParsedNode::leaf(SyntaxNode::Prime { count }, span);
            let base = empty_script_base(span.start);
            return Ok(fold_scripted(base, None, Some(prime), span));
        }
        match self.cursor.peek() {
            None => {
                let span = self.cursor.peek_span();
                self.fail_err(
                    diagnostics::argument_validation_expected(
                        "missing required argument",
                        span,
                        &["math atom"],
                        None,
                    ),
                    RecoveryHint::Skip,
                )
            }
            found @ Some(Token::RBrace | Token::Parameter | Token::ControlSeq("right" | "end")) => {
                let span = self.cursor.peek_span();
                self.fail_err(
                    diagnostics::argument_validation_expected(
                        "expected math atom for argument",
                        span,
                        &["math atom"],
                        found,
                    ),
                    RecoveryHint::Skip,
                )
            }
            found @ Some(Token::ControlSeq(name)) if self.is_infix_command(name) => {
                let span = self.cursor.peek_span();
                self.fail_err(
                    diagnostics::argument_validation_expected(
                        "expected math atom for argument",
                        span,
                        &["math atom"],
                        found,
                    ),
                    RecoveryHint::Skip,
                )
            }
            Some(Token::Superscript | Token::Subscript) => self.parse_math_item(),
            _ => self.parse_math_atom(),
        }
    }
}
