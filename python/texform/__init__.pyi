from typing import Any, Literal, TypeAlias, TypedDict

from typing_extensions import NotRequired, Unpack

TransformProfile = Literal["authoring", "faithful", "corpus", "equiv"]
"""Normalization profile name: ``"authoring"``, ``"faithful"``, ``"corpus"``, or ``"equiv"``."""
RuleLevel = Literal["authoring", "faithful", "corpus", "equiv"]
"""The first profile that accepts a rewrite rule's output as a suitable product."""
RuntimeContentMode = Literal["math", "text"]
"""Runtime content mode reported by the tree API: ``"math"`` or ``"text"``."""
ParseDiagnosticKind = Literal[
    "ambiguous-infix",
    "argument-validation",
    "command-mode-error",
    "comment-truncated-argument",
    "duplicate-script",
    "environment-mode-error",
    "environment-name-mismatch",
    "invalid-character",
    "left-right-delimiter",
    "max-group-depth-exceeded",
    "max-recursion-depth-exceeded",
    "missing-script-operand",
    "text-script-error",
    "unclosed-environment",
    "unclosed-group",
    "unclosed-inline-math",
    "unexpected-math-shift",
    "unexpected-token",
    "unknown-command",
    "unknown-environment",
]
"""Category of a parse diagnostic, such as ``"unknown-command"`` or ``"argument-validation"``."""
NodeKind = Literal[
    "Root",
    "Group",
    "Command",
    "Infix",
    "Declarative",
    "Environment",
    "Scripted",
    "Prime",
    "Text",
    "Char",
    "ActiveSpace",
    "AlignmentTab",
    "Error",
]
"""Node kind as reported by ``Node.kind()``. Python uses PascalCase (``"Root"``, ``"Command"``, ``"ActiveSpace"``)."""


class CommandItem(TypedDict):
    """A custom command injected into parser knowledge.

    Attributes:
        target: Discriminator; always ``"command"``.
        name: Command name without the leading backslash.
        kind: Syntactic role: ``"prefix"``, ``"infix"``, or ``"declarative"``.
        allowed_mode: Modes in which the command is valid: ``"math"``, ``"text"``,
            or ``"both"``.
        argspec: xparse-style argument specification, such as ``"m m"`` or
            ``"o m"``.
        tags: Optional free-form classification tags carried into the knowledge
            entry.
    """

    target: Literal["command"]
    name: str
    kind: Literal["prefix", "infix", "declarative"]
    allowed_mode: Literal["math", "text", "both"]
    argspec: str
    tags: NotRequired[list[str]]


class EnvironmentItem(TypedDict):
    """A custom environment injected into parser knowledge.

    Attributes:
        target: Discriminator; always ``"environment"``.
        name: Environment name as written in ``\\begin{...}``.
        allowed_mode: Modes in which the environment may appear.
        body_mode: Content mode of the environment body (``"math"`` or ``"text"``).
        argspec: xparse-style argument specification for the environment header.
        tags: Optional free-form classification tags.
    """

    target: Literal["environment"]
    name: str
    allowed_mode: Literal["math", "text", "both"]
    body_mode: Literal["math", "text"]
    argspec: str
    tags: NotRequired[list[str]]


class DelimiterItem(TypedDict):
    """A custom delimiter control injected into parser knowledge.

    Attributes:
        target: Discriminator; always ``"delimiter"``.
        name: Delimiter-control name without the leading backslash (for example
            ``"langle"``).
    """

    target: Literal["delimiter"]
    name: str


ContextItem: TypeAlias = CommandItem | EnvironmentItem | DelimiterItem
"""A knowledge-injection item: a command, environment, or delimiter-control dict."""
SyntaxNode: TypeAlias = dict[str, Any]
"""Lossless parse snapshot as a plain dict. The tagged-union shape is documented on the TypeScript ``SyntaxNode`` type; Python keeps this alias unexpanded."""
Span: TypeAlias = dict[str, int]
"""Half-open UTF-8 byte range ``{"start": int, "end": int}`` into the source."""
FragmentKind = Literal[
    "control_sequence", "character", "delimiter", "text", "raw", "error"
]
"""Semantic category of one serialization fragment."""
FragmentRole = Literal[
    "head",
    "open",
    "close",
    "name",
    "operator",
    "delimiter",
    "value",
    "leaf",
]
"""Syntactic role of one serialization fragment within its emitting AST construct."""
ArgSpecKindType = Literal[
    "content",
    "operatorname",
    "delimiter",
    "csname",
    "controlsequence",
    "dimension",
    "integer",
    "real",
    "keyval",
    "column",
    "star",
]
"""Value kind of one parsed argspec slot (content, delimiter, star, ...)."""
ArgSpecFormType = Literal["standard", "star", "group", "until", "delimited", "paired"]
"""Surface form of one parsed argspec slot (mandatory, optional group, paired, ...)."""


class ParseDiagnostic(TypedDict, total=False):
    """A single parse diagnostic emitted alongside a parse result.

    Diagnostics are a channel separate from ``Error`` placeholder nodes: a
    diagnostic describes something the parser noticed, while an ``Error`` node is
    a recovered fragment in the tree. A tree that ``has_errors()`` always carries
    diagnostics, but the converse does not hold. All fields are optional.

    Attributes:
        kind: The diagnostic category, one of the ``ParseDiagnosticKind`` values
            such as ``"unknown-command"`` or ``"argument-validation"``.
        message: A human-readable description of the problem.
        span: A ``{"start": int, "end": int}`` byte range into the source.
        expected: The tokens that would have been accepted (may be empty).
        found: The token actually found, or absent when not applicable.
        contexts: Nested context dicts describing where the diagnostic arose (may
            be empty).
    """

    kind: ParseDiagnosticKind
    message: str
    span: Span
    expected: list[str]
    found: str
    contexts: list[dict[str, Any]]


class ParseResult(TypedDict):
    """The result of ``Parser.parse``: an optional document plus diagnostics.

    There are exactly three honest states, distinguished by ``document`` and the
    document's ``has_errors()``: a hard failure (``document`` is ``None``), a
    clean parse (a ``Document`` whose ``has_errors()`` is ``False``), and a
    partial parse (a read-only ``Document`` whose ``has_errors()`` is ``True``).
    The parser never fabricates a placeholder tree, and empty input is a clean
    parse rather than ``None``.

    Attributes:
        document: The parsed ``Document``, or ``None`` on a hard failure.
        diagnostics: The diagnostics describing what the parser noticed.

    See Also:
        Parser, Document, ParseDiagnostic
    """

    document: Document | None
    diagnostics: list[ParseDiagnostic]


class NodeSpanEntry(TypedDict):
    """One entry mapping a node identifier to its source byte span.

    Attributes:
        id: The node identifier within the document.
        span: A ``{"start": int, "end": int}`` byte range into the source.
    """

    id: str
    span: Span


class SerializationFragment(TypedDict):
    """One serialization fragment with UTF-8 byte offsets and syntactic provenance.

    ``start_byte`` / ``end_byte`` index the accompanying ``FragmentedLatex.latex``
    string and are UTF-8 byte offsets, not Python code-point indices. Spans do
    not overlap. Empty error snippets emit no fragment.

    Attributes:
        text: The UTF-8 decoding of the byte slice
            ``latex.encode("utf-8")[start_byte:end_byte]``.
        start_byte: Inclusive UTF-8 byte offset into the serialized LaTeX string.
        end_byte: Exclusive UTF-8 byte offset into the serialized LaTeX string.
        kind: Semantic category of the fragment (control sequence, character, ...).
        role: Syntactic role of the fragment within its emitting AST
            construct.
        node_path: Root-relative path of the emitting AST node, always accepted
            by ``Document.node_at``.
        slot: Immediate slot on ``node_path`` that this fragment belongs to, or
            ``None`` for fragments emitted directly by the node itself. Protective
            braces share the same ``(node_path, slot)`` as the slot's outer
            delimiters, so consumers pairing delimiters should use a stack.
        mode: Semantic math/text mode of the fragment, independent of spacing
            policy.
    """

    text: str
    start_byte: int
    end_byte: int
    kind: FragmentKind
    role: FragmentRole
    node_path: str
    slot: NodeSlot | None
    mode: RuntimeContentMode


class FragmentedLatex(TypedDict):
    """Serialized LaTeX and fragments produced by the same serializer traversal.

    Text and fragmented output share one traversal and spacing policy; this is
    not a second lexer pass.

    Attributes:
        latex: The serialized LaTeX string, identical to ``Document.to_latex()``.
        fragments: Ordered, non-overlapping, non-empty fragments. Gaps between
            spans contain serializer-inserted spacing.
    """

    latex: str
    fragments: list[SerializationFragment]


class PackageInfo(TypedDict):
    """Summary of one built-in knowledge package.

    Attributes:
        name: The package identifier accepted by the ``packages`` argument of
            ``KnowledgeBase`` (such as ``"base"`` or ``"ams"``).
        commands: The number of command records in the package.
        environments: The number of environment records in the package.
        characters: The number of character records in the package, such as
            ``\\alpha``.
        delimiters: The number of delimiter records in the package, both control
            sequences such as ``\\langle`` and literal characters such as ``(``.
    """

    name: str
    commands: int
    environments: int
    characters: int
    delimiters: int


class RuleInfo(TypedDict):
    """Summary of one built-in rewrite rule.

    Attributes:
        key: The stable rule key, such as ``"base/over-to-frac"``, accepted by
            the ``disable_rules`` argument of ``TransformEngine``.
        level: The first profile that accepts the rule's output.
        summary: A one-line description of what the rule does.
        enabled_by_packages: Packages that make the rule loadable when any one
            of them is enabled.
    """

    key: str
    level: RuleLevel
    summary: str
    enabled_by_packages: list[str]


class ErrorParts(TypedDict):
    """The decomposed content of an ``Error`` placeholder node.

    Attributes:
        message: The reason the fragment failed to parse.
        snippet: The captured source text, re-emitted verbatim on serialization.
    """

    message: str
    snippet: str


class AttributeFormCounts(TypedDict):
    """Counts of one attribute form, split by carrier.

    Attributes:
        declaratives: Count carried by declarative markup such as ``{\\bf ...}``.
        prefixes: Count carried by prefix commands such as ``\\mathbf{...}``.
    """

    declaratives: int
    prefixes: int


class AttributeStat(TypedDict):
    """Activity for one ``(attr, value)`` pair in LowerAttributes.

    Attributes:
        attr: Stable attribute name, such as ``"math_font"`` or ``"text_size"``.
        value: Stable value token for that attribute.
        consumed: Input forms consumed by the phase.
        redundant: Consumed forms that did not change the emitted attribute state.
        emitted: Canonical forms emitted by the phase.
    """

    attr: str
    value: str
    consumed: AttributeFormCounts
    redundant: AttributeFormCounts
    emitted: AttributeFormCounts


class LowerAttributesReport(TypedDict):
    """The LowerAttributes phase report.

    Attributes:
        attributes: Per-attribute activity, sorted by ``attr`` then ``value``.
        eliminated_empty_segments: Empty attribute segments removed by the phase.
    """

    attributes: list[AttributeStat]
    eliminated_empty_segments: int


class RewriteRuleStat(TypedDict):
    """One rewrite rule's outcome for a single call.

    Attributes:
        key: Stable rule key.
        applied_count: Times the rule applied.
        skipped_count: Times the scheduler matched the rule and ``apply`` returned
            skipped.
    """

    key: str
    applied_count: int
    skipped_count: int


class RewriteReport(TypedDict):
    """The Rewrite phase report.

    Attributes:
        iterations: Fixed-point passes, including the final unchanged convergence
            check. Zero when the phase is disabled or no rules are scheduled.
        rules: Rules that recorded activity, sorted by ``key``.
    """

    iterations: int
    rules: list[RewriteRuleStat]


