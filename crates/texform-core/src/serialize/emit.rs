use std::cell::RefCell;

use rustc_hash::FxHashMap;

use crate::ast::{
    Argument, ArgumentKind, ArgumentSlot, ArgumentValue, Ast, ContentMode, Delimiter, GroupKind,
    Node, NodeId,
};
use crate::document::NodeSlot;

use super::fragments::{FragmentKind, FragmentRole, Recorder};
use super::options::StyleSettings;
use super::script_tokens::is_single_script_token;
use super::writer::{AtomKind, AtomWriter, BoundaryPolicy, EmissionModes};

/// Recursive AST walker that emits atoms into an [`AtomWriter`].
///
/// Mode is tracked through the recursion stack — each `visit` call receives
/// the content mode of its parent context, so no separate mutable mode stack
/// is needed.
pub(super) struct Serializer<'a, R> {
    pub(super) ast: &'a Ast,
    pub(super) options: &'a StyleSettings,
    pub(super) writer: AtomWriter<R>,
    pub(super) protection: &'a RefCell<Option<FxHashMap<NodeId, bool>>>,
    /// Base of the next script to visit, set when it must not be written; see
    /// [`Self::implicit_sideset_base`].
    pub(super) omitted_base: Option<NodeId>,
}

impl<'a, R: Recorder> Serializer<'a, R> {
    pub(super) fn new(
        ast: &'a Ast,
        options: &'a StyleSettings,
        recorder: R,
        protection: &'a RefCell<Option<FxHashMap<NodeId, bool>>>,
    ) -> Self {
        // Spaced output averages ~3–4 bytes per AST node; pre-sizing avoids
        // repeated output-buffer reallocations for typical formulas.
        let initial_cap = ast.node_count().saturating_mul(4).max(32);
        Self {
            ast,
            options,
            writer: AtomWriter::with_capacity(recorder, initial_cap),
            protection,
            omitted_base: None,
        }
    }

    #[inline(always)]
    pub(super) fn push_child(&mut self, index: usize) -> usize {
        let checkpoint = self.writer.recorder().path_checkpoint();
        if R::ENABLED {
            self.writer
                .recorder_mut()
                .push_path_indexed("child", index, "");
        }
        checkpoint
    }

    #[inline(always)]
    pub(super) fn push_slot(&mut self, slot: NodeSlot) -> usize {
        let checkpoint = self.writer.recorder().path_checkpoint();
        if R::ENABLED {
            match slot {
                NodeSlot::Child(index) => {
                    self.writer
                        .recorder_mut()
                        .push_path_indexed("child", index, "");
                }
                NodeSlot::Arg(index) => {
                    self.writer
                        .recorder_mut()
                        .push_path_indexed("arg", index, ".content");
                }
                NodeSlot::ScriptBase => self.writer.recorder_mut().push_path_segment("base"),
                NodeSlot::Subscript => self.writer.recorder_mut().push_path_segment("sub"),
                NodeSlot::Superscript => self.writer.recorder_mut().push_path_segment("sup"),
                NodeSlot::InfixLeft => self.writer.recorder_mut().push_path_segment("left"),
                NodeSlot::InfixRight => self.writer.recorder_mut().push_path_segment("right"),
                NodeSlot::EnvBody => self.writer.recorder_mut().push_path_segment("body"),
            }
        }
        checkpoint
    }

    #[inline(always)]
    pub(super) fn restore_path(&mut self, checkpoint: usize) {
        if R::ENABLED {
            self.writer.recorder_mut().restore_path(checkpoint);
        }
    }

    /// Emit the formula content without root-level braces.
    ///
    /// The top-level API serializes "formula content", not "a group node".
    /// Root braces are intentionally suppressed regardless of whether the
    /// root is Explicit or Implicit.
    pub(super) fn serialize_root(&mut self) {
        let root = self.ast.root();
        let Node::Root { children, mode } = self.ast.node(root) else {
            unreachable!("root must be a root node")
        };

        self.visit_children(children, *mode);
    }

