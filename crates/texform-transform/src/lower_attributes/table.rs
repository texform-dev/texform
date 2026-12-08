//! Static attribute-command table, runtime lookup indices, and node constructors.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;

use super::helpers::mandatory_content_arg;
use super::model::{
    Attr, AttrValue, AttributeSet, MathFontValue, SizeValue, StyleValue, TextFamily, TextSeries,
    TextShape,
};
use crate::ast::{Ast, ContentMode, Node, NodeId, NodeName};
use crate::helpers::SymbolIndex;
use crate::rewrite::helpers::mandatory_content_slot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandRef {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) package: &'static str,
    pub(super) name: &'static str,
}

impl CommandRef {
    const fn new(package: &'static str, name: &'static str) -> Self {
        Self { package, name }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AttributeEntry {
    pub(super) set: AttributeSet,
    pub(super) declarative: CommandRef,
    pub(super) prefix: Option<CommandRef>,
}

impl AttributeEntry {
    pub(super) const fn mode(&self) -> ContentMode {
        self.set.attr().mode()
    }

    const fn math_font(
        value: &'static str,
        declarative: CommandRef,
        prefix: Option<CommandRef>,
    ) -> Self {
        Self {
            set: AttributeSet::new(Attr::MathFont, AttrValue::MathFont(MathFontValue(value))),
            declarative,
            prefix,
        }
    }

    const fn math_size(value: i32, declarative: CommandRef) -> Self {
        Self {
            set: AttributeSet::new(Attr::MathSize, AttrValue::Size(SizeValue(value))),
            declarative,
            prefix: None,
        }
    }

    const fn math_style(
        letter: &'static str,
        display: bool,
        level: u8,
        declarative: CommandRef,
    ) -> Self {
        Self {
            set: AttributeSet::new(
                Attr::MathStyle,
                AttrValue::Style(StyleValue {
                    letter,
                    display,
                    level,
                }),
            ),
            declarative,
            prefix: None,
        }
    }

    const fn text_family(
        value: TextFamily,
        declarative: CommandRef,
        prefix: Option<CommandRef>,
    ) -> Self {
        Self {
            set: AttributeSet::new(Attr::TextFamily, AttrValue::TextFamily(value)),
            declarative,
            prefix,
        }
    }

    const fn text_series(
        value: TextSeries,
        declarative: CommandRef,
        prefix: Option<CommandRef>,
    ) -> Self {
        Self {
            set: AttributeSet::new(Attr::TextSeries, AttrValue::TextSeries(value)),
            declarative,
            prefix,
        }
    }

    const fn text_shape(
        value: TextShape,
        declarative: CommandRef,
        prefix: Option<CommandRef>,
    ) -> Self {
        Self {
            set: AttributeSet::new(Attr::TextShape, AttrValue::TextShape(value)),
            declarative,
            prefix,
        }
    }

    const fn text_size(value: i32, declarative: CommandRef) -> Self {
        Self {
            set: AttributeSet::new(Attr::TextSize, AttrValue::Size(SizeValue(value))),
            declarative,
            prefix: None,
        }
    }
}

const ATTRIBUTES: &[AttributeEntry] = &[
    // Math font
    AttributeEntry::math_font(
        "VARIANT.BOLD",
        CommandRef::new("base", "bf"),
        Some(CommandRef::new("base", "mathbf")),
    ),
    AttributeEntry::math_font(
        "VARIANT.CALLIGRAPHIC",
        CommandRef::new("base", "cal"),
        Some(CommandRef::new("base", "mathcal")),
    ),
    AttributeEntry::math_font(
        "VARIANT.MATHITALIC",
        CommandRef::new("base", "it"),
        Some(CommandRef::new("base", "mathit")),
    ),
    AttributeEntry::math_font(
        "VARIANT.ITALIC",
        CommandRef::new("base", "mit"),
        Some(CommandRef::new("base", "symit")),
    ),
    AttributeEntry::math_font("-tex-oldstyle", CommandRef::new("base", "oldstyle"), None),
    AttributeEntry::math_font(
        "VARIANT.NORMAL",
        CommandRef::new("base", "rm"),
        Some(CommandRef::new("base", "mathrm")),
    ),
    AttributeEntry::math_font(
        "VARIANT.SANSSERIF",
        CommandRef::new("base", "sf"),
        Some(CommandRef::new("base", "mathsf")),
    ),
    AttributeEntry::math_font(
        "VARIANT.MONOSPACE",
        CommandRef::new("base", "tt"),
        Some(CommandRef::new("base", "mathtt")),
    ),
    // Math size
    AttributeEntry::math_size(249, CommandRef::new("base", "Huge")),
    AttributeEntry::math_size(207, CommandRef::new("base", "huge")),
    AttributeEntry::math_size(173, CommandRef::new("base", "LARGE")),
    AttributeEntry::math_size(144, CommandRef::new("base", "Large")),
    AttributeEntry::math_size(120, CommandRef::new("base", "large")),
    AttributeEntry::math_size(100, CommandRef::new("base", "normalsize")),
    AttributeEntry::math_size(85, CommandRef::new("base", "small")),
    AttributeEntry::math_size(70, CommandRef::new("base", "scriptsize")),
    AttributeEntry::math_size(60, CommandRef::new("base", "Tiny")),
    AttributeEntry::math_size(50, CommandRef::new("base", "tiny")),
    // Math style
    AttributeEntry::math_style("D", true, 0, CommandRef::new("base", "displaystyle")),
    AttributeEntry::math_style("T", false, 0, CommandRef::new("base", "textstyle")),
    AttributeEntry::math_style("S", false, 1, CommandRef::new("base", "scriptstyle")),
    AttributeEntry::math_style("SS", false, 2, CommandRef::new("base", "scriptscriptstyle")),
    // Text family
    AttributeEntry::text_family(
        TextFamily::Roman,
        CommandRef::new("textmacros", "rm"),
        Some(CommandRef::new("textmacros", "textrm")),
    ),
    AttributeEntry::text_family(
        TextFamily::SansSerif,
        CommandRef::new("textmacros", "sf"),
        Some(CommandRef::new("textmacros", "textsf")),
    ),
    AttributeEntry::text_family(
        TextFamily::Typewriter,
        CommandRef::new("textmacros", "tt"),
        Some(CommandRef::new("textmacros", "texttt")),
    ),
    AttributeEntry::text_family(
        TextFamily::Calligraphic,
        CommandRef::new("textmacros", "cal"),
        None,
    ),
    AttributeEntry::text_family(
        TextFamily::Italic,
        CommandRef::new("textmacros", "mit"),
        None,
    ),
    AttributeEntry::text_family(
        TextFamily::Oldstyle,
        CommandRef::new("textmacros", "oldstyle"),
        None,
    ),
    // Text series
    AttributeEntry::text_series(
        TextSeries::Bold,
        CommandRef::new("textmacros", "bf"),
        Some(CommandRef::new("textmacros", "textbf")),
    ),
    // Text shape
    AttributeEntry::text_shape(
        TextShape::Italic,
        CommandRef::new("textmacros", "it"),
        Some(CommandRef::new("textmacros", "textit")),
    ),
    // Text size
    AttributeEntry::text_size(249, CommandRef::new("textmacros", "Huge")),
    AttributeEntry::text_size(207, CommandRef::new("textmacros", "huge")),
    AttributeEntry::text_size(173, CommandRef::new("textmacros", "LARGE")),
    AttributeEntry::text_size(144, CommandRef::new("textmacros", "Large")),
    AttributeEntry::text_size(120, CommandRef::new("textmacros", "large")),
    AttributeEntry::text_size(100, CommandRef::new("textmacros", "normalsize")),
    AttributeEntry::text_size(85, CommandRef::new("textmacros", "small")),
    AttributeEntry::text_size(70, CommandRef::new("textmacros", "scriptsize")),
    AttributeEntry::text_size(60, CommandRef::new("textmacros", "Tiny")),
    AttributeEntry::text_size(50, CommandRef::new("textmacros", "tiny")),
];

// ---------------------------------------------------------------------------
// Lookups
// ---------------------------------------------------------------------------

pub(super) struct ModeIndexedEntry<T: 'static> {
    math: Option<&'static T>,
    text: Option<&'static T>,
}

impl<T: 'static> Default for ModeIndexedEntry<T> {
    fn default() -> Self {
        Self {
            math: None,
            text: None,
        }
    }
}

