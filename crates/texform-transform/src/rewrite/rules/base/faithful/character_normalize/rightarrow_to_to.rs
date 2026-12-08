//! Normalize rightarrow to the shorter to arrow character for corpus form.
//!
//! ```yaml
//! proposal: rightarrow-to-to
//! triggers:
//!   - char:rightarrow
//! consumes:
//!   eliminates: char:rightarrow
//!   touches: null
//! produces: char:to
//! rewrite_patterns:
//!   - {from: \rightarrow, to: \to}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static RIGHTARROW_TO_TO: RightarrowToToRule {
        key: Base / "rightarrow-to-to",
        level: Faithful,
        summary: "Normalize rightarrow to the shorter to arrow character for corpus form.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::TO,
        aliases: [&base::chars::RIGHTARROW],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: RIGHTARROW_TO_TO,
        level: Faithful,
        examples: [
        {
            label: rightarrow_character_alias,
            packages: ["base"],
            input: r"A \rightarrow B",
            expected: r"A \to B",
        },
        ]
    }
    // END: Generated examples
}
