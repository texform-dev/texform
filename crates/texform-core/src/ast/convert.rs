//! Bidirectional conversion between [`SyntaxNode`] and [`Ast`].

use texform_interface::syntax_node::{self, SyntaxNode};

use super::arena::{Ast, CompactParentLink};
use super::types::{
    Argument, ArgumentKind, ArgumentSlot, ArgumentValue, AstStr, Delimiter, GroupKind, Node,
    NodeId, Slot, ThinArgs,
};

impl Ast {
    /// Convert a parsed [`SyntaxNode`] tree into a mutable [`Ast`].
    ///
    /// Conversion preserves shape:
    ///
    /// - content argument variants are converted directly to the referenced node
    /// - single-node content is not wrapped in an implicit group
    /// - `Delimiter::Control(&'static str)` becomes [`Delimiter::Control`] with
    ///   owned `String` data
    /// - [`SyntaxNode::Error`] is preserved losslessly as [`Node::Error`]; the
    ///   resulting tree is structurally valid but semantically incomplete
    ///
    /// # Panics
    ///
    /// Panics if the converted tree violates AST invariants, such as an
    /// environment body that is not a group.
    pub fn from_syntax_root(node: &SyntaxNode) -> Self {
        let SyntaxNode::Root { mode, children } = node else {
            panic!("Ast::from_syntax_root expects SyntaxNode::Root");
        };

        let estimated = (children.len() * 2 + 8).min(4096);
        let mut ast = Self::with_capacity_and_mode(estimated, *mode);
        let root = ast.root;
        let mut converted_children = Vec::with_capacity(children.len());
        for (index, child) in children.iter().enumerate() {
            let child_id = ast.convert_syntax_node(child);
            ast.parents[child_id.index()] =
                Some(CompactParentLink::new(root, Slot::GroupChild(index)));
            converted_children.push(child_id);
        }
        if let Node::Root { children: dst, .. } = &mut ast.slots[root.index()].node {
            *dst = converted_children;
        }

        // `assert_invariants` is an O(n * branching) structural sanity check.
        // The freshly converted tree is correct by construction, and external
        // input is already rejected by `Document::validate_syntax` before this
        // point, so the full sweep is a debug-only contract check — running it
        // on every parse made long, wide formulas quadratic in release.
        if cfg!(debug_assertions) {
            ast.assert_invariants();
        }
        ast
    }

    /// Convert this AST back into a [`SyntaxNode`] tree.
    pub fn to_syntax_root(&self) -> SyntaxNode {
        let Node::Root { children, mode } = self.node(self.root) else {
            unreachable!("root must be a Root node");
        };
        SyntaxNode::Root {
            mode: *mode,
            children: children
                .iter()
                .map(|child| self.to_syntax_node(*child))
                .collect(),
        }
    }

    fn to_syntax_node(&self, id: NodeId) -> SyntaxNode {
        match self.node(id) {
            Node::Root { .. } => unreachable!("nested Root is impossible"),
            Node::Group {
                children,
                kind,
                mode,
            } => SyntaxNode::Group {
                mode: *mode,
                kind: self.to_syntax_group_kind(kind),
                children: children
                    .iter()
                    .map(|child| self.to_syntax_node(*child))
                    .collect(),
            },
            Node::Command { name, args, known } => SyntaxNode::Command {
                name: name.as_str().to_owned(),
                args: args
                    .iter()
                    .map(|slot| self.to_syntax_arg_slot(slot))
                    .collect(),
                known: *known,
            },
            Node::Infix {
                name,
                args,
                left,
                right,
            } => SyntaxNode::Infix {
                name: name.as_str().to_owned(),
                args: args
                    .iter()
                    .map(|slot| self.to_syntax_arg_slot(slot))
                    .collect(),
                left: Box::new(self.to_syntax_node(*left)),
                right: Box::new(self.to_syntax_node(*right)),
            },
            Node::Declarative { name, args } => SyntaxNode::Declarative {
                name: name.as_str().to_owned(),
                args: args
                    .iter()
                    .map(|slot| self.to_syntax_arg_slot(slot))
                    .collect(),
            },
            Node::Environment {
                name,
                args,
                known,
                body,
            } => SyntaxNode::Environment {
                name: name.as_str().to_owned(),
                args: args
                    .iter()
                    .map(|slot| self.to_syntax_arg_slot(slot))
                    .collect(),
                known: *known,
                body: Box::new(self.to_syntax_node(*body)),
            },
            Node::Scripted {
                base,
                subscript,
                superscript,
            } => SyntaxNode::Scripted {
                base: Box::new(self.to_syntax_node(*base)),
                subscript: subscript.map(|node| Box::new(self.to_syntax_node(node))),
                superscript: superscript.map(|node| Box::new(self.to_syntax_node(node))),
            },
            Node::Prime { count } => SyntaxNode::Prime { count: *count },
            Node::Text(text) => SyntaxNode::Text(text.as_str().to_owned()),
            Node::Char(ch) => SyntaxNode::Char(*ch),
            Node::ActiveSpace => SyntaxNode::ActiveSpace,
            Node::AlignmentTab => SyntaxNode::AlignmentTab,
            Node::Error { message, snippet } => SyntaxNode::Error {
                message: message.to_string(),
                snippet: snippet.to_string(),
            },
        }
    }

