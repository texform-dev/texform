//! Normalize restriction to upharpoonright for corpus form.
//!
//! ```yaml
//! proposal: restriction-to-upharpoonright
//! triggers:
//!   - char:restriction
//! consumes:
//!   eliminates: char:restriction
//!   touches: null
//! produces: char:upharpoonright
//! rewrite_patterns:
//!   - {from: \restriction, to: \upharpoonright}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static RESTRICTION_TO_UPHARPOONRIGHT: RestrictionToUpharpoonrightRule {
        key: Ams / "restriction-to-upharpoonright",
        level: Faithful,
        summary: "Normalize restriction to upharpoonright for corpus form.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::UPHARPOONRIGHT,
        aliases: [&ams::chars::RESTRICTION],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: RESTRICTION_TO_UPHARPOONRIGHT,
        level: Faithful,
        examples: [
        {
            label: restriction_character_alias,
            packages: ["base", "ams"],
            input: r"A \restriction B",
            expected: r"A \upharpoonright B",
        },
        ]
    }
    // END: Generated examples
}
