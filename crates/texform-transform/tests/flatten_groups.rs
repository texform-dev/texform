#[path = "support/configs.rs"]
mod configs;

use configs::{FLATTEN_STRICT, FLATTEN_STRUCTURAL_ONLY};
use texform_core::ast::{ArgumentValue, Ast, GroupKind, Node, Slot};
use texform_core::parse::{ParseConfig, ParseContext};
use texform_core::serialize::serialize;
use texform_transform::{
    BuildConfig, FinalizeAstConfig, FlattenGroupsConfig, FlattenGroupsGuardsOverlay,
    LowerAttributesConfig, Profile, RewriteConfig, TransformConfig, TransformContext,
};

struct Outcome {
    ast: Ast,
    report: texform_transform::FlattenGroupsReport,
    text: String,
}

fn run_flatten_groups(src: &str) -> Outcome {
    run_flatten_groups_with_config(src, FLATTEN_STRICT)
}

fn run_flatten_groups_with_config(src: &str, config: FlattenGroupsConfig) -> Outcome {
    run_flatten_groups_case(&["base", "ams"], src, config, None)
}

fn run_flatten_groups_with_packages(
    packages: &[&str],
    src: &str,
    config: FlattenGroupsConfig,
) -> Outcome {
    run_flatten_groups_case(packages, src, config, None)
}

fn run_flatten_groups_with_overlay(
    src: &str,
    config: FlattenGroupsConfig,
    configure: impl FnOnce(&mut FlattenGroupsGuardsOverlay),
) -> Outcome {
    let mut overlay = FlattenGroupsGuardsOverlay::default();
    configure(&mut overlay);
    run_flatten_groups_case(&["base", "ams"], src, config, Some(overlay))
}

fn run_flatten_groups_case(
    packages: &[&str],
    src: &str,
    flatten_groups: FlattenGroupsConfig,
    overlay: Option<FlattenGroupsGuardsOverlay>,
) -> Outcome {
    let parse_ctx = ParseContext::from_packages(packages);
    let mut ast = parse_to_ast(&parse_ctx, src, &ParseConfig::default());
    let config = TransformConfig {
        lower_attributes: LowerAttributesConfig::DISABLED,
        rewrite: RewriteConfig {
            enabled: false,
            ..RewriteConfig::DEFAULT
        },
        finalize_ast: FinalizeAstConfig::DISABLED,
        flatten_groups,
    };
    let context =
        TransformContext::from_build_config(BuildConfig::profile(Profile::Equiv), &parse_ctx)
            .expect("transform context should build");
    let report = match overlay {
        Some(overlay) => {
            context.run_with_flatten_groups_guards(&mut ast, &parse_ctx, &config, &overlay)
        }
        None => context.run_with_report(&mut ast, &parse_ctx, &config),
    }
    .expect("transform should succeed")
    .flatten_groups;
    ast.assert_invariants();
    let text = serialize(&ast);
    Outcome { ast, report, text }
}

fn parse_to_ast(parse_ctx: &ParseContext, src: &str, config: &ParseConfig) -> Ast {
    let document = parse_ctx
        .parse(src, config)
        .try_into_document()
        .expect("source should parse")
        .0;
    Ast::from_syntax_root(&document.to_syntax())
}

#[test]
fn simplifies_nonempty_group_child_slots() {
    let outcome = run_flatten_groups(r"a{}{b}{cd}");

    assert_eq!(outcome.text, "a { } b c d");
    assert_eq!(outcome.report.actions.removed_empty, 0);
    assert_eq!(outcome.report.actions.replaced_single_child, 1);
    assert_eq!(outcome.report.actions.inlined_multi_child, 1);
    assert_eq!(outcome.report.actions.unwrapped_slot, 0);
}

#[test]
fn redirects_single_child_argument_and_script_slots() {
    let outcome = run_flatten_groups(r"\frac{{a}}{b} x^{y}");

    assert_eq!(outcome.text, r"\frac { a } { b } x ^ { y }");
    assert_eq!(outcome.report.actions.unwrapped_slot, 2);

    let frac = outcome
        .ast
        .children(outcome.ast.root())
        .iter()
        .copied()
        .find(|&child| matches!(outcome.ast.node(child), Node::Command { name, .. } if name == "frac"))
        .expect("frac command should exist");
    let Node::Command { args, .. } = outcome.ast.node(frac) else {
        panic!("frac should be a command");
    };
    let ArgumentValue::MathContent(numerator) =
        args[0].as_ref().expect("numerator should exist").value
    else {
        panic!("numerator should be math content");
    };
    assert!(matches!(outcome.ast.node(numerator), Node::Char('a')));
    assert_eq!(outcome.ast.slot(numerator), Some(Slot::Argument(0)));
}

