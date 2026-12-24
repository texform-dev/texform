/**
 * An argument slot of a {@link Node}'s argument list: either a present
 * {@link Argument} or an empty slot (`null`/`undefined`).
 *
 * Optional argument slots that were not supplied in the source surface as the
 * empty value rather than being dropped, so a slot's index stays stable.
 */
export type ArgumentSlot = Argument | null | undefined;

/**
 * Parser strictness configuration overlay, as a plain object with camelCase
 * keys. All fields are optional; `null` / `undefined` means not set. Unknown
 * keys, snake_case keys, arrays in object positions, and wrong scalar types
 * throw {@link TexformConfigError} with a path.
 *
 * The two boolean axes are orthogonal: {@link ParseConfig.rejectUnknown}
 * controls how unknown names are handled, while
 * {@link ParseConfig.abortOnError} controls whether the parser stops at
 * the first error or keeps recovering. Neither implies the other, and neither
 * is equivalent to the resulting tree's {@link Document.hasErrors} signal.
 *
 * @example
 * ```ts
 * new Parser().parse(String.raw`\foobar{x}`, {
 *   rejectUnknown: true,
 *   abortOnError: true,
 * });
 * ```
 */
export interface ParseConfig {
  /**
   * Reject unknown command and environment names. Default `false`.
   *
   * When `true`, an unknown command or environment becomes an
   * `unknown-command` / `unknown-environment` diagnostic. When `false`, unknown
   * names are preserved as `known: false` nodes for lenient exploration.
   */
  rejectUnknown?: boolean;
  /**
   * Stop at the first error per item instead of recovering. Default `false`.
   *
   * When `true` (strict), the parser stops at the first error per item and
   * produces no recovery `Error` nodes. When `false` (lenient), it keeps
   * collecting diagnostics and emits `Error` placeholder nodes. The
   * max-group-depth guard emits an `Error` node regardless of this setting.
   * This is a parse-strictness knob, distinct from {@link Document.hasErrors},
   * which is a property of the resulting tree.
   */
  abortOnError?: boolean;
  /**
   * Maximum group nesting depth before the parser aborts a group. Default
   * `128`. Exceeding it emits a `max-group-depth-exceeded` diagnostic and an
   * `Error` node unconditionally.
   */
  maxGroupDepth?: number;
}

/**
 * The category of a {@link ParseDiagnostic}.
 *
 * Each variant names a distinct recoverable or rejected parse condition, such
 * as an unknown command, an argument-validation failure, or an unclosed inline
 * math span.
 */
export type ParseDiagnosticKind =
  | "ambiguous-infix"
  | "argument-validation"
  | "command-mode-error"
  | "comment-truncated-argument"
  | "duplicate-script"
  | "environment-mode-error"
  | "environment-name-mismatch"
  | "invalid-character"
  | "left-right-delimiter"
  | "max-group-depth-exceeded"
  | "max-recursion-depth-exceeded"
  | "missing-script-operand"
  | "text-script-error"
  | "unclosed-environment"
  | "unclosed-group"
  | "unclosed-inline-math"
  | "unexpected-math-shift"
  | "unexpected-token"
  | "unknown-command"
  | "unknown-environment";

/**
 * How aggressively a transform rule may rewrite, layered from least to most
 * destructive of stylistic detail.
 *
 * A rule level is the first profile that accepts a rule's output as a
 * suitable product; it is orthogonal to a rule's equivalence guarantee.
 */
export type RuleLevel = "authoring" | "faithful" | "corpus" | "equiv";

/**
 * Normalization profile selecting the canonical form for one downstream
 * scenario: `authoring` (polished author-facing output), `faithful` (same
 * rendered formula, convenience macros expanded), `corpus` (training-data
 * normalization, layout hints dropped), or `equiv` (aggressive
 * canonicalization for equivalence comparison).
 *
 * @see {@link TransformEngineOptions}
 */
export type TransformProfile = "authoring" | "faithful" | "corpus" | "equiv";

/**
 * A source byte range, half-open as `[start, end)`, indexing into the original
 * LaTeX input.
 */
export interface Span {
  /** Inclusive start byte offset. */
  start: number;
  /** Exclusive end byte offset. */
  end: number;
}

/**
 * One nested context frame attached to a {@link ParseDiagnostic}, locating the
 * enclosing construct (such as the command or environment) the error occurred
 * within.
 */
export interface ParseDiagnosticContext {
  /** Human-readable label for the enclosing construct. */
  label: string;
  /** Source span of the enclosing construct. */
  span: Span;
}

/**
 * One diagnostic emitted while parsing, describing a recovered or rejected
 * condition.
 *
 * Diagnostics are a separate channel from `Error` placeholder nodes: a
 * diagnostic does not by itself make an otherwise editable tree read-only.
 * Within a parser-produced result, however, a tree that
 * {@link Document.hasErrors} always comes with at least one diagnostic.
 *
 * @see {@link ParseResult}
 */
export interface ParseDiagnostic {
  /** The diagnostic category. */
  kind: ParseDiagnosticKind;
  /** Human-readable description of the problem. */
  message: string;
  /** Source span the diagnostic points at. */
  span: Span;
  /** Tokens the parser expected at this position; may be empty. */
  expected: string[];
  /** The token actually found, or `null`. */
  found: string | null;
  /** Enclosing-construct frames, outermost-relevant first; may be empty. */
  contexts: ParseDiagnosticContext[];
}

/**
 * Content mode as it appears in a {@link SyntaxNode} snapshot: `"Math"` or
 * `"Text"` (capitalized snapshot form).
 *
 * @see {@link RuntimeContentMode}
 */
export type SyntaxContentMode = "Math" | "Text";

/**
 * Content mode as reported by the runtime tree API: `"math"` or `"text"`
 * (lowercase form used by {@link Node.contentMode} and the `mode` arguments of
 * lookup methods).
 *
 * @see {@link SyntaxContentMode}
 */
export type RuntimeContentMode = "math" | "text";

/**
 * A delimiter token in {@link SyntaxNode} snapshot form: the literal `"None"`,
 * a single character (`{ Char }`), or a control sequence (`{ Control }`).
 * Runtime views use delimiter strings instead: `.`, one character, or a
 * backslash-prefixed control sequence such as `\langle`.
 */
export type Delimiter = "None" | { Char: string } | { Control: string };

/**
 * The kind of a group in {@link SyntaxNode} snapshot form: an `Explicit` brace
 * group, an `Implicit` group, a `Delimited` group carrying its `left`/`right`
 * delimiters, or an `InlineMath` group.
 *
 * @see {@link GroupKindRef}
 */
export type GroupKind =
  | "Explicit"
  | "Implicit"
  | { Delimited: { left: Delimiter; right: Delimiter } }
  | "InlineMath";

/**
 * The kind of a group in runtime view form, with a `kind` discriminator.
 * Returned by {@link Node.groupKind}; the discriminator keeps its capitalized
 * form (`'Explicit'`, `'Delimited'`, ...). A `Delimited` group carries
 * `left` and `right` delimiter strings.
 *
 * @see {@link GroupKind}
 */
export type GroupKindRef =
  | { kind: "Explicit" }
  | { kind: "Implicit" }
  | { kind: "Delimited"; left: string; right: string }
  | { kind: "InlineMath" };

/**
 * The syntactic kind of a command argument in {@link SyntaxNode} snapshot form
 * (mandatory, optional, starred, group, until, or delimited/paired).
 * Until forms carry `close`; delimited/paired forms carry `open` and `close`.
 *
 * @see {@link ArgSpecFormInfo}
 */
export type ArgumentKind =
  | "Mandatory"
  | "Optional"
  | "Star"
  | "Group"
  | { Until: { close: Delimiter } }
  | { Delimited: { open: Delimiter; close: Delimiter } }
  | { Paired: { open: Delimiter; close: Delimiter } };

/**
 * The lossless, immutable parse snapshot — the single serde wire format.
 *
 * `SyntaxNode` is a plain object (not a class instance) that backs JSON
 * snapshots, transport across the binding, and test fixtures. It can represent
 * a partial parse: unparseable fragments survive as `Error` nodes. It carries
 * no editing behavior; bridge it into an editable tree with
 * {@link Document.fromSyntax}, and recover one with {@link Document.toSyntax}.
 * The two conversions are symmetric over every node kind, including `Error` and
 * `Prime`. A `Prime` node represents symbols in the current math list;
 * `Scripted` supplies any superscript binding. A leading quote has an empty
 * group as its scripted base. External snapshots cannot infer the old intent
 * of a bare `Prime` node; reparse the source or update the tree explicitly.
 *
 * @see {@link Document}
 */
export type SyntaxNode =
  | { Root: { mode: SyntaxContentMode; children: SyntaxNode[] } }
  | {
      Group: {
        mode: SyntaxContentMode;
        kind: GroupKind;
        children: SyntaxNode[];
      };
    }
  | { Command: { name: string; args: ArgumentSlot[]; known: boolean } }
  | {
      Infix: {
        name: string;
        args: ArgumentSlot[];
        left: SyntaxNode;
        right: SyntaxNode;
      };
    }
  | { Declarative: { name: string; args: ArgumentSlot[] } }
  | {
      Environment: {
        name: string;
        args: ArgumentSlot[];
        known: boolean;
        body: SyntaxNode;
      };
    }
  | {
      Scripted: {
        base: SyntaxNode;
        subscript?: SyntaxNode;
        superscript?: SyntaxNode;
      };
    }
  | { Prime: { count: number } }
  | { Error: { message: string; snippet: string } }
  | { Text: string }
  | { Char: string }
  | "ActiveSpace"
  | "AlignmentTab";

/**
 * A present command/environment argument in {@link SyntaxNode} snapshot form,
 * pairing its syntactic {@link ArgumentKind} with its parsed
 * {@link ArgumentValue}.
 */
export interface Argument {
  /** The argument's syntactic kind (mandatory, optional, delimited, ...). */
  kind: ArgumentKind;
  /** Whether the argspec slot was prefixed with `!`. */
  no_leading_space?: boolean;
  /** The argument's parsed value. */
  value: ArgumentValue;
}

/**
 * The parsed value carried by an {@link Argument} in snapshot form: math or
 * text content, a delimiter, a literal string without control sequences, a single
 * control sequence, a dimension such as `2pt` or `0.9\textwidth`, an integer, a unitless real number, a
 * key=value list, a column spec, or a boolean flag.
 *
 * @see {@link ArgRef}
 */
export type ArgumentValue =
  | { MathContent: SyntaxNode }
  | { TextContent: SyntaxNode }
  | { OperatorNameContent: SyntaxNode }
  | { Delimiter: Delimiter }
  | { CSName: string }
  | { ControlSequence: string }
  | { Dimension: string }
  | { Integer: string }
  | { Real: string }
  | { KeyVal: string }
  | { Column: string }
  | { Boolean: boolean };

