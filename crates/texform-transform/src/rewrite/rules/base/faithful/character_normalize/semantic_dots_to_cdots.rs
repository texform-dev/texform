//! Normalize semantic centered-dot ellipsis aliases to cdots for corpus form.
//!
//! ```yaml
//! proposal: semantic-dots-to-cdots
//! triggers:
//!   - char:dotsb
//!   - char:dotsm
//!   - char:dotsi
//! consumes:
//!   eliminates: [char:dotsb, char:dotsm, char:dotsi]
//!   touches: null
//! produces: char:cdots
//! rewrite_patterns:
//!   - {label: dotsb, from: \dotsb, to: \cdots}
//!   - {label: dotsm, from: \dotsm, to: \cdots}
//!   - {label: dotsi, from: \dotsi, to: \cdots}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static SEMANTIC_DOTS_TO_CDOTS: SemanticDotsToCdotsRule {
        key: Base / "semantic-dots-to-cdots",
        level: Faithful,
        summary: "Normalize semantic centered-dot ellipsis aliases to cdots for corpus form.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::CDOTS,
        aliases: [
            &base::chars::DOTSB,
            &base::chars::DOTSM,
            &base::chars::DOTSI,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: SEMANTIC_DOTS_TO_CDOTS,
        level: Faithful,
        examples: [
        {
            label: dotsb_character_alias,
            packages: ["base"],
            input: r"A \dotsb B",
            expected: r"A \cdots B",
        },
        {
            label: dotsm_character_alias,
            packages: ["base"],
            input: r"A \dotsm B",
            expected: r"A \cdots B",
        },
        {
            label: dotsi_character_alias,
            packages: ["base"],
            input: r"A \dotsi B",
            expected: r"A \cdots B",
        },
        ]
    }
    // END: Generated examples
}