#[test]
fn keeps_script_base_groups() {
    let outcome = run_flatten_groups(r"{x_i}^2 + {x}^2");

    assert_eq!(outcome.text, r"{ x _ { i } } ^ { 2 } + x ^ { 2 }");
    assert_eq!(outcome.report.actions.unwrapped_slot, 1);
    assert_eq!(outcome.report.guard_hits.script_base, 1);
    assert_eq!(outcome.report.actions.replaced_single_child, 0);
}

#[test]
fn redirects_single_child_infix_operands() {
    let outcome = run_flatten_groups(r"{a} \over {b}");

    assert_eq!(outcome.text, r"a \over b");
    assert_eq!(outcome.report.actions.unwrapped_slot, 2);

    let [infix] = outcome.ast.children(outcome.ast.root()) else {
        panic!("root should contain only the infix node");
    };
    let Node::Infix { left, right, .. } = outcome.ast.node(*infix) else {
        panic!("root child should be an infix node");
    };
    assert!(matches!(outcome.ast.node(*left), Node::Char('a')));
    assert!(matches!(outcome.ast.node(*right), Node::Char('b')));
    assert_eq!(outcome.ast.slot(*left), Some(Slot::InfixLeft));
    assert_eq!(outcome.ast.slot(*right), Some(Slot::InfixRight));
}

#[test]
fn keeps_group_child_groups_that_scope_infix() {
    let outcome = run_flatten_groups(r"{a \over b}, c");

    assert_eq!(outcome.text, r"{ a \over b } , c");
    assert_eq!(outcome.report.actions.replaced_single_child, 0);
    assert_eq!(outcome.report.actions.inlined_multi_child, 0);
}

#[test]
fn keeps_group_child_groups_adjacent_to_commands() {
    let outcome = run_flatten_groups(r"\cos{A} + {\not\! p} + {\int}");

    assert_eq!(outcome.text, r"\cos { A } + { \not \! p } + { \int }");
    assert_eq!(outcome.report.actions.replaced_single_child, 0);
    assert_eq!(outcome.report.actions.inlined_multi_child, 0);
}

#[test]
fn keeps_group_child_groups_adjacent_to_scripted_commands() {
    let outcome = run_flatten_groups(r"\sum_i{(x_i)} + {\lim_{n} x_n}");

    assert_eq!(
        outcome.text,
        r"\sum _ { i } { ( x _ { i } ) } + { \lim _ { n } x _ { n } }"
    );
    assert_eq!(outcome.report.actions.inlined_multi_child, 0);
}

#[test]
fn keeps_empty_and_operator_singleton_group_children() {
    let outcome = run_flatten_groups(r"{} + {>} + {a} + {-} n");

    assert_eq!(outcome.text, r"{ } + { > } + a + { - } n");
    assert_eq!(outcome.report.actions.removed_empty, 0);
    assert_eq!(outcome.report.actions.replaced_single_child, 1);
}

#[test]
fn keeps_operator_prefixed_group_children() {
    let outcome = run_flatten_groups(r"f{-n} + exp{-\alpha x}");

    assert_eq!(outcome.text, r"f { - n } + e x p { - \alpha x }");
    assert_eq!(outcome.report.actions.replaced_single_child, 0);
    assert_eq!(outcome.report.actions.inlined_multi_child, 0);
}

#[test]
fn keeps_multi_child_single_value_slots_and_environment_body_groups() {
    let outcome = run_flatten_groups(r"\frac{a+b}{c}\begin{matrix}{x}\end{matrix}");

    assert_eq!(
        outcome.text,
        r"\frac { a + b } { c } \begin {matrix} { x } \end {matrix}"
    );
    assert_eq!(outcome.report.actions.unwrapped_slot, 0);
    assert_eq!(outcome.report.actions.replaced_single_child, 0);

    let frac = outcome
        .ast
        .children(outcome.ast.root())
        .iter()
        .copied()
        .find(|&child| matches!(outcome.ast.node(child), Node::Command { name, .. } if name == "frac"))
        .expect("frac command should exist");
    let Node::Command { args, .. } = outcome.ast.node(frac) else {
        panic!("frac should be a command");
    };
    let ArgumentValue::MathContent(numerator) =
        args[0].as_ref().expect("numerator should exist").value
    else {
        panic!("numerator should be math content");
    };
    assert!(matches!(
        outcome.ast.node(numerator),
        Node::Group { children, .. } if children.len() > 1
    ));
    assert_eq!(outcome.ast.slot(numerator), Some(Slot::Argument(0)));

    let env = outcome
        .ast
        .children(outcome.ast.root())
        .iter()
        .copied()
        .find(|&child| matches!(outcome.ast.node(child), Node::Environment { name, .. } if name == "matrix"))
        .expect("matrix environment should exist");
    let Node::Environment { body, .. } = outcome.ast.node(env) else {
        panic!("matrix should be an environment");
    };
    assert!(matches!(
        outcome.ast.node(*body),
        Node::Group {
            kind: GroupKind::Implicit,
            ..
        }
    ));
    assert_eq!(outcome.ast.slot(*body), Some(Slot::EnvBody));
}

