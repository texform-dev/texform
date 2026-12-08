//! Expand mdet to the vmqty determinant-style builder.
//!
//! ```yaml
//! proposal: mdet-to-vmqty
//! triggers:
//!   - cmd:mdet
//! consumes:
//!   eliminates: cmd:mdet
//!   touches: null
//! produces: cmd:vmqty
//! rewrite_patterns:
//!   - {from: '\mdet{#1}', to: '\vmqty{#1}'}
//! ```

use texform_knowledge::builtin::physics;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static MDET_TO_VMQTY: MdetToVmqtyRule {
        key: Physics / "mdet-to-vmqty",
        level: Faithful,
        summary: "Expand mdet to the vmqty determinant-style builder.",
        enabled_by_packages: [Physics],
        canonical: &physics::cmd::VMQTY,
        aliases: [&physics::cmd::MDET],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: MDET_TO_VMQTY,
        level: Faithful,
        examples: [
        {
            label: mdet_characteristic_polynomial,
            packages: ["base", "physics"],
            input: r"\chi_A(\lambda)=\mdet{A-\lambda I}",
            expected: r"\chi_A(\lambda)=\vmqty{A-\lambda I}",
        },
        ]
    }
    // END: Generated examples
}
