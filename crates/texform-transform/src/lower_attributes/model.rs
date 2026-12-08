//! Public diagnostic/attribute types and per-container attribute state.

use std::collections::HashMap;

use crate::ast::ContentMode;

// ---------------------------------------------------------------------------
// Public diagnostic surface
// ---------------------------------------------------------------------------

/// Statistics accumulated across every LowerAttributes invocation in one
/// transform run.
///
/// Counters aggregate all invocations across the scheduling rounds. Every
/// rebuilt source wrapper or declarative counts as consumed and its canonical
/// form as emitted, so an unchanged `\mathbf{x}` counts once in each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LowerAttributesReport {
    /// Per-attribute counters for consumed inputs and emitted canonical forms.
    pub attributes: HashMap<AttributeSet, AttributeStat>,
    /// Trailing changepoints whose segment ended up empty (e.g. `{x \bf}` or
    /// `\sqrt{\bf}`).
    pub eliminated_empty_segments: usize,
}

/// Per-attribute breakdown of forms consumed, found redundant, and emitted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttributeStat {
    /// Declarative and prefix forms removed from the AST.
    pub consumed: AttributeFormCounts,
    /// Consumed forms whose attribute effect did not produce emitted output.
    ///
    /// For prefixes this includes both already-active outer prefixes and
    /// prefixes whose body overrides or otherwise carries the effect.
    pub redundant: AttributeFormCounts,
    /// Canonical declarative and prefix forms emitted for the attribute.
    pub emitted: AttributeFormCounts,
}

/// Declarative/prefix split for a single attribute statistic bucket.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttributeFormCounts {
    /// Count for declarative-scope forms (e.g. `\bf`).
    pub declaratives: usize,
    /// Count for prefix-wrapper forms (e.g. `\mathbf{...}`).
    pub prefixes: usize,
}

/// One of the attribute axes recognised by the phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attr {
    /// Math-mode font family (e.g. `\mathbf`, `\mathbb`).
    MathFont,
    /// Math-mode size (e.g. `\large`, `\scriptsize`).
    MathSize,
    /// Math-mode style (e.g. `\displaystyle`, `\scriptstyle`).
    MathStyle,
    /// Text-mode font family (roman, sans-serif, typewriter, ...).
    TextFamily,
    /// Text-mode weight (medium or bold).
    TextSeries,
    /// Text-mode shape (upright, italic, slanted, small caps).
    TextShape,
    /// Text-mode size (e.g. `\large` in text mode).
    TextSize,
}

impl Attr {
    pub(super) const fn mode(self) -> ContentMode {
        match self {
            Attr::MathFont | Attr::MathSize | Attr::MathStyle => ContentMode::Math,
            Attr::TextFamily | Attr::TextSeries | Attr::TextShape | Attr::TextSize => {
                ContentMode::Text
            }
        }
    }
}

/// Canonical value carried by an attribute slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttrValue {
    /// Math font family identifier, for the `MathFont` axis.
    MathFont(MathFontValue),
    /// Scaled size factor, shared by the `MathSize` and `TextSize` axes.
    Size(SizeValue),
    /// Math style (cramped/display flags and nesting level), for `MathStyle`.
    Style(StyleValue),
    /// Text font family, for the `TextFamily` axis.
    TextFamily(TextFamily),
    /// Text weight, for the `TextSeries` axis.
    TextSeries(TextSeries),
    /// Text shape, for the `TextShape` axis.
    TextShape(TextShape),
}

/// Math font family name carried by the `MathFont` attribute axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MathFontValue(pub &'static str);

/// Stable scaled-integer representation of a size factor (value × 100 rounded).
/// Avoids using a bare `f64` as a `Eq + Hash` key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SizeValue(pub i32);

/// Canonical math style: which `\...style` command and its rendering effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StyleValue {
    /// Style letter (`D`, `T`, `S`, `SS`) identifying the canonical command.
    pub letter: &'static str,
    /// Whether the style renders in display layout.
    pub display: bool,
    /// Script nesting level (0 = display/text, increasing when cramped).
    pub level: u8,
}

/// Canonical text font family for the `TextFamily` axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextFamily {
    /// Roman / serif (`\textrm`).
    Roman,
    /// Sans-serif (`\textsf`).
    SansSerif,
    /// Monospace / typewriter (`\texttt`).
    Typewriter,
    /// Calligraphic.
    Calligraphic,
    /// Italic family.
    Italic,
    /// Oldstyle figures.
    Oldstyle,
}