    /// Visit a node's children in order, each under its own `child` path.
    pub(super) fn visit_children(&mut self, children: &[NodeId], mode: ContentMode) {
        for (index, &child) in children.iter().enumerate() {
            let checkpoint = self.push_child(index);
            match self.ast.node(child) {
                Node::Command { name, args, .. }
                    if mode == ContentMode::Text
                        && children
                            .get(index + 1)
                            .is_some_and(|&next| self.is_text_starting_with_letter(next)) =>
                {
                    self.emit_command(name, args, mode, false);
                }
                _ => self.visit(child, mode),
            }
            self.restore_path(checkpoint);
        }
    }

    fn is_text_starting_with_letter(&self, node: NodeId) -> bool {
        matches!(
            self.ast.node(node),
            Node::Text(text) if text.starts_with(|c: char| c.is_ascii_alphabetic())
        )
    }

    pub(super) fn visit(&mut self, id: NodeId, mode: ContentMode) {
        match self.ast.node(id) {
            Node::Root { .. } => unreachable!("root node must be handled by serialize_root"),
            Node::Environment {
                name, args, body, ..
            } => self.visit_environment(name, args, *body, mode),
            Node::Infix {
                name,
                args,
                left,
                right,
            } => self.visit_infix(name, args, *left, *right),
            Node::Declarative { name, args } => self.visit_declarative(name, args, mode),
            Node::Group {
                children,
                kind,
                mode: child_mode,
            } => self.visit_group(kind, *child_mode, children),
            Node::Scripted {
                base,
                subscript,
                superscript,
            } => self.visit_scripted(*base, *subscript, *superscript),
            Node::Command { name, args, .. } => self.emit_command(name, args, mode, true),
            Node::Prime { count } => self.visit_prime(*count, mode),
            Node::Char(ch) => self.visit_char(*ch, mode),
            Node::Text(text) => self.writer.emit(
                mode,
                AtomKind::TextChunk,
                FragmentKind::Text,
                FragmentRole::Leaf,
                None,
                text,
                self.options,
            ),
            Node::ActiveSpace => self.writer.emit(
                mode,
                AtomKind::ActiveChar,
                FragmentKind::Character,
                FragmentRole::Leaf,
                None,
                "~",
                self.options,
            ),
            // Keeps the `MathChar` boundary behavior that `&` had as a `Char`.
            Node::AlignmentTab => self.writer.emit(
                mode,
                AtomKind::MathChar,
                FragmentKind::Character,
                FragmentRole::Leaf,
                None,
                "&",
                self.options,
            ),
            Node::Error { snippet, .. } => self.writer.emit(
                mode,
                AtomKind::RawFragment,
                FragmentKind::Error,
                FragmentRole::Leaf,
                None,
                snippet,
                self.options,
            ),
        }
    }

    /// Emit a group node.
    ///
    /// `Explicit` and `Implicit` are treated identically as brace groups — the
    /// distinction is parser/transform history and must not leak into the text.
    fn visit_group(&mut self, kind: &GroupKind, child_mode: ContentMode, children: &[NodeId]) {
        match kind {
            GroupKind::Explicit | GroupKind::Implicit => {
                self.emit_wrapped(child_mode, AtomKind::Brace, "{", "}", children);
            }
            GroupKind::Delimited(pair) => {
                let (left, right) = &**pair;
                self.writer.emit(
                    ContentMode::Math,
                    AtomKind::ControlSequence,
                    FragmentKind::ControlSequence,
                    FragmentRole::Open,
                    None,
                    r"\left",
                    self.options,
                );
                self.emit_delimiter(left, ContentMode::Math, FragmentRole::Delimiter, None);
                self.visit_children(children, ContentMode::Math);
                self.writer.emit(
                    ContentMode::Math,
                    AtomKind::ControlSequence,
                    FragmentKind::ControlSequence,
                    FragmentRole::Close,
                    None,
                    r"\right",
                    self.options,
                );
                self.emit_delimiter(right, ContentMode::Math, FragmentRole::Delimiter, None);
            }
            GroupKind::InlineMath => self.visit_inline_math(children),
        }
    }