class FinalizeAstReport(TypedDict):
    """The FinalizeAst phase report.

    Attributes:
        prime_run_merges: Contiguous ``Prime`` runs merged. Each run counts once.
        text_normalizations: Text segments or text argument slots whose content
            changed.
    """

    prime_run_merges: int
    text_normalizations: int


class FlattenGroupsActionCounts(TypedDict):
    """Flatten actions that changed the tree.

    Attributes:
        removed_empty: Empty groups removed.
        replaced_single_child: Groups replaced by their only child.
        inlined_multi_child: Multi-child groups inlined into the parent.
        unwrapped_slot: Slot wrappers removed.
    """

    removed_empty: int
    replaced_single_child: int
    inlined_multi_child: int
    unwrapped_slot: int


class FlattenGroupsGuardCounts(TypedDict):
    """Preserve-guard hits for one FlattenGroups run.

    A hit is the first guard branch reached for a group, plus the scripted-base
    sub-count. ``command_contact_via_scripted_base`` is also included in
    ``command_contact``. These counters are not a partition of preserved groups.

    Attributes:
        unknown_command_arguments: Possible arguments following an unknown command.
        argument_capture: Groups whose removal would let a command before or
            inside them read the next token as an omitted optional or
            delimited argument.
        declarative_scope: Declarative-scope protection.
        script_base: Script-base protection.
        env_body: Environment-body protection.
        infix_scope: Infix-scope protection.
        command_contact: Command-contact protection.
        command_contact_via_scripted_base: Command contact established through a
            scripted base.
        empty_group: Empty-group protection.
        lone_atom_spacing_char: Single spacing-character protection.
        leading_atom_spacing_char: Leading spacing-character protection.
        trailing_atom_spacing_char: Trailing spacing-character protection.
        delimited_pair: Delimited-pair protection.
    """

    unknown_command_arguments: int
    argument_capture: int
    declarative_scope: int
    script_base: int
    env_body: int
    infix_scope: int
    command_contact: int
    command_contact_via_scripted_base: int
    empty_group: int
    lone_atom_spacing_char: int
    leading_atom_spacing_char: int
    trailing_atom_spacing_char: int
    delimited_pair: int


class FlattenGroupsReport(TypedDict):
    """The FlattenGroups phase report.

    Attributes:
        actions: Flatten actions that changed the tree.
        guard_hits: Preserve-guard hits for this call.
    """

    actions: FlattenGroupsActionCounts
    guard_hits: FlattenGroupsGuardCounts


class TransformWarning(TypedDict):
    """An unknown input name whose arguments or scope cannot be guaranteed."""

    kind: Literal["unknown-command", "unknown-environment"]
    name: str
    message: str


class TransformReport(TypedDict):
    """Diagnostic report for one explicit report call.

    Output text and errors follow the ordinary transform contract. Report
    fields, phase divisions, and these counters are diagnostic: they are not
    part of the stable compatibility promise. A disabled phase stays present as
    zeros or an empty list. The Python report uses snake_case; JavaScript
    exposes the same data in camelCase.

    Attributes:
        warnings: Unknown input names, deduplicated and sorted by kind and name.
        lower_attributes: LowerAttributes activity, summed across its two passes.
        rewrite: Rewrite iterations and per-rule outcomes.
        finalize_ast: Prime merges and text normalizations.
        flatten_groups: Flatten actions and guard hits.

    See Also:
        NormalizeReportResult, TransformEngine
    """

    warnings: list[TransformWarning]
    lower_attributes: LowerAttributesReport
    rewrite: RewriteReport
    finalize_ast: FinalizeAstReport
    flatten_groups: FlattenGroupsReport


class NormalizeReportResult(TypedDict):
    """Text plus the diagnostic report from one explicit normalize report call.

    Plain ``normalize`` returns the string directly and does not build this
    object.

    Attributes:
        normalized: The serialized LaTeX string.
        report: The diagnostic transform report for this call.

    See Also:
        TransformReport
    """

    normalized: str
    report: TransformReport


class ParsedArgSpecSlot(TypedDict):
    """One parsed argument slot of an xparse-style specification.

    A presentation-oriented view of the internal argspec model, so tooling can
    consume argspecs without depending on internal crates.

    Attributes:
        required: Whether the argument is mandatory (``True``) or optional.
        no_leading_space: Whether leading whitespace before the argument is
            disallowed.
        nullable: Whether an absent optional argument yields a null value.
        kind: The value kind the slot accepts; a dict with a ``type`` field, one
            of the ``ArgSpecKindType`` values. A ``content`` kind also carries a
            ``mode`` of ``"math"`` or ``"text"``.
        form: The syntactic form the slot takes; a dict with a ``type`` field, one
            of the ``ArgSpecFormType`` values. A ``paired`` form carries a
            ``pairs`` list of open/close delimiter descriptors.

    See Also:
        ValidateArgspecResult
    """

    required: bool
    no_leading_space: bool
    nullable: bool
    kind: dict[str, Any]
    form: dict[str, Any]


class ValidateArgspecResult(TypedDict):
    """The outcome of validating an argspec string with ``validate_argspec``.

    On success, ``valid`` is ``True`` and ``arg_count`` / ``parsed`` describe the
    slots; on failure, ``valid`` is ``False`` and ``error`` carries the reason
    while ``arg_count`` and ``parsed`` are ``None``.

    Attributes:
        valid: Whether the specification string parsed.
        error: The error message when invalid, otherwise ``None``.
        arg_count: The number of argument slots when valid, otherwise ``None``.
        parsed: The per-slot breakdown when valid, otherwise ``None``.

    See Also:
        validate_argspec, ParsedArgSpecSlot
    """

    valid: bool
    error: str | None
    arg_count: int | None
    parsed: list[ParsedArgSpecSlot] | None


DelimiterValue: TypeAlias = str
"""A delimiter string: a character, a backslash-prefixed control, or a dot."""


class GroupKindExplicit(TypedDict):
    """A group written with explicit braces ``{ ... }``.

    Attributes:
        kind: Discriminator; always ``"Explicit"``.
    """

    kind: Literal["Explicit"]


class GroupKindImplicit(TypedDict):
    """A group with no surrounding braces, inferred from structure.

    Attributes:
        kind: Discriminator; always ``"Implicit"``.
    """

    kind: Literal["Implicit"]


class GroupKindDelimited(TypedDict):
    """A group bounded by a delimiter pair, such as ``\\left( ... \\right)``.

    Attributes:
        kind: Discriminator; always ``"Delimited"``.
        left: The opening delimiter value.
        right: The closing delimiter value.
    """

    kind: Literal["Delimited"]
    left: DelimiterValue
    right: DelimiterValue


class GroupKindInlineMath(TypedDict):
    """A group introduced by inline math shift, such as ``$ ... $`` in text mode.

    Attributes:
        kind: Discriminator; always ``"InlineMath"``.
    """

    kind: Literal["InlineMath"]


GroupKindRef: TypeAlias = (
    GroupKindExplicit | GroupKindImplicit | GroupKindDelimited | GroupKindInlineMath
)
"""The kind of a ``Group`` node: explicit, implicit, delimited, or inline-math."""


ArgFormKind = Literal["mandatory", "optional", "star", "group", "until", "delimited", "paired"]
NodeSlotKind = Literal[
    "child", "arg", "script_base", "subscript", "superscript", "infix_left", "infix_right", "env_body"
]


class ArgForm(TypedDict):
    kind: ArgFormKind
    open: NotRequired[str]
    close: NotRequired[str]


class MathArg(TypedDict):
    """A command argument carrying math-mode content.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"Math"``.
        node: The live argument-body ``Node``.
    """

    kind: Literal["Math"]
    node: Node


class TextArg(TypedDict):
    """A command argument carrying text-mode content.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"Text"``.
        node: The live argument-body ``Node``.
    """

    kind: Literal["Text"]
    node: Node


class DelimiterArg(TypedDict):
    """A command argument that is a single delimiter token.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"Delimiter"``.
        value: The delimiter value.
    """

    kind: Literal["Delimiter"]
    value: DelimiterValue


class CSNameArg(TypedDict):
    """A command argument holding a literal string without control sequences, such as a label key, color name, or position letter.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"CSName"``.
        value: The name as written, without a leading backslash.
    """

    kind: Literal["CSName"]
    value: str


class ControlSequenceArg(TypedDict):
    """A command argument that is a single control sequence, such as the name defined by ``\\DeclareMathOperator``.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"ControlSequence"``.
        value: The control sequence including its backslash, such as ``\\abs``; empty for an empty nullable slot.
    """

    kind: Literal["ControlSequence"]
    value: str


class DimensionArg(TypedDict):
    """A command argument that is a TeX dimension, such as ``2pt`` or
    ``0.9\\textwidth``.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"Dimension"``.
        value: The dimension as written.
    """

    kind: Literal["Dimension"]
    value: str


class IntegerArg(TypedDict):
    """A command argument that is an integer literal.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"Integer"``.
        value: The integer as written.
    """

    kind: Literal["Integer"]
    value: str


class RealArg(TypedDict):
    """A command argument that is a unitless decimal literal, such as ``1.5``.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"Real"``.
        value: The number as written.
    """

    kind: Literal["Real"]
    value: str


class KeyValArg(TypedDict):
    """A command argument that is a ``key=value`` list.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"KeyVal"``.
        value: The raw key-value text.
    """

    kind: Literal["KeyVal"]
    value: str


class ColumnArg(TypedDict):
    """A command argument that is a tabular column specification.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"Column"``.
        value: The column specification as written.
    """

    kind: Literal["Column"]
    value: str


class BooleanArg(TypedDict):
    """A command argument that is a star flag, modeled as a boolean.

    Attributes:
        form: ArgForm
    kind: Discriminator; always ``"Boolean"``.
        value: ``True`` when the star was present.
    """

    kind: Literal["Boolean"]
    value: bool


ArgRef: TypeAlias = (
    MathArg
    | TextArg
    | DelimiterArg
    | OperatorNameArg
    | CSNameArg
    | ControlSequenceArg
    | DimensionArg
    | IntegerArg
    | RealArg
    | KeyValArg
    | ColumnArg
    | BooleanArg
)
"""A read command argument: one of the discriminated argument-value dicts."""
class OperatorNameArg(TypedDict):
    form: ArgForm
    kind: Literal["OperatorName"]
    node: Node


class Paired:
    """Immutable content and delimiter pair for an argspec Paired slot.

    Pass it as a slot value to select an explicit delimiter pair. ``value`` is a detached node or source written between ``open`` and ``close``. Instances compare and hash by value.

    Examples:
        doc.create_command("sqrt", [texform.Paired("x", "[", "]"), "y"])
    """
    def __init__(self, value: Node | str, open: str, close: str) -> None: ...
    @property
    def value(self) -> Node | str: ...
    @property
    def open(self) -> str: ...
    @property
    def close(self) -> str: ...
    def __eq__(self, other: object) -> bool: ...
    def __hash__(self) -> int: ...


Arg: TypeAlias = Node | str | bool | None | Paired
"""Slot input: source written inside the slot, a detached content node, a star flag, absence, or an explicit ``Paired`` delimiter pair."""

__all__ = [
    "Document",
    "KnowledgeBase",
    "ConfigError",
    "EditError",
    "ConformanceError",
    "Paired",
    "FinalizeAstConfig",
    "FlattenGroupsConfig",
    "LowerAttributesConfig",
    "Node",
    "ParseConfig",
    "ParseError",
    "Parser",
    "RewriteConfig",
    "TexformError",
    "TransformConfig",
    "TransformEngine",
    "TransformError",
    "count_targets",
    "default_packages",
    "list_packages",
    "list_rules",
    "serialize",
    "validate_argspec",
]