/// Canonical text weight for the `TextSeries` axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextSeries {
    /// Normal weight (`\textmd`).
    Medium,
    /// Bold weight (`\textbf`).
    Bold,
}

/// Canonical text shape for the `TextShape` axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextShape {
    /// Upright (`\textup`).
    Upright,
    /// Italic (`\textit`).
    Italic,
    /// Slanted (`\textsl`).
    Slanted,
    /// Small caps (`\textsc`).
    SmallCaps,
}

/// One canonical attribute axis paired with its value (e.g. `MathFont` =
/// `mathbf`); the key used to bucket [`AttributeStat`] entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttributeSet {
    attr: Attr,
    value: AttrValue,
}

impl AttributeSet {
    pub const fn new(attr: Attr, value: AttrValue) -> Self {
        Self { attr, value }
    }

    pub const fn attr(self) -> Attr {
        self.attr
    }

    pub const fn value(self) -> AttrValue {
        self.value
    }
}

impl LowerAttributesReport {
    fn stat_mut(&mut self, set: AttributeSet) -> &mut AttributeStat {
        self.attributes.entry(set).or_default()
    }

    pub(super) fn record_consumed_declarative(&mut self, set: AttributeSet) {
        self.stat_mut(set).consumed.declaratives += 1;
    }

    pub(super) fn record_consumed_prefix(&mut self, set: AttributeSet) {
        self.stat_mut(set).consumed.prefixes += 1;
    }

    pub(super) fn record_redundant_declarative(&mut self, set: AttributeSet) {
        self.stat_mut(set).redundant.declaratives += 1;
    }

    pub(super) fn record_redundant_prefix(&mut self, set: AttributeSet) {
        self.stat_mut(set).redundant.prefixes += 1;
    }

    pub(super) fn record_emitted_declarative(&mut self, set: AttributeSet) {
        self.stat_mut(set).emitted.declaratives += 1;
    }

    pub(super) fn record_emitted_prefix(&mut self, set: AttributeSet) {
        self.stat_mut(set).emitted.prefixes += 1;
    }
}

