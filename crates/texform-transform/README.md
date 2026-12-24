# texform-transform

Internal implementation crate for [texform](https://crates.io/crates/texform). Do not depend on this crate directly — its API has no stability guarantees and may change in any release. Use the `texform` facade crate instead.

A phase-oriented AST rewrite pipeline. This guide owns phase behavior and profile selection. For rule metadata and authoring, use the [rule guide](src/rewrite/rules/README.md).

The crate runs four phase implementations in a fixed order, with LowerAttributes and FinalizeAst each invoked twice in the default pipeline. Callers choose a build-time `Profile` / `BuildConfig` to compile a rewrite plan, then use per-run `TransformConfig` values to gate phases and set runtime limits.

## Quick start

```rust
use texform_core::ast::Ast;
use texform_core::parse::{ParseConfig, ParseContext};
use texform_transform::{BuildConfig, Profile, TransformContext};

let parse_ctx = ParseContext::from_packages(&["base", "ams"]);
let (document, _) = parse_ctx
    .parse(r"\frac{a}{b}", &ParseConfig::default())
    .try_into_document()
    .expect("source should parse");
let mut ast = Ast::from_syntax_root(&document.to_syntax());

// Pick a profile. `Faithful` preserves layout while expanding commands; use
// `Corpus` for complete canonical labels, `Equiv` for equivalence comparison, and
// `Authoring` for author-facing output.
let context = TransformContext::from_build_config(
    BuildConfig::profile(Profile::Faithful),
    &parse_ctx,
)
.expect("transform context should build");

// `run` / `run_with` return `()` and do not collect counters.
// `run_with_report` is the same pipeline and returns this call's report.
let report = context
    .run_with_report(&mut ast, &parse_ctx, context.default_config())
    .expect("reported transform should succeed");

println!("rewrite iterations: {}", report.rewrite.iterations);
println!(
    "flatten removed_empty: {}",
    report.flatten_groups.actions.removed_empty
);
```

Build a context once and reuse it for repeated transforms with the same profile and knowledge base.

## Internal API

The crate's public surface is intentionally small:

| Item | Purpose |
|------|---------|
| `BuildConfig::profile(profile)` | Select build-time rule levels and default runtime config. |
| `TransformContext::from_build_config(config, parse_ctx) -> Result<Self, TransformBuildError>` | Precompile the rewrite plan once for reuse across many ASTs. |
| `TransformContext::run(ast, parse_ctx)` | Execute the precompiled pipeline with the profile default runtime config. Returns `()` and does not collect a report. |
| `TransformContext::run_with(ast, parse_ctx, config)` | Execute the precompiled pipeline with per-run overrides. Returns `()` and does not collect a report. |
| `TransformContext::run_with_report(ast, parse_ctx, config)` | Same execution as `run_with`, returning the diagnostic `TransformReport` for that call. Pass `default_config()` for profile defaults. |
| `TransformConfig` | Runtime phase gates, FlattenGroups behavior, and max rewrite iterations. |
| `TransformReport` | Per-phase diagnostic counters for one collecting call. |
| `TransformError` / `TransformBuildError` | Build-time and run-time error types. |

See [crate exports](src/lib.rs) for the internal Rust surface.

## Pipeline

`TransformContext::run` and `run_with` return `()`; `run_with_report` executes the same pipeline with diagnostic counters. Rule levels are compiled into the context, while runtime configuration gates individual phases.

The engine repeats the deterministic order **LowerAttributes → Rewrite → LowerAttributes → FinalizeAst → FlattenGroups** until every enabled phase has processed the current AST version. A phase that changes the AST increments that version and records the resulting version as its own last processed version. Phases already current are skipped. With all phases disabled, execution takes zero rounds.

- **LowerAttributes** canonicalizes declarative-scope commands and registered prefix wrappers. Prefix-backed values become wrappers; declarative-only effects retain their local scope.
- **Rewrite** applies the precompiled rule plan to its own fixed point, bounded by `rewrite.max_iterations`. The second LowerAttributes position handles generated attribute markers when Rewrite changes the AST.
- **FinalizeAst** merges adjacent Prime nodes, normalizes text sequences, and removes ignored spaces from column specifications.
- **FlattenGroups** removes redundant groups under the configured guards. Promoted slot contents are reconsidered in their new slot, so nested groups stabilize in one invocation.

Any phase mutation makes all other phases eligible again, including earlier ones. For example, flattening can expose adjacent attributes or a rewrite match; finalizing can create another singleton group to flatten. The engine allows at most eight rounds, then returns `TransformError::NotConverged` rather than silently returning an unstable tree. This is an internal budget, not a runtime option.

Once all enabled phases converge on a changed AST, **boundary separation** runs. It is not a phase and has no configuration, but if it inserts a separator it increments the AST version and the enabled phases re-converge on the separated tree within the same eight-round budget. When Rewrite is enabled, eliminated-form validation runs once after the loop and does not mutate the AST.

### Output contract and boundary separation

The transform output contract is the transformed-tree round trip: for every transformed tree `t` and both output styles, the output text reparses to `t`, up to representation-only differences such as an argument slot's own braces. Text idempotency follows from it together with transform stability. It covers trees produced by parsing and transforming; trees built or edited through the document API carry no such guarantee.

Deleting, replacing, or inserting nodes can create a **boundary hazard**: an adjacency that the parser never produces and that reparsing would change. Boundary separation finds and removes three kinds anywhere in the tree:

| Hazard | Example | Separated output |
| --- | --- | --- |
| Command capture: a known command reads a following sibling as an omitted trailing optional, star, delimited, or brace-group argument | `physics` `\ln\badbreak[2]x` in `Corpus` | `\ln { } [ 2 ] x` |
| Environment capture: an environment reads the first token of its body as an omitted trailing optional argument | `\begin{aligned}\big[a]\end{aligned}` in `Equiv` | `\begin {aligned} { } [ a ] \end {aligned}` |
| Text-mode space swallowing: a control word drops the space that starts the following text | `\text{\ldots\quad{} and}` in `Equiv` | `\text {\ldots{} and}` |

The separator is an empty group after the command, or at the start of the environment body. When the command would read that group too, the command is wrapped in a group instead, as in `{ \grad } { } ^ { \prime 2 }`; when a preceding command would read the wrapped group, the group grows left over it, as in `{ \curl \div } [ a ]`. The group stops before a declarative command so that its scope is not cut. Separators are ordinary tree nodes, so the serializer prints them as they are, and FlattenGroups never removes them (see [`FlattenGroupsConfig`](#flattengroupsconfig)).

The division of work with the serializer is: problems that only need whitespace in the text or an argument's own braces belong to the serializer; problems that need an extra node in the tree belong to boundary separation. For example, `\\` rejects a space before its optional `[...]`, and in math mode the serializer always writes a space between a control sequence and a following `[` or `*`, so `\\ [ x ]` needs no separator.

In math mode a separator is an empty ordinary atom, and a wrapping group turns the command into an ordinary subformula, so separation can change the spacing at that position, or whether a following binary operator such as `*` is read as binary. That cost is part of the rendering effect of the rule or phase that created the hazard. LowerAttributes where it preserves rendering and FlattenGroups with `preserve_rendered_spacing: true` promise unchanged rendering, so they must not rely on separation; the round-trip attribution test runs them on the adversarial boundary inputs and fails when separation was needed. Rule metadata does not record rendering effects, so a rule's reliance on separation is not checked here. Because boundary separation participates in the convergence loop, the enabled phases re-converge after any separator is inserted, so the transformed tree is a fixed point of another transform.

The scheduler relies on three phase contracts:

1. **C1: local idempotence.** One invocation reaches the phase's own structural fixed point, ignoring arena NodeIds.
2. **C2: no missed mutations.** A phase that changes the tree must return `true`, independently of whether reports are collected.
3. **C3: only LowerAttributes may overreport.** Rewrite, FinalizeAst, and FlattenGroups must return `false` at their fixed points. LowerAttributes conservatively reports attribute processing even when it regenerates an equivalent tree. Allowing another phase to overreport would require revisiting termination.

Prefix singleton arguments directly use their sole content node, matching FlattenGroups' canonical slot shape. This internal AST shape is visible through document inspection; serialization is unchanged by removing the redundant implicit wrapper. Argument containers preserve user brace layers during parsing. FlattenGroups removes direct redundant argument layers independently of preservation guards; LowerAttributes consumes these same layers before collecting a prefix body.

## Unknown commands and environments

TeXForm does not guarantee accurate transform output when the input contains unknown commands or environments (nodes parsed with `known: false`). Their arguments, scope, and spacing are unknown. FlattenGroups keeps every consecutive brace group following an unknown command in all profiles, including empty groups and a group used as a scripted base. This structural protection is independent of `preserve_rendered_spacing` and the command-contact spacing guard. It preserves possible argument boundaries; other phases still normalize their contents, and an unknown declaration cannot protect its enclosing scope. Explicit report calls list unknown input names in `warnings`, deduplicated and sorted by kind and name, even when every phase is disabled. Plain calls do not collect warnings. Callers that need to exclude these formulas can parse with `ParseConfig::reject_unknown`, which reports unknown names as diagnostics, or check `NodeRef::is_known` before transforming; it returns `Some(false)` for unknown commands and environments. Python uses the same names (`ParseConfig(reject_unknown=True)`, `node.is_known()`); JavaScript uses `rejectUnknown` and `node.isKnown()`.

## Reference semantics

LaTeX and web renderers such as MathJax sometimes read or typeset the same source differently. The transform follows two rules, in this order:

1. Keep the source form when that avoids choosing between the readings.
2. When one reading must be chosen, follow TeX.

For example, the space in `a\space b` is ignored by TeX in math mode but has width in MathJax. New rules and phase changes should check both engines where they may differ, and document any remaining difference in the rule's top-level comment. Existing rules do not all meet this standard yet. Knowledge-base signatures come mostly from MathJax, so the parser also accepts some syntax that LaTeX rejects, such as `f' '`, which LaTeX reports as a double superscript.

## Configuration

### `TransformConfig`

Per-run configuration nests `lower_attributes`, `rewrite`, `finalize_ast`, and `flatten_groups`. Each phase has an enable flag; Rewrite also carries `max_iterations`. Start from the selected profile's defaults when changing individual options. Rust callers pass a complete `TransformConfig`. Bindings merge partial overrides onto a base config. See [config.rs](src/config.rs) for fields and constructors.

### Profiles

Each profile selects cumulative build-time rule levels and supplies a default runtime config.

| Profile | Rule levels | `flatten_groups` | Target scenario |
| --- | --- | --- | --- |
| `Authoring` | `Authoring` | `enabled: true, preserve_rendered_spacing: true` | Polished author-facing formatting; stylistic choices kept. |
| `Faithful` | `Authoring` + `Faithful` | `enabled: true, preserve_rendered_spacing: true` | Render-faithful universal forms. |
| `Corpus` | `Authoring` + `Faithful` + `Corpus` | `enabled: true, preserve_rendered_spacing: false` | Complete canonical forms that remain suitable labels for the original formulas. |
| `Equiv` | `Authoring` + `Faithful` + `Corpus` + `Equiv` | `enabled: true, preserve_rendered_spacing: false` | Aggressive intermediates for equivalence comparison, including projections that discard visually salient choices. |

#### `RuleLevel`

Every rule belongs to exactly one ordered level. A rule's level is the first profile that accepts the rule output as a suitable product.

| Level      | Intent |
|------------|--------|
| `Authoring` | Author-editable canonical syntax: legacy modernization, typo fixes, and alias canonicalization without collapsing legitimate notation choices. |
| `Faithful` | Render-faithful universal forms for compact, package-specific, or legacy input. |
| `Corpus` | Complete, stable canonical forms that remain valid training labels for the original formulas; only training-irrelevant presentation variants and specialized vocabulary may collapse. |
| `Equiv` | Output is only suitable as an equivalence-checking, deduplication, or fingerprint intermediate, not as a corpus label; it may discard visually salient presentation choices. |

Classify a rule by asking which profile first accepts its output. A Corpus output must remain a credible complete label for the original formula. If a rewrite materially removes size, stretch, placement, visual hierarchy, or a notation distinction useful for training, classify it as `Equiv` even when notation identity, reading order, and structural roles remain intact.

If a rule's behavior on some inputs differs notably from its usual effect, document that in the rule's top-level comment.

### `FlattenGroupsConfig`

FlattenGroups removes structurally redundant `Explicit` and `Implicit` groups. The public per-run type has two fields:

| Field | Meaning |
| --- | --- |
| `enabled` | Run the phase when `true`; skip it entirely when `false`. |
| `preserve_rendered_spacing` | Keep groups whose only public-facing effect is rendered math spacing. This does not control serializer source whitespace. Structural guards stay on even when this is `false`. |

The four core actions are:

| Action                  | Trigger                                                                                          |
|-------------------------|--------------------------------------------------------------------------------------------------|
| `removed_empty`         | Empty `GroupChild` (`{}`) is dropped.                                                            |
| `replaced_single_child` | Single-child `GroupChild` is replaced by its child.                                              |
| `inlined_multi_child`   | Multi-child `GroupChild` is spliced into its parent's child sequence.                            |
| `unwrapped_slot`        | Single-child group occupying an `Argument` / `ScriptSub` / `ScriptSup` / `Infix*` slot is unwrapped. |

These actions are the default behavior. Each preserve predicate belongs to one of two categories:

- **Semantic / structural guards** — disabling them changes script binding, environment cell boundaries, declarative scope, or infix scope. Both parsed semantics and rendered output change. A public config keeps these on whenever the phase runs.
- **Spacing guards** — disabling them only affects atom-spacing and unary/binary classification context. Parsed semantics are unchanged; rendered output may differ by a thin space. They follow `preserve_rendered_spacing`. For example, `Corpus` and `Equiv` flatten `\cos{(u)}` to `\cos ( u )`: the group is an ordinary atom after the operator and gets a thin space, while a bare `(` gets none.

Three structural protections are always on while the phase runs and are not `FlattenGroupsGuards` fields. Brace groups after an unknown command are kept (see [Unknown commands and environments](#unknown-commands-and-environments)). A group holding only `,` directly between two digits is kept, as in `1{,}010{,}000`: the braces make the comma part of the number, and `1,010,000` would read as a list. Other groups such as `a{,}b` only affect spacing and follow `preserve_rendered_spacing`. The comma hits are counted as `lone_atom_spacing_char`. A group is also kept when splicing it would create a boundary hazard (see [Output contract and boundary separation](#output-contract-and-boundary-separation)): a token directly after a command whose argument signature still has an omitted trailing optional or delimited slot accepting that token, a token at the start of an environment body that the environment would read the same way, or, in text mode, text starting with a space directly after a control word. Splicing joins the preceding sibling to the group's first child and the group's last child to the following sibling; an empty group joins its two neighbors. With `physics`, `\sin` takes an optional `[...]`, so `\sin{[2]}x`, `{\sin}[2]x`, and `\sin{}[2]x` all keep their braces instead of becoming `\sin[2]x`, which a reparse would read as an argument; likewise `\text{\ldots{} and}` keeps its empty group. A command carrying scripts has stopped reading arguments and is not protected, and the check uses only delimiters the signature records. It also counts the space that the serializer writes in math mode between a control sequence and a following `[` or `*`, so `a\\{[x]}b` may still become `a \\ [ x ] b`, since `\\` rejects a space before its optional argument. This protection also keeps every separator that boundary separation inserts. These boundary hits are counted as `argument_capture`.

Fine-grained per-guard control is not a public API. It lives on the internal `FlattenGroupsGuards` type.

#### Profile defaults and disabling

`Authoring` and `Faithful` enable FlattenGroups with `preserve_rendered_spacing: true` (every internal guard on). `Corpus` and `Equiv` enable FlattenGroups with `preserve_rendered_spacing: false` (only structural guards stay on). `FlattenGroupsConfig::DISABLED` skips FlattenGroups (`enabled: false`, `preserve_rendered_spacing: true`). See [FlattenGroups configuration](src/flatten_groups/mod.rs) for exact fields and defaults.

### `FlattenGroupsGuards` (internal / unstable)

`FlattenGroupsGuards` is the complete per-run protection set. It is an unstable research/internal surface: field names, layout, and the run-with-guards entry may change without notice. Public callers should use `FlattenGroupsConfig` only.

| Field | Category | Example | What the guard preserves |
| --- | --- | --- | --- |
| `declarative_scope` | Semantic | `{\bf x} y` | Groups whose subtree contains a declarative command (e.g. `\cal`, `\bf`), to avoid leaking declarative scope into following siblings. |
| `script_base` | Semantic | `{ab}^2` | Groups occupying a `ScriptBase` slot, to avoid changing which atom subscripts or superscripts attach to. |
| `env_body` | Semantic | `\begin{matrix} {a} & b \end{matrix}` | Groups inside an environment body, except a lone `Prime` in a superscript slot, to preserve cell boundaries and intra-cell spacing. |
| `infix_scope` | Semantic | `{a \over b}` | `GroupChild`s whose subtree contains an `\over`-style infix, to preserve the infix scope. |
| `command_contact` | Spacing | `\cos{A}`, `{\int}`, `{a \in} b` | `GroupChild`s whose preceding sibling, first child, or last child is command-like. The last child counts only when an atom follows the group: a next sibling, or the closing `\right` of the enclosing `\left…\right` group. |
| `empty_group` | Spacing | `{}` | Empty `GroupChild`s, to preserve spacing / kerning effects. |
| `lone_atom_spacing_char` | Spacing | `{+}`, `{,}`, `{*}_N`, `{·}m` | Singleton groups containing only one math atom-spacing character. |
| `leading_atom_spacing_char` | Spacing | `{+x}`, `{,y}` | Multi-child `GroupChild`s whose first child is a math atom-spacing character. |
| `trailing_atom_spacing_char` | Spacing | `{x+} y`, `{a,} b` | Multi-child `GroupChild`s whose last child is a math atom-spacing character, when an atom follows the group as for `command_contact`. Inside the group a trailing Bin becomes Ord and a trailing Rel or Punct gets no following space; splicing would restore both. |
| `delimited_pair` | Spacing | `{\left( a \right)}` | `GroupChild`s whose subtree contains a `\left…\right` delimited group. |

Atom-spacing characters: `= < > + - , : ; . / * ! ? | ·`.

#### Sub-flag

| Field | Depends on | Example | Effect |
| --- | --- | --- | --- |
| `command_like_includes_scripted_base` | `command_contact` | `\sin^2{x}` | When classifying "command-like" for the adjacency check, recurse through `Scripted` bases. Disabled, `\sin^2` (a `Scripted` node) is no longer treated as command-like and the trailing `{x}` is flattened. |

This sub-flag does not gate any group on its own; it only refines the classification used by `command_contact`. When `command_contact` is `false`, the sub-flag has no effect.

Guard hit counters use the names below. They still count the first matching situation in evaluation order. `command_contact_via_scripted_base` is the Scripted-base subset of `command_contact`: it is incremented together with `command_contact` and is not a separate guard. The configuration switch that enables that classification remains `command_like_includes_scripted_base`.

| Guard or sub-count | `guard_hits` field |
| --- | --- |
| Unknown-command protection (always on) | `unknown_command_arguments` |
| Boundary protection (always on): argument capture and text-mode control-word spacing | `argument_capture` |
| `declarative_scope` | `declarative_scope` |
| `script_base` | `script_base` |
| `env_body` | `env_body` |
| `infix_scope` | `infix_scope` |
| `command_contact` | `command_contact` |
| Scripted-base subset of `command_contact` | `command_contact_via_scripted_base` |
| `empty_group` | `empty_group` |
| `lone_atom_spacing_char`, and the always-on protection of a comma between digits | `lone_atom_spacing_char` |
| `leading_atom_spacing_char` | `leading_atom_spacing_char` |
| `trailing_atom_spacing_char` | `trailing_atom_spacing_char` |
| `delimited_pair` | `delimited_pair` |

## Reports

[TransformReport](src/report.rs) contains one report per phase. Every phase accumulates its invocations across all rounds in the same report; already-canonical nodes are not recounted by FinalizeAst. LowerAttributes sums all of its invocations, including consumed forms that are emitted again, so a non-zero counter does not by itself mean the serialized output changed. Rewrite sums iterations across invocations, including each final unchanged convergence check, and per-rule applied or skipped outcomes. FinalizeAst records `prime_run_merges` and `text_normalizations`, which includes normalized column specifications. FlattenGroups records actions and `guard_hits`; when command adjacency is established through a scripted base, both `command_contact` and `command_contact_via_scripted_base` increment. A disabled phase stays present as zeros or empty containers.

`run` and `run_with` do not allocate that report. Report-only scans, including redundancy counters and trailing empty-segment diffs, run only for `run_with_report` and the research guard overlay. The scheduler records Applied and Skipped results; rule contexts do not.

Bindings use a transport DTO with the same four-phase hierarchy. Rules are sorted by key and attributes by axis then value. Keep changes synchronized with [shared binding DTOs](../texform/src/bindings/mod.rs); host Python stubs and TypeScript declarations mirror that DTO.

## Phase internals

### LowerAttributes

`lower_attributes/table.rs` defines the static attribute table and validates it against the builtin knowledge base in unit tests. The phase recognizes declarative commands (for example `\bf`, `\large`, `\sf`) and registered prefix wrappers (for example `\mathbf{...}`, `\textbf{...}`) from that table. It does not hard-code a protected command list.

Attributes are tracked as an `AttributeSet`. Prefix-backed values become wrappers; declarative-only values remain inside the existing local group or prefix argument, while siblings resume the state from before that scope. The phase records only declarations that remain outside emitted wrappers, preserves explicit style across implicit math boundaries, and never synthesizes default style or size commands. A redundant declarative or a prefix with an empty body normally vanishes, but stays when removing it would create a boundary hazard, as in the `physics` `\Im\mathbf{}{x}`, where `\Im` would otherwise read `{x}`; this keeps the phase from relying on boundary separation.

Each math list is classified from its local AST shape (root and brace groups, `\left...\right` content, environment bodies, and command arguments). `&` and `\cr` always end a declarative scope; `\\` and row-start rules end it in environment bodies and `\middle` in delimited content. Separators whose effect is uncertain (`\\` in a command argument, `\newline` in an alignment, and the active delimiters of `braket`'s `\Braket`, `\Set`, and `\set`) keep a crossing declarative in its source form. Infix operands inherit only the math font, which also flows from the left operand into the right one, and a script base never holds a bare scripted node.

During collection, prefix wrappers and brace groups holding a declarative are kept as structured source units. The emitter splices a unit into its list unless a declarative-only value inside it differs from the state before it, then emits every axis in a fixed order so attribute markup merges and flattens (`{\rm a}{\rm b}` becomes `\mathrm{a b}` and `\mathbf{\mathit{x} y}` becomes `\mathit{x}\mathbf{y}`). A unit that stays is emitted on its own and only exposes the state before it, so an enclosing unit around it can still be spliced. A few placements are only settled by reading the emitted tree again, so the phase repeats itself within the same invocation, reporting only its first pass, until the tree no longer changes.

The engine may run this phase before and after Rewrite, or in later rounds after another phase changes the AST. All invocations share one `enabled` switch and one cumulative report. Before rebuilding, the phase marks subtrees containing registered attribute markers or boundary whitespace that may need splitting, then skips unrelated subtrees. Its output depends only on the resulting attributes, so a single invocation reaches the same fixed point as repeated lowering.

### Rewrite

Rules live under `src/rewrite/rules/<package>/<level>/<group>/` and are auto-registered through `src/rewrite/rules/generated.rs` (maintained by `build.rs`). Each rule is a unit struct implementing `RewriteRule` with a static `RuleMeta` descriptor.

`RuleMeta` is the static contract used to filter and order rules, invalidate them after runtime knowledge mutations, schedule fixed-point attempts, and check eliminated forms after the full pipeline. `TransformContext::from_build_config` compiles that metadata and its trigger-name index into a reusable `Plan`; `scheduler::drive_fixed_point` then runs the plan until no rule applies or `max_iterations` is exceeded.

See [`src/rewrite/rules/README.md`](src/rewrite/rules/README.md) for the authoritative metadata contract, including `triggers`, `eliminates`, `touches`, `produces`, dependency ordering, mutation filtering, convergence requirements, and the macro-based rule DSL.

### FinalizeAst

An idempotent pass (`src/finalize_ast/`) for profile-neutral AST representation canonicalization. Rewrite owns surface-to-semantic rewrites (for example `Command("prime") → Prime { count: 1 }`); FinalizeAst owns canonical AST shape: merging adjacent `Prime` nodes, merging adjacent text-mode `Text` siblings, collapsing ordinary lexer whitespace runs to one U+0020 without trimming edge spaces, and cleaning empty text (sequence children are deleted; empty `TextContent` slots become an empty implicit text group). It also removes spaces outside braces in column specifications, which LaTeX and MathJax ignore, so `{c | c}` becomes `{c|c}`; braced content such as `@{ }` and `p{1 cm}` is kept, and a specification with a backslash outside braces is left unchanged. The engine reruns `finalize_ast::run` whenever another phase changes the AST after its last invocation. The phase is enabled by default in every profile and gated by `TransformConfig.finalize_ast.enabled`.

### FlattenGroups

Iterates bottom-up passes (`visit` → `try_unwrap` in `src/flatten_groups/mod.rs`) to a local fixed point so sibling unwraps that release a left-side guard converge within one invocation. Actions accumulate across passes while `guard_hits` are recorded from the final stable pass. For each node the visitor:

1. Collects subtree-wide flags (`has_declarative`, `has_infix`, `has_delimited`) on the way down.
2. Tracks the `in_env_body` context flag through `Slot::EnvBody` edges.
3. On the way back up, calls `try_unwrap` to check whether the current group should be flattened. The always-on unknown-command and boundary protections run first; the protection of a comma between digits is checked with `lone_atom_spacing_char`. Each `FlattenGroupsGuards` predicate (`declarative_scope`, `script_base`, `env_body`, `infix_scope`, `command_contact`, `empty_group`, `lone_atom_spacing_char`, `leading_atom_spacing_char`, `trailing_atom_spacing_char`, `delimited_pair`) short-circuits with an early return that increments the matching `guard_hits` counter; the first matching guard wins. `command_like_includes_scripted_base` only refines the `command_contact` classification, and a hit through that refinement also increments `command_contact_via_scripted_base`.
4. If no guard fires and the group's content mode matches its parent's context mode, the group is unwrapped via either `unwrap_group_child` (multi-child splice) or `redirect_single_child_slot` (single-child slot replacement).

Argument-slot redirects bypass all preservation guards, retaining only the content-mode check. Other slots keep their existing guards. After a slot redirect, the promoted child is checked again in its new slot with the same subtree flags. The `slot_can_unwrap` helper restricts redirect-style unwrapping to single-child groups in `Argument`, `Script*`, and `Infix*` slots; `EnvBody` slots are never unwrapped.

## Errors

Build errors reject invalid rewrite plans; run errors report rule failures, exhausted iteration limits, or residual eliminated forms. See [engine errors](src/error.rs) and [rewrite errors](src/rewrite/mod.rs) for variants. Errors must propagate through the facade and bindings rather than becoming successful reports.

## Tests

Keep individual rule cases inline and phase/interaction tests under `tests/`. Run `cargo test -p texform-transform` for the subsystem; it includes the fast round-trip tests in `tests/reparse_roundtrip.rs`. Follow [TESTING.md](../../TESTING.md) for facade coverage and the required full corpus contract check.

## See also

- High-level overview: [repository README](../../README.md).
- Architecture: [`ARCHITECTURE.md`](../../ARCHITECTURE.md) (Transform Engine section).
- Rule authoring guide: [`src/rewrite/rules/README.md`](src/rewrite/rules/README.md).