    /// Emit a command with its arguments. `bare_dimensions` is false when the
    /// dimension of a TeX primitive must keep its braces; see
    /// [`Self::visit_primitive_argument`].
    fn emit_command(
        &mut self,
        name: &str,
        args: &[Option<Argument>],
        mode: ContentMode,
        bare_dimensions: bool,
    ) {
        self.writer
            .emit_control_seq(mode, name, FragmentRole::Head, None, self.options);

        let empty_genfrac_delimiters = is_genfrac_without_delimiters(name, args);
        for (index, slot) in args.iter().enumerate() {
            if empty_genfrac_delimiters && index < 2 {
                self.emit_empty_brace_argument(index, slot, mode);
                continue;
            }
            if name == "sideset" && index < 2 {
                self.omitted_base = self.implicit_sideset_base(slot);
            }
            if !(bare_dimensions && self.visit_primitive_argument(name, index, slot, mode)) {
                self.visit_argument_slot(index, slot, mode);
            }
        }
    }

    /// The base to omit when a `\sideset` script argument starts with a script
    /// that had no base in the source, as in `\sideset{}{_m}`.
    ///
    /// `\sideset` puts its script arguments right after a box and an operator,
    /// so a leading `_m` attaches to those, while `{}_m` attaches to an empty
    /// atom and is placed differently. An explicit `{}` base is therefore kept.
    /// At the start of any other list, the two forms typeset alike.
    fn implicit_sideset_base(&self, slot: &ArgumentSlot) -> Option<NodeId> {
        let Some(Argument {
            value: ArgumentValue::MathContent(content),
            ..
        }) = slot
        else {
            return None;
        };
        let first = match self.ast.node(*content) {
            Node::Group {
                children,
                kind: GroupKind::Explicit | GroupKind::Implicit,
                ..
            } => *children.first()?,
            _ => *content,
        };
        let Node::Scripted { base, .. } = self.ast.node(first) else {
            return None;
        };
        matches!(
            self.ast.node(*base),
            Node::Group {
                children,
                kind: GroupKind::Implicit,
                ..
            } if children.is_empty()
        )
        .then_some(*base)
    }

    /// Emit an argument of a TeX primitive that must not be braced, and return
    /// whether `slot` was one.
    ///
    /// The primitives in [`reads_bare_dimension`] read their dimension directly
    /// from the input (`\kern 1pt`), and `\raise` and its variants then need a
    /// box (`\raise 2pt \hbox {x}`); braces around either are TeX errors.
    ///
    /// In text mode, a letter that directly follows the dimension would extend
    /// it, and a separating space would become part of the text, so
    /// [`Self::visit_children`] keeps the braces there. Only the braced form,
    /// which TeX rejects anyway, or an unwrapped group gives such a tree.
    ///
    /// Nothing separates `\hskip 1pt` from a following `plus`: the parser reads
    /// the stretch of the source `\hskip 1pt plus 2pt` as letters, and compact
    /// output gives it back to TeX unchanged.
    fn visit_primitive_argument(
        &mut self,
        name: &str,
        index: usize,
        slot: &ArgumentSlot,
        mode: ContentMode,
    ) -> bool {
        let Some(Argument {
            kind: ArgumentKind::Mandatory,
            value,
            ..
        }) = slot
        else {
            return false;
        };
        match value {
            ArgumentValue::Dimension(value) if reads_bare_dimension(name) => {
                self.writer.emit(
                    mode,
                    AtomKind::BareDimension,
                    FragmentKind::Raw,
                    FragmentRole::Value,
                    Some(NodeSlot::Arg(index)),
                    value,
                    self.options,
                );
                true
            }
            ArgumentValue::MathContent(content)
                if matches!(name, "raise" | "lower" | "moveleft" | "moveright") =>
            {
                let (node, unwrapped_group) = self.sole_node(*content);
                if !matches!(
                    self.ast.node(node),
                    Node::Command { name, .. } if starts_with_box(name)
                ) {
                    return false;
                }
                self.visit_unwrapped(NodeSlot::Arg(index), node, unwrapped_group);
                true
            }
            _ => false,
        }
    }