    fn to_syntax_arg_slot(&self, slot: &ArgumentSlot) -> syntax_node::ArgumentSlot {
        slot.as_ref().map(|argument| syntax_node::Argument {
            kind: self.to_syntax_arg_kind(&argument.kind),
            no_leading_space: argument.no_leading_space,
            value: self.to_syntax_arg_value(&argument.value),
        })
    }

    fn to_syntax_arg_kind(&self, kind: &ArgumentKind) -> syntax_node::ArgumentKind {
        match kind {
            ArgumentKind::Mandatory => syntax_node::ArgumentKind::Mandatory,
            ArgumentKind::Optional => syntax_node::ArgumentKind::Optional,
            ArgumentKind::Star => syntax_node::ArgumentKind::Star,
            ArgumentKind::Group => syntax_node::ArgumentKind::Group,
            ArgumentKind::Until(close) => syntax_node::ArgumentKind::Until {
                close: self.to_syntax_delimiter(close),
            },
            ArgumentKind::Delimited(pair) => syntax_node::ArgumentKind::Delimited {
                open: self.to_syntax_delimiter(&pair.0),
                close: self.to_syntax_delimiter(&pair.1),
            },
            ArgumentKind::Paired(pair) => syntax_node::ArgumentKind::Paired {
                open: self.to_syntax_delimiter(&pair.0),
                close: self.to_syntax_delimiter(&pair.1),
            },
        }
    }

    fn to_syntax_arg_value(&self, value: &ArgumentValue) -> syntax_node::ArgumentValue {
        match value {
            ArgumentValue::MathContent(id) => {
                syntax_node::ArgumentValue::MathContent(self.to_syntax_node(*id))
            }
            ArgumentValue::TextContent(id) => {
                syntax_node::ArgumentValue::TextContent(self.to_syntax_node(*id))
            }
            ArgumentValue::OperatorNameContent(id) => {
                syntax_node::ArgumentValue::OperatorNameContent(self.to_syntax_node(*id))
            }
            ArgumentValue::Delimiter(delimiter) => {
                syntax_node::ArgumentValue::Delimiter(self.to_syntax_delimiter(delimiter))
            }
            ArgumentValue::CSName(value) => {
                syntax_node::ArgumentValue::CSName(value.as_str().to_owned())
            }
            ArgumentValue::ControlSequence(value) => {
                syntax_node::ArgumentValue::ControlSequence(value.as_str().to_owned())
            }
            ArgumentValue::Dimension(value) => {
                syntax_node::ArgumentValue::Dimension(value.as_str().to_owned())
            }
            ArgumentValue::Integer(value) => {
                syntax_node::ArgumentValue::Integer(value.as_str().to_owned())
            }
            ArgumentValue::Real(value) => {
                syntax_node::ArgumentValue::Real(value.as_str().to_owned())
            }
            ArgumentValue::KeyVal(value) => {
                syntax_node::ArgumentValue::KeyVal(value.as_str().to_owned())
            }
            ArgumentValue::Column(value) => {
                syntax_node::ArgumentValue::Column(value.as_str().to_owned())
            }
            ArgumentValue::Boolean(value) => syntax_node::ArgumentValue::Boolean(*value),
        }
    }

