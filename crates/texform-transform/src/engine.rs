//! Transform phases run in deterministic LowerAttributes → Rewrite →
//! LowerAttributes → FinalizeAst → FlattenGroups rounds. Each phase reaches
//! its own fixed point and reports mutations independently of diagnostics.
//! A phase is skipped when it has already processed the current AST version.
//! Any mutation invalidates the other phases. Once all enabled phases agree
//! on a changed AST, boundary separation inserts any required separators and
//! increments the version so the enabled phases re-converge on the separated
//! tree. After at most eight rounds total the engine either reaches a common
//! fixed point or returns NotConverged. Eliminated-form validation runs last
//! and is read-only.

use crate::ast::{Ast, NodeId, Slot};
use crate::config::TransformConfig;
use crate::context::TransformContext;
use crate::error::TransformError;
use crate::flatten_groups::FlattenGroupsGuardsOverlay;
use crate::parse::ParseContext;
use crate::report::ReportRecorder;
use crate::{argument_capture, finalize_ast, flatten_groups, lower_attributes, rewrite};

/// Reusable scratch buffers shared across transform phases and rounds within
/// or across transform calls, avoiding repeated Vec allocations and frees.
#[doc(hidden)]
#[derive(Default)]
pub struct TransformScratch {
    pub(crate) edges_buf: Vec<(NodeId, Slot)>,
    pub(crate) nodes_buf: Vec<NodeId>,
    pub(crate) relevant_buf: Vec<u8>,
    pub(crate) candidate_nodes: Vec<NodeId>,
}

fn reset_pool_vec<T>(buf: &mut Vec<T>) {
    const MAX_RETAINED: usize = 4096;
    buf.clear();
    if buf.capacity() > MAX_RETAINED {
        buf.shrink_to(MAX_RETAINED);
    }
}

impl TransformScratch {
    /// Clear buffers and cap retained capacities before returning to a pool.
    pub fn clear_for_pool(&mut self) {
        reset_pool_vec(&mut self.edges_buf);
        reset_pool_vec(&mut self.nodes_buf);
        reset_pool_vec(&mut self.relevant_buf);
        reset_pool_vec(&mut self.candidate_nodes);
    }
}

/// Runs the pipeline reusing caller-owned scratch buffers and returns how many
/// boundary hazards separation removed.
pub(crate) fn execute_with_scratch(
    tctx: &TransformContext,
    ast: &mut Ast,
    parse_ctx: &ParseContext,
    cfg: &TransformConfig,
    flatten_groups_overlay: Option<&FlattenGroupsGuardsOverlay>,
    recorder: &mut ReportRecorder,
    scratch: &mut TransformScratch,
) -> Result<usize, TransformError> {
    execute_with(
        tctx,
        ast,
        parse_ctx,
        cfg,
        flatten_groups_overlay,
        recorder,
        true,
        scratch,
    )
}

/// Runs the pipeline without boundary separation, so that tests can show
/// what the round-trip checks see when it is missing.
#[cfg(test)]
pub(crate) fn execute_without_separation(
    tctx: &TransformContext,
    ast: &mut Ast,
    parse_ctx: &ParseContext,
) -> Result<(), TransformError> {
    let mut recorder = ReportRecorder::disabled();
    let mut scratch = TransformScratch::default();
    execute_with(
        tctx,
        ast,
        parse_ctx,
        tctx.default_config(),
        None,
        &mut recorder,
        false,
        &mut scratch,
    )
    .map(drop)
}