    /// Emit a mandatory slot as `{}`.
    ///
    /// Only `\genfrac` delimiter slots use this. Both `{}` and `.` parse to
    /// `Delimiter::None`, but they render differently: MathJax and the XeTeX
    /// branch of amsmath treat `.` as a delimiter, dropping the null
    /// delimiter space around the fraction, while `{}{}` renders exactly as
    /// `\atop`/`\above`/`\over`.
    fn emit_empty_brace_argument(
        &mut self,
        arg_index: usize,
        slot: &Option<Argument>,
        mode: ContentMode,
    ) {
        let opening_boundary = match slot {
            Some(arg) if arg.no_leading_space => BoundaryPolicy::SuppressOptionalSpace,
            _ => BoundaryPolicy::Auto,
        };
        let node_slot = Some(NodeSlot::Arg(arg_index));
        self.writer.emit_with_boundary(
            mode,
            AtomKind::Brace,
            FragmentKind::Delimiter,
            FragmentRole::Open,
            node_slot,
            "{",
            opening_boundary,
            self.options,
        );
        self.writer.emit_with_boundary(
            mode,
            AtomKind::Brace,
            FragmentKind::Delimiter,
            FragmentRole::Close,
            node_slot,
            "}",
            BoundaryPolicy::SuppressOptionalSpace,
            self.options,
        );
    }

    /// Emit an infix command in its original syntactic form.
    ///
    /// The serializer does not assume the infix has been desugared by a
    /// transform rule; an un-rewritten `\over` still round-trips correctly.
    fn visit_infix(&mut self, name: &str, args: &[ArgumentSlot], left: NodeId, right: NodeId) {
        self.emit_infix_operand(NodeSlot::InfixLeft, left);
        self.writer.emit_control_seq(
            ContentMode::Math,
            name,
            FragmentRole::Head,
            None,
            self.options,
        );
        for (index, slot) in args.iter().enumerate() {
            if !self.visit_primitive_argument(name, index, slot, ContentMode::Math) {
                self.visit_argument_slot(index, slot, ContentMode::Math);
            }
        }
        self.emit_infix_operand(NodeSlot::InfixRight, right);
    }

    /// Emit a declarative command with its explicit arguments.
    fn visit_declarative(&mut self, name: &str, args: &[ArgumentSlot], mode: ContentMode) {
        self.writer
            .emit_control_seq(mode, name, FragmentRole::Head, None, self.options);
        for (index, slot) in args.iter().enumerate() {
            self.visit_argument_slot(index, slot, mode);
        }
    }

    fn visit_environment(
        &mut self,
        name: &str,
        args: &[ArgumentSlot],
        body: NodeId,
        mode: ContentMode,
    ) {
        self.emit_environment_head(mode, r"\begin", name);
        for (index, slot) in args.iter().enumerate() {
            self.visit_argument_slot(index, slot, mode);
        }

        let body_checkpoint = self.push_slot(NodeSlot::EnvBody);
        match self.ast.node(body) {
            Node::Group {
                children,
                mode: body_mode,
                kind: GroupKind::Implicit,
            } => {
                self.visit_children(children, *body_mode);
            }
            Node::Group {
                mode: body_mode, ..
            } => self.visit(body, *body_mode),
            other => unreachable!("environment body must remain a group, got {:?}", other),
        }
        self.restore_path(body_checkpoint);

        self.emit_environment_head(mode, r"\end", name);
    }

