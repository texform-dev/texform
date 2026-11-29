//! Phase contracts and feedback opportunities across every runtime phase gate.
#[path = "support/phase_cases.rs"]
mod phase_cases;

use texform_core::{
    ast::Ast,
    parse::{ParseConfig, ParseContext},
    serialize::serialize,
};
use texform_transform::{report::ReportRecorder, *};

const PROFILES: [Profile; 4] = [
    Profile::Authoring,
    Profile::Faithful,
    Profile::Corpus,
    Profile::Equiv,
];
fn parser() -> ParseContext {
    ParseContext::from_packages(&texform_knowledge::packages::IMPORT_ORDER)
}
fn parse(p: &ParseContext, src: &str) -> Option<Ast> {
    p.parse(src, &ParseConfig::default())
        .try_into_document()
        .ok()
        .map(|(d, _)| Ast::from_syntax_root(&d.to_syntax()))
}
fn phase(
    ast: &mut Ast,
    p: &ParseContext,
    t: &TransformContext,
    cfg: &TransformConfig,
    index: usize,
) -> bool {
    let mut r = ReportRecorder::disabled();
    match index {
        0 => {
            cfg.lower_attributes.enabled
                && lower_attributes::run(ast, p, &cfg.lower_attributes, &mut r)
        }
        1 => {
            cfg.rewrite.enabled
                && rewrite::run(ast, p, t.rewrite_plan(), cfg.rewrite.max_iterations, &mut r)
                    .unwrap()
        }
        2 => finalize_ast::run(ast, &cfg.finalize_ast, &mut r),
        3 => {
            cfg.flatten_groups.enabled
                && flatten_groups::run(
                    ast,
                    p,
                    &flatten_groups::FlattenGroupsGuards::from_config(cfg.flatten_groups),
                    &mut r,
                )
        }
        _ => unreachable!(),
    }
}
fn reference(ast: &mut Ast, p: &ParseContext, t: &TransformContext, cfg: &TransformConfig) {
    for _ in 0..16 {
        let before = ast.to_syntax_root();
        for index in [0, 1, 0, 2, 3] {
            phase(ast, p, t, cfg, index);
        }
        if before == ast.to_syntax_root() {
            return;
        }
    }
    panic!("reference closure did not converge");
}

#[test]
fn feedback_opportunities_finish_in_one_transform() {
    let p = parser();
    for profile in PROFILES {
        let t = TransformContext::from_build_config(BuildConfig::profile(profile), &p).unwrap();
        let structural = matches!(profile, Profile::Corpus | Profile::Equiv);
        let cases = [
            (r"\mathrel{{\mathrel{=}}}", r"\mathrel { = }"),
            (r"\not{=}", if structural { r"\neq" } else { r"\not { = }" }),
            (
                r"a \dots {+ b}",
                if structural {
                    r"a \cdots + b"
                } else {
                    r"a \dots { + b }"
                },
            ),
            (
                r"D^{{\mathbf i}{\mathbf j}}",
                if structural {
                    r"D ^ { \mathbf { i j } }"
                } else {
                    r"D ^ { { \mathbf { i } } { \mathbf { j } } }"
                },
            ),
            (r"u^{{\prime}{\prime}}", "u''"),
            (r"\mathbf{\large \mathrm{x}}", r"\mathrm { \large x }"),
            (r"\mathbf{i}", r"\mathbf { i }"),
        ];
        for (src, expected) in cases {
            let mut ast = parse(&p, src).unwrap();
            t.run(&mut ast, &p).unwrap();
            assert_eq!(serialize(&ast), expected, "{profile:?}: {src}");
            let once = ast.to_syntax_root();
            t.run(&mut ast, &p).unwrap();
            assert_eq!(ast.to_syntax_root(), once, "{profile:?}: {src}");
        }
        for src in [
            r"\mathbf{\not\vb{=}}",
            r"\mathbf{\enspace\vb{\enspace}}",
            r"\dots{\prime\prime}",
            r"\enspace{\enspace}",
            r"\underline{{{+}}}",
            r"H^{{\frac{m-n}{4}}}",
        ] {
            let mut ast = parse(&p, src).unwrap();
            let mut expected = ast.clone();
            reference(&mut expected, &p, &t, t.default_config());
            t.run(&mut ast, &p).unwrap();
            assert_eq!(
                ast.to_syntax_root(),
                expected.to_syntax_root(),
                "{profile:?}: {src}"
            );
        }
        if structural {
            let mut ast = parse(&p, r"\dots{}+").unwrap();
            t.run(&mut ast, &p).unwrap();
            assert_eq!(serialize(&ast), r"\ldots +");
        }
    }
}

