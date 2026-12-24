/// Whether `unit` is a supported unit, optionally with TeX's `true` prefix.
///
/// TeX accepts `true` only before the absolute units, not before `em`, `ex`,
/// or `mu`.
pub(crate) fn is_valid_dimension_unit(unit: &str) -> bool {
    match unit.strip_prefix("true") {
        Some(unit) => matches!(unit, "pt" | "pc" | "in" | "cm" | "mm"),
        None => matches!(
            unit,
            "em" | "ex" | "pt" | "pc" | "px" | "in" | "cm" | "mm" | "mu"
        ),
    }
}

/// Whether the control word `name` can stand for a whole length, as
/// `\textwidth` and `\parindent` do.
///
/// Every control word qualifies without a knowledge-base lookup, except the TeX
/// primitives that need further tokens to form a length (`\wd0`,
/// `\dimexpr...\relax`): reading only the name would leave the rest as content.
pub(crate) fn is_length_control_word(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && !matches!(
            name,
            "wd" | "ht"
                | "dp"
                | "dimen"
                | "skip"
                | "muskip"
                | "count"
                | "fontdimen"
                | "numexpr"
                | "dimexpr"
                | "glueexpr"
                | "muexpr"
                | "the"
        )
}