    /// Emit `\begin {name}` or `\end {name}` (or compact `\begin{name}`).
    fn emit_environment_head(&mut self, outer_mode: ContentMode, head: &str, name: &str) {
        self.writer.emit(
            outer_mode,
            AtomKind::ControlSequence,
            FragmentKind::ControlSequence,
            FragmentRole::Head,
            None,
            head,
            self.options,
        );

        self.writer.emit_with_semantic_mode(
            EmissionModes::new(ContentMode::Math, outer_mode),
            AtomKind::Brace,
            FragmentKind::Delimiter,
            FragmentRole::Open,
            None,
            "{",
            BoundaryPolicy::Auto,
            self.options,
        );
        self.writer.emit_with_boundary(
            outer_mode,
            AtomKind::RawFragment,
            FragmentKind::Raw,
            FragmentRole::Name,
            None,
            name,
            BoundaryPolicy::SuppressOptionalSpace,
            self.options,
        );
        self.writer.emit_with_boundary(
            outer_mode,
            AtomKind::Brace,
            FragmentKind::Delimiter,
            FragmentRole::Close,
            None,
            "}",
            BoundaryPolicy::SuppressOptionalSpace,
            self.options,
        );
    }

    fn visit_scripted(
        &mut self,
        base: NodeId,
        subscript: Option<NodeId>,
        superscript: Option<NodeId>,
    ) {
        let omit_base = self.omitted_base.take() == Some(base);
        if !omit_base {
            let base_checkpoint = self.push_slot(NodeSlot::ScriptBase);
            self.visit(base, ContentMode::Math);
            self.restore_path(base_checkpoint);
        }
        if let Some(node) = subscript {
            self.emit_script("_", NodeSlot::Subscript, node);
        }
        if let Some(node) = superscript {
            // A prime run attaches to what it follows, unless nothing precedes
            // it in the argument.
            self.emit_superscript(node, !omit_base || subscript.is_some());
        }
    }

    fn visit_inline_math(&mut self, children: &[NodeId]) {
        self.writer.emit(
            ContentMode::Text,
            AtomKind::Dollar,
            FragmentKind::Delimiter,
            FragmentRole::Open,
            None,
            "$",
            self.options,
        );
        self.visit_children(children, ContentMode::Math);
        self.writer.emit(
            ContentMode::Text,
            AtomKind::Dollar,
            FragmentKind::Delimiter,
            FragmentRole::Close,
            None,
            "$",
            self.options,
        );
    }

    /// Emit a script, omitting braces only for a single standalone token.
    fn emit_script(&mut self, marker: &str, slot: NodeSlot, node: NodeId) {
        self.writer.emit_with_boundary(
            ContentMode::Math,
            AtomKind::ScriptMark,
            FragmentKind::Character,
            FragmentRole::Operator,
            Some(slot),
            marker,
            BoundaryPolicy::Auto,
            self.options,
        );
        if self.options.bare_scripts
            && let Some((token, unwrapped_group)) = self.single_script_token(node)
        {
            self.visit_unwrapped(slot, token, unwrapped_group);
            self.writer.mark_unbraced_script();
            return;
        }
        self.emit_wrapped_content(
            slot,
            node,
            ContentMode::Math,
            ContentMode::Math,
            "{",
            "}",
            BoundaryPolicy::Auto,
        );
    }

    /// The only node of a slot's content, and whether it sits inside the slot's
    /// own container.
    fn sole_node(&self, content: NodeId) -> (NodeId, bool) {
        match self.ast.node(content) {
            Node::Group {
                children,
                kind: GroupKind::Explicit | GroupKind::Implicit,
                ..
            } if children.len() == 1 => (children[0], true),
            _ => (content, false),
        }
    }

