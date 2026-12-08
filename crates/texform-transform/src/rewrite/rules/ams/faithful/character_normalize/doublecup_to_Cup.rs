//! Normalize doublecup to Cup for corpus form.
//!
//! ```yaml
//! proposal: doublecup-to-Cup
//! triggers:
//!   - char:doublecup
//! consumes:
//!   eliminates: char:doublecup
//!   touches: null
//! produces: char:Cup
//! rewrite_patterns:
//!   - {from: \doublecup, to: \Cup}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static DOUBLECUP_TO_CUP: DoublecupToCupRule {
        key: Ams / "doublecup-to-Cup",
        level: Faithful,
        summary: "Normalize doublecup to Cup for corpus form.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::CUP,
        aliases: [&ams::chars::DOUBLECUP],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: DOUBLECUP_TO_CUP,
        level: Faithful,
        examples: [
        {
            label: doublecup_character_alias,
            packages: ["base", "ams"],
            input: r"A \doublecup B",
            expected: r"A \Cup B",
        },
        ]
    }
    // END: Generated examples
}
