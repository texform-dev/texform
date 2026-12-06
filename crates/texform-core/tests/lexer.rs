use texform_core::lexer::Token;

#[test]
fn test_command_sequences() {
    let mut lex = Token::lexer(r"\alpha \frac \$ ~");
    assert_eq!(lex.next(), Some(Ok(Token::ControlSeq("alpha"))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::ControlSeq("frac"))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::ControlSeq("$"))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::ActiveChar)));
}

#[test]
fn kernel_script_aliases_lex_as_script_markers() {
    let tokens = |src| Token::lexer(src).map(Result::unwrap).collect::<Vec<_>>();
    assert_eq!(
        tokens(r"\sp2\sb{"),
        [
            Token::Superscript,
            Token::Char('2'),
            Token::Subscript,
            Token::LBrace
        ]
    );
    // Longest match keeps longer control words intact.
    assert_eq!(
        tokens(r"\spadesuit\sbox\spx"),
        [
            Token::ControlSeq("spadesuit"),
            Token::ControlSeq("sbox"),
            Token::ControlSeq("spx")
        ]
    );
}

#[test]
fn test_structural_tokens() {
    let mut lex = Token::lexer(r"{a^b_c}$&");
    assert_eq!(lex.next(), Some(Ok(Token::LBrace)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Ok(Token::Superscript)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));
    assert_eq!(lex.next(), Some(Ok(Token::Subscript)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('c'))));
    assert_eq!(lex.next(), Some(Ok(Token::RBrace)));
    assert_eq!(lex.next(), Some(Ok(Token::MathShift)));
    assert_eq!(lex.next(), Some(Ok(Token::Alignment)));
}

#[test]
fn test_whitespace_and_comments() {
    let mut lex = Token::lexer("a  \t\n  b % comment\nc");
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('c'))));
    assert_eq!(lex.next(), None);
}

#[test]
fn test_brackets() {
    let mut lex = Token::lexer(r"\frac[1]{2}");
    assert_eq!(lex.next(), Some(Ok(Token::ControlSeq("frac"))));
    assert_eq!(lex.next(), Some(Ok(Token::LBracket)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('1'))));
    assert_eq!(lex.next(), Some(Ok(Token::RBracket)));
    assert_eq!(lex.next(), Some(Ok(Token::LBrace)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('2'))));
    assert_eq!(lex.next(), Some(Ok(Token::RBrace)));
}

#[test]
fn test_star_token() {
    let mut lex = Token::lexer(r"\section*{Title}");
    assert_eq!(lex.next(), Some(Ok(Token::ControlSeq("section"))));
    assert_eq!(lex.next(), Some(Ok(Token::Star)));
    assert_eq!(lex.next(), Some(Ok(Token::LBrace)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('T'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('i'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('t'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('l'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('e'))));
    assert_eq!(lex.next(), Some(Ok(Token::RBrace)));

    let mut lex = Token::lexer(r"a*b");
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Ok(Token::Star)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));
}

#[test]
fn test_parameter_marker() {
    let mut lex = Token::lexer(r"#1 #2");
    assert_eq!(lex.next(), Some(Ok(Token::Parameter)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('1'))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::Parameter)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('2'))));
}

#[test]
fn test_invalid_characters() {
    let mut lex = Token::lexer("a\x00b");
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Err(())));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));

    let mut lex = Token::lexer("x\x7Fy");
    assert_eq!(lex.next(), Some(Ok(Token::Char('x'))));
    assert_eq!(lex.next(), Some(Err(())));
    assert_eq!(lex.next(), Some(Ok(Token::Char('y'))));

    let mut lex = Token::lexer("m\x01n");
    assert_eq!(lex.next(), Some(Ok(Token::Char('m'))));
    assert_eq!(lex.next(), Some(Err(())));
    assert_eq!(lex.next(), Some(Ok(Token::Char('n'))));

    // Verify all invalid ASCII control characters advance by 1 byte each.
    for byte in (0x00u8..=0x08)
        .chain(std::iter::once(0x0B))
        .chain(0x0E..=0x1F)
        .chain(std::iter::once(0x7F))
    {
        let src = format!("a{}b", byte as char);
        let items: Vec<_> = Token::lexer(&src).spanned().collect();
        assert_eq!(
            items,
            vec![
                (Ok(Token::Char('a')), 0..1),
                (Err(()), 1..2),
                (Ok(Token::Char('b')), 2..3),
            ],
            "invalid byte 0x{byte:02X}"
        );
    }
}

#[test]
fn test_active_char() {
    let mut lex = Token::lexer("a~b");
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Ok(Token::ActiveChar)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));
}