#[test]
fn keeps_groups_inside_environment_bodies() {
    let outcome = run_flatten_groups(r"\begin{array}{r l}{F}&{{}\approx k}\end{array}");

    assert_eq!(
        outcome.text,
        r"\begin {array} {r l} { F } & { { } \approx k } \end {array}"
    );
    assert_eq!(outcome.report.actions.removed_empty, 0);
    assert_eq!(outcome.report.actions.replaced_single_child, 0);
    assert_eq!(outcome.report.actions.inlined_multi_child, 0);
}

#[test]
fn keeps_nested_quote_scripts_inside_environment_bodies() {
    let outcome = run_flatten_groups(r"\begin{array}{c c}f^{'}&g^{\prime\alpha}\end{array}");

    assert_eq!(
        outcome.text,
        r"\begin {array} {c c} f ^ { { }' } & g ^ { \prime \alpha } \end {array}"
    );
    assert_eq!(outcome.report.actions.unwrapped_slot, 0);
}

#[test]
fn keeps_delimited_groups() {
    let outcome = run_flatten_groups(r"\left(a\right)");

    assert_eq!(outcome.text, r"\left ( a \right )");
    assert_eq!(outcome.report.actions.removed_empty, 0);
    assert_eq!(outcome.report.actions.replaced_single_child, 0);
    assert_eq!(outcome.report.actions.inlined_multi_child, 0);
    assert_eq!(outcome.report.actions.unwrapped_slot, 0);

    let [delimited] = outcome.ast.children(outcome.ast.root()) else {
        panic!("root should contain only the delimited group");
    };
    assert!(matches!(
        outcome.ast.node(*delimited),
        Node::Group {
            kind: GroupKind::Delimited { .. },
            ..
        }
    ));
}

#[test]
fn keeps_group_child_groups_that_wrap_delimited_groups() {
    let outcome = run_flatten_groups(r"f{\left(x\right)} + {a}");

    assert_eq!(outcome.text, r"f { \left ( x \right ) } + a");
    assert_eq!(outcome.report.actions.replaced_single_child, 1);
}

#[test]
fn keeps_groups_that_scope_declarative_commands() {
    let outcome = run_flatten_groups(r"{\cal M} + {\bf f}(x) + {a}");

    assert_eq!(outcome.text, r"{ \cal M } + { \bf f } ( x ) + a");
    assert_eq!(outcome.report.actions.replaced_single_child, 1);
    assert_eq!(outcome.report.actions.inlined_multi_child, 0);
}

#[test]
fn reports_actual_preserve_guard_blockers() {
    let outcome = run_flatten_groups(
        r"{\cal M} + {x_i}^2 + {a \over b} + \cos{A} + \overline{{\sum}} + {} + {+} + {-n} + f{\left(x\right)}",
    );

    assert_eq!(outcome.report.guard_hits.declarative_scope, 1);
    assert_eq!(outcome.report.guard_hits.script_base, 1);
    assert_eq!(outcome.report.guard_hits.infix_scope, 1);
    // `\overline{{\sum}}` is completely flattened once its outer slot wrapper is
    // redirected, so only `\cos{A}` remains blocked by `command_contact`.
    assert_eq!(outcome.report.guard_hits.command_contact, 1);
    assert_eq!(outcome.report.guard_hits.empty_group, 1);
    assert_eq!(outcome.report.guard_hits.lone_atom_spacing_char, 1);
    assert_eq!(outcome.report.guard_hits.leading_atom_spacing_char, 1);
    assert_eq!(outcome.report.guard_hits.delimited_pair, 1);
}

