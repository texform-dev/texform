//! Collapse gggtr to the shorter ggg character.
//!
//! ```yaml
//! proposal: gggtr-to-ggg
//! triggers:
//!   - char:gggtr
//! consumes:
//!   eliminates: char:gggtr
//!   touches: null
//! produces: char:ggg
//! rewrite_patterns:
//!   - {from: \gggtr, to: \ggg}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static GGGTR_TO_GGG: GggtrToGggRule {
        key: Ams / "gggtr-to-ggg",
        level: Authoring,
        summary: "Collapse gggtr to the shorter ggg character.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::GGG,
        aliases: [&ams::chars::GGGTR],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: GGGTR_TO_GGG,
        level: Authoring,
        examples: [
        {
            label: gggtr_character_alias,
            packages: ["base", "ams"],
            input: r"A \gggtr B",
            expected: r"A \ggg B",
        },
        ]
    }
    // END: Generated examples
}
