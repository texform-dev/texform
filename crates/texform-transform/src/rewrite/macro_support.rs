use texform_knowledge::specs::{
    BuiltinCharacterRecord, BuiltinCommandRecord, BuiltinEnvironmentRecord, CommandKind,
};

use crate::ast::{Node, NodeId};
use crate::rewrite::RuleError;
use crate::rewrite::helpers::bare_command_node;
use crate::rewrite::rule::{RuleEffect, RuleKey};
use crate::rewrite::rule_context::RuleContext;

pub(crate) fn debug_assert_prefix_alias_package_compatible(
    canonical: &'static BuiltinCommandRecord,
    aliases: &[&'static BuiltinCommandRecord],
) {
    debug_assert!(
        !aliases.is_empty(),
        "alias_rule! requires at least one alias record"
    );
    debug_assert_eq!(
        canonical.kind,
        CommandKind::Prefix,
        "alias_rule! canonical record must be a prefix command"
    );

    for &alias in aliases {
        debug_assert_eq!(
            alias.kind,
            CommandKind::Prefix,
            "alias_rule! aliases must be prefix commands",
        );
        debug_assert_ne!(
            alias.name, canonical.name,
            "alias_rule! aliases must not include the canonical command itself",
        );
        debug_assert_eq!(
            alias.allowed_mode, canonical.allowed_mode,
            "alias_rule! aliases must share the same allowed_mode as the canonical command",
        );
        debug_assert_eq!(
            alias.argspec.source, canonical.argspec.source,
            "alias_rule! aliases must share the same argspec as the canonical command",
        );
    }
}

pub(crate) fn rename_prefix_command_alias(
    cx: &mut RuleContext<'_>,
    node_id: NodeId,
    canonical: &'static BuiltinCommandRecord,
    alias_names: &[&str],
) -> Result<RuleEffect, RuleError> {
    let args = match cx.node(node_id) {
        Node::Command { name, args, .. } if alias_names.contains(&name.as_str()) => args.clone(),
        _ => return Ok(RuleEffect::Skipped),
    };

    cx.ast.replace_node(
        node_id,
        Node::Command {
            name: canonical.name.into(),
            args,
            known: true,
        },
    );
    Ok(RuleEffect::Applied)
}

pub(crate) fn debug_assert_character_alias_compatible(
    canonical: &'static BuiltinCharacterRecord,
    aliases: &[&'static BuiltinCharacterRecord],
) {
    debug_assert!(
        !aliases.is_empty(),
        "alias_rule! requires at least one alias record"
    );

    for &alias in aliases {
        debug_assert_ne!(
            alias.name, canonical.name,
            "alias_rule! aliases must not include the canonical character itself",
        );
        debug_assert_eq!(
            alias.allowed_mode, canonical.allowed_mode,
            "alias_rule! aliases must share the same allowed_mode as the canonical character",
        );
    }
}

pub(crate) fn rename_character_alias(
    cx: &mut RuleContext<'_>,
    rule_key: RuleKey,
    node_id: NodeId,
    canonical: &'static BuiltinCharacterRecord,
    alias_names: &[&str],
) -> Result<RuleEffect, RuleError> {
    let (subject, args) = match cx.node(node_id) {
        Node::Command { name, args, .. } if alias_names.contains(&name.as_str()) => {
            (format!("\\{name}"), args)
        }
        _ => return Ok(RuleEffect::Skipped),
    };
    cx.for_rule(rule_key).expect_no_args(args, &subject)?;

    cx.ast
        .replace_node(node_id, bare_command_node(canonical.name));
    Ok(RuleEffect::Applied)
}

pub(crate) fn debug_assert_environment_alias_compatible(
    canonical: &'static BuiltinEnvironmentRecord,
    aliases: &[&'static BuiltinEnvironmentRecord],
) {
    debug_assert!(
        !aliases.is_empty(),
        "alias_rule! requires at least one alias record"
    );

    for &alias in aliases {
        debug_assert_ne!(
            alias.name, canonical.name,
            "alias_rule! aliases must not include the canonical environment itself",
        );
        debug_assert_eq!(
            alias.allowed_mode, canonical.allowed_mode,
            "alias_rule! aliases must share the same allowed_mode as the canonical environment",
        );
        debug_assert_eq!(
            alias.body_mode, canonical.body_mode,
            "alias_rule! aliases must share the same body_mode as the canonical environment",
        );
        debug_assert_eq!(
            alias.argspec.source, canonical.argspec.source,
            "alias_rule! aliases must share the same argspec as the canonical environment",
        );
    }
}

pub(crate) fn rename_environment_alias(
    cx: &mut RuleContext<'_>,
    rule_key: RuleKey,
    node_id: NodeId,
    canonical: &'static BuiltinEnvironmentRecord,
    alias_names: &[&str],
) -> Result<RuleEffect, RuleError> {
    let (subject, args, body) = match cx.node(node_id) {
        Node::Environment {
            name, args, body, ..
        } if alias_names.contains(&name.as_str()) => (format!(r"\begin{{{name}}}"), args, *body),
        _ => return Ok(RuleEffect::Skipped),
    };
    cx.for_rule(rule_key)
        .expect_arg_len(args, canonical.argspec.args.len(), &subject)?;
    let args = args.clone();

    cx.ast.replace_node(
        node_id,
        Node::Environment {
            name: canonical.name.into(),
            args,
            known: true,
            body,
        },
    );
    Ok(RuleEffect::Applied)
}

#[cfg(test)]
mod tests {
    use texform_knowledge::argspec;
    use texform_knowledge::specs::{
        AllowedMode, BuiltinCharacterAttributes, BuiltinCharacterRecord, BuiltinCommandRecord,
        BuiltinEnvironmentRecord, CommandKind, ContentMode,
    };

    use super::*;

    static CANONICAL: BuiltinCommandRecord = BuiltinCommandRecord {
        name: "canonical",
        kind: CommandKind::Prefix,
        allowed_mode: AllowedMode::Math,
        argspec: argspec!("m"),
        tags: &["presentation"],
    };

    static VALID_ALIAS: BuiltinCommandRecord = BuiltinCommandRecord {
        name: "alias",
        kind: CommandKind::Prefix,
        allowed_mode: AllowedMode::Math,
        argspec: argspec!("m"),
        tags: &[],
    };

    static SAME_AS_CANONICAL: [&BuiltinCommandRecord; 1] = [&CANONICAL];
    static VALID_ALIASES: [&BuiltinCommandRecord; 1] = [&VALID_ALIAS];
    static EMPTY_ALIASES: [&BuiltinCommandRecord; 0] = [];

    static NON_PREFIX_ALIAS: BuiltinCommandRecord = BuiltinCommandRecord {
        name: "infix-alias",
        kind: CommandKind::Infix,
        allowed_mode: AllowedMode::Math,
        argspec: argspec!("m"),
        tags: &[],
    };

    static MODE_MISMATCH_ALIAS: BuiltinCommandRecord = BuiltinCommandRecord {
        name: "mode-mismatch",
        kind: CommandKind::Prefix,
        allowed_mode: AllowedMode::Text,
        argspec: argspec!("m"),
        tags: &[],
    };

    static ARGSPEC_MISMATCH_ALIAS: BuiltinCommandRecord = BuiltinCommandRecord {
        name: "argspec-mismatch",
        kind: CommandKind::Prefix,
        allowed_mode: AllowedMode::Math,
        argspec: argspec!("m m"),
        tags: &[],
    };

    static CANONICAL_CHAR: BuiltinCharacterRecord = BuiltinCharacterRecord {
        name: "canonical-char",
        allowed_mode: AllowedMode::Math,
        unicode_value: "2264",
        attributes: BuiltinCharacterAttributes {
            mathvariant: None,
            tex_class: None,
            stretchy: None,
            move_sup_sub: None,
            large_op: None,
        },
    };

    static VALID_CHAR_ALIAS: BuiltinCharacterRecord = BuiltinCharacterRecord {
        name: "alias-char",
        allowed_mode: AllowedMode::Math,
        unicode_value: "2264",
        attributes: CANONICAL_CHAR.attributes,
    };

    static MODE_MISMATCH_CHAR_ALIAS: BuiltinCharacterRecord = BuiltinCharacterRecord {
        name: "text-char",
        allowed_mode: AllowedMode::Text,
        unicode_value: "2264",
        attributes: CANONICAL_CHAR.attributes,
    };

    static CANONICAL_ENV: BuiltinEnvironmentRecord = BuiltinEnvironmentRecord {
        name: "canonical-env",
        allowed_mode: AllowedMode::Math,
        argspec: argspec!(""),
        body_mode: ContentMode::Math,
        tags: &[],
    };

    static VALID_ENV_ALIAS: BuiltinEnvironmentRecord = BuiltinEnvironmentRecord {
        name: "alias-env",
        allowed_mode: AllowedMode::Math,
        argspec: argspec!(""),
        body_mode: ContentMode::Math,
        tags: &[],
    };

    static MODE_MISMATCH_ENV_ALIAS: BuiltinEnvironmentRecord = BuiltinEnvironmentRecord {
        name: "text-env",
        allowed_mode: AllowedMode::Text,
        argspec: argspec!(""),
        body_mode: ContentMode::Math,
        tags: &[],
    };

    static BODY_MODE_MISMATCH_ENV_ALIAS: BuiltinEnvironmentRecord = BuiltinEnvironmentRecord {
        name: "text-body-env",
        allowed_mode: AllowedMode::Math,
        argspec: argspec!(""),
        body_mode: ContentMode::Text,
        tags: &[],
    };

    static ARGSPEC_MISMATCH_ENV_ALIAS: BuiltinEnvironmentRecord = BuiltinEnvironmentRecord {
        name: "arg-env",
        allowed_mode: AllowedMode::Math,
        argspec: argspec!("o"),
        body_mode: ContentMode::Math,
        tags: &[],
    };

    #[test]
    fn accepts_structurally_compatible_prefix_aliases() {
        debug_assert_prefix_alias_package_compatible(&CANONICAL, &VALID_ALIASES);
    }

    #[test]
    #[should_panic(expected = "at least one alias")]
    fn rejects_empty_alias_lists() {
        debug_assert_prefix_alias_package_compatible(&CANONICAL, &EMPTY_ALIASES);
    }

    #[test]
    #[should_panic(expected = "must not include the canonical")]
    fn rejects_alias_lists_that_repeat_the_canonical_name() {
        debug_assert_prefix_alias_package_compatible(&CANONICAL, &SAME_AS_CANONICAL);
    }

    #[test]
    #[should_panic(expected = "must be a prefix command")]
    fn rejects_non_prefix_canonical_records() {
        debug_assert_prefix_alias_package_compatible(&NON_PREFIX_ALIAS, &VALID_ALIASES);
    }

    #[test]
    #[should_panic(expected = "must be prefix commands")]
    fn rejects_non_prefix_alias_records() {
        debug_assert_prefix_alias_package_compatible(&CANONICAL, &[&NON_PREFIX_ALIAS]);
    }

    #[test]
    #[should_panic(expected = "allowed_mode")]
    fn rejects_allowed_mode_mismatches() {
        debug_assert_prefix_alias_package_compatible(&CANONICAL, &[&MODE_MISMATCH_ALIAS]);
    }

    #[test]
    #[should_panic(expected = "argspec")]
    fn rejects_argspec_mismatches() {
        debug_assert_prefix_alias_package_compatible(&CANONICAL, &[&ARGSPEC_MISMATCH_ALIAS]);
    }

    #[test]
    fn accepts_structurally_compatible_character_aliases() {
        debug_assert_character_alias_compatible(&CANONICAL_CHAR, &[&VALID_CHAR_ALIAS]);
    }

    #[test]
    #[should_panic(expected = "at least one alias")]
    fn rejects_empty_character_alias_lists() {
        debug_assert_character_alias_compatible(&CANONICAL_CHAR, &[]);
    }

    #[test]
    #[should_panic(expected = "must not include the canonical character")]
    fn rejects_character_alias_repeating_canonical() {
        debug_assert_character_alias_compatible(&CANONICAL_CHAR, &[&CANONICAL_CHAR]);
    }

    #[test]
    #[should_panic(expected = "allowed_mode")]
    fn rejects_character_allowed_mode_mismatches() {
        debug_assert_character_alias_compatible(&CANONICAL_CHAR, &[&MODE_MISMATCH_CHAR_ALIAS]);
    }

    #[test]
    fn accepts_structurally_compatible_environment_aliases() {
        debug_assert_environment_alias_compatible(&CANONICAL_ENV, &[&VALID_ENV_ALIAS]);
    }

    #[test]
    #[should_panic(expected = "at least one alias")]
    fn rejects_empty_environment_alias_lists() {
        debug_assert_environment_alias_compatible(&CANONICAL_ENV, &[]);
    }

    #[test]
    #[should_panic(expected = "must not include the canonical environment")]
    fn rejects_environment_alias_repeating_canonical() {
        debug_assert_environment_alias_compatible(&CANONICAL_ENV, &[&CANONICAL_ENV]);
    }

    #[test]
    #[should_panic(expected = "allowed_mode")]
    fn rejects_environment_allowed_mode_mismatches() {
        debug_assert_environment_alias_compatible(&CANONICAL_ENV, &[&MODE_MISMATCH_ENV_ALIAS]);
    }

    #[test]
    #[should_panic(expected = "body_mode")]
    fn rejects_environment_body_mode_mismatches() {
        debug_assert_environment_alias_compatible(&CANONICAL_ENV, &[&BODY_MODE_MISMATCH_ENV_ALIAS]);
    }

    #[test]
    #[should_panic(expected = "argspec")]
    fn rejects_environment_argspec_mismatches() {
        debug_assert_environment_alias_compatible(&CANONICAL_ENV, &[&ARGSPEC_MISMATCH_ENV_ALIAS]);
    }
}
