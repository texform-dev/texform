use std::cell::RefCell;

use rustc_hash::FxHashMap;

use crate::argument_delimiters::ContentBoundary;
use crate::ast::{Ast, ContentMode, Delimiter, NodeId};
use crate::lexer::Token;

use super::emit::Serializer;
use super::fragments::{NoopRecorder, Recorder};
use super::options::StyleSettings;
use super::writer::AtomWriter;

impl<'a> Serializer<'a, NoopRecorder> {
    /// Preview serializer for a single argument subtree. Uses a small fixed
    /// buffer rather than scaling by the full AST node count.
    fn new_preview(
        ast: &'a Ast,
        options: &'a StyleSettings,
        protection: &'a RefCell<Option<FxHashMap<NodeId, bool>>>,
    ) -> Self {
        Self {
            ast,
            options,
            writer: AtomWriter::with_capacity(NoopRecorder, 32),
            protection,
            omitted_base: None,
        }
    }
}

impl<'a, R: Recorder> Serializer<'a, R> {
    /// Inspect the exact serialized content, including delimiters emitted by
    /// nested commands. Ordinary braced arguments never need this extra pass.
    pub(super) fn argument_needs_protection(
        &self,
        child: NodeId,
        mode: ContentMode,
        open: Option<Token<'_>>,
        close: Option<Token<'_>>,
        operator_name: bool,
    ) -> bool {
        if open == Some(Token::LBrace) {
            return false;
        }
        let Some(close) = close else {
            return false;
        };
        // Each node has one parent slot. Share its result with nested previews
        // so deeply nested optional arguments do not double the work per level.
        if let Some(&protected) = self
            .protection
            .borrow()
            .as_ref()
            .and_then(|map| map.get(&child))
        {
            return protected;
        }
        let mut preview = Serializer::new_preview(self.ast, self.options, self.protection);
        if operator_name {
            preview.visit_operator_name_content_node(child);
        } else {
            preview.visit_argument_content_node(child, mode);
        }
        let text = preview.finish();
        let protected = ContentBoundary::new(open, close)
            .needs_protection_iter(Token::lexer(&text).filter_map(Result::ok));
        self.protection
            .borrow_mut()
            .get_or_insert_with(FxHashMap::default)
            .insert(child, protected);
        protected
    }
}

/// Convert a serialized delimiter into its leading lexer token without
/// allocating an intermediate string.
pub(super) fn delimiter_token(delimiter: &Delimiter) -> Option<Token<'_>> {
    match delimiter {
        Delimiter::None => Some(Token::Char('.')),
        Delimiter::Char(ch) => {
            let mut buf = [0u8; 4];
            let token = Token::lexer(ch.encode_utf8(&mut buf)).next()?.ok()?;
            Some(match token {
                // A single-character input only lexes as `ControlSeq` for `\`,
                // which yields the static `" "` slice.
                Token::ControlSeq(_) => Token::ControlSeq(" "),
                Token::ActiveChar => Token::ActiveChar,
                Token::LBrace => Token::LBrace,
                Token::RBrace => Token::RBrace,
                Token::MathShift => Token::MathShift,
                Token::Alignment => Token::Alignment,
                Token::Parameter => Token::Parameter,
                Token::Superscript => Token::Superscript,
                Token::Subscript => Token::Subscript,
                Token::Star => Token::Star,
                Token::LBracket => Token::LBracket,
                Token::RBracket => Token::RBracket,
                Token::Prime(n) => Token::Prime(n),
                Token::Whitespaces => Token::Whitespaces,
                Token::Char(c) => Token::Char(c),
            })
        }
        Delimiter::Control(name) => Some(match control_seq_token_name(name) {
            "sp" => Token::Superscript,
            "sb" => Token::Subscript,
            token_name => Token::ControlSeq(token_name),
        }),
    }
}

fn control_seq_token_name(name: &str) -> &str {
    let bytes = name.as_bytes();
    let Some(&first) = bytes.first() else {
        return " ";
    };
    if first.is_ascii_alphabetic() {
        let len = bytes.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        &name[..len]
    } else if matches!(first, b'\r' | b'\n') {
        " "
    } else {
        let ch = name
            .chars()
            .next()
            .expect("non-empty string has first char");
        &name[..ch.len_utf8()]
    }
}
