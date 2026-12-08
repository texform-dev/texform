//! Collapse lnot to the standard neg character.
//!
//! ```yaml
//! proposal: lnot-to-neg
//! triggers:
//!   - char:lnot
//! consumes:
//!   eliminates: char:lnot
//!   touches: null
//! produces: char:neg
//! rewrite_patterns:
//!   - {from: \lnot, to: \neg}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static LNOT_TO_NEG: LnotToNegRule {
        key: Base / "lnot-to-neg",
        level: Authoring,
        summary: "Collapse lnot to the standard neg character.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::NEG,
        aliases: [&base::chars::LNOT],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: LNOT_TO_NEG,
        level: Authoring,
        examples: [
        {
            label: lnot_character_alias,
            packages: ["base"],
            input: r"A \lnot B",
            expected: r"A \neg B",
        },
        ]
    }
    // END: Generated examples
}