class TexformError(Exception):
    """Base class for every exception the library raises.

    Catching ``TexformError`` catches all of them. Note that ``Parser.parse``
    does not raise on malformed input; it reports failures through its result
    dict instead.

    See Also:
        ParseError, EditError, ConfigError, TransformError
    """


class ParseError(TexformError):
    """Raised when source could not be parsed into a complete tree.

    Besides the cases below, ``Document.create_*``, ``parse_fragment``, and the ``set_*`` editing methods raise it when a source string is invalid.

    ``TransformEngine.normalize`` raises this on input that cannot produce a
    complete tree, and ``count_targets`` raises it when the source does not parse
    into a complete tree. The exception then carries the diagnostics and the
    partial document for inspection.

    Attributes:
        diagnostics: The diagnostics describing the parse failure.
        document: The partial ``Document``, or ``None`` when no tree was produced.
    """

    diagnostics: list[ParseDiagnostic]
    document: Document | None


class EditError(TexformError):
    """Raised by a ``Document`` editing method on an invalid edit.

    Triggers include editing a read-only (error) tree, detaching or removing the
    root node, an out-of-bounds index, a wrong container shape, and attaching a
    node that belongs to another document. The edit is rejected before it can
    corrupt the tree.
    """


class ConformanceError(EditError):
    """Raised when a construction, edit, or syntax import violates the knowledge base or the document's structure.

    Attributes:
        rule: A stable machine-readable rule code.
        path: The tree path where the violation was found.
    """
    path: str
    rule: str


class ConfigError(TexformError):
    """Raised on invalid construction or per-call configuration input.

    Triggers include an unknown knowledge package name or transform profile, a
    ``config`` argument that is not the matching complete-config class (including
    a dict passed as ``config``), unknown override keys, wrong scalar types
    (string or int instead of bool, float instead of int), a zero
    ``max_iterations``, a list where an object is expected, and a config class
    instance used as a nested override value.
    """


class TransformError(TexformError):
    """Raised on a transform-engine failure.

    Triggers include an eliminated-form contract violation, passing
    ``TransformEngine.transform`` a document that ``has_errors()``, or one
    bound to a different knowledge-base instance.
    """


class NodeTable(TypedDict):
    """Preorder node columns. Row indices are local to this snapshot."""
    kind: list[NodeKind]
    parent: list[int]
    slot: list[NodeSlotKind | None]
    slot_index: list[int]
    depth: list[int]
    mode: list[RuntimeContentMode]
    name: list[str | None]
    value: list[str | None]
    known: list[bool | None]
    group_kind: list[Literal["explicit", "implicit", "delimited", "inline_math"] | None]
    left: list[str | None]
    right: list[str | None]

class ArgumentTable(TypedDict):
    """All argument slots, ordered by owner row and slot index."""
    owner: list[int]
    index: list[int]
    form: list[ArgFormKind | None]
    present: list[bool]
    value_kind: list[
        Literal[
            "math", "text", "operator_name", "delimiter", "cs_name",
            "control_sequence", "dimension", "integer", "real", "key_val",
            "column", "boolean",
        ]
        | None
    ]
    value: list[str | None]
    content: list[int]
    open: list[str | None]
    close: list[str | None]

class ColumnarTree(TypedDict):
    """Tree columns for bulk structural analysis with Arrow or DataFrame tools."""
    nodes: NodeTable
    args: ArgumentTable

