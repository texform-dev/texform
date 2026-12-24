use serde::{Deserialize, Serialize};

/// Error type for fallible LaTeX serialization.
///
/// The current serializer is infallible; this type exists so the
/// public `Document::to_latex*` API can stay stable if serialization later
/// grows validation or IO-free failure modes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SerializeError {
    /// Reserved for future fallible serialization paths.
    Unsupported,
}

impl std::fmt::Display for SerializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SerializeError::Unsupported => f.write_str("unsupported serialization operation"),
        }
    }
}

impl std::error::Error for SerializeError {}

/// Output style. Both styles are deterministic and text-idempotent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Explicit token spacing, byte-stable across releases.
    #[default]
    Spaced,
    /// Lexically required spaces, and unbraced scripts for single characters
    /// and symbols that TeX reads as one token (`x_i`, `x^\alpha`).
    /// Layout may improve across releases while preserving parsed structure.
    Compact,
}

/// Serialization options. Omitted fields use the spaced style; unknown keys fail.
/// Spaced output is byte-stable; compact output preserves parsed structure and
/// is idempotent, but its layout may improve across releases.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SerializeOptions {
    /// Output style; [`Style::Spaced`] when omitted.
    pub style: Style,
}

impl From<Style> for SerializeOptions {
    fn from(style: Style) -> Self {
        Self { style }
    }
}

/// Layout decisions resolved from a [`Style`]. Both styles write subscripts
/// first and brace infix operands only when required, so neither is a setting.
#[derive(Clone, Copy)]
pub(crate) struct StyleSettings {
    /// Insert optional math-mode spaces between atoms.
    pub(super) optional_space: bool,
    /// Drop a script's braces when it is a single safe token
    /// (see `Serializer::single_script_token`).
    pub(super) bare_scripts: bool,
}

impl Style {
    pub(crate) const fn settings(self) -> StyleSettings {
        let compact = matches!(self, Self::Compact);
        StyleSettings {
            optional_space: !compact,
            bare_scripts: compact,
        }
    }
}
