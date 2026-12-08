use crate::ast::{Ast, ContentMode, Delimiter, Node};
use crate::document::NodeSlot;
use crate::lexer::Token;

use super::fragments::{FragmentKind, FragmentRole, NoopRecorder};
use super::options::Style;
use super::protection::delimiter_token;
use super::serialize;
use super::writer::{AtomKind, AtomWriter, BoundaryPolicy};

use AtomKind::{
    Brace, ControlSequence, DelimiterToken, MathChar, MathDigit, Prime, RawFragment, TextChunk,
};
use ContentMode::{Math, Text};

/// Ordinary atom: the writer decides the boundary.
const EMIT: Option<BoundaryPolicy> = Some(BoundaryPolicy::Auto);
/// Atom whose optional math spacing is suppressed by the caller.
const SUPPRESS: Option<BoundaryPolicy> = Some(BoundaryPolicy::SuppressOptionalSpace);
/// Atom appended with no boundary decision at all (star suffix, prime run).
const ATTACH: Option<BoundaryPolicy> = None;

/// Write `(mode, kind, boundary, text)` atoms with default options.
///
/// Boundary decisions never read the public token kind, role, or slot, so
/// they are pinned here and the cases vary only mode, atom kind, boundary,
/// and text.
fn write_atoms(atoms: &[(ContentMode, AtomKind, Option<BoundaryPolicy>, &str)]) -> String {
    let options = Style::Spaced.settings();
    let public = FragmentKind::Character;
    let role = FragmentRole::Leaf;
    let mut writer = AtomWriter::new(NoopRecorder);
    for (mode, kind, boundary, text) in atoms {
        match boundary {
            Some(boundary) => {
                writer.emit_with_boundary(
                    *mode, *kind, public, role, None, text, *boundary, &options,
                );
            }
            None => writer.emit_attached(*mode, *kind, public, role, None, text),
        }
    }
    writer.finish()
}

#[test]
fn serializes_error_node_as_snippet() {
    let mut ast = Ast::new();
    let error = ast.new_node(Node::Error {
        message: "unexpected".into(),
        snippet: r"\bad{".into(),
    });
    ast.append_child(ast.root(), error);

    assert_eq!(serialize(&ast), r"\bad{");
}

#[test]
fn test_atom_writer_glues_star_to_control_sequence() {
    let options = Style::Spaced.settings();
    let mut writer = AtomWriter::new(NoopRecorder);

    writer.emit(
        ContentMode::Math,
        AtomKind::ControlSequence,
        FragmentKind::ControlSequence,
        FragmentRole::Head,
        None,
        r"\operatorname",
        &options,
    );
    writer.emit_star_suffix(ContentMode::Math, Some(NodeSlot::Arg(0)));

    assert_eq!(writer.finish(), r"\operatorname*");
}

#[test]
fn lexical_separator_overrides_suppressed_optional_space() {
    let options = Style::Spaced.settings();
    let mut writer = AtomWriter::new(NoopRecorder);

    writer.emit(
        ContentMode::Math,
        AtomKind::ControlSequence,
        FragmentKind::ControlSequence,
        FragmentRole::Head,
        None,
        r"\alpha",
        &options,
    );
    writer.emit_with_boundary(
        ContentMode::Math,
        AtomKind::MathChar,
        FragmentKind::Character,
        FragmentRole::Leaf,
        None,
        "x",
        BoundaryPolicy::SuppressOptionalSpace,
        &options,
    );

    assert_eq!(writer.finish(), r"\alpha x");
}

#[test]
fn test_atom_writer_keeps_text_chunk_compact() {
    let options = Style::Spaced.settings();
    let mut writer = AtomWriter::new(NoopRecorder);

    writer.emit(
        ContentMode::Text,
        AtomKind::TextChunk,
        FragmentKind::Text,
        FragmentRole::Leaf,
        None,
        "abc",
        &options,
    );
    writer.emit(
        ContentMode::Text,
        AtomKind::TextChunk,
        FragmentKind::Text,
        FragmentRole::Leaf,
        None,
        " def",
        &options,
    );

    assert_eq!(writer.finish(), "abc def");
}

#[test]
fn ordinary_trailing_letters_are_not_control_words() {
    // Only a control sequence can absorb the next letter. A letter that
    // merely ends a text chunk must not gain a separator.
    assert_eq!(
        write_atoms(&[
            (Text, TextChunk, EMIT, "pre"),
            (Text, TextChunk, EMIT, "fix")
        ]),
        "prefix"
    );
}

#[test]
fn unicode_letter_does_not_continue_an_ascii_control_word() {
    // Control-word names are ASCII only, so no lexical separator is due;
    // math mode still applies its own optional command spacing.
    assert_eq!(
        write_atoms(&[
            (Text, ControlSequence, EMIT, r"\alpha"),
            (Text, TextChunk, EMIT, "α"),
        ]),
        "\\alphaα"
    );
    assert_eq!(
        write_atoms(&[
            (Math, ControlSequence, EMIT, r"\alpha"),
            (Math, MathChar, EMIT, "α"),
        ]),
        "\\alpha α"
    );
}

#[test]
fn whitespace_in_the_next_atom_closes_a_control_word() {
    // The next atom already starts with whitespace, so the name is
    // terminated and the original spacing survives unchanged.
    assert_eq!(
        write_atoms(&[
            (Text, ControlSequence, EMIT, r"\alpha"),
            (Text, TextChunk, EMIT, "  x"),
        ]),
        r"\alpha  x"
    );
}

