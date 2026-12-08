use crate::ast::{ArgumentKind, ArgumentSlot, ArgumentValue};
use crate::rewrite::RuleError;
use crate::rewrite::rule::RuleKey;
use crate::rewrite::rule_context::RuleContext;

pub(super) fn required_dimension(
    rule: RuleKey,
    cx: &RuleContext<'_>,
    slot: &ArgumentSlot,
    subject: &str,
) -> Result<String, RuleError> {
    match slot {
        Some(arg) if arg.kind == ArgumentKind::Mandatory => match &arg.value {
            ArgumentValue::Dimension(value) => Ok(value.as_str().to_owned()),
            _ => Err(cx
                .for_rule(rule)
                .invalid_shape(format!("{subject} argument should carry a dimension"))),
        },
        _ => Err(cx
            .for_rule(rule)
            .invalid_shape(format!("{subject} should carry a mandatory dimension argument"))),
    }
}
