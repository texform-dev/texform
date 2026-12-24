//! Math-mode content loop, infix tails, scripts/primes, and math atom dispatch.

use std::ops::Range;

use texform_interface::syntax_node::ContentMode;

use crate::ast::{GroupKind, Node, NodeId, ThinArgs};
use crate::knowledge::CommandKind;
use crate::lexer::Token;
use crate::parse::cursor::token_as_literal_char;
use crate::parse::diagnostics;
use crate::parse::parser::{MathStop, PResult, RecoveryHint, TokenParser, is_math_hard_stop};
use crate::parse::result::Span;

/// Tracks how a math item's superscript was built to detect double-exponent errors.
///
/// Primes (`f'`) and an explicit caret (`^`) may be combined once (`f'^2`),
/// whereas a second explicit caret or a prime run after an explicit caret or
/// intervening subscript (`f'_a'`) is a double-exponent error.
enum SupState {
    Prime {
        count: usize,
        span: Span,
        token_range: Range<usize>,
    },
    Explicit(NodeId),
    Mixed(NodeId),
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
fn is_cell_separator(node: &Node) -> bool {
    match node {
        Node::AlignmentTab => true,
        Node::Command { name, known, .. } => match name.as_str() {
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

impl<'tok, 'src, 'ctx> TokenParser<'tok, 'src, 'ctx> {
    /// Wrap a segment's `Infix` in the segment container: an implicit math group
    /// whose sole child is the `Infix`, spanning exactly the `Infix`.
    #[inline]
    fn wrap_segment_infix(&mut self, infix: NodeId) -> NodeId {
        let span = self.node_span(infix);
        self.alloc_node(
            Node::Group {
                mode: ContentMode::Math,
                kind: GroupKind::Implicit,
                children: vec![infix],
            },
            span,
        )
    }

    /// Empty implicit group used as a synthetic script base at byte offset `pos`.
    #[inline]
    fn empty_script_base(&mut self, pos: usize) -> NodeId {
        self.alloc_leaf(
            Node::Group {
                mode: ContentMode::Math,
                kind: GroupKind::Implicit,
                children: Vec::new(),
            },
            Span::point(pos),
        )
    }

    /// Assemble a [`Node::Scripted`] node.
    #[inline]
    fn fold_scripted(
        &mut self,
        base: NodeId,
        subscript: Option<NodeId>,
        superscript: Option<NodeId>,
        span: Span,
    ) -> NodeId {
        self.alloc_node(
            Node::Scripted {
                base,
                subscript,
                superscript,
            },
            span,
        )
    }

    /// Returns `true` if `name` is registered as an infix command in either mode.
    #[inline]
    pub(super) fn is_infix_command(&self, name: &str) -> bool {
        self.is_math_infix_command(name)
            || self.ctx.catalog(ContentMode::Text).is_infix_command(name)
    }

    /// Returns `true` if `name` is registered as an infix command in math mode.
    ///
    /// Math content loops stop only on math-mode infix commands, so every stop
    /// they report is consumed by an infix tail; a text-only infix command is
    /// parsed as an ordinary item and reports a mode error.
    #[inline]
    fn is_math_infix_command(&self, name: &str) -> bool {
        self.ctx.catalog(ContentMode::Math).is_infix_command(name)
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
    pub(super) fn parse_math_content_into(&mut self, list_kind: MathListKind) -> PResult<usize> {
        self.with_recursion(|p| {
            let base = p.items_buf.len();
            let mut has_boundary = false;
            let mut at_row_start = true;

            let res: PResult<()> = (|| {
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
                            if p.items_buf.len() == base + 1
                                && matches!(p.ast.node(p.items_buf[base]), Node::Infix { .. })
                            {
                                let infix = p.items_buf.pop().expect("checked len == 1");
                                let wrapped = p.wrap_segment_infix(infix);
                                p.items_buf.push(wrapped);
                            }
                        }
                        let cp = p.checkpoint();
                        let node = match p.parse_math_item() {
                            Ok(node) => node,
                            Err(abort) => p.recover_item(cp, abort.hint, ContentMode::Math)?,
                        };
                        p.items_buf.push(node);
                        at_row_start = boundary.starts_row();
                        debug_assert!(p.cursor.pos() > round_start);
                        continue;
                    }

                    let seg_start = p.items_buf.len();
                    let segment_start = p.cursor.byte_pos();
                    loop {
                        p.cursor.skip_ws();
                        match p.cursor.peek() {
                            None | Some(Token::RBrace | Token::MathShift) => break,
                            Some(Token::Char(ch)) => {
                                // Fast path for unscripted ordinary math chars:
                                // bypasses stop/boundary checks, checkpointing,
                                // and item/atom dispatch.
                                let next_non_ws = p.cursor.peek_at_non_ws_after(1);
                                if !matches!(
                                    next_non_ws,
                                    Some(Token::Superscript | Token::Subscript | Token::Prime(_))
                                ) {
                                    let span = p.cursor.peek_span();
                                    p.cursor.bump();
                                    let id = p.alloc_leaf(Node::Char(ch), span);
                                    p.items_buf.push(id);
                                    continue;
                                }
                            }
                            Some(Token::Alignment) => break,
                            Some(Token::ControlSeq(name))
                                if is_math_hard_stop(
                                    Some(Token::ControlSeq(name)),
                                    p.math_stop(),
                                ) || p.is_math_infix_command(name)
                                    || p.is_math_boundary(list_kind, false).is_some() =>
                            {
                                break;
                            }
                            _ => {}
                        }
                        let cp = p.checkpoint();
                        let item = match p.parse_math_item() {
                            Ok(item) => item,
                            Err(abort) => p.recover_item(cp, abort.hint, ContentMode::Math)?,
                        };
                        p.items_buf.push(item);
                    }
                    if p.items_buf.len() > seg_start {
                        at_row_start = false;
                    }

                    if let Some(Token::ControlSeq(name)) = p.cursor.peek()
                        && p.is_math_infix_command(name)
                        && let Some(meta) = p.ctx.lookup_command(name, ContentMode::Math)
                        && meta.kind == CommandKind::Infix
                    {
                        let args_spec = meta.argspec.args;
                        let infix_node = p.parse_infix_tail(
                            list_kind,
                            seg_start,
                            segment_start,
                            name,
                            args_spec,
                        )?;
                        at_row_start = false;
                        let item = if has_boundary {
                            p.wrap_segment_infix(infix_node)
                        } else {
                            infix_node
                        };
                        p.items_buf.push(item);
                    }
                    debug_assert!(p.cursor.pos() > round_start);
                }

                p.cursor.skip_ws();
                Ok(())
            })();

            if let Err(err) = res {
                p.items_buf.truncate(base);
                return Err(err);
            }

            Ok(base)
        })
    }

    /// Parse the infix command head, its arguments, and its right-hand item list.
    ///
    /// The right operand ends at a hard stop or a `list_kind` boundary; a
    /// second math infix in the same segment is ambiguous.
    fn parse_infix_tail(
        &mut self,
        list_kind: MathListKind,
        leading_base: usize,
        content_start: usize,
        name: &'src str,
        args_spec: &'static [crate::knowledge::ArgSpec],
    ) -> PResult<NodeId> {
        let left_span = self.items_span(&self.items_buf[leading_base..], content_start);
        let left = self.fold_items_from(ContentMode::Math, leading_base, left_span);

        self.cursor.bump(); // consume infix control sequence

        let args = if args_spec.is_empty() {
            Vec::new()
        } else {
            self.parse_argument_slots(args_spec, "infix command argument", false)
                .map_err(super::command::downgrade_inner_arg_abort)?
        };

        let right_base = self.items_buf.len();
        let res: PResult<()> = (|| {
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
                    Ok(item) => self.items_buf.push(item),
                    Err(abort) if abort.hint == RecoveryHint::MissingScriptContent => {
                        let recovered = self.recover_item(cp, abort.hint, ContentMode::Math)?;
                        self.items_buf.push(recovered);
                    }
                    // The hint describes the failed item, not the enclosing
                    // group that recovery skips. Keeping it would reparse the
                    // contents of every enclosing group and double the work
                    // at each level.
                    Err(abort) => return Err(super::command::downgrade_inner_arg_abort(abort)),
                }
            }
            Ok(())
        })();

        if let Err(err) = res {
            self.items_buf.truncate(right_base);
            return Err(err);
        }

        let content_end = self.cursor.prev_end_byte();
        let right_span = self.items_span(&self.items_buf[right_base..], content_end);
        let right = self.fold_items_from(ContentMode::Math, right_base, right_span);

        let infix_span = Span::new(left_span.start, right_span.end);
        Ok(self.alloc_node(
            Node::Infix {
                name: name.into(),
                args: ThinArgs::from_vec(args),
                left,
                right,
            },
            infix_span,
        ))
    }