/**
 * The runtime kind of a {@link Node}, read from the lowercase
 * {@link Node.kind} property.
 *
 * Note the casing convention: node kinds are lowercase strings (`'command'`,
 * `'scripted'`), unlike the capitalized discriminators inside argument and
 * group views (`arg.kind === 'Math'`, `groupKind().kind === 'Explicit'`).
 */
export type NodeKind =
  | "root"
  | "group"
  | "command"
  | "infix"
  | "declarative"
  | "environment"
  | "scripted"
  | "prime"
  | "text"
  | "char"
  | "activeSpace"
  | "alignmentTab"
  | "error";

/** The delimiter form of an argument slot; `close` is present for `until`, and both `open` and `close` for `delimited` and `paired` forms. */
export type ArgForm = { kind: "mandatory" | "optional" | "star" | "group" | "until" | "delimited" | "paired"; open?: string; close?: string };

/** The parent slot a {@link Node} fills; `index` is set for indexed slots such as children and arguments. */
export type NodeSlot = { kind: "child" | "arg" | "script_base" | "subscript" | "superscript" | "infix_left" | "infix_right" | "env_body"; index: number | null };

/**
 * A command/environment argument in runtime view form, returned by
 * {@link Node.arg} and {@link Node.argSlots}.
 *
 * Content kinds (`Math`, `Text`, `OperatorName`) carry a live `node` {@link Node} handle; leaf
 * kinds (`Delimiter`, `CSName`, `ControlSequence`, `Dimension`, `Integer`,
 * `Real`, `KeyVal`, `Column`, `Boolean`) carry a `value`. `CSName` values are
 * names without control sequences (label keys, color names); `ControlSequence`
 * values include their backslash (`\abs`). `Delimiter` values use source strings. The `kind` discriminator keeps its capitalized
 * form.
 *
 * @see {@link ArgForm}
 */
export type ArgRef = { form: ArgForm } & (
  | { kind: "Math"; node: Node }
  | { kind: "Text"; node: Node }
  | { kind: "OperatorName"; node: Node }
  | { kind: "Delimiter"; value: string }
  | { kind: "CSName"; value: string }
  | { kind: "ControlSequence"; value: string }
  | { kind: "Dimension"; value: string }
  | { kind: "Integer"; value: string }
  | { kind: "Real"; value: string }
  | { kind: "KeyVal"; value: string }
  | { kind: "Column"; value: string }
  | { kind: "Boolean"; value: boolean });

/**
 * A slot value accepted by construction and editing methods: a `string` is the source written inside the slot's boundaries, a detached {@link Node} is content, `boolean` sets a star slot, `null` omits an optional slot, and `{ value, open, close }` selects an explicit delimiter pair.
 */
export type Arg = Node | string | boolean | null | { value: Arg; open: string; close: string };
/**
 * Options for the `create*` methods. `mode` is the context mode of the detached subtree. It defaults to text for `createInlineMath`, math for
 * `createDelimitedGroup`, `createScripted`, `createPrime`, and `createInfix`, the group's own
 * mode for `createGroup`, and the document root mode otherwise.
 */
export interface ConstructionOptions { mode?: RuntimeContentMode; }

/**
 * The outcome of {@link Parser.parse} (and {@link TransformEngine.parse}): an
 * optional {@link Document} plus the diagnostics emitted while parsing.
 *
 * There are exactly three honest states, and `parse` never throws on malformed
 * input nor fabricates a placeholder tree:
 *
 * @remarks
 * - **Hard failure** — `document` is `null`; the failure is described entirely
 *   by `diagnostics`.
 * - **Clean parse** — `document` is a complete, editable tree with
 *   `hasErrors() === false`. Empty input (`''`) lands here, not in `null`.
 * - **Partial parse** — `document` is present with `hasErrors() === true`;
 *   recovery preserved the unparseable parts as read-only `Error` nodes.
 *
 * @see {@link Document}
 */
export interface ParseResult {
  /** The parsed document, or `null` on a hard failure with no tree. */
  document: Document | null;
  /** Diagnostics emitted while parsing; may be empty on a clean parse. */
  diagnostics: ParseDiagnostic[];
}

/** Closed semantic categories emitted by fragmented serialization. */
export type FragmentKind =
  | "control_sequence"
  | "character"
  | "delimiter"
  | "text"
  | "raw"
  | "error";

/** Syntactic roles emitted by fragmented serialization. */
export type FragmentRole =
  | "head"
  | "open"
  | "close"
  | "name"
  | "operator"
  | "delimiter"
  | "value"
  | "leaf";

/** One non-empty serialization fragment with UTF-8 byte offsets and syntactic provenance. */
export interface SerializationFragment {
  /** Fragment text, decoded from bytes `[startByte, endByte)` of the UTF-8 encoding of `latex`. */
  text: string;
  /** Inclusive UTF-8 byte offset into {@link FragmentedLatex.latex}, not a JavaScript UTF-16 index. */
  startByte: number;
  /** Exclusive UTF-8 byte offset into {@link FragmentedLatex.latex}, not a JavaScript UTF-16 index. */
  endByte: number;
  /** Semantic category of the fragment. */
  kind: FragmentKind;
  /** Syntactic role of the fragment within its emitting AST construct. */
  role: FragmentRole;
  /** Root-relative path of the emitting AST node, always accepted by {@link Document.nodeAt}. */
  nodePath: string;
  /** Immediate slot on `nodePath` that this fragment belongs to, or `null` for node-owned fragments. Protective braces share the same `(nodePath, slot)` as the slot's outer delimiters, so consumers pairing delimiters should use a stack. */
  slot: NodeSlot | null;
  /** Semantic math/text mode of the fragment, independent of spacing policy. */
  mode: "math" | "text";
}

/** Serialized LaTeX and fragments produced by the same serializer traversal. */
export interface FragmentedLatex {
  /** Serialized LaTeX string, identical to {@link Document.toLatex}. */
  latex: string;
  /** Ordered, non-overlapping, non-empty fragments. Gaps contain serializer-inserted spacing. Empty error snippets emit no fragment. */
  fragments: SerializationFragment[];
}

/** Preorder node columns; field names stay snake_case in both bindings. */
export interface NodeTable {
  kind: Array<"Root" | "Group" | "Command" | "Infix" | "Declarative" | "Environment" | "Scripted" | "Prime" | "Text" | "Char" | "ActiveSpace" | "AlignmentTab" | "Error">;
  parent: number[];
  slot: Array<NodeSlot["kind"] | null>;
  slot_index: number[];
  depth: number[];
  mode: RuntimeContentMode[];
  name: Array<string | null>;
  value: Array<string | null>;
  known: Array<boolean | null>;
  group_kind: Array<"explicit" | "implicit" | "delimited" | "inline_math" | null>;
  left: Array<string | null>;
  right: Array<string | null>;
}

/** All argument slots, ordered by owner row and slot index. */
export interface ArgumentTable {
  owner: number[];
  index: number[];
  form: Array<ArgForm["kind"] | null>;
  present: boolean[];
  value_kind: Array<"math" | "text" | "operator_name" | "delimiter" | "cs_name" | "control_sequence" | "dimension" | "integer" | "real" | "key_val" | "column" | "boolean" | null>;
  value: Array<string | null>;
  content: number[];
  open: Array<string | null>;
  close: Array<string | null>;
}

/** Tree columns for bulk structural analysis with Arrow or DataFrame tools. */
export interface ColumnarTree {
  nodes: NodeTable;
  args: ArgumentTable;
}

/**
 * The editable LaTeX document tree — the working format you read, mutate,
 * serialize, and transform.
 *
 * Reads go through read-only {@link Node} handles; edits are validated eagerly
 * and throw {@link TexformEditError} on misuse, so no internal failure ever
 * corrupts the tree. A tree that {@link Document.hasErrors} is read-only and
 * fixed that way at construction: every editing method then throws.
 *
 * `Document` is a live WASM-backed class instance, not plain data. Documents
 * share an immutable KnowledgeBase with their parser or engine. Transform accepts any complete document with the same knowledge-base identity.
 *
 * @see {@link Node}
 * @see {@link TransformEngine}
 * @see {@link Parsing}
 * @example
 * ```ts
 * import { Document } from 'texform';
 *
 * const doc = new Document();
 * doc.toLatex(); // ''
 * ```
 */
