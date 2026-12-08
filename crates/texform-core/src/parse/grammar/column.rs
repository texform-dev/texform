//! Lightweight column template validator aligned with MathJax `ColumnParser`
//! semantics.
//!
//! Validates array/tabular column specifications like `c|c|c`, `p{1em}`, and
//! `*{3}{c}` without constructing a structured column representation.
//!
//! Note:
//! - Built-in column handlers are supported.
//! - `\newcolumntype` runtime extensions are intentionally not supported.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

use crate::dimension::is_valid_dimension_unit;

const MAX_COLUMNS: usize = 10000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ColumnParseError {
    MaxColumns,
    BadPreamToken(char),
    MissingColumnDimOrUnits(char),
    MissingArgForColumn(char),
    MissingCloseBrace,
    ColArgNotNum,
}

impl fmt::Display for ColumnParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColumnParseError::MaxColumns => {
                write!(
                    f,
                    "Too many column specifiers (perhaps looping column definitions?)"
                )
            }
            ColumnParseError::BadPreamToken(c) => write!(f, "Illegal pream-token ({c})"),
            ColumnParseError::MissingColumnDimOrUnits(c) => write!(
                f,
                "Missing dimension or its units for {c} column declaration"
            ),
            ColumnParseError::MissingArgForColumn(c) => {
                write!(f, "Missing argument for {c} column declaration")
            }
            ColumnParseError::MissingCloseBrace => write!(f, "Missing close brace"),
            ColumnParseError::ColArgNotNum => {
                write!(f, "First argument to * column specifier must be a number")
            }
        }
    }
}

pub(super) fn validate_column_template(template: &str) -> Result<(), ColumnParseError> {
    let mut state = ColumnState::new(template);
    let mut n = 0usize;

    while state.cursor < state.template.len() {
        if n > MAX_COLUMNS {
            return Err(ColumnParseError::MaxColumns);
        }
        n += 1;
        let current_char = state
            .next_char()
            .ok_or(ColumnParseError::MissingCloseBrace)?;
        state.current_char = current_char;
        handle_column_char(current_char, &mut state)?;
    }
    Ok(())
}

struct ColumnState<'a> {
    template: Cow<'a, str>,
    cursor: usize,
    current_char: char,
}

impl<'a> ColumnState<'a> {
    fn new(template: &'a str) -> Self {
        Self {
            template: Cow::Borrowed(template),
            cursor: 0,
            current_char: '\0',
        }
    }

    fn next_char(&mut self) -> Option<char> {
        let rest = self.template.get(self.cursor..)?;
        let current_char = rest.chars().next()?;
        self.cursor += current_char.len_utf8();
        Some(current_char)
    }

    fn peek_char(&self) -> Option<char> {
        self.template.get(self.cursor..)?.chars().next()
    }

    fn get_braces_range(&mut self) -> Result<Range<usize>, ColumnParseError> {
        while matches!(self.peek_char(), Some(' ')) {
            self.next_char();
        }

        if self.cursor >= self.template.len() {
            return Err(ColumnParseError::MissingArgForColumn(self.current_char));
        }

        if self.peek_char() != Some('{') {
            let start = self.cursor;
            self.next_char()
                .ok_or(ColumnParseError::MissingArgForColumn(self.current_char))?;
            return Ok(start..self.cursor);
        }

        self.next_char(); // consume '{'
        let start = self.cursor;
        let mut braces = 1usize;

        while let Some(ch) = self.next_char() {
            match ch {
                '\\' => {
                    // Keep escaped content verbatim while skipping brace matching.
                    self.next_char();
                }
                '{' => braces += 1,
                '}' => {
                    braces -= 1;
                    if braces == 0 {
                        let end = self.cursor - 1; // consumed '}' is one byte
                        return Ok(start..end);
                    }
                }
                _ => {}
            }
        }

        Err(ColumnParseError::MissingCloseBrace)
    }
}

fn handle_column_char(c: char, state: &mut ColumnState<'_>) -> Result<(), ColumnParseError> {
    match c {
        'l' | 'c' | 'r' | '|' | ':' | ' ' => Ok(()),
        '>' | '<' | '@' | '!' => {
            state.get_braces_range()?;
            Ok(())
        }
        'p' | 'm' | 'b' => get_dimen(state),
        'w' | 'W' => {
            state.get_braces_range()?;
            get_dimen(state)
        }
        '*' => repeat(state),
        'P' | 'M' | 'B' => expand_math_column(state, c.to_ascii_lowercase()),
        _ => Err(ColumnParseError::BadPreamToken(c)),
    }
}

fn get_dimen(state: &mut ColumnState<'_>) -> Result<(), ColumnParseError> {
    let range = state.get_braces_range()?;
    if !is_valid_dimension(&state.template[range]) {
        return Err(ColumnParseError::MissingColumnDimOrUnits(
            state.current_char,
        ));
    }
    Ok(())
}

