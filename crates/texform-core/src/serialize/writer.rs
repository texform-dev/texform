use crate::ast::ContentMode;
use crate::document::NodeSlot;

use super::fragments::{FragmentKind, FragmentRole, Recorder};
use super::options::StyleSettings;

/// Private atom classification used solely by [`AtomWriter`] to decide
/// inter-atom boundaries. This does not appear in the AST; the serializer
/// assigns a kind to each piece of text it emits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AtomKind {
    /// `\frac`, `\alpha`, `\\`, `\,` — any control sequence body
    ControlSequence,
    /// Verbatim text-mode chunk (never split or spaced internally)
    TextChunk,
    /// Single math-mode character atom
    MathChar,
    /// ASCII digit in math mode
    MathDigit,
    /// Prime shorthand mark(s)
    Prime,
    /// `{`, `}`, `[`, `]` — structural delimiters
    Brace,
    /// Delimiter token after `\left` / `\right` or in argument pairs
    DelimiterToken,
    /// `_` or `^`
    ScriptMark,
    /// `$` for inline math boundaries
    Dollar,
    /// `~` (active character space)
    ActiveChar,
    /// Raw fragment (dimension, column spec, environment name, etc.) that must
    /// not be token-spaced
    RawFragment,
    /// Dimension written without braces. It ends in a unit or a length control
    /// word, and either would absorb a following letter.
    BareDimension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum BoundaryPolicy {
    #[default]
    Auto,
    SuppressOptionalSpace,
}

#[derive(Clone, Copy)]
pub(super) struct EmissionModes {
    pub(super) spacing: ContentMode,
    pub(super) semantic: ContentMode,
}

impl EmissionModes {
    pub(super) fn same(mode: ContentMode) -> Self {
        Self {
            spacing: mode,
            semantic: mode,
        }
    }

    pub(super) fn new(spacing: ContentMode, semantic: ContentMode) -> Self {
        Self { spacing, semantic }
    }
}

/// Accumulates output text and decides where to insert inter-atom spaces.
///
/// Most boundary rules live in the atom writer's central decision function,
/// making them testable in isolation without constructing a full AST. A few
/// helpers append a space directly; the control-word check reads that byte
/// back in constant time instead of trusting the previous atom kind alone.
/// The writer tracks only the *previous* atom kind — no look-ahead — so the
/// serializer must emit atoms in final output order. Empty emissions leave
/// that kind in place.
pub(super) struct AtomWriter<R> {
    output: String,
    previous: Option<AtomKind>,
    unbraced_script: bool,
    recorder: R,
}

impl<R: Recorder> AtomWriter<R> {
    #[cfg(test)]
    #[inline(always)]
    pub(super) fn new(recorder: R) -> Self {
        Self::with_capacity(recorder, 0)
    }

    #[inline(always)]
    pub(super) fn with_capacity(recorder: R, capacity: usize) -> Self {
        Self {
            output: String::with_capacity(capacity),
            previous: None,
            unbraced_script: false,
            recorder,
        }
    }

    #[inline(always)]
    pub(super) fn push_padding_space(&mut self) {
        self.output.push(' ');
    }

    #[inline(always)]
    pub(super) fn mark_unbraced_script(&mut self) {
        self.unbraced_script = true;
    }

    #[inline(always)]
    pub(super) fn recorder(&self) -> &R {
        &self.recorder
    }

    #[inline(always)]
    pub(super) fn recorder_mut(&mut self) -> &mut R {
        &mut self.recorder
    }