#[allow(clippy::too_many_arguments)]
fn execute_with(
    tctx: &TransformContext,
    ast: &mut Ast,
    parse_ctx: &ParseContext,
    cfg: &TransformConfig,
    flatten_groups_overlay: Option<&FlattenGroupsGuardsOverlay>,
    recorder: &mut ReportRecorder,
    separate: bool,
    scratch: &mut TransformScratch,
) -> Result<usize, TransformError> {
    const MAX_ROUNDS: usize = 8;
    recorder.record_unknown_names(ast);
    let enabled = [
        cfg.lower_attributes.enabled,
        cfg.rewrite.enabled,
        cfg.finalize_ast.enabled,
        cfg.flatten_groups.enabled,
    ];
    let mut guards = crate::flatten_groups::FlattenGroupsGuards::from_config(cfg.flatten_groups);
    if let Some(overlay) = flatten_groups_overlay {
        guards.apply_overlay(*overlay);
    }
    let mut version = 0;
    let mut seen = [None; 4];
    let mut rounds = 0;
    let mut separated = 0;
    let mut lower_had_no_candidates = false;
    let mut rewrite_had_no_triggers = false;
    loop {
        while enabled
            .iter()
            .enumerate()
            .any(|(phase, enabled)| *enabled && seen[phase] != Some(version))
        {
            if rounds == MAX_ROUNDS {
                return Err(TransformError::NotConverged {
                    max_rounds: MAX_ROUNDS,
                });
            }
            rounds += 1;
            // Each phase reaches its own fixed point. Any mutation invalidates all
            // other phases, including those earlier in this deterministic order.
            for phase in [0, 1, 0, 2, 3] {
                if !enabled[phase] || seen[phase] == Some(version) {
                    continue;
                }
                let changed = match phase {
                    0 => {
                        let (changed, no_candidates) = lower_attributes::run_with_scratch(
                            ast,
                            parse_ctx,
                            &cfg.lower_attributes,
                            recorder,
                            scratch,
                        );
                        lower_had_no_candidates = no_candidates;
                        changed
                    }
                    1 => {
                        let (changed, no_triggers) = rewrite::run_with_scratch(
                            ast,
                            parse_ctx,
                            tctx.rewrite_plan(),
                            cfg.rewrite.max_iterations,
                            recorder,
                            &mut scratch.candidate_nodes,
                            &mut scratch.relevant_buf,
                        )
                        .map_err(TransformError::Rewrite)?;
                        rewrite_had_no_triggers = no_triggers;
                        changed
                    }
                    2 => finalize_ast::run_with_scratch(
                        ast,
                        &cfg.finalize_ast,
                        recorder,
                        &mut scratch.edges_buf,
                    ),
                    3 => flatten_groups::run_with_scratch(
                        ast,
                        parse_ctx,
                        &guards,
                        recorder,
                        &mut scratch.nodes_buf,
                    ),
                    _ => unreachable!("phase index comes from the fixed schedule"),
                };
                if changed {
                    version += 1;
                    if phase != 1 {
                        rewrite_had_no_triggers = false;
                    }
                    if phase == 3 {
                        // FlattenGroups only unwraps/removes groups; it never creates or
                        // modifies declaratives, prefix commands, or text nodes.
                        if lower_had_no_candidates {
                            seen[0] = Some(version);
                        }
                    } else if phase != 0 {
                        lower_had_no_candidates = false;
                    }
                }
                seen[phase] = Some(version);
            }
        }

        // A parsed tree has no boundary hazards, so an unchanged tree needs no
        // separation. When separation inserts a separator, bump the version so
        // the enabled phases re-converge on the separated tree.
        if !separate || version == 0 {
            break;
        }
        let count =
            argument_capture::separate_boundaries(ast, |mode| parse_ctx.catalog(mode)).len();
        if count == 0 {
            break;
        }
        separated += count;
        version += 1;
        rewrite_had_no_triggers = false;
        lower_had_no_candidates = false;
    }

    if cfg.rewrite.enabled
        && !(rewrite_had_no_triggers && tctx.rewrite_plan().eliminated_subset_of_triggers())
        && let Some(violation) = rewrite::find_first_eliminated_violation(
            ast,
            parse_ctx,
            tctx.rewrite_plan().eliminated_by_name(),
        )
    {
        return Err(TransformError::Rewrite(
            rewrite::RewriteError::ContractViolation {
                target: violation.target,
                node_name: violation.node_name,
            },
        ));
    }

    Ok(separated)
}

#[cfg(test)]
pub(crate) mod tests {
    use texform_knowledge::builtin::{base, physics};

    use super::*;
    use crate::ast::{Node, NodeId};
    use crate::config::{BuildConfig, Profile};
    use crate::flatten_groups::FlattenGroupsConfig;
    use crate::parse::{DelimiterControlItem, ParseConfig, ParseContext, ParseContextBuilder};
    use crate::rewrite::rule_context::RuleContext;
    use crate::rewrite::{
        PackageName, Plan as RewritePlan, RewriteRule, RuleConsumes, RuleEffect, RuleKey,
        RuleLevel, RuleMeta, RuleProduces, RuleTarget,
    };
    use crate::serialize::serialize;