    fn to_syntax_group_kind(&self, kind: &GroupKind) -> syntax_node::GroupKind {
        match kind {
            GroupKind::Explicit => syntax_node::GroupKind::Explicit,
            GroupKind::Implicit => syntax_node::GroupKind::Implicit,
            GroupKind::Delimited(pair) => syntax_node::GroupKind::Delimited {
                left: self.to_syntax_delimiter(&pair.0),
                right: self.to_syntax_delimiter(&pair.1),
            },
            GroupKind::InlineMath => syntax_node::GroupKind::InlineMath,
        }
    }

    fn to_syntax_delimiter(&self, delimiter: &Delimiter) -> syntax_node::Delimiter {
        match delimiter {
            Delimiter::None => syntax_node::Delimiter::None,
            Delimiter::Char(ch) => syntax_node::Delimiter::Char(*ch),
            Delimiter::Control(name) => syntax_node::Delimiter::Control(Box::leak(
                name.as_str().to_owned().into_boxed_str(),
            )),
        }
    }

    fn convert_syntax_node(&mut self, node: &SyntaxNode) -> NodeId {
        // Conversion constructs child nodes first, then inserts the current
        // node, then wires direct parent links immediately. That keeps the
        // transformation local and avoids a second global rebuild pass over the
        // finished tree.
        let converted_node = match node {
            SyntaxNode::Root { .. } => {
                panic!("Ast::from_syntax_root does not accept nested SyntaxNode::Root")
            }
            SyntaxNode::Group {
                mode,
                kind,
                children,
            } => {
                let mut converted_children = Vec::with_capacity(children.len());
                for child in children {
                    converted_children.push(self.convert_syntax_node(child));
                }
                Node::Group {
                    children: converted_children,
                    kind: Self::convert_group_kind(kind),
                    mode: *mode,
                }
            }
            SyntaxNode::Command { name, args, known } => {
                let mut converted_args = Vec::with_capacity(args.len());
                for slot in args {
                    converted_args.push(self.convert_argument_slot(slot));
                }
                Node::Command {
                    name: AstStr::from(name.as_str()),
                    args: converted_args,
                    known: *known,
                }
            }
            SyntaxNode::Infix {
                name,
                args,
                left,
                right,
            } => {
                let mut converted_args = Vec::with_capacity(args.len());
                for slot in args {
                    converted_args.push(self.convert_argument_slot(slot));
                }
                let left_id = self.convert_syntax_node(left);
                let right_id = self.convert_syntax_node(right);
                Node::Infix {
                    name: AstStr::from(name.as_str()),
                    args: ThinArgs::from_vec(converted_args),
                    left: left_id,
                    right: right_id,
                }
            }
            SyntaxNode::Declarative { name, args } => {
                let mut converted_args = Vec::with_capacity(args.len());
                for slot in args {
                    converted_args.push(self.convert_argument_slot(slot));
                }
                Node::Declarative {
                    name: AstStr::from(name.as_str()),
                    args: converted_args,
                }
            }
            SyntaxNode::Environment {
                name,
                args,
                known,
                body,
            } => {
                let mut converted_args = Vec::with_capacity(args.len());
                for slot in args {
                    converted_args.push(self.convert_argument_slot(slot));
                }
                let body_id = self.convert_syntax_node(body);
                assert!(
                    matches!(self.node(body_id), Node::Group { .. }),
                    "Environment body must convert to a Group node"
                );
                Node::Environment {
                    name: AstStr::from(name.as_str()),
                    args: converted_args.into_boxed_slice(),
                    known: *known,
                    body: body_id,
                }
            }
            SyntaxNode::Scripted {
                base,
                subscript,
                superscript,
            } => {
                let base_id = self.convert_syntax_node(base);
                let sub_id = subscript
                    .as_ref()
                    .map(|node| self.convert_syntax_node(node));
                let sup_id = superscript
                    .as_ref()
                    .map(|node| self.convert_syntax_node(node));
                Node::Scripted {
                    base: base_id,
                    subscript: sub_id,
                    superscript: sup_id,
                }
            }
            SyntaxNode::Error { message, snippet } => Node::Error {
                message: message.as_str().into(),
                snippet: snippet.as_str().into(),
            },
            SyntaxNode::Prime { count } => Node::Prime { count: *count },
            SyntaxNode::Text(text) => Node::Text(AstStr::from(text.as_str())),
            SyntaxNode::Char(ch) => Node::Char(*ch),
            SyntaxNode::ActiveSpace => Node::ActiveSpace,
            SyntaxNode::AlignmentTab => Node::AlignmentTab,
        };

        let id = self.alloc_raw(converted_node, false);
        self.wire_children_parents(id);

        id
    }