fn expand_math_column(state: &mut ColumnState<'_>, lower: char) -> Result<(), ColumnParseError> {
    let arg_range = state.get_braces_range()?;
    let arg = &state.template[arg_range];
    let rest = &state.template[state.cursor..];
    state.template = Cow::Owned(format!(">{{$}}{lower}{{{arg}}}<{{$}}{rest}"));
    state.cursor = 0;
    Ok(())
}

fn repeat(state: &mut ColumnState<'_>) -> Result<(), ColumnParseError> {
    let num_range = state.get_braces_range()?;
    let cols_range = state.get_braces_range()?;
    let num = &state.template[num_range];
    let cols = &state.template[cols_range];

    let Some(count) = num
        .parse::<isize>()
        .ok()
        .filter(|&v| v >= 0 && v.to_string() == num)
    else {
        return Err(ColumnParseError::ColArgNotNum);
    };
    let count = count as usize;

    // Guard against huge repeat counts before allocating `cols.repeat(count)`.
    if count > MAX_COLUMNS + 1 && !cols.is_empty() {
        return Err(ColumnParseError::MaxColumns);
    }

    let rest = &state.template[state.cursor..];
    state.template = Cow::Owned(format!("{}{rest}", cols.repeat(count)));
    state.cursor = 0;
    Ok(())
}

fn is_valid_dimension(raw: &str) -> bool {
    let mut rest = raw.trim();
    if rest.is_empty() {
        return false;
    }

    if let Some(after_sign) = rest.strip_prefix(['+', '-']) {
        rest = after_sign;
    }

    let int_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    rest = &rest[int_len..];

    let mut frac_len = 0usize;
    if let Some(after_sep) = rest.strip_prefix(['.', ',']) {
        frac_len = after_sep.bytes().take_while(u8::is_ascii_digit).count();
        rest = &after_sep[frac_len..];
    }

    if int_len == 0 && frac_len == 0 {
        return false;
    }

    rest = rest.trim_start();

    let unit_len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    if unit_len == 0 {
        return false;
    }

    let (unit, tail) = rest.split_at(unit_len);
    if !is_valid_dimension_unit(unit) {
        return false;
    }

    tail.is_empty()
}

#[cfg(test)]
mod tests {
    use super::{ColumnParseError, validate_column_template};

    // MathJax references:
    // - testsuite: references/mathjax/testsuite/tests/input/tex/Tex.test.ts:604
    // - testsuite: references/mathjax/testsuite/tests/input/tex/Base.test.ts:3493
    // - testsuite: references/mathjax/testsuite/tests/input/tex/Base.test.ts:3563
    // - testsuite: references/mathjax/testsuite/tests/input/tex/Base.test.ts:13775

    #[test]
    fn mjx_ref_columnlines_solid_none() {
        assert_eq!(validate_column_template("c|cc"), Ok(()));
        assert_eq!(validate_column_template("l:c|r"), Ok(()));
    }

    #[test]
    fn mjx_ref_column_gt_space() {
        assert_eq!(validate_column_template("> {x} c"), Ok(()));
        assert_eq!(validate_column_template("c < {y}"), Ok(()));
    }

    #[test]
    fn mjx_ref_bad_pream_token() {
        let err = validate_column_template("a").unwrap_err();
        assert_eq!(err, ColumnParseError::BadPreamToken('a'));
        assert_eq!(err.to_string(), "Illegal pream-token (a)");
    }

    #[test]
    fn mjx_ref_missing_close_brace() {
        let err = validate_column_template("@{x").unwrap_err();
        assert_eq!(err, ColumnParseError::MissingCloseBrace);
        assert_eq!(err.to_string(), "Missing close brace");
    }

    #[test]
    fn mjx_ref_bad_dimension() {
        let err = validate_column_template("cp{xyz}c").unwrap_err();
        assert_eq!(err, ColumnParseError::MissingColumnDimOrUnits('p'));
        assert_eq!(
            err.to_string(),
            "Missing dimension or its units for p column declaration"
        );
    }

    #[test]
    fn dimension_columns_accept_shared_unit_set_and_reject_unknown_units() {
        for unit in ["em", "ex", "pt", "pc", "px", "in", "cm", "mm", "mu"] {
            let template = format!("p{{1{unit}}}");
            assert_eq!(validate_column_template(&template), Ok(()));
        }

        // Signs, decimal dots/commas, and Unicode whitespace around units.
        assert_eq!(validate_column_template("p{ +1.5 em }"), Ok(()));
        assert_eq!(validate_column_template("m{-0,25\u{00A0}pt}"), Ok(()));
        assert_eq!(validate_column_template("b{.5ex}"), Ok(()));

        let err = validate_column_template("p{1zz}").unwrap_err();
        assert_eq!(err, ColumnParseError::MissingColumnDimOrUnits('p'));
        assert_eq!(
            validate_column_template("p{.em}"),
            Err(ColumnParseError::MissingColumnDimOrUnits('p'))
        );
        assert_eq!(
            validate_column_template("p{1em extra}"),
            Err(ColumnParseError::MissingColumnDimOrUnits('p'))
        );
    }

