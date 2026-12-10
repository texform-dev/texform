//! AST value types, node kinds, and compact node payloads.

use super::NodeName;
use std::num::NonZeroU32;

#[cfg(doc)]
use texform_interface::syntax_node::SyntaxNode;

#[cfg(doc)]
use super::Ast;
use super::arena::{
    AST_FLAG_BRACE_GROUP, AST_FLAG_COMMAND_LIKE, AST_FLAG_DECLARATIVE, AST_FLAG_DELIMITED_GROUP,
    AST_FLAG_OMITTED_SLOT, AST_FLAG_PRIME, AST_FLAG_TEXT,
};

/// Compact inline-first UTF-8 string for AST identifiers and short scalars.
///
/// Strings up to 15 bytes are stored inline inside `EcoString`'s 16-byte layout
/// with zero heap allocation, and longer strings share reference-counted storage.
pub type AstStr = ecow::EcoString;

const _: () = assert!(std::mem::size_of::<AstStr>() == 16);
/// Re-exported content mode shared with parser syntax nodes.
///
/// Keeping a single definition avoids duplicate `Math` / `Text` enums drifting
/// apart across parsing and transform stages.
pub use texform_interface::syntax_node::ContentMode;

/// Returns `true` when an argument slot represents an omitted argument
/// (`None` or an unset star slot).
#[inline]
pub fn arg_slot_is_omitted(slot: &ArgumentSlot) -> bool {
    match slot {
        None => true,
        Some(arg) => arg.kind == ArgumentKind::Star && arg.value == ArgumentValue::Boolean(false),
    }
}

#[inline]
pub(super) fn node_summary_flags(node: &Node) -> u16 {
    let (base, args): (u16, &[ArgumentSlot]) = match node {
        Node::Text(_) => return AST_FLAG_TEXT,
        Node::Prime { .. } => return AST_FLAG_PRIME,
        Node::Group {
            kind: GroupKind::Explicit | GroupKind::Implicit,
            ..
        } => return AST_FLAG_BRACE_GROUP,
        Node::Group {
            kind: GroupKind::Delimited(_),
            ..
        } => return AST_FLAG_DELIMITED_GROUP,
        Node::Infix { .. }
        | Node::Command { known: false, .. }
        | Node::Environment { known: false, .. } => return AST_FLAG_COMMAND_LIKE,
        Node::Command { args, .. } => (AST_FLAG_COMMAND_LIKE, args),
        Node::Environment { args, .. } => (AST_FLAG_COMMAND_LIKE, args),
        Node::Declarative { args, .. } => (AST_FLAG_DECLARATIVE | AST_FLAG_COMMAND_LIKE, args),
        Node::Char(_)
        | Node::ActiveSpace
        | Node::AlignmentTab
        | Node::Scripted { .. }
        | Node::Error { .. }
        | Node::Root { .. }
        | Node::Group { .. } => return 0,
    };
    if args.last().is_some_and(arg_slot_is_omitted) {
        base | AST_FLAG_OMITTED_SLOT
    } else {
        base
    }
}

/// Stable arena key for a node owned by [`Ast`].
///
/// Uses a dense `u32` slot index paired with a `NonZeroU32` generation counter
/// so `Option<NodeId>` stays 8 bytes via niche optimization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId {
    pub(super) index: u32,
    pub(super) version: NonZeroU32,
}

impl NodeId {
    /// Dense slot index within the owning [`Ast`] arena.
    #[inline(always)]
    pub fn index(self) -> usize {
        self.index as usize
    }

    #[inline(always)]
    pub(crate) fn version(self) -> NonZeroU32 {
        self.version
    }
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
    /// Control-sequence delimiter such as `\langle` or `\rbrace`
    Control(AstStr),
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
    Delimited(Box<(Delimiter, Delimiter)>),
    /// Inline math segment inside text mode: `$...$`
    InlineMath,
}

