use std::ops::Range;

use crate::ast::ContentMode;
use crate::document::NodeSlot;

/// Serialized LaTeX and the typed fragments recorded during the same serialization pass.
///
/// Fragment categories and boundaries are part of the stable `texform` facade
/// contract. Fragments are ordered and non-empty; gaps contain only inserted
/// separator whitespace, while semantic whitespace remains inside its fragment.
///
/// - Wrapper delimiters are separate fragments from scalar
///   [`FragmentKind::Raw`] content.
/// - An escaped character is one [`FragmentKind::Character`] fragment,
///   including its escape sequence.
/// - An empty error snippet emits no fragment. The document still contains an
///   error node, so its `has_errors()` remains true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentedLatex {
    /// Serialized LaTeX string, identical to [`Document::to_latex`].
    pub latex: String,
    /// Non-empty fragments covering `latex`, in order. Empty error snippets emit no fragment.
    pub fragments: Vec<SerializationFragment>,
}

/// A non-empty serialization fragment with its UTF-8 byte span and syntactic provenance.
///
/// `span` indexes the returned [`FragmentedLatex::latex`] string and selects
/// exactly `text`. Spans do not overlap. `mode` records the semantic math/text
/// mode, independently of formatting whitespace policy. `role` identifies the
/// syntactic role of the emitted fragment, `node_path` always resolves to the
/// emitting AST node via [`crate::document::Document::node_at`], and `slot`
/// identifies the parent-owned [`NodeSlot`] when the fragment belongs to a
/// specific slot on `node_path` (or `None` when emitted directly by the node
/// itself).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SerializationFragment {
    /// Fragment text, exactly the slice `latex[span]`.
    pub text: String,
    /// UTF-8 byte range into [`FragmentedLatex::latex`]; spans do not overlap.
    pub span: Range<usize>,
    /// Semantic category of the fragment.
    pub kind: FragmentKind,
    /// Syntactic role of the fragment within the emitting AST construct.
    pub role: FragmentRole,
    /// Root-relative path of the emitting AST node, always valid for `Document::node_at`.
    pub node_path: String,
    /// Immediate slot on `node_path` that this fragment belongs to, or `None` for node-owned fragments.
    pub slot: Option<NodeSlot>,
    /// Semantic math/text mode, independent of spacing policy.
    pub mode: ContentMode,
}

/// Stable semantic categories for serialization fragments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FragmentKind {
    /// A control sequence such as `\frac` or `\,`, including the leading backslash.
    ControlSequence,
    /// A single character atom, including script markers such as `_` and `^`.
    Character,
    /// A structural delimiter such as `{`, `}`, `[`, or `]`.
    Delimiter,
    /// A verbatim text-mode chunk that the serializer does not split or respace.
    Text,
    /// A source fragment emitted without further classification (dimension, environment name, ...).
    Raw,
    /// A recovered error snippet. Empty snippets emit no fragment.
    Error,
}

/// Syntactic roles for serialization fragments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FragmentRole {
    /// Construct head control sequence (`\frac`, `\bf`, `\over`, `\begin`, `\end`).
    ///
    /// An environment node emits two `Head` fragments (`\begin` and `\end`), each
    /// followed by its own `Open` / `Name` / `Close` group (`slot: None`),
    /// whereas `\left` and `\right` emit `Open` and `Close`.
    Head,
    /// Opening boundary of any paired construct (`{`, `$`, `\left`, `[`, paired/delimited/protective/script/infix opener).
    ///
    /// Protective braces share the same `(node_path, slot)` as the slot's outer
    /// delimiters (for example, `\sqrt[{a[b]}]{x}` emits both `[` and `{` as
    /// `Open` on `arg.0`), so consumers pairing delimiters by `(node_path, slot)`
    /// should use a stack.
    Open,
    /// Closing boundary paired with `Open` (`}`, `$`, `\right`, `]`, paired/delimited/until/protective/script/infix closer).
    ///
    /// Protective braces share the same `(node_path, slot)` as the slot's outer
    /// delimiters, so consumers pairing delimiters by `(node_path, slot)` should
    /// use a stack.
    Close,
    /// Environment name text inside `\begin{...}` or `\end{...}`.
    Name,
    /// Script operator (`_` or `^`).
    Operator,
    /// Delimiter value after `\left`/`\right` or in a delimiter argument slot (including `.`).
    Delimiter,
    /// Scalar argument value (dimension, column, keyval, csname, integer, or star `*`).
    Value,
    /// Leaf node itself (`Char`, `Text`, `Prime`, `ActiveSpace`, `AlignmentTab`, `Error`).
    Leaf,
}