#[test]
fn test_prime_token() {
    let mut lex = Token::lexer("f'");
    assert_eq!(lex.next(), Some(Ok(Token::Char('f'))));
    assert_eq!(lex.next(), Some(Ok(Token::Prime(1))));
    assert_eq!(lex.next(), None);

    let mut lex = Token::lexer("f''");
    assert_eq!(lex.next(), Some(Ok(Token::Char('f'))));
    assert_eq!(lex.next(), Some(Ok(Token::Prime(2))));
    assert_eq!(lex.next(), None);

    // Unicode right single quotation mark (U+2019) alone and mixed with ASCII `'`.
    let items: Vec<_> = Token::lexer("f\u{2019}'\u{2019}").spanned().collect();
    assert_eq!(
        items,
        vec![(Ok(Token::Char('f')), 0..1), (Ok(Token::Prime(3)), 1..8),]
    );
}

#[test]
fn carriage_return_tokenizes_as_whitespace() {
    let mut lex = Token::lexer("a\rb");
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));
    assert_eq!(lex.next(), None);

    let mut lex = Token::lexer("a\r\nb");
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));
    assert_eq!(lex.next(), None);

    let mut lex = Token::lexer("a \r\n\t b");
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));
    assert_eq!(lex.next(), None);
}

#[test]
fn comment_stops_at_carriage_return() {
    let mut lex = Token::lexer("%c\rnext");
    assert_eq!(lex.next(), Some(Ok(Token::Char('n'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('e'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('x'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('t'))));
    assert_eq!(lex.next(), None);

    let mut lex = Token::lexer("%c\r\nnext");
    assert_eq!(lex.next(), Some(Ok(Token::Char('n'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('e'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('x'))));
    assert_eq!(lex.next(), Some(Ok(Token::Char('t'))));
    assert_eq!(lex.next(), None);

    // Consecutive comment lines and comment ending at EOF.
    let items: Vec<_> = Token::lexer("%first\n%second\r\na%eof").spanned().collect();
    assert_eq!(items, vec![(Ok(Token::Char('a')), 16..17)]);
}

#[test]
fn test_nbsp_whitespace() {
    let mut lex = Token::lexer("a\u{00A0}b");
    assert_eq!(lex.next(), Some(Ok(Token::Char('a'))));
    assert_eq!(lex.next(), Some(Ok(Token::Whitespaces)));
    assert_eq!(lex.next(), Some(Ok(Token::Char('b'))));

    let items: Vec<_> = Token::lexer("a \u{00A0}\t b").spanned().collect();
    assert_eq!(
        items,
        vec![
            (Ok(Token::Char('a')), 0..1),
            (Ok(Token::Whitespaces), 1..6),
            (Ok(Token::Char('b')), 6..7),
        ]
    );

    let items: Vec<_> = Token::lexer("\u{00A0} \u{00A0}x").spanned().collect();
    assert_eq!(
        items,
        vec![(Ok(Token::Whitespaces), 0..5), (Ok(Token::Char('x')), 5..6),]
    );
}

#[test]
fn multibyte_utf8_characters_and_control_symbols() {
    let items: Vec<_> = Token::lexer("é∑\\é").spanned().collect();
    assert_eq!(
        items,
        vec![
            (Ok(Token::Char('é')), 0..2),
            (Ok(Token::Char('∑')), 2..5),
            (Ok(Token::ControlSeq("é")), 5..8),
        ]
    );
}

#[test]
fn whitespace_predicate_matches_token_whitespaces_membership() {
    use texform_core::lexer::is_whitespace_char;

    let included = [' ', '\t', '\n', '\r', '\u{000C}', '\u{00A0}'];
    for ch in included {
        assert!(is_whitespace_char(ch), "predicate should accept {ch:?}");
        let source = ch.to_string();
        let mut lex = Token::lexer(&source);
        assert_eq!(
            lex.next(),
            Some(Ok(Token::Whitespaces)),
            "{ch:?} should tokenize as Whitespaces"
        );
        assert_eq!(lex.next(), None);
    }

    let excluded = ['\u{2007}', '\u{202F}', '\u{3000}'];
    for ch in excluded {
        assert!(!is_whitespace_char(ch), "predicate should reject {ch:?}");
        let source = ch.to_string();
        let mut lex = Token::lexer(&source);
        assert_eq!(
            lex.next(),
            Some(Ok(Token::Char(ch))),
            "{ch:?} should tokenize as Char"
        );
        assert_eq!(lex.next(), None);
    }
}

#[test]
fn isolated_backslash_at_end_of_line_is_a_control_space() {
    for source in ["\\", "\\\n", "\\\r\n", "\\\r", "\\ "] {
        assert_eq!(
            Token::lexer(source).next(),
            Some(Ok(Token::ControlSeq(" "))),
            "{source:?}"
        );
    }
    assert_eq!(
        Token::lexer(r"\\").next(),
        Some(Ok(Token::ControlSeq("\\")))
    );
    assert_eq!(Token::lexer(r"\x").next(), Some(Ok(Token::ControlSeq("x"))));
}

#[test]
fn control_space_consumes_its_line_ending() {
    for source in ["\\\nx", "\\\r\nx", "\\\rx"] {
        assert_eq!(
            Token::lexer(source).collect::<Result<Vec<_>, _>>().unwrap(),
            vec![Token::ControlSeq(" "), Token::Char('x')]
        );
    }
}
