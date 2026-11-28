//! Infix scope boundaries: alignment cells, alignment rows, and `\middle`
//! segments each end an infix scope, and an infix inside a list with such
//! boundaries is wrapped in a segment container (`Group(Math, Implicit)`
//! holding only the `Infix`).

use texform_core::document::Document;
use texform_core::parse::{
    AllowedMode, CommandItem, CommandKind, ContextItem, ParseConfig, ParseContext,
    ParseContextBuilder, ParseDiagnosticKind, check_no_crossing_infix_boundaries,
};
use texform_interface::syntax_node::{ArgumentValue, Delimiter, GroupKind, SyntaxNode};

/// Compact shape notation: `G[..]` implicit group, `{..}` explicit group,
/// `D(l r)[..]` delimited group, `$[..]` inline math, `name(left / right)`
/// infix, `env[..]` environment body, `S(base _sub ^sup)` scripts, and
/// `\name{arg}<delim>[dim]*` commands.
fn shape(node: &SyntaxNode) -> String {
    fn list(children: &[SyntaxNode]) -> String {
        children.iter().map(shape).collect::<Vec<_>>().join(", ")
    }
    fn delim(d: &Delimiter) -> String {
        match d {
            Delimiter::Char(c) => c.to_string(),
            other => format!("{other:?}"),
        }
    }
    fn command(name: &str, args: &[Option<texform_interface::syntax_node::Argument>]) -> String {
        let mut out = format!("\\{name}");
        for arg in args.iter().flatten() {
            match &arg.value {
                ArgumentValue::MathContent(n)
                | ArgumentValue::TextContent(n)
                | ArgumentValue::OperatorNameContent(n) => out += &format!("{{{}}}", shape(n)),
                ArgumentValue::Delimiter(d) => out += &format!("<{}>", delim(d)),
                ArgumentValue::Boolean(true) => out += "*",
                ArgumentValue::Boolean(false) => {}
                ArgumentValue::Dimension(v) => out += &format!("[{v}]"),
                other => out += &format!("{{{other:?}}}"),
            }
        }
        out
    }
    match node {
        SyntaxNode::Root { children, .. } => format!("[{}]", list(children)),
        SyntaxNode::Group { kind, children, .. } => match kind {
            GroupKind::Implicit => format!("G[{}]", list(children)),
            GroupKind::Explicit => format!("{{{}}}", list(children)),
            GroupKind::Delimited { left, right } => {
                format!("D({} {})[{}]", delim(left), delim(right), list(children))
            }
            GroupKind::InlineMath => format!("$[{}]", list(children)),
        },
        SyntaxNode::Command { name, args, .. } | SyntaxNode::Declarative { name, args } => {
            command(name, args)
        }
        SyntaxNode::Infix {
            name, left, right, ..
        } => format!("{name}({} / {})", shape(left), shape(right)),
        SyntaxNode::Environment { name, body, .. } => {
            let SyntaxNode::Group { children, .. } = body.as_ref() else {
                unreachable!("environment bodies are groups")
            };
            format!("{name}[{}]", list(children))
        }
        SyntaxNode::Scripted {
            base,
            subscript,
            superscript,
        } => {
            let mut out = format!("S({}", shape(base));
            if let Some(sub) = subscript {
                out += &format!(" _{}", shape(sub));
            }
            if let Some(sup) = superscript {
                out += &format!(" ^{}", shape(sup));
            }
            out + ")"
        }
        SyntaxNode::Error { .. } => "ERR".to_owned(),
        SyntaxNode::Char(c) => c.to_string(),
        SyntaxNode::AlignmentTab => "&".to_owned(),
        other => format!("{other:?}"),
    }
}

fn default_ctx() -> ParseContext {
    ParseContext::default()
}

/// Parse strictly, check conformance and the infix scope audit, and return
/// the root shape.
fn parse_shape_with(ctx: &ParseContext, source: &str) -> String {
    let (doc, diagnostics) = ctx
        .parse(source, &ParseConfig::STRICT)
        .try_into_document()
        .unwrap_or_else(|error| panic!("{source}: {error:?}"));
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
    let syntax = doc.to_syntax();
    Document::from_syntax_with(ctx, &syntax).expect("complete parser output must conform");
    assert_eq!(
        check_no_crossing_infix_boundaries(&syntax),
        Ok(()),
        "{source}"
    );
    shape(&syntax)
}

fn assert_shapes(ctx: &ParseContext, cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        assert_eq!(parse_shape_with(ctx, source), *expected, "{source}");
    }
}

