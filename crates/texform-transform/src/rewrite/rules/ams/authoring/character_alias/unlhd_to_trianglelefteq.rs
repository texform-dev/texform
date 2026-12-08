//! Collapse unlhd to the descriptive trianglelefteq character.
//!
//! ```yaml
//! proposal: unlhd-to-trianglelefteq
//! triggers:
//!   - char:unlhd
//! consumes:
//!   eliminates: char:unlhd
//!   touches: null
//! produces: char:trianglelefteq
//! rewrite_patterns:
//!   - {from: \unlhd, to: \trianglelefteq}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static UNLHD_TO_TRIANGLELEFTEQ: UnlhdToTrianglelefteqRule {
        key: Ams / "unlhd-to-trianglelefteq",
        level: Authoring,
        summary: "Collapse unlhd to the descriptive trianglelefteq character.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::TRIANGLELEFTEQ,
        aliases: [&ams::chars::UNLHD],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: UNLHD_TO_TRIANGLELEFTEQ,
        level: Authoring,
        examples: [
        {
            label: unlhd_character_alias,
            packages: ["base", "ams"],
            input: r"A \unlhd B",
            expected: r"A \trianglelefteq B",
        },
        ]
    }
    // END: Generated examples
}
