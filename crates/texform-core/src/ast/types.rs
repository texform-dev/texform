//! AST value types, node kinds, and node payloads.

use slotmap::new_key_type;
#[cfg(doc)]
use texform_interface::syntax_node::SyntaxNode;

#[cfg(doc)]
use super::Ast;

/// Re-exported content mode shared with parser syntax nodes.
///
/// Keeping a single definition avoids duplicate `Math` / `Text` enums drifting
/// apart across parsing and transform stages.
pub use texform_interface::syntax_node::ContentMode;

new_key_type! {
    /// Stable arena key for a node owned by [`Ast`].
    pub struct NodeId;
}

/// Upward edge metadata for a node that is currently attached to a parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParentLink {
    /// Parent node that owns the child.
    pub parent: NodeId,
    /// Concrete position occupied by the child within the parent.
    pub slot: Slot,
}

/// The direct attachment site a child occupies in its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Child at an index inside [`Node::Root::children`] / [`Node::Group::children`]
    GroupChild(usize),
    /// Content argument stored in an argument list slot
    Argument(usize),
    /// Base child of [`Node::Scripted`]
    ScriptBase,
    /// Subscript child of [`Node::Scripted`]
    ScriptSub,
    /// Superscript child of [`Node::Scripted`]
    ScriptSup,
    /// Left operand of [`Node::Infix`]
    InfixLeft,
    /// Right operand of [`Node::Infix`]
    InfixRight,
    /// Body child of [`Node::Environment`]
    EnvBody,
}

/// Cheap node discriminant for queries that do not need full pattern matching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// Document root holding the top-level children and parse mode.
    Root,
    /// Grouping node holding ordered children, e.g. a brace or delimited group.
    Group,
    /// Prefix command with argument slots.
    Command,
    /// Infix command with explicit left and right operands, e.g. `\over`.
    Infix,
    /// Declarative command that affects following content rather than taking
    /// operands.
    Declarative,
    /// Environment whose body is always a group.
    Environment,
    /// Base expression carrying an optional subscript and superscript.
    Scripted,
    /// Consecutive math prime symbols; `Scripted` represents superscript binding.
    Prime,
    /// Text-mode text chunk.
    Text,
    /// Single character leaf.
    Char,
    /// Active `~` space leaf.
    ActiveSpace,
    /// Alignment tab `&` separating cells in alignment environments.
    AlignmentTab,
    /// Parser-produced error placeholder; see [`Node::Error`].
    Error,
}

/// Delimiter value used by groups and argument kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delimiter {
    /// No delimiter, corresponding to `.` in LaTeX
    None,
    /// Single-character delimiter such as `(`, `)` or `|`
    Char(char),
    // The AST keeps this owned so future transforms are not restricted to
    // interned or static control names.
    /// Control-sequence delimiter such as `\langle` or `\rbrace`
    ///
    /// This is intentionally owned `String` data even though the parser stores
    /// `&'static str`, because transforms may synthesize non-static names.
    Control(String),
}

/// Grouping form and construction history.
///
/// Explicit and Implicit brace groups have identical semantics. A brace group
/// directly occupying a content slot owns that slot's braces; extra user braces
/// are child groups. Parsing a single brace-group argument therefore retains an
/// implicit container. Delimited argument protection is syntax, not a tree node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// Explicit brace group: `{...}`
    Explicit,
    /// Implicit synthetic group used by normalization or parser folding
    Implicit,
    /// Delimited group such as `\left( ... \right)`
    Delimited { left: Delimiter, right: Delimiter },
    /// Inline math segment inside text mode: `$...$`
    InlineMath,
}

/// Argument slot kind preserved from xparse-aware parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgumentKind {
    /// Standard mandatory argument
    Mandatory,
    /// Standard optional bracket argument
    Optional,
    /// Boolean star slot
    Star,
    /// Required braced-group form
    Group,
    /// Required argument ending at a control-word terminator (`u{\name}`)
    Until { close: Delimiter },
    /// Delimited argument with a matched open / close pair
    Delimited { open: Delimiter, close: Delimiter },
    /// Paired-candidate argument that records the matched delimiters
    Paired { open: Delimiter, close: Delimiter },
}