#[test]
fn suppressed_boundary_drops_optional_space_but_not_control_word_separator() {
    // Suppression only cancels optional math spacing. A digit closes the
    // control word by itself, and a letter after `\,` never opened one.
    assert_eq!(
        write_atoms(&[
            (Math, ControlSequence, EMIT, r"\alpha"),
            (Math, MathDigit, SUPPRESS, "1"),
        ]),
        r"\alpha1"
    );
    assert_eq!(
        write_atoms(&[
            (Text, ControlSequence, EMIT, r"\,"),
            (Text, TextChunk, SUPPRESS, "b"),
        ]),
        r"\,b"
    );
}

#[test]
fn empty_attached_emission_does_not_close_an_open_control_word() {
    // An attached emission that writes nothing (a prime run of zero marks)
    // is not a token, so it must not replace the atom identity that the
    // next boundary check still depends on.
    assert_eq!(
        write_atoms(&[
            (Math, ControlSequence, EMIT, r"\alpha"),
            (Math, Prime, ATTACH, ""),
            (Math, MathChar, EMIT, "x"),
        ]),
        r"\alpha x"
    );
}

#[test]
fn control_word_delimiters_and_error_snippets_keep_letter_separator() {
    // `\left\langle B` and an error snippet ending in `\frac` must not
    // glue into a longer control word, even with optional space suppressed.
    assert_eq!(
        write_atoms(&[
            (Math, DelimiterToken, SUPPRESS, r"\langle"),
            (Math, MathChar, SUPPRESS, "B"),
        ]),
        r"\langle B"
    );
    assert_eq!(
        write_atoms(&[
            (Text, RawFragment, EMIT, r"\frac"),
            (Text, TextChunk, EMIT, "b"),
        ]),
        r"\frac b"
    );
    // A plain delimiter, ordinary raw letters, or `\\` before a letter
    // ends no control word.
    assert_eq!(
        write_atoms(&[
            (Math, DelimiterToken, SUPPRESS, "("),
            (Math, MathChar, SUPPRESS, "B"),
        ]),
        "(B"
    );
    assert_eq!(
        write_atoms(&[
            (Text, RawFragment, EMIT, r"\\pt"),
            (Text, TextChunk, EMIT, "b"),
        ]),
        r"\\ptb"
    );
}

#[test]
fn sibling_bracket_or_star_stays_apart_from_control_sequence() {
    // `\\ [6pt]` and `\\ *` as row content would be absorbed by `\\`'s
    // `!s !o` slots if glued.
    assert_eq!(
        write_atoms(&[
            (Math, ControlSequence, EMIT, r"\\"),
            (Math, MathChar, SUPPRESS, "["),
        ]),
        r"\\ ["
    );
    assert_eq!(
        write_atoms(&[
            (Math, ControlSequence, EMIT, r"\\"),
            (Math, MathChar, SUPPRESS, "*"),
        ]),
        r"\\ *"
    );
    let options = Style::Spaced.settings();
    let mut writer = AtomWriter::new(NoopRecorder);
    let public = FragmentKind::Character;
    let role = FragmentRole::Leaf;
    writer.emit(Math, ControlSequence, public, role, None, r"\\", &options);
    writer.emit_star_suffix(Math, Some(NodeSlot::Arg(0)));
    writer.emit_with_boundary(
        Math,
        MathChar,
        public,
        role,
        None,
        "[",
        BoundaryPolicy::SuppressOptionalSpace,
        &options,
    );
    assert_eq!(writer.finish(), r"\\* [");
}

#[test]
fn argument_owned_bracket_follows_command_spacing() {
    // Optional-argument brackets and delimiter arguments are not siblings.
    assert_eq!(
        write_atoms(&[
            (Math, ControlSequence, EMIT, r"\sqrt"),
            (Math, Brace, SUPPRESS, "["),
        ]),
        r"\sqrt["
    );
    assert_eq!(
        write_atoms(&[
            (Math, ControlSequence, EMIT, r"\big"),
            (Math, DelimiterToken, SUPPRESS, "["),
        ]),
        r"\big["
    );
}

#[test]
fn delimiter_token_matches_lexer_on_serialized_delimiter() {
    let cases = [
        Delimiter::None,
        Delimiter::Char('('),
        Delimiter::Char('{'),
        Delimiter::Char(']'),
        Delimiter::Char('\\'),
        Delimiter::Char('%'),
        Delimiter::Char(' '),
        Delimiter::Char('\x00'),
        Delimiter::Char('α'),
        Delimiter::Control("".into()),
        Delimiter::Control("langle".into()),
        Delimiter::Control("|".into()),
        Delimiter::Control("\n".into()),
        Delimiter::Control("\r\n".into()),
        Delimiter::Control("foo1".into()),
        Delimiter::Control("α".into()),
        Delimiter::Control("sp".into()),
        Delimiter::Control("sb".into()),
        Delimiter::Control("sp1".into()),
        Delimiter::Control("spadesuit".into()),
    ];
    for delimiter in &cases {
        let text = match delimiter {
            Delimiter::None => ".".to_string(),
            Delimiter::Char(ch) => ch.to_string(),
            Delimiter::Control(name) => format!(r"\{name}"),
        };
        let expected = Token::lexer(&text).next().and_then(Result::ok);
        assert_eq!(
            delimiter_token(delimiter),
            expected,
            "mismatch for delimiter {delimiter:?}"
        );
    }
}
