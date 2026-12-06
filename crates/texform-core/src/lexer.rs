//! Hand-written LaTeX lexical analyzer.
//!
//! The lexer maps LaTeX source bytes into a flat stream of [`Token`]s in a
//! single pass. It follows the TeX catcode model in a simplified form:
//!
//! - Catcode 0 (Escape) triggers control-sequence scanning.
//! - Catcodes 1–8 map to dedicated structural tokens.
//! - Catcode 10 (Spacer) and catcode 14 (Comment) are handled as
//!   whitespace collapsing and comment skipping.
//! - Catcodes 11/12 (Letter/Other) fall through to [`Token::Char`].
//! - Catcodes 9 (Ignore) and 15 (Invalid) produce lexer errors (`Err(())`).
//!
//! The lexer is intentionally lossy: comments are discarded and runs of
//! whitespace are collapsed, matching TeXForm's normalization goals.

use std::iter::FusedIterator;
use std::ops::Range;

use crate::parse::{ParseDiagnostic, ParseDiagnosticKind, Span};

/// Token types for LaTeX lexical analysis.
///
/// This lexer recognizes LaTeX tokens based on character categories (catcode).
/// It provides a simplified view where special characters and control sequences
/// are identified, while preserving enough information for parsing.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Token<'src> {
    // --- Control Sequences ---
    /// Control sequence: `\command`
    /// - catcode 0 (Escape): backslash triggers control sequence scanning
    /// - Matches `\<letters>` (control word) or `\<single-char>` (control symbol)
    /// - Trailing `\` or `\` before a line ending (`\r\n`, `\r`, `\n`) normalizes to `" "`
    /// - Returns the command name without the backslash
    ControlSeq(&'src str),

    /// Active character: `~`
    /// - catcode 13: Active Character
    /// - Treated as a command without an escape character
    /// - In LaTeX, `~` produces a non-breaking space
    ActiveChar,

    // --- Structural Tokens ---
    /// Left brace: `{`
    /// - catcode 1: Begin Group
    /// - Used for grouping and delimiting arguments
    LBrace,

    /// Right brace: `}`
    /// - catcode 2: End Group
    /// - Closes groups started by [`Token::LBrace`]
    RBrace,

    /// Dollar sign: `$`
    /// - catcode 3: Math Shift
    /// - Toggles inline math mode; `$$` indicates display math
    MathShift,

    /// Ampersand: `&`
    /// - catcode 4: Alignment Tab
    /// - Used in tables and alignment environments
    Alignment,

    /// Hash/pound sign: `#`
    /// - catcode 6: Parameter
    /// - Used in macro definitions and arguments
    Parameter,

    /// Caret: `^`, or the control word `\sp`
    /// - catcode 7: Superscript
    /// - Indicates superscript in math mode
    /// - The LaTeX kernel defines `\let\sp=^`, so `\sp` is the same token
    ///   to TeX and never reaches command lookup; a longer control word such
    ///   as `\spadesuit` still lexes as [`Token::ControlSeq`]
    Superscript,

    /// Underscore: `_`, or the control word `\sb`
    /// - catcode 8: Subscript
    /// - Indicates subscript in math mode
    /// - `\sb` follows the kernel's `\let\sb=_`, like `\sp` above
    Subscript,

    /// Star/asterisk: `*`
    /// - catcode 12: Other
    /// - Used for starred command variants (e.g., `\section*`)
    /// - Must be checked immediately after command names
    Star,

    /// Left bracket: `[`
    /// - catcode 12: Other
    /// - Often used for optional arguments
    LBracket,

    /// Right bracket: `]`
    /// - catcode 12: Other
    /// - Closes optional arguments
    RBracket,

    /// Prime mark(s): one or more `'` or U+2019
    /// - In math mode, represents derivative notation (`f' = f^\prime`)
    /// - Multiple primes are common: `f''`, `f'''`
    /// - Stores the count to simplify parser handling
    Prime(usize),

    // --- Whitespace ---
    /// Whitespace: spaces, tabs, CR/LF newlines, form feeds, non-breaking space
    /// - catcode 10: Spacer
    /// - Multiple consecutive whitespace characters are merged
    /// - CR is treated as a line ending, matching TeX catcode 5 (end of line)
    /// - Includes U+00A0 (non-breaking space) for copy-paste behavior
    ///
    /// Character membership matches [`is_whitespace_char`].
    Whitespaces,

    // --- Character Tokens ---
    /// Regular character: letters, digits, punctuation, Unicode (excluding invalid chars)
    /// - catcode 11: Letter (`a-z`, `A-Z`)
    /// - catcode 12: Other (digits, punctuation, etc.)
    /// - Matches any single printable character not covered by the rules above
    ///
    /// ASCII control characters outside whitespace (`0x00..=0x08`, `0x0B`,
    /// `0x0E..=0x1F`, and `0x7F`) are rejected and yield a lexing error.
    Char(char),
}