#[test]
fn strict_keeps_groups_ending_in_spacing_atoms() {
    // Inside the Ord group a trailing Rel, Bin, or Punct gets no spacing toward
    // the following atom; splicing would add it.
    let src = r"{a \in} b + {a+}b + {a,}b + {a b}c";
    let outcome = run_flatten_groups(src);
    assert_eq!(outcome.text, r"{ a \in } b + { a + } b + { a , } b + a b c");
    // With nothing after the group, the trailing atom has no following space either way.
    assert_eq!(run_flatten_groups(r"x = {a,}").text, r"x = a ,");
    assert_eq!(outcome.report.guard_hits.command_contact, 1);
    assert_eq!(outcome.report.guard_hits.trailing_atom_spacing_char, 2);

    let outcome = run_flatten_groups_with_config(src, FLATTEN_STRUCTURAL_ONLY);
    assert_eq!(outcome.text, r"a \in b + a + b + a , b + a b c");
}

#[test]
fn reports_scripted_command_like_subflag_hits() {
    let outcome = run_flatten_groups(r"\sum_i{(x_i)}");

    assert_eq!(outcome.report.guard_hits.command_contact, 1);
    assert_eq!(
        outcome.report.guard_hits.command_contact_via_scripted_base,
        1
    );
}

#[test]
fn turning_off_spacing_guards_flattens_spacing_only_cases() {
    let outcome = run_flatten_groups_with_config(
        r"\cos{A} + {} + {+} + {-n} + f{\left(x\right)}",
        FLATTEN_STRUCTURAL_ONLY,
    );

    assert_eq!(outcome.text, r"\cos A + + + + - n + f \left ( x \right )");
    assert_eq!(outcome.report.actions.removed_empty, 1);
    assert_eq!(outcome.report.actions.replaced_single_child, 3);
    assert_eq!(outcome.report.actions.inlined_multi_child, 1);
}

#[test]
fn structural_only_still_keeps_semantic_guard_cases() {
    let outcome = run_flatten_groups_with_config(
        r"{\cal M} + {x_i}^2 + {a \over b} + \begin{matrix}{x}\end{matrix}",
        FLATTEN_STRUCTURAL_ONLY,
    );

    assert_eq!(
        outcome.text,
        r"{ \cal M } + { x _ { i } } ^ { 2 } + { a \over b } + \begin {matrix} { x } \end {matrix}"
    );
    assert_eq!(outcome.report.guard_hits.declarative_scope, 1);
    assert_eq!(outcome.report.guard_hits.script_base, 1);
    assert_eq!(outcome.report.guard_hits.infix_scope, 1);
    assert_eq!(outcome.report.guard_hits.env_body, 2);
}

#[test]
fn individual_guard_toggles_affect_only_their_cases() {
    let outcome = run_flatten_groups_with_overlay(r"\cos{A} + {a}", FLATTEN_STRICT, |guards| {
        guards.command_contact = Some(false)
    });
    assert_eq!(outcome.text, r"\cos A + a");
    assert_eq!(outcome.report.actions.replaced_single_child, 2);

    let outcome = run_flatten_groups_with_overlay(r"a{} + {+}", FLATTEN_STRICT, |guards| {
        guards.empty_group = Some(false)
    });
    assert_eq!(outcome.text, r"a + { + }");
    assert_eq!(outcome.report.actions.removed_empty, 1);
    assert_eq!(outcome.report.guard_hits.lone_atom_spacing_char, 1);

    let outcome = run_flatten_groups_with_overlay(r"{+} + {-n}", FLATTEN_STRICT, |guards| {
        guards.lone_atom_spacing_char = Some(false)
    });
    assert_eq!(outcome.text, r"+ + { - n }");
    assert_eq!(outcome.report.actions.replaced_single_child, 1);
    assert_eq!(outcome.report.guard_hits.leading_atom_spacing_char, 1);

    let outcome = run_flatten_groups_with_overlay(r"{+} + {-n}", FLATTEN_STRICT, |guards| {
        guards.leading_atom_spacing_char = Some(false)
    });
    assert_eq!(outcome.text, r"{ + } + - n");
    assert_eq!(outcome.report.guard_hits.lone_atom_spacing_char, 1);
    assert_eq!(outcome.report.actions.inlined_multi_child, 1);

    let outcome =
        run_flatten_groups_with_overlay(r"f{\left(x\right)} + {a}", FLATTEN_STRICT, |guards| {
            guards.delimited_pair = Some(false)
        });
    assert_eq!(outcome.text, r"f \left ( x \right ) + a");
    assert_eq!(outcome.report.actions.replaced_single_child, 2);
}