export class Document {
  /** The immutable knowledge base bound to this document. Construction and edits are checked against it; `toLatex` is not. */
  knowledgeBase(): KnowledgeBase;
  /** Deep-copy the tree into a new document with new node identities, sharing this document's knowledge base. */
  clone(): Document;
  /**
   * Construct an empty math-mode document holding a single empty root.
   *
   * This is a complete tree (`hasErrors()` is `false`) — the same legal state
   * an empty parse produces. The document is editable and serializable, and it
   * shares the default KnowledgeBase unless one is supplied.
   */
  constructor(options?: {
    knowledgeBase?: KnowledgeBase;
    mode?: RuntimeContentMode;
  });
  /**
   * Build a document from a {@link SyntaxNode} snapshot.
   *
   * Invalid external syntax is rejected rather than corrupting the tree.
   * `fromSyntax` and {@link Document.toSyntax} are symmetric over every node
   * kind, including `Error` and `Prime`. A bare `Prime` is a symbol, not a
   * shorthand superscript. The imported document is
   * bound to the supplied KnowledgeBase or the shared default.
   *
   * @param node - A `SyntaxNode` object, typically produced by `toSyntax()`.
   * @returns The reconstructed editable document.
   * @remarks Throws {@link TexformConformanceError} if the snapshot does not conform to the knowledge base.
   * @example
   * ```ts
   * import { Document, Parser } from 'texform';
   *
   * const result = new Parser().parse(String.raw`\frac{x}{y}`);
   * if (!result.document) throw new Error('parse failed');
   * const syntax = result.document.toSyntax();
   * const doc = Document.fromSyntax(syntax);
   * ```
   */
  static fromSyntax(
    node: SyntaxNode,
    options?: { knowledgeBase?: KnowledgeBase },
  ): Document;
  /**
   * Release the WASM handle for this document immediately.
   *
   * Prefer a `using` declaration so `[Symbol.dispose]()` runs at scope exit.
   * After `free()`, further use is invalid. Skipping `free()` is safe:
   * garbage collection still reclaims the handle, just not at a determined
   * time. Call `free()` (or use `using`) when many short-lived documents
   * would otherwise accumulate WASM memory.
   */
  free(): void;
  /**
   * Release the WASM handle. Same as {@link Document.free}; used by `using`.
   */
  [Symbol.dispose](): void;
  /**
   * Return the root {@link Node} of the tree.
   *
   * The root is unique and parentless; it is the document's top-level container
   * node — a `Root` node, not a `Group` — and its children are the top-level
   * content.
   *
   * @returns The root node handle.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`\frac{x}{y}`).document;
   * doc.root().kind; // 'root'
   * ```
   */
  root(): Node;
  /**
   * Whether the tree contains any `Error` placeholder node.
   *
   * This is a cheap O(1) signal, independent of the
   * {@link ParseConfig.abortOnError} parse-strictness knob and separate
   * from structural validity. A tree that has errors is read-only.
   *
   * @returns `true` if any `Error` node is present.
   * @example
   * ```ts
   * new Parser().parse(String.raw`\sqrt[`).document.hasErrors(); // true
   * ```
   */
  hasErrors(): boolean;
  /**
   * Whether the document rejects edits.
   *
   * Read-only-ness is fixed at construction and is equivalent to
   * {@link Document.hasErrors}: a tree containing error nodes cannot be edited,
   * so its error count cannot change.
   *
   * @returns `true` if every editing method will throw.
   */
  isReadOnly(): boolean;
  /**
   * Return the `Error` placeholder {@link Node} handles in the tree.
   *
   * @returns An array of the `Error` nodes; empty when `hasErrors()` is false.
   */
  errors(): Node[];
  /**
   * Return every command {@link Node} in the tree whose name equals `name`.
   *
   * @param name - The command name to match, without the leading backslash.
   * @returns The matching command node handles.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`\frac{x}{y} + \frac{a}{b}`).document;
   * doc.findCommands('frac').length; // 2
   * ```
   */
  findCommands(name: string): Node[];
  /**
   * Return every environment {@link Node} in the tree whose name equals `name`.
   *
   * @param name - The environment name to match.
   * @returns The matching environment node handles.
   */
  findEnvironments(name: string): Node[];
  /**
   * Create a detached single-character node owned by this document.
   *
   * The node is not in the tree until attached with an edit method such as
   * {@link Document.appendChild}. Every `create*` method takes `options.mode` to construct in another context; see {@link ConstructionOptions} for the defaults.
   *
   * @param value - The single character. `"&"` is a literal ampersand written `\&`.
   * @returns The detached node handle.
   * @remarks Throws {@link TexformConformanceError} if the character cannot be
   * written in that mode, such as `\`, `^`, `~`, or a math-mode space, and
   * {@link TexformEditError} if the document is read-only.
   */
  createChar(value: string, options?: ConstructionOptions): Node;
  /** Create a detached text node. Throws {@link TexformConformanceError} if the text cannot be written in the mode. */
  createText(value: string, options?: ConstructionOptions): Node;
  /** Create a detached active-space node. */
  createActiveSpace(options?: ConstructionOptions): Node;
  /** Create a detached unescaped `&` cell separator. Use `createChar("&")` for a literal ampersand. */
  createAlignmentTab(options?: ConstructionOptions): Node;
  /**
   * Create a detached brace group built in its own `mode`.
   *
   * @param mode - The group's content mode and context.
   * @param children - Detached nodes or source strings. A string is parsed in `mode` and its nodes are spliced into the list, so one string may yield several children.
   * @remarks Throws {@link TexformParseError} for source that does not parse cleanly, {@link TexformConformanceError} for a child built in another mode or an infix with siblings, and {@link TexformEditError} for an attached, foreign, or repeated child.
   * @example
   * ```ts
   * const group = doc.createGroup('math', ['x^2', doc.createChar('y')]);
   * ```
   */
  createGroup(mode: RuntimeContentMode, children?: (Node | string)[], options?: ConstructionOptions): Node;
  /**
   * Create a detached `\left...\right` group, built in math mode by default.
   *
   * @param left - The left delimiter source, such as `"("` or `"\\langle"`.
   * @param right - The right delimiter source.
   * @param children - Nodes or source strings, spliced as in {@link Document.createGroup}.
   * @remarks Throws {@link TexformConformanceError} for a delimiter that is neither `.` nor registered in the knowledge base, plus the conditions of `createGroup`.
   */
  createDelimitedGroup(left: string, right: string, children?: (Node | string)[], options?: ConstructionOptions): Node;
  /**
   * Create a detached `$...$` group of math children, in a text context by default.
   *
   * @param children - Nodes or source strings, spliced as in {@link Document.createGroup}.
   * @remarks Same failure conditions as `createGroup`.
   */
  createInlineMath(children?: (Node | string)[], options?: ConstructionOptions): Node;
  /**
   * Create a detached scripted node, built in math mode by default.
   *
   * @param base - The base node or source.
   * @param sub - The subscript node or source, or `null` for none.
   * @param sup - The superscript node or source, or `null` for none.
   * @remarks Throws {@link TexformConformanceError} if both scripts are absent or the base is a scripted node, an infix, or an alignment tab, and {@link TexformParseError} for invalid source.
   * @example
   * ```ts
   * doc.appendChild(doc.root(), doc.createScripted('x', null, '2'));
   * ```
   */
  createScripted(base: Node | string, sub?: Node | string | null, sup?: Node | string | null, options?: ConstructionOptions): Node;
  /**
   * Create a detached run of `count` primes, built in math mode by default.
   *
   * @remarks Throws {@link TexformConformanceError} if `count` is not positive.
   */
  createPrime(count: number, options?: ConstructionOptions): Node;
  /**
   * Create a detached infix command such as `\over`, built in math mode by default.
   *
   * @param left - The left operand node or source.
   * @param right - The right operand node or source.
   * @param args - Values for extra slots, such as the dimension of `\above`.
   * @remarks Throws {@link TexformConformanceError} under the conditions of `createCommand`, except the record must be infix.
   */
  createInfix(name: string, left: Node | string, right: Node | string, args?: Arg[] | null, options?: ConstructionOptions): Node;
  /**
   * Create a detached prefix command.
   *
   * @param name - The command name without the leading backslash. A name missing from the knowledge base creates an unknown command without arguments.
   * @param args - Values for every signature slot, or only the required slots to omit optional and star slots. See {@link Arg}.
   * @remarks Throws {@link TexformConformanceError} if the name is not a prefix command (the message names the right constructor, such as `createDeclarative` for `bf`), the argument count is wrong, or an argument does not fit its slot; {@link TexformParseError} for invalid source arguments.
   * @example
   * ```ts
   * doc.appendChild(doc.root(), doc.createCommand('sqrt', ['x']));
   * doc.toLatex(); // '\\sqrt { x }'
   * ```
   */
  createCommand(name: string, args?: Arg[] | null, options?: ConstructionOptions): Node;
  /** Create a detached declarative command such as `\bf`. Same conditions as {@link Document.createCommand}, except the record must be declarative. */
  createDeclarative(name: string, args?: Arg[] | null, options?: ConstructionOptions): Node;
  /**
   * Create a detached environment.
   *
   * @param name - The environment name. An unknown environment takes no arguments and uses the surrounding mode.
   * @param args - Slot values, as for {@link Document.createCommand}.
   * @param body - A detached group in the body mode, a source string parsed in the recorded body mode, a list whose source strings are spliced as in {@link Document.createGroup}, or `null` for an empty body.
   * @remarks Throws {@link TexformConformanceError} if an argument does not fit the signature or the body is not a group in the body mode, and {@link TexformParseError} for invalid source.
   */
  createEnvironment(name: string, args?: Arg[] | null, body?: Node | string | (Node | string)[] | null, options?: ConstructionOptions): Node;
  /**
   * Parse source into a detached implicit group, in `options.mode` or the root mode.
   *
   * @remarks Throws {@link TexformParseError} with the diagnostics if the source does not parse cleanly.
   */
  parseFragment(source: string, options?: ConstructionOptions): Node;
  /**
   * Append `child` as the last child of `parent`.
   *
   * @param parent - The container node to append into.
   * @param child - The node to append.
   * @remarks Throws {@link TexformEditError} if the document is read-only,
   * either node is foreign or missing, `parent` is not a container, or the move
   * would create a cycle.
   */
  appendChild(parent: Node, child: Node): void;
  /**
   * Insert `child` at position `index` among `parent`'s children.
   *
   * @param parent - The container node.
   * @param index - The zero-based insertion index.
   * @param child - The node to insert.
   * @remarks Throws {@link TexformEditError} if the document is read-only,
   * either node is foreign or missing, `parent` is not a container, `index` is
   * out of range, or the move would create a cycle.
   */
  insertChild(parent: Node, index: number, child: Node): void;
  /**
   * Insert `node` immediately before the sibling `anchor`.
   *
   * @param anchor - The sibling to insert before.
   * @param node - The node to insert.
   * @remarks Throws {@link TexformEditError} if the document is read-only,
   * either node is foreign or missing, `anchor` has no parent (such as the
   * root), or the move would create a cycle.
   */
  insertBefore(anchor: Node, node: Node): void;
  /**
   * Insert `node` immediately after the sibling `anchor`.
   *
   * @param anchor - The sibling to insert after.
   * @param node - The node to insert.
   * @remarks Same failure conditions as {@link Document.insertBefore}.
   */
  insertAfter(anchor: Node, node: Node): void;
  /**
   * Replace `target` in place with `replacement`.
   *
   * @param target - The node to replace.
   * @param replacement - The node to put in its place.
   * @remarks Throws {@link TexformEditError} if the document is read-only,
   * either node is foreign or missing, `target` is the root, or the move would
   * create a cycle.
   */
  replaceWith(target: Node, replacement: Node): void;
  /**
   * Wrap `target` inside the container `wrapper`.
   *
   * `wrapper` takes `target`'s place in the tree and `target` becomes its
   * child.
   *
   * @param target - The node to wrap.
   * @param wrapper - The container node to wrap it in.
   * @returns The `wrapper` node, now positioned in the tree.
   * @remarks Throws {@link TexformEditError} if the document is read-only,
   * either node is foreign or missing, `wrapper` is not a container, or
   * `target` is the root.
   */
  wrap(target: Node, wrapper: Node): Node;
  /**
   * Unwrap a group, splicing its children into its parent in place.
   *
   * @param group - The group node to dissolve.
   * @returns The freed child node handles, now in the parent.
   * @remarks Throws {@link TexformEditError} if the document is read-only, or
   * `group` is foreign, missing, not a group, or the root.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`{x y}`).document;
   * const group = doc.root().descendants().find((n) => n.kind === 'group');
   * doc.unwrap(group);
   * doc.toLatex(); // 'x y'
   * ```
   */
  unwrap(group: Node): Node[];
  /**
   * Detach the subtree rooted at `node` and return it as a detached node.
   *
   * The subtree is removed from its parent but kept alive, so it can be
   * re-attached elsewhere.
   *
   * @param node - The subtree root to detach.
   * @returns The detached node.
   * @remarks Throws {@link TexformEditError} if the document is read-only, or
   * `node` is foreign, missing, or the root.
   */
  extract(node: Node): Node;
  /**
   * Remove the subtree rooted at `node` and discard it.
   *
   * @param node - The subtree root to remove.
   * @remarks Throws {@link TexformEditError} if the document is read-only, or
   * `node` is foreign, missing, or the root.
   */
  remove(node: Node): void;
  /**
   * Remove every child of the container `node`.
   *
   * @param node - The container to empty.
   * @remarks Throws {@link TexformEditError} if the document is read-only, or
   * `node` is foreign, missing, or not a container.
   */
  clear(node: Node): void;
  /**
   * Set the content of a text node.
   *
   * @param node - The text node to update.
   * @param value - The new text content.
   * @remarks Throws {@link TexformEditError} if the document is read-only, or
   * `node` is foreign, missing, or not a text node.
   */
  setText(node: Node, value: string): void;
  /**
   * Set the character of a char node.
   *
   * @param node - The char node to update.
   * @param value - The new single character.
   * @remarks Throws {@link TexformEditError} if the document is read-only, or
   * `node` is foreign, missing, or not a char node.
   */
  setChar(node: Node, value: string): void;
  /**
   * Rename a command node.
   *
   * @param node - The command node to rename.
   * @param name - The new command name.
   * @remarks Throws {@link TexformEditError} if the document is read-only, or
   * `node` is foreign, missing, or not a command node.
   */
  setCommandName(node: Node, name: string): void;
  /**
   * Set the argument at `index` of a command or environment node.
   *
   * @param node - The command or environment node.
   * @param index - The zero-based argument slot index.
   * @param value - The new argument value; see {@link Arg}. `null` clears an optional slot.
   * @remarks Throws {@link TexformEditError} if the document is read-only,
   * `node` is foreign or missing, there is no argument slot at `index`, or
   * `value` does not match the slot shape; {@link TexformConformanceError} if the value does not fit the slot; {@link TexformParseError} for invalid source.
   */
  setArg(node: Node, index: number, value: Arg): void;
  /**
   * Rename an environment, keeping its arguments and body.
   *
   * @remarks Throws {@link TexformConformanceError} if the new name's signature or body mode does not fit the existing arguments and body.
   */
  setEnvName(node: Node, name: string): void;
  /**
   * Resolve a path to a node handle. Paths are rooted and use the scheme of {@link Node.path}; edits shift them, so use paths read from the current tree.
   *
   * @remarks Throws {@link TexformEditError} if the path does not exist.
   */
  nodeAt(path: string): Node;
  /** Deep-copy a subtree of this document as a detached node. */
  cloneNode(node: Node): Node;
  /**
   * Copy a subtree from another document into this one as a detached node, validating it against this document's knowledge base.
   *
   * @remarks Throws {@link TexformConformanceError} if the subtree does not conform to this knowledge base.
   */
  importNode(node: Node): Node;
  /**
   * Set or clear the subscript of `node`. A non-scripted node becomes the base of a new scripted node; an existing scripted base is resolved automatically.
   *
   * @param value - The subscript node or source, or omit/`null` to clear it.
   * @returns The resulting scripted node, or the base when clearing the last script collapses the wrapper.
   * @remarks Throws {@link TexformConformanceError} if the base cannot carry scripts and {@link TexformParseError} for invalid source.
   */
  setSubscript(node: Node, value?: Arg): Node;
  /** Set or clear the superscript of `node`; behaves like {@link Document.setSubscript}. */
  setSuperscript(node: Node, value?: Arg): Node;
  /** Change only the boundaries of a filled paired argument. Throws {@link TexformConformanceError} if the slot is not a filled paired slot or the delimiters are not allowed. */
  setArgDelimiters(node: Node, index: number, open: string, close: string): void;
  /** Change the delimiters of a `\left...\right` group. Throws {@link TexformConformanceError} for a delimiter that is neither `.` nor registered. */
  setDelimiters(node: Node, left: string, right: string): void;
  /** Set the number of primes in a prime node. Throws {@link TexformConformanceError} if `count` is not positive. */
  setPrimeCount(node: Node, count: number): void;
  /**
   * Convert the tree to a {@link SyntaxNode} object for serde and transport.
   *
   * This is the structured-data channel, distinct from the LaTeX text channel
   * {@link Document.toLatex}.
   *
   * @returns The lossless snapshot of the tree.
   * @example
   * ```ts
   * doc.toSyntax(); // { Root: { ... } }
   * ```
   */
  toSyntax(): SyntaxNode;

