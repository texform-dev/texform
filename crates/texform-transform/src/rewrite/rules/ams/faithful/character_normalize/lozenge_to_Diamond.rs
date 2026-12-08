//! Normalize lozenge to Diamond for corpus form.
//!
//! ```yaml
//! proposal: lozenge-to-Diamond
//! triggers:
//!   - char:lozenge
//! consumes:
//!   eliminates: char:lozenge
//!   touches: null
//! produces: char:Diamond
//! rewrite_patterns:
//!   - {from: \lozenge, to: \Diamond}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static LOZENGE_TO_DIAMOND: LozengeToDiamondRule {
        key: Ams / "lozenge-to-Diamond",
        level: Faithful,
        summary: "Normalize lozenge to Diamond for corpus form.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::DIAMOND,
        aliases: [&ams::chars::LOZENGE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: LOZENGE_TO_DIAMOND,
        level: Faithful,
        examples: [
        {
            label: lozenge_character_alias,
            packages: ["base", "ams"],
            input: r"A \lozenge B",
            expected: r"A \Diamond B",
        },
        ]
    }
    // END: Generated examples
}
