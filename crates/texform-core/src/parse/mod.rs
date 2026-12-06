mod config;
mod context;
pub(crate) mod cursor;
pub(crate) mod diagnostics;
mod grammar;
mod infix_scope;
pub(crate) mod parser;
pub(crate) mod recovery;
mod result;

use crate::document::Document;
use crate::lexer::{lex_source, lex_source_into_reusing};
use crate::parse::cursor::Cursor;
use crate::parse::diagnostics::finish_diagnostics;
use crate::parse::parser::TokenParser;
use texform_interface::syntax_node::SyntaxNode;

#[doc(hidden)]
pub use parser::ParseScratch;

pub use crate::knowledge::default_package_names;
pub use config::ParseConfig;
pub use context::{
    ActiveCharacterRecord, ActiveCommandRecord, ActiveDelimiterRecord, ActiveEnvironmentRecord,
    AllowedMode, ArgSpecParseError, CommandItem, CommandKind, ContentMode, ContextItem,
    DelimiterControlItem, EnvironmentItem, KnowledgeBase, KnowledgeBaseBuildError,
    KnowledgeBaseBuilder, MutationSummary, PackageLoadError, ParseContext, ParseContextBuildError,
    ParseContextBuilder,
};
pub(crate) use grammar::scalar::validate_scalar_argument;
pub use grammar::scalar::{is_backtracking_optional_scalar, optional_scalar_reads};
#[doc(hidden)]
pub use infix_scope::{InfixScopeViolation, check_no_crossing_infix_boundaries};
pub use result::{
    ParseDiagnostic, ParseDiagnosticContext, ParseDiagnosticKind, ParseError, ParseResult, Span,
};

/// Parse `src` in `mode` directly into a [`Document`] with dense spans.
pub(crate) fn parse_with_context_mode(
    ctx: &ParseContext,
    src: &str,
    config: &ParseConfig,
    mode: ContentMode,
) -> ParseResult {
    let stream = match lex_source(src) {
        Ok(stream) => stream,
        Err(diag) => {
            return ParseResult {
                document: None,
                diagnostics: vec![diag],
            };
        }
    };

    let cursor = Cursor::from_stream(&stream, src.len());
    let mut parser = TokenParser::new_with_mode(cursor, src, ctx, config, mode, true);
    let ok = parser.parse_root(mode).is_ok();
    let (ast, spans, has_errors, raw_diagnostics) = parser.into_parts();
    let diagnostics = finish_diagnostics(raw_diagnostics);

    let document = ok.then(|| Document::from_parser_ast(ctx, ast, spans, has_errors));

    ParseResult {
        document,
        diagnostics,
    }
}

/// Fast path for `TransformEngine::normalize` reusing caller-owned scratch
/// buffers (`spans`, `items_buf`, and `ast`).
///
/// On success, the parsed AST is stored in `scratch.ast`. On failure, falls
/// back to the full document parse so [`ParseError::document`] keeps spans.
pub(crate) fn parse_ast_complete_with_scratch(
    ctx: &ParseContext,
    src: &str,
    config: &ParseConfig,
    mode: ContentMode,
    scratch: &mut ParseScratch,
) -> Result<(), ParseError> {
    let tokens = match lex_source_into_reusing(src, &mut scratch.tokens, &mut scratch.spans) {
        Ok(tokens) => tokens,
        Err(diag) => {
            return Err(ParseError {
                diagnostics: vec![diag],
                document: None,
            });
        }
    };

    let (ok, has_errors, raw_diagnostics) = {
        let cursor = Cursor::new(tokens.as_slice(), &scratch.spans, src.len());
        let mut parser = TokenParser::new_with_scratch(
            cursor,
            src,
            ctx,
            config,
            mode,
            &mut scratch.ast,
            &mut scratch.items_buf,
        );
        let ok = parser.parse_root(mode).is_ok();
        let (has_errors, raw_diagnostics) =
            parser.finish_into_scratch(&mut scratch.ast, &mut scratch.items_buf);
        (ok, has_errors, raw_diagnostics)
    };
    if ok && !has_errors {
        #[cfg(debug_assertions)]
        scratch.ast.assert_invariants();
        return Ok(());
    }

    if !ok {
        return Err(ParseError {
            diagnostics: finish_diagnostics(raw_diagnostics),
            document: None,
        });
    }

    // Rare partial recovery path: re-parse with spans so `ParseError::document`
    // matches `Parser::parse().try_into_document()` exactly.
    match parse_with_context_mode(ctx, src, config, mode).try_into_document() {
        Ok(_) => unreachable!("partial parse must contain errors"),
        Err(err) => Err(err),
    }
}

/// Parse `src` in `mode` directly to a `SyntaxNode` without building a `Document`
/// or span map. Intended for read-only corpus analysis tools.
pub(crate) fn parse_syntax_with_context_mode(
    ctx: &ParseContext,
    src: &str,
    config: &ParseConfig,
    mode: ContentMode,
) -> (Option<SyntaxNode>, Vec<ParseDiagnostic>) {
    let stream = match lex_source(src) {
        Ok(stream) => stream,
        Err(diag) => return (None, vec![diag]),
    };

    let cursor = Cursor::from_stream(&stream, src.len());
    let mut parser = TokenParser::new_with_mode(cursor, src, ctx, config, mode, false);
    let ok = parser.parse_root(mode).is_ok();
    let (ast, _, _, raw_diagnostics) = parser.into_parts();
    let diagnostics = finish_diagnostics(raw_diagnostics);
    let syntax = ok.then(|| ast.to_syntax_root());

    (syntax, diagnostics)
}
