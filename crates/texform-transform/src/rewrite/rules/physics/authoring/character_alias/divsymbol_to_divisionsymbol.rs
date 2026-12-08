//! Collapse divsymbol to the documented divisionsymbol character alias.
//!
//! ```yaml
//! proposal: divsymbol-to-divisionsymbol
//! triggers:
//!   - char:divsymbol
//! consumes:
//!   eliminates: char:divsymbol
//!   touches: null
//! produces: char:divisionsymbol
//! rewrite_patterns:
//!   - {from: \divsymbol, to: \divisionsymbol}
//! ```

use texform_knowledge::builtin::physics;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static DIVSYMBOL_TO_DIVISIONSYMBOL: DivsymbolToDivisionsymbolRule {
        key: Physics / "divsymbol-to-divisionsymbol",
        level: Authoring,
        summary: "Collapse divsymbol to the documented divisionsymbol character alias.",
        enabled_by_packages: [Physics],
        kind: char,
        canonical: &physics::chars::DIVISIONSYMBOL,
        aliases: [&physics::chars::DIVSYMBOL],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: DIVSYMBOL_TO_DIVISIONSYMBOL,
        level: Authoring,
        examples: [
        {
            label: divsymbol_character_alias,
            packages: ["base", "physics"],
            input: r"A \divsymbol B",
            expected: r"A \divisionsymbol B",
        },
        ]
    }
    // END: Generated examples
}
