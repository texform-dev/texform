//! Normalize square to Box for corpus form.
//!
//! ```yaml
//! proposal: square-to-Box
//! triggers:
//!   - char:square
//! consumes:
//!   eliminates: char:square
//!   touches: null
//! produces: char:Box
//! rewrite_patterns:
//!   - {from: \square, to: \Box}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static SQUARE_TO_BOX: SquareToBoxRule {
        key: Ams / "square-to-Box",
        level: Faithful,
        summary: "Normalize square to Box for corpus form.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::BOX,
        aliases: [&ams::chars::SQUARE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: SQUARE_TO_BOX,
        level: Faithful,
        examples: [
        {
            label: square_character_alias,
            packages: ["base", "ams"],
            input: r"A \square B",
            expected: r"A \Box B",
        },
        ]
    }
    // END: Generated examples
}
