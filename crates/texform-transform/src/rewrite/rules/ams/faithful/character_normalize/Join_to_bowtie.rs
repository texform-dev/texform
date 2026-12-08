//! Normalize Join to bowtie for corpus form.
//!
//! ```yaml
//! proposal: Join-to-bowtie
//! triggers:
//!   - char:Join
//! consumes:
//!   eliminates: char:Join
//!   touches: null
//! produces: char:bowtie
//! rewrite_patterns:
//!   - {from: \Join, to: \bowtie}
//! ```

use texform_knowledge::builtin::ams;
use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static JOIN_TO_BOWTIE: JoinToBowtieRule {
        key: Ams / "Join-to-bowtie",
        level: Faithful,
        summary: "Normalize Join to bowtie for corpus form.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &base::chars::BOWTIE,
        aliases: [&ams::chars::JOIN],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: JOIN_TO_BOWTIE,
        level: Faithful,
        examples: [
        {
            label: join_character_alias,
            packages: ["base", "ams"],
            input: r"A \Join B",
            expected: r"A \bowtie B",
        },
        ]
    }
    // END: Generated examples
}
