//! Collapse owns to the shorter ni character.
//!
//! ```yaml
//! proposal: owns-to-ni
//! triggers:
//!   - char:owns
//! consumes:
//!   eliminates: char:owns
//!   touches: null
//! produces: char:ni
//! rewrite_patterns:
//!   - {from: \owns, to: \ni}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static OWNS_TO_NI: OwnsToNiRule {
        key: Base / "owns-to-ni",
        level: Authoring,
        summary: "Collapse owns to the shorter ni character.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::NI,
        aliases: [&base::chars::OWNS],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: OWNS_TO_NI,
        level: Authoring,
        examples: [
        {
            label: owns_character_alias,
            packages: ["base"],
            input: r"A \owns B",
            expected: r"A \ni B",
        },
        ]
    }
    // END: Generated examples
}
