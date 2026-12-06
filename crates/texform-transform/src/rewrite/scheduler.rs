//! Fixed-point scheduler for the rewrite phase.

use std::num::NonZeroUsize;
use std::ops::ControlFlow;

use rustc_hash::FxHashMap;

use crate::ast::{Ast, NodeId};
use crate::helpers::node_target_name;
use crate::knowledge::lookup_command_node_name;
use crate::parse::{ContentMode, ParseContext};
use crate::report::ReportRecorder;
use crate::rewrite::RewriteError;
use crate::rewrite::plan::Plan;
use crate::rewrite::rule::{RuleEffect, RuleMeta, RuleTarget};
use crate::rewrite::rule_context::RuleContext;

pub(super) struct RewriteOutcome {
    pub(super) changed: bool,
    pub(super) no_triggers: bool,
}

pub(super) fn drive_fixed_point(
    ast: &mut Ast,
    parse_ctx: &ParseContext,
    plan: &Plan,
    max_iterations: NonZeroUsize,
    recorder: &mut ReportRecorder,
    candidate_nodes: &mut Vec<NodeId>,
    hit_marks: &mut Vec<u8>,
) -> Result<RewriteOutcome, RewriteError> {
    let rules = plan.rules();
    if rules.is_empty() {
        recorder.record_rewrite_iterations(0);
        return Ok(RewriteOutcome {
            changed: false,
            no_triggers: true,
        });
    }

    if !plan.rules_by_name.may_match(ast) {
        recorder.record_rewrite_iterations(1);
        return Ok(RewriteOutcome {
            changed: false,
            no_triggers: true,
        });
    }

    // Every `RuleTarget` matches only when the node's command/environment name
    // equals the trigger name, so a rule can fire on a node only if that name is
    // one of its trigger names. Index rules by trigger name to skip the rules
    // that provably cannot match, instead of testing all rules against every
    // node. Indices stay in ascending rule order, preserving the fixed-point
    // loop's "first matching rule in plan order wins" semantics.
    let rules_by_name = &plan.rules_by_name;

    for iteration in 0..max_iterations.get() {
        candidate_nodes.clear();

        // Pre-scan reachable nodes:
        // - 0 matches: return immediately with `no_triggers = true`.
        // - 1 match: preorder is trivially `[only_id]`, skipping tree traversal.
        // - >1 matches: mark exact matching slots in `hit_marks` and run a
        //   zero-lookup preorder walk that stops as soon as all hits are ordered.
        let mut match_count = 0usize;
        let mut first_match = None;
        let _ = ast.try_for_each_candidate(crate::ast::CandidateKind::Named, |id, node| {
            if node_target_name(node).is_some_and(|name| rules_by_name.get(name).is_some()) {
                match_count += 1;
                if match_count == 1 {
                    first_match = Some(id);
                } else {
                    if match_count == 2 {
                        hit_marks.clear();
                        hit_marks.resize(ast.slot_capacity(), 0);
                        hit_marks[first_match.expect("first_match set").index()] = 1;
                    }
                    hit_marks[id.index()] = 1;
                }
            }
            ControlFlow::<()>::Continue(())
        });
        match match_count {
            0 => {
                recorder.record_rewrite_iterations(iteration + 1);
                return Ok(RewriteOutcome {
                    changed: iteration > 0,
                    no_triggers: true,
                });
            }
            1 => {
                candidate_nodes.push(first_match.expect("first_match set when count == 1"));
            }
            total_hits => {
                let _ = ast.try_visit_preorder(ast.root(), &mut |id| {
                    if hit_marks[id.index()] != 0 {
                        candidate_nodes.push(id);
                        if candidate_nodes.len() == total_hits {
                            return ControlFlow::Break(());
                        }
                    }
                    ControlFlow::Continue(())
                });
                debug_assert_eq!(candidate_nodes.len(), total_hits);
            }
        }

        let mut changed = false;
        {
            let mut cx = RuleContext::new(ast, parse_ctx.math_catalog(), parse_ctx.text_catalog());
            for &node_id in candidate_nodes.iter() {
                if !cx.ast.contains(node_id) {
                    continue;
                }

                // Re-check the target name because an earlier rule in this
                // iteration may have replaced `node_id` in place.
                let Some(name) = node_target_name(cx.ast.node(node_id)) else {
                    continue;
                };
                let Some(candidates) = rules_by_name.get(name) else {
                    continue;
                };

                for &rule_index in candidates {
                    let rule = rules[rule_index];
                    if !rule_matches(rule.meta(), node_id, &cx) {
                        continue;
                    }

                    let result =
                        rule.apply(&mut cx, node_id)
                            .map_err(|kind| RewriteError::Rule {
                                rule: rule.meta().key,
                                kind,
                            })?;
                    match result {
                        RuleEffect::Applied => {
                            recorder.record_rule_applied(rule.meta().key);
                            #[cfg(debug_assertions)]
                            cx.ast.assert_invariants();
                            changed = true;
                            break;
                        }
                        RuleEffect::Skipped => {
                            recorder.record_rule_skipped(rule.meta().key);
                        }
                    }
                }
            }
        }

        if !changed {
            recorder.record_rewrite_iterations(iteration + 1);
            return Ok(RewriteOutcome {
                changed: iteration > 0,
                no_triggers: false,
            });
        }
    }

    // Every pass so far applied a rule, so the budget ran out before a pass
    // could confirm the fixed point.
    Err(RewriteError::MaxIterationsExceeded {
        max_iterations: max_iterations.get(),
    })
}

/// Map each trigger name to the indices of the rules that trigger on it, in
/// ascending rule order. A rule appears under each distinct name it triggers
/// on; repeated triggers with the same name are collapsed.
pub(super) fn index_rules_by_trigger_name(
    rules: &[&'static dyn crate::rewrite::rule::RewriteRule],
) -> FxHashMap<&'static str, Vec<usize>> {
    let mut by_name: FxHashMap<&'static str, Vec<usize>> = FxHashMap::default();
    for (index, rule) in rules.iter().enumerate() {
        for target in rule.meta().triggers {
            let bucket = by_name.entry(target.name()).or_default();
            if bucket.last() != Some(&index) {
                bucket.push(index);
            }
        }
    }
    by_name
}

fn rule_matches(meta: &RuleMeta, node_id: NodeId, cx: &RuleContext<'_>) -> bool {
    meta.triggers
        .iter()
        .copied()
        .any(|target| target_matches(target, node_id, cx))
}

fn target_matches(target: RuleTarget, node_id: NodeId, cx: &RuleContext<'_>) -> bool {
    match target {
        RuleTarget::Command(record) => cx
            .active_command(node_id)
            .is_some_and(|active| active.name == record.name),
        RuleTarget::Environment(record) => cx
            .active_env(node_id)
            .is_some_and(|active| active.name == record.name),
        RuleTarget::Character(record) => lookup_command_node_name(cx.ast.node(node_id))
            .is_some_and(|name| {
                name == record.name
                    && (cx.lookup_character(name, ContentMode::Math).is_some()
                        || cx.lookup_character(name, ContentMode::Text).is_some())
            }),
    }
}
