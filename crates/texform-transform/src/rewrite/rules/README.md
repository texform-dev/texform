# Transform Rules

This guide owns rewrite-rule layout, metadata, and authoring conventions. Read the [transform reference](../../../README.md) for phase behavior and profile definitions.

## Attribute Markers

Do not add one-off transform rules for declarative-scope commands such as `\bf`, `\rm`, `\large`, or `\displaystyle`, or for registered prefix wrappers such as `\mathbf` and `\textbf`. These markers are handled by the dedicated LowerAttributes phase before and after normal rule execution. The data source for that phase is `src/lower_attributes/table.rs`. A declarative effect with no prefix target remains inside a local group; do not rewrite it as if it applied to siblings outside that group.

Ordinary rewrite rules can assume registered attribute markers have already been lowered to the canonical form by the time they run.

## Adding a New Rule

1. Create a new `.rs` file under the package/level/group layout, for example `base/authoring/over_family/over_to_frac.rs` or `physics/authoring/trace_alias/trace_to_tr.rs`.
2. Define and export exactly one `pub static MY_RULE: MyRuleType` where the constant name is the UPPER_SNAKE_CASE form of the file stem.
3. That's it — the build script auto-discovers the file and registers it.

No manual edits to `mod.rs` are required. The `build.rs` at the crate root scans this directory at compile time, generates a standard Rust module tree in `generated.rs`, and aggregates every rule constant into `ALL_RULES`.

## File Layout

Each rule must live in a single file.

Keep the following pieces together in that file:

1. The rule type itself
2. Small rule-local helpers
3. Inline tests under `#[cfg(test)] mod tests`

`mod.rs` only contains `include!("generated.rs")`; the generated file is tracked so release verification can confirm it is up to date without modifying the package source. Do not edit the generated registry by hand.

Rules use this directory structure:

```text
<package>/<level>/<directory_group>/<rule_file_stem>.rs
```

- `package` is the owning rule package, such as `base`, `ams`, or `physics`.
- `level` is the rule level: `authoring`, `faithful`, `corpus`, or `equiv`.
- `directory_group` is the Rust module path segment for a human-readable group. It must be snake_case. It is not part of `RuleMeta` and does not affect scheduling.
- `rule_file_stem` is the rule id/rule name with `-` converted to `_`. Uppercase letters from the rule id are preserved, for example `implies-to-Longrightarrow` becomes `implies_to_Longrightarrow.rs`.

Rule group directories must use standard snake_case Rust module names. Rule file stems must be valid Rust module names and may contain ASCII uppercase letters when the rule id does. Group names written as dash slugs elsewhere are converted to snake_case Rust path segments here.

The rule key remains `<package>/<name>`, independent of the directory group.

Prefer defining metadata as a function-local static inside `meta()`:

```rust
fn meta(&self) -> &'static RuleMeta {
    static META: RuleMeta = RuleMeta { /* ... */ };
    &META
}
```

This keeps the metadata physically close to the trait implementation without adding another file-level symbol for every rule.

For repeated rule shells, prefer the crate-private authoring macros:

```rust
use crate::rewrite::{alias_rule, char_targets, cmd_targets, define_rule, env_targets};
```

These macros are intentionally local to `texform-transform`; they are ergonomics helpers for builtin rules, not a public rule-definition API.

## Metadata and the rewrite contract

`RuleMeta` is a **static plan contract**, not a runtime audit log of every target `apply` inspects. Define the consumes set as `C = eliminates ∪ touches`; the engine uses the metadata as follows:

| Layer | Fields | Engine behavior |
| --- | --- | --- |
| Plan filtering | `level`, `enabled_by_packages`, `consumes`, `produces` | Filter by profile and active packages, verify that every consumed target resolves to a matching active definition in its allowed modes, and require every produced target to exist in the `ParseContext` |
| Mutation safety | `eliminates`, `touches`, `produces` | Exclude the whole rule when the runtime mutation summary contains any declared target name |
| Scheduling | `triggers` | Index rule attempts by named target; every trigger must also appear in `C` |
| Dependency ordering | `produces`, `C` | Add `A → B` when `produces(A) ∩ C(B)` is non-empty, then reject cycles |
| Output contract | `eliminates` | After the full pipeline, reject output in which an eliminated target remains |

