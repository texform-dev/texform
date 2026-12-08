//! Normalize leadsto to the more common rightsquigarrow corpus form.
//!
//! ```yaml
//! proposal: leadsto-to-rightsquigarrow
//! triggers:
//!   - char:leadsto
//! consumes:
//!   eliminates: char:leadsto
//!   touches: null
//! produces: char:rightsquigarrow
//! rewrite_patterns:
//!   - {from: \leadsto, to: \rightsquigarrow}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static LEADSTO_TO_RIGHTSQUIGARROW: LeadstoToRightsquigarrowRule {
        key: Ams / "leadsto-to-rightsquigarrow",
        level: Faithful,
        summary: "Normalize leadsto to the more common rightsquigarrow corpus form.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::RIGHTSQUIGARROW,
        aliases: [&ams::chars::LEADSTO],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: LEADSTO_TO_RIGHTSQUIGARROW,
        level: Faithful,
        examples: [
        {
            label: leadsto_character_alias,
            packages: ["base", "ams"],
            input: r"A \leadsto B",
            expected: r"A \rightsquigarrow B",
        },
        ]
    }
    // END: Generated examples
}
