//! Collapse vartriangleleft to the more common lhd character.
//!
//! ```yaml
//! proposal: vartriangleleft-to-lhd
//! triggers:
//!   - char:vartriangleleft
//! consumes:
//!   eliminates: char:vartriangleleft
//!   touches: null
//! produces: char:lhd
//! rewrite_patterns:
//!   - {from: \vartriangleleft, to: \lhd}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static VARTRIANGLELEFT_TO_LHD: VartriangleleftToLhdRule {
        key: Ams / "vartriangleleft-to-lhd",
        level: Authoring,
        summary: "Collapse vartriangleleft to the more common lhd character.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::LHD,
        aliases: [&ams::chars::VARTRIANGLELEFT],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: VARTRIANGLELEFT_TO_LHD,
        level: Authoring,
        examples: [
        {
            label: vartriangleleft_character_alias,
            packages: ["base", "ams"],
            input: r"A \vartriangleleft B",
            expected: r"A \lhd B",
        },
        ]
    }
    // END: Generated examples
}