    fn convert_argument_slot(&mut self, slot: &syntax_node::ArgumentSlot) -> ArgumentSlot {
        slot.as_ref().map(|arg| Argument {
            kind: Self::convert_argument_kind(arg.kind),
            no_leading_space: arg.no_leading_space,
            value: self.convert_argument_value(&arg.value),
        })
    }

    fn convert_argument_kind(kind: syntax_node::ArgumentKind) -> ArgumentKind {
        match kind {
            syntax_node::ArgumentKind::Mandatory => ArgumentKind::Mandatory,
            syntax_node::ArgumentKind::Optional => ArgumentKind::Optional,
            syntax_node::ArgumentKind::Star => ArgumentKind::Star,
            syntax_node::ArgumentKind::Group => ArgumentKind::Group,
            syntax_node::ArgumentKind::Until { close } => {
                ArgumentKind::Until(Box::new(Self::convert_delimiter(close)))
            }
            syntax_node::ArgumentKind::Delimited { open, close } => {
                ArgumentKind::Delimited(Box::new((
                    Self::convert_delimiter(open),
                    Self::convert_delimiter(close),
                )))
            }
            syntax_node::ArgumentKind::Paired { open, close } => ArgumentKind::Paired(Box::new((
                Self::convert_delimiter(open),
                Self::convert_delimiter(close),
            ))),
        }
    }

    fn convert_argument_value(&mut self, value: &syntax_node::ArgumentValue) -> ArgumentValue {
        match value {
            // Conversion keeps the original shape instead of wrapping single
            // content nodes in an implicit group.
            syntax_node::ArgumentValue::MathContent(node) => {
                ArgumentValue::MathContent(self.convert_syntax_node(node))
            }
            syntax_node::ArgumentValue::TextContent(node) => {
                ArgumentValue::TextContent(self.convert_syntax_node(node))
            }
            syntax_node::ArgumentValue::OperatorNameContent(node) => {
                ArgumentValue::OperatorNameContent(self.convert_syntax_node(node))
            }
            syntax_node::ArgumentValue::Delimiter(delimiter) => {
                ArgumentValue::Delimiter(Self::convert_delimiter(*delimiter))
            }
            syntax_node::ArgumentValue::CSName(name) => {
                ArgumentValue::CSName(AstStr::from(name.as_str()))
            }
            syntax_node::ArgumentValue::ControlSequence(value) => {
                ArgumentValue::ControlSequence(AstStr::from(value.as_str()))
            }
            syntax_node::ArgumentValue::Dimension(value) => {
                ArgumentValue::Dimension(AstStr::from(value.as_str()))
            }
            syntax_node::ArgumentValue::Integer(value) => {
                ArgumentValue::Integer(AstStr::from(value.as_str()))
            }
            syntax_node::ArgumentValue::Real(value) => {
                ArgumentValue::Real(AstStr::from(value.as_str()))
            }
            syntax_node::ArgumentValue::KeyVal(value) => {
                ArgumentValue::KeyVal(AstStr::from(value.as_str()))
            }
            syntax_node::ArgumentValue::Column(value) => {
                ArgumentValue::Column(AstStr::from(value.as_str()))
            }
            syntax_node::ArgumentValue::Boolean(value) => ArgumentValue::Boolean(*value),
        }
    }

    fn convert_group_kind(kind: &syntax_node::GroupKind) -> GroupKind {
        match kind {
            syntax_node::GroupKind::Explicit => GroupKind::Explicit,
            syntax_node::GroupKind::Implicit => GroupKind::Implicit,
            syntax_node::GroupKind::Delimited { left, right } => GroupKind::delimited(
                Self::convert_delimiter(*left),
                Self::convert_delimiter(*right),
            ),
            syntax_node::GroupKind::InlineMath => GroupKind::InlineMath,
        }
    }

    fn convert_delimiter(delimiter: syntax_node::Delimiter) -> Delimiter {
        match delimiter {
            syntax_node::Delimiter::None => Delimiter::None,
            syntax_node::Delimiter::Char(ch) => Delimiter::Char(ch),
            syntax_node::Delimiter::Control(name) => Delimiter::Control(AstStr::from(name)),
        }
    }
}