#[test]
fn alignment_cells_and_rows_bound_infix_scope() {
    assert_shapes(
        &default_ctx(),
        &[
            (
                r"\begin{matrix} a \over b & c \end{matrix}",
                r"[matrix[G[over(a / b)], &, c]]",
            ),
            (
                r"\begin{matrix} a & b \over c \\ d \end{matrix}",
                r"[matrix[a, &, G[over(b / c)], \\, d]]",
            ),
            (
                r"\begin{matrix} a \over b \\ c \end{matrix}",
                r"[matrix[G[over(a / b)], \\, c]]",
            ),
            (
                r"\begin{gathered} a \over b \\ c \end{gathered}",
                r"[gathered[G[over(a / b)], \\, c]]",
            ),
            (
                r"\begin{matrix} a \over b & c \over d \end{matrix}",
                r"[matrix[G[over(a / b)], &, G[over(c / d)]]]",
            ),
            (
                r"\begin{matrix} a \over b \cr c \end{matrix}",
                r"[matrix[G[over(a / b)], \cr, c]]",
            ),
            (
                r"\matrix{a \over b & c \cr d}",
                r"[\matrix{G[G[over(a / b)], &, c, \cr, d]}]",
            ),
            (
                r"\pmatrix{a \over b & c}",
                r"[\pmatrix{G[G[over(a / b)], &, c]}]",
            ),
            (
                r"\sum_{\substack{a \over b \\ c}} x",
                r"[S(\sum _{\substack{G[G[over(a / b)], \\, c]}}), x]",
            ),
            (
                r"\begin{gather} a \over b \\ c \end{gather}",
                r"[gather[G[over(a / b)], \\, c]]",
            ),
        ],
    );
}

#[test]
fn row_start_rules_are_boundaries_but_mid_cell_rules_are_not() {
    assert_shapes(
        &default_ctx(),
        &[
            (
                r"\begin{array}{c}\hline a \over b \\ \hline c\end{array}",
                r"[array[\hline, G[over(a / b)], \\, \hline, c]]",
            ),
            (
                r"\begin{array}{c}\hline a \over b\end{array}",
                r"[array[\hline, G[over(a / b)]]]",
            ),
            (
                r"\begin{array}{c} a \\[2pt] \hline b \over c\end{array}",
                r"[array[a, \\[2pt], \hline, G[over(b / c)]]]",
            ),
            (
                r"\begin{array}{c} a \cr \hline b \over c\end{array}",
                r"[array[a, \cr, \hline, G[over(b / c)]]]",
            ),
            (
                r"\begin{array}{c}\hline\hline a \over b \\ \hdashline c\end{array}",
                r"[array[\hline, \hline, G[over(a / b)], \\, \hdashline, c]]",
            ),
            // A rule in the middle of a cell is cell content, so it stays in
            // the numerator.
            (
                r"\begin{array}{c} a \hline b \over c\end{array}",
                r"[array[over(G[a, \hline, b] / c)]]",
            ),
            (
                r"\begin{array}{cc} a & \hline b \over c\end{array}",
                r"[array[a, &, G[over(G[\hline, b] / c)]]]",
            ),
        ],
    );
}

#[test]
fn row_break_arguments_and_empty_segments_keep_boundaries_outside_infix() {
    assert_shapes(
        &default_ctx(),
        &[
            (
                r"\begin{matrix} a \over b \\[2pt] c \end{matrix}",
                r"[matrix[G[over(a / b)], \\[2pt], c]]",
            ),
            (
                r"\begin{matrix} a \over b \\* c \end{matrix}",
                r"[matrix[G[over(a / b)], \\*, c]]",
            ),
            (
                r"\begin{matrix} & \over b \end{matrix}",
                r"[matrix[&, G[over(G[] / b)]]]",
            ),
            (
                r"\begin{matrix} a \over & b \end{matrix}",
                r"[matrix[G[over(a / G[])], &, b]]",
            ),
            (
                r"\begin{matrix} & & a \over b \\ \end{matrix}",
                r"[matrix[&, &, G[over(a / b)], \\]]",
            ),
        ],
    );
}

#[test]
fn every_generalized_fraction_is_bounded_by_its_cell() {
    assert_shapes(
        &default_ctx(),
        &[
            (
                r"\begin{matrix} a \atop b & c \end{matrix}",
                r"[matrix[G[atop(a / b)], &, c]]",
            ),
            (
                r"\begin{matrix} a \above 1pt b & c \end{matrix}",
                r"[matrix[G[above(a / b)], &, c]]",
            ),
            (
                r"\begin{matrix} a \choose b & c \end{matrix}",
                r"[matrix[G[choose(a / b)], &, c]]",
            ),
            (
                r"\begin{matrix} a \brace b & c \end{matrix}",
                r"[matrix[G[brace(a / b)], &, c]]",
            ),
            (
                r"\begin{matrix} a \brack b & c \end{matrix}",
                r"[matrix[G[brack(a / b)], &, c]]",
            ),
            (
                r"\begin{matrix} a \overwithdelims() b & c \end{matrix}",
                r"[matrix[G[overwithdelims(a / b)], &, c]]",
            ),
            (
                r"\begin{matrix} a \atopwithdelims[] b & c \end{matrix}",
                r"[matrix[G[atopwithdelims(a / b)], &, c]]",
            ),
            (
                r"\begin{matrix} a \abovewithdelims() 2pt b & c \end{matrix}",
                r"[matrix[G[abovewithdelims(a / b)], &, c]]",
            ),
        ],
    );
}

