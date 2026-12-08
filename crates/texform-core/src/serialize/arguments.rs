use crate::ast::{
    Argument, ArgumentKind, ArgumentValue, ContentMode, Delimiter, GroupKind, Node, NodeId,
};
use crate::document::NodeSlot;
use crate::lexer::Token;

use super::emit::Serializer;
use super::fragments::{FragmentKind, FragmentRole, Recorder};
use super::protection::delimiter_token;
use super::writer::{AtomKind, BoundaryPolicy, EmissionModes};

impl<'a, R: Recorder> Serializer<'a, R> {
    /// Dispatch a single argument slot to the appropriate emitter.
    ///
    /// Content arguments (`MathContent` / `TextContent`) recurse into the
    /// serializer; scalar arguments are emitted as opaque fragments that
    /// bypass math-mode token spacing.
    pub(super) fn visit_argument_slot(
        &mut self,
        arg_index: usize,
        slot: &Option<Argument>,
        mode: ContentMode,
    ) {
        let Some(arg) = slot else {
            return;
        };
        let opening_boundary = if arg.no_leading_space {
            BoundaryPolicy::SuppressOptionalSpace
        } else {
            BoundaryPolicy::Auto
        };

        match (&arg.kind, &arg.value) {
            (ArgumentKind::Star, ArgumentValue::Boolean(true)) => self
                .writer
                .emit_star_suffix(mode, Some(NodeSlot::Arg(arg_index))),
            (ArgumentKind::Star, ArgumentValue::Boolean(false)) => {}
            (ArgumentKind::Star, _) => {
                unreachable!("star slots must carry boolean values")
            }
            (ArgumentKind::Mandatory | ArgumentKind::Group, ArgumentValue::MathContent(child)) => {
                self.emit_argument_content(
                    arg_index,
                    *child,
                    ContentMode::Math,
                    "{",
                    "}",
                    mode,
                    opening_boundary,
                );
            }
            (ArgumentKind::Mandatory | ArgumentKind::Group, ArgumentValue::TextContent(child)) => {
                self.emit_argument_content(
                    arg_index,
                    *child,
                    ContentMode::Text,
                    "{",
                    "}",
                    mode,
                    opening_boundary,
                );
            }
            (
                ArgumentKind::Mandatory | ArgumentKind::Group,
                ArgumentValue::OperatorNameContent(child),
            ) => {
                self.emit_operator_name_argument_content(
                    arg_index,
                    *child,
                    "{",
                    "}",
                    mode,
                    opening_boundary,
                );
            }
            (ArgumentKind::Optional, ArgumentValue::MathContent(child)) => {
                self.emit_argument_content(
                    arg_index,
                    *child,
                    ContentMode::Math,
                    "[",
                    "]",
                    mode,
                    opening_boundary,
                );
            }
            (ArgumentKind::Optional, ArgumentValue::TextContent(child)) => {
                self.emit_argument_content(
                    arg_index,
                    *child,
                    ContentMode::Text,
                    "[",
                    "]",
                    mode,
                    opening_boundary,
                );
            }
            (ArgumentKind::Optional, ArgumentValue::OperatorNameContent(child)) => {
                self.emit_operator_name_argument_content(
                    arg_index,
                    *child,
                    "[",
                    "]",
                    mode,
                    opening_boundary,
                );
            }
            // A mandatory delimiter slot consumes a bare delimiter token in TeX
            // (`\middle\vert`, `\big(`, `\atopwithdelims()`). MathJax rejects a
            // braced delimiter for `\middle`, `\left`/`\right`, and the
            // `\...withdelims` family, so only the Group form (which required
            // braces in the source) keeps its braces.
            (ArgumentKind::Mandatory, ArgumentValue::Delimiter(delimiter)) => self
                .emit_delimiter_with_boundary(
                    delimiter,
                    mode,
                    mode,
                    FragmentRole::Delimiter,
                    Some(NodeSlot::Arg(arg_index)),
                    opening_boundary,
                ),
            (ArgumentKind::Mandatory | ArgumentKind::Group, value) => {
                self.emit_scalar_wrapped(arg_index, value, "{", "}", mode, opening_boundary)
            }
            (ArgumentKind::Optional, value) => {
                self.emit_scalar_wrapped(arg_index, value, "[", "]", mode, opening_boundary)
            }
            (ArgumentKind::Until(close), value) => {
                self.emit_until_argument(arg_index, close, value, mode, opening_boundary)
            }
            (ArgumentKind::Delimited(pair), ArgumentValue::MathContent(node))
            | (ArgumentKind::Paired(pair), ArgumentValue::MathContent(node)) => self
                .emit_recorded_delimiters(
                    arg_index,
                    &pair.0,
                    &pair.1,
                    *node,
                    ContentMode::Math,
                    mode,
                    opening_boundary,
                ),
            (ArgumentKind::Delimited(pair), ArgumentValue::TextContent(node))
            | (ArgumentKind::Paired(pair), ArgumentValue::TextContent(node)) => self
                .emit_recorded_delimiters(
                    arg_index,
                    &pair.0,
                    &pair.1,
                    *node,
                    ContentMode::Text,
                    mode,
                    opening_boundary,
                ),
            (ArgumentKind::Delimited(pair), ArgumentValue::OperatorNameContent(node))
            | (ArgumentKind::Paired(pair), ArgumentValue::OperatorNameContent(node)) => self
                .emit_operator_name_between_delimiters(
                    arg_index,
                    &pair.0,
                    &pair.1,
                    *node,
                    mode,
                    opening_boundary,
                ),
            (ArgumentKind::Delimited(pair), value) | (ArgumentKind::Paired(pair), value) => self
                .emit_scalar_between_delimiters(
                    arg_index,
                    &pair.0,
                    &pair.1,
                    value,
                    mode,
                    opening_boundary,
                ),
        }
    }