impl<T: 'static> ModeIndexedEntry<T> {
    fn get(&self, mode: ContentMode) -> Option<&'static T> {
        match mode {
            ContentMode::Math => self.math,
            ContentMode::Text => self.text,
        }
    }

    fn set(&mut self, mode: ContentMode, entry: &'static T) {
        let slot = match mode {
            ContentMode::Math => &mut self.math,
            ContentMode::Text => &mut self.text,
        };
        debug_assert!(slot.is_none());
        *slot = Some(entry);
    }
}

pub(super) struct LookupTables {
    pub(super) declaratives: SymbolIndex<ModeIndexedEntry<AttributeEntry>>,
    pub(super) prefixes: SymbolIndex<ModeIndexedEntry<AttributeEntry>>,
    targets: FxHashMap<AttributeSet, &'static AttributeEntry>,
}

pub(super) fn lookup_tables() -> &'static LookupTables {
    static TABLES: OnceLock<LookupTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut declaratives: FxHashMap<&'static str, ModeIndexedEntry<AttributeEntry>> =
            FxHashMap::default();
        let mut prefixes: FxHashMap<&'static str, ModeIndexedEntry<AttributeEntry>> =
            FxHashMap::default();
        let mut targets: FxHashMap<AttributeSet, &'static AttributeEntry> = FxHashMap::default();

        for entry in ATTRIBUTES {
            let mode = entry.mode();
            declaratives
                .entry(entry.declarative.name)
                .or_default()
                .set(mode, entry);
            if let Some(prefix) = entry.prefix {
                prefixes.entry(prefix.name).or_default().set(mode, entry);
            }
            let prev = targets.insert(entry.set, entry);
            debug_assert!(prev.is_none());
        }

        LookupTables {
            declaratives: SymbolIndex::from_map(declaratives),
            prefixes: SymbolIndex::from_map(prefixes),
            targets,
        }
    })
}