    #[test]
    fn transform_contract_final_checkpoint_runs_after_post_lower_attributes() {
        let parse_ctx =
            ParseContext::from_packages(&["base", "textmacros", "physics", "boldsymbol"]);
        let mut ast = parse_to_ast(&parse_ctx, r"\vb{\rm x}");
        let plan = RewritePlan::from_rules_for_tests(vec![&VB_TO_MATHBF_FOR_CONTRACT_TEST]);
        let context = TransformContext::from_rewrite_plan_for_tests(
            TransformConfig {
                lower_attributes: crate::LowerAttributesConfig::ENABLED,
                rewrite: crate::RewriteConfig::DEFAULT,
                finalize_ast: crate::FinalizeAstConfig::ENABLED,
                flatten_groups: FlattenGroupsConfig::DISABLED,
            },
            plan,
        );

        let report = context
            .run_with_report(&mut ast, &parse_ctx, context.default_config())
            .expect(
                "post LowerAttributes should clear the generated bold prefix before contract check",
            );

        ast.assert_invariants();
        assert_eq!(serialize(&ast), r"\mathrm { x }");
        assert_eq!(report.rewrite.rules[0].applied_count, 1);
        assert!(
            rewrite::collect_eliminated_violations(
                &ast,
                &parse_ctx,
                context.rewrite_plan().eliminated_forms(),
            )
            .is_empty()
        );
    }

    #[test]
    fn rewrite_rechecks_triggers_exposed_from_consumed_arguments() {
        let parse_ctx = ParseContextBuilder::default()
            .packages(&["base"])
            .item(DelimiterControlItem::new("le"))
            .build()
            .expect("parse context should build");
        let tctx =
            TransformContext::from_build_config(BuildConfig::profile(Profile::Equiv), &parse_ctx)
                .expect("transform context should build");

        let mut plain = parse_to_ast(&parse_ctx, r"\big.\big\le");
        let mut reported = plain.clone();

        tctx.run(&mut plain, &parse_ctx)
            .expect("plain run should succeed");
        tctx.run_with_report(&mut reported, &parse_ctx, tctx.default_config())
            .expect("reported run should succeed");

        plain.assert_invariants();
        reported.assert_invariants();
        assert_eq!(serialize(&plain), r"\leq");
        assert_eq!(serialize(&reported), r"\leq");
        assert_eq!(plain.to_syntax_root(), reported.to_syntax_root());
    }

    #[test]
    fn canonical_prefix_lowering_matches_between_plain_and_reported_runs() {
        let parse_ctx = ParseContext::from_packages(&["base"]);
        let tctx =
            TransformContext::from_build_config(BuildConfig::profile(Profile::Equiv), &parse_ctx)
                .expect("transform context should build");
        let cfg = TransformConfig {
            flatten_groups: FlattenGroupsConfig::DISABLED,
            ..*tctx.default_config()
        };

        for src in [r"\sqrt[{\mathbf{x}}]{y}", r"\frac{\mathbf{x}\quad}{y}"] {
            let mut plain = parse_to_ast(&parse_ctx, src);
            let mut reported = plain.clone();

            tctx.run_with(&mut plain, &parse_ctx, &cfg)
                .unwrap_or_else(|err| panic!("plain run failed for {src}: {err}"));
            tctx.run_with_report(&mut reported, &parse_ctx, &cfg)
                .unwrap_or_else(|err| panic!("reported run failed for {src}: {err}"));

            plain.assert_invariants();
            reported.assert_invariants();
            assert_eq!(plain.to_syntax_root(), reported.to_syntax_root(), "{src}");
            assert_eq!(serialize(&plain), serialize(&reported), "{src}");
        }
    }

    #[test]
    fn phase_feedback_cycle_returns_not_converged() {
        let parse_ctx = ParseContext::from_packages(&["base"]);
        let mut ast = parse_to_ast(&parse_ctx, r"\mathbf{x}");
        let context = TransformContext::from_rewrite_plan_for_tests(
            TransformConfig {
                lower_attributes: crate::LowerAttributesConfig::ENABLED,
                rewrite: crate::RewriteConfig::DEFAULT,
                finalize_ast: crate::FinalizeAstConfig::ENABLED,
                flatten_groups: crate::test_configs::FLATTEN_STRICT,
            },
            RewritePlan::from_rules_for_tests(vec![&WRAP_SINGLETON]),
        );
        let error = context.run(&mut ast, &parse_ctx).unwrap_err();
        assert_eq!(error, TransformError::NotConverged { max_rounds: 8 });
        ast.assert_invariants();
    }