/// Parsed argument payload.
///
/// Only content-carrying argument variants contribute a tree edge. All scalar variants
/// are stored inline on the owning node and are skipped by tree traversal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgumentValue {
    /// Child subtree used as math-mode argument content
    MathContent(NodeId),
    /// Child subtree used as text-mode argument content
    TextContent(NodeId),
    /// Child subtree used as operator-name argument content
    OperatorNameContent(NodeId),
    /// Parsed delimiter value
    Delimiter(Delimiter),
    /// Name without control sequences, such as a label key or color name
    CSName(String),
    /// One control sequence including its leading backslash
    ControlSequence(String),
    /// Raw dimension string
    Dimension(String),
    /// Raw integer string
    Integer(String),
    /// Raw unitless decimal string
    Real(String),
    /// Raw key-value string
    KeyVal(String),
    /// Parsed column specification
    Column(String),
    /// Boolean value, primarily used for star slots
    Boolean(bool),
}

/// Parsed command or environment argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Argument {
    /// Slot kind recorded by the parser
    pub kind: ArgumentKind,
    /// Whether the source argspec required this slot to be adjacent to the previous token
    pub no_leading_space: bool,
    /// Parsed value stored in the slot
    pub value: ArgumentValue,
}

impl Argument {
    pub fn from_value(kind: ArgumentKind, value: ArgumentValue) -> Self {
        Self {
            kind,
            no_leading_space: false,
            value,
        }
    }
}

impl ArgumentValue {
    /// The content child and the mode it is read in, for content-carrying values.
    pub fn content(&self) -> Option<(NodeId, ContentMode)> {
        match self {
            ArgumentValue::MathContent(id) | ArgumentValue::OperatorNameContent(id) => {
                Some((*id, ContentMode::Math))
            }
            ArgumentValue::TextContent(id) => Some((*id, ContentMode::Text)),
            _ => None,
        }
    }
}

/// Optional argument slot in a command or environment signature.
///
/// `None` means the slot exists in the spec but was not supplied in source.
pub type ArgumentSlot = Option<Argument>;

/// Mutable AST node stored inside [`Ast`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// Main document root containing top-level children and parse mode.
    Root {
        /// Ordered direct children of the root
        children: Vec<NodeId>,
        /// Content mode used to parse the formula
        mode: ContentMode,
    },
    /// Group node containing ordered children and mode metadata.
    Group {
        /// Ordered direct children of the group
        children: Vec<NodeId>,
        /// Source-level grouping form
        kind: GroupKind,
        /// Content mode used to parse the group
        mode: ContentMode,
    },
    /// Prefix command with argument slots.
    Command {
        /// Command name without leading backslash
        name: String,
        /// Slots defined by the matched command spec
        args: Vec<ArgumentSlot>,
        /// Whether this name is present in the knowledge base.
        known: bool,
    },
    /// Infix command with explicit left and right operands.
    Infix {
        /// Command name without leading backslash
        name: String,
        /// Additional argument slots owned by the infix node
        args: Vec<ArgumentSlot>,
        /// Left operand subtree
        left: NodeId,
        /// Right operand subtree
        right: NodeId,
    },
    /// Declarative command with explicit argument slots.
    Declarative {
        /// Command name without leading backslash
        name: String,
        /// Additional argument slots owned by the declarative node
        args: Vec<ArgumentSlot>,
    },
    /// Environment node whose body must always be a group.
    Environment {
        /// Environment name without `begin` / `end`
        name: String,
        /// Parsed argument slots attached to the environment
        args: Vec<ArgumentSlot>,
        /// Whether this name is present in the knowledge base.
        known: bool,
        /// Environment body subtree. Must be a [`Node::Group`]
        body: NodeId,
    },
    /// Scripted expression such as `x_i^2`.
    Scripted {
        /// Base expression
        base: NodeId,
        /// Optional subscript subtree
        subscript: Option<NodeId>,
        /// Optional superscript subtree
        superscript: Option<NodeId>,
    },
    /// Consecutive math prime symbols; `Scripted` represents superscript binding.
    Prime {
        /// Number of consecutive prime symbols. Must be greater than zero.
        count: usize,
    },
    /// Text-mode text chunk
    Text(String),
    /// Single character node
    Char(char),
    /// Active `~` space node
    ActiveSpace,
    /// Unescaped alignment tab `&` (catcode 4).
    ///
    /// A literal ampersand written as `\&` is a [`Node::Char`] instead.
    AlignmentTab,
    /// Parser-produced error placeholder, mirroring
    /// [`SyntaxNode::Error`].
    ///
    /// `Error` is a first-class structural leaf: a tree containing `Error`
    /// nodes is still structurally valid. Semantic completeness (the absence of
    /// `Error` nodes) is a separate property, not a structural invariant.
    /// `Error` carries the original recovery message and the source snippet so
    /// serialization can round-trip it losslessly.
    Error {
        /// Human-readable recovery message captured by the parser.
        message: String,
        /// Verbatim source slice the parser failed to interpret.
        snippet: String,
    },
}