pub(super) fn lookup_declarative_at(
    ast: &Ast,
    node_id: NodeId,
    mode: ContentMode,
) -> Option<&'static AttributeEntry> {
    let Node::Declarative { name, args } = ast.node(node_id) else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    lookup_declarative(mode, name)
}

/// Names of the math-mode declaratives this phase consumes, such as `Large`.
pub(crate) fn declarative_names() -> impl Iterator<Item = &'static str> {
    ATTRIBUTES
        .iter()
        .filter(|entry| entry.mode() == ContentMode::Math)
        .map(|entry| entry.declarative.name)
}

/// Names of the math-mode prefix wrappers this phase consumes, such as
/// `mathbf`.
pub(crate) fn prefix_names() -> impl Iterator<Item = &'static str> {
    ATTRIBUTES
        .iter()
        .filter(|entry| entry.mode() == ContentMode::Math)
        .filter_map(|entry| entry.prefix.map(|prefix| prefix.name))
}

#[inline]
pub(super) fn lookup_declarative(
    mode: ContentMode,
    name: &NodeName,
) -> Option<&'static AttributeEntry> {
    lookup_tables()
        .declaratives
        .get(name)
        .and_then(|slot| slot.get(mode))
}

#[inline]
pub(super) fn lookup_prefix_at(
    ast: &Ast,
    node_id: NodeId,
    mode: ContentMode,
) -> Option<&'static AttributeEntry> {
    let Node::Command { name, .. } = ast.node(node_id) else {
        return None;
    };
    lookup_tables()
        .prefixes
        .get(name)
        .and_then(|slot| slot.get(mode))
}

pub(super) fn lookup_prefix_for_content_mode(
    ast: &Ast,
    node_id: NodeId,
    parent_mode: ContentMode,
) -> Option<(&'static AttributeEntry, ContentMode)> {
    let (_, child_mode) = mandatory_content_arg(ast, node_id)?;
    if child_mode == parent_mode {
        return None;
    }
    lookup_prefix_at(ast, node_id, child_mode).map(|entry| (entry, child_mode))
}

pub(super) fn lookup_target(
    attr: Attr,
    value: AttrValue,
    mode: ContentMode,
) -> Option<&'static AttributeEntry> {
    lookup_tables()
        .targets
        .get(&AttributeSet::new(attr, value))
        .copied()
        .filter(|entry| entry.mode() == mode)
}

pub(super) fn new_declarative_node(ast: &mut Ast, command: CommandRef) -> NodeId {
    ast.new_node(Node::Declarative {
        name: command.name.into(),
        args: Vec::new(),
    })
}