impl FragmentRole {
    /// Stable snake_case identifier used by language bindings and JSON output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Open => "open",
            Self::Close => "close",
            Self::Name => "name",
            Self::Operator => "operator",
            Self::Delimiter => "delimiter",
            Self::Value => "value",
            Self::Leaf => "leaf",
        }
    }
}

pub(super) trait Recorder {
    type Output;
    const ENABLED: bool;

    fn path_checkpoint(&self) -> usize;
    fn push_path_segment(&mut self, segment: &str);
    fn push_path_indexed(&mut self, prefix: &str, index: usize, suffix: &str);
    fn restore_path(&mut self, checkpoint: usize);

    fn record(
        &mut self,
        output: &str,
        span: Range<usize>,
        kind: FragmentKind,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        mode: ContentMode,
    );

    fn finish(self, latex: String) -> Self::Output;
}

#[derive(Default)]
pub(super) struct NoopRecorder;

impl Recorder for NoopRecorder {
    type Output = String;
    const ENABLED: bool = false;

    #[inline(always)]
    fn path_checkpoint(&self) -> usize {
        0
    }

    #[inline(always)]
    fn push_path_segment(&mut self, _segment: &str) {}

    #[inline(always)]
    fn push_path_indexed(&mut self, _prefix: &str, _index: usize, _suffix: &str) {}

    #[inline(always)]
    fn restore_path(&mut self, _checkpoint: usize) {}

    #[inline]
    fn record(
        &mut self,
        _output: &str,
        _span: Range<usize>,
        _kind: FragmentKind,
        _role: FragmentRole,
        _slot: Option<NodeSlot>,
        _mode: ContentMode,
    ) {
    }

    fn finish(self, latex: String) -> Self::Output {
        latex
    }
}

pub(super) struct FragmentRecorder {
    fragments: Vec<SerializationFragment>,
    path: String,
}

impl FragmentRecorder {
    pub(super) fn with_capacity(capacity: usize) -> Self {
        let mut path = String::with_capacity(64);
        path.push_str("root");
        Self {
            fragments: Vec::with_capacity(capacity),
            path,
        }
    }
}

impl Recorder for FragmentRecorder {
    type Output = FragmentedLatex;
    const ENABLED: bool = true;

    #[inline]
    fn path_checkpoint(&self) -> usize {
        self.path.len()
    }

    #[inline]
    fn push_path_segment(&mut self, segment: &str) {
        self.path.push('.');
        self.path.push_str(segment);
    }

    #[inline]
    fn push_path_indexed(&mut self, prefix: &str, index: usize, suffix: &str) {
        use std::fmt::Write as _;
        let _ = write!(self.path, ".{prefix}.{index}{suffix}");
    }

    #[inline]
    fn restore_path(&mut self, checkpoint: usize) {
        self.path.truncate(checkpoint);
    }

    fn record(
        &mut self,
        output: &str,
        span: Range<usize>,
        kind: FragmentKind,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        mode: ContentMode,
    ) {
        self.fragments.push(SerializationFragment {
            text: output[span.clone()].to_string(),
            span,
            kind,
            role,
            node_path: self.path.clone(),
            slot,
            mode,
        });
    }

    fn finish(self, latex: String) -> Self::Output {
        FragmentedLatex {
            latex,
            fragments: self.fragments,
        }
    }
}
