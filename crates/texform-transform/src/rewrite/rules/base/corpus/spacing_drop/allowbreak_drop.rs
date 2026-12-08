//! Drop allowbreak as a pure linebreak hint during cleanup-oriented normalization.
//!
//! ```yaml
//! proposal: allowbreak-drop
//! triggers:
//!   - cmd:allowbreak
//! consumes:
//!   eliminates: cmd:allowbreak
//!   touches: null
//! produces: null
//! rewrite_patterns:
//!   - {from: \allowbreak, to: ''}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::helpers::drop_prefix_command;
use crate::rewrite::rule::{RuleConsumes, RuleProduces};
use crate::rewrite::{cmd_targets, define_rule};

define_rule! {
    pub static ALLOWBREAK_DROP: AllowbreakDropRule {
        key: Base / "allowbreak-drop",
        level: Corpus,
        summary: "Drop allowbreak as a pure linebreak hint during cleanup-oriented normalization.",
        enabled_by_packages: [Base],
        triggers: cmd_targets![&base::cmd::ALLOWBREAK],
        consumes: RuleConsumes {
            eliminates: cmd_targets![&base::cmd::ALLOWBREAK],
            touches: &[],
        },
        produces: RuleProduces {
            targets: &[],
        },
        apply(rule, cx, node_id) {
            drop_prefix_command(cx, Self::KEY, node_id, &base::cmd::ALLOWBREAK)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: ALLOWBREAK_DROP,
        level: Corpus,
        examples: [
        {
            label: allowbreak_between_sum_terms,
            packages: ["base"],
            input: r"f(x_1)+\allowbreak f(x_2)+f(x_3)",
            expected: r"f(x_1)+f(x_2)+f(x_3)",
        },
        ]
    }
    // END: Generated examples

    transform_examples! {
        rule: ALLOWBREAK_DROP,
        level: Corpus,
        examples: [
        {
            label: allowbreak_as_script_base,
            packages: ["base"],
            input: r"\allowbreak^2",
            expected: r"{}^2",
        },
        ]
    }
}