  /**
   * Flatten the tree into columns for bulk structural analysis with Arrow or DataFrame tools.
   * Modes describe node contexts. Missing indices are -1; other missing values
   * are null. Detached subtrees are excluded. Error documents are supported.
   */
  toColumnar(): ColumnarTree;
  /**
   * Export the parse-time span side table as a list of `{id, span}` entries.
   *
   * Ids follow the parser's tree-path scheme rooted at `root`: `.child.N` for
   * container children, `.arg.N.content` for content-carrying argument slots,
   * `.left` / `.right` for infix operands, `.body` for environment bodies, and
   * `.base` / `.sub` / `.sup` for script slots. Nodes without a recorded span
   * are omitted. Spans reflect the original parse and are not updated by edits.
   *
   * @returns The span entries in tree order.
   */
  nodeSpans(): NodeSpanEntry[];
  /**
   * Serialize the tree back to LaTeX text.
   *
   * The serializer guarantees text idempotency: re-parsing and re-serializing
   * the output yields the same string. `Error` nodes round-trip their captured
   * source snippet verbatim, and pure prime superscripts serialize compactly as
   * `f'` or `f''`. There is intentionally no method named `serialize` on
   * `Document`. For the output styles, see the Serialization guide and
   * {@link SerializeOptions}.
   *
   * @see {@link Serialization}
   * @param options - A {@link SerializeOptions} object, or omit/`null` for the
   *   default (spaced) style.
   * @returns The serialized LaTeX string.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`x^2`).document;
   * doc.toLatex();                    // 'x ^ { 2 }'
   * doc.toLatex({ style: 'compact' }); // 'x^2'
   * ```
   */
  toLatex(options?: SerializeOptions | null): string;
  /**
   * Serialize the tree to LaTeX together with typed output fragments.
   *
   * Fragment spans use UTF-8 byte offsets, not JavaScript UTF-16 indices. Empty
   * error snippets produce no zero-width fragment; use {@link Document.hasErrors}
   * to detect whether the document contains error nodes.
   *
   * @param options - A {@link SerializeOptions} object, as for {@link Document.toLatex}.
   *   `null` / `undefined` / omitted keeps the default (spaced) style.
   * @returns Serialized LaTeX plus typed fragments from the same traversal.
   * @example
   * ```ts
   * const res = new Parser().parse('x^2').document!.toLatexFragments();
   * res.latex; // 'x ^ { 2 }'
   * res.fragments[0].kind; // 'character'
   * ```
   */
  toLatexFragments(options?: SerializeOptions | null): FragmentedLatex;
}

/**
 * One entry of {@link Document.nodeSpans}: a node identifier paired with its
 * recorded source {@link Span}.
 */
export interface NodeSpanEntry {
  /** Tree path such as `root.child.0.arg.1.content`. */
  id: string;
  /** The node's source byte span recorded by the parser. */
  span: Span;
}

/**
 * A read-only handle into a {@link Document}.
 *
 * `Node` carries navigation and accessor members but no editing methods — all
 * edits go through the owning document. It is a cheap reference, not a copy of
 * the subtree; reads delegate back into the document. Obtain handles from
 * {@link Document.root}, {@link Document.errors}, {@link Document.findCommands},
 * the `create*` staging constructors, and the navigation members below.
 *
 * @see {@link Document}
 * @example
 * ```ts
 * const doc = new Parser().parse(String.raw`\frac{x}{y}`).document!;
 * const cmd = doc.root().children()[0];
 * cmd.kind; // 'command'
 * cmd.isCommand('frac'); // true
 * ```
 */