#[test]
fn semantic_guard_toggles_affect_their_cases() {
    let outcome = run_flatten_groups_with_overlay(r"{\cal M} + {a}", FLATTEN_STRICT, |guards| {
        guards.declarative_scope = Some(false);
        guards.command_contact = Some(false);
    });
    assert_eq!(outcome.text, r"\cal M + a");
    assert_eq!(outcome.report.actions.inlined_multi_child, 1);

    let outcome = run_flatten_groups_with_overlay(r"{a \over b}, c", FLATTEN_STRICT, |guards| {
        guards.infix_scope = Some(false)
    });
    assert_eq!(outcome.text, r"a \over b , c");
    assert_eq!(outcome.report.guard_hits.infix_scope, 0);

    let outcome = run_flatten_groups_with_overlay(
        r"\begin{matrix}{x}\end{matrix}",
        FLATTEN_STRICT,
        |guards| guards.env_body = Some(false),
    );
    assert_eq!(outcome.text, r"\begin {matrix} x \end {matrix}");
    assert_eq!(outcome.report.actions.replaced_single_child, 1);
}

#[test]
fn preserve_guard_counters_short_circuit_on_first_match() {
    let outcome = run_flatten_groups(r"{\cal a \over b}");

    assert_eq!(outcome.report.guard_hits.declarative_scope, 2);
    assert_eq!(outcome.report.guard_hits.infix_scope, 0);
}

#[test]
fn script_base_single_atom_groups_are_unwrapped() {
    let outcome = run_flatten_groups(r"{x}^2 + {\alpha}^2");

    assert_eq!(outcome.text, r"x ^ { 2 } + \alpha ^ { 2 }");
    assert_eq!(outcome.report.guard_hits.script_base, 0);
}

#[test]
fn script_base_command_like_groups_are_preserved() {
    let outcome = run_flatten_groups(
        r"{\det}^p + {\prod}_{i=0}^n + {\pmb{\beta}}_n + {\stackrel{\leftrightarrow}{\partial}}_{\alpha}",
    );

    assert_eq!(
        outcome.text,
        r"{ \det } ^ { p } + { \prod } _ { i = 0 } ^ { n } + { \pmb { \beta } } _ { n } + { \stackrel { \leftrightarrow } { \partial } } _ { \alpha }"
    );
    assert_eq!(outcome.report.guard_hits.script_base, 4);
}

#[test]
fn script_base_lone_atom_spacing_char_groups_are_preserved() {
    let outcome = run_flatten_groups(r"{*}_N + {·}m + {x}_N");

    assert_eq!(outcome.text, r"{ * } _ { N } + { · } m + x _ { N }");
    assert_eq!(outcome.report.guard_hits.lone_atom_spacing_char, 2);
}

#[test]
fn script_base_non_atomic_groups_are_preserved() {
    let outcome = run_flatten_groups(r"{x_i}^2 + {ab}^2 + {\sum_i x}^2");

    assert_eq!(
        outcome.text,
        r"{ x _ { i } } ^ { 2 } + { a b } ^ { 2 } + { \sum _ { i } x } ^ { 2 }"
    );
    assert_eq!(outcome.report.guard_hits.script_base, 1);
}

#[test]
fn script_base_guard_can_be_disabled() {
    let outcome = run_flatten_groups_with_overlay(r"{x_i}^2", FLATTEN_STRICT, |guards| {
        guards.script_base = Some(false)
    });

    assert_eq!(outcome.text, r"x _ { i } ^ { 2 }");
    assert_eq!(outcome.report.actions.unwrapped_slot, 1);
}

#[test]
fn argument_slots_remove_all_direct_redundant_braces() {
    let outcome = run_flatten_groups(r"\overline{{{{\sum}}}} + \overline{{x}}");

    assert_eq!(outcome.text, r"\overline { \sum } + \overline { x }");
}

#[test]
fn is_idempotent() {
    let once = run_flatten_groups(r"{{a}{bc}}\frac{{x}}{y}").text;
    let twice = run_flatten_groups(&once).text;

    assert_eq!(twice, once);
}