// ---------------------------------------------------------------------------
// Per-container attribute snapshot
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AttributeState {
    pub(super) math_font: Option<AttrValue>,
    pub(super) math_size: Option<AttrValue>,
    pub(super) math_style: Option<AttrValue>,
    pub(super) text_family: Option<AttrValue>,
    pub(super) text_series: Option<AttrValue>,
    pub(super) text_shape: Option<AttrValue>,
    pub(super) text_size: Option<AttrValue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AxisList {
    axes: [Attr; 4],
    len: usize,
}

impl AxisList {
    const fn new() -> Self {
        Self {
            axes: [Attr::MathFont; 4],
            len: 0,
        }
    }

    fn push(&mut self, attr: Attr) {
        self.axes[self.len] = attr;
        self.len += 1;
    }

    #[cfg(test)]
    fn as_slice(&self) -> &[Attr] {
        &self.axes[..self.len]
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl AttributeState {
    pub(super) fn get(self, attr: Attr) -> Option<AttrValue> {
        match attr {
            Attr::MathFont => self.math_font,
            Attr::MathSize => self.math_size,
            Attr::MathStyle => self.math_style,
            Attr::TextFamily => self.text_family,
            Attr::TextSeries => self.text_series,
            Attr::TextShape => self.text_shape,
            Attr::TextSize => self.text_size,
        }
    }

    /// Sets the selected slot. Returns true when the previous value differed,
    /// which means the call should be recorded as a changepoint by the caller.
    pub(super) fn set(&mut self, set: AttributeSet) -> bool {
        let slot = self.slot_mut(set.attr);
        if *slot == Some(set.value) {
            return false;
        }
        *slot = Some(set.value);
        true
    }

    pub(super) fn diff_axes(self, inherited: Self, mode: ContentMode) -> AxisList {
        let mut list = AxisList::new();
        for &attr in Self::axis_order(mode) {
            if self.get(attr) != inherited.get(attr) {
                list.push(attr);
            }
        }
        list
    }

    /// The values on `attrs` that `self` sets and `established` lacks.
    pub(super) fn missing_from<'a>(
        self,
        established: Self,
        attrs: impl IntoIterator<Item = &'a Attr>,
    ) -> impl Iterator<Item = AttributeSet> {
        attrs.into_iter().filter_map(move |&attr| {
            let value = self.get(attr)?;
            (established.get(attr) != Some(value)).then_some(AttributeSet::new(attr, value))
        })
    }

    pub(super) fn with_mode_reset(mut self, mode: ContentMode) -> Self {
        for &attr in Self::axis_order(mode) {
            *self.slot_mut(attr) = None;
        }
        self
    }

    fn slot_mut(&mut self, attr: Attr) -> &mut Option<AttrValue> {
        match attr {
            Attr::MathFont => &mut self.math_font,
            Attr::MathSize => &mut self.math_size,
            Attr::MathStyle => &mut self.math_style,
            Attr::TextFamily => &mut self.text_family,
            Attr::TextSeries => &mut self.text_series,
            Attr::TextShape => &mut self.text_shape,
            Attr::TextSize => &mut self.text_size,
        }
    }

    pub(super) fn axis_order(mode: ContentMode) -> &'static [Attr] {
        match mode {
            ContentMode::Math => &[Attr::MathFont, Attr::MathSize, Attr::MathStyle],
            ContentMode::Text => &[
                Attr::TextShape,
                Attr::TextSeries,
                Attr::TextFamily,
                Attr::TextSize,
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Attr, AttrValue, AttributeSet, AttributeState, MathFontValue, SizeValue, StyleValue,
        TextFamily, TextSeries, TextShape,
    };
    use crate::ast::ContentMode;

    #[test]
    fn attribute_state_set_returns_false_on_repeat() {
        let mut state = AttributeState::default();
        let bold = AttributeSet::new(
            Attr::MathFont,
            AttrValue::MathFont(MathFontValue("VARIANT.BOLD")),
        );

        assert!(state.set(bold));
        assert!(!state.set(bold));
        assert_eq!(state.get(Attr::MathFont), Some(bold.value()));
    }

    #[test]
    fn attribute_state_diff_axes_uses_mode_specific_order() {
        let inherited = AttributeState::default();
        let mut state = AttributeState::default();
        state.set(AttributeSet::new(
            Attr::MathStyle,
            AttrValue::Style(StyleValue {
                letter: "D",
                display: true,
                level: 0,
            }),
        ));
        state.set(AttributeSet::new(
            Attr::MathFont,
            AttrValue::MathFont(MathFontValue("VARIANT.BOLD")),
        ));
        state.set(AttributeSet::new(
            Attr::TextFamily,
            AttrValue::TextFamily(TextFamily::Roman),
        ));
        state.set(AttributeSet::new(
            Attr::TextShape,
            AttrValue::TextShape(TextShape::Italic),
        ));
        state.set(AttributeSet::new(
            Attr::TextSeries,
            AttrValue::TextSeries(TextSeries::Bold),
        ));

        assert_eq!(
            state.diff_axes(inherited, ContentMode::Math).as_slice(),
            &[Attr::MathFont, Attr::MathStyle]
        );
        assert_eq!(
            state.diff_axes(inherited, ContentMode::Text).as_slice(),
            &[Attr::TextShape, Attr::TextSeries, Attr::TextFamily]
        );
    }

    #[test]
    fn attribute_state_mode_reset_preserves_other_mode() {
        let mut state = AttributeState::default();
        state.set(AttributeSet::new(
            Attr::MathSize,
            AttrValue::Size(SizeValue(120)),
        ));
        state.set(AttributeSet::new(
            Attr::TextSize,
            AttrValue::Size(SizeValue(85)),
        ));
        state.set(AttributeSet::new(
            Attr::TextShape,
            AttrValue::TextShape(TextShape::Italic),
        ));

        let math_reset = state.with_mode_reset(ContentMode::Math);
        assert_eq!(math_reset.get(Attr::MathSize), None);
        assert_eq!(
            math_reset.get(Attr::TextSize),
            Some(AttrValue::Size(SizeValue(85)))
        );
        assert_eq!(
            math_reset.get(Attr::TextShape),
            Some(AttrValue::TextShape(TextShape::Italic))
        );

        let text_reset = state.with_mode_reset(ContentMode::Text);
        assert_eq!(
            text_reset.get(Attr::MathSize),
            Some(AttrValue::Size(SizeValue(120)))
        );
        assert_eq!(text_reset.get(Attr::TextSize), None);
        assert_eq!(text_reset.get(Attr::TextShape), None);
    }
}
