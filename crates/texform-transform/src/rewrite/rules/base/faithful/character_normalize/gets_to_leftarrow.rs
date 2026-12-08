//! Normalize gets to leftarrow for corpus form.
//!
//! ```yaml
//! proposal: gets-to-leftarrow
//! triggers:
//!   - char:gets
//! consumes:
//!   eliminates: char:gets
//!   touches: null
//! produces: char:leftarrow
//! rewrite_patterns:
//!   - {from: \gets, to: \leftarrow}
//! ```

use texform_knowledge::builtin::base;

use crate::rewrite::alias_rule;

alias_rule! {
    pub static GETS_TO_LEFTARROW: GetsToLeftarrowRule {
        key: Base / "gets-to-leftarrow",
        level: Faithful,
        summary: "Normalize gets to leftarrow for corpus form.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::LEFTARROW,
        aliases: [&base::chars::GETS],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::transform_examples;

    // START: Generated examples; DO NOT modify
    transform_examples! {
        rule: GETS_TO_LEFTARROW,
        level: Faithful,
        examples: [
        {
            label: gets_character_alias,
            packages: ["base"],
            input: r"A \gets B",
            expected: r"A \leftarrow B",
        },
        ]
    }
    // END: Generated examples
}