#[test]
fn nested_prime_script_is_not_atomic_for_script_base_unwrapping() {
    let outcome = run_flatten_groups(r"{'}^2");

    match outcome.ast.to_syntax_root() {
        texform_interface::syntax_node::SyntaxNode::Root { children, .. } => match &children[0] {
            texform_interface::syntax_node::SyntaxNode::Scripted { base, .. } => {
                assert!(
                    matches!(base.as_ref(), texform_interface::syntax_node::SyntaxNode::Group { children, .. } if matches!(children.as_slice(), [texform_interface::syntax_node::SyntaxNode::Scripted { .. }]))
                );
            }
            other => panic!("expected scripted node, got {other:?}"),
        },
        other => panic!("expected root node, got {other:?}"),
    }
    assert_eq!(outcome.report.actions.unwrapped_slot, 0);
    assert_eq!(outcome.report.guard_hits.script_base, 1);
}

#[test]
fn prime_group_is_not_preserved_as_atom_spacing_char_or_command_contact() {
    let lone_prime = run_flatten_groups(r"{'}");
    assert_eq!(lone_prime.text, "{ }'");
    assert_eq!(lone_prime.report.actions.replaced_single_child, 1);
    assert_eq!(lone_prime.report.guard_hits.lone_atom_spacing_char, 0);

    let adjacent_to_prime = run_flatten_groups(r"'{a}");
    assert_eq!(adjacent_to_prime.text, "{ }' a");
    assert_eq!(adjacent_to_prime.report.actions.replaced_single_child, 1);
    assert_eq!(adjacent_to_prime.report.guard_hits.command_contact, 0);
}

#[test]
fn empty_research_overlay_matches_public_config() {
    let public = run_flatten_groups_with_config(r"{\cal M} + \cos{A} + {}", FLATTEN_STRICT);
    let overlay =
        run_flatten_groups_with_overlay(r"{\cal M} + \cos{A} + {}", FLATTEN_STRICT, |_| {});
    assert_eq!(overlay.text, public.text);
    assert_eq!(overlay.ast.to_syntax_root(), public.ast.to_syntax_root());
    assert_eq!(overlay.report, public.report);
}

#[test]
fn strict_spacing_ablation_and_structural_reenable() {
    let ablated =
        run_flatten_groups_with_overlay(r"\cos{A} + {} + {+}", FLATTEN_STRICT, |guards| {
            guards.command_contact = Some(false);
            guards.empty_group = Some(false);
            guards.lone_atom_spacing_char = Some(false);
        });
    assert_eq!(ablated.text, r"\cos A + + +");

    let reenabled = run_flatten_groups_with_overlay(r"a{}", FLATTEN_STRUCTURAL_ONLY, |guards| {
        guards.empty_group = Some(true)
    });
    assert_eq!(reenabled.text, r"a { }");
    assert_eq!(reenabled.report.guard_hits.empty_group, 1);
}

#[test]
fn cross_hit_cos_plus_needs_both_spacing_guards_off() {
    for (contact, lone_atom, text, contact_count, atom_count) in [
        (false, true, r"\cos { + }", 0, 1),
        (true, false, r"\cos { + }", 1, 0),
        (false, false, r"\cos +", 0, 0),
    ] {
        let outcome = run_flatten_groups_with_overlay(r"\cos{+}", FLATTEN_STRICT, |guards| {
            guards.command_contact = Some(contact);
            guards.lone_atom_spacing_char = Some(lone_atom);
        });
        assert_eq!(outcome.text, text);
        let counts = outcome.report.guard_hits;
        assert_eq!(counts.command_contact, contact_count);
        assert_eq!(counts.lone_atom_spacing_char, atom_count);
    }
}

#[test]
fn scripted_subflag_depends_on_command_contact() {
    for contact in [false, true] {
        for scripted in [false, true] {
            let outcome =
                run_flatten_groups_with_overlay(r"\sum_i{(x_i)}", FLATTEN_STRICT, |guards| {
                    guards.command_contact = Some(contact);
                    guards.command_like_includes_scripted_base = Some(scripted);
                });
            let preserved = contact && scripted;
            assert_eq!(
                outcome.text,
                if preserved {
                    r"\sum _ { i } { ( x _ { i } ) }"
                } else {
                    r"\sum _ { i } ( x _ { i } )"
                }
            );
            let counts = outcome.report.guard_hits;
            assert_eq!(counts.command_contact, usize::from(preserved));
            assert_eq!(
                counts.command_contact_via_scripted_base,
                usize::from(preserved)
            );
        }
    }
}

#[test]
fn disabled_phase_skips_flatten_even_with_overlay() {
    let outcome =
        run_flatten_groups_with_overlay(r"{{a}}", FlattenGroupsConfig::DISABLED, |guards| {
            guards.empty_group = Some(false)
        });
    assert_eq!(outcome.text, "{ { a } }");
    assert_eq!(outcome.report.actions.replaced_single_child, 0);
}

