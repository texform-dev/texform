//! Collapse dotproduct to the shorter vdot character alias.
//!
//! ```yaml
//! proposal: dotproduct-to-vdot
//! triggers:
//!   - char:dotproduct
//! consumes:
//!   eliminates: char:dotproduct
//!   touches: null
//! produces: char:vdot
//! rewrite_patterns:
//!   - {from: \dotproduct, to: \vdot}
//! ```

use texform_knowledge::builtin::physics;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static DOTPRODUCT_TO_VDOT: DotproductToVdotRule {
        key: Physics / "dotproduct-to-vdot",
        level: Authoring,
        summary: "Collapse dotproduct to the shorter vdot character alias.",
        enabled_by_packages: [Physics],
        kind: char,
        canonical: &physics::chars::VDOT,
        aliases: [&physics::chars::DOTPRODUCT],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: DOTPRODUCT_TO_VDOT,
        level: Authoring,
        examples: [
        {
            label: dotproduct_character_alias,
            packages: ["base", "physics"],
            input: r"A \dotproduct B",
            expected: r"A \vdot B",
        },
        ]
    }
    // END: Generated examples
}
