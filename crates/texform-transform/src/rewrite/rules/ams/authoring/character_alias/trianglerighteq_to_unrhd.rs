//! Collapse trianglerighteq to the more common unrhd character.
//!
//! ```yaml
//! proposal: trianglerighteq-to-unrhd
//! triggers:
//!   - char:trianglerighteq
//! consumes:
//!   eliminates: char:trianglerighteq
//!   touches: null
//! produces: char:unrhd
//! rewrite_patterns:
//!   - {from: \trianglerighteq, to: \unrhd}
//! ```

use texform_knowledge::builtin::ams;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static TRIANGLERIGHTEQ_TO_UNRHD: TrianglerighteqToUnrhdRule {
        key: Ams / "trianglerighteq-to-unrhd",
        level: Authoring,
        summary: "Collapse trianglerighteq to the more common unrhd character.",
        enabled_by_packages: [Ams],
        kind: char,
        canonical: &ams::chars::UNRHD,
        aliases: [&ams::chars::TRIANGLERIGHTEQ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: TRIANGLERIGHTEQ_TO_UNRHD,
        level: Authoring,
        examples: [
        {
            label: trianglerighteq_character_alias,
            packages: ["base", "ams"],
            input: r"A \trianglerighteq B",
            expected: r"A \unrhd B",
        },
        ]
    }
    // END: Generated examples
}