    #[inline(always)]
    pub(super) fn emit_control_seq(
        &mut self,
        mode: ContentMode,
        name: &str,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        options: &StyleSettings,
    ) {
        self.emit_backslash_prefixed(
            EmissionModes::same(mode),
            AtomKind::ControlSequence,
            FragmentKind::ControlSequence,
            role,
            slot,
            name,
            BoundaryPolicy::Auto,
            options,
        );
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(super) fn emit_backslash_prefixed(
        &mut self,
        modes: EmissionModes,
        spacing_kind: AtomKind,
        public_kind: FragmentKind,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        suffix: &str,
        boundary: BoundaryPolicy,
        options: &StyleSettings,
    ) {
        let need_space =
            self.should_insert_space(modes.spacing, spacing_kind, b'\\', boundary, options);
        self.unbraced_script = false;
        self.output.reserve(suffix.len() + 2);
        if need_space {
            self.output.push(' ');
        }
        let start = self.output.len();
        self.output.push('\\');
        self.output.push_str(suffix);
        let end = self.output.len();
        if R::ENABLED && start != end {
            self.recorder.record(
                &self.output,
                start..end,
                public_kind,
                role,
                slot,
                modes.semantic,
            );
        }
        self.previous = Some(spacing_kind);
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(super) fn emit(
        &mut self,
        mode: ContentMode,
        kind: AtomKind,
        public_kind: FragmentKind,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        text: &str,
        options: &StyleSettings,
    ) {
        self.emit_with_boundary(
            mode,
            kind,
            public_kind,
            role,
            slot,
            text,
            BoundaryPolicy::Auto,
            options,
        );
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(super) fn emit_with_boundary(
        &mut self,
        mode: ContentMode,
        spacing_kind: AtomKind,
        public_kind: FragmentKind,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        text: &str,
        boundary: BoundaryPolicy,
        options: &StyleSettings,
    ) {
        self.emit_with_semantic_mode(
            EmissionModes::same(mode),
            spacing_kind,
            public_kind,
            role,
            slot,
            text,
            boundary,
            options,
        );
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(super) fn emit_with_semantic_mode(
        &mut self,
        modes: EmissionModes,
        spacing_kind: AtomKind,
        public_kind: FragmentKind,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        text: &str,
        boundary: BoundaryPolicy,
        options: &StyleSettings,
    ) {
        // Empty text is not a token. Updating `previous` here would drop an
        // open control word before the next real emission.
        if text.is_empty() {
            return;
        }
        if self.should_insert_space(
            modes.spacing,
            spacing_kind,
            text.as_bytes()[0],
            boundary,
            options,
        ) {
            self.output.push(' ');
        }
        self.unbraced_script = false;
        let start = self.output.len();
        self.output.push_str(text);
        let end = self.output.len();
        if R::ENABLED && start != end {
            self.recorder.record(
                &self.output,
                start..end,
                public_kind,
                role,
                slot,
                modes.semantic,
            );
        }
        self.previous = Some(spacing_kind);
    }

    #[inline(always)]
    pub(super) fn emit_attached(
        &mut self,
        mode: ContentMode,
        kind: AtomKind,
        public_kind: FragmentKind,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        text: &str,
    ) {
        // Same empty-emission rule as `emit`: attached text that adds no bytes
        // must not replace the atom identity later checks still rely on.
        if text.is_empty() {
            return;
        }
        self.unbraced_script = false;
        let start = self.output.len();
        self.output.push_str(text);
        let end = self.output.len();
        if R::ENABLED && start != end {
            self.recorder
                .record(&self.output, start..end, public_kind, role, slot, mode);
        }
        self.previous = Some(kind);
    }

    /// Append `*` directly — star must glue to the preceding control sequence
    /// without any boundary space (`\operatorname*`, not `\operatorname *`).
    ///
    /// Restoring `previous` keeps the current command-to-structure formatting.
    /// The lexical check still sees the trailing `*`, so the control word is
    /// already closed and a following letter is not given a terminator space.
    pub(super) fn emit_star_suffix(&mut self, mode: ContentMode, slot: Option<NodeSlot>) {
        let previous = self.previous;
        self.emit_attached(
            mode,
            AtomKind::MathChar,
            FragmentKind::Character,
            FragmentRole::Value,
            slot,
            "*",
        );
        self.previous = previous;
    }

    /// Central boundary-decision function.
    ///
    /// Returns `true` when a space should be inserted between the previous atom
    /// and the upcoming `next` atom. Rules are checked top-down; the first
    /// matching branch wins.
    ///
    /// The first rules are lexical separators. They are not optional math
    /// spacing: compact options and [`BoundaryPolicy::SuppressOptionalSpace`]
    /// cannot cancel them.
    ///
    /// - An unterminated control word followed by an ASCII letter needs a
    ///   space. Text mode has no later rule that could add it. A letter at the
    ///   end of ordinary text is not a command name, and a control symbol such
    ///   as `\,` is already terminated.
    /// - In math mode, a control sequence followed by a sibling `[` or `*`
    ///   keeps a space. See [`Self::needs_sibling_argument_separator`].
    #[inline(always)]
    fn should_insert_space(
        &self,
        mode: ContentMode,
        next: AtomKind,
        first_byte: u8,
        boundary: BoundaryPolicy,
        options: &StyleSettings,
    ) -> bool {
        let Some(prev) = self.previous else {
            return false;
        };

        if self.needs_control_word_separator(first_byte)
            || self.needs_sibling_argument_separator(mode, next, first_byte)
        {
            return true;
        }

        if !options.optional_space {
            return self.unbraced_script
                && matches!(mode, ContentMode::Math)
                && first_byte.is_ascii_alphanumeric();
        }

        if matches!(boundary, BoundaryPolicy::SuppressOptionalSpace) {
            return false;
        }

        // Text mode never injects extra spaces.
        if matches!(mode, ContentMode::Text) {
            return false;
        }

        // Math mode separates every atom pair except digit runs and `$`
        // delimiters, which bind tightly to their content (`$x$`). Prime marks
        // are emitted attached to their script base, so only the atom after a
        // prime run reaches this decision.
        match (prev, next) {
            (AtomKind::MathDigit, AtomKind::MathDigit) => false,
            (AtomKind::ControlSequence | AtomKind::Prime, _) => true,
            (AtomKind::Dollar, _) | (_, AtomKind::Dollar) => false,
            _ => true,
        }
    }

    /// `true` when `first_byte` would extend an unterminated ASCII control word
    /// or the unit of a bare dimension.
    ///
    /// The lexer treats `\` plus consecutive ASCII letters as one control word
    /// and `\` plus a single other character as a finished control symbol.
    /// Reading one trailing byte is enough: `*`, whitespace, `)`, digits, and
    /// any other non-letter mean the name is already closed. Direct space
    /// appends (empty-group padding) show up here
    /// without a second scan of the output.
    #[inline]
    fn needs_control_word_separator(&self, first_byte: u8) -> bool {
        first_byte.is_ascii_alphabetic() && self.ends_unterminated_control_word()
    }

    /// A control-sequence atom always starts with `\`, so its last byte
    /// decides, as it does for a bare dimension. Delimiter tokens (`\langle`
    /// after `\left`) and raw fragments (error snippets such as `\frac`) may
    /// also end in a control word, but they may equally be a plain character or
    /// ordinary letters (`(`, a dimension, an environment name). For those, scan
    /// the trailing letter run and require an odd backslash run before it:
    /// `\\b` is the control symbol `\\` followed by a letter, not a control
    /// word.
    #[inline]
    fn ends_unterminated_control_word(&self) -> bool {
        let bytes = self.output.as_bytes();
        match self.previous {
            Some(AtomKind::ControlSequence | AtomKind::BareDimension) => {
                bytes.last().is_some_and(u8::is_ascii_alphabetic)
            }
            Some(AtomKind::DelimiterToken | AtomKind::RawFragment) => {
                let name_start = bytes
                    .iter()
                    .rposition(|byte| !byte.is_ascii_alphabetic())
                    .map_or(0, |index| index + 1);
                let backslashes = bytes[..name_start]
                    .iter()
                    .rev()
                    .take_while(|&&byte| byte == b'\\')
                    .count();
                name_start < bytes.len() && backslashes % 2 == 1
            }
            _ => false,
        }
    }

    /// `true` when a sibling `[` or `*` would be read as an argument of the
    /// preceding control sequence.
    ///
    /// Argspecs such as `\\`'s `!s !o` refuse to skip spaces before the
    /// optional star and bracket, so the parser keeps `\\ [6pt]` (row
    /// content) and `\\ *` as siblings. Gluing them would reparse as a row
    /// spacing argument or a starred form. The serializer has no knowledge
    /// base, so it keeps the space after every control sequence, including
    /// unknown ones and `\\*` (the star suffix restores the control-sequence
    /// identity). Argument-owned openers are emitted as [`AtomKind::Brace`] or
    /// [`AtomKind::DelimiterToken`] (`\sqrt[3]`, `\big[`), and a star argument
    /// is attached without a boundary decision, so they stay unaffected.
    ///
    /// Text mode is exempt: math mode drops the source space from the tree,
    /// while text content keeps it in the following text chunk (`\\ [x]`).
    #[inline]
    fn needs_sibling_argument_separator(
        &self,
        mode: ContentMode,
        next: AtomKind,
        first_byte: u8,
    ) -> bool {
        matches!(mode, ContentMode::Math)
            && matches!(self.previous, Some(AtomKind::ControlSequence))
            && !matches!(next, AtomKind::Brace | AtomKind::DelimiterToken)
            && matches!(first_byte, b'[' | b'*')
    }

    /// Fast path for emitting a single unescaped ASCII byte atom.
    #[inline(always)]
    pub(super) fn emit_ascii_byte(
        &mut self,
        mode: ContentMode,
        kind: AtomKind,
        byte: u8,
        options: &StyleSettings,
    ) {
        debug_assert!(byte.is_ascii());
        let need_space = self.should_insert_space(mode, kind, byte, BoundaryPolicy::Auto, options);
        self.unbraced_script = false;
        if need_space {
            self.output.push(' ');
        }
        let start = self.output.len();
        self.output.push(byte as char);
        let end = self.output.len();
        if R::ENABLED {
            self.recorder.record(
                &self.output,
                start..end,
                FragmentKind::Character,
                FragmentRole::Leaf,
                None,
                mode,
            );
        }
        self.previous = Some(kind);
    }

    pub(super) fn finish(self) -> R::Output {
        self.recorder.finish(self.output)
    }
}
