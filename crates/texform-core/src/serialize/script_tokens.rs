//! Which commands TeX accepts as a script without braces.

use std::sync::LazyLock;

use texform_knowledge::builtin::lookup_package;

use crate::ast::{NodeName, SymbolId};

/// Packages whose symbols may be written as bare scripts.
const SYMBOL_PACKAGES: [&str; 4] = ["base", "ams", "upgreek", "mathtools"];

/// Symbols that LaTeX defines as something other than one math
/// character, so that `x_\neq` or `x_\sum` raises an error or typesets only
/// part of the symbol, or that the tested packages leave undefined (`\lt`).
/// A symbol missing here loses its braces, so every new one must be measured.
const NOT_SINGLE_TOKENS: [&str; 65] = [
    "AA",
    "And",
    "Join",
    "Longleftarrow",
    "Longleftrightarrow",
    "Longrightarrow",
    "bigcap",
    "bigcup",
    "bigodot",
    "bigoplus",
    "bigotimes",
    "bigsqcup",
    "biguplus",
    "bigvee",
    "bigwedge",
    "bowtie",
    "cdots",
    "checkmark",
    "circledR",
    "colon",
    "cong",
    "coprod",
    "dashleftarrow",
    "dashrightarrow",
    "ddots",
    "doteq",
    "dotsb",
    "dotsc",
    "dotsi",
    "dotsm",
    "dotso",
    "gt",
    "hdots",
    "hookleftarrow",
    "hookrightarrow",
    "iddots",
    "iiiint",
    "iiint",
    "iint",
    "int",
    "intop",
    "ldots",
    "longleftarrow",
    "longleftrightarrow",
    "longmapsto",
    "longrightarrow",
    "lt",
    "maltese",
    "mapsto",
    "models",
    "ne",
    "neq",
    "notChar",
    "notin",
    "oiiint",
    "oiint",
    "oint",
    "ointop",
    "omicron",
    "prod",
    "rightleftharpoons",
    "sum",
    "upomicron",
    "vdots",
    "yen",
];

/// Whether TeX reads `\name` after `_` or `^` as the whole script.
///
/// TeX takes an unbraced script only from a command that is, or expands to
/// nothing but, one math character. Built-in symbols, the character and
/// delimiter records, are such commands apart from [`NOT_SINGLE_TOKENS`]; the
/// split was measured with XeLaTeX by comparing `x_\name` and `x_{\name}` for
/// every record. Command records are mostly macros (`\tan`, `\dots`, `\,`), and
/// nothing is known about names defined at runtime, so both keep their braces.
pub(super) fn is_single_script_token(name: &NodeName) -> bool {
    static SINGLE: LazyLock<Vec<bool>> = LazyLock::new(|| {
        let mut single = vec![false; SymbolId::COUNT];
        for name in symbol_names().filter(|name| !NOT_SINGLE_TOKENS.contains(name)) {
            if let Some(id) = SymbolId::lookup(name) {
                single[id.index()] = true;
            }
        }
        single
    });
    name.symbol().is_some_and(|id| SINGLE[id.index()])
}

/// Control sequences that [`SYMBOL_PACKAGES`] define as characters or delimiters.
fn symbol_names() -> impl Iterator<Item = &'static str> {
    SYMBOL_PACKAGES
        .iter()
        .filter_map(|package| lookup_package(package))
        .flat_map(|package| {
            let characters = package.characters.iter().map(|record| record.name);
            let delimiters = package.delimiters.iter();
            characters.chain(
                delimiters
                    .filter(|record| record.is_control_sequence)
                    .map(|record| record.name),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new symbol would be written bare without anyone having checked it.
    #[test]
    fn every_built_in_symbol_was_measured() {
        let mut names: Vec<_> = symbol_names().collect();
        names.sort_unstable();
        names.dedup();
        // FNV-1a, which unlike the standard hashers is stable across releases.
        let hash = names
            .join(" ")
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        assert_eq!(
            (names.len(), hash),
            (534, 10_409_609_563_142_884_764),
            "the built-in symbols changed: typeset `x_\\name` and `x_{{\\name}}` with XeLaTeX for \
             each new symbol, add those that differ to NOT_SINGLE_TOKENS, then update this value"
        );
    }

    #[test]
    fn exceptions_name_built_in_symbols() {
        for name in NOT_SINGLE_TOKENS {
            assert!(
                symbol_names().any(|symbol| symbol == name),
                "{name} is not a built-in symbol"
            );
        }
    }
}
