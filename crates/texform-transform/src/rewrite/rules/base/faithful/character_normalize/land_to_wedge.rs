//! Normalize land to wedge for corpus form.
//!
//! ```yaml
//! proposal: land-to-wedge
//! triggers:
//!   - char:land
//! consumes:
//!   eliminates: char:land
//!   touches: null
//! produces: char:wedge
//! rewrite_patterns:
//!   - {from: \land, to: \wedge}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static LAND_TO_WEDGE: LandToWedgeRule {
        key: Base / "land-to-wedge",
        level: Faithful,
        summary: "Normalize land to wedge for corpus form.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::WEDGE,
        aliases: [&base::chars::LAND],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: LAND_TO_WEDGE,
        level: Faithful,
        examples: [
        {
            label: land_character_alias,
            packages: ["base"],
            input: r"A \land B",
            expected: r"A \wedge B",
        },
        ]
    }
    // END: Generated examples
}
