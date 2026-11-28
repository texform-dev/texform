//! Generalized fractions whose scope ends at alignment cells, rows, and
//! `\middle` segments are rewritten per segment under every profile, and
//! no transform output lets an infix operand cross a list boundary.

use texform_core::ast::Ast;
use texform_core::parse::{ParseContext, check_no_crossing_infix_boundaries};
use texform_core::serialize::serialize;
use texform_transform::rewrite::all_rules;
use texform_transform::round_trip::{self, PACKAGE_SETS, PROFILES, parse};
use texform_transform::{BuildConfig, Profile, TransformContext};

fn assert_audit_passes(ast: &Ast, context: &str) {
    assert_eq!(
        check_no_crossing_infix_boundaries(&ast.to_syntax_root()),
        Ok(()),
        "{context}"
    );
}

fn run(engine: &TransformContext, parse_ctx: &ParseContext, source: &str) -> String {
    let mut ast = parse(parse_ctx, source).unwrap_or_else(|| panic!("{source} should parse"));
    assert_audit_passes(&ast, source);
    engine
        .run(&mut ast, parse_ctx)
        .unwrap_or_else(|error| panic!("{source}: {error}"));
    assert_audit_passes(&ast, source);
    serialize(&ast)
}

#[test]
fn infix_is_rewritten_within_its_segment_under_every_profile() {
    // (source, Authoring output, output of the other profiles when different)
    let default_cases: &[(&str, &str, Option<&str>)] = &[
        (
            r"\begin{matrix} a \over b & c \end{matrix}",
            r"\begin {matrix} \frac { a } { b } & c \end {matrix}",
            None,
        ),
        (
            r"\begin{matrix} a \over b \\ c \end{matrix}",
            r"\begin {matrix} \frac { a } { b } \\ c \end {matrix}",
            None,
        ),
        (
            r"\left( a \over b \middle| c \right)",
            r"\left ( \frac { a } { b } \middle | c \right )",
            None,
        ),
        (
            r"\left( a \middle| b \over c \right)",
            r"\left ( a \middle | \frac { b } { c } \right )",
            None,
        ),
        (
            r"\left( a, b \atop c \middle| z \right)",
            r"\left ( \genfrac {} {} {0pt} {} { a , b } { c } \middle | z \right )",
            None,
        ),
        (
            r"\matrix{a \over b & c \cr d}",
            r"\begin {matrix} \frac { a } { b } & c \\ d \end {matrix}",
            None,
        ),
        (
            r"\sum_{\substack{a \over b \\ c}} x",
            r"\sum _ { \substack { \frac { a } { b } \\ c } } x",
            Some(r"\sum _ { \begin {subarray} {c} \frac { a } { b } \\ c \end {subarray} } x"),
        ),
        (
            r"\begin{array}{c}\hline a \over b \\ \hline c\end{array}",
            r"\begin {array} {c} \hline \frac { a } { b } \\ \hline c \end {array}",
            None,
        ),
        (
            r"\begin{array}{c}\hline a \over b\end{array}",
            r"\begin {array} {c} \hline \frac { a } { b } \end {array}",
            None,
        ),
        (
            r"\begin{matrix} a \over b & c \over d \end{matrix}",
            r"\begin {matrix} \frac { a } { b } & \frac { c } { d } \end {matrix}",
            None,
        ),
        (r"a \over b \\ c", r"\frac { a } { b \\ c }", None),
        (
            r"\sqrt{a \over b \\ c}",
            r"\sqrt { \frac { a } { b } \\ c }",
            None,
        ),
        (
            r"\begin{matrix} a \over b \newline c \end{matrix}",
            r"\begin {matrix} \frac { a } { b \\ c } \end {matrix}",
            None,
        ),
    ];
    let physics_cases: &[(&str, &str, Option<&str>)] = &[(
        r"\mqty(a \over b \\ c)",
        r"\mqty ( \frac { a } { b } \\ c )",
        None,
    )];
    for (lane, packages) in PACKAGE_SETS {
        let parse_ctx = ParseContext::from_packages(packages);
        let engines = round_trip::engines(&parse_ctx);
        let cases = match lane {
            "default" => default_cases.iter().collect::<Vec<_>>(),
            "physics" => physics_cases.iter().collect(),
            _ => default_cases.iter().chain(physics_cases).collect(),
        };
        for (profile, engine) in PROFILES.into_iter().zip(&engines) {
            for (source, authoring, other) in &cases {
                let expected = match (profile, other) {
                    (Profile::Authoring, _) | (_, None) => authoring,
                    (_, Some(other)) => other,
                };
                assert_eq!(
                    run(engine, &parse_ctx, source),
                    *expected,
                    "[{lane} {}] {source}",
                    round_trip::profile_name(profile)
                );
            }
        }
    }
}

#[test]
fn plain_tex_alignment_rules_move_segment_containers() {
    // Keep only the plain-TeX alignment rules so the infix survives the
    // rewrite and its segment container is moved into the environment body.
    let parse_ctx = ParseContext::from_packages(round_trip::DEFAULT_PACKAGES);
    let mut config = BuildConfig::profile(Profile::Authoring);
    for rule in all_rules() {
        if !matches!(
            rule.meta().key.name,
            "matrix-to-matrix-env" | "pmatrix-to-pmatrix-env"
        ) {
            config = config.disable_rule(rule.meta().key);
        }
    }
    let engine = TransformContext::from_build_config(config, &parse_ctx).unwrap();
    for (source, expected) in [
        (
            r"\matrix{a \over b & c \cr d}",
            r"\begin {matrix} { a \over b } & c \\ d \end {matrix}",
        ),
        (
            r"\pmatrix{a & b \over c \cr d \over e}",
            r"\begin {pmatrix} a & { b \over c } \\ { d \over e } \end {pmatrix}",
        ),
    ] {
        let output = run(&engine, &parse_ctx, source);
        assert_eq!(output, expected, "{source}");
        let reparsed = parse(&parse_ctx, &output).unwrap();
        assert_audit_passes(&reparsed, &output);
    }
}
