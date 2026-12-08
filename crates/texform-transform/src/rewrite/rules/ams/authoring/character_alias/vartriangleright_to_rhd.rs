//! Collapse vartriangleright to the more common rhd character.
//!
//! ```yaml
//! proposal: vartriangleright-to-rhd
//! triggers:
//!   - char:vartriangleright
//! consumes:
//!   eliminates: char:vartriangleright
//!   touches: null
//! produces: char:rhd
//! rewrite_patterns:
//!   - {from: \vartriangleright, to: \rhd}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static VARTRIANGLERIGHT_TO_RHD: VartrianglerightToRhdRule {
        key: Ams / "vartriangleright-to-rhd",
        level: Authoring,
        summary: "Collapse vartriangleright to the more common rhd character.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::RHD,
        aliases: [&ams::chars::VARTRIANGLERIGHT],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: VARTRIANGLERIGHT_TO_RHD,
        level: Authoring,
        examples: [
        {
            label: vartriangleright_character_alias,
            packages: ["base", "ams"],
            input: r"A \vartriangleright B",
            expected: r"A \rhd B",
        },
        ]
    }
    // END: Generated examples
}