impl<'src> Token<'src> {
    /// Create a streaming lexer over `src`.
    #[inline]
    pub fn lexer(src: &'src str) -> Lexer<'src> {
        Lexer { src, pos: 0 }
    }
}

/// Streaming iterator yielding `Result<Token<'src>, ()>` values from LaTeX source.
#[derive(Debug, Clone)]
pub struct Lexer<'src> {
    src: &'src str,
    pos: usize,
}

impl<'src> Lexer<'src> {
    /// Wrap this lexer to yield `(Result<Token<'src>, ()>, Range<usize>)` pairs
    /// with byte offsets into the source string.
    #[inline]
    pub fn spanned(self) -> SpannedLexer<'src> {
        SpannedLexer { inner: self }
    }
}

impl<'src> Iterator for Lexer<'src> {
    type Item = Result<Token<'src>, ()>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        scan_next(self.src, &mut self.pos).map(|(tok, _, _)| tok)
    }
}

impl FusedIterator for Lexer<'_> {}

/// Streaming iterator yielding `(Result<Token<'src>, ()>, Range<usize>)` pairs.
#[derive(Debug, Clone)]
pub struct SpannedLexer<'src> {
    inner: Lexer<'src>,
}

impl<'src> Iterator for SpannedLexer<'src> {
    type Item = (Result<Token<'src>, ()>, Range<usize>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        scan_next(self.inner.src, &mut self.inner.pos).map(|(tok, start, end)| (tok, start..end))
    }
}

impl FusedIterator for SpannedLexer<'_> {}

/// Ordinary whitespace characters recognized by [`Token::Whitespaces`].
///
/// Matches SPACE, TAB, LF, CR, FORM FEED, and NO-BREAK SPACE. Other Unicode
/// whitespace (for example U+2007, U+202F, U+3000) is intentionally excluded
/// and tokenizes as [`Token::Char`].
#[inline]
pub fn is_whitespace_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000C}' | '\u{00A0}')
}

/// Parallel token and span buffers produced by lexical analysis (SoA layout).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TokenStream<'src> {
    pub tokens: Vec<Token<'src>>,
    pub spans: Vec<Span>,
}

/// ASCII byte dispatch table for the scanner fast path.
///
/// `0` means ordinary printable ASCII character (`Token::Char(b as char)`).
/// `1` means whitespace, special TeX byte, or invalid control byte that needs
/// dedicated handling.
const ASCII_SPECIAL: [u8; 128] = {
    let mut t = [0u8; 128];
    // Control chars 0x00..=0x1F and DEL 0x7F
    let mut i = 0;
    while i < 0x20 {
        t[i] = 1;
        i += 1;
    }
    t[0x7F] = 1;
    // Special TeX characters & space
    t[b' ' as usize] = 1;
    t[b'\\' as usize] = 1;
    t[b'{' as usize] = 1;
    t[b'}' as usize] = 1;
    t[b'^' as usize] = 1;
    t[b'_' as usize] = 1;
    t[b'[' as usize] = 1;
    t[b']' as usize] = 1;
    t[b'&' as usize] = 1;
    t[b'$' as usize] = 1;
    t[b'*' as usize] = 1;
    t[b'~' as usize] = 1;
    t[b'#' as usize] = 1;
    t[b'\'' as usize] = 1;
    t[b'%' as usize] = 1;
    t
};