    /// Emit `node`, found by [`Self::sole_node`] in a math `slot`, without the
    /// slot's braces.
    fn visit_unwrapped(&mut self, slot: NodeSlot, node: NodeId, unwrapped_group: bool) {
        let slot_checkpoint = self.push_slot(slot);
        if unwrapped_group {
            self.push_child(0);
        }
        self.visit(node, ContentMode::Math);
        self.restore_path(slot_checkpoint);
    }

    /// Inspect the emitted shape after removing only the slot's own container.
    ///
    /// A bare script must reparse as exactly this token and keep its TeX
    /// meaning. A known command qualifies only when its matched argspec has no
    /// slots: an omitted optional, star, or delimited slot would capture the
    /// following sibling once the closing brace is gone (`x^{\sin}[2]`). It
    /// must also be one math character in TeX, not a macro such as `\tan`; see
    /// [`is_single_script_token`]. A declarative switch would extend its scope
    /// past the script (`x^{\rm} a`), and `~` expands to several tokens, so
    /// both keep their braces.
    fn single_script_token(&self, node: NodeId) -> Option<(NodeId, bool)> {
        let (node, unwrapped_group) = self.sole_node(node);
        match self.ast.node(node) {
            Node::Char(_) | Node::Prime { count: 1 } => Some((node, unwrapped_group)),
            Node::Command {
                name,
                args,
                known: true,
            } if args.is_empty() && is_single_script_token(name) => Some((node, unwrapped_group)),
            _ => None,
        }
    }

    fn emit_superscript(&mut self, node: NodeId, attach_primes: bool) {
        if let Node::Prime { count } = self.ast.node(node) {
            let checkpoint = self.push_slot(NodeSlot::Superscript);
            self.emit_prime_marks(*count, attach_primes);
            self.restore_path(checkpoint);
        } else {
            self.emit_script("^", NodeSlot::Superscript, node);
        }
    }

    /// Emit children surrounded by open/close delimiters.
    fn emit_wrapped(
        &mut self,
        mode: ContentMode,
        kind: AtomKind,
        open: &str,
        close: &str,
        children: &[NodeId],
    ) {
        // Empty math brace groups need special handling to produce `{ }`
        // instead of `{}` under spaced style — the normal visitor path would
        // emit `{` then immediately `}` with no content in between.
        if children.is_empty()
            && matches!(mode, ContentMode::Math)
            && matches!(kind, AtomKind::Brace)
            && self.options.optional_space
        {
            self.emit_padded_empty_group(mode, kind, open, close);
            return;
        }

        self.writer.emit(
            mode,
            kind,
            FragmentKind::Delimiter,
            FragmentRole::Open,
            None,
            open,
            self.options,
        );
        self.visit_children(children, mode);
        self.writer.emit(
            mode,
            kind,
            FragmentKind::Delimiter,
            FragmentRole::Close,
            None,
            close,
            self.options,
        );
    }

    /// Emit `{ }` as a single pre-formatted unit.
    ///
    /// Bypasses the normal atom pipeline because there is no interior content
    /// to visit, yet the padding space must still appear between the braces.
    /// That space is part of the emitted ending, so a later atom must not
    /// treat the open brace's predecessor as still unterminated.
    fn emit_padded_empty_group(
        &mut self,
        mode: ContentMode,
        kind: AtomKind,
        open: &str,
        close: &str,
    ) {
        self.writer.emit(
            mode,
            kind,
            FragmentKind::Delimiter,
            FragmentRole::Open,
            None,
            open,
            self.options,
        );
        self.writer.push_padding_space();
        self.writer.emit_with_boundary(
            mode,
            kind,
            FragmentKind::Delimiter,
            FragmentRole::Close,
            None,
            close,
            BoundaryPolicy::SuppressOptionalSpace,
            self.options,
        );
    }

