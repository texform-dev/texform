//! Normalize lor to vee for corpus form.
//!
//! ```yaml
//! proposal: lor-to-vee
//! triggers:
//!   - char:lor
//! consumes:
//!   eliminates: char:lor
//!   touches: null
//! produces: char:vee
//! rewrite_patterns:
//!   - {from: \lor, to: \vee}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static LOR_TO_VEE: LorToVeeRule {
        key: Base / "lor-to-vee",
        level: Faithful,
        summary: "Normalize lor to vee for corpus form.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::VEE,
        aliases: [&base::chars::LOR],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: LOR_TO_VEE,
        level: Faithful,
        examples: [
        {
            label: lor_character_alias,
            packages: ["base"],
            input: r"A \lor B",
            expected: r"A \vee B",
        },
        ]
    }
    // END: Generated examples
}