#[test]
fn middle_bounds_infix_scope_inside_left_right() {
    assert_shapes(
        &default_ctx(),
        &[
            (
                r"\left( a, b \atop c \middle| z \right)",
                r"[D(( ))[G[atop(G[a, ,, b] / c)], \middle<|>, z]]",
            ),
            (
                r"\left( a \over b \middle| c \right)",
                r"[D(( ))[G[over(a / b)], \middle<|>, c]]",
            ),
            (
                r"\left( a \middle| b \over c \right)",
                r"[D(( ))[a, \middle<|>, G[over(b / c)]]]",
            ),
        ],
    );
}

#[test]
fn nested_alignments_bound_infix_per_list() {
    assert_shapes(
        &default_ctx(),
        &[
            (
                r"\begin{matrix} \begin{matrix} a \over b & c \end{matrix} & d \over e \end{matrix}",
                r"[matrix[matrix[G[over(a / b)], &, c], &, G[over(d / e)]]]",
            ),
            (
                r"\begin{equation} a \over b \\ c \end{equation}",
                r"[equation[G[over(a / b)], \\, c]]",
            ),
            // Non-alignment arguments treat `\\` as a boundary as well.
            (
                r"\sqrt{a \over b \\ c}",
                r"[\sqrt{G[G[over(a / b)], \\, c]}]",
            ),
            (
                r"\sqrt{a \\ b \over c}",
                r"[\sqrt{G[a, \\, G[over(b / c)]]}]",
            ),
            (
                r"\sqrt{a \over b \\ c \over d}",
                r"[\sqrt{G[G[over(a / b)], \\, G[over(c / d)]]}]",
            ),
        ],
    );
}

#[test]
fn row_breaks_outside_row_breaking_lists_are_not_boundaries() {
    assert_shapes(
        &default_ctx(),
        &[
            (r"a \over b \\ c", r"[over(a / G[b, \\, c])]"),
            (r"a \\ b \over c", r"[over(G[a, \\, b] / c)]"),
            (r"{a \over b \\ c}", r"[{over(a / G[b, \\, c])}]"),
            (r"x^{a \over b \\ c}", r"[S(x ^{over(a / G[b, \\, c])})]"),
            (
                r"\left( a \over b \\ c \right)",
                r"[D(( ))[over(a / G[b, \\, c])]]",
            ),
            (
                r"\sqrt{\left(a \over b \\ c\right)}",
                r"[\sqrt{D(( ))[over(a / G[b, \\, c])]}]",
            ),
            (
                r"\text{$a \over b \\ c$}",
                r#"[\text{$[over(a / G[b, \\, c])]}]"#,
            ),
            (
                r"\begin{matrix} a \over b \newline c \end{matrix}",
                r"[matrix[over(a / G[b, \newline, c])]]",
            ),
            (r"a \over b \newline c", r"[over(a / G[b, \newline, c])]"),
            (
                r"\left( a \over b \hline c \right)",
                r"[D(( ))[over(a / G[b, \hline, c])]]",
            ),
            // `&` and `\cr` split every math list.
            (r"a \over b & c", r"[G[over(a / b)], &, c]"),
            (r"{a & b \over c}", r"[{a, &, G[over(b / c)]}]"),
        ],
    );
}

#[test]
fn unknown_environment_bodies_are_row_breaking() {
    let source = r"\begin{unknownenv} a \over b & c \\ d \end{unknownenv}";
    let (doc, _) = default_ctx()
        .parse(source, &ParseConfig::LENIENT)
        .try_into_document()
        .unwrap();
    assert_eq!(check_no_crossing_infix_boundaries(&doc.to_syntax()), Ok(()));
    assert_eq!(
        shape(&doc.to_syntax()),
        r"[unknownenv[G[over(a / b)], &, c, \\, d]]"
    );
}

