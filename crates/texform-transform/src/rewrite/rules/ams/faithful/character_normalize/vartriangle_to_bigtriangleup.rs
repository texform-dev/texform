//! Normalize vartriangle to bigtriangleup for corpus form.
//!
//! ```yaml
//! proposal: vartriangle-to-bigtriangleup
//! triggers:
//!   - char:vartriangle
//! consumes:
//!   eliminates: char:vartriangle
//!   touches: null
//! produces: char:bigtriangleup
//! rewrite_patterns:
//!   - {from: \vartriangle, to: \bigtriangleup}
//! ```

use texform_knowledge::builtin::ams;
use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static VARTRIANGLE_TO_BIGTRIANGLEUP: VartriangleToBigtriangleupRule {
        key: Ams / "vartriangle-to-bigtriangleup",
        level: Faithful,
        summary: "Normalize vartriangle to bigtriangleup for corpus form.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &base::chars::BIGTRIANGLEUP,
        aliases: [&ams::chars::VARTRIANGLE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: VARTRIANGLE_TO_BIGTRIANGLEUP,
        level: Faithful,
        examples: [
        {
            label: vartriangle_character_alias,
            packages: ["base", "ams"],
            input: r"A \vartriangle B",
            expected: r"A \bigtriangleup B",
        },
        {
            label: vartriangle_script_position,
            packages: ["base", "ams"],
            input: r"x_{\vartriangle}",
            expected: r"x_{\bigtriangleup}",
        },
        ]
    }
    // END: Generated examples
}