class Document:
    """The editable document tree — the working format you read, edit, and output.

    A ``Document`` wraps the internal arena tree behind a fallible, DOM-style
    surface, so no internal panic ever reaches the caller. Reads go through
    read-only ``Node`` handles; edits are validated eagerly and raise on misuse.
    The tree is always structurally valid, even when it contains ``Error`` nodes.

    A tree that ``has_errors()`` is read-only, fixed that way at construction:
    every editing method then raises ``EditError``. The only use for an error
    tree is inspection.

    Construct one by parsing (``Parser.parse``), from scratch (``Document()``),
    or from a snapshot (``Document.from_syntax``). For the conceptual model, see
    the Parsing guide.

    Examples:
        import texform

        doc = texform.Parser().parse(r"\\frac{x}{y}")["document"]
        doc.to_latex()  # '\\frac { x } { y }'

    See Also:
        Node, Parser, ParseResult, Parsing
    """

    def __init__(self, knowledge_base: KnowledgeBase | None = None, *, mode: Literal["math", "text"] = "math") -> None:
        """Construct an empty document holding a single empty root.

        This is a complete tree: ``has_errors()`` is ``False`` and it is fully
        editable. It serializes to the empty string.

        Examples:
            doc = texform.Document()
            doc.to_latex()  # ''
        """

    def knowledge_base(self) -> KnowledgeBase:
        """Return the immutable knowledge base bound to this document.

        Construction and edits are checked against it; ``to_latex`` is not.
        """
    def copy(self) -> Document:
        """Deep-copy the tree into a new document with new node identities.

        The copy shares this document's knowledge base, so a transform engine built on it accepts both. Also available as ``copy.copy`` and ``copy.deepcopy``.
        """
    def __copy__(self) -> Document: ...
    def __deepcopy__(self, memo: dict[int, Any]) -> Document: ...

    @staticmethod
    def from_syntax(node: SyntaxNode, knowledge_base: KnowledgeBase | None = None) -> Document:
        """Build a document from a ``SyntaxNode`` dict, the lossless parse snapshot.

        ``from_syntax`` and ``to_syntax`` are symmetric over every node kind,
        including ``Error`` and ``Prime``. A bare ``Prime`` is a math symbol;
        use ``Scripted`` with an empty group base for a leading quote. Invalid external syntax is rejected
        rather than corrupting the tree. The document can be transformed by any
        engine sharing its knowledge-base instance.

        Args:
            node: A ``SyntaxNode`` dict, typically produced by ``to_syntax()``.

        Returns:
            A new ``Document`` wrapping the snapshot.

        Raises:
            ConformanceError: If the snapshot does not conform to the knowledge base.

        Examples:
            result = texform.Parser().parse(r"\\frac{x}{y}")
            document = result["document"]
            assert document is not None
            syntax = document.to_syntax()
            doc = texform.Document.from_syntax(syntax)

        See Also:
            Document.to_syntax
        """

    def root(self) -> Node:
        """Return the root ``Node`` of the tree.

        Returns:
            The ``Root`` node handle.

        Examples:
            doc.root().kind()  # 'Root'
        """

    def has_errors(self) -> bool:
        """Report whether the tree contains any ``Error`` placeholder node.

        This is a cheap O(1) signal, separate from structural validity and
        independent of the ``abort_on_error`` parse setting. When ``True``, the
        document is read-only.

        Returns:
            ``True`` if the tree holds at least one ``Error`` node.

        Examples:
            result = texform.Parser().parse(r"\\sqrt[")
            document = result["document"]
            assert document is not None
            document.has_errors()  # True

        See Also:
            Document.errors, Document.is_read_only
        """

    def is_read_only(self) -> bool:
        """Report whether the document is read-only.

        A tree that ``has_errors()`` is read-only and fixed that way at
        construction; its error count cannot change, so its read-only-ness cannot
        either.

        Returns:
            ``True`` if no editing method will succeed on this document.
        """

    def errors(self) -> list[Node]:
        """Return the ``Error`` placeholder nodes in the tree.

        Returns:
            The list of ``Error`` node handles, empty when ``has_errors()`` is
            ``False``.
        """

    def find_commands(self, name: str) -> list[Node]:
        """Return every command node whose name matches.

        Args:
            name: The command name without the leading backslash.

        Returns:
            The matching ``Command`` node handles, in document order.

        Examples:
            doc = texform.Parser().parse(r"\\frac{x}{y} + \\frac{a}{b}")["document"]
            len(doc.find_commands("frac"))  # 2
        """

    def find_environments(self, name: str) -> list[Node]:
        """Return every environment node whose name matches.

        Args:
            name: The environment name.

        Returns:
            The matching ``Environment`` node handles, in document order.
        """

    def to_columnar(self) -> ColumnarTree:
        """Flatten the tree into columns for bulk structural analysis with Arrow or DataFrame tools.

        Each table can be passed directly to ``pyarrow.table``. Parent, slot
        index, and content columns use -1 when no row or index applies. Other
        missing values are None. Modes describe each node's context. Detached
        subtrees are excluded; incomplete documents remain exportable.
        """
        ...

    def to_syntax(self) -> SyntaxNode:
        """Convert the tree to a ``SyntaxNode`` dict for serde and transport.

        This is the structured-data channel, distinct from the text channel
        ``to_latex()``. The conversion is symmetric with ``from_syntax``.

        Returns:
            A ``SyntaxNode`` dict, the single serde DTO for the tree.

        Examples:
            doc.to_syntax()  # {'Root': {...}}

        See Also:
            Document.from_syntax, Document.to_latex
        """

    def node_spans(self) -> list[NodeSpanEntry]:
        """Return source byte spans for the nodes that carry them.

        Returns:
            A list of ``{"id": str, "span": {...}}`` entries mapping node
            identifiers to source byte ranges.
        """

    def to_latex(self, **options: Unpack[SerializeOptions]) -> str:
        """Serialize the tree back to LaTeX text.

        ``Error`` nodes round-trip their captured source snippet verbatim, so a
        partial tree round-trips losslessly. The serializer guarantees text
        idempotency: re-parsing and re-serializing the output yields the
        same string. There is intentionally no method named ``serialize`` on
        ``Document``; this is the text channel and ``to_syntax()`` is the data
        channel.

        Args:
            **options: ``SerializeOptions`` keywords. Omitted keys and
                explicit ``None`` keep the default (spaced) style.

        Returns:
            The serialized LaTeX string.

        Raises:
            ConfigError: If an option key is unknown or a value has the wrong
                type.
            TypeError: If options are passed as a positional dict instead of
                keyword arguments. Use ``doc.to_latex(**options)`` for a dict.

        Examples:
            doc = texform.Parser().parse(r"x^2")["document"]
            doc.to_latex()                  # 'x ^ { 2 }'
            doc.to_latex(style="compact")   # 'x^2'

        See Also:
            SerializeOptions, serialize, Document.to_syntax
        """

    def to_latex_fragments(self, **options: Unpack[SerializeOptions]) -> FragmentedLatex:
        """Serialize the tree to LaTeX together with typed output fragments.

        ``start_byte`` and ``end_byte`` are UTF-8 byte offsets, not Python
        string indices. Empty error snippets produce no zero-width fragment; use
        ``has_errors()`` to detect whether the document contains error nodes.

        Args:
            options: ``SerializeOptions`` keywords, as for ``to_latex``.
                Omitted keys and explicit ``None`` keep the default (spaced)
                style.

        Returns:
            A ``FragmentedLatex`` dict with ``latex`` and ``fragments``.

        Raises:
            ConfigError: If an option key is unknown or a value has the wrong
                type.

        Examples:
            res = texform.Parser().parse(r"x^2")["document"].to_latex_fragments()
            res["latex"]  # 'x ^ { 2 }'
            res["fragments"][0]["kind"]  # 'character'
        """

    def create_char(self, value: str, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``Char`` node owned by this document.

        Staged nodes are not in the tree until attached with an edit method. The context ``mode`` defaults to the document root's mode; every ``create_*`` method accepts it as a keyword to construct in another context.

        Args:
            value: The single character. ``"&"`` is a literal ampersand written ``\\&``.
            mode: The context mode, ``"math"`` or ``"text"``.

        Returns:
            The detached ``Char`` node handle.

        Raises:
            ConformanceError: If the character cannot be written in that mode, such as ``\\``, ``^``, ``~``, or a math-mode space.
            EditError: If the document is read-only.
        """

    def create_text(self, value: str, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``Text`` node owned by this document.

        Args:
            value: The text value.
            mode: The context mode. Defaults to the root mode.

        Returns:
            The detached ``Text`` node handle.

        Raises:
            ConformanceError: If the text cannot be written in that mode.
            EditError: If the document is read-only.
        """

    def create_active_space(self, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``ActiveSpace`` node owned by this document.

        Returns:
            The detached ``ActiveSpace`` node handle.
        """

    def create_alignment_tab(self, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``AlignmentTab`` node owned by this document.

        This is the unescaped ``&`` that separates cells in alignment environments. Use ``create_char("&")`` for a literal ampersand, which serializes as ``\\&``.

        Returns:
            The detached ``AlignmentTab`` node handle.
        """

    def create_group(self, mode: RuntimeContentMode | None = None, children: list[Node | str] | None = None) -> Node:
        """Create a detached brace ``Group``, built in its own ``mode``.

        Args:
            mode: The group's content mode and context. Defaults to the root mode.
            children: Detached nodes or source strings. A string is parsed in ``mode`` and its nodes are spliced into the list, so one string may yield several children.

        Returns:
            The detached ``Group`` node handle.

        Raises:
            ParseError: If a source string does not parse cleanly.
            ConformanceError: If a child was built in another mode or an infix has siblings.
            EditError: If a child is attached, foreign, or repeated, or the document is read-only.

        Examples:
            doc = texform.Document()
            group = doc.create_group("math", ["x^2", doc.create_char("y")])
        """

    def create_delimited_group(self, left: str, right: str, children: list[Node | str] | None = None, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``\\left...\\right`` group, built in math mode.

        Args:
            left: The left delimiter source, such as ``"("`` or ``"\\langle"``.
            right: The right delimiter source.
            children: Detached nodes or source strings, spliced as in ``create_group``.
            mode: The context mode. Defaults to ``"math"``.

        Returns:
            The detached delimited ``Group`` node handle.

        Raises:
            ConformanceError: If a delimiter is neither ``.`` nor registered in the knowledge base, or a child does not fit.
            ParseError: If a source string does not parse cleanly.
            EditError: For invalid children or a read-only document.
        """

    def create_inline_math(self, children: list[Node | str] | None = None, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``$...$`` group whose children are math.

        Args:
            children: Detached nodes or source strings, spliced as in ``create_group``.
            mode: The context mode. Defaults to ``"text"``.

        Returns:
            The detached inline-math ``Group`` node handle.

        Raises:
            ParseError: If a source string does not parse cleanly.
            ConformanceError: If a child does not fit or the context is math.
            EditError: For invalid children or a read-only document.
        """

    def create_scripted(self, base: Node | str, sub: Node | str | None = None, sup: Node | str | None = None, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``Scripted`` node with a base and subscript and/or superscript.

        Args:
            base: The base node or source string.
            sub: The subscript node or source, or ``None`` for none.
            sup: The superscript node or source, or ``None`` for none.
            mode: The context mode. Defaults to ``"math"``.

        Returns:
            The detached ``Scripted`` node handle.

        Raises:
            ConformanceError: If both scripts are absent, or the base is a scripted node, an infix, or an alignment tab.
            ParseError: If a source string does not parse cleanly.
            EditError: For invalid nodes or a read-only document.

        Examples:
            doc = texform.Document()
            doc.append_child(doc.root(), doc.create_scripted("x", sup="2"))
        """

    def create_prime(self, count: int, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached run of ``count`` primes.

        Args:
            count: The number of primes; must be positive.
            mode: The context mode. Defaults to ``"math"``.

        Returns:
            The detached ``Prime`` node handle.

        Raises:
            ConformanceError: If ``count`` is zero.
        """

    def create_command(self, name: str, args: list[Arg] | None = None, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached prefix ``Command`` owned by this document.

        Args:
            name: The command name without the leading backslash. A name missing from the knowledge base creates an unknown command without arguments.
            args: Values for every signature slot, or only the required slots. A ``str`` is the source written inside the slot's boundaries; ``None`` omits an optional slot and means false in a star slot; ``Paired`` selects an explicit delimiter pair. ``bool`` sets a star slot.
            mode: The context mode. Defaults to the root mode.

        Returns:
            The detached ``Command`` node handle.

        Raises:
            ConformanceError: If the name is not a prefix command (the message names the right constructor, such as ``create_declarative`` for ``bf``), the argument count is wrong, or an argument does not fit its slot.
            ParseError: If a source argument does not parse cleanly.
            EditError: For invalid nodes or a read-only document.

        Examples:
            doc = texform.Document()
            cmd = doc.create_command("sqrt", ["x"])
            doc.append_child(doc.root(), cmd)
            doc.to_latex()  # '\\sqrt { x }'
        """

    def create_declarative(self, name: str, args: list[Arg] | None = None, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``Declarative`` command such as ``\\bf``.

        Args:
            name: The declarative command name without the leading backslash.
            args: Slot values, as for ``create_command``.
            mode: The context mode. Defaults to the root mode.

        Returns:
            The detached ``Declarative`` node handle.

        Raises:
            ConformanceError: Under the conditions of ``create_command``, except the record must be declarative.
            ParseError: If a source argument does not parse cleanly.
        """

    def create_infix(self, name: str, left: Node | str, right: Node | str, args: list[Arg] | None = None, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``Infix`` command such as ``\\over``.

        Args:
            name: The infix command name without the leading backslash.
            left: The left operand node or source string.
            right: The right operand node or source string.
            args: Values for extra slots, such as the dimension of ``\\above``.
            mode: The context mode. Defaults to ``"math"``.

        Returns:
            The detached ``Infix`` node handle.

        Raises:
            ConformanceError: Under the conditions of ``create_command``, except the record must be infix.
            ParseError: If a source operand or argument does not parse cleanly.
        """

    def create_environment(self, name: str, args: list[Arg] | None = None, body: Node | list[Node | str] | str | None = None, *, mode: RuntimeContentMode | None = None) -> Node:
        """Create a detached ``Environment`` owned by this document.

        Args:
            name: The environment name. An unknown environment takes no arguments and uses the surrounding mode.
            args: Slot values, as for ``create_command``.
            body: A detached group in the body mode, a source string parsed in the recorded body mode, a list whose source strings are spliced as in ``create_group``, or ``None`` for an empty body.
            mode: The context mode. Defaults to the root mode.

        Returns:
            The detached ``Environment`` node handle.

        Raises:
            ConformanceError: If an argument does not fit the signature or the body is not a group in the body mode.
            ParseError: If source does not parse cleanly.
            EditError: For invalid nodes or a read-only document.

        Examples:
            doc = texform.Document()
            env = doc.create_environment("matrix", body="a & b")
        """

    def parse_fragment(self, source: str, *, mode: RuntimeContentMode | None = None) -> Node:
        """Parse source into a detached implicit ``Group``.

        Args:
            source: The LaTeX source.
            mode: The parse mode. Defaults to the root mode.

        Returns:
            The detached ``Group`` node handle.

        Raises:
            ParseError: If the source does not parse cleanly. ``diagnostics`` carries the parser diagnostics.
        """

    def append_child(self, parent: Node, child: Node) -> None:
        """Append ``child`` as the last child of ``parent``.

        Args:
            parent: The container node to append into.
            child: The detached or detached node to attach.

        Raises:
            EditError: If the edit is invalid (read-only tree, root protection,
                wrong container shape, or a foreign node).
        """

    def insert_before(self, anchor: Node, new: Node) -> None:
        """Insert ``new`` immediately before ``anchor`` among its siblings.

        Args:
            anchor: The node to insert before.
            new: The detached or detached node to attach.

        Raises:
            EditError: If the edit is invalid.
        """

    def insert_after(self, anchor: Node, new: Node) -> None:
        """Insert ``new`` immediately after ``anchor`` among its siblings.

        Args:
            anchor: The node to insert after.
            new: The detached or detached node to attach.

        Raises:
            EditError: If the edit is invalid.
        """

    def insert_child(self, parent: Node, index: int, child: Node) -> None:
        """Insert ``child`` at ``index`` among ``parent``'s children.

        Args:
            parent: The container node to insert into.
            index: The zero-based position to insert at.
            child: The detached or detached node to attach.

        Raises:
            EditError: If the edit is invalid, including an out-of-bounds index.
        """

    def replace_with(self, target: Node, replacement: Node) -> None:
        """Replace ``target`` in the tree with ``replacement``.

        Args:
            target: The node to remove from its position.
            replacement: The detached or detached node to put in its place.

        Raises:
            EditError: If the edit is invalid.
        """

    def wrap(self, target: Node, wrapper: Node) -> Node:
        """Wrap ``target`` inside ``wrapper``, putting ``wrapper`` in its place.

        Args:
            target: The node to be wrapped.
            wrapper: The detached container node to wrap it in.

        Returns:
            The ``wrapper`` node handle, now in the tree.

        Raises:
            EditError: If the edit is invalid.
        """

    def unwrap(self, group: Node) -> list[Node]:
        """Remove a group, splicing its children into the parent in its place.

        Args:
            group: The group node to dissolve.

        Returns:
            The freed child node handles, now attached to the parent.

        Raises:
            EditError: If the edit is invalid.

        Examples:
            doc = texform.Parser().parse(r"{x y}")["document"]
            group = next(n for n in doc.root().descendants() if n.kind() == "Group")
            doc.unwrap(group)
            doc.to_latex()  # 'x y'
        """

    def extract(self, node: Node) -> Node:
        """Detach ``node`` from the tree and return it as a detached node.

        Args:
            node: The node to remove from its position and keep.

        Returns:
            The detached node handle, reusable in a later edit.

        Raises:
            EditError: If the edit is invalid.
        """

    def remove(self, node: Node) -> None:
        """Remove ``node`` from the tree and discard it.

        Args:
            node: The node to remove.

        Raises:
            EditError: If the edit is invalid, such as removing the root.
        """

    def clear(self, container: Node) -> None:
        """Remove every child of ``container``.

        Args:
            container: The node whose children are removed.

        Raises:
            EditError: If the edit is invalid.
        """

    def set_command_name(self, node: Node, name: str) -> None:
        """Rename a command node in place.

        Args:
            node: The ``Command`` or ``Declarative`` node to rename.
            name: The new command name without the leading backslash.

        Raises:
            EditError: If the edit is invalid.
        """

    def set_env_name(self, node: Node, name: str) -> None:
        """Rename an environment, keeping its arguments and body.

        Args:
            node: The ``Environment`` node to rename.
            name: The new environment name.

        Raises:
            ConformanceError: If the new name's signature or body mode does not fit the existing arguments and body.
            EditError: If the edit is invalid.
        """

    def set_text(self, node: Node, value: str) -> None:
        """Set a text node's value in place.

        Args:
            node: The ``Text`` node to update.
            value: The new text value.

        Raises:
            EditError: If the edit is invalid.
        """

    def set_char(self, node: Node, value: str) -> None:
        """Set a char node's value in place.

        Args:
            node: The ``Char`` node to update.
            value: The new single character.

        Raises:
            EditError: If the edit is invalid.
        """

    def set_subscript(self, target: Node, sub: Arg) -> Node:
        """Set or clear the subscript of ``target``.

        If ``target`` is not scripted, it becomes the base of a new ``Scripted`` node; an existing scripted base is resolved automatically.

        Args:
            target: The base node or an existing ``Scripted`` node.
            sub: The new subscript node or source, or ``None`` to clear it.

        Returns:
            The resulting ``Scripted`` node, or the base when clearing the last script collapses the wrapper.

        Raises:
            ConformanceError: If the base cannot carry scripts.
            ParseError: If a source string does not parse cleanly.
            EditError: If the edit is invalid.
        """

    def set_superscript(self, target: Node, sup: Arg) -> Node:
        """Set or clear the superscript of ``target``.

        Behaves like ``set_subscript`` for the superscript slot.

        Args:
            target: The base node or an existing ``Scripted`` node.
            sup: The new superscript node or source, or ``None`` to clear it.

        Returns:
            The resulting ``Scripted`` node, or the base after a collapse.

        Raises:
            ConformanceError: If the base cannot carry scripts.
            ParseError: If a source string does not parse cleanly.
            EditError: If the edit is invalid.
        """

    def set_arg_delimiters(self, node: Node, index: int, open: str, close: str) -> None:
        """Change only the boundaries of a filled paired argument.

        Args:
            node: The command-like node.
            index: The zero-based slot index.
            open: The new opening delimiter source.
            close: The new closing delimiter source.

        Raises:
            ConformanceError: If the slot is not a filled paired slot or the delimiters are not allowed.
            EditError: If the edit is invalid.
        """

    def set_delimiters(self, node: Node, left: str, right: str) -> None:
        """Change the delimiters of a ``\\left...\\right`` group.

        Args:
            node: The delimited ``Group`` node.
            left: The new left delimiter source.
            right: The new right delimiter source.

        Raises:
            ConformanceError: If a delimiter is neither ``.`` nor registered in the knowledge base.
            EditError: If the edit is invalid.
        """

    def set_prime_count(self, node: Node, count: int) -> None:
        """Set the number of primes in a ``Prime`` node.

        Args:
            node: The ``Prime`` node.
            count: The new count; must be positive.

        Raises:
            ConformanceError: If ``count`` is not positive.
            EditError: If the edit is invalid.
        """

    def clone_node(self, node: Node) -> Node:
        """Deep-copy a subtree of this document as a detached node.

        Args:
            node: The subtree root to copy.

        Returns:
            The detached copy, ready to attach.

        Raises:
            EditError: If ``node`` is foreign or missing, or the document is read-only.
        """

    def import_node(self, node: Node) -> Node:
        """Copy a subtree from another document into this one as a detached node.

        The subtree is validated against this document's knowledge base, so importing across knowledge bases can fail where ``clone_node`` cannot.

        Args:
            node: A node of another document.

        Returns:
            The detached copy, owned by this document.

        Raises:
            ConformanceError: If the subtree does not conform to this knowledge base.
            EditError: If the edit is invalid.
        """

    def node_at(self, path: str) -> Node:
        """Resolve a tree path to a node handle.

        Paths are rooted at ``root`` and use the scheme of ``Node.path()``; use paths read from the current tree, since edits shift them.

        Args:
            path: A path such as one returned by ``Node.path()``.

        Returns:
            The node at that path.

        Raises:
            EditError: If the path does not exist.
        """

    def set_arg(self, node: Node, index: int, value: Arg) -> None:
        """Set the argument at ``index`` of a command-like node or environment.

        Args:
            node: The command-like node or environment whose argument is set.
            index: The zero-based slot index.
            value: The slot source (a ``str``), content node, star flag, ``None`` to clear an optional slot, or ``Paired``.

        Raises:
            ConformanceError: If the value does not fit the slot.
            ParseError: If a source string does not parse cleanly.
            EditError: If the edit is invalid, including an out-of-bounds index.
        """


class NodeSlot(TypedDict):
    kind: NodeSlotKind
    index: int | None


class Node:
    """A read-only handle into a ``Document`` for navigation and reading.

    A ``Node`` is a cheap reference — a shared pointer into the owning document
    plus an identity, never a copy of the subtree. It carries no editing methods;
    all mutation goes through the owning ``Document``. Accessors return content
    only for the node kinds that carry it and ``None`` otherwise, so the same
    handle works uniformly across kinds.

    You obtain handles from ``Document.root()``, ``Document.errors()``,
    ``Document.find_commands()``, the ``create_*`` staging constructors, and the
    navigation methods here.

    Examples:
        doc = texform.Parser().parse(r"\\frac{x}{y}")["document"]
        cmd = doc.root().children()[0]
        cmd.kind()  # 'Command'
        cmd.is_command("frac")  # True

    See Also:
        Document
    """

    def __eq__(self, other: object) -> bool: ...
    def __hash__(self) -> int: ...
    def __repr__(self) -> str: ...
    def path(self) -> str | None:
        """Return the node's current path from the root, or ``None`` if detached.

        The path reflects the tree now and changes after edits; ``Document.node_at`` resolves it.
        """

    def slot(self) -> NodeSlot | None:
        """Return the slot this node fills in its parent, or ``None`` for the root and detached nodes.

        Returns:
            A dict with the slot ``kind`` and, for indexed slots such as children and arguments, its ``index``.
        """

    def is_known(self) -> bool | None:
        """Report whether the document's knowledge base knows this command or environment.

        Returns:
            ``True`` or ``False`` for command-like nodes and environments, ``None`` for other kinds.
        """

    def document(self) -> Document:
        """Return the ``Document`` that owns this handle."""

    def kind(self) -> NodeKind:
        """Return the node kind as a string.

        Returns:
            One of the ``NodeKind`` values, such as ``"Root"``, ``"Command"``, or
            ``"Char"``.

        Examples:
            doc = texform.Parser().parse(r"\\frac{x}{y}")["document"]
            doc.root().kind()  # 'Root'
        """

    def is_command(self, name: str | None = None) -> bool:
        """Report whether the node is a command, optionally a specific one.

        Args:
            name: A command name to match, or ``None`` to match any command.

        Returns:
            ``True`` if the node is a command (and matches ``name`` when given).

        Examples:
            node.is_command()        # any command
            node.is_command("frac")  # specifically \\frac
        """

    def is_char(self, value: str | None = None) -> bool:
        """Report whether the node is a char, optionally a specific one.

        Args:
            value: A character to match, or ``None`` to match any char.

        Returns:
            ``True`` if the node is a char (and holds ``value`` when given).

        Examples:
            node.is_char("+")
        """

    def is_error(self) -> bool:
        """Report whether the node is an ``Error`` placeholder.

        Returns:
            ``True`` for an ``Error`` node.
        """

    def parent(self) -> Node | None:
        """Return the parent node, or ``None`` for the root.

        Returns:
            The parent handle, or ``None``.
        """

    def children(self) -> list[Node]:
        """Return the node's direct children.

        Returns:
            The child handles in order.

        Examples:
            doc = texform.Parser().parse(r"\\frac{x}{y} + a")["document"]
            [n.kind() for n in doc.root().children()]  # ['Command', 'Char', 'Char']
        """

    def next_sibling(self) -> Node | None:
        """Return the following sibling, or ``None`` if this is the last child.

        Returns:
            The next sibling handle, or ``None``.
        """

    def prev_sibling(self) -> Node | None:
        """Return the preceding sibling, or ``None`` if this is the first child.

        Returns:
            The previous sibling handle, or ``None``.
        """

    def ancestors(self) -> list[Node]:
        """Return the node's ancestors from the parent upward.

        Returns:
            The ancestor handles, nearest first.
        """

    def descendants(self) -> list[Node]:
        """Return every descendant of the node.

        Returns:
            The descendant handles in document order.
        """

    def command_name(self) -> str | None:
        """Return the command name for a ``Command`` / ``Declarative`` node.

        Returns:
            The name without the leading backslash, or ``None`` for other kinds.
        """

    def env_name(self) -> str | None:
        """Return the environment name for an ``Environment`` node.

        Returns:
            The environment name, or ``None`` for other kinds.
        """

    def text(self) -> str | None:
        """Return the value of a ``Text`` node.

        Returns:
            The text string, or ``None`` for other kinds.
        """

    def char(self) -> str | None:
        """Return the character of a ``Char`` node.

        Returns:
            The single character, or ``None`` for other kinds.
        """

    def prime_count(self) -> int | None:
        """Return the symbol count of a math ``Prime`` node.

        ``Scripted`` determines whether these symbols form a superscript.

        Returns:
            The count (greater than zero), or ``None`` for other kinds.

        Examples:
            doc = texform.Parser().parse(r"f''")["document"]
            prime = next(n for n in doc.root().descendants() if n.kind() == "Prime")
            prime.prime_count()  # 2
        """

    def error_parts(self) -> ErrorParts | None:
        """Return the decomposed content of an ``Error`` node.

        Returns:
            A dict ``{"message": str, "snippet": str}``, or ``None`` for other
            kinds.

        Examples:
            doc = texform.Parser().parse(r"\\sqrt[")["document"]
            err = next(n for n in doc.root().descendants() if n.is_error())
            err.error_parts()  # {'message': '...', 'snippet': '\\sqrt['}
        """

    def content_mode(self) -> RuntimeContentMode | None:
        """Return the runtime content mode where applicable.

        Returns:
            ``"math"`` or ``"text"`` for nodes that carry a mode, or ``None``.
        """

    def group_kind(self) -> GroupKindRef | None:
        """Return the group kind for a ``Group`` node.

        Returns:
            A dict with a ``kind`` discriminator (``Explicit``, ``Implicit``,
            ``InlineMath``, or ``Delimited``); a ``Delimited`` group also carries
            ``left`` and ``right`` delimiter values. ``None`` for other kinds.

        Examples:
            doc = texform.Parser().parse(r"{x}")["document"]
            group = next(n for n in doc.root().descendants() if n.kind() == "Group")
            group.group_kind()  # {'kind': 'Explicit'}
        """

    def arg_count(self) -> int:
        """Return the number of argument slots for a command-like node.

        Returns:
            The slot count (zero for nodes that take no arguments).
        """

    def arg(self, index: int) -> ArgRef | None:
        """Return the argument at ``index``, or ``None`` if the slot is empty.

        Args:
            index: The zero-based slot index.

        Returns:
            An argument-value dict — content kinds (``Math``, ``Text``) carry a
            live ``node``; leaf kinds carry a ``value`` — or ``None`` for an empty
            slot.

        Examples:
            doc = texform.Parser().parse(r"\\frac{x}{y}")["document"]
            frac = next(n for n in doc.root().descendants() if n.is_command("frac"))
            frac.arg_count()  # 2
            frac.arg(0)       # {'kind': 'Math', 'node': <Node>}
        """

    def arg_slots(self) -> list[ArgRef | None]:
        """Return all argument slots, with ``None`` for any empty slot.

        Returns:
            The list of argument-value dicts and ``None`` placeholders.
        """

    def script_base(self) -> Node | None:
        """Return the base of a ``Scripted`` node.

        Returns:
            The base node handle, or ``None`` for other kinds.
        """

    def subscript(self) -> Node | None:
        """Return the subscript slot of a ``Scripted`` node.

        Returns:
            The subscript node handle, or ``None`` if absent or another kind.

        Examples:
            doc = texform.Parser().parse(r"x_i^2")["document"]
            sc = next(n for n in doc.root().descendants() if n.kind() == "Scripted")
            sc.subscript().kind(), sc.superscript().kind()  # ('Char', 'Char')
        """

    def superscript(self) -> Node | None:
        """Return the superscript slot of a ``Scripted`` node.

        Returns:
            The superscript node handle, or ``None`` if absent or another kind.
        """

    def infix_left(self) -> Node | None:
        """Return the left operand of an ``Infix`` node.

        Returns:
            The left operand handle, or ``None`` for other kinds.
        """

    def infix_right(self) -> Node | None:
        """Return the right operand of an ``Infix`` node.

        Returns:
            The right operand handle, or ``None`` for other kinds.
        """

    def env_body(self) -> Node | None:
        """Return the body group of an ``Environment`` node.

        Returns:
            The body node handle, or ``None`` for other kinds.
        """

    def span(self) -> Span | None:
        """Return the source byte span of the node.

        Returns:
            A ``{"start": int, "end": int}`` dict, or ``None`` if the node has no
            recorded span.

        Examples:
            doc = texform.Parser().parse(r"a + b")["document"]
            doc.root().children()[0].span()  # {'start': 0, 'end': 1}
        """


class ParseOverrides(TypedDict, total=False):
    """Keyword overlays for ``parse``. Omitted keys keep the baseline.

    These are overlay keys, not a complete ``ParseConfig``. Passing a dict as
    the ``config`` argument still raises ``ConfigError``; use these keys as
    keywords (``parse(src, reject_unknown=True)``) or expand a saved dict with
    ``**overrides``.

    Attributes:
        reject_unknown: Overlay for ``ParseConfig.reject_unknown``.
        abort_on_error: Overlay for ``ParseConfig.abort_on_error``.
        max_group_depth: Overlay for ``ParseConfig.max_group_depth``.
    """

    reject_unknown: bool
    abort_on_error: bool
    max_group_depth: int


class LowerAttributesOverrides(TypedDict, total=False):
    """Keyword overlays for the LowerAttributes phase.

    Nested under ``transform`` / ``normalize`` as ``lower_attributes={...}``.
    The nested value must be a dict, not a ``LowerAttributesConfig`` instance.

    Attributes:
        enabled: Overlay for ``LowerAttributesConfig.enabled``.
    """

    enabled: bool


class RewriteOverrides(TypedDict, total=False):
    """Keyword overlays for the Rewrite phase.

    Nested under ``transform`` / ``normalize`` as ``rewrite={...}``. The nested
    value must be a dict, not a ``RewriteConfig`` instance.

    Attributes:
        enabled: Overlay for ``RewriteConfig.enabled``.
        max_iterations: Overlay for ``RewriteConfig.max_iterations``. Must be
            positive; ``0`` raises ``ConfigError``.
    """

    enabled: bool
    max_iterations: int


class FinalizeAstOverrides(TypedDict, total=False):
    """Keyword overlays for the FinalizeAst phase.

    Nested under ``transform`` / ``normalize`` as ``finalize_ast={...}``. The
    nested value must be a dict, not a ``FinalizeAstConfig`` instance.

    Attributes:
        enabled: Overlay for ``FinalizeAstConfig.enabled``.
    """

    enabled: bool


class FlattenGroupsOverrides(TypedDict, total=False):
    """Keyword overlays for the FlattenGroups phase.

    Nested under ``transform`` / ``normalize`` as ``flatten_groups={...}``. The
    nested value must be a dict, not a ``FlattenGroupsConfig`` instance.

    Attributes:
        enabled: Overlay for ``FlattenGroupsConfig.enabled``. ``None`` leaves
            the current value unchanged.
        preserve_rendered_spacing: Overlay for
            ``FlattenGroupsConfig.preserve_rendered_spacing``. ``None`` leaves
            the current value unchanged.
    """

    enabled: bool | None
    preserve_rendered_spacing: bool | None


class TransformOverrides(TypedDict, total=False):
    """Keyword overlays for ``transform``.

    Each nested value must be a dict of that phase's overlay keys, not a
    complete phase-config class instance.

    Attributes:
        lower_attributes: Overlay dict for the LowerAttributes phase.
        rewrite: Overlay dict for the Rewrite phase.
        finalize_ast: Overlay dict for the FinalizeAst phase.
        flatten_groups: Overlay dict for the FlattenGroups phase.
    """

    lower_attributes: LowerAttributesOverrides
    rewrite: RewriteOverrides
    finalize_ast: FinalizeAstOverrides
    flatten_groups: FlattenGroupsOverrides | None


class NormalizeOverrides(ParseOverrides, TransformOverrides, total=False):
    """Flat parse+transform overlays for ``normalize``.

    Combines ``ParseOverrides`` keys with nested phase overlays from
    ``TransformOverrides``. A dict passed as ``config`` still raises
    ``ConfigError``; these keys are keywords only
    (``normalize(src, rewrite={"enabled": False}, reject_unknown=True)``).

    Examples:
        engine = texform.TransformEngine(profile="corpus")
        engine.normalize(r"a \\over b", reject_unknown=True)
        # '\\frac { a } { b }'
    """


class KnowledgeBase:
    """Immutable knowledge shared by parsers, engines, and documents.

    A knowledge base defines the known commands, environments, characters, and delimiters that parsing, transforms, and ``Document`` construction and edits check against. Share one instance across a ``Parser``, ``TransformEngine``, and their documents.

    Equality and hashing use instance identity: separately constructed knowledge bases are distinct even with identical recipes. Query results are copies. ``packages=None`` loads the default runtime packages listed by ``default_packages()``; ``[]`` loads none.

    Examples:
        kb = texform.KnowledgeBase(["ams"])
        doc = texform.Parser(kb).parse(r"\\frac{a}{b}")["document"]
    """

    def __init__(
        self,
        packages: list[str] | None = None,
        *,
        items: list[ContextItem] | None = None,
        remove_commands: list[str] | None = None,
        remove_environments: list[str] | None = None,
        remove_delimiter_controls: list[str] | None = None,
    ) -> None:
        """Build the knowledge base once.

        Args:
            packages: Package names to load in precedence order, or ``None`` for the defaults. If ``"base"`` is present it is always imported first; remaining packages follow in request order (deduplicated by first occurrence), with later incompatible definitions overriding earlier ones like LaTeX ``\\usepackage``. Place ``"braket"`` after ``"physics"`` to match MathJax when loading both, and place ``"mathtools"`` after ``"ams"`` when loading both.
            items: Extra command, environment, or delimiter items to add.
            remove_commands: Command names to remove after loading.
            remove_environments: Environment names to remove after loading.
            remove_delimiter_controls: Delimiter control names to remove after loading.

        Raises:
            ConfigError: If a package name or an item is invalid.
        """

    def __eq__(self, other: object) -> bool: ...
    def __hash__(self) -> int: ...
    def packages(self) -> list[str]:
        """Return the loaded package names in effective import order (``"base"`` first when present, followed by remaining packages in request order)."""
    def commands(self, mode: Literal["math", "text"]) -> list[dict[str, Any]]:
        """Return the command records for ``mode``, sorted by name."""
    def environments(self, mode: Literal["math", "text"]) -> list[dict[str, Any]]:
        """Return the environment records for ``mode``, sorted by name."""
    def characters(self, mode: Literal["math", "text"]) -> list[dict[str, Any]]:
        """Return the character records for ``mode``, sorted by name."""
    def delimiters(self) -> list[dict[str, Any]]:
        """Return delimiter records sorted by name."""

    def lookup_command(self, name: str, mode: Literal["math", "text"]) -> dict[str, Any] | None:
        """Look up the full knowledge entry for a command in a given mode.

        Args:
            name: The command name without the leading backslash.
            mode: ``"math"`` or ``"text"``.

        Returns:
            A dict describing the command, including its parsed ``args`` slots, or
            ``None`` if the command is unknown in that mode.
        """

    def lookup_explicit_command(
        self, name: str, mode: Literal["math", "text"]
    ) -> dict[str, Any] | None:
        """Look up the knowledge entry for an explicit command in a given mode.

        Args:
            name: The command name without the leading backslash.
            mode: ``"math"`` or ``"text"``.

        Returns:
            A knowledge-entry dict, or ``None`` if unknown in that mode.
        """

    def lookup_character(self, name: str, mode: Literal["math", "text"]) -> dict[str, Any] | None:
        """Look up the knowledge entry for a character in a given mode.

        Args:
            name: The character name without the leading backslash.
            mode: ``"math"`` or ``"text"``.

        Returns:
            A knowledge-entry dict, or ``None`` if unknown in that mode.
        """

    def lookup_env(self, name: str, mode: Literal["math", "text"]) -> dict[str, Any] | None:
        """Look up the knowledge entry for an environment in a given mode.

        Args:
            name: The environment name.
            mode: ``"math"`` or ``"text"``.

        Returns:
            A knowledge-entry dict, or ``None`` if unknown in that mode.
        """

    def is_delimiter_control(self, name: str) -> bool:
        """Report whether a name is a delimiter control such as ``langle``.

        Args:
            name: The control name without the leading backslash.

        Returns:
            ``True`` if the name is a known delimiter control.

        Examples:
            texform.KnowledgeBase().is_delimiter_control("langle")  # True
        """

    def knows_command_name(self, name: str) -> bool:
        """Report whether a command name is known, ignoring mode.

        Args:
            name: The command name without the leading backslash.

        Returns:
            ``True`` if the command is known in any mode.
        """

    def knows_env_name(self, name: str) -> bool:
        """Report whether an environment name is known, ignoring mode.

        Args:
            name: The environment name.

        Returns:
            ``True`` if the environment is known in any mode.
        """

    def knows_character_name(self, name: str) -> bool:
        """Report whether a character name is known, ignoring mode.

        Args:
            name: The character name without the leading backslash.

        Returns:
            ``True`` if the character is known in any mode.
        """


class Parser:
    """Turn LaTeX source into a parse result.

    A ``Parser`` consults the knowledge base for command and environment
    signatures to build structured parse trees. It never raises on malformed
    input and never fabricates a placeholder tree; instead it reports diagnostics
    and, in lenient mode, preserves unparseable fragments as ``Error`` nodes.

    Since 0.4.0 the default parse configuration is ``LENIENT``
    (``reject_unknown=False``, ``abort_on_error=False``). Per-call ``config``
    must be a complete ``ParseConfig`` instance; a dict passed as ``config``
    raises ``ConfigError``. Other keywords are overlays
    (``parse(src, reject_unknown=True)``). Construct a ``KnowledgeBase`` to
    customize packages and records, then share it with parsers and engines.

    For the conceptual model, see the Parsing guide.

    Examples:
        parser = texform.Parser()
        result = parser.parse(r"\\frac{x}{y}")
        result["document"].to_latex()  # '\\frac { x } { y }'
        parser.parse(r"\\frac{x}{y}", config=texform.ParseConfig(reject_unknown=True))

    See Also:
        ParseConfig, Document, ParseResult, Parsing
    """

    def __init__(self, knowledge_base: KnowledgeBase | None = None, *, default_parse_config: ParseConfig | None = None) -> None:
        """Construct a parser; None uses the process-wide default knowledge base."""

    def parse(
        self,
        src: str,
        config: ParseConfig | None = None,
        **overrides: Unpack[ParseOverrides],
    ) -> ParseResult:
        """Parse a LaTeX string into a parse result.

        Parsing never raises on malformed input. The result has exactly three
        honest states: a hard failure (``document`` is ``None``), a clean parse
        (a ``Document`` whose ``has_errors()`` is ``False``), or a partial parse
        (a read-only ``Document`` whose ``has_errors()`` is ``True``). Empty
        input is a clean parse, not ``None``.

        Args:
            src: The LaTeX source string.
            config: A complete ``ParseConfig``; ``**overrides`` are layered on
                top. ``None`` uses the parser default. A dict here raises
                ``ConfigError``.
            overrides: Keyword overlay from ``ParseOverrides``. Nested values
                must be dicts, not config class instances.

        Returns:
            A ``ParseResult`` dict with two keys: ``document`` (a ``Document`` or
            ``None``) and ``diagnostics`` (a list of diagnostic dicts).

        Raises:
            ConfigError: If ``config`` is not a ``ParseConfig``, a dict is
                passed as ``config``, or an override key or value is invalid.

        Examples:
            result = texform.Parser().parse(r"\\frac{x}{y}")
            document = result["document"]
            diagnostics = result["diagnostics"]

        See Also:
            ParseConfig, ParseResult
        """

    def default_parse_config(self) -> ParseConfig:
        """Return a new ``ParseConfig`` holding this parser's defaults."""

    def knowledge_base(self) -> KnowledgeBase:
        """Return the immutable knowledge base shared with parsed documents."""


class TransformEngine:
    """Normalize a formula into the canonical form selected by a profile.

    The engine runs a multi-phase pipeline (LowerAttributes, a fixed-point
    Rewrite loop, FinalizeAst, FlattenGroups). A profile picks rule levels;
    ``TransformConfig`` is nested by phase and controls per-run switches
    without changing the selected rule set. The engine also bundles a parser, so
    it exposes ``parse`` and shares its immutable ``knowledge_base()``.

    Since 0.4.0 the bundled parser defaults to ``ParseConfig`` ``LENIENT``, and
    ``TransformConfig`` is the nested four-phase object (not flat
    ``rewrite_enabled`` / ``max_iterations`` keys). Per-call ``config`` must be a
    complete ``TransformConfig`` (or ``ParseConfig`` on ``parse``); a dict
    passed as ``config`` raises ``ConfigError``. Other keywords are overlays
    (``normalize(src, rewrite={"enabled": False})``). Nested overlay values must
    be dicts, not phase-config class instances. Construct a full object with
    ``TransformConfig(...)`` (all four phases required) or the profile
    classmethods ``authoring()`` / ``faithful()`` / ``corpus()`` / ``equiv()``.

    Normalization is gated on a complete tree: an incomplete parse raises
    ``ParseError``, since normalizing a tree with holes is meaningless. For the
    conceptual model — profiles, the pipeline, and the eliminated-form contract —
    see the Transforms guide.

    Examples:
        import texform

        engine = texform.TransformEngine(profile="corpus")
        engine.normalize(r"a \\over b")  # '\\frac { a } { b }'
        engine.normalize(r"a \\over b", rewrite={"enabled": False})
        engine.normalize(r"a \\over b", reject_unknown=True, flatten_groups={"enabled": False})
        reported = engine.normalize_with_report(r"a \\over b")
        reported["normalized"]  # '\\frac { a } { b }'
        cfg = engine.default_transform_config()
        cfg.rewrite.max_iterations = 50
        result = engine.parse(r"a \\over b")
        engine.transform(result["document"], cfg)
        engine.transform_with_report(result["document"], texform.TransformConfig.faithful(), rewrite={"enabled": False})

    See Also:
        TransformConfig, NormalizeReportResult, TransformReport, Parser, Transforms
    """

    def __init__(self, profile: TransformProfile, knowledge_base: KnowledgeBase | None = None, *, disable_rules: list[str] | None = None, default_parse_config: ParseConfig | None = None) -> None:
        """Construct an engine sharing knowledge; invalid profiles or rules raise ConfigError."""

    def normalize(
        self,
        src: str,
        config: TransformConfig | None = None,
        **overrides: Unpack[NormalizeOverrides],
    ) -> str:
        """Parse, transform, and serialize a formula in one call.

        Normalization is gated on a complete tree. If the input cannot produce a
        complete tree, ``normalize`` raises ``ParseError`` carrying the
        diagnostics and the partial document. Empty input is complete and
        normalizes normally. This path returns the serialized string and does
        not build a report.

        Args:
            src: The LaTeX source string.
            config: A complete ``TransformConfig``; it replaces only the
                transform half of the baseline. ``**overrides`` are layered on
                top. A dict here raises ``ConfigError``.
            overrides: Keyword overlay from ``NormalizeOverrides`` (parse keys
                plus nested phase dicts). Nested values must be dicts, not
                config class instances.

        Returns:
            The serialized LaTeX string.

        Raises:
            ParseError: If the source does not parse into a complete tree.
            ConfigError: If ``config`` is not a ``TransformConfig``, a dict is
                passed as ``config``, or an override key or value is invalid.

        Examples:
            engine = texform.TransformEngine(profile="corpus")
            engine.normalize(r"\\dv{f}{x}")
            # '\\frac { \\mathrm { d } f } { \\mathrm { d } x }'

        See Also:
            TransformEngine.normalize_with_report, TransformEngine.transform
        """

    def normalize_with_report(
        self,
        src: str,
        config: TransformConfig | None = None,
        **overrides: Unpack[NormalizeOverrides],
    ) -> NormalizeReportResult:
        """Parse, transform, and serialize a formula, returning text and a report.

        Accepts the same source, ``config``, and keyword overlays as
        ``normalize``. Output text and errors follow that contract. The report
        is diagnostic: its fields, phase divisions, and counters are not part
        of the stable compatibility promise. A failure does not return a
        partial report.

        Args:
            src: The LaTeX source string.
            config: A complete ``TransformConfig``, with the same meaning as on
                ``normalize``.
            overrides: Keyword overlay from ``NormalizeOverrides``.

        Returns:
            A ``NormalizeReportResult`` dict with ``normalized`` and ``report``.

        Raises:
            ParseError: If the source does not parse into a complete tree.
            ConfigError: If ``config`` or an override is invalid.

        See Also:
            TransformEngine.normalize, TransformReport
        """

    def transform(
        self,
        document: Document,
        config: TransformConfig | None = None,
        **overrides: Unpack[TransformOverrides],
    ) -> None:
        """Transform a live ``Document`` in place.

        ``transform`` accepts documents sharing this engine's knowledge-base
        instance, including constructed, copied, and imported snapshots.
        The document must also be complete;
        a document that ``has_errors()`` is rejected with ``TransformError``.
        This path returns ``None`` and does not build a report.

        Args:
            document: The live ``Document`` to update in place.
            config: A complete ``TransformConfig``; ``**overrides`` are layered
                on top. It does not accept parse options. A dict here raises
                ``ConfigError``.
            overrides: Keyword overlay from ``TransformOverrides``. Nested
                values must be dicts, not config class instances.

        Returns:
            ``None``.

        Raises:
            TransformError: If the document has a different knowledge base, has parse
                errors, or on a contract violation.
            ConfigError: If ``config`` is not a ``TransformConfig``, a dict is
                passed as ``config``, or an override key or value is invalid.

        Examples:
            engine = texform.TransformEngine(profile="corpus")
            result = engine.parse(r"a \\over b")
            document = result["document"]
            assert document is not None
            engine.transform(document)
            document.to_latex()  # '\\frac { a } { b }'

        See Also:
            TransformEngine.transform_with_report, TransformEngine.normalize
        """

    def transform_with_report(
        self,
        document: Document,
        config: TransformConfig | None = None,
        **overrides: Unpack[TransformOverrides],
    ) -> TransformReport:
        """Transform a live ``Document`` in place and return its diagnostic report.

        Accepts the same document, ``config``, and keyword overlays as
        ``transform``. Document ownership, completeness, and errors follow that
        contract. The report is diagnostic and is not part of the stable
        compatibility promise. A failure does not return a partial report.

        Args:
            document: The live ``Document`` to update in place.
            config: A complete ``TransformConfig``, with the same meaning as on
                ``transform``.
            overrides: Keyword overlay from ``TransformOverrides``.

        Returns:
            The diagnostic transform report dict.

        Raises:
            TransformError: If the document has a different knowledge base, has parse
                errors, or on a contract violation.
            ConfigError: If ``config`` or an override is invalid.

        See Also:
            TransformEngine.transform, TransformReport
        """

    def parse(
        self,
        src: str,
        config: ParseConfig | None = None,
        **overrides: Unpack[ParseOverrides],
    ) -> ParseResult:
        """Parse a LaTeX string using the engine's bundled parser.

        Uses this engine's parser and default parse config. Engines default to
        lenient parsing; pass ``config`` to override it per call. A document
        produced here is owned by this engine and is the only kind ``transform``
        accepts.

        Args:
            src: The LaTeX source string.
            config: A complete ``ParseConfig``; ``**overrides`` are layered on
                top. ``None`` uses the engine default. A dict here raises
                ``ConfigError``.
            overrides: Keyword overlay from ``ParseOverrides``.

        Returns:
            A ``ParseResult`` dict with ``document`` and ``diagnostics``.

        Raises:
            ConfigError: If ``config`` is not a ``ParseConfig``, a dict is
                passed as ``config``, or an override key or value is invalid.

        See Also:
            Parser.parse, TransformEngine.transform
        """

    def default_parse_config(self) -> ParseConfig:
        """Return a new ``ParseConfig`` holding this engine's parse defaults."""

    def default_transform_config(self) -> TransformConfig:
        """Return a new ``TransformConfig`` holding this engine's transform defaults."""

    def knowledge_base(self) -> KnowledgeBase:
        """Return the immutable knowledge base shared with parsed documents."""


class ParseConfig:
    """Complete parse configuration. The only accepted ``config=`` type for parse.

    Since 0.4.0 this is a complete configuration class, not a dict. Passing a
    dict as ``config`` raises ``ConfigError``; use keyword overlays
    (``parse(src, reject_unknown=True)``) or construct this class and pass it as
    ``config``. Constructor defaults match ``LENIENT`` (the parser and engine
    baseline on both language bindings): ``reject_unknown=False``,
    ``abort_on_error=False``, ``max_group_depth=128``.

    ``reject_unknown`` and ``abort_on_error`` are independent: the former decides
    how unknown names are handled, the latter is a strictness knob for error
    recovery. Neither is equivalent to a parsed tree's ``has_errors()``.

    Attributes:
        reject_unknown: When ``True``, an unknown command or environment becomes a
            diagnostic; when ``False`` (default), unknown names are preserved as
            nodes for lenient exploration.
        abort_on_error: When ``True`` (strict), the parser stops at the first error
            per item and produces no recovery ``Error`` nodes; when ``False``
            (default, lenient), it keeps collecting diagnostics and emits ``Error``
            nodes. The max-group-depth guard emits an ``Error`` node regardless of
            this setting.
        max_group_depth: The maximum group nesting depth before the parser aborts a
            group. Defaults to ``128``.

    Examples:
        cfg = texform.ParseConfig()
        cfg.reject_unknown  # False
        cfg.abort_on_error  # False
        texform.Parser().parse(r"x", config=texform.ParseConfig(reject_unknown=True))

    See Also:
        Parser
    """

    reject_unknown: bool
    abort_on_error: bool
    max_group_depth: int

    def __init__(
        self,
        reject_unknown: bool = False,
        abort_on_error: bool = False,
        max_group_depth: int = 128,
    ) -> None:
        """Construct a parse configuration.

        Args:
            reject_unknown: Whether to reject unknown command and environment names
                with diagnostics instead of preserving them as nodes.
            abort_on_error: Whether to stop at the first error per item (strict)
                instead of collecting diagnostics and emitting ``Error`` nodes
                (lenient).
            max_group_depth: The maximum group nesting depth before aborting.
        """


class LowerAttributesConfig:
    """Complete LowerAttributes phase configuration.

    This is a nested field of ``TransformConfig``, not a dict overlay. Pass the
    parent ``TransformConfig`` as ``config``; to overlay only this phase use
    ``lower_attributes={"enabled": False}``. A dict passed as ``config`` on
    ``transform`` / ``normalize`` raises ``ConfigError``.

    Attributes:
        enabled: Whether the phase runs. Defaults to ``True``.

    Examples:
        texform.LowerAttributesConfig().enabled  # True
        texform.LowerAttributesConfig(enabled=False).enabled  # False
    """

    enabled: bool

    def __init__(self, enabled: bool = True) -> None:
        """Construct a LowerAttributes phase configuration.

        Args:
            enabled: Whether the phase runs.
        """


class RewriteConfig:
    """Complete Rewrite phase configuration.

    Nested under ``TransformConfig.rewrite``. Disabling this phase leaves
    legacy syntax such as ``\\over`` untouched; it does not change which rule
    levels the profile selected. Overlay with ``rewrite={"enabled": False}``;
    do not pass this class as a nested overlay value.

    Attributes:
        enabled: Whether the phase runs. Defaults to ``True``.
        max_iterations: The cap on fixed-point passes. Must be positive;
            constructing or assigning ``0`` raises ``ConfigError``. Defaults to
            ``100``.

    Examples:
        cfg = texform.RewriteConfig(max_iterations=50)
        cfg.enabled  # True
        cfg.max_iterations  # 50
    """

    enabled: bool
    max_iterations: int

    def __init__(
        self,
        enabled: bool = True,
        max_iterations: int = 100,
    ) -> None:
        """Construct a Rewrite phase configuration.

        Args:
            enabled: Whether the phase runs.
            max_iterations: The cap on fixed-point passes. Must be positive.

        Raises:
            ConfigError: If ``max_iterations`` is ``0``.
        """


class FinalizeAstConfig:
    """Complete FinalizeAst phase configuration.

    Nested under ``TransformConfig.finalize_ast``. The phase performs local AST
    cleanup such as merging adjacent ``Prime`` nodes and normalizing text
    sequences. Overlay with ``finalize_ast={"enabled": False}``.

    Attributes:
        enabled: Whether the phase runs. Defaults to ``True``.

    Examples:
        texform.FinalizeAstConfig().enabled  # True
    """

    enabled: bool

    def __init__(self, enabled: bool = True) -> None:
        """Construct a FinalizeAst phase configuration.

        Args:
            enabled: Whether the phase runs.
        """


class FlattenGroupsConfig:
    """Complete FlattenGroups phase configuration.

    Nested under ``TransformConfig.flatten_groups``. ``enabled`` governs whether
    the phase runs. ``preserve_rendered_spacing`` keeps groups whose only
    public-facing effect is rendered math spacing; it does not control
    serializer source whitespace (see ``SerializeOptions``). Structural guards
    stay on even when ``preserve_rendered_spacing`` is ``False``. Constructor
    defaults match the authoring / faithful strict pair (both ``True``); the
    ``corpus`` and ``equiv`` profiles leave ``preserve_rendered_spacing`` off.
    Overlay with ``flatten_groups={"enabled": False}``; a dict passed as
    ``config`` still raises ``ConfigError``.

    Attributes:
        enabled: Whether the phase runs. Defaults to ``True``.
        preserve_rendered_spacing: Keep groups whose only public-facing effect
            is rendered math spacing. Defaults to ``True``. This is not
            serializer source spacing.

    Examples:
        texform.FlattenGroupsConfig().enabled  # True
        texform.FlattenGroupsConfig().preserve_rendered_spacing  # True
        texform.FlattenGroupsConfig(enabled=False).enabled  # False
        texform.TransformConfig.corpus().flatten_groups.preserve_rendered_spacing  # False
    """

    enabled: bool
    preserve_rendered_spacing: bool

    def __init__(
        self,
        enabled: bool = True,
        preserve_rendered_spacing: bool = True,
    ) -> None:
        """Construct a FlattenGroups phase configuration.

        Args:
            enabled: Whether the phase runs.
            preserve_rendered_spacing: Keep groups whose only public-facing
                effect is rendered math spacing.
        """


class TransformConfig:
    """Complete transform configuration, nested by pipeline phase.

    Since 0.4.0 this is the only accepted ``config=`` type for ``transform`` /
    ``normalize``. A dict passed as ``config`` raises ``ConfigError``; use
    keyword overlays (``normalize(src, rewrite={"enabled": False})``) or
    construct this class. The constructor requires all four phase configs; the
    classmethods ``authoring()`` / ``faithful()`` / ``corpus()`` / ``equiv()``
    return the defaults a profile actually uses.

    The four attributes are shared references: ``cfg.rewrite.enabled = False``
    is visible through ``cfg.rewrite.enabled`` and takes effect when the object
    is passed as ``config``. Nested overlay values must be dicts, not these
    phase-config instances.

    Attributes:
        lower_attributes: The LowerAttributes phase config (shared reference).
        rewrite: The Rewrite phase config (shared reference).
        finalize_ast: The FinalizeAst phase config (shared reference).
        flatten_groups: The FlattenGroups phase config (shared reference).

    Examples:
        config = texform.TransformConfig(
            lower_attributes=texform.LowerAttributesConfig(),
            rewrite=texform.RewriteConfig(max_iterations=50),
            finalize_ast=texform.FinalizeAstConfig(),
            flatten_groups=texform.FlattenGroupsConfig(enabled=False),
        )
        config.rewrite.max_iterations  # 50
        texform.TransformConfig.corpus().flatten_groups.preserve_rendered_spacing  # False

    See Also:
        TransformEngine, RewriteConfig, LowerAttributesConfig, FinalizeAstConfig, FlattenGroupsConfig
    """

    lower_attributes: LowerAttributesConfig
    rewrite: RewriteConfig
    finalize_ast: FinalizeAstConfig
    flatten_groups: FlattenGroupsConfig

    def __init__(
        self,
        *,
        lower_attributes: LowerAttributesConfig,
        rewrite: RewriteConfig,
        finalize_ast: FinalizeAstConfig,
        flatten_groups: FlattenGroupsConfig,
    ) -> None:
        """Construct a transform configuration. All four phases are required.

        Args:
            lower_attributes: The LowerAttributes phase config.
            rewrite: The Rewrite phase config.
            finalize_ast: The FinalizeAst phase config.
            flatten_groups: The FlattenGroups phase config.

        Raises:
            TypeError: If a required phase argument is missing. Start with a
                profile classmethod such as ``TransformConfig.corpus()`` to
                change only selected fields.
        """

    @classmethod
    def authoring(cls) -> TransformConfig:
        """Return the transform config the ``authoring`` profile uses by default."""

    @classmethod
    def faithful(cls) -> TransformConfig:
        """Return the transform config the ``faithful`` profile uses by default."""

    @classmethod
    def corpus(cls) -> TransformConfig:
        """Return the transform config the ``corpus`` profile uses by default."""

    @classmethod
    def equiv(cls) -> TransformConfig:
        """Return the transform config the ``equiv`` profile uses by default."""


def count_targets(
    src: str,
    config: ParseConfig | None = None,
    *,
    knowledge_base: KnowledgeBase | None = None,
) -> dict[str, int]:
    """Count command, environment, and character targets in a LaTeX formula.

    This is a Python-only helper for corpus analysis. The JavaScript binding
    does not provide an equivalent function. It parses the source and reports
    aggregate counts rather than returning a tree, so it requires a complete
    parse.

    Args:
        src: The LaTeX source string.
        config: A ``ParseConfig``, or ``None`` for the defaults.
        knowledge_base: Shared knowledge, or ``None`` for the process-wide default.

    Returns:
        A dict mapping a prefixed target key to its occurrence count. Keys are
        prefixed by kind: ``cmd:`` for commands, ``env:`` for environments, and
        ``char:`` for named character commands such as ``\\alpha``.

    Raises:
        ParseError: If the source does not parse into a complete tree.

    Examples:
        texform.count_targets(r"\\frac{x}{y} + \\alpha")  # {'cmd:frac': 1, 'char:alpha': 1}

    See Also:
        list_packages
    """

def validate_argspec(spec: str) -> ValidateArgspecResult:
    """Validate an xparse-style argspec string and report its parsed slots.

    Use it to self-check an argspec before injecting a custom command into a
    ``Parser``. It never raises on a malformed spec; instead the result's
    ``valid`` is ``False`` and ``error`` carries the reason.

    Args:
        spec: The argspec string, such as ``"o m"``, ``"s m{}"``, or
            ``"d<(,)><[,]>"``.

    Returns:
        A ``ValidateArgspecResult`` dict: ``valid``, ``error``, ``arg_count``, and
        ``parsed`` (the per-slot breakdown when valid).

    Examples:
        texform.validate_argspec("o m")  # {'valid': True, 'error': None, 'arg_count': 2, 'parsed': [...]}

    See Also:
        ValidateArgspecResult, ParsedArgSpecSlot
    """

def list_packages() -> list[PackageInfo]:
    """List the built-in knowledge packages with their record counts.

    The returned names are the package identifiers accepted by the ``packages``
    argument of ``KnowledgeBase``.

    Returns:
        A list of ``PackageInfo`` dicts, each ``{"name": str, "commands": int,
        "environments": int, "characters": int, "delimiters": int}``.

    Examples:
        texform.list_packages()  # [{'name': 'ams', 'commands': 45, 'environments': 28, 'characters': 241, 'delimiters': 8}, ...]

    See Also:
        PackageInfo, Parser, TransformEngine
    """

def default_packages() -> list[str]:
    """Return the packages a ``KnowledgeBase`` loads when ``packages`` is omitted.

    Names are in default import order (``"base"`` first, with ``"ams"`` before
    ``"mathtools"``). Package order sets precedence like LaTeX ``\\usepackage``;
    ``physics`` is excluded because it redefines standard commands. Appending
    ``"physics"`` lets it override ``"braket"``, while placing ``"braket"``
    after ``"physics"`` matches MathJax.

    Returns:
        The default package names.

    Examples:
        texform.KnowledgeBase([*texform.default_packages(), "physics"])

    See Also:
        list_packages, KnowledgeBase
    """

def list_rules() -> list[RuleInfo]:
    """List the built-in rewrite rules, sorted by key.

    The returned keys are the rule identifiers accepted by the
    ``disable_rules`` argument of ``TransformEngine`` and reported in rewrite
    statistics. A rule runs only when the engine's profile selects its level and
    the knowledge base enables one of its packages.

    Returns:
        A list of ``RuleInfo`` dicts, each ``{"key": str, "level": str,
        "summary": str, "enabled_by_packages": list[str]}``.

    Examples:
        [rule for rule in texform.list_rules() if rule["key"] == "base/over-to-frac"]
        # [{'key': 'base/over-to-frac', 'level': 'authoring', 'summary': ..., ...}]

    See Also:
        RuleInfo, TransformEngine
    """

Style = Literal["spaced", "compact"]
"""Spaced output is byte-stable; compact preserves structure and text idempotency."""

class SerializeOptions(TypedDict, total=False):
    """Options for ``Document.to_latex``, ``Document.to_latex_fragments``, and ``serialize``.

    Passed as keywords. Omitted or ``None`` ``style`` selects the default
    spaced style. Unknown keys and invalid values raise ``ConfigError``. For a
    task-oriented walkthrough, see the Serialization guide.

    Attributes:
        style: ``"spaced"`` separates every token and is byte-stable across
            releases. ``"compact"`` keeps only required spaces and drops braces
            around single-token scripts; it preserves parsed structure, but its
            layout may improve across releases.

    Examples:
        doc = texform.Parser().parse(r"\\frac{a}{b}+x_i^2")["document"]
        doc.to_latex()                  # '\\frac { a } { b } + x _ { i } ^ { 2 }'
        doc.to_latex(style="compact")   # '\\frac{a}{b}+x_i^2'

    See Also:
        Document.to_latex, serialize
    """
    style: Style | None


def serialize(node: SyntaxNode, **options: Unpack[SerializeOptions]) -> str:
    """Render a ``SyntaxNode`` dict to LaTeX text.

    This is the free-function counterpart to ``Document.to_latex()``; both take
    the same keyword options. ``Error`` nodes round-trip their captured snippet,
    ordinary ``Prime`` nodes emit ``\prime`` symbols, pure prime superscripts
    serialize compactly as ``f'`` / ``f''``, and the
    serializer guarantees text idempotency. For the conceptual model, see the
    Serialization guide. It checks only the structure, not conformance to any knowledge base.

    Args:
        node: A ``SyntaxNode`` dict, typically from ``Document.to_syntax()`` or a
            stored snapshot.
        **options: Serializer style overlays. Omitted keys and explicit ``None``
            keep the default (spaced) style.

    Returns:
        The serialized LaTeX string.

    Raises:
        ConfigError: If an option key is unknown or a value has the wrong type.

    Examples:
        result = texform.Parser().parse(r"x^2")
        document = result["document"]
        assert document is not None
        syntax = document.to_syntax()
        texform.serialize(syntax)                                            # 'x ^ { 2 }'
        texform.serialize(syntax, style="compact")                          # 'x^2'

    See Also:
        SerializeOptions, Document.to_latex, Serialization
    """