#[test]
fn unknown_boundary_commands_do_not_split_lists() {
    let ctx = ParseContextBuilder::empty()
        .item(ContextItem::from(CommandItem::new(
            "over",
            CommandKind::Infix,
            AllowedMode::Math,
            "",
        )))
        .build()
        .unwrap();
    let output = ctx.parse(
        r"\begin{matrix} a \over b \\ c \cr d \end{matrix}",
        &ParseConfig::LENIENT,
    );
    let (doc, _) = output.try_into_document().unwrap();
    assert_eq!(check_no_crossing_infix_boundaries(&doc.to_syntax()), Ok(()));
    assert_eq!(
        shape(&doc.to_syntax()),
        r"[matrix[over(a / G[b, \\, c, \cr, d])]]"
    );
}

#[test]
fn separators_never_bind_following_scripts() {
    assert_shapes(
        &default_ctx(),
        &[
            (
                r"\left(a \middle|^2 \right)",
                r"[D(( ))[a, \middle<|>, S(G[] ^2)]]",
            ),
            (
                r"\begin{array}{c}\hline^2\end{array}",
                r"[array[\hline, S(G[] ^2)]]",
            ),
            (
                r"\begin{array}{c} a \hline^2 \end{array}",
                r"[array[a, \hline, S(G[] ^2)]]",
            ),
        ],
    );
}

#[test]
fn declarations_stay_inside_their_segment_infix() {
    assert_shapes(
        &default_ctx(),
        &[
            (
                r"\substack{\rm a \over b \\ c}",
                r"[\substack{G[G[over(G[\rm, a] / b)], \\, c]}]",
            ),
            (
                r"\substack{\rm a \\ b \over c}",
                r"[\substack{G[\rm, a, \\, G[over(b / c)]]}]",
            ),
            (
                r"\begin{matrix}\rm a \over b \newline c\end{matrix}",
                r"[matrix[over(G[\rm, a] / G[b, \newline, c])]]",
            ),
            (
                r"\Braket{\rm a \over b|c}",
                r"[\Braket{over(G[\rm, a] / G[b, |, c])}]",
            ),
        ],
    );
}

#[test]
fn physics_matrix_arguments_bound_infix_scope() {
    let ctx = ParseContext::from_packages(&["base", "ams", "physics"]);
    assert_shapes(
        &ctx,
        &[(
            r"\mqty(a \over b \\ c)",
            r"[\mqty{G[G[over(a / b)], \\, c]}]",
        )],
    );
}

#[test]
fn segment_containers_serialize_as_braces_before_transform() {
    let ctx = default_ctx();
    for (source, expected) in [
        (
            r"\begin{matrix} a \over b & c \end{matrix}",
            r"\begin {matrix} { a \over b } & c \end {matrix}",
        ),
        (r"a \over b \\ c", r"a \over b \\ c"),
    ] {
        let (doc, _) = ctx
            .parse(source, &ParseConfig::STRICT)
            .try_into_document()
            .unwrap();
        assert_eq!(doc.to_latex().unwrap(), expected, "{source}");
    }
}

#[test]
fn two_infixes_in_one_segment_are_ambiguous_at_the_second() {
    let ctx = default_ctx();
    for (source, second) in [
        (
            r"\begin{matrix} a \over b \over c & d \end{matrix}",
            r"\over c",
        ),
        (
            r"\begin{matrix} a & b \atop c \choose d \end{matrix}",
            r"\choose d",
        ),
        (r"\left( a \middle| b \over c \over d \right)", r"\over d"),
    ] {
        let output = ctx.parse(source, &ParseConfig::STRICT);
        let diagnostic = output
            .diagnostics
            .first()
            .unwrap_or_else(|| panic!("{source}: expected a diagnostic"));
        assert_eq!(
            diagnostic.kind,
            ParseDiagnosticKind::AmbiguousInfix,
            "{source}"
        );
        assert_eq!(
            diagnostic.span.start,
            source.find(second).unwrap(),
            "{source}"
        );
    }
}

#[test]
fn lenient_recovery_after_a_missing_middle_delimiter_keeps_segment_shapes() {
    let source = r"\left( a \over b \middle \right)";
    let output = default_ctx().parse(source, &ParseConfig::LENIENT);
    assert!(!output.diagnostics.is_empty(), "{source}");
    let doc = output.document.expect("lenient parse keeps a document");
    assert_eq!(shape(&doc.to_syntax()), r"[D(( ))[G[over(a / b)], ERR]]");
}

#[test]
fn text_only_infix_in_math_reports_a_mode_error() {
    let ctx = ParseContextBuilder::empty()
        .packages(&["base"])
        .item(ContextItem::from(CommandItem::new(
            "textover",
            CommandKind::Infix,
            AllowedMode::Text,
            "",
        )))
        .build()
        .unwrap();
    for config in [ParseConfig::STRICT, ParseConfig::LENIENT] {
        let output = ctx.parse(r"a \textover b & c", &config);
        assert_eq!(
            output.diagnostics.first().map(|diag| diag.kind),
            Some(ParseDiagnosticKind::CommandModeError)
        );
    }
}