    /// Parse a single math item (base atom plus any attached `_`, `^`, and prime
    /// runs).
    pub(super) fn parse_math_item(&mut self) -> PResult<NodeId> {
        self.cursor.skip_ws();
        let item_start_pos = self.cursor.pos();
        let item_start_byte = self.cursor.byte_pos();

        let base = if matches!(
            self.cursor.peek(),
            Some(Token::Superscript | Token::Subscript | Token::Prime(_))
        ) {
            self.empty_script_base(item_start_byte)
        } else {
            self.parse_math_atom()?
        };

        // Separators and declarative commands do not produce a math atom;
        // following scripts start with an empty base instead of attaching to
        // them.
        let base_node = self.ast.node(base);
        if is_cell_separator(base_node) || matches!(base_node, Node::Declarative { .. }) {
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
    fn parse_math_item_scripts(&mut self, base: NodeId, item_start_pos: usize) -> PResult<NodeId> {
        let mut sup_state: Option<SupState> = None;
        let mut subscript: Option<NodeId> = None;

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
                            self.set_span(operand, script_span);
                            sup_state = Some(SupState::Explicit(operand));
                        }
                        Some(SupState::Prime {
                            count,
                            span: existing_span,
                            token_range,
                        }) => {
                            let merged_span = Span::new(existing_span.start, script_span.end);
                            // Mixed superscripts serialize with explicit `\prime` commands
                            // (e.g. `f'^2` -> `f ^ { \prime 2 }`, see `ARCHITECTURE.md`).
                            // Emit individual `Command("prime")` nodes instead of `Prime` so
                            // parsing the printed braced form preserves the same content tree.
                            let prime_known = self
                                .ctx
                                .lookup_command("prime", ContentMode::Math)
                                .is_some();
                            let mut children = Vec::with_capacity(count + 1);
                            let range_start = token_range.start;
                            let range_end = token_range.end;
                            for idx in range_start..range_end {
                                let tok = self.cursor.tokens_slice()[idx];
                                if matches!(tok, Token::Prime(_)) {
                                    let tok_span = self.cursor.spans_slice()[idx];
                                    let mut rel = 0usize;
                                    let slice = &self.src[tok_span.start..tok_span.end];
                                    for ch in slice.chars() {
                                        let len = ch.len_utf8();
                                        let start = tok_span.start + rel;
                                        let end = start + len;
                                        rel += len;
                                        let cmd = self.alloc_leaf(
                                            Node::Command {
                                                name: "prime".into(),
                                                args: Vec::new(),
                                                known: prime_known,
                                            },
                                            Span::new(start, end),
                                        );
                                        children.push(cmd);
                                    }
                                }
                            }
                            debug_assert_eq!(children.len(), count);
                            children.push(operand);
                            let merged = self.alloc_node(
                                Node::Group {
                                    mode: ContentMode::Math,
                                    kind: GroupKind::Implicit,
                                    children,
                                },
                                merged_span,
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
                    if subscript.is_some() {
                        return self.fail_err(
                            diagnostics::duplicate_script(
                                "Double subscripts: use braces to clarify",
                                span,
                            ),
                            RecoveryHint::Skip,
                        );
                    }
                    self.set_span(tracked, span);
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
                    match sup_state.take() {
                        None => {
                            sup_state = Some(SupState::Prime {
                                count,
                                span: prime_span,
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
            SupState::Prime { count, span, .. } => self.alloc_leaf(Node::Prime { count }, span),
            SupState::Explicit(node) | SupState::Mixed(node) => node,
        });

        if subscript.is_none() && superscript.is_none() {
            return Ok(base);
        }

        let span = self.cursor.span_of_range(item_start_pos..self.cursor.pos());
        Ok(self.fold_scripted(base, subscript, superscript, span))
    }

    /// Parse the operand of a `^` or `_` marker, emitting `MissingScriptContent`
    /// before entering the atom parser when positioned at an operand boundary.
    fn parse_script_operand(&mut self, is_superscript: bool) -> PResult<NodeId> {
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
    pub(super) fn parse_math_atom(&mut self) -> PResult<NodeId> {
        if let Some((ch, span)) = self.cursor.eat_map(token_as_literal_char) {
            return Ok(self.alloc_leaf(Node::Char(ch), span));
        }
        if let Some(span) = self.cursor.eat(Token::Alignment) {
            return Ok(self.alloc_leaf(Node::AlignmentTab, span));
        }
        if let Some(span) = self.cursor.eat(Token::ActiveChar) {
            return Ok(self.alloc_leaf(Node::ActiveSpace, span));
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
    pub(super) fn parse_math_atom_argument(&mut self) -> PResult<NodeId> {
        self.cursor.skip_ws();
        if let Some((count, span)) = self.cursor.eat_map(|tok| match tok {
            Token::Prime(count) => Some(count),
            _ => None,
        }) {
            let prime = self.alloc_leaf(Node::Prime { count }, span);
            let base = self.empty_script_base(span.start);
            return Ok(self.fold_scripted(base, None, Some(prime), span));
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
