//! Normalize physics cross-product glyph aliases to times for corpus form.
//!
//! ```yaml
//! proposal: cross-aliases-to-times
//! triggers:
//!   - char:cp
//!   - char:cross
//!   - char:crossproduct
//! consumes:
//!   eliminates: [char:cp, char:cross, char:crossproduct]
//!   touches: null
//! produces: char:times
//! rewrite_patterns:
//!   - {label: cp, from: \cp, to: \times}
//!   - {label: cross, from: \cross, to: \times}
//!   - {label: crossproduct, from: \crossproduct, to: \times}
//! ```

use texform_knowledge::builtin::base;
use texform_knowledge::builtin::physics;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static CROSS_ALIASES_TO_TIMES: CrossAliasesToTimesRule {
        key: Physics / "cross-aliases-to-times",
        level: Faithful,
        summary: "Normalize physics cross-product glyph aliases to times for corpus form.",
        enabled_by_packages: [Physics],
        kind: char,
        canonical: &base::chars::TIMES,
        aliases: [
            &physics::chars::CP,
            &physics::chars::CROSS,
            &physics::chars::CROSSPRODUCT,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: CROSS_ALIASES_TO_TIMES,
        level: Faithful,
        examples: [
        {
            label: cp_character_alias,
            packages: ["base", "physics"],
            input: r"A \cp B",
            expected: r"A \times B",
        },
        {
            label: cross_character_alias,
            packages: ["base", "physics"],
            input: r"A \cross B",
            expected: r"A \times B",
        },
        {
            label: crossproduct_character_alias,
            packages: ["base", "physics"],
            input: r"A \crossproduct B",
            expected: r"A \times B",
        },
        ]
    }
    // END: Generated examples
}
