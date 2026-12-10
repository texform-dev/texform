//! Target occurrence counting for parsed TeXForm ASTs.
//!
//! Counts occurrences of command, environment, and character targets by
//! `(kind, content mode, name)`. Command-like nodes may contribute both command
//! and character counts when the knowledge base exposes the same name in both
//! categories.

use std::collections::HashMap;
use std::sync::OnceLock;

use rustc_hash::FxHashMap;
use texform_interface::syntax_node::ContentMode;
use texform_knowledge::builtin::ALL_PACKAGES;

use crate::ast::{ArgumentSlot, ArgumentValue, Ast, Delimiter, GroupKind, Node, NodeId};
use crate::parse::escaped_symbol_char;

const FLAG_CMD: u8 = 1;
const FLAG_CHAR: u8 = 2;

/// Precomputed lookup table mapping every builtin command/character name to its
/// `(has_cmd, has_char)` bitflags, replacing per-node linear scans of `ALL_PACKAGES`.
fn builtin_cmd_like_flags() -> &'static FxHashMap<&'static str, u8> {
    static TABLE: OnceLock<FxHashMap<&'static str, u8>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut map: FxHashMap<&'static str, u8> = FxHashMap::default();
        for pkg in ALL_PACKAGES {
            for record in pkg.commands {
                *map.entry(record.name).or_insert(0) |= FLAG_CMD;
            }
            for record in pkg.characters {
                *map.entry(record.name).or_insert(0) |= FLAG_CHAR;
            }
        }
        map
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetKind {
    Cmd,
    Env,
    Char,
}

impl TargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TargetKind::Cmd => "cmd",
            TargetKind::Env => "env",
            TargetKind::Char => "char",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TargetCounterKey {
    pub kind: TargetKind,
    pub mode: ContentMode,
    pub name: String,
}

#[derive(Debug, Default)]
pub struct TargetCounter {
    pub counts: HashMap<TargetCounterKey, u32>,
}

impl TargetCounter {
    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    pub fn logical_counts(&self) -> HashMap<String, u32> {
        let mut out = HashMap::new();
        for (key, count) in &self.counts {
            let logical = format!("{}:{}", key.kind.as_str(), key.name);
            *out.entry(logical).or_insert(0) += *count;
        }
        out
    }

    pub fn bump(&mut self, kind: TargetKind, mode: ContentMode, name: &str) {
        let key = TargetCounterKey {
            kind,
            mode,
            name: name.to_string(),
        };
        *self.counts.entry(key).or_insert(0) += 1;
    }
}

/// Walk an [`Ast`] and accumulate target counts into `out`.
pub fn count_ast(ast: &Ast, out: &mut TargetCounter) {
    visit_ast_targets(ast, |kind, mode, name| {
        out.bump(kind, mode, name);
    });
}

/// Walk an [`Ast`] and invoke `on_target` for each `(kind, mode, name)` occurrence
/// without allocating intermediate `String` keys.
pub fn visit_ast_targets<'a, F>(ast: &'a Ast, mut on_target: F)
where
    F: FnMut(TargetKind, ContentMode, &'a str),
{
    if !ast.may_have_command_like() && !ast.may_have_delimited_group() {
        return;
    }
    let flags_table = builtin_cmd_like_flags();
    visit_node_in_mode(
        ast,
        ast.root(),
        ContentMode::Math,
        flags_table,
        &mut on_target,
    );
}

fn visit_node_in_mode<'a, F>(
    ast: &'a Ast,
    id: NodeId,
    inherited_mode: ContentMode,
    flags_table: &FxHashMap<&'static str, u8>,
    on_target: &mut F,
) where
    F: FnMut(TargetKind, ContentMode, &'a str),
{
    match ast.node(id) {
        Node::Root { mode, children } => {
            for &child in children {
                visit_node_in_mode(ast, child, *mode, flags_table, on_target);
            }
        }
        Node::Group {
            mode,
            children,
            kind,
        } => {
            // The parser folds `\left ... \right` into one group node, so the
            // pair and its delimiters are counted here rather than as command nodes.
            let delimiters = match kind {
                GroupKind::Delimited(pair) => Some(&**pair),
                _ => None,
            };
            if let Some((left, _)) = delimiters {
                emit_cmd_like(flags_table, inherited_mode, "left", on_target);
                emit_delimiter(flags_table, left, on_target);
            }
            for &child in children {
                visit_node_in_mode(ast, child, *mode, flags_table, on_target);
            }
            if let Some((_, right)) = delimiters {
                emit_cmd_like(flags_table, inherited_mode, "right", on_target);
                emit_delimiter(flags_table, right, on_target);
            }
        }
        Node::Command { name, args, .. } | Node::Declarative { name, args } => {
            emit_cmd_like(flags_table, inherited_mode, name.as_str(), on_target);
            visit_args(ast, args, flags_table, on_target);
        }
        Node::Infix {
            name,
            args,
            left,
            right,
        } => {
            emit_cmd_like(flags_table, inherited_mode, name.as_str(), on_target);
            visit_args(ast, args.as_slice(), flags_table, on_target);
            visit_node_in_mode(ast, *left, inherited_mode, flags_table, on_target);
            visit_node_in_mode(ast, *right, inherited_mode, flags_table, on_target);
        }
        Node::Environment {
            name, args, body, ..
        } => {
            on_target(TargetKind::Env, inherited_mode, name.as_str());
            visit_args(ast, args, flags_table, on_target);
            visit_node_in_mode(ast, *body, inherited_mode, flags_table, on_target);
        }
        Node::Scripted {
            base,
            subscript,
            superscript,
        } => {
            visit_node_in_mode(ast, *base, inherited_mode, flags_table, on_target);
            if let Some(sub) = subscript {
                visit_node_in_mode(ast, *sub, inherited_mode, flags_table, on_target);
            }
            if let Some(sup) = superscript {
                visit_node_in_mode(ast, *sup, inherited_mode, flags_table, on_target);
            }
        }
        Node::Prime { .. }
        | Node::Text(_)
        | Node::Char(_)
        | Node::ActiveSpace
        | Node::AlignmentTab
        | Node::Error { .. } => {}
    }
}

#[inline]
fn emit_cmd_like<'a, F>(
    flags_table: &FxHashMap<&'static str, u8>,
    mode: ContentMode,
    name: &'a str,
    on_target: &mut F,
) where
    F: FnMut(TargetKind, ContentMode, &'a str),
{
    let flags = flags_table.get(name).copied().unwrap_or(0);
    let has_cmd = (flags & FLAG_CMD) != 0;
    let has_char = (flags & FLAG_CHAR) != 0;

    if has_cmd || !has_char {
        on_target(TargetKind::Cmd, mode, name);
    }
    if has_char {
        on_target(TargetKind::Char, mode, name);
    }
}

/// Count a control-sequence delimiter the same way as the standalone command
/// (for example `\left\langle` counts `\langle`). Escaped symbols such as `\{`
/// parse as plain characters when written standalone, so they are skipped like
/// character delimiters such as `(` and the empty delimiter `.`: the counter does
/// not track plain characters.
#[inline]
fn emit_delimiter<'a, F>(
    flags_table: &FxHashMap<&'static str, u8>,
    delimiter: &'a Delimiter,
    on_target: &mut F,
) where
    F: FnMut(TargetKind, ContentMode, &'a str),
{
    if let Delimiter::Control(name) = delimiter
        && escaped_symbol_char(name).is_none()
    {
        emit_cmd_like(flags_table, ContentMode::Math, name.as_str(), on_target);
    }
}

fn visit_args<'a, F>(
    ast: &'a Ast,
    args: &'a [ArgumentSlot],
    flags_table: &FxHashMap<&'static str, u8>,
    on_target: &mut F,
) where
    F: FnMut(TargetKind, ContentMode, &'a str),
{
    for slot in args {
        let Some(arg) = slot else { continue };
        match &arg.value {
            ArgumentValue::MathContent(node) | ArgumentValue::OperatorNameContent(node) => {
                visit_node_in_mode(ast, *node, ContentMode::Math, flags_table, on_target);
            }
            ArgumentValue::TextContent(node) => {
                visit_node_in_mode(ast, *node, ContentMode::Text, flags_table, on_target);
            }
            ArgumentValue::Delimiter(delimiter) => {
                emit_delimiter(flags_table, delimiter, on_target);
            }
            ArgumentValue::CSName(_)
            | ArgumentValue::ControlSequence(_)
            | ArgumentValue::Dimension(_)
            | ArgumentValue::Integer(_)
            | ArgumentValue::Real(_)
            | ArgumentValue::KeyVal(_)
            | ArgumentValue::Column(_)
            | ArgumentValue::Boolean(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::parse::{ParseConfig, ParseContext, ParseScratch};

    fn count(src: &str) -> HashMap<String, u32> {
        let mut scratch = ParseScratch::default();
        ParseContext::shared()
            .parse_ast_complete_with_scratch(src, &ParseConfig::default(), &mut scratch)
            .expect("parse result");
        let mut counter = TargetCounter::default();
        count_ast(&scratch.ast, &mut counter);
        counter.logical_counts()
    }

    #[test]
    fn counts_commands_envs_and_character_aliases() {
        let counts = count(r"\begin{matrix}\frac{a}{b} & x \le y\end{matrix}");

        assert_eq!(counts.get("env:matrix"), Some(&1));
        assert_eq!(counts.get("cmd:frac"), Some(&1));
        assert_eq!(counts.get("char:le"), Some(&1));
    }

    #[test]
    fn counts_left_right_pairs() {
        let counts = count(r"\left( x \right) + \left. \frac{a}{b} \right|");

        assert_eq!(counts.get("cmd:left"), Some(&2));
        assert_eq!(counts.get("cmd:right"), Some(&2));
        assert_eq!(counts.get("cmd:frac"), Some(&1));
    }

    #[test]
    fn counts_left_right_without_other_commands() {
        let counts = count(r"\left( x \right)");

        assert_eq!(counts.get("cmd:left"), Some(&1));
        assert_eq!(counts.get("cmd:right"), Some(&1));
    }

    #[test]
    fn counts_control_sequence_delimiters() {
        let counts =
            count(r"\left\langle x \middle\vert y \right\rangle + \bigl\lbrace z \bigr\rbrace");

        assert_eq!(counts.get("cmd:langle"), Some(&1));
        assert_eq!(counts.get("cmd:rangle"), Some(&1));
        assert_eq!(counts.get("cmd:vert"), Some(&1));
        assert_eq!(counts.get("cmd:lbrace"), Some(&1));
        assert_eq!(counts.get("cmd:rbrace"), Some(&1));
        assert_eq!(counts.get("cmd:middle"), Some(&1));
        assert_eq!(counts.get("cmd:bigl"), Some(&1));
    }

    #[test]
    fn delimiters_count_like_standalone_commands() {
        let delimited = count(r"\left\langle x \right.");
        let standalone = count(r"\langle");

        assert!(standalone.contains_key("cmd:langle") || standalone.contains_key("char:langle"));
        assert_eq!(delimited.get("cmd:langle"), standalone.get("cmd:langle"));
        assert_eq!(delimited.get("char:langle"), standalone.get("char:langle"));
    }

    #[test]
    fn character_and_escaped_delimiters_are_not_counted() {
        for src in [r"\left( x \right.", r"\left\{ x \right\}"] {
            let counts = count(src);

            assert_eq!(counts.len(), 2, "{src}: {counts:?}");
            assert_eq!(counts.get("cmd:left"), Some(&1));
            assert_eq!(counts.get("cmd:right"), Some(&1));
        }
        assert!(count(r"\{ x \}").is_empty());
    }

    #[test]
    fn counts_text_mode_command_arguments() {
        let counts = count(r"\text{A \mkern 1em B}");

        assert_eq!(counts.get("cmd:text"), Some(&1));
        assert_eq!(counts.get("cmd:mkern"), Some(&1));
    }
}