#[test]
fn unknown_commands_keep_all_adjacent_brace_arguments_in_every_strategy() {
    for strategy in [FLATTEN_STRICT, FLATTEN_STRUCTURAL_ONLY] {
        let outcome = run_flatten_groups_with_config(r"\unknown{a}{}{bc}+{d}", strategy);
        assert_eq!(outcome.text, r"\unknown { a } { } { b c } + d");
        assert!(outcome.report.guard_hits.unknown_command_arguments >= 3);
    }
}

#[test]
fn unknown_argument_protection_keeps_scripted_arguments_and_command_bases() {
    for (source, expected) in [
        (r"\unknown{a}^2", r"\unknown { a } ^ { 2 }"),
        (r"\unknown_1{a}{b}", r"\unknown _ { 1 } { a } { b }"),
    ] {
        let outcome = run_flatten_groups_with_config(source, FLATTEN_STRUCTURAL_ONLY);
        assert_eq!(outcome.text, expected);
        assert!(outcome.report.guard_hits.unknown_command_arguments > 0);
    }
}

#[test]
fn groups_whose_splice_lets_a_command_read_an_omitted_argument_stay_in_every_strategy() {
    for strategy in [FLATTEN_STRICT, FLATTEN_STRUCTURAL_ONLY] {
        for (packages, source, expected) in [
            // `physics` gives `\sin` an optional `[...]` exponent slot.
            (
                &["base", "ams", "physics"][..],
                r"\sin{[2]}x",
                r"\sin { [ 2 ] } x",
            ),
            // The inner group is spliced into the outer one, which is then
            // protected as a group opening with `[`.
            (
                &["base", "ams", "physics"],
                r"\sin{{[2]}}x",
                r"\sin { [ 2 ] } x",
            ),
            // Splicing also joins the group's last child to the next sibling.
            (
                &["base", "ams", "physics"],
                r"{\sin}[2]x",
                r"{ \sin } [ 2 ] x",
            ),
            (
                &["base", "ams", "textmacros"],
                r"\text{a{\\}*b}",
                r"\text {a{\\}*b}",
            ),
            // An empty group joins its two neighbors directly.
            (
                &["base", "ams", "physics"],
                r"\sin{}[2]x",
                r"\sin { } [ 2 ] x",
            ),
            (
                &["base", "ams", "textmacros"],
                r"\text{a\\{}*b}",
                r"\text {a\\{}*b}",
            ),
            // `physics` functions read a following `(...)` as an auto-sized
            // argument, and `\exp` also reads a brace group.
            (
                &["base", "ams", "physics"],
                r"\cos{(\omega R)}",
                r"\cos { ( \omega R ) }",
            ),
            (&["base", "ams", "physics"], r"{\cos}(x)", r"{ \cos } ( x )"),
            (&["base", "ams", "physics"], r"\cos{}(x)", r"\cos { } ( x )"),
            (&["base", "ams", "physics"], r"{\qty}(a)", r"{ \qty } ( a )"),
            (
                &["base", "ams", "physics"],
                r"{\exp}{xy}^2",
                r"{ \exp } { x y } ^ { 2 }",
            ),
        ] {
            let outcome = run_flatten_groups_with_packages(packages, source, strategy);
            assert_eq!(outcome.text, expected, "{source}");
            assert!(outcome.report.guard_hits.argument_capture > 0, "{source}");
        }
    }
}

#[test]
fn cascading_group_unwraps_reach_local_fixed_point_in_one_pass() {
    let packages = &["base", "ams", "physics"];
    for (source, expected) in [
        (r"{\exp}{x}", r"\exp x"),
        (r"{\var}{x}", r"\var x"),
        (r"{\var}{}", r"\var"),
        (r"{\smqty}{}", r"\smqty"),
        (r"{\curl}{\div}{x}", r"\curl \div x"),
    ] {
        let outcome = run_flatten_groups_with_packages(packages, source, FLATTEN_STRUCTURAL_ONLY);
        assert_eq!(outcome.text, expected, "structural only: {source}");
        assert_eq!(
            outcome.report.guard_hits.argument_capture, 0,
            "deferred groups that flatten on a later pass must not count as guard hits: {source}"
        );
        let again =
            run_flatten_groups_with_packages(packages, &outcome.text, FLATTEN_STRUCTURAL_ONLY);
        assert_eq!(again.text, outcome.text, "idempotent: {source}");
    }

    // With `preserve_rendered_spacing` on, command contact still retains the
    // command-bearing groups after a trailing non-command brace group unwraps.
    for (source, expected) in [
        (r"{\exp}{x}", r"{ \exp } x"),
        (r"{\var}{x}", r"{ \var } x"),
        (r"{\curl}{\div}{x}", r"{ \curl } { \div } x"),
    ] {
        let outcome = run_flatten_groups_with_packages(packages, source, FLATTEN_STRICT);
        assert_eq!(outcome.text, expected, "preserving spacing: {source}");
        let again = run_flatten_groups_with_packages(packages, &outcome.text, FLATTEN_STRICT);
        assert_eq!(again.text, outcome.text, "idempotent: {source}");
    }
}