pub(super) fn new_wrapper_node(
    ast: &mut Ast,
    command: CommandRef,
    body: NodeId,
    mode: ContentMode,
) -> NodeId {
    ast.new_node(Node::Command {
        name: command.name.into(),
        args: vec![mandatory_content_slot(body, mode)],
        known: true,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};

    use texform_knowledge::builtin;
    use texform_knowledge::specs::{
        AllowedMode, ArgForm, BuiltinCommandRecord, CommandKind, ContentMode, ValueKind,
    };

    use super::{ATTRIBUTES, CommandRef, lookup_tables};

    fn resolve_record(cmd: CommandRef) -> &'static BuiltinCommandRecord {
        let package = builtin::lookup_package(cmd.package).unwrap_or_else(|| {
            panic!(
                "lower attributes package `{}` is not in builtin specs",
                cmd.package
            )
        });
        package
            .commands
            .iter()
            .copied()
            .find(|record| record.name == cmd.name)
            .unwrap_or_else(|| {
                panic!(
                    "lower attributes command `{}:{}` is not in builtin specs",
                    cmd.package, cmd.name
                )
            })
    }

    fn require_single_mode(cmd: CommandRef, record: &BuiltinCommandRecord) -> ContentMode {
        match record.allowed_mode {
            AllowedMode::Math => ContentMode::Math,
            AllowedMode::Text => ContentMode::Text,
            AllowedMode::Both => {
                panic!(
                    "lower attributes command `{}:{}` must have one allowed mode",
                    cmd.package, cmd.name
                )
            }
        }
    }

    #[test]
    fn attributes_match_builtin_knowledge_base() {
        let mut seen_sets = HashSet::new();
        let mut seen_decl_pkg_name = BTreeSet::new();
        let mut seen_decl_mode_name = BTreeSet::new();
        let mut seen_prefix_mode_name = BTreeSet::new();

        for entry in ATTRIBUTES {
            assert!(
                seen_sets.insert(entry.set),
                "duplicate lower attributes entry for {:?}",
                entry.set
            );

            let mode = entry.mode();
            let decl = entry.declarative;
            let decl_record = resolve_record(decl);
            assert_eq!(
                decl_record.kind,
                CommandKind::Declarative,
                "lower attributes declarative `{}:{}` must be declarative, got {}",
                decl.package,
                decl.name,
                decl_record.kind.label()
            );
            assert_eq!(
                require_single_mode(decl, decl_record),
                mode,
                "lower attributes declarative `{}:{}` allowed mode must be {:?}",
                decl.package,
                decl.name,
                mode
            );
            assert!(
                seen_decl_pkg_name.insert((decl.package, decl.name)),
                "duplicate lower attributes declarative `{}:{}`",
                decl.package,
                decl.name
            );
            assert!(
                seen_decl_mode_name.insert((mode == ContentMode::Text, decl.name)),
                "duplicate lower attributes declarative mode/name {:?}:{}",
                mode,
                decl.name
            );

            if let Some(prefix) = entry.prefix {
                let prefix_record = resolve_record(prefix);
                assert_eq!(
                    prefix_record.kind,
                    CommandKind::Prefix,
                    "lower attributes prefix `{}:{}` must be prefix, got {}",
                    prefix.package,
                    prefix.name,
                    prefix_record.kind.label()
                );
                assert_eq!(
                    require_single_mode(prefix, prefix_record),
                    mode,
                    "lower attributes prefix `{}:{}` allowed mode must be {:?}",
                    prefix.package,
                    prefix.name,
                    mode
                );
                let mandatory: Vec<_> = prefix_record
                    .argspec
                    .args
                    .iter()
                    .filter(|arg| {
                        arg.required
                            && matches!(arg.form, ArgForm::Standard)
                            && matches!(arg.kind, ValueKind::Content { .. })
                    })
                    .collect();
                assert_eq!(
                    mandatory.len(),
                    1,
                    "lower attributes prefix `{}:{}` must have exactly one mandatory content argument",
                    prefix.package,
                    prefix.name
                );
                assert_eq!(
                    mandatory[0].kind.content_mode(),
                    Some(mode),
                    "lower attributes prefix `{}:{}` mandatory content mode must be {:?}",
                    prefix.package,
                    prefix.name,
                    mode
                );
                assert!(
                    seen_prefix_mode_name.insert((mode == ContentMode::Text, prefix.name)),
                    "duplicate lower attributes prefix mode/name {:?}:{}",
                    mode,
                    prefix.name
                );
            }
        }

        // Exercise runtime lookup table initialization and all debug_assert! checks.
        let _ = lookup_tables();
    }
}