    /// Emit a child node inside wrapper-owned delimiters (e.g. `{ ... }`).
    ///
    /// When the child is itself a brace group, its children are inlined
    /// directly to avoid double-bracing (`{ { a } }` → `{ a }`). This is
    /// safe because the wrapper already provides the grouping delimiter.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_wrapped_content(
        &mut self,
        slot: NodeSlot,
        child: NodeId,
        wrapper_mode: ContentMode,
        content_mode: ContentMode,
        open: &str,
        close: &str,
        opening_boundary: BoundaryPolicy,
    ) {
        self.writer.emit_with_boundary(
            wrapper_mode,
            AtomKind::Brace,
            FragmentKind::Delimiter,
            FragmentRole::Open,
            Some(slot),
            open,
            opening_boundary,
            self.options,
        );

        let slot_checkpoint = self.push_slot(slot);
        match self.ast.node(child) {
            Node::Group {
                children,
                kind: GroupKind::Explicit | GroupKind::Implicit,
                mode: child_mode,
            } => {
                if children.is_empty()
                    && matches!(*child_mode, ContentMode::Math)
                    && self.options.optional_space
                {
                    self.restore_path(slot_checkpoint);
                    // Same direct padding as `emit_padded_empty_group`: the space is
                    // the emitted ending, not a second lexical separator.
                    self.writer.push_padding_space();
                    self.writer.emit_with_boundary(
                        wrapper_mode,
                        AtomKind::Brace,
                        FragmentKind::Delimiter,
                        FragmentRole::Close,
                        Some(slot),
                        close,
                        BoundaryPolicy::SuppressOptionalSpace,
                        self.options,
                    );
                    return;
                }
                self.visit_children(children, *child_mode);
            }
            _ => self.visit(child, content_mode),
        }
        self.restore_path(slot_checkpoint);

        self.writer.emit_with_semantic_mode(
            EmissionModes::new(content_mode, wrapper_mode),
            AtomKind::Brace,
            FragmentKind::Delimiter,
            FragmentRole::Close,
            Some(slot),
            close,
            BoundaryPolicy::Auto,
            self.options,
        );
    }

    fn emit_infix_operand(&mut self, slot: NodeSlot, node: NodeId) {
        if self.is_empty_infix_operand(node) {
            return;
        }

        if self.infix_operand_requires_braces(node) {
            self.emit_wrapped_content(
                slot,
                node,
                ContentMode::Math,
                ContentMode::Math,
                "{",
                "}",
                BoundaryPolicy::Auto,
            );
        } else {
            let checkpoint = self.push_slot(slot);
            self.emit_unwrapped_infix_operand(node);
            self.restore_path(checkpoint);
        }
    }

    fn emit_unwrapped_infix_operand(&mut self, node: NodeId) {
        match self.ast.node(node) {
            Node::Group {
                children,
                kind: GroupKind::Explicit | GroupKind::Implicit,
                mode,
            } => {
                self.visit_children(children, *mode);
            }
            _ => self.visit(node, ContentMode::Math),
        }
    }

    fn is_empty_infix_operand(&self, node: NodeId) -> bool {
        matches!(
            self.ast.node(node),
            Node::Group {
                children,
                kind: GroupKind::Implicit,
                mode: ContentMode::Math,
            } if children.is_empty()
        )
    }

    fn infix_operand_requires_braces(&self, node: NodeId) -> bool {
        match self.ast.node(node) {
            Node::Infix { .. } => true,
            Node::Group {
                kind: GroupKind::Explicit,
                ..
            } => true,
            Node::Group {
                children,
                kind: GroupKind::Implicit,
                ..
            } => children
                .iter()
                .any(|&child| matches!(self.ast.node(child), Node::Infix { .. })),
            _ => false,
        }
    }

    /// Emit a `Char` node — classified by mode and digit status
    /// depending on the surrounding mode so boundary rules apply correctly.
    #[inline(always)]
    fn visit_char(&mut self, ch: char, mode: ContentMode) {
        let kind = if matches!(mode, ContentMode::Text) {
            AtomKind::TextChunk
        } else if ch.is_ascii_digit() {
            AtomKind::MathDigit
        } else {
            AtomKind::MathChar
        };
        if ch.is_ascii() {
            let b = ch as u8;
            if !matches!(b, b'%' | b'$' | b'&' | b'#' | b'_' | b'{' | b'}') {
                self.writer.emit_ascii_byte(mode, kind, b, self.options);
                return;
            }
        }
        // `Char('&')` is always a literal ampersand; alignment tabs are
        // `Node::AlignmentTab`, so both modes escape the same set.
        let mut buf = [0u8; 4];
        let text = match ch {
            '%' => r"\%",
            '$' => r"\$",
            '&' => r"\&",
            '#' => r"\#",
            '_' => r"\_",
            '{' => r"\{",
            '}' => r"\}",
            _ => ch.encode_utf8(&mut buf),
        };
        self.writer.emit(
            mode,
            kind,
            FragmentKind::Character,
            FragmentRole::Leaf,
            None,
            text,
            self.options,
        );
    }

    fn visit_prime(&mut self, count: usize, mode: ContentMode) {
        // Operator-name content uses text spacing even for math-only symbols.
        for _ in 0..count {
            self.writer.emit_with_semantic_mode(
                EmissionModes::new(mode, ContentMode::Math),
                AtomKind::ControlSequence,
                FragmentKind::ControlSequence,
                FragmentRole::Leaf,
                None,
                r"\prime",
                BoundaryPolicy::Auto,
                self.options,
            );
        }
    }

    fn emit_prime_marks(&mut self, count: usize, attach: bool) {
        if count == 0 {
            return;
        }
        let owned;
        let marks = match count {
            1 => "'",
            2 => "''",
            3 => "'''",
            4 => "''''",
            _ => {
                owned = "'".repeat(count);
                &owned
            }
        };
        if attach {
            self.writer.emit_attached(
                ContentMode::Math,
                AtomKind::Prime,
                FragmentKind::Character,
                FragmentRole::Leaf,
                None,
                marks,
            );
        } else {
            self.writer.emit(
                ContentMode::Math,
                AtomKind::Prime,
                FragmentKind::Character,
                FragmentRole::Leaf,
                None,
                marks,
                self.options,
            );
        }
    }

    pub(super) fn finish(self) -> R::Output {
        self.writer.finish()
    }
}

