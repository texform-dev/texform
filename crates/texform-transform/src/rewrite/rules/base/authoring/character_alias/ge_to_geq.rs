//! Collapse ge to the explicit geq relation character.
//!
//! ```yaml
//! proposal: ge-to-geq
//! triggers:
//!   - char:ge
//! consumes:
//!   eliminates: char:ge
//!   touches: null
//! produces: char:geq
//! rewrite_patterns:
//!   - {from: \ge, to: \geq}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static GE_TO_GEQ: GeToGeqRule {
        key: Base / "ge-to-geq",
        level: Authoring,
        summary: "Collapse ge to the explicit geq relation character.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::GEQ,
        aliases: [&base::chars::GE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: GE_TO_GEQ,
        level: Authoring,
        examples: [
        {
            label: ge_character_alias,
            packages: ["base"],
            input: r"A \ge B",
            expected: r"A \geq B",
        },
        ]
    }
    // END: Generated examples
}