`Plan::build` validates non-empty triggers, `triggers ⊆ C`, package availability, consumed-definition compatibility, produced-target availability, and an acyclic dependency graph. It does not infer `enabled_by_packages` or enforce a unique eliminate owner. Registry tests in `tests/rewrite_context.rs` validate package inference, unique eliminate ownership and consumed/produced definition invariants across bounded package configurations (including order-sensitive permutations) at Equiv level, and disjoint `eliminates` and `produces` sets for every registered rule.

Domain guards such as whitelists, neighbor-class checks, and package-owner predicates stay in the rule body and tests when `apply` validates them at runtime. They are not metadata merely because the implementation inspects them.

### Definition Identity and Guards

Scheduling and node matching still operate by target name (`RuleTargetKey`), not by comparing per-node definitions at runtime. Definition identity is enforced at two boundaries instead:

- **Consumed targets (`eliminates` and `touches`):** `Plan::build` checks every consumed `RuleTarget` in each `ContentMode` permitted by the record's `allowed_mode`. When the `ParseContext` defines that name in that mode, the active definition must match the record (same `kind` and `argspec.source` for commands; same `argspec.source` and `body_mode` for environments; an active character view with the same `unicode_value` rather than an overriding explicit command for characters). Otherwise the whole rule is excluded from the plan (or fails with `RuleAvailabilityFailure::ConsumedDefinitionMismatch` when explicitly selected). For example, loading `braket` after `physics` automatically excludes `physics/physics-bra-expand`, `physics/physics-ket-expand`, and `physics/physics-braket-expand`.
- **Produced targets (`produces`):** `Plan::build` only checks that produced target names exist in the `ParseContext`; it does not exclude a rule when another package redefines one of its outputs, so safe branches of multi-output rules (such as `ams/operatorname-to-named-function`) stay active. Instead, the rule must guard each produced target in `apply` before emitting it, and `produced_definition_mismatch_snapshot` in `tests/rewrite_context.rs` records every `(rule, target, minimal_packages)` pair whose active definition can differ from the declared record.

When writing a produced-target guard, inspect the active record in the relevant mode and skip if another package has taken over the name:

```rust
if !cx
    .lookup_command(record.name, ContentMode::Math)
    .is_some_and(|active| active.from_packages == ["base"])
{
    return Ok(RuleEffect::Skipped);
}
```

If a rule is intended to target the overriding package's definition across its entire enabled domain (such as a `physics`-only rule emitting `\sin`), reference that package's builtin record in `produces` instead of adding a snapshot entry.

### Boundary hazards