/// Audit each phase on `src` at intermediate states, and every gate
/// combination against the reference closure. Returns the checked runs.
fn check_phase_contracts(
    p: &ParseContext,
    t: &TransformContext,
    profile: Profile,
    src: &str,
) -> usize {
    let Some(original) = parse(p, src) else {
        return 0;
    };
    // Audit each phase at intermediate states, including states created by Rewrite.
    let mut ast = original.clone();
    for index in [0, 1, 0, 2, 3] {
        let before = ast.to_syntax_root();
        let changed = phase(&mut ast, p, t, t.default_config(), index);
        let once = ast.to_syntax_root();
        assert!(
            changed || before == once,
            "C2 {profile:?} phase={index}: {src}"
        );
        let changed_again = phase(&mut ast, p, t, t.default_config(), index);
        assert_eq!(
            ast.to_syntax_root(),
            once,
            "C1 {profile:?} phase={index}: {src}"
        );
        assert!(
            index == 0 || !changed_again,
            "C3 {profile:?} phase={index}: {src}"
        );
    }
    let mut checked = 0;
    for gates in 0..16 {
        let mut cfg = *t.default_config();
        cfg.lower_attributes.enabled = gates & 1 != 0;
        cfg.rewrite.enabled = gates & 2 != 0;
        cfg.finalize_ast.enabled = gates & 4 != 0;
        cfg.flatten_groups.enabled = gates & 8 != 0;
        let mut ast = original.clone();
        t.run_with(&mut ast, p, &cfg)
            .unwrap_or_else(|e| panic!("{profile:?} gates={gates} {src}: {e}"));
        let once = ast.to_syntax_root();
        let mut expected = original.clone();
        reference(&mut expected, p, t, &cfg);
        assert_eq!(
            once,
            expected.to_syntax_root(),
            "reference {profile:?} gates={gates}: {src}"
        );
        let report = t.run_with_report(&mut ast, p, &cfg).unwrap();
        assert_eq!(
            ast.to_syntax_root(),
            once,
            "continue {profile:?} gates={gates}: {src}"
        );
        if gates == 0 {
            assert_eq!(report, TransformReport::default());
        }
        checked += 1;
    }
    checked
}

#[test]
fn phase_contracts_and_all_gate_combinations_reach_the_reference_fixed_point() {
    let p = parser();
    let inputs = phase_cases::combinations();
    let mut checked = 0;
    for profile in PROFILES {
        let t = TransformContext::from_build_config(BuildConfig::profile(profile), &p).unwrap();
        for src in &inputs {
            checked += check_phase_contracts(&p, &t, profile, src);
        }
    }
    assert!(
        checked > 70_000,
        "the composition generator must exercise thousands of parsed inputs"
    );
}

/// Attribute scopes across infix operands, segment and uncertain boundaries,
/// braket delimiters, script bases, and nested source units.
#[test]
fn attribute_scope_boundaries_reach_one_pass_fixed_points() {
    let p = parser();
    let inputs = [
        r"{\rm a \over b}",
        r"{\rm a \over = \bf c}",
        r"{x \rm = a \over b}",
        r"{x\rm = \over \mathrm{b}}",
        r"{\rm \over b}",
        r"{\rm a}\over b",
        r"{a \over \displaystyle b}",
        r"\displaystyle x+{\displaystyle a \over b}",
        r"\left(\rm a \over b,\right)",
        r"\begin{matrix}\rm a \over b & c\end{matrix}",
        r"\left(\rm a \over b \middle| c\right)",
        r"\sqrt{\left(\bf a \middle| b\right)}",
        r"\substack{\rm a \over b \\ c}",
        r"\frac{\rm a \over b \\ c}{d}",
        r"\substack{\rm a \\ \mathrm{b} \over c}",
        r"\substack{\rm a \\ {\mathrm{b}}}",
        r"\frac{\rm a \\ b}{c}",
        r"\begin{array}{c}\hline \rm a \\ \hline b\end{array}",
        r"\begin{matrix}\rm a \newline b\end{matrix}",
        r"\begin{matrix}\rm a \over b \newline c\end{matrix}",
        r"\Braket{\rm a|b}",
        r"\Braket{\rm a \over b|c}",
        r"\Braket{\rm\mathrm{a|b}}",
        r"\Set{\rm a\|b}",
        r"\mathbf{\mathbf{x_0}^{s}}",
        r"\mathbf{\mathbf{x^2}^{3}}",
        r"\bf{\mathit x}",
        r"{\rm x\Large d}",
        r"x{\rm\Large a}y",
        r"\mathbf{x \rm a \Large b \bf c}",
        r"\mathbf{\mathbf{\Large a}}\mathbf{b}",
        r"\mathrm{x\mathrm{\Large a}}\mathrm{y}",
        r"\mathbf{{\bf\Large b}\mathit{c}}",
        r"\mathrm{y{\mathbf{\mathrm{a}\mathit{b}}}}",
        r"{{\displaystyle x}}",
        r"{\scriptstyle {\large x}} y",
        r"\text{{\bf\large x\rm y}z}",
        r"\textbf{\textbf{}}",
        r"\Im\bf{\mathit x}",
        r"(\ensuremath{{\textstyle\int}}\partial f)",
        r"a{\ensuremath{{\textstyle\int}}}b",
    ];
    for profile in PROFILES {
        let t = TransformContext::from_build_config(BuildConfig::profile(profile), &p).unwrap();
        for src in inputs {
            assert!(
                check_phase_contracts(&p, &t, profile, src) > 0,
                "{src} should parse"
            );
        }
    }
}