/// Advance past consecutive ASCII whitespace and UTF-8 U+00A0 bytes from `i`.
#[inline(always)]
fn scan_whitespace(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    while i < len {
        let nb = bytes[i];
        if matches!(nb, b' ' | b'\t' | b'\n' | b'\r' | b'\x0C') {
            i += 1;
        } else if nb == 0xC2 && i + 1 < len && bytes[i + 1] == 0xA0 {
            i += 2;
        } else {
            break;
        }
    }
    i
}

/// Advance past consecutive ASCII `'` and UTF-8 U+2019 prime marks from `i`.
///
/// Returns `(count, end_offset)` for the marks consumed starting at `i`.
#[inline(always)]
fn scan_primes(bytes: &[u8], mut i: usize) -> (usize, usize) {
    let len = bytes.len();
    let mut count = 0usize;
    while i < len {
        if bytes[i] == b'\'' {
            count += 1;
            i += 1;
        } else if bytes[i] == 0xE2 && i + 2 < len && bytes[i + 1] == 0x80 && bytes[i + 2] == 0x99 {
            count += 1;
            i += 3;
        } else {
            break;
        }
    }
    (count, i)
}

/// Scan a control sequence starting at the backslash byte `start`.
///
/// Preserves TeX longest-match semantics for control words (`\sp` / `\sb` map
/// to script markers, while `\spadesuit` stays a control word) and normalizes
/// trailing `\` or `\` before CR/LF/CRLF into `Token::ControlSeq(" ")`.
#[inline(always)]
fn scan_control_seq<'src>(src: &'src str, bytes: &[u8], start: usize) -> (Token<'src>, usize) {
    let len = bytes.len();
    let mut i = start + 1;
    if i >= len {
        return (Token::ControlSeq(" "), i);
    }
    let next = bytes[i];
    if next.is_ascii_alphabetic() {
        i += 1;
        while i < len && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        let name = &src[start + 1..i];
        let tok = match name {
            "sp" => Token::Superscript,
            "sb" => Token::Subscript,
            _ => Token::ControlSeq(name),
        };
        (tok, i)
    } else if next == b'\r' {
        i += 1;
        if i < len && bytes[i] == b'\n' {
            i += 1;
        }
        (Token::ControlSeq(" "), i)
    } else if next == b'\n' {
        (Token::ControlSeq(" "), i + 1)
    } else if next < 0x80 {
        i += 1;
        (Token::ControlSeq(&src[start + 1..i]), i)
    } else {
        let ch = src[i..].chars().next().unwrap();
        i += ch.len_utf8();
        (Token::ControlSeq(&src[start + 1..i]), i)
    }
}