impl Node {
    /// Return the lightweight discriminant for this node.
    pub const fn kind(&self) -> NodeKind {
        match self {
            Node::Root { .. } => NodeKind::Root,
            Node::Group { .. } => NodeKind::Group,
            Node::Command { .. } => NodeKind::Command,
            Node::Infix { .. } => NodeKind::Infix,
            Node::Declarative { .. } => NodeKind::Declarative,
            Node::Environment { .. } => NodeKind::Environment,
            Node::Scripted { .. } => NodeKind::Scripted,
            Node::Prime { .. } => NodeKind::Prime,
            Node::Text(_) => NodeKind::Text,
            Node::Char(_) => NodeKind::Char,
            Node::ActiveSpace => NodeKind::ActiveSpace,
            Node::AlignmentTab => NodeKind::AlignmentTab,
            Node::Error { .. } => NodeKind::Error,
        }
    }

    /// Content mode of a root or group node.
    pub fn content_mode(&self) -> Option<ContentMode> {
        match self {
            Node::Root { mode, .. } | Node::Group { mode, .. } => Some(*mode),
            _ => None,
        }
    }

    /// Argument slots of a command-like node; other kinds have none.
    pub fn arg_slots(&self) -> &[ArgumentSlot] {
        match self {
            Node::Command { args, .. }
            | Node::Infix { args, .. }
            | Node::Declarative { args, .. }
            | Node::Environment { args, .. } => args,
            _ => &[],
        }
    }

    /// Mutable reference to the child stored in `slot`.
    ///
    /// # Panics
    ///
    /// Panics if this node has no child in `slot`.
    pub fn child_mut(&mut self, slot: Slot) -> &mut NodeId {
        match (self, slot) {
            (
                Node::Root { children, .. } | Node::Group { children, .. },
                Slot::GroupChild(index),
            ) => &mut children[index],
            (
                Node::Command { args, .. }
                | Node::Infix { args, .. }
                | Node::Declarative { args, .. }
                | Node::Environment { args, .. },
                Slot::Argument(index),
            ) => match args
                .get_mut(index)
                .and_then(Option::as_mut)
                .map(|arg| &mut arg.value)
            {
                Some(
                    ArgumentValue::MathContent(child)
                    | ArgumentValue::TextContent(child)
                    | ArgumentValue::OperatorNameContent(child),
                ) => child,
                _ => panic!("Argument slot is not content"),
            },
            (Node::Scripted { base, .. }, Slot::ScriptBase) => base,
            (
                Node::Scripted {
                    subscript: Some(child),
                    ..
                },
                Slot::ScriptSub,
            )
            | (
                Node::Scripted {
                    superscript: Some(child),
                    ..
                },
                Slot::ScriptSup,
            ) => child,
            (Node::Infix { left, .. }, Slot::InfixLeft) => left,
            (Node::Infix { right, .. }, Slot::InfixRight) => right,
            (Node::Environment { body, .. }, Slot::EnvBody) => body,
            _ => panic!("Node has no child in this slot"),
        }
    }
}
