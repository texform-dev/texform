//! Runs the transformed-tree round-trip checks on every input that parses
//! completely, under each package set, profile, and output style. See
//! `texform_transform::round_trip` for the properties.
#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::{Corpus, fuzz_target};
use texform_core::parse::ParseContext;
use texform_transform::rewrite::{RewriteError, RuleError};
use texform_transform::round_trip::{self, PACKAGE_SETS, PROFILES, STYLES};
use texform_transform::{TransformContext, TransformError};

const MAX_LEN: usize = 256;

struct Lane {
    name: &'static str,
    parse_ctx: ParseContext,
    engines: Vec<TransformContext>,
}

static LANES: LazyLock<Vec<Lane>> = LazyLock::new(|| {
    PACKAGE_SETS
        .into_iter()
        .map(|(name, packages)| {
            let parse_ctx = ParseContext::from_packages(packages);
            let engines = round_trip::engines(&parse_ctx);
            Lane {
                name,
                parse_ctx,
                engines,
            }
        })
        .collect()
});

/// Knowledge bases and `to_syntax` leak names on purpose, which would stop every
/// run at the first input. Only the leak check is off; AddressSanitizer stays on.
#[unsafe(no_mangle)]
extern "C" fn __lsan_is_turned_off() -> i32 {
    1
}

fuzz_target!(|data: &[u8]| -> Corpus {
    let Ok(source) = std::str::from_utf8(data) else {
        return Corpus::Reject;
    };
    if source.len() > MAX_LEN {
        return Corpus::Reject;
    }
    for lane in LANES.iter() {
        let Some(original) = round_trip::parse(&lane.parse_ctx, source) else {
            continue;
        };
        for style in STYLES {
            if let Some(failure) = round_trip::check_parser(&lane.parse_ctx, &original, style) {
                panic!("[{} parser] {source:?}: {failure}", lane.name);
            }
        }
        for (profile, engine) in PROFILES.into_iter().zip(&lane.engines) {
            let label = round_trip::profile_name(profile);
            let mut transformed = original.clone();
            match engine.run(&mut transformed, &lane.parse_ctx) {
                Ok(()) => {}
                // A rule rejecting malformed content, such as a fourth cell in
                // an `\eqalignno` row, is a normal error rather than a bug.
                Err(TransformError::Rewrite(RewriteError::Rule {
                    kind: RuleError::InvalidNodeShape { .. },
                    ..
                })) => continue,
                Err(error) => panic!("[{} {label}] {source:?}: {error}", lane.name),
            }
            let failures = round_trip::check_transformed(&lane.parse_ctx, engine, &transformed);
            if let Some(failure) = failures.first() {
                panic!("[{} {label}] {source:?}: {failure}", lane.name);
            }
        }
    }
    Corpus::Keep
});
