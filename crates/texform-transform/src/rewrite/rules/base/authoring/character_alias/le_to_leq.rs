//! Collapse le to the explicit leq relation character.
//!
//! ```yaml
//! proposal: le-to-leq
//! triggers:
//!   - char:le
//! consumes:
//!   eliminates: char:le
//!   touches: null
//! produces: char:leq
//! rewrite_patterns:
//!   - {from: \le, to: \leq}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static LE_TO_LEQ: LeToLeqRule {
        key: Base / "le-to-leq",
        level: Authoring,
        summary: "Collapse le to the explicit leq relation character.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::LEQ,
        aliases: [&base::chars::LE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: LE_TO_LEQ,
        level: Authoring,
        examples: [
        {
            label: le_character_alias,
            packages: ["base"],
            input: r"A \le B",
            expected: r"A \leq B",
        },
        ]
    }
    // END: Generated examples
}
