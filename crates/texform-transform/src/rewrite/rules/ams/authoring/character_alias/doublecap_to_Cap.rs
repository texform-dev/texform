//! Collapse doublecap to the more common Cap character.
//!
//! ```yaml
//! proposal: doublecap-to-Cap
//! triggers:
//!   - char:doublecap
//! consumes:
//!   eliminates: char:doublecap
//!   touches: null
//! produces: char:Cap
//! rewrite_patterns:
//!   - {from: \doublecap, to: \Cap}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static DOUBLECAP_TO_CAP: DoublecapToCapRule {
        key: Ams / "doublecap-to-Cap",
        level: Authoring,
        summary: "Collapse doublecap to the more common Cap character.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::CAP,
        aliases: [&ams::chars::DOUBLECAP],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: DOUBLECAP_TO_CAP,
        level: Authoring,
        examples: [
        {
            label: doublecap_character_alias,
            packages: ["base", "ams"],
            input: r"A \doublecap B",
            expected: r"A \Cap B",
        },
        ]
    }
    // END: Generated examples
}
