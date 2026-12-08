//! Normalize semantic baseline ellipsis aliases to ldots for corpus form.
//!
//! ```yaml
//! proposal: semantic-dots-to-ldots
//! triggers:
//!   - char:dotsc
//!   - char:dotso
//! consumes:
//!   eliminates: [char:dotsc, char:dotso]
//!   touches: null
//! produces: char:ldots
//! rewrite_patterns:
//!   - {label: dotsc, from: \dotsc, to: \ldots}
//!   - {label: dotso, from: \dotso, to: \ldots}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static SEMANTIC_DOTS_TO_LDOTS: SemanticDotsToLdotsRule {
        key: Base / "semantic-dots-to-ldots",
        level: Faithful,
        summary: "Normalize semantic baseline ellipsis aliases to ldots for corpus form.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::LDOTS,
        aliases: [
            &base::chars::DOTSC,
            &base::chars::DOTSO,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: SEMANTIC_DOTS_TO_LDOTS,
        level: Faithful,
        examples: [
        {
            label: dotsc_character_alias,
            packages: ["base"],
            input: r"A \dotsc B",
            expected: r"A \ldots B",
        },
        {
            label: dotso_character_alias,
            packages: ["base"],
            input: r"A \dotso B",
            expected: r"A \ldots B",
        },
        ]
    }
    // END: Generated examples
}
