//! Collapse llless to the shorter lll character.
//!
//! ```yaml
//! proposal: llless-to-lll
//! triggers:
//!   - char:llless
//! consumes:
//!   eliminates: char:llless
//!   touches: null
//! produces: char:lll
//! rewrite_patterns:
//!   - {from: \llless, to: \lll}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static LLLESS_TO_LLL: LllessToLllRule {
        key: Ams / "llless-to-lll",
        level: Authoring,
        summary: "Collapse llless to the shorter lll character.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::LLL,
        aliases: [&ams::chars::LLLESS],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: LLLESS_TO_LLL,
        level: Authoring,
        examples: [
        {
            label: llless_character_alias,
            packages: ["base", "ams"],
            input: r"A \llless B",
            expected: r"A \lll B",
        },
        ]
    }
    // END: Generated examples
}