/// Scan the next token (or invalid-character error) from `src` at `*pos`,
/// skipping any `%[^\r\n]*\r?\n?` comments.
#[inline(always)]
fn scan_next<'src>(
    src: &'src str,
    pos: &mut usize,
) -> Option<(Result<Token<'src>, ()>, usize, usize)> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = *pos;

    loop {
        if i >= len {
            *pos = i;
            return None;
        }
        let start = i;
        let b = bytes[i];

        if b < 0x80 && ASCII_SPECIAL[b as usize] == 0 {
            let end = start + 1;
            *pos = end;
            return Some((Ok(Token::Char(b as char)), start, end));
        }

        match b {
            b'%' => {
                // Skip `%[^\r\n]*\r?\n?` comment and continue scanning.
                i += 1;
                while i < len && bytes[i] != b'\r' && bytes[i] != b'\n' {
                    i += 1;
                }
                if i < len && bytes[i] == b'\r' {
                    i += 1;
                }
                if i < len && bytes[i] == b'\n' {
                    i += 1;
                }
            }
            b'\\' => {
                let (tok, end) = scan_control_seq(src, bytes, start);
                *pos = end;
                return Some((Ok(tok), start, end));
            }
            b'{' | b'}' | b'^' | b'_' | b'[' | b']' | b'&' | b'$' | b'*' | b'~' | b'#' => {
                let tok = match b {
                    b'{' => Token::LBrace,
                    b'}' => Token::RBrace,
                    b'^' => Token::Superscript,
                    b'_' => Token::Subscript,
                    b'[' => Token::LBracket,
                    b']' => Token::RBracket,
                    b'&' => Token::Alignment,
                    b'$' => Token::MathShift,
                    b'*' => Token::Star,
                    b'~' => Token::ActiveChar,
                    b'#' => Token::Parameter,
                    _ => unreachable!(),
                };
                let end = start + 1;
                *pos = end;
                return Some((Ok(tok), start, end));
            }
            b' ' | b'\t' | b'\n' | b'\r' | b'\x0C' => {
                let end = scan_whitespace(bytes, start + 1);
                *pos = end;
                return Some((Ok(Token::Whitespaces), start, end));
            }
            b'\'' => {
                let (extra, end) = scan_primes(bytes, start + 1);
                *pos = end;
                return Some((Ok(Token::Prime(1 + extra)), start, end));
            }
            0x80..=0xFF => {
                if b == 0xC2 && start + 1 < len && bytes[start + 1] == 0xA0 {
                    let end = scan_whitespace(bytes, start + 2);
                    *pos = end;
                    return Some((Ok(Token::Whitespaces), start, end));
                }
                if b == 0xE2
                    && start + 2 < len
                    && bytes[start + 1] == 0x80
                    && bytes[start + 2] == 0x99
                {
                    let (extra, end) = scan_primes(bytes, start + 3);
                    *pos = end;
                    return Some((Ok(Token::Prime(1 + extra)), start, end));
                }
                let ch = src[start..].chars().next().unwrap();
                let end = start + ch.len_utf8();
                *pos = end;
                return Some((Ok(Token::Char(ch)), start, end));
            }
            // Remaining bytes are invalid ASCII control characters
            // (`0x00..=0x08`, `0x0B`, `0x0E..=0x1F`) and DEL (`0x7F`).
            _ => {
                let end = start + 1;
                *pos = end;
                return Some((Err(()), start, end));
            }
        }
    }
}

/// Unwind-safe RAII lease borrowing a reusable `Vec<Token<'static>>` allocation
/// for a shorter source lifetime `'src`.
///
/// The backing vector is always empty before the lease starts and cleared
/// before returning to the owner on drop, so no `'src` reference can ever
/// outlive its borrow.
pub(crate) struct TokenBufLease<'a, 'src> {
    owner: &'a mut Vec<Token<'static>>,
    tokens: std::mem::ManuallyDrop<Vec<Token<'src>>>,
}

