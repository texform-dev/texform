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
pub(crate) use grammar::escaped_symbol_char;
pub(crate) use grammar::scalar::validate_scalar_argument;
pub use grammar::scalar::{
    is_backtracking_optional_scalar, optional_scalar_reads, row_break_rejects,
};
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

fn parse_ast_into_scratch(
    ctx: &ParseContext,
    src: &str,
    config: &ParseConfig,
    mode: ContentMode,
    scratch: &mut ParseScratch,
) -> Result<(bool, bool), ParseDiagnostic> {
    let tokens = lex_source_into_reusing(src, &mut scratch.tokens, &mut scratch.spans)?;
    let cursor = Cursor::new(tokens.as_slice(), &scratch.spans, src.len());
    let mut parser = TokenParser::new_with_scratch(
        cursor,
        src,
        ctx,
        config,
        mode,
        &mut scratch.ast,
        &mut scratch.buffers,
    );
    let ok = parser.parse_root(mode).is_ok();
    let has_errors = parser.finish_into_scratch(&mut scratch.ast, &mut scratch.buffers);
    Ok((ok, has_errors))
}

/// Fast path for `TransformEngine::normalize` and corpus analysis reusing
/// caller-owned scratch buffers for lexing and parsing.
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
    let (ok, has_errors) = match parse_ast_into_scratch(ctx, src, config, mode, scratch) {
        Ok(outcome) => outcome,
        Err(diag) => {
            return Err(ParseError {
                diagnostics: vec![diag],
                document: None,
            });
        }
    };
    if !ok {
        return Err(ParseError {
            diagnostics: finish_diagnostics(std::mem::take(&mut scratch.buffers.diagnostics)),
            document: None,
        });
    }

    scratch.buffers.diagnostics.clear();

    if !has_errors {
        #[cfg(debug_assertions)]
        scratch.ast.assert_invariants();
        return Ok(());
    }

    // Rare partial recovery path: re-parse with spans so `ParseError::document`
    // matches `Parser::parse().try_into_document()` exactly.
    match parse_with_context_mode(ctx, src, config, mode).try_into_document() {
        Ok(_) => unreachable!("partial parse must contain errors"),
        Err(err) => Err(err),
    }
}

/// Parse `src` in `mode` directly into `scratch.ast`, returning `true` only
/// when parsing succeeds with zero diagnostics and no error nodes.
///
/// Intended for read-only corpus analysis tools that skip any formula with
/// diagnostics and do not need spans or formatted diagnostic objects.
pub(crate) fn parse_ast_clean_with_scratch(
    ctx: &ParseContext,
    src: &str,
    config: &ParseConfig,
    mode: ContentMode,
    scratch: &mut ParseScratch,
) -> bool {
    let Ok((ok, has_errors)) = parse_ast_into_scratch(ctx, src, config, mode, scratch) else {
        return false;
    };
    let clean = ok && !has_errors && scratch.buffers.diagnostics.is_empty();
    scratch.buffers.diagnostics.clear();
    if clean {
        #[cfg(debug_assertions)]
        scratch.ast.assert_invariants();
    }
    clean
}
