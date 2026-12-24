//! Parses arbitrary UTF-8 strictly and leniently, through both the allocating
//! parser and the scratch-reusing one that `TransformEngine::normalize` uses.
//!
//! The scratch lives for the whole process, so the token buffer that
//! `lexer.rs` reuses through `unsafe` carries over from one input to the next,
//! including after failed parses. The two paths must agree on completeness and
//! on the parsed tree.
#![no_main]

use std::cell::RefCell;

use libfuzzer_sys::{Corpus, fuzz_target};
use texform_core::parse::{ParseConfig, ParseContext, ParseScratch};

const MAX_LEN: usize = 1024;

thread_local! {
    static SCRATCH: RefCell<ParseScratch> = RefCell::default();
}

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
    let ctx = ParseContext::shared();
    SCRATCH.with_borrow_mut(|scratch| {
        for config in [ParseConfig::STRICT, ParseConfig::LENIENT] {
            let document = ctx.parse(source, &config).try_into_document().ok();
            let reused = ctx.parse_ast_complete_with_scratch(source, &config, scratch);
            assert_eq!(document.is_some(), reused.is_ok(), "{config:?}: {source:?}");
            if let Some((document, _)) = document {
                assert_eq!(
                    document.to_syntax(),
                    scratch.ast.to_syntax_root(),
                    "{config:?}: {source:?}"
                );
            }
        }
    });
    Corpus::Keep
});
