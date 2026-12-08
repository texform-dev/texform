//! Collapse Doteq to the descriptive doteqdot character.
//!
//! ```yaml
//! proposal: Doteq-to-doteqdot
//! triggers:
//!   - char:Doteq
//! consumes:
//!   eliminates: char:Doteq
//!   touches: null
//! produces: char:doteqdot
//! rewrite_patterns:
//!   - {from: \Doteq, to: \doteqdot}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static DOTEQ_TO_DOTEQDOT: DoteqToDoteqdotRule {
        key: Ams / "Doteq-to-doteqdot",
        level: Authoring,
        summary: "Collapse Doteq to the descriptive doteqdot character.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::DOTEQDOT,
        aliases: [&ams::chars::DOTEQ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: DOTEQ_TO_DOTEQDOT,
        level: Authoring,
        examples: [
        {
            label: doteq_character_alias,
            packages: ["base", "ams"],
            input: r"A \Doteq B",
            expected: r"A \doteqdot B",
        },
        ]
    }
    // END: Generated examples
}