impl GroupKind {
    /// Construct a [`GroupKind::Delimited`] variant.
    #[inline]
    pub fn delimited(left: Delimiter, right: Delimiter) -> Self {
        Self::Delimited(Box::new((left, right)))
    }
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
    Until(Box<Delimiter>),
    /// Delimited argument with a matched open / close pair
    Delimited(Box<(Delimiter, Delimiter)>),
    /// Paired-candidate argument that records the matched delimiters
    Paired(Box<(Delimiter, Delimiter)>),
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
    CSName(AstStr),
    /// One control sequence including its leading backslash
    ControlSequence(AstStr),
    /// Raw dimension string
    Dimension(AstStr),
    /// Raw integer string
    Integer(AstStr),
    /// Raw unitless decimal string
    Real(AstStr),
    /// Raw key-value string
    KeyVal(AstStr),
    /// Parsed column specification
    Column(AstStr),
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

/// 8-byte optional argument list used on [`Node::Infix`] so `Node` stays 48 bytes.
///
/// Empty argument lists (the common case for `\over`, `\atop`, `\choose`) require
/// zero heap allocation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::box_collection)]
pub struct ThinArgs(Option<Box<Vec<ArgumentSlot>>>);

impl ThinArgs {
    #[inline]
    pub const fn new() -> Self {
        Self(None)
    }

    #[inline]
    pub fn from_vec(args: Vec<ArgumentSlot>) -> Self {
        if args.is_empty() {
            Self(None)
        } else {
            Self(Some(Box::new(args)))
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[ArgumentSlot] {
        match &self.0 {
            Some(vec) => vec.as_slice(),
            None => &[],
        }
    }

    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [ArgumentSlot] {
        match &mut self.0 {
            Some(vec) => vec.as_mut_slice(),
            None => &mut [],
        }
    }
}

impl std::ops::Deref for ThinArgs {
    type Target = [ArgumentSlot];

    #[inline]
    fn deref(&self) -> &[ArgumentSlot] {
        self.as_slice()
    }
}

impl std::ops::DerefMut for ThinArgs {
    #[inline]
    fn deref_mut(&mut self) -> &mut [ArgumentSlot] {
        self.as_mut_slice()
    }
}

impl From<Vec<ArgumentSlot>> for ThinArgs {
    #[inline]
    fn from(args: Vec<ArgumentSlot>) -> Self {
        Self::from_vec(args)
    }
}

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
        name: NodeName,
        /// Slots defined by the matched command spec
        args: Vec<ArgumentSlot>,
        /// Whether this name is present in the knowledge base.
        known: bool,
    },
    /// Infix command with explicit left and right operands.
    Infix {
        /// Command name without leading backslash
        name: NodeName,
        /// Additional argument slots owned by the infix node
        args: ThinArgs,
        /// Left operand subtree
        left: NodeId,
        /// Right operand subtree
        right: NodeId,
    },
    /// Declarative command with explicit argument slots.
    Declarative {
        /// Command name without leading backslash
        name: NodeName,
        /// Additional argument slots owned by the declarative node
        args: Vec<ArgumentSlot>,
    },
    /// Environment node whose body must always be a group.
    Environment {
        /// Environment name without `begin` / `end`
        name: NodeName,
        /// Parsed argument slots attached to the environment
        args: Box<[ArgumentSlot]>,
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
    Text(AstStr),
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
        message: Box<str>,
        /// Verbatim source slice the parser failed to interpret.
        snippet: Box<str>,
    },
}

const _: () = {
    assert!(std::mem::size_of::<Delimiter>() <= 24);
    assert!(std::mem::size_of::<GroupKind>() <= 16);
    assert!(std::mem::size_of::<ArgumentKind>() <= 16);
    assert!(std::mem::size_of::<Argument>() <= 48);
    assert!(std::mem::size_of::<Node>() <= 48);
};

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
            Node::Command { args, .. } | Node::Declarative { args, .. } => args,
            Node::Infix { args, .. } => args,
            Node::Environment { args, .. } => args,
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
                Node::Command { args, .. } | Node::Declarative { args, .. },
                Slot::Argument(index),
            ) => Self::arg_slot_child_mut(args.as_mut_slice(), index),
            (Node::Infix { args, .. }, Slot::Argument(index)) => {
                Self::arg_slot_child_mut(args.as_mut_slice(), index)
            }
            (Node::Environment { args, .. }, Slot::Argument(index)) => {
                Self::arg_slot_child_mut(args, index)
            }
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

    fn arg_slot_child_mut(args: &mut [ArgumentSlot], index: usize) -> &mut NodeId {
        match args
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
        }
    }
}