    #[test]
    fn mjx_ref_missing_argument() {
        let err = validate_column_template("c@").unwrap_err();
        assert_eq!(err, ColumnParseError::MissingArgForColumn('@'));
        assert_eq!(err.to_string(), "Missing argument for @ column declaration");
    }

    #[test]
    fn mjx_ref_bad_star_argument() {
        let err = validate_column_template("*{x}{x}").unwrap_err();
        assert_eq!(err, ColumnParseError::ColArgNotNum);
        assert_eq!(
            err.to_string(),
            "First argument to * column specifier must be a number"
        );
        assert_eq!(
            validate_column_template("*{-1}{c}"),
            Err(ColumnParseError::ColArgNotNum)
        );
        assert_eq!(
            validate_column_template("*{+1}{c}"),
            Err(ColumnParseError::ColArgNotNum)
        );
        assert_eq!(
            validate_column_template("*{01}{c}"),
            Err(ColumnParseError::ColArgNotNum)
        );
        // Missing second argument is reported before validating the repeat count.
        assert_eq!(
            validate_column_template("*{x}"),
            Err(ColumnParseError::MissingArgForColumn('*'))
        );
    }

    #[test]
    fn repeat_and_macro_column() {
        assert_eq!(validate_column_template("*{2}{c|}"), Ok(()));
        assert_eq!(validate_column_template("*{0}{c}"), Ok(()));
        assert_eq!(validate_column_template("*2c"), Ok(()));

        assert_eq!(validate_column_template("P{1em}"), Ok(()));
        assert_eq!(validate_column_template("M{2pt}"), Ok(()));
        assert_eq!(validate_column_template("B{3ex}"), Ok(()));

        // Macro expansion turns uppercase P/M/B into lowercase p/m/b before validation.
        assert_eq!(
            validate_column_template("P{xyz}"),
            Err(ColumnParseError::MissingColumnDimOrUnits('p'))
        );
        assert_eq!(
            validate_column_template("M{xyz}"),
            Err(ColumnParseError::MissingColumnDimOrUnits('m'))
        );
        assert_eq!(
            validate_column_template("B{xyz}"),
            Err(ColumnParseError::MissingColumnDimOrUnits('b'))
        );
        assert_eq!(
            validate_column_template("P1"),
            Err(ColumnParseError::MissingColumnDimOrUnits('p'))
        );
        assert_eq!(
            validate_column_template("P"),
            Err(ColumnParseError::MissingArgForColumn('P'))
        );
    }

    #[test]
    fn fixed_width_w_and_big_w_columns() {
        assert_eq!(validate_column_template("w{c}{1em}"), Ok(()));
        assert_eq!(validate_column_template("W{l}{2.5pt}"), Ok(()));
        assert_eq!(validate_column_template("wc{1em}"), Ok(()));

        assert_eq!(
            validate_column_template("w"),
            Err(ColumnParseError::MissingArgForColumn('w'))
        );
        assert_eq!(
            validate_column_template("w{c}"),
            Err(ColumnParseError::MissingArgForColumn('w'))
        );
        assert_eq!(
            validate_column_template("w{c}{xyz}"),
            Err(ColumnParseError::MissingColumnDimOrUnits('w'))
        );
        assert_eq!(
            validate_column_template("W{c}{xyz}"),
            Err(ColumnParseError::MissingColumnDimOrUnits('W'))
        );
    }

    #[test]
    fn escaped_and_nested_braces_in_column_arguments() {
        assert_eq!(validate_column_template(r">{\}}c"), Ok(()));
        assert_eq!(validate_column_template(r">{a{b}c}l"), Ok(()));
        assert_eq!(validate_column_template(r"@{a\{b}c"), Ok(()));
        assert_eq!(validate_column_template(r"!{x}c"), Ok(()));
        assert_eq!(
            validate_column_template(r">{\\}}c"),
            Err(ColumnParseError::BadPreamToken('}'))
        );
        assert_eq!(
            validate_column_template(r">{\"),
            Err(ColumnParseError::MissingCloseBrace)
        );
    }

    #[test]
    fn too_many_columns_and_oom_guard() {
        assert_eq!(validate_column_template("*{10000}{c}"), Ok(()));

        let err = validate_column_template("*{10001}{c}").unwrap_err();
        assert_eq!(err, ColumnParseError::MaxColumns);
        assert_eq!(
            err.to_string(),
            "Too many column specifiers (perhaps looping column definitions?)"
        );

        // Short-circuit before allocating huge repeated strings.
        assert_eq!(
            validate_column_template("*{999999999}{c}"),
            Err(ColumnParseError::MaxColumns)
        );
        // Empty repeated template does not expand to any column tokens.
        assert_eq!(validate_column_template("*{999999999}{}"), Ok(()));
    }

    #[test]
    fn at_and_bang_columns() {
        assert_eq!(validate_column_template("c@{x}!{y}c"), Ok(()));
    }
}