Deleting or replacing a node can leave neighbors that a reparse would bind differently, such as the `physics` `\ln` reading a following `[2]` once a separator between them is gone. The engine removes these boundary hazards during convergence and re-converges the enabled phases on the separated tree (see [Output contract and boundary separation](../../../README.md#output-contract-and-boundary-separation)). Rules follow this contract:

- Rules need not handle boundary hazards themselves. Where separation is needed, the separator can change the rendered spacing or atom class at that position, and that change is part of the rule's rendering effect.
- Rules read arguments only from argument slots. A rule must not merge an adjacent sibling into a command's arguments: during Rewrite a sibling may have become adjacent only because an invisible node between them was just deleted.
- Choosing an output form from the siblings is allowed, for example avoiding a short command name that would read a following parenthesis. The form may then depend on rule order, but the meaning does not.

Rules must still keep the AST valid, for example with `remove_node_preserving_slot` for nodes outside a sibling sequence.

### `eliminates` vs `touches`

- **`eliminates`**: targets the enabled rewrite pipeline **promises** to remove from successful output in the rule's declared domain. These targets alone feed `collect_eliminated_violations`. If a valid input branch intentionally returns `Skipped` and may preserve the same target, use a touches-only conditional rule instead. A transform error aborts the pipeline and is not a residual-target contract case.
- **`touches`**: static **structural partners** in the rewrite shape that the rule rewrites, splits, or co-consumes without promising global elimination. They join `C` for trigger-membership validation, dependency ordering, and runtime-mutation invalidation. They are not eliminate owners and are not checked after the fixed point.

**Put in `touches`:** fixed partners or separators in multi-command forms (plain-TeX matrix bodies + `cr`); sibling targets co-consumed with the trigger (`not` + `in`); the partial source itself when the rule only rewrites some occurrences (`dots` → `ldots`/`cdots`).

**Do not put in `touches`:** eligibility / classification / adjacency probes resolved only by runtime predicates (for example the atom after `\dots`, or an operator whitelist checked before dropping `\limits`). Document those in the rule comment and tests.

Over-declaring `touches` invents false dependency edges and makes any runtime mutation of those names disable the entire rule. Under-declaring it hides structural partners or leaves a trigger outside `C`.

### Scheduling with `triggers`

`RuleMeta.triggers` is the required scheduling entry list. The engine attempts the rule only on nodes matching `triggers`.

For ordinary single-target rules, set `triggers` to the eliminated target. Use a smaller trigger list when a rule consumes multiple targets but has a smaller natural entry point. Examples include owner-command structures such as `\matrix{a \cr b}`.

Do not use `triggers` to hide dependencies. Every trigger target must also appear in `eliminates` or `touches`.

```rust
triggers: cmd_targets![&base::cmd::OVER],
consumes: RuleConsumes {
    eliminates: cmd_targets![&base::cmd::OVER],
    touches: &[],
},
```

```rust
triggers: cmd_targets![&base::cmd::MATRIX],
consumes: RuleConsumes {
    eliminates: cmd_targets![&base::cmd::MATRIX],
    touches: cmd_targets![&base::cmd::CR],
},
```

Here `cmd:cr` is a touched separator inside the structure, not a global eliminated-form contract owned by `matrix-to-matrix-env`.

### Touches-only rules

When `eliminates` is empty and `touches` is non-empty, every `RuleEffect::Applied` must strictly decrease a well-founded measure (eligible trigger count, adjacent chunk size, wrapper nesting depth, and so on). Non-matching nodes stay unchanged and return `Skipped`. Plan acyclicity does not prove single-rule convergence; the static graph only sees `produces` vs `eliminates ∪ touches`, not arbitrary AST rewrites inside `apply`.

## Builtin Record Imports

Always import builtin records through an explicit package module:

```rust
use texform_knowledge::builtin::base;
use texform_knowledge::builtin::ams;
use texform_knowledge::builtin::bboldx;
```

When referencing builtin records in consumes or produces, always use the package-qualified path:

```rust
RuleTarget::Command(&base::cmd::FRAC)
RuleTarget::Environment(&ams::env::ALIGN)
RuleTarget::Character(&bboldx::chars::BBDOTLESSI)
```

The target contract is package-insensitive: each target means `kind + name`. The package-qualified Rust path exists because `RuleTarget` stores a concrete builtin record reference.

## Package Variants

Do not duplicate same-name package variants in rule metadata. `RuleConsumes` and `RuleProduces` are interpreted as `kind + name`, so each target appears once:

```rust
use texform_knowledge::builtin::base;

consumes: RuleConsumes {
    eliminates: cmd_targets![&base::cmd::OVER],
    touches: &[],
},
produces: RuleProduces {
    targets: cmd_targets![&base::cmd::FRAC],
},
```

If the same command, environment, or character name exists in multiple packages, use the record that supplies the produced definition throughout the rule's enabled domain when it is known; otherwise choose the first builtin record by texform package import order. For example, physics-only rules producing `sin` use `physics::cmd::SIN`. `enabled_by_packages` declares which input packages make the rule loadable; it does not constrain which package supplies a produced target.

Package-specific split decisions are based on structural signatures:

1. Commands use `CommandKind + argspec.source + allowed_mode`
2. Environments use `argspec.source + body_mode`
3. Same signature means one rule with all matching packages in `enabled_by_packages`
4. Different signatures mean separate rules

The transform plan collapses every target to `RuleTargetKey` (`kind + name`) for topological sort, cleanup-boundary checks, mutation filtering, and eliminated-form derivation.

## define_rule!

Use `define_rule!` when the rule metadata is regular but the AST rewrite logic still needs ordinary Rust code:

```rust
define_rule! {
    pub static OVER_TO_FRAC: OverToFracRule {
        key: Base / "over-to-frac",
        level: Authoring,
        summary: "Rewrite infix \\over into prefix \\frac",
        enabled_by_packages: [Base],
        triggers: cmd_targets![&base::cmd::OVER],
        consumes: RuleConsumes {
            eliminates: cmd_targets![&base::cmd::OVER],
            touches: &[],
        },
        produces: RuleProduces {
            targets: cmd_targets![&base::cmd::FRAC],
        },
        apply(rule, cx, node_id) {
            // normal Rust body
        }
    }
}
```

Prefer this macro for rules that:

1. Rebuild nodes or subtrees
2. Need shape validation with `RuleContext`
3. Need bespoke matching logic beyond simple rename canonicalization

The inline form exposes `Self::KEY`, and rule bodies should bind a scoped context with `cx.for_rule(Self::KEY)` for shape checks and argument extraction. The explicit rule variable remains available for rare cases that need the full rule value.

## Choosing `level`

Classify a rule by asking which profile first accepts its output as a suitable product. See [RuleLevel](../../../README.md#rulelevel) for the level definitions; keep them in the transform reference rather than duplicating them per rule.

## alias_rule!

Use `alias_rule!` for unconditional rename canonicalization of structurally compatible prefix commands, character-backed commands, or environments. Every alias must be fully equivalent to the canonical target in every input; physics.sty defines `\dv` as `\derivative`, for example:

```rust
alias_rule! {
    pub static DERIVATIVE_TO_DV: DerivativeToDvRule {
        key: Physics / "derivative-to-dv",
        level: Authoring,
        summary: "Collapse derivative to the compact dv command.",
        enabled_by_packages: [Physics],
        canonical: &physics::cmd::DV,
        aliases: [&physics::cmd::DERIVATIVE],
    }
}
```

Pass `kind: char` for character-backed command aliases and `kind: env` for environment aliases:

```rust
alias_rule! {
    pub static LE_TO_LEQ: LeToLeqRule {
        key: Base / "le-to-leq",
        level: Authoring,
        summary: "Collapse le to the standard leq character.",
        enabled_by_packages: [Base],
        kind: char,
        canonical: &base::chars::LEQ,
        aliases: [&base::chars::LE],
    }
}

alias_rule! {
    pub static DCASES_TO_CASES: DcasesToCasesRule {
        key: Mathtools / "dcases-to-cases",
        level: Equiv,
        summary: "Rewrite the display-style mathtools dcases environment to AMS cases.",
        enabled_by_packages: [Mathtools],
        kind: env,
        canonical: &ams::env::CASES,
        aliases: [&mathtools::env::DCASES],
    }
}
```

When an alias renders like the canonical target only in some contexts, write a `define_rule!` that checks them. physics.sty prints `\trace(x)` with literal parentheses but `\tr(x)` with an auto-sized fence, so `physics/trace-to-tr` renames only a bare `\trace`.

`alias_rule!` enforces only structural invariants (via debug assertions on first metadata initialization):

1. The alias list must be non-empty and must not contain the canonical target
2. Prefix command form (no `kind:` field): canonical and aliases must all be `Prefix` with matching `allowed_mode` and `argspec.source`
3. `kind: char`: canonical and aliases must share the same `allowed_mode`, and runtime nodes must carry zero arguments
4. `kind: env`: canonical and aliases must share the same `allowed_mode`, `body_mode`, and `argspec.source`, and runtime nodes must match the expected argument slot count

`alias_rule!` declares aliases as eliminated targets and the canonical record as the produced target (using `RuleTarget::Command`, `RuleTarget::Character`, or `RuleTarget::Environment` according to the form). The engine attempts the rule when the current node matches one of the alias names.

Do not use `alias_rule!` for:

1. Package-variant handling of same-name targets
2. Infix or declarative command canonicalization
3. Rules that need context guards or any AST surgery beyond renaming the matched node

## Sugar Macros

Use the small metadata helpers when they reduce noise:

```rust
cmd_targets![&base::cmd::FRAC]
env_targets![&ams::env::ALIGN]
char_targets![&bboldx::chars::BBDOTLESSI]
```

These macros only wrap builtin paths into `RuleTarget::*` arrays. They do not infer package variants, enabled packages, canonical forms, or any other rule semantics.

## Shared Helper Imports

For shared transform helpers, import the specific functions you use:

```rust
use crate::rewrite::helpers::{mandatory_content_slot, prefix_command_node};
```

Use `RuleContext` helpers for node matching and shape checks when possible:

```rust
let Some(infix) = cx.match_infix(node_id, &base::cmd::OVER) else {
    return Ok(RuleEffect::Skipped);
};
let subject = infix.subject();
cx.for_rule(Self::KEY).expect_no_args(infix.args, &subject)?;
```

## Testing a Rule

Use `BuildConfig::profile(...).only_rule_for_tests(...)` to isolate a rule within a profile that selects its level. Rule filters narrow the selected profile; they cannot enable an excluded level. Add inline golden tests and focused guard/convergence cases, then follow [TESTING.md](../../../../../TESTING.md) for phase tests and corpus validation.