    /// Emit a content argument wrapped in its matching delimiters.
    ///
    /// `content_mode` is the mode the argument was parsed in (from the
    /// `MathContent` / `TextContent` variant), while `wrapper_mode` controls
    /// boundary spacing around the outer delimiters.
    #[allow(clippy::too_many_arguments)]
    fn emit_argument_content(
        &mut self,
        arg_index: usize,
        child: NodeId,
        content_mode: ContentMode,
        open: &str,
        close: &str,
        wrapper_mode: ContentMode,
        opening_boundary: BoundaryPolicy,
    ) {
        let slot = NodeSlot::Arg(arg_index);
        if open == "["
            && self.argument_needs_protection(
                child,
                content_mode,
                None,
                Token::lexer(close).next().and_then(Result::ok),
                false,
            )
        {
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
            self.emit_wrapped_content(
                slot,
                child,
                wrapper_mode,
                content_mode,
                "{",
                "}",
                BoundaryPolicy::Auto,
            );
            self.writer.emit(
                wrapper_mode,
                AtomKind::Brace,
                FragmentKind::Delimiter,
                FragmentRole::Close,
                Some(slot),
                close,
                self.options,
            );
            return;
        }
        self.emit_wrapped_content(
            slot,
            child,
            wrapper_mode,
            content_mode,
            open,
            close,
            opening_boundary,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_operator_name_argument_content(
        &mut self,
        arg_index: usize,
        child: NodeId,
        open: &str,
        close: &str,
        wrapper_mode: ContentMode,
        opening_boundary: BoundaryPolicy,
    ) {
        let slot = NodeSlot::Arg(arg_index);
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
        let protect = open == "["
            && self.argument_needs_protection(
                child,
                ContentMode::Text,
                None,
                Token::lexer(close).next().and_then(Result::ok),
                true,
            );
        if protect {
            self.emit_operator_name_argument_content(
                arg_index,
                child,
                "{",
                "}",
                wrapper_mode,
                BoundaryPolicy::Auto,
            );
        } else {
            let checkpoint = self.push_slot(slot);
            self.visit_operator_name_content_node(child);
            self.restore_path(checkpoint);
        }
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
    }

    /// Emit a scalar argument value inside delimiters as a single opaque chunk.
    ///
    /// Scalars (dimensions, column specs, etc.) are written directly into the
    /// output buffer to prevent math-mode token spacing from corrupting them
    /// (e.g. `1pt` must not become `1 p t`).
    fn emit_scalar_wrapped(
        &mut self,
        arg_index: usize,
        value: &ArgumentValue,
        open: &str,
        close: &str,
        mode: ContentMode,
        opening_boundary: BoundaryPolicy,
    ) {
        let slot = Some(NodeSlot::Arg(arg_index));
        self.writer.emit_with_boundary(
            mode,
            AtomKind::Brace,
            FragmentKind::Delimiter,
            FragmentRole::Open,
            slot,
            open,
            opening_boundary,
            self.options,
        );
        self.emit_scalar_argument_value(
            arg_index,
            value,
            mode,
            BoundaryPolicy::SuppressOptionalSpace,
        );
        self.writer.emit_with_boundary(
            mode,
            AtomKind::Brace,
            FragmentKind::Delimiter,
            FragmentRole::Close,
            slot,
            close,
            BoundaryPolicy::SuppressOptionalSpace,
            self.options,
        );
    }

    fn emit_until_argument(
        &mut self,
        arg_index: usize,
        close: &Delimiter,
        value: &ArgumentValue,
        mode: ContentMode,
        opening_boundary: BoundaryPolicy,
    ) {
        let slot = NodeSlot::Arg(arg_index);
        if let Some((child, content_mode)) = value.content() {
            self.writer.emit_with_boundary(
                mode,
                AtomKind::Brace,
                FragmentKind::Delimiter,
                FragmentRole::Open,
                Some(slot),
                "{",
                opening_boundary,
                self.options,
            );
            // A TeX delimited parameter strips exactly this protective brace layer.
            // Explicit content groups belong to the argument and must survive.
            let content_mode = if matches!(value, ArgumentValue::OperatorNameContent(_)) {
                ContentMode::Text
            } else {
                content_mode
            };

            let slot_checkpoint = self.push_slot(slot);
            match self.ast.node(child) {
                Node::Group {
                    children,
                    kind: GroupKind::Implicit,
                    ..
                } => {
                    for (index, &child) in children.iter().enumerate() {
                        let child_checkpoint = self.push_child(index);
                        self.visit(child, content_mode);
                        self.restore_path(child_checkpoint);
                    }
                }
                _ => self.visit(child, content_mode),
            }
            self.restore_path(slot_checkpoint);
            self.writer.emit_with_semantic_mode(
                EmissionModes::new(content_mode, mode),
                AtomKind::Brace,
                FragmentKind::Delimiter,
                FragmentRole::Close,
                Some(slot),
                "}",
                BoundaryPolicy::Auto,
                self.options,
            );
        } else {
            self.emit_scalar_wrapped(arg_index, value, "{", "}", mode, opening_boundary);
        }
        self.emit_delimiter_with_boundary(
            close,
            mode,
            mode,
            FragmentRole::Close,
            Some(slot),
            BoundaryPolicy::SuppressOptionalSpace,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_recorded_delimiters(
        &mut self,
        arg_index: usize,
        open: &Delimiter,
        close: &Delimiter,
        node: NodeId,
        content_mode: ContentMode,
        wrapper_mode: ContentMode,
        opening_boundary: BoundaryPolicy,
    ) {
        let slot = NodeSlot::Arg(arg_index);
        self.emit_delimiter_with_boundary(
            open,
            content_mode,
            wrapper_mode,
            FragmentRole::Open,
            Some(slot),
            opening_boundary,
        );
        if self.argument_needs_protection(
            node,
            content_mode,
            delimiter_token(open),
            delimiter_token(close),
            false,
        ) {
            self.emit_wrapped_content(
                slot,
                node,
                wrapper_mode,
                content_mode,
                "{",
                "}",
                BoundaryPolicy::Auto,
            );
        } else {
            let checkpoint = self.push_slot(slot);
            self.visit_argument_content_node(node, content_mode);
            self.restore_path(checkpoint);
        }
        self.emit_delimiter_with_boundary(
            close,
            content_mode,
            wrapper_mode,
            FragmentRole::Close,
            Some(slot),
            BoundaryPolicy::Auto,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_operator_name_between_delimiters(
        &mut self,
        arg_index: usize,
        open: &Delimiter,
        close: &Delimiter,
        node: NodeId,
        mode: ContentMode,
        opening_boundary: BoundaryPolicy,
    ) {
        let slot = NodeSlot::Arg(arg_index);
        self.emit_delimiter_with_boundary(
            open,
            mode,
            mode,
            FragmentRole::Open,
            Some(slot),
            opening_boundary,
        );
        if self.argument_needs_protection(
            node,
            ContentMode::Text,
            delimiter_token(open),
            delimiter_token(close),
            true,
        ) {
            self.emit_operator_name_argument_content(
                arg_index,
                node,
                "{",
                "}",
                mode,
                BoundaryPolicy::Auto,
            );
        } else {
            let checkpoint = self.push_slot(slot);
            self.visit_operator_name_content_node(node);
            self.restore_path(checkpoint);
        }
        self.emit_delimiter_with_boundary(
            close,
            mode,
            mode,
            FragmentRole::Close,
            Some(slot),
            BoundaryPolicy::SuppressOptionalSpace,
        );
    }

    pub(super) fn visit_operator_name_content_node(&mut self, node: NodeId) {
        match self.ast.node(node) {
            Node::Group {
                children,
                kind: GroupKind::Explicit | GroupKind::Implicit,
                ..
            } => {
                for (index, &child) in children.iter().enumerate() {
                    let checkpoint = self.push_child(index);
                    self.visit(child, ContentMode::Text);
                    self.restore_path(checkpoint);
                }
            }
            _ => self.visit(node, ContentMode::Text),
        }
    }

    fn emit_scalar_between_delimiters(
        &mut self,
        arg_index: usize,
        open: &Delimiter,
        close: &Delimiter,
        value: &ArgumentValue,
        mode: ContentMode,
        opening_boundary: BoundaryPolicy,
    ) {
        let slot = Some(NodeSlot::Arg(arg_index));
        self.emit_delimiter_with_boundary(
            open,
            mode,
            mode,
            FragmentRole::Open,
            slot,
            opening_boundary,
        );
        self.emit_scalar_argument_value(arg_index, value, mode, BoundaryPolicy::Auto);
        self.emit_delimiter(close, mode, FragmentRole::Close, slot);
    }

    fn emit_scalar_argument_value(
        &mut self,
        arg_index: usize,
        value: &ArgumentValue,
        mode: ContentMode,
        boundary: BoundaryPolicy,
    ) {
        let slot = Some(NodeSlot::Arg(arg_index));
        match value {
            ArgumentValue::Delimiter(delimiter) => self.emit_delimiter_atom(
                delimiter,
                EmissionModes::same(mode),
                AtomKind::RawFragment,
                FragmentKind::Raw,
                FragmentRole::Delimiter,
                slot,
                boundary,
            ),
            ArgumentValue::CSName(name)
            | ArgumentValue::ControlSequence(name)
            | ArgumentValue::Dimension(name)
            | ArgumentValue::Integer(name)
            | ArgumentValue::Real(name)
            | ArgumentValue::KeyVal(name)
            | ArgumentValue::Column(name) => self.writer.emit_with_boundary(
                mode,
                AtomKind::RawFragment,
                FragmentKind::Raw,
                FragmentRole::Value,
                slot,
                name,
                boundary,
                self.options,
            ),
            ArgumentValue::Boolean(_) => {
                unreachable!("boolean values are only valid in star slots")
            }
            ArgumentValue::MathContent(_)
            | ArgumentValue::TextContent(_)
            | ArgumentValue::OperatorNameContent(_) => {
                unreachable!("content variants must be serialized as child nodes")
            }
        }
    }

    pub(super) fn emit_delimiter(
        &mut self,
        delimiter: &Delimiter,
        mode: ContentMode,
        role: FragmentRole,
        slot: Option<NodeSlot>,
    ) {
        self.emit_delimiter_with_boundary(delimiter, mode, mode, role, slot, BoundaryPolicy::Auto);
    }

    fn emit_delimiter_with_boundary(
        &mut self,
        delimiter: &Delimiter,
        spacing_mode: ContentMode,
        semantic_mode: ContentMode,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        boundary: BoundaryPolicy,
    ) {
        self.emit_delimiter_atom(
            delimiter,
            EmissionModes::new(spacing_mode, semantic_mode),
            AtomKind::DelimiterToken,
            FragmentKind::Delimiter,
            role,
            slot,
            boundary,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_delimiter_atom(
        &mut self,
        delimiter: &Delimiter,
        modes: EmissionModes,
        spacing_kind: AtomKind,
        public_kind: FragmentKind,
        role: FragmentRole,
        slot: Option<NodeSlot>,
        boundary: BoundaryPolicy,
    ) {
        match delimiter {
            Delimiter::None => self.writer.emit_with_semantic_mode(
                modes,
                spacing_kind,
                public_kind,
                role,
                slot,
                ".",
                boundary,
                self.options,
            ),
            Delimiter::Char(ch) => {
                let mut buf = [0u8; 4];
                self.writer.emit_with_semantic_mode(
                    modes,
                    spacing_kind,
                    public_kind,
                    role,
                    slot,
                    ch.encode_utf8(&mut buf),
                    boundary,
                    self.options,
                );
            }
            Delimiter::Control(name) => self.writer.emit_backslash_prefixed(
                modes,
                spacing_kind,
                public_kind,
                role,
                slot,
                name,
                boundary,
                self.options,
            ),
        }
    }

    /// Visit content inside a `Delimited` / `Paired` argument, unwrapping
    /// any top-level brace group to avoid redundant nesting.
    pub(super) fn visit_argument_content_node(&mut self, node: NodeId, mode: ContentMode) {
        match self.ast.node(node) {
            Node::Group {
                children,
                kind: GroupKind::Explicit | GroupKind::Implicit,
                mode: child_mode,
            } => {
                for (index, &child) in children.iter().enumerate() {
                    let checkpoint = self.push_child(index);
                    self.visit(child, *child_mode);
                    self.restore_path(checkpoint);
                }
            }
            _ => self.visit(node, mode),
        }
    }
}