#[test]
fn groups_that_no_slot_could_capture_still_flatten() {
    for (packages, source, expected) in [
        // Base `\sin` takes no arguments.
        (&["base", "ams"][..], r"\sin{[2]}x", r"\sin [ 2 ] x"),
        // A command carrying scripts has stopped reading arguments.
        (
            &["base", "ams", "physics"],
            r"\sin^2{[2]}x",
            r"\sin ^ { 2 } [ 2 ] x",
        ),
        // The group does not start with the optional delimiter.
        (&["base", "ams", "physics"], r"\sin{2}x", r"\sin 2 x"),
        // Nothing after the group opens an optional slot of its last child.
        (&["base", "ams", "physics"], r"{\sin}x", r"\sin x"),
        // `\sqrt` read its mandatory argument, after which nothing is open.
        (&["base", "ams"], r"\sqrt{x}{[n]}", r"\sqrt { x } [ n ]"),
        // `\\` rejects a space before its `*` and `[dim]`, and in math mode
        // the serializer always writes one there.
        (&["base", "ams"], r"a\\{[x]}b", r"a \\ [ x ] b"),
        (&["base", "ams"], r"a\\{*}b", r"a \\ * b"),
        (&["base", "ams"], r"a\\*{[x]}b", r"a \\* [ x ] b"),
        (&["base", "ams"], r"a{\\}*b", r"a \\ * b"),
    ] {
        let outcome = run_flatten_groups_with_packages(packages, source, FLATTEN_STRUCTURAL_ONLY);
        assert_eq!(outcome.text, expected, "{source}");
        assert_eq!(outcome.report.guard_hits.argument_capture, 0, "{source}");
    }
}

#[test]
fn known_commands_and_nonadjacent_groups_keep_the_existing_flattening_behavior() {
    let outcome = run_flatten_groups_with_config(r"\cos{a}{b}+{c}", FLATTEN_STRUCTURAL_ONLY);
    assert_eq!(outcome.text, r"\cos a b + c");
    assert_eq!(outcome.report.guard_hits.unknown_command_arguments, 0);
}

#[test]
fn row_separator_script_bases_keep_their_groups() {
    for source in [r"{\cr}_1", r"{\newline}_1", r"{\\}_1"] {
        let outcome = run_flatten_groups(source);
        let scripted = outcome.ast.children(outcome.ast.root())[0];
        let Node::Scripted { base, .. } = outcome.ast.node(scripted) else {
            panic!("expected a scripted group");
        };
        assert!(matches!(outcome.ast.node(*base), Node::Group { .. }));
    }
}

#[test]
fn digit_group_comma_keeps_its_braces_in_every_strategy() {
    for config in [FLATTEN_STRICT, FLATTEN_STRUCTURAL_ONLY] {
        for (src, expected) in [
            (r"1{,}010{,}000", "1 { , } 010 { , } 000"),
            (r"3{,}5^2", "3 { , } 5 ^ { 2 }"),
            (r"x^{1{,}5}", "x ^ { 1 { , } 5 }"),
        ] {
            let outcome = run_flatten_groups_with_config(src, config);
            assert_eq!(outcome.text, expected);
            assert!(outcome.report.guard_hits.lone_atom_spacing_char > 0);
        }
    }

    for (src, expected) in [
        (r"a{,}b", "a , b"),
        (r"1{,}b", "1 , b"),
        (r"a{,}1", "a , 1"),
        (r"{,}1", ", 1"),
        (r"1{,}", "1 ,"),
        (r"1{.}5", "1 . 5"),
        (r"1{,,}5", "1 , , 5"),
    ] {
        let outcome = run_flatten_groups_with_config(src, FLATTEN_STRUCTURAL_ONLY);
        assert_eq!(outcome.text, expected);
    }
}