impl<'a, 'src> TokenBufLease<'a, 'src> {
    #[inline]
    fn checkout(owner: &'a mut Vec<Token<'static>>) -> Self {
        debug_assert!(owner.is_empty());
        owner.clear();
        let raw = std::mem::take(owner);
        let mut raw = std::mem::ManuallyDrop::new(raw);
        let ptr = raw.as_mut_ptr();
        let cap = raw.capacity();
        // SAFETY: `Token<'static>` and `Token<'src>` are the same type differing
        // only in lifetime, with identical size/align. `len == 0` so no elements
        // are alive during the lifetime rebind.
        let tokens = unsafe { Vec::from_raw_parts(ptr.cast::<Token<'src>>(), 0, cap) };
        Self {
            owner,
            tokens: std::mem::ManuallyDrop::new(tokens),
        }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[Token<'src>] {
        &self.tokens
    }
}

impl Drop for TokenBufLease<'_, '_> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: `self.tokens` is taken once here in `Drop`. Clearing first
        // guarantees `len == 0` so no `'src` reference survives rebinding to
        // `'static`.
        let mut tokens = unsafe { std::mem::ManuallyDrop::take(&mut self.tokens) };
        tokens.clear();
        let mut tokens = std::mem::ManuallyDrop::new(tokens);
        let ptr = tokens.as_mut_ptr();
        let cap = tokens.capacity();
        *self.owner = unsafe { Vec::from_raw_parts(ptr.cast::<Token<'static>>(), 0, cap) };
    }
}

/// Lex the whole source, reporting the first untokenizable character.
pub(crate) fn lex_source(src: &str) -> Result<TokenStream<'_>, ParseDiagnostic> {
    let mut tokens = Vec::new();
    let mut spans = Vec::new();
    lex_source_into_vecs(src, &mut tokens, &mut spans)?;
    Ok(TokenStream { tokens, spans })
}

/// Lex `src` reusing caller-owned `token_buf` and `spans` allocations with
/// zero per-formula heap allocations once warmed up.
pub(crate) fn lex_source_into_reusing<'a, 'src>(
    src: &'src str,
    token_buf: &'a mut Vec<Token<'static>>,
    spans: &mut Vec<Span>,
) -> Result<TokenBufLease<'a, 'src>, ParseDiagnostic> {
    let mut lease = TokenBufLease::checkout(token_buf);
    lex_source_into_vecs(src, &mut lease.tokens, spans)?;
    Ok(lease)
}

#[cold]
#[inline(never)]
fn invalid_char_diagnostic(src: &str, start: usize, end: usize) -> ParseDiagnostic {
    let slice = &src[start..end];
    ParseDiagnostic {
        kind: ParseDiagnosticKind::InvalidCharacter,
        message: format!("Invalid character {slice:?} at byte offset {start}..{end}"),
        span: Span::new(start, end),
        expected: Vec::new(),
        found: Some(slice.to_owned()),
        contexts: Vec::new(),
    }
}

/// Core batch scanner writing directly into pre-reserved `tokens` and `spans`
/// buffers without per-token capacity checks.
fn lex_source_into_vecs<'src>(
    src: &'src str,
    tokens: &mut Vec<Token<'src>>,
    spans: &mut Vec<Span>,
) -> Result<(), ParseDiagnostic> {
    const {
        assert!(!std::mem::needs_drop::<Token<'static>>());
        assert!(!std::mem::needs_drop::<Span>());
    }

    let len = src.len();
    // Every token consumes at least 1 byte, so `len` is a strict upper bound
    // on emitted token count, eliminating capacity checks inside the scan loop.
    tokens.clear();
    spans.clear();
    tokens.reserve(len);
    spans.reserve(len);
    let tok_ptr = tokens.as_mut_ptr();
    let span_ptr = spans.as_mut_ptr();
    let mut count = 0usize;
    let mut pos = 0usize;

    while let Some((res, start, end)) = scan_next(src, &mut pos) {
        let Ok(tok) = res else {
            // Early return leaves `len == 0`; the compile-time `!needs_drop`
            // assertions above guarantee no leak from slots `0..count`.
            return Err(invalid_char_diagnostic(src, start, end));
        };
        debug_assert!(count < len);
        // SAFETY: `tokens` and `spans` both have capacity >= `len`, and every
        // emitted token advances `pos` by at least 1 byte so `count < len`.
        unsafe {
            tok_ptr.add(count).write(tok);
            span_ptr.add(count).write(Span::new(start, end));
        }
        count += 1;
    }

    // SAFETY: `0..count` in both `tokens` and `spans` were initialized above.
    unsafe {
        tokens.set_len(count);
        spans.set_len(count);
    }
    Ok(())
}

impl std::fmt::Display for Token<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Token::ControlSeq(name) => write!(f, "\\{name}"),
            Token::ActiveChar => write!(f, "~"),
            Token::LBrace => write!(f, "{{"),
            Token::RBrace => write!(f, "}}"),
            Token::MathShift => write!(f, "$"),
            Token::Alignment => write!(f, "&"),
            Token::Parameter => write!(f, "#"),
            Token::Superscript => write!(f, "^"),
            Token::Subscript => write!(f, "_"),
            Token::Star => write!(f, "*"),
            Token::LBracket => write!(f, "["),
            Token::RBracket => write!(f, "]"),
            Token::Prime(n) => {
                for _ in 0..*n {
                    write!(f, "'")?;
                }
                Ok(())
            }
            Token::Whitespaces => write!(f, " "),
            Token::Char(c) => write!(f, "{c}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{ParseConfig, ParseContext};

    #[test]
    fn lex_source_collects_tokens_and_byte_spans() {
        let stream = lex_source(r"\alpha + é''\\").expect("valid input should lex");
        assert_eq!(
            stream.tokens,
            vec![
                Token::ControlSeq("alpha"),
                Token::Whitespaces,
                Token::Char('+'),
                Token::Whitespaces,
                Token::Char('é'),
                Token::Prime(2),
                Token::ControlSeq("\\"),
            ]
        );
        assert_eq!(
            stream.spans,
            vec![
                Span::new(0, 6),
                Span::new(6, 7),
                Span::new(7, 8),
                Span::new(8, 9),
                Span::new(9, 11),
                Span::new(11, 13),
                Span::new(13, 15),
            ]
        );
    }

    #[test]
    fn lex_source_skips_comments_and_preserves_subsequent_spans() {
        let src = "a% ignore\r\nb % tail";
        let stream = lex_source(src).expect("comments should be skipped");
        assert_eq!(
            stream.tokens,
            vec![Token::Char('a'), Token::Char('b'), Token::Whitespaces]
        );
        assert_eq!(
            stream.spans,
            vec![Span::new(0, 1), Span::new(11, 12), Span::new(12, 13)]
        );
    }

    #[test]
    fn lex_source_matches_token_lexer_across_edge_cases() {
        let cases = [
            "",
            r"\alpha + é''\\",
            r"\sp2\sb{\spadesuit\sbox}",
            "\\",
            "\\\n",
            "\\\r\n",
            "\\\r",
            "\\\nx\\\r\ny\\\rz",
            "\\é\\ ",
            "%c1\n%c2\r\n%c3\ra%eof",
            "a\u{00A0} \t\x0C\r\n\u{00A0}b",
            "f'f\u{2019}f'\u{2019}'f\u{2019}\u{2019}",
            "{a^b_c}[d]&*$~#∑π漢字",
            "\u{2007}\u{202F}\u{3000}",
            "é\u{0}x",
            "x\x0By",
            "x\x1Fy",
            "x\x7Fy",
        ];

        for src in cases {
            let mut expected_tokens = Vec::new();
            let mut expected_spans = Vec::new();
            let mut first_err = None;
            for (res, range) in Token::lexer(src).spanned() {
                match res {
                    Ok(tok) => {
                        expected_tokens.push(tok);
                        expected_spans.push(Span::new(range.start, range.end));
                    }
                    Err(()) => {
                        first_err = Some(Span::new(range.start, range.end));
                        break;
                    }
                }
            }

            match lex_source(src) {
                Ok(stream) => {
                    assert!(first_err.is_none(), "expected error for {src:?}");
                    assert_eq!(
                        stream.tokens, expected_tokens,
                        "tokens mismatch for {src:?}"
                    );
                    assert_eq!(stream.spans, expected_spans, "spans mismatch for {src:?}");
                }
                Err(diag) => {
                    assert_eq!(
                        Some(diag.span),
                        first_err,
                        "error span mismatch for {src:?}"
                    );
                    assert_eq!(diag.kind, ParseDiagnosticKind::InvalidCharacter);
                }
            }
        }
    }

    #[test]
    fn lex_source_invalid_character_matches_parse_diagnostic() {
        let ctx = ParseContext::shared();
        let config = ParseConfig::default();
        for src in ["é\u{0}x", "\\begin{matrix}\u{1b}\\left x", "x\x7Fy"] {
            let lex_diag = lex_source(src).expect_err("invalid character should fail");
            let parse_result = ctx.parse(src, &config);
            assert!(parse_result.document.is_none());
            assert_eq!(parse_result.diagnostics.len(), 1);
            assert_eq!(lex_diag, parse_result.diagnostics[0], "{src:?}");
            assert_eq!(lex_diag.kind, ParseDiagnosticKind::InvalidCharacter);
            assert!(lex_diag.expected.is_empty());
            assert!(lex_diag.contexts.is_empty());
        }
    }
}