    pub(crate) struct WrapSingleton;
    pub(crate) static WRAP_SINGLETON: WrapSingleton = WrapSingleton;
    impl RewriteRule for WrapSingleton {
        fn meta(&self) -> &'static RuleMeta {
            static META: RuleMeta = RuleMeta {
                key: RuleKey {
                    package: PackageName::Base,
                    name: "wrap-singleton-test",
                },
                enabled_by_packages: &[PackageName::Base],
                level: RuleLevel::Authoring,
                summary: "Recreate a singleton group removed by LowerAttributes.",
                triggers: &[RuleTarget::Command(&base::cmd::MATHBF)],
                consumes: RuleConsumes {
                    eliminates: &[],
                    touches: &[RuleTarget::Command(&base::cmd::MATHBF)],
                },
                produces: RuleProduces { targets: &[] },
            };
            &META
        }
        fn apply(
            &self,
            cx: &mut RuleContext<'_>,
            node: NodeId,
        ) -> Result<RuleEffect, rewrite::RuleError> {
            let Some(command) = cx.match_command(node, &base::cmd::MATHBF) else {
                return Ok(RuleEffect::Skipped);
            };
            let Some(crate::ast::ArgumentValue::MathContent(body)) =
                command.args[0].as_ref().map(|a| a.value.clone())
            else {
                return Ok(RuleEffect::Skipped);
            };
            if matches!(cx.ast.node(body), Node::Group { .. }) {
                return Ok(RuleEffect::Skipped);
            }
            // R itself converges; L removes this wrapper and reactivates R.
            let group = cx.ast.implicit_math_group(Vec::new());
            cx.ast.replace_content_child(body, group);
            cx.ast.append_child(group, body);
            Ok(RuleEffect::Applied)
        }
    }

    fn parse_to_ast(parse_ctx: &ParseContext, src: &str) -> Ast {
        let document = parse_ctx
            .parse(src, &ParseConfig::default())
            .try_into_document()
            .expect("source should parse")
            .0;
        Ast::from_syntax_root(&document.to_syntax())
    }

    struct VbToMathbfForContractTest;

    static VB_TO_MATHBF_FOR_CONTRACT_TEST: VbToMathbfForContractTest = VbToMathbfForContractTest;

    impl VbToMathbfForContractTest {
        const KEY: RuleKey = RuleKey {
            package: PackageName::Physics,
            name: "vb-to-mathbf-contract-test",
        };
    }

    impl RewriteRule for VbToMathbfForContractTest {
        fn meta(&self) -> &'static RuleMeta {
            static META: RuleMeta = RuleMeta {
                key: VbToMathbfForContractTest::KEY,
                enabled_by_packages: &[PackageName::Physics],
                level: RuleLevel::Faithful,
                summary: "Create a bold prefix that the post LowerAttributes pass removes.",
                triggers: &[RuleTarget::Command(&physics::cmd::VB)],
                consumes: RuleConsumes {
                    eliminates: &[RuleTarget::Command(&base::cmd::MATHBF)],
                    touches: &[RuleTarget::Command(&physics::cmd::VB)],
                },
                produces: RuleProduces {
                    targets: &[RuleTarget::Command(&base::cmd::MATHBF)],
                },
            };
            &META
        }

        fn apply(
            &self,
            cx: &mut RuleContext<'_>,
            node_id: NodeId,
        ) -> Result<RuleEffect, rewrite::RuleError> {
            let Some(command) = cx.match_command(node_id, &physics::cmd::VB) else {
                return Ok(RuleEffect::Skipped);
            };
            cx.for_rule(Self::KEY)
                .expect_arg_len(command.args, 2, r"\vb")?;
            let body = command.args[1].clone();

            cx.ast.replace_node(
                node_id,
                Node::Command {
                    name: base::cmd::MATHBF.name.into(),
                    args: vec![body],
                    known: true,
                },
            );

            Ok(RuleEffect::Applied)
        }
    }
}
