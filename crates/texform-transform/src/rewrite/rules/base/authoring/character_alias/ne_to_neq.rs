//! Collapse ne to the explicit neq relation character.
//!
//! ```yaml
//! proposal: ne-to-neq
//! triggers:
//!   - char:ne
//! consumes:
//!   eliminates: char:ne
//!   touches: null
//! produces: char:neq
//! rewrite_patterns:
//!   - {from: \ne, to: \neq}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static NE_TO_NEQ: NeToNeqRule {
        key: Base / "ne-to-neq",
        level: Authoring,
        summary: "Collapse ne to the explicit neq relation character.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::NEQ,
        aliases: [&base::chars::NE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: NE_TO_NEQ,
        level: Authoring,
        examples: [
        {
            label: ne_character_alias,
            packages: ["base"],
            input: r"A \ne B",
            expected: r"A \neq B",
        },
        ]
    }
    // END: Generated examples
}