export class Node {
  isSameNode(other: Node): boolean;
  document(): Document;
  /**
   * Release this node handle's WASM wrapper immediately.
   *
   * This does not free the owning {@link Document}. Prefer a `using`
   * declaration so `[Symbol.dispose]()` runs at scope exit. After `free()`,
   * further use of this handle is invalid. Skipping `free()` is safe:
   * garbage collection still reclaims the wrapper.
   */
  free(): void;
  /**
   * Release this handle. Same as {@link Node.free}; used by `using`.
   */
  [Symbol.dispose](): void;
  /**
   * The node's kind, read as a property (not a method).
   *
   * Its value is one of the lowercase {@link NodeKind} strings (`'root'`,
   * `'group'`, `'command'`, `'scripted'`, ...).
   *
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`\frac{x}{y}`).document;
   * doc.root().kind; // 'root'
   * ```
   */
  readonly kind: NodeKind;
  /**
   * Whether the node is a command; with `name`, whether it is that specific
   * command.
   *
   * @param name - Optional command name to match; omit/`null` matches any
   *   command.
   * @returns `true` if the node is a (matching) command.
   * @example
   * ```ts
   * node.isCommand();       // any command
   * node.isCommand('frac'); // specifically \frac
   * ```
   */
  isCommand(name?: string | null): boolean;
  /**
   * Whether the node is a char; with `value`, whether it holds that specific
   * character.
   *
   * @param value - Optional character to match; omit/`null` matches any char.
   * @returns `true` if the node is a (matching) char.
   */
  isChar(value?: string | null): boolean;
  /**
   * Whether the node is an `Error` placeholder.
   *
   * @returns `true` for an `Error` node.
   */
  isError(): boolean;
  /**
   * The parent {@link Node}, or `null` for the root.
   *
   * @returns The parent handle, or `null`.
   */
  parent(): Node | null;
  /**
   * The child {@link Node}s, as a read-only property.
   *
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`\frac{x}{y} + a`).document;
   * doc.root().children.map((n) => n.kind); // ['command', 'char', 'char']
   * ```
   */
  readonly children: Node[];
  /**
   * The following sibling {@link Node}, or `null`.
   *
   * @returns The next sibling handle, or `null`.
   */
  nextSibling(): Node | null;
  /**
   * The preceding sibling {@link Node}, or `null`.
   *
   * @returns The previous sibling handle, or `null`.
   */
  prevSibling(): Node | null;
  /**
   * The ancestor {@link Node}s from parent upward.
   *
   * @returns The ancestor handles, nearest first.
   */
  ancestors(): Node[];
  /**
   * The descendant {@link Node}s in document order.
   *
   * @returns The descendant handles.
   */
  descendants(): Node[];
  /**
   * The command name for a `command` / `declarative` node, else `null`
   * (read-only property).
   */
  readonly commandName: string | null;
  /** The environment name for an `environment` node, else `null` (read-only property). */
  readonly envName: string | null;
  /** The string value for a `text` node, else `null` (read-only property). */
  readonly text: string | null;
  /** The character for a `char` node, else `null` (read-only property). */
  readonly char: string | null;
  /**
   * The prime count (greater than zero) for a `prime` node, else `null`.
   *
   * @returns The number of consecutive prime symbols, or `null`. `Scripted` determines their binding.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`f''`).document;
   * const prime = doc.root().descendants().find((n) => n.kind === 'prime');
   * prime.primeCount(); // 2
   * ```
   */
  primeCount(): number | null;
  /**
   * For an `error` node, its captured `{ message, snippet }`, else `null`.
   *
   * @returns The error message and the original source snippet, or `null`.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`\sqrt[`).document;
   * const err = doc.root().descendants().find((n) => n.isError());
   * err.errorParts(); // { message: 'unclosed bracket argument', snippet: '\\sqrt[' }
   * ```
   */
  errorParts(): { message: string; snippet: string } | null;
  /**
   * The runtime content mode (`"math"` or `"text"`) where applicable, else
   * `null`.
   *
   * @returns The node's content mode, or `null`.
   */
  contentMode(): RuntimeContentMode | null;
  /**
   * The {@link GroupKindRef} for a `group` node, else `null`.
   *
   * The result carries a capitalized `kind` discriminator (`'Explicit'`,
   * `'Implicit'`, `'InlineMath'`, `'Delimited'`). A `Delimited` group also
   * carries `left` and `right` delimiter strings such as `'('` or `'\\langle'`.
   *
   * @returns The group kind view, or `null`.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`{x}`).document;
   * const group = doc.root().descendants().find((n) => n.kind === 'group');
   * group.groupKind(); // { kind: 'Explicit' }
   * ```
   */
  groupKind(): GroupKindRef | null;
  /**
   * The number of argument slots for a command-like node.
   *
   * @returns The slot count.
   */
  argCount(): number;
  /** The node's current path from the root, or `null` if detached. Edits change it; {@link Document.nodeAt} resolves it. */
  path(): string | null;
  /** The slot this node fills in its parent, or `null` for the root and detached nodes. */
  slot(): NodeSlot | null;
  /** Whether the knowledge base knows this command or environment; `null` for other kinds. */
  isKnown(): boolean | null;
  /** The delimiter form of the argument slot at `index`, or `null` if there is no such slot. */
  argKind(index: number): ArgForm | null;
  /**
   * The argument at `index`, or `null` if the slot is empty.
   *
   * @param index - The zero-based slot index.
   * @returns The {@link ArgRef} for the slot, or `null`.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`\frac{x}{y}`).document;
   * const frac = doc.root().descendants().find((n) => n.isCommand('frac'));
   * frac.argCount(); // 2
   * frac.arg(0);     // { kind: 'Math', node: <Node> }
   * ```
   */
  arg(index: number): ArgRef | null;
  /**
   * The full array of argument slots, with `null` for any empty slot.
   *
   * @returns The {@link ArgRef} per slot, `null` where empty.
   */
  argSlots(): Array<ArgRef | null>;
  /**
   * The base of a `scripted` node, else `null`.
   *
   * @returns The base node handle, or `null`.
   */
  scriptBase(): Node | null;
  /**
   * The subscript slot of a `scripted` node, else `null`.
   *
   * @returns The subscript node handle, or `null`.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`x_i^2`).document;
   * const sc = doc.root().descendants().find((n) => n.kind === 'scripted');
   * [sc.subscript().kind, sc.superscript().kind]; // ['char', 'char']
   * ```
   */
  subscript(): Node | null;
  /**
   * The superscript slot of a `scripted` node, else `null`.
   *
   * @returns The superscript node handle, or `null`.
   */
  superscript(): Node | null;
  /**
   * The left operand of an `infix` node, else `null`.
   *
   * @returns The left operand handle, or `null`.
   */
  infixLeft(): Node | null;
  /**
   * The right operand of an `infix` node, else `null`.
   *
   * @returns The right operand handle, or `null`.
   */
  infixRight(): Node | null;
  /**
   * The body group of an `environment` node, else `null`.
   *
   * @returns The body group handle, or `null`.
   */
  envBody(): Node | null;
  /**
   * The source byte {@link Span} for the node, or `null` if it has no recorded
   * span.
   *
   * @returns The span, or `null`.
   * @example
   * ```ts
   * const doc = new Parser().parse(String.raw`a + b`).document;
   * doc.root().children[0].span(); // { start: 0, end: 1 }
   * ```
   */
  span(): Span | null;
}

/**
 * Base class for every error the library throws.
 *
 * `TexformError` extends the built-in `Error`, so a single `catch` with an
 * `instanceof TexformError` check catches all library errors. The
 * {@link TexformError.kind} discriminator identifies which subsystem raised it.
 *
 * @see {@link TexformError.kind}
 * @see {@link TexformParseError}
 * @see {@link TexformEditError}
 * @see {@link TexformConfigError}
 * @see {@link TexformTransformError}
 */
export class TexformError extends Error {
  /**
   * Discriminator naming the subsystem that raised the error: `"parse"`,
   * `"edit"`, `"config"`, `"transform"`, or `"internal"`.
   */
  readonly kind: "parse" | "edit" | "conformance" | "config" | "transform" | "internal";
}

/**
 * Thrown when source could not be parsed into a complete tree.
 *
 * {@link TransformEngine.normalize} throws this on input that cannot produce a
 * complete tree, and `Document` construction and editing methods throw it for invalid source strings. Note that {@link Parser.parse} itself never throws — it
 * returns a {@link ParseResult} instead.
 */
export class TexformParseError extends TexformError {
  /** The diagnostics describing why parsing could not produce a complete tree. */
  diagnostics: ParseDiagnostic[];
  /** The partial {@link Document} that was recovered, or `null` if none. */
  document: Document | null;
}

/**
 * Thrown by {@link Document} editing methods on an invalid edit: editing a
 * read-only (error) tree, detaching or removing the root, an out-of-bounds
 * index, or mixing nodes across documents.
 */
export class TexformEditError extends TexformError {}

/** Thrown when a construction, edit, or syntax import violates the knowledge base or the document's structure. */
export class TexformConformanceError extends TexformEditError {
  /** The tree path where the violation was found. */
  readonly path: string;
  /** A stable machine-readable rule code. */
  readonly rule: string;
}

/**
 * Thrown on invalid construction or per-call configuration: unknown package or
 * profile names, unknown or snake_case keys, arrays in object positions, and
 * wrong scalar types. Messages include a camelCase field path.
 */
export class TexformConfigError extends TexformError {}

/**
 * Thrown on a transform-engine failure, such as an eliminated-form contract
 * violation, or passing {@link TransformEngine.transform} a document that
 * {@link Document.hasErrors} or that is bound to a different
 * {@link KnowledgeBase} instance.
 */
export class TexformTransformError extends TexformError {}

/**
 * The content modes a command, environment, or character is allowed in:
 * `"math"`, `"text"`, or `"both"`.
 */
export type AllowedMode = "math" | "text" | "both";

/**
 * The syntactic role of a command in the knowledge base: `"prefix"` (takes its
 * arguments after the control sequence), `"infix"` (binds operands on both
 * sides, like `\over`), or `"declarative"` (a scope-affecting declaration).
 */
export type CommandKind = "prefix" | "infix" | "declarative";

/**
 * The value kind one parsed argument slot accepts, with a `type` discriminator.
 *
 * `content` carries the {@link RuntimeContentMode} its body parses in; the
 * other variants are leaf kinds (operatorname, delimiter, csname,
 * controlsequence, dimension, integer, real, keyval, column, star).
 *
 * @see {@link ParsedArgSpecSlot}
 */
export type ArgSpecKindInfo =
  | { type: "content"; mode: RuntimeContentMode }
  | { type: "operatorname" }
  | { type: "delimiter" }
  | { type: "csname" }
  | { type: "controlsequence" }
  | { type: "dimension" }
  | { type: "integer" }
  | { type: "real" }
  | { type: "keyval" }
  | { type: "column" }
  | { type: "star" };

/**
 * A single delimiter token in an argspec form: a literal `char` (such as `(`)
 * or a `control-seq` (such as `langle`).
 */
export type DelimiterTokenInfo =
  | { type: "char"; value: string }
  | { type: "control-seq"; value: string };

/**
 * The syntactic form one parsed argument slot takes, with a `type`
 * discriminator: a `standard` argument, a `star` flag, a brace `group`, a
 * `delimited` argument bounded by an `open`/`close` pair, or a `paired` argument
 * accepting any of several interchangeable delimiter `pairs`.
 *
 * @see {@link ParsedArgSpecSlot}
 */
export type ArgSpecFormInfo =
  | { type: "standard" }
  | { type: "star" }
  | { type: "group" }
  | { type: "until"; close: DelimiterTokenInfo }
  | { type: "delimited"; open: DelimiterTokenInfo; close: DelimiterTokenInfo }
  | {
      type: "paired";
      pairs: Array<{ open: DelimiterTokenInfo; close: DelimiterTokenInfo }>;
    };

/**
 * One parsed argument slot of an argspec, as reported by
 * {@link validateArgspec} and by the parser's command/environment lookups.
 */
export interface ParsedArgSpecSlot {
  /** Whether the argument is mandatory (`true`) or optional (`false`). */
  required: boolean;
  /** Whether leading space before the argument is disallowed. */
  noLeadingSpace: boolean;
  /** Whether an absent optional argument yields a null value. */
  nullable: boolean;
  /** The value kind the slot accepts. */
  kind: ArgSpecKindInfo;
  /** The syntactic form the slot takes. */
  form: ArgSpecFormInfo;
}

/**
 * The knowledge-base entry for a command, returned by
 * {@link KnowledgeBase.lookupCommand} and related lookups.
 */
export interface CommandInfo {
  /** The command name, without the leading backslash. */
  name: string;
  /** The command's syntactic role (prefix, infix, declarative). */
  kind: CommandKind;
  /** The modes the command is allowed in. */
  allowedMode: string;
  /** The raw xparse-style argument-specification string. */
  specString: string;
  /** The knowledge packages that define this command. */
  fromPackages: string[];
  /** Free-form classification tags. */
  tags: string[];
  /** The parsed argument slots, mirroring {@link validateArgspec} output. */
  args: ParsedArgSpecSlot[];
}

/**
 * The knowledge-base entry for an environment, returned by
 * {@link KnowledgeBase.lookupEnv}.
 */
export interface EnvInfo {
  /** The environment name. */
  name: string;
  /** The modes the environment is allowed in. */
  allowedMode: string;
  /** The content mode the environment body is parsed in. */
  bodyMode: RuntimeContentMode;
  /** The raw xparse-style argument-specification string. */
  specString: string;
  /** The knowledge packages that define this environment. */
  fromPackages: string[];
  /** Free-form classification tags. */
  tags: string[];
  /** The parsed argument slots for the environment's arguments. */
  args: ParsedArgSpecSlot[];
}