/// Whether `name` is a TeX primitive that reads a dimension from the input.
///
/// TeX reports a missing number when such a dimension starts with `{`. Every
/// other command with a mandatory dimension (`\hspace`, `\mspace`,
/// `\raisebox`, `\rule`) is a macro that needs the braces.
fn reads_bare_dimension(name: &str) -> bool {
    matches!(
        name,
        "above"
            | "abovewithdelims"
            | "hsize"
            | "hskip"
            | "kern"
            | "lower"
            | "mkern"
            | "moveleft"
            | "moveright"
            | "mskip"
            | "raise"
    )
}

/// Whether `name` is, or expands to, a TeX box primitive, the only thing that
/// `\raise` and its variants accept after the dimension. `\mbox` and
/// `\raisebox` start with other tokens.
fn starts_with_box(name: &str) -> bool {
    matches!(name, "clap" | "hbox" | "llap" | "rlap" | "vbox" | "vtop")
}

/// Whether a `\genfrac` command has no delimiter on either side.
///
/// Only the two-sided case is written as `{}{}`. With a single delimiter,
/// pdfTeX's amsmath requires `.` for the missing side (`\genfrac({}` raises
/// "Missing delimiter"), and MathJax renders `.` and `{}` identically there.
fn is_genfrac_without_delimiters(name: &str, args: &[Option<Argument>]) -> bool {
    name == "genfrac"
        && args.len() >= 2
        && args[..2].iter().all(|slot| {
            matches!(
                slot,
                Some(Argument {
                    kind: ArgumentKind::Mandatory,
                    value: ArgumentValue::Delimiter(Delimiter::None),
                    ..
                })
            )
        })
}
