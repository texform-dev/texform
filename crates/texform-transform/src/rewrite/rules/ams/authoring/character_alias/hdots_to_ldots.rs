//! Collapse the amsmath hdots character to ldots.
//!
//! ```yaml
//! proposal: hdots-to-ldots
//! triggers:
//!   - char:hdots
//! consumes:
//!   eliminates: char:hdots
//!   touches: null
//! produces: char:ldots
//! rewrite_patterns:
//!   - {from: \hdots, to: \ldots}
//! ```

use texform_knowledge::builtin::ams;
use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static HDOTS_TO_LDOTS: HdotsToLdotsRule {
        key: Ams / "hdots-to-ldots",
        level: Authoring,
        summary: "Collapse the amsmath hdots character to ldots.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &base::chars::LDOTS,
        aliases: [&ams::chars::HDOTS],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: HDOTS_TO_LDOTS,
        level: Authoring,
        examples: [
        {
            label: hdots_character_alias,
            packages: ["base", "ams"],
            input: r"a_1, \hdots, a_n",
            expected: r"a_1, \ldots, a_n",
        },
        ]
    }
    // END: Generated examples
}