/**
 * Rendering attributes for a special character in the knowledge base.
 */
export interface CharacterAttributesInfo {
  /** The MathML `mathvariant` the character renders with, or `null`. */
  mathvariant: string | null;
}

/**
 * The knowledge-base entry for a special character, returned by
 * {@link KnowledgeBase.lookupCharacter}.
 */
export interface CharacterInfo {
  /** The character name, without the leading backslash. */
  name: string;
  /** The modes the character is allowed in. */
  allowedMode: string;
  /** The Unicode code point the character maps to, as a string. */
  unicodeValue: string;
  /** Rendering attributes such as `mathvariant`. */
  attributes: CharacterAttributesInfo;
  /** The knowledge package that defines this character. */
  package: string;
}

/**
 * One custom knowledge entry supplied to {@link KnowledgeBase}
 * through the `items` option, discriminated by
 * `target`.
 *
 * A `command` entry carries its kind, allowed mode, and `argspec`; an
 * `environment` entry additionally carries its `bodyMode`; a `delimiter` entry
 * registers a delimiter-control name. Unknown keys and disallowed fields throw
 * {@link TexformConfigError}.
 */
export type ContextItem =
  | {
      target: "command";
      name: string;
      kind: CommandKind;
      allowedMode: string;
      argspec: string;
      tags?: string[];
    }
  | {
      target: "environment";
      name: string;
      allowedMode: string;
      bodyMode: RuntimeContentMode;
      argspec: string;
      tags?: string[];
    }
  | {
      target: "delimiter";
      name: string;
    };

/** Spaced output is byte-stable; compact preserves structure and text idempotency. */
export type Style = "spaced" | "compact";

/**
 * Options for {@link Document.toLatex}, {@link Document.toLatexFragments},
 * and {@link serialize}. Unknown keys and invalid values throw
 * `TexformConfigError`. For a task-oriented walkthrough, see the
 * Serialization guide.
 *
 * @example
 * ```ts
 * const doc = new Parser().parse(String.raw`\frac{a}{b}+x_i^2`).document;
 * doc.toLatex(); // '\\frac { a } { b } + x _ { i } ^ { 2 }'
 * doc.toLatex({ style: 'compact' }); // '\\frac{a}{b}+x_i^2'
 * ```
 */
export interface SerializeOptions {
  /**
   * `"spaced"` (default when omitted or `null`) separates every token and is
   * byte-stable across releases. `"compact"` keeps only required spaces and
   * drops braces around single-token scripts; it preserves parsed structure,
   * but its layout may improve across releases.
   */
  style?: Style | null;
}

/**
 * Counts of an attribute form split by carrier: `declaratives` (scope-affecting
 * declarations such as `{\bf ...}`) and `prefixes` (prefix commands such as
 * `\mathbf{...}`).
 */
export interface AttributeFormCounts {
  /** Count carried by declarative-form markup. */
  declaratives: number;
  /** Count carried by prefix-command markup. */
  prefixes: number;
}

/**
 * Activity for one `(attr, value)` pair in LowerAttributes.
 */
export interface AttributeStat {
  /** Stable attribute name, such as `"math_font"` or `"text_size"`. */
  attr: string;
  /** Stable value token for that attribute. */
  value: string;
  /** Input forms consumed by LowerAttributes. */
  consumed: AttributeFormCounts;
  /** Consumed forms that did not change the emitted attribute state. */
  redundant: AttributeFormCounts;
  /** Canonical forms emitted by LowerAttributes. */
  emitted: AttributeFormCounts;
}

/**
 * The LowerAttributes phase report.
 */
export interface LowerAttributesReport {
  /** Per-attribute activity, sorted by `attr` then `value`. */
  attributes: AttributeStat[];
  /** Empty attribute segments removed by the phase. */
  eliminatedEmptySegments: number;
}

/**
 * One rewrite rule's outcome for a single call.
 */
export interface RewriteRuleStat {
  /** Stable rule key. */
  key: string;
  /** Times the rule applied. */
  appliedCount: number;
  /** Times the scheduler matched the rule and apply returned skipped. */
  skippedCount: number;
}

/**
 * The Rewrite phase report.
 */
export interface RewriteReport {
  /**
   * Fixed-point passes, including the final unchanged convergence check.
   * Zero when the phase is disabled or no rules are scheduled.
   */
  iterations: number;
  /** Rules that recorded activity, sorted by `key`. */
  rules: RewriteRuleStat[];
}

/**
 * The FinalizeAst phase report.
 */
export interface FinalizeAstReport {
  /** Contiguous `Prime` runs merged. Each run counts once. */
  primeRunMerges: number;
  /** Text segments or text argument slots whose content changed. */
  textNormalizations: number;
}

/**
 * Flatten actions that changed the tree.
 */
export interface FlattenGroupsActionCounts {
  /** Empty groups removed. */
  removedEmpty: number;
  /** Groups replaced by their only child. */
  replacedSingleChild: number;
  /** Multi-child groups inlined into the parent. */
  inlinedMultiChild: number;
  /** Slot wrappers removed. */
  unwrappedSlot: number;
}

/**
 * Preserve-guard hits for one FlattenGroups run.
 *
 * A hit is the first guard branch reached for a group, plus the scripted-base
 * sub-count. `commandContactViaScriptedBase` is also included in
 * `commandContact`. These counters are not a partition of preserved groups.
 */
export interface FlattenGroupsGuardCounts {
  /** Possible arguments following an unknown command. */
  unknownCommandArguments: number;
  /**
   * Groups whose removal would let a command before or inside them read the
   * next token as an omitted optional or delimited argument.
   */
  argumentCapture: number;
  /** Declarative-scope protection. */
  declarativeScope: number;
  /** Script-base protection. */
  scriptBase: number;
  /** Environment-body protection. */
  envBody: number;
  /** Infix-scope protection. */
  infixScope: number;
  /** Command-contact protection. */
  commandContact: number;
  /** Command contact established through a scripted base. */
  commandContactViaScriptedBase: number;
  /** Empty-group protection. */
  emptyGroup: number;
  /** Single spacing-character protection. */
  loneAtomSpacingChar: number;
  /** Leading spacing-character protection. */
  leadingAtomSpacingChar: number;
  /** Trailing spacing-character protection. */
  trailingAtomSpacingChar: number;
  /** Delimited-pair protection. */
  delimitedPair: number;
}

/**
 * The FlattenGroups phase report.
 */
export interface FlattenGroupsReport {
  /** Flatten actions that changed the tree. */
  actions: FlattenGroupsActionCounts;
  /** Preserve-guard hits for this call. */
  guardHits: FlattenGroupsGuardCounts;
}

/** An unknown input name whose arguments or scope cannot be guaranteed. */
export interface TransformWarning {
  /** The unknown input name's category. */
  kind: "unknown-command" | "unknown-environment";
  /** Name without command or environment delimiters. */
  name: string;
  /** Explanation of the semantic uncertainty. */
  message: string;
}

/**
 * Diagnostic report for one explicit report call.
 *
 * Output text and errors follow the ordinary transform contract. Report
 * fields, phase divisions, and these counters are diagnostic: they are not
 * part of the stable compatibility promise. A disabled phase stays present as
 * zeros or an empty array. Field names are camelCase, the JavaScript view of
 * the snake_case data exposed by the Python binding.
 */
export interface TransformReport {
  /** Unknown input names, deduplicated and sorted by kind and name. */
  warnings: TransformWarning[];
  /** LowerAttributes activity, summed across its two passes. */
  lowerAttributes: LowerAttributesReport;
  /** Rewrite iterations and per-rule outcomes. */
  rewrite: RewriteReport;
  /** Prime merges and text normalizations. */
  finalizeAst: FinalizeAstReport;
  /** Flatten actions and guard hits. */
  flattenGroups: FlattenGroupsReport;
}

/**
 * Text plus the diagnostic report from {@link TransformEngine.normalizeWithReport}.
 *
 * Plain {@link TransformEngine.normalize} returns the string directly and does
 * not build this object.
 */
export interface NormalizeReportResult {
  /** The serialized LaTeX after parsing and normalization. */
  normalized: string;
  /** The diagnostic report for this call. */
  report: TransformReport;
}

/**
 * The outcome of {@link validateArgspec}: whether the spec is well-formed and,
 * when valid, its parsed slots.
 *
 * On success `valid` is `true` and `argCount` / `parsed` describe the slots; on
 * failure `valid` is `false` and `error` carries the reason.
 */
export interface ValidateArgspecResult {
  /** Whether the specification parsed successfully. */
  valid: boolean;
  /** The error message when invalid, otherwise `null`. */
  error: string | null;
  /** The number of argument slots when valid, otherwise `null`. */
  argCount: number | null;
  /** The per-slot breakdown when valid, otherwise `null`. */
  parsed: ParsedArgSpecSlot[] | null;
}

/**
 * Recursively required form of an overlay config. Used for
 * {@link Parser.defaultParseConfig} and {@link TransformEngine.defaultTransformConfig}.
 *
 * Not a public export: callers read the filled object from those methods and
 * do not need to name this helper.
 */
type Complete<T> = {
  [K in keyof T]-?: NonNullable<T[K]> extends object
    ? Complete<NonNullable<T[K]>>
    : NonNullable<T[K]>;
};

/**
 * Per-run switches for the LowerAttributes phase.
 *
 * @see {@link TransformConfig}
 */
export interface LowerAttributesConfig {
  /** Whether the phase runs. Defaults to the profile's setting. */
  enabled?: boolean;
}

/**
 * Per-run switches for the fixed-point Rewrite phase.
 *
 * @see {@link TransformConfig}
 */
export interface RewriteConfig {
  /** Whether the phase runs. When `false`, legacy syntax is left untouched. */
  enabled?: boolean;
  /** Cap on Rewrite fixed-point passes. Must be a positive integer; `0` throws `TexformConfigError`. */
  maxIterations?: number;
}

/**
 * Per-run switches for the FinalizeAst phase.
 *
 * @see {@link TransformConfig}
 */
export interface FinalizeAstConfig {
  /** Whether the phase runs. Defaults to enabled in every public profile. */
  enabled?: boolean;
}

/**
 * Per-run switches for the FlattenGroups phase (redundant-brace removal).
 *
 * `enabled` governs whether the phase runs. `preserveRenderedSpacing` keeps
 * groups whose only public-facing effect is rendered math spacing; it does
 * not control serializer source whitespace ({@link SerializeOptions}
 * `*Spacing` fields). Structural guards stay on even when
 * `preserveRenderedSpacing` is `false`. Omitted keys fall back to the
 * profile's defaults — for example, `corpus` leaves
 * `preserveRenderedSpacing` off.
 *
 * @see {@link TransformConfig}
 */
