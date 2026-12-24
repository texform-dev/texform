//! Deterministic AST serializer — converts [`Ast`] back to LaTeX text.
//!
//! The serializer is independent of the transform stage: it covers the full AST
//! node vocabulary and makes no assumptions about whether the input has been
//! normalized. Its default style targets the `corpus` / `equiv` use cases with
//! strong disambiguation and explicit token boundaries in math mode, while text
//! mode content is preserved verbatim.
//!
//! # Architecture
//!
//! ```text
//! Serializer (recursive AST walk)
//!   -> emit atom with kind + mode
//!   -> AtomWriter decides inter-atom boundary
//!   -> String
//! ```
//!
//! Most spacing rules are concentrated in the atom writer's boundary decision.
//! Optional math spacing inspects the previous atom, the next atom, the
//! content mode, and the active [`SerializeOptions`]. Lexical separators are
//! a separate decision that no option can remove. Control-word separation
//! combines the previous atom's identity with the emitted ending and the next
//! character, following the lexer's ASCII command names; it covers control
//! sequences, `\left` / `\right` delimiters such as `\langle`, error
//! snippets, and dimensions written without braces. In math mode, a control
//! sequence also stays separated from a sibling `[` or `*`, which could
//! otherwise be absorbed as an optional or star argument (`\\ [6pt]`). Text
//! mode adds no other spaces.
//!
//! A few wrapper/scalar helpers still append a preformatted space directly
//! (empty padded groups). That byte is part of the
//! emitted ending, so later boundary checks must not insert a second lexical
//! separator from the old atom kind.
//! The serializer never repairs spacing with a post-pass string replacement.

mod arguments;
mod emit;
mod fragments;
mod options;
mod protection;
mod script_tokens;
mod writer;

#[cfg(test)]
mod tests;

use std::cell::RefCell;

use crate::ast::Ast;

use emit::Serializer;
use fragments::{FragmentRecorder, NoopRecorder};

pub use fragments::{FragmentKind, FragmentRole, FragmentedLatex, SerializationFragment};
pub use options::{SerializeError, SerializeOptions, Style};

/// Serialize an AST to LaTeX using the default spaced style.
pub fn serialize(ast: &Ast) -> String {
    serialize_with(ast, &SerializeOptions::default())
}

/// Serialize an AST to LaTeX with explicit style options.
pub fn serialize_with(ast: &Ast, options: &SerializeOptions) -> String {
    let protection = RefCell::new(None);
    let settings = options.style.settings();
    let mut serializer = Serializer::new(ast, &settings, NoopRecorder, &protection);
    serializer.serialize_root();
    serializer.finish()
}

/// Serialize an AST to LaTeX and record its typed output fragments.
pub fn serialize_fragmented(ast: &Ast) -> FragmentedLatex {
    serialize_fragmented_with(ast, &SerializeOptions::default())
}

/// Serialize an AST to LaTeX and typed output fragments with explicit options.
pub fn serialize_fragmented_with(ast: &Ast, options: &SerializeOptions) -> FragmentedLatex {
    let protection = RefCell::new(None);
    let settings = options.style.settings();
    let mut serializer = Serializer::new(
        ast,
        &settings,
        FragmentRecorder::with_capacity(ast.node_count()),
        &protection,
    );
    serializer.serialize_root();
    serializer.finish()
}
