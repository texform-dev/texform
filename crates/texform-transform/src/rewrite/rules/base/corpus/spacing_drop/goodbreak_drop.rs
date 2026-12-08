//! Drop goodbreak as a pure linebreak hint during cleanup-oriented normalization.
//!
//! ```yaml
//! proposal: goodbreak-drop
//! triggers:
//!   - cmd:goodbreak
//! consumes:
//!   eliminates: cmd:goodbreak
//!   touches: null
//! produces: null
//! rewrite_patterns:
//!   - {from: \goodbreak, to: ''}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::helpers::drop_prefix_command;
use crate::rewrite::rule::{RuleConsumes, RuleProduces};
use crate::rewrite::{cmd_targets, define_rule};

define_rule! {
    pub static GOODBREAK_DROP: GoodbreakDropRule {
        key: Base / "goodbreak-drop",
        level: Corpus,
        summary: "Drop goodbreak as a pure linebreak hint during cleanup-oriented normalization.",
        enabled_by_packages: [Base],
        triggers: cmd_targets![&base::cmd::GOODBREAK],
        consumes: RuleConsumes {
            eliminates: cmd_targets![&base::cmd::GOODBREAK],
            touches: &[],
        },
        produces: RuleProduces {
            targets: &[],
        },
        apply(rule, cx, node_id) {
            drop_prefix_command(cx, Self::KEY, node_id, &base::cmd::GOODBREAK)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: GOODBREAK_DROP,
        level: Corpus,
        examples: [
        {
            label: goodbreak_inside_polynomial,
            packages: ["base"],
            input: r"x_1+x_2\goodbreak+x_3+x_4",
            expected: r"x_1+x_2+x_3+x_4",
        },
        {
            label: goodbreak_before_condition,
            packages: ["base"],
            input: r"S_n=a_1+\cdots+a_n\goodbreak,\ n\ge 1",
            expected: r"S_n=a_1+\cdots+a_n,\ n\ge 1",
        },
        ]
    }
    // END: Generated examples

    transform_examples! {
        rule: GOODBREAK_DROP,
        level: Corpus,
        examples: [
            { label: goodbreak_as_superscript_base, packages: ["base"], input: r"\goodbreak^2", expected: r"{}^2" },
            { label: goodbreak_as_subscript_base, packages: ["base"], input: r"\goodbreak_x", expected: r"{}_x" },
        ]
    }
}