export interface FlattenGroupsConfig {
  /** Whether the phase runs. `null` / omitted keeps the profile value. */
  enabled?: boolean | null;
  /**
   * Keep groups whose only public-facing effect is rendered math spacing.
   *
   * This is not serializer source spacing. Structural guards stay on even
   * when this is `false`. `null` / omitted keeps the profile value.
   */
  preserveRenderedSpacing?: boolean | null;
}

/**
 * The nested, per-phase transform configuration, overriding a profile's
 * transform defaults.
 *
 * Each field controls one pipeline phase. This is the transform-only shape; it
 * does not accept parser-strictness keys (those belong to
 * {@link NormalizeConfig}).
 *
 * Every field is an optional overlay key: `null` / `undefined` / omitted keeps
 * the profile's value. Unknown keys, snake_case keys, arrays in object
 * positions, and wrong scalar types throw {@link TexformConfigError} with a
 * camelCase field path. Read the effective defaults with
 * {@link TransformEngine.defaultTransformConfig}.
 *
 * @see {@link NormalizeConfig}
 */
export interface TransformConfig {
  /** LowerAttributes phase switches. */
  lowerAttributes?: LowerAttributesConfig;
  /** Rewrite phase switches. */
  rewrite?: RewriteConfig;
  /** FinalizeAst phase switches. */
  finalizeAst?: FinalizeAstConfig;
  /** FlattenGroups phase switches. `null` keeps the profile's FlattenGroups values. */
  flattenGroups?: FlattenGroupsConfig | null;
}

/**
 * Normalization profile passed to {@link TransformEngineOptions}: `"authoring"`,
 * `"faithful"`, `"corpus"`, or `"equiv"`.
 *
 * @see {@link TransformProfile}
 */
export type Profile = "authoring" | "faithful" | "corpus" | "equiv";

/**
 * Construction options for an immutable {@link KnowledgeBase}.
 *
 * Omit `packages` to load the default runtime packages returned by
 * {@link defaultPackages}, not every package in the catalog. Package order sets
 * precedence like LaTeX `\usepackage`: `base` is always imported first when
 * present, and the remaining packages follow in request order (deduplicated by
 * first occurrence) so later incompatible definitions override earlier ones.
 * Place `braket` after `physics` to match MathJax when loading both, and place
 * `mathtools` after `ams` when loading both. Use `listPackages()` to see the
 * available names; an unknown name throws {@link TexformConfigError}.
 */
export interface KnowledgeBaseOptions {
  /** Package names to load in precedence order; omit to load {@link defaultPackages}. */
  packages?: string[];
  /** Custom command/environment/delimiter-control knowledge to inject. */
  items?: ContextItem[];
  /** Command names to drop from the loaded knowledge. */
  removeCommands?: string[];
  /** Environment names to drop from the loaded knowledge. */
  removeEnvironments?: string[];
  /** Delimiter-control names to drop from the loaded knowledge. */
  removeDelimiterControls?: string[];
}

export interface ParserOptions {
  knowledgeBase?: KnowledgeBase;
  /** Overlay applied to {@link ParseConfig} `LENIENT` as this parser's default. */
  defaultParseConfig?: ParseConfig | null;
}

/**
 * Construction options for {@link TransformEngine}: a shared knowledge base,
 * the required normalization {@link Profile}, and optional rule disabling.
 */
export interface TransformEngineOptions extends ParserOptions {
  /** The normalization profile (required). Unknown values throw {@link TexformConfigError}. */
  profile: Profile;
  /** Rewrite rule keys to disable, such as `"physics/dv-to-frac-d"`. */
  disableRules?: string[];
}

/**
 * Per-run overlay for {@link TransformEngine.normalize}: parse keys from
 * {@link ParseConfig} plus transform keys from {@link TransformConfig},
 * flattened together. `null` / `undefined` / omitted means not set.
 *
 * @example
 * ```ts
 * const engine = new TransformEngine({ profile: 'corpus' });
 * engine.normalize(String.raw`a \over b`, {
 *   rewrite: { maxIterations: 50 },
 *   flattenGroups: { enabled: false },
 * });
 * ```
 */
export interface NormalizeConfig extends ParseConfig, TransformConfig {}

/**
 * A knowledge-driven LaTeX parser.
 *
 * `Parser` turns LaTeX source into a {@link ParseResult} by consulting the
 * knowledge base for command and environment signatures. It does not normalize
 * — use {@link TransformEngine} for that. Parsing never throws on malformed
 * input; failures surface in the result. For the conceptual model, see the
 * Parsing guide.
 *
 * Since 0.4.0 the default is {@link ParseConfig} `LENIENT`
 * (`rejectUnknown: false`, `abortOnError: false`). Per-call `config` is a
 * camelCase overlay object: `null` / `undefined` / omitted means not set.
 * Unknown keys, snake_case keys, arrays in object positions, and wrong scalar
 * types throw {@link TexformConfigError} with a camelCase path. Omit `knowledgeBase`
 * to share the default instance, or construct a {@link KnowledgeBase} to customize packages and entries.
 *
 * @see {@link TransformEngine}
 * @see {@link Parsing}
 * @example
 * ```ts
 * import { Parser, KnowledgeBase } from 'texform';
 *
 * const parser = new Parser();
 * parser.parse(String.raw`\frac{x}{y}`).document?.toLatex(); // '\\frac { x } { y }'
 * const restricted = new Parser({ knowledgeBase: new KnowledgeBase({ packages: ['base', 'ams'] }) });
 * ```
 */
export class Parser {
  /**
   * Construct a parser with an optional shared knowledge base.
   *
   * @param options - A {@link ParserOptions} object, or omit/`null` to load
   *   the default runtime packages with no customization.
   */
  constructor(options?: ParserOptions | null);
  /**
   * Release the WASM handle for this parser immediately.
   *
   * Prefer a `using` declaration so `[Symbol.dispose]()` runs at scope exit.
   * After `free()`, further use is invalid. Skipping `free()` is safe:
   * garbage collection still reclaims the handle, just not at a determined
   * time. Call `free()` (or use `using`) when many short-lived parsers
   * would otherwise accumulate WASM memory.
   */
  free(): void;
  /**
   * Release the WASM handle. Same as {@link Parser.free}; used by `using`.
   */
  [Symbol.dispose](): void;

  /**
   * Parse a LaTeX string into a {@link ParseResult}.
   *
   * Never throws on malformed input: the result has one of three honest states
   * (no tree, complete tree, or partial tree with `Error` nodes). Empty input
   * (`''`) yields a clean, complete document, not `null`.
   *
   * @param src - The LaTeX source string.
   * @param config - A {@link ParseConfig} overlay, or omit/`null` for the
   *   defaults.
   * @returns The parse result (`document` and `diagnostics`).
   * @example
   * ```ts
   * const result = new Parser().parse(String.raw`\frac{x}{y}`);
   * const document = result.document;
   * const diagnostics = result.diagnostics;
   * ```
   */
  parse(src: string, config?: ParseConfig | null): ParseResult;
  /**
   * Return this parser's complete default {@link ParseConfig}.
   *
   * Every field is present. Use it as a starting point when you want to
   * change one key and pass the rest through.
   */
  defaultParseConfig(): Complete<ParseConfig>;
  knowledgeBase(): KnowledgeBase;
}

/**
 * A profile-based normalization engine: a parser paired with a transform
 * pipeline.
 *
 * `TransformEngine` normalizes a formula into the canonical form selected by a
 * {@link Profile}. It exposes a string-to-string {@link TransformEngine.normalize}
 * path and an in-place {@link TransformEngine.transform} path over a live
 * {@link Document}. It also exposes its own {@link TransformEngine.parse} and the
 * shared knowledge base through {@link TransformEngine.knowledgeBase}. For the conceptual model —
 * profiles, the multi-phase pipeline, and the eliminated-form contract — see the
 * Transforms guide.
 *
 * Since 0.4.0 the bundled parser defaults to lenient {@link ParseConfig}, and
 * transform options are a nested camelCase overlay ({@link TransformConfig} /
 * {@link NormalizeConfig}), not flat `rewriteEnabled` / `maxIterations` keys.
 * `null` / `undefined` / omitted means not set. Unknown keys, snake_case keys,
 * arrays in object positions, and wrong scalar types throw
 * {@link TexformConfigError} with a camelCase path. There is no complete
 * config class on the JavaScript surface; read the effective defaults with
 * {@link TransformEngine.defaultTransformConfig}.
 *
 * @see {@link Parser}
 * @see {@link Document}
 * @see {@link Transforms}
 * @example
 * ```ts
 * import { TransformEngine } from 'texform';
 *
 * const engine = new TransformEngine({ profile: 'corpus' });
 * engine.normalize(String.raw`a \over b`); // '\\frac { a } { b }'
 * engine.normalize(String.raw`a \over b`, { rewrite: { enabled: false } });
 * engine.normalizeWithReport(String.raw`a \over b`).report.rewrite.iterations;
 * ```
 */
