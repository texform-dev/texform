//! Target occurrence counting for parsed TeXForm syntax trees.
//!
//! Counts occurrences of command, environment, and character targets by
//! `(kind, content mode, name)`. Command-like nodes may contribute both command
//! and character counts when the knowledge base exposes the same name in both
//! categories.

use std::collections::HashMap;
use std::sync::OnceLock;

use rustc_hash::FxHashMap;
use texform_interface::syntax_node::{Argument, ArgumentValue, ContentMode, SyntaxNode};
use texform_knowledge::builtin::ALL_PACKAGES;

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

/// Walk a `SyntaxNode` and accumulate target counts into `out`.
pub fn count_node(node: &SyntaxNode, out: &mut TargetCounter) {
    visit_node_targets(node, |kind, mode, name| {
        out.bump(kind, mode, name);
    });
}

/// Walk a `SyntaxNode` and invoke `on_target` for each `(kind, mode, name)` occurrence
/// without allocating intermediate `String` keys.
pub fn visit_node_targets<'a, F>(node: &'a SyntaxNode, mut on_target: F)
where
    F: FnMut(TargetKind, ContentMode, &'a str),
{
    let flags_table = builtin_cmd_like_flags();
    visit_node_in_mode(node, ContentMode::Math, flags_table, &mut on_target);
}

fn visit_node_in_mode<'a, F>(
    node: &'a SyntaxNode,
    inherited_mode: ContentMode,
    flags_table: &FxHashMap<&'static str, u8>,
    on_target: &mut F,
) where
    F: FnMut(TargetKind, ContentMode, &'a str),
{
    match node {
        SyntaxNode::Root { mode, children } | SyntaxNode::Group { mode, children, .. } => {
            for child in children {
                visit_node_in_mode(child, *mode, flags_table, on_target);
            }
        }
        SyntaxNode::Command { name, args, .. } => {
            emit_cmd_like(flags_table, inherited_mode, name, on_target);
            visit_args(args, flags_table, on_target);
        }
        SyntaxNode::Infix {
            name,
            args,
            left,
            right,
        } => {
            emit_cmd_like(flags_table, inherited_mode, name, on_target);
            visit_args(args, flags_table, on_target);
            visit_node_in_mode(left, inherited_mode, flags_table, on_target);
            visit_node_in_mode(right, inherited_mode, flags_table, on_target);
        }
        SyntaxNode::Declarative { name, args } => {
            emit_cmd_like(flags_table, inherited_mode, name, on_target);
            visit_args(args, flags_table, on_target);
        }
        SyntaxNode::Environment {
            name, args, body, ..
        } => {
            on_target(TargetKind::Env, inherited_mode, name);
            visit_args(args, flags_table, on_target);
            visit_node_in_mode(body, inherited_mode, flags_table, on_target);
        }
        SyntaxNode::Scripted {
            base,
            subscript,
            superscript,
        } => {
            visit_node_in_mode(base, inherited_mode, flags_table, on_target);
            if let Some(sub) = subscript {
                visit_node_in_mode(sub, inherited_mode, flags_table, on_target);
            }
            if let Some(sup) = superscript {
                visit_node_in_mode(sup, inherited_mode, flags_table, on_target);
            }
        }
        SyntaxNode::Prime { .. }
        | SyntaxNode::Text(_)
        | SyntaxNode::Char(_)
        | SyntaxNode::ActiveSpace
        | SyntaxNode::AlignmentTab
        | SyntaxNode::Error { .. } => {}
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

fn visit_args<'a, F>(
    args: &'a [Option<Argument>],
    flags_table: &FxHashMap<&'static str, u8>,
    on_target: &mut F,
) where
    F: FnMut(TargetKind, ContentMode, &'a str),
{
    for slot in args {
        let Some(arg) = slot else { continue };
        match &arg.value {
            ArgumentValue::MathContent(node) | ArgumentValue::OperatorNameContent(node) => {
                visit_node_in_mode(node, ContentMode::Math, flags_table, on_target);
            }
            ArgumentValue::TextContent(node) => {
                visit_node_in_mode(node, ContentMode::Text, flags_table, on_target);
            }
            ArgumentValue::Delimiter(_)
            | ArgumentValue::CSName(_)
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
    use crate::parse::{ParseConfig, ParseContext};

    fn count(src: &str) -> HashMap<String, u32> {
        let output = ParseContext::shared().parse(src, &ParseConfig::default());
        let document = output.document().expect("parse result");
        let mut counter = TargetCounter::default();
        count_node(&document.to_syntax(), &mut counter);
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
    fn counts_text_mode_command_arguments() {
        let counts = count(r"\text{A \mkern 1em B}");

        assert_eq!(counts.get("cmd:text"), Some(&1));
        assert_eq!(counts.get("cmd:mkern"), Some(&1));
    }
}
