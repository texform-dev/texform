//! Text-mode content loop, text atom coalescing, and text argument shorthand.

use texform_interface::syntax_node::ContentMode;

use crate::ast::{AstStr, Node, NodeId};
use crate::lexer::Token;
use crate::parse::cursor::token_as_literal_char;
use crate::parse::diagnostics;
use crate::parse::parser::{PResult, RecoveryHint, TokenParser};

impl<'tok, 'src, 'ctx> TokenParser<'tok, 'src, 'ctx> {
    /// Parse a sequence of text-mode items until `}`, `\end`, or EOF, appending
    /// items into `self.items_buf` and returning its base index.
    ///
    /// Preserves trailing whitespace before `\end`, or before `}` / EOF when at
    /// least one item has already been parsed.
    pub(super) fn parse_text_content_into(&mut self) -> PResult<usize> {
        self.with_recursion(|p| {
            let base = p.items_buf.len();

            let res: PResult<()> = (|| {
                loop {
                    let leading_ws = p.cursor.peek() == Some(Token::Whitespaces);
                    let next_non_ws = p.cursor.peek_non_ws().map(|(_, tok, _)| tok);
                    let natural_end = matches!(next_non_ws, None | Some(Token::RBrace));
                    let at_stop = matches!(next_non_ws, Some(Token::ControlSeq("end")));

                    if leading_ws && (at_stop || (natural_end && p.items_buf.len() > base)) {
                        // Items such as `$x$`, `\^n`, or a single-token argument leave
                        // a following space unconsumed; keep it as text content before
                        // the enclosing group or environment closes.
                        let cp = p.checkpoint();
                        let item = match p.parse_text_item() {
                            Ok(item) => item,
                            Err(abort) => p.recover_item(cp, abort.hint, ContentMode::Text)?,
                        };
                        p.items_buf.push(item);
                        break;
                    }
                    if natural_end || at_stop {
                        break;
                    }

                    let cp = p.checkpoint();
                    let item = match p.parse_text_item() {
                        Ok(item) => item,
                        Err(abort) => p.recover_item(cp, abort.hint, ContentMode::Text)?,
                    };
                    p.items_buf.push(item);
                }
                Ok(())
            })();

            if let Err(err) = res {
                p.items_buf.truncate(base);
                return Err(err);
            }

            Ok(base)
        })
    }

    /// Parse a single text-mode item.
    pub(super) fn parse_text_item(&mut self) -> PResult<NodeId> {
        if let Some((_, span)) = self
            .cursor
            .eat_if(|tok| matches!(tok, Token::Superscript | Token::Subscript))
        {
            return self.fail_err(diagnostics::text_script_error(span), RecoveryHint::Skip);
        }
        if let Some(span) = self.cursor.eat(Token::ActiveChar) {
            return Ok(self.alloc_leaf(Node::ActiveSpace, span));
        }
        match self.cursor.peek() {
            Some(
                Token::Char(_)
                | Token::Whitespaces
                | Token::Star
                | Token::LBracket
                | Token::RBracket
                | Token::Prime(_),
            ) => Ok(self.parse_text_chunk()),
            Some(Token::ControlSeq(name)) => {
                let head_span = self.cursor.peek_span();
                let item = self.parse_text_control_seq(name, head_span)?;
                // Whitespace terminating an argument-free pure-alphabetic control
                // word is lexical, not text content.
                if matches!(
                    self.ast.node(item),
                    Node::Command { name, args, .. } | Node::Declarative { name, args }
                        if args.is_empty() && name.bytes().all(|b| b.is_ascii_alphabetic())
                ) {
                    self.cursor.skip_ws();
                }
                Ok(item)
            }
            Some(Token::MathShift) => self.parse_inline_math_dollar(),
            Some(Token::LBrace) => self.parse_braced_group(ContentMode::Text),
            other => {
                let span = self.cursor.peek_span();
                Err(self.emit_expected(span, &["text item"], other))
            }
        }
    }

    /// Coalesce adjacent text-like tokens into a single [`Node::Text`],
    /// folding consecutive whitespace runs into a single ASCII space.
    fn parse_text_chunk(&mut self) -> NodeId {
        let start_pos = self.cursor.pos();
        let mut buf = String::new();
        let mut last_was_space = false;

        while let Some(tok) = self.cursor.peek() {
            if let Some(ch) = token_as_literal_char(tok) {
                self.cursor.bump();
                buf.push(ch);
                last_was_space = false;
            } else {
                match tok {
                    Token::Whitespaces => {
                        self.cursor.bump();
                        if !last_was_space {
                            buf.push(' ');
                            last_was_space = true;
                        }
                    }
                    Token::Prime(n) => {
                        self.cursor.bump();
                        for _ in 0..n {
                            buf.push('\'');
                        }
                        last_was_space = false;
                    }
                    _ => break,
                }
            }
        }

        let span = self.cursor.span_of_range(start_pos..self.cursor.pos());
        self.alloc_leaf(Node::Text(AstStr::from(buf)), span)
    }

    /// Parse an unbraced mandatory text-mode argument.
    ///
    /// An undelimited TeX argument consumes a single token (e.g. `\mbox TeV`
    /// captures only `T`), so single character-like tokens are read one at a
    /// time instead of being coalesced into a running word.
    pub(super) fn parse_text_argument_item(&mut self) -> PResult<NodeId> {
        self.cursor.skip_ws();
        if let Some((ch, span)) = self.cursor.eat_map(token_as_literal_char) {
            return Ok(self.alloc_leaf(Node::Text(AstStr::from(ch)), span));
        }
        if let Some((n, span)) = self.cursor.eat_map(|tok| match tok {
            Token::Prime(n) => Some(n),
            _ => None,
        }) {
            return Ok(self.alloc_leaf(Node::Text(AstStr::from("'".repeat(n))), span));
        }
        match self.cursor.peek() {
            Some(
                Token::Superscript
                | Token::Subscript
                | Token::ActiveChar
                | Token::LBrace
                | Token::MathShift,
            ) => self.parse_text_item(),
            Some(Token::ControlSeq(name)) if name != "end" => self.parse_text_item(),
            found => {
                let span = self.cursor.peek_span();
                let message = if found.is_none() {
                    "missing required argument"
                } else {
                    "expected text item for argument"
                };
                self.fail_err(
                    diagnostics::argument_validation_expected(message, span, &["text item"], found),
                    RecoveryHint::Skip,
                )
            }
        }
    }
}