export class TransformEngine {
  /**
   * Construct an engine for a profile, optionally sharing a knowledge base,
   * or disabling rules.
   *
   * @param options - A {@link TransformEngineOptions} object. `profile` is
   *   required; an unknown profile throws {@link TexformConfigError}.
   */
  constructor(options: TransformEngineOptions);
  /**
   * Release the WASM handle for this engine immediately.
   *
   * Prefer a `using` declaration so `[Symbol.dispose]()` runs at scope exit.
   * After `free()`, further use is invalid. Skipping `free()` is safe:
   * garbage collection still reclaims the handle, just not at a determined
   * time. Call `free()` (or use `using`) when many short-lived engines
   * would otherwise accumulate WASM memory.
   */
  free(): void;
  /**
   * Release the WASM handle. Same as {@link TransformEngine.free}; used by `using`.
   */
  [Symbol.dispose](): void;
  /**
   * Parse a LaTeX string into a {@link ParseResult}, using this engine's parser.
   *
   * Non-null documents from this result share the engine's KnowledgeBase, so
   * they can be edited and then passed to {@link TransformEngine.transform}. The
   * The engine parser defaults to lenient parsing; pass `config` to override it
   * per call.
   *
   * @param src - The LaTeX source string.
   * @param config - A {@link ParseConfig} overlay, or omit/`null` for the
   *   defaults.
   * @returns The parse result (`document` and `diagnostics`).
   */
  parse(src: string, config?: ParseConfig | null): ParseResult;
  /**
   * Return this engine's complete default {@link ParseConfig}.
   */
  defaultParseConfig(): Complete<ParseConfig>;
  /**
   * Return this engine's complete default {@link TransformConfig} for its
   * profile.
   */
  defaultTransformConfig(): Complete<TransformConfig>;
  /**
   * Parse, normalize, and serialize a formula in one call.
   *
   * Normalization is gated on a complete tree: if the input cannot produce one,
   * this throws {@link TexformParseError} carrying its `diagnostics` and the
   * partial `document`. Empty input is complete and normalizes normally.
   *
   * @param src - The LaTeX source string.
   * @param config - A {@link NormalizeConfig} overlay, or omit/`null` to use
   *   the engine defaults. The same `{ rewrite: { enabled: false } }` shape is
   *   accepted by {@link TransformEngine.transform}.
   * @returns The serialized LaTeX string. This path does not build a report.
   * @example
   * ```ts
   * const engine = new TransformEngine({ profile: 'corpus' });
   * engine.normalize(String.raw`\dv{f}{x}`);
   * // '\\frac { \\mathrm { d } f } { \\mathrm { d } x }'
   * ```
   */
  normalize(src: string, config?: NormalizeConfig | null): string;
  /**
   * Parse, normalize, and serialize a formula, returning text and a diagnostic report.
   *
   * Accepts the same source and {@link NormalizeConfig} overlay as
   * {@link TransformEngine.normalize}. Output text and errors follow that
   * contract. Report fields, phase divisions, and counters are diagnostic and
   * are not part of the stable compatibility promise. A failure does not
   * return a partial report.
   *
   * @param src - The LaTeX source string.
   * @param config - A {@link NormalizeConfig} overlay, or omit/`null` to use
   *   the engine defaults.
   * @returns The normalized string and its {@link TransformReport}.
   */
  normalizeWithReport(
    src: string,
    config?: NormalizeConfig | null,
  ): NormalizeReportResult;
  /**
   * Transform a live {@link Document} in place.
   *
   * The document must share this engine's KnowledgeBase instance.
   * A document that {@link Document.hasErrors} is read-only and cannot be
   * transformed; this precondition error is surfaced as {@link TexformTransformError}.
   * This path returns no value and does not build a report.
   *
   * @param document - The live document to update in place.
   * @param config - A {@link TransformConfig} overlay, or omit/`null` to use
   *   the profile defaults. Nested per-phase shape; does not accept parse
   *   options.
   * @example
   * ```ts
   * const engine = new TransformEngine({ profile: 'corpus' });
   * const result = engine.parse(String.raw`a \over b`);
   * if (result.document) {
   *   engine.transform(result.document);
   *   result.document.toLatex(); // '\\frac { a } { b }'
   * }
   * ```
   */
  transform(document: Document, config?: TransformConfig | null): void;
  /**
   * Transform a live {@link Document} in place and return its diagnostic report.
   *
   * Accepts the same document and {@link TransformConfig} overlay as
   * {@link TransformEngine.transform}. Ownership, completeness, and errors
   * follow that contract. The report is diagnostic and is not part of the
   * stable compatibility promise. A failure does not return a partial report.
   *
   * @param document - The live document to update in place.
   * @param config - A {@link TransformConfig} overlay, or omit/`null` to use
   *   the profile defaults.
   * @returns The diagnostic transform report.
   * @example
   * ```ts
   * const engine = new TransformEngine({ profile: 'corpus' });
   * const result = engine.parse(String.raw`a \over b`);
   * if (result.document) {
   *   const report = engine.transformWithReport(result.document);
   *   report.rewrite.rules.some((rule) => rule.key === 'base/over-to-frac');
   * }
   * ```
   */
  transformWithReport(
    document: Document,
    config?: TransformConfig | null,
  ): TransformReport;

  knowledgeBase(): KnowledgeBase;
}

/**
 * Render a {@link SyntaxNode} object to LaTeX text.
 *
 * `Error` nodes round-trip their captured snippet. An ordinary `Prime` emits
 * `\prime` symbols, while a pure prime superscript serializes compactly as
 * `f'` or `f''`. The serializer guarantees text
 * idempotency.
 *
 * @deprecated Prefer `Document.fromSyntax(node).toLatex(options)` or
 * `document.toLatex(options)`. This remains exported as a compatibility helper
 * for older snapshot call sites and takes the same options as `toLatex`.
 *
 * @param node - A {@link SyntaxNode} object, typically from
 *   {@link Document.toSyntax} or a stored snapshot.
 * @param options - A {@link SerializeOptions} object, or omit/`null` for the
 *   default (spaced) style.
 * @returns The serialized LaTeX string.
 * @example
 * ```ts
 * import { Parser, serialize } from 'texform';
 *
 * const result = new Parser().parse(String.raw`x^2`);
 * if (!result.document) throw new Error('parse failed');
 * const syntax = result.document.toSyntax();
 * serialize(syntax);                       // 'x ^ { 2 }'
 * serialize(syntax, { style: 'compact' }); // 'x^2'
 * ```
 */
export function serialize(
  node: SyntaxNode,
  options?: SerializeOptions | null,
): string;

/**
 * Validate an xparse-style argspec string and report its parsed slots.
 *
 * Use it to self-check an argspec before injecting a custom command into a
 * {@link Parser}. Never throws on a malformed spec: the failure is reported
 * through the `valid` / `error` fields of the result. For the notation
 * semantics, see the Argspec guide.
 *
 * @see {@link Argspec}
 * @param spec - The argspec string, such as `'o m'`, `'s m{}'`, or
 *   `` `d<(,)><[,]>` ``.
 * @returns A {@link ValidateArgspecResult} describing validity and slots.
 * @example
 * ```ts
 * import { validateArgspec } from 'texform';
 *
 * validateArgspec('o m'); // { valid: true, error: null, argCount: 2, parsed: [ ... ] }
 * validateArgspec('ABC123').valid; // false
 * ```
 */
export function validateArgspec(spec: string): ValidateArgspecResult;

/**
 * Summary of one built-in knowledge package, returned by {@link listPackages}.
 */
export interface PackageInfo {
  /** The package identifier, accepted by the `packages` option. */
  name: string;
  /** Number of command records in the package. */
  commands: number;
  /** Number of environment records in the package. */
  environments: number;
  /** Number of character records in the package, such as `\alpha`. */
  characters: number;
  /** Number of delimiter records in the package, both control sequences such as `\langle` and literal characters such as `(`. */
  delimiters: number;
}

/**
 * List all built-in knowledge packages with record counts.
 *
 * The returned names are the identifiers accepted by the `packages` option of
 * {@link KnowledgeBase}.
 *
 * @returns One {@link PackageInfo} per built-in package.
 * @example
 * ```ts
 * import { listPackages } from 'texform';
 *
 * listPackages();
 * // [ { name: 'ams', commands: 45, environments: 28, characters: 241, delimiters: 8 }, ... ]
 * ```
 */
export function listPackages(): PackageInfo[];

/**
 * List the packages a {@link KnowledgeBase} loads when `packages` is omitted.
 *
 * Names are in default import order (`base` first, with `ams` before
 * `mathtools`). Package order sets precedence like LaTeX `\usepackage`;
 * `physics` is excluded because it redefines standard commands. Appending
 * `physics` lets it override `braket`, while placing `braket` after `physics`
 * matches MathJax.
 *
 * @returns The default package names.
 * @example
 * ```ts
 * import { defaultPackages, KnowledgeBase } from 'texform';
 *
 * const knowledgeBase = new KnowledgeBase({
 *   packages: [...defaultPackages(), 'physics'],
 * });
 * ```
 */
export function defaultPackages(): string[];

/**
 * Summary of one built-in rewrite rule, returned by {@link listRules}.
 */
export interface RuleInfo {
  /** Stable rule key, such as `"base/over-to-frac"`, accepted by `disableRules`. */
  key: string;
  /** The first profile that accepts the rule's output. */
  level: RuleLevel;
  /** One-line description of what the rule does. */
  summary: string;
  /** Packages that make the rule loadable when any one of them is enabled. */
  enabledByPackages: string[];
}

/**
 * List all built-in rewrite rules, sorted by key.
 *
 * The keys are the identifiers accepted by the `disableRules` option of
 * {@link TransformEngine} and reported in {@link RewriteReport} `rules`. A rule
 * runs only when the engine's profile selects its level and the knowledge base
 * enables one of its packages.
 *
 * @returns One {@link RuleInfo} per built-in rule.
 * @example
 * ```ts
 * import { listRules } from 'texform';
 *
 * listRules().find((rule) => rule.key === 'base/over-to-frac');
 * // { key: 'base/over-to-frac', level: 'authoring', summary: '...', enabledByPackages: ['base'] }
 * ```
 */
export function listRules(): RuleInfo[];

// A .d.ts module implicitly exports every top-level declaration unless it
// contains an explicit `export {}`. This keeps file-local helpers such as
// `Complete` out of the public API.
export {};

/**
 * Immutable knowledge shared by parsers, engines and documents.
 *
 * It defines the known commands, environments, characters, and delimiters that parsing, transforms, and `Document` construction and edits check against. Share one instance across a {@link Parser}, {@link TransformEngine}, and their documents. Enumerations are sorted by name and returned as copies.
 *
 * @example
 * ```ts
 * const knowledgeBase = new KnowledgeBase({ packages: ['ams'] });
 * const { document } = new Parser({ knowledgeBase }).parse(String.raw`\frac{a}{b}`);
 * ```
 */
export class KnowledgeBase {
  /** Build the knowledge base once. Throws {@link TexformConfigError} for an invalid package name or item. */
  constructor(options?: KnowledgeBaseOptions);
  free(): void;
  [Symbol.dispose](): void;
  /** Whether `other` is the same instance; equality is identity, not recipe. */
  isSame(other: KnowledgeBase): boolean;
  /** Loaded package names in effective import order (`base` first when present, followed by remaining packages in request order). */
  packages(): string[];
  commands(mode: RuntimeContentMode): CommandInfo[];
  environments(mode: RuntimeContentMode): EnvInfo[];
  characters(mode: RuntimeContentMode): CharacterInfo[];
  delimiters(): DelimiterInfo[];
  isDelimiterControl(name: string): boolean;
  knowsCommandName(name: string): boolean;
  knowsEnvName(name: string): boolean;
  knowsCharacterName(name: string): boolean;
  lookupCharacter(name: string, mode: RuntimeContentMode): CharacterInfo | null;
  lookupCommand(name: string, mode: RuntimeContentMode): CommandInfo | null;
  lookupEnv(name: string, mode: RuntimeContentMode): EnvInfo | null;
  lookupExplicitCommand(
    name: string,
    mode: RuntimeContentMode,
  ): CommandInfo | null;
}

export interface DelimiterInfo {
  name: string;
  isControlSequence: boolean;
  allowedMode: string;
  unicodeValue: string;
  attributes: { mathvariant: string | null };
  package: string;
}