/// LowerAttributes alone is a fixed point of serialize, reparse, and lower:
/// newly emitted wrappers, enclosed units, and absorbed groups read back as
/// the same tree. The full pipelines are idempotent on the reparsed output too.
#[test]
fn lowering_output_is_a_fixed_point_after_reparsing() {
    let p = parser();
    let lower = |src: &str| -> Option<String> {
        let mut ast = parse(&p, src)?;
        lower_attributes::run(
            &mut ast,
            &p,
            &LowerAttributesConfig::ENABLED,
            &mut ReportRecorder::disabled(),
        );
        Some(serialize(&ast))
    };
    let cases = [
        // Units enclosed by an earlier pass and nested leaks.
        r"1 \Large \mathrm{\displaystyle \sum \mathrm{\scriptstyle 1 1} {\bf = \sum \sum}}",
        r"\it {( \mathrm{\Large} {\text{a} ) \small -}} \bf",
        r"{1} \mathbf{\mathit{;} {a \sqrt{a^{\Gamma ; . )}} = \mathsf{\left(= ;\right) \leq \text{\bf a} (}}}",
        r"\mathrm{\mathsf{{\alpha \small \rm ,} \sum} x}",
        r"\rm \mathit{\mathrm{\Large )} \mathrm ,} =",
        r"\bf a {\rm \Large b} \mathit c",
        // An enclosed unit that ends a new wrapper.
        r"\cal \Gamma {\scriptstyle \leq} \mathbf a",
        r"\mathrm{( \small {\Large .} \mathit \left(\right)}",
        // A group alone in a new wrapper.
        r"\rm {\mathsf x .}",
        r"\it {\mathsf = a} \mathrm a",
        r"\sqrt \scriptstyle \bf {= {\small \leq}}",
        r"\mathit{{\left(\left)\right)\right)\over}} {} \small \sum",
        // Content that vanishes after a unit.
        r"{\displaystyle \left.\right)} \mathbf \Large",
        // Covered runs left bare under another font.
        r"\bf \left( \it {\mathbf = \small \bf a} \mathbf \left.\right| \right)",
        r"\mathbf{\left|\right) \over \rm {\bf \Gamma}^{\cal ;}}",
        // Declaratives inside a wrapper with content after it.
        r"\scriptstyle \mathbf x \small \left(\right) \displaystyle (",
        // Empty groups.
        r"\rm \Large \mathbf b {}",
        r"\cal \sqrt \rm \mathrm{{\small}} x",
        r"x \it {{} 1} \mathbf b",
        r"\mathit{{\rm x \Large {}} -}",
        r"{\Large {}} \left(\Large \sum\right)",
        r"x _ { \textrm { \tiny \textrm { P M M A } } }",
        // An explicit group filling an argument after FlattenGroups.
        r"\sqrt{{b {\Large a}}}",
        r"\textbf{{{\bf x}}}",
        // Text size declared after leading whitespace or before nested text
        // wrappers.
        r"\mbox{ \tiny{\it DN}}",
        r"\mbox{\scriptsize\rm\bf Z}",
        r"\mbox{\tiny\it\texttt{f}}",
        r"\mbox{\rm {\tiny F}}",
    ];
    let mut inputs = phase_cases::combinations();
    inputs.extend(cases.map(String::from));
    // Compare against the reparsed output itself, since reparsing alone may
    // normalize text whitespace.
    let reparsed = |src: &str| parse(&p, src).map(|ast| serialize(&ast));
    for src in &inputs {
        let Some(once) = lower(src) else {
            continue;
        };
        assert_eq!(lower(&once), reparsed(&once), "{src}");
    }
    for profile in PROFILES {
        let t = TransformContext::from_build_config(BuildConfig::profile(profile), &p).unwrap();
        let normalize = |src: &str| -> Option<String> {
            let mut ast = parse(&p, src)?;
            t.run(&mut ast, &p).ok()?;
            Some(serialize(&ast))
        };
        for src in cases {
            let once = normalize(src).unwrap_or_else(|| panic!("{profile:?}: {src}"));
            assert_eq!(
                normalize(&once).as_deref(),
                Some(once.as_str()),
                "{profile:?}: {src}"
            );
        }
    }
}

#[test]
fn reports_accumulate_rewrite_iterations_across_phase_rounds() {
    let p = parser();
    let t = TransformContext::from_build_config(BuildConfig::profile(Profile::Corpus), &p).unwrap();
    let mut ast = parse(&p, r"\not{=}").unwrap();
    let mut plain = ast.clone();
    t.run(&mut plain, &p).unwrap();
    let report = t.run_with_report(&mut ast, &p, t.default_config()).unwrap();
    assert_eq!(ast.to_syntax_root(), plain.to_syntax_root());
    assert_eq!(serialize(&ast), r"\neq");
    assert_eq!(report.rewrite.iterations, 3);
}
