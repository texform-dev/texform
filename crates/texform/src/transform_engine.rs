//! Normalization entry point.
//!
//! A [`TransformEngine`] pairs a parser with a transform pipeline configured for
//! one [`Profile`]. It offers a string-to-string
//! [`normalize`](TransformEngine::normalize) path and an in-place
//! [`transform`](TransformEngine::transform) path over a live
//! [`Document`]. In-place transformation accepts complete documents sharing
//! the engine's immutable knowledge-base instance.

use texform_core::parse::ParseConfig;
use texform_transform::{BuildConfig, Profile, TransformContext};

use crate::config::{NormalizeConfig, TransformConfig};
use crate::diagnostics::{NormalizeReportResult, TransformReport};
use crate::document::Document;
use crate::error::Error;
use crate::parser::{Parser, ParserBuilder};

#[derive(Default)]
struct NormalizeScratch {
    parse: texform_core::parse::ParseScratch,
    transform: texform_transform::TransformScratch,
}

thread_local! {
    static NORMALIZE_SCRATCH: std::cell::RefCell<Option<Box<NormalizeScratch>>> =
        const { std::cell::RefCell::new(None) };
}

/// Reentrant-safe RAII lease for thread-local normalize scratch buffers.
///
/// If a nested call occurs on the same thread while the pool slot is checked
/// out, it falls back to a fresh temporary scratch instance without panicking.
struct ScratchGuard(Option<Box<NormalizeScratch>>);

impl ScratchGuard {
    #[inline]
    fn checkout() -> Self {
        let scratch = NORMALIZE_SCRATCH
            .try_with(|cell| cell.borrow_mut().take())
            .ok()
            .flatten()
            .unwrap_or_default();
        Self(Some(scratch))
    }

    #[inline]
    fn get_mut(&mut self) -> &mut NormalizeScratch {
        self.0
            .as_deref_mut()
            .expect("scratch guard holds value until drop")
    }
}

impl Drop for ScratchGuard {
    fn drop(&mut self) {
        if let Some(mut scratch) = self.0.take() {
            scratch.parse.clear_for_pool();
            scratch.transform.clear_for_pool();
            let _ = NORMALIZE_SCRATCH.try_with(|cell| {
                if let Ok(mut slot) = cell.try_borrow_mut()
                    && slot.is_none()
                {
                    *slot = Some(scratch);
                }
            });
        }
    }
}

/// Parser plus transform pipeline for one normalization profile.
///
/// Documents passed to transformation must share the engine's knowledge-base
/// instance. Independently built knowledge bases are distinct even when their
/// contents match; cloning a knowledge base preserves its identity.
pub struct TransformEngine {
    parser: Parser,
    transform: TransformContext,
}

/// Builder for [`TransformEngine`].
pub struct TransformEngineBuilder {
    parser: ParserBuilder,
    profile: Option<Profile>,
    build_config: Option<BuildConfig>,
    disabled_rules: Vec<crate::RuleKey>,
}

impl TransformEngine {
    /// Start building a transform engine.
    pub fn builder() -> TransformEngineBuilder {
        TransformEngineBuilder {
            parser: Parser::builder().default_parse_config(ParseConfig::LENIENT),
            profile: None,
            build_config: None,
            disabled_rules: Vec::new(),
        }
    }

    /// Parser owned by this engine.
    ///
    /// Parse with this parser when you intend to keep editing the live
    /// [`Document`] and then call [`transform`](Self::transform) on it.
    pub fn parser(&self) -> &Parser {
        &self.parser
    }

    /// The immutable knowledge base shared by this engine and its parser.
    pub fn knowledge_base(&self) -> &crate::KnowledgeBase {
        self.parser.knowledge_base()
    }

    /// Normalize a parsed document in place with the default transform config.
    ///
    /// A different knowledge-base instance returns [`Error::KnowledgeBaseMismatch`].
    /// A document containing parse errors returns [`Error::IncompleteTree`].
    pub fn transform(&self, document: &mut Document) -> Result<(), Error> {
        self.transform_with(document, self.transform.default_config())
    }

    /// Normalize a parsed document in place with an explicit transform config.
    ///
    /// The document must share this engine's knowledge-base instance.
    /// The call does not collect a report.
    pub fn transform_with(
        &self,
        document: &mut Document,
        config: &TransformConfig,
    ) -> Result<(), Error> {
        self.ensure_engine_document(document)?;
        self.transform.run_with(
            document.core_mut().__texform_engine_ast_mut(),
            self.parser.inner(),
            config,
        )?;
        debug_assert_conformant(document);
        Ok(())
    }

    /// Normalize a parsed document in place and return this call's diagnostic report.
    ///
    /// The config is the same [`TransformConfig`] accepted by
    /// [`transform_with`](Self::transform_with). There is no default-config
    /// overload; pass [`default_transform_config`](Self::default_transform_config)
    /// when the engine defaults should apply. Knowledge-base identity, completeness,
    /// and transform errors match [`transform`](Self::transform). A failure
    /// does not return a partial report.
    pub fn transform_with_report(
        &self,
        document: &mut Document,
        config: &TransformConfig,
    ) -> Result<TransformReport, Error> {
        self.ensure_engine_document(document)?;
        let report = self.transform.run_with_report(
            document.core_mut().__texform_engine_ast_mut(),
            self.parser.inner(),
            config,
        )?;
        debug_assert_conformant(document);
        Ok(report)
    }

    /// Unstable research entry: apply a sparse FlattenGroups guard overlay.
    ///
    /// This method is not part of the stable facade. It always collects a
    /// report, does not change engine defaults, cannot re-enable a disabled
    /// FlattenGroups phase, and still enforces knowledge-base identity,
    /// completeness, and slot/mode/contract checks.
    #[doc(hidden)]
    pub fn transform_with_flatten_groups_guards(
        &self,
        document: &mut Document,
        config: &TransformConfig,
        overlay: &texform_transform::FlattenGroupsGuardsOverlay,
    ) -> Result<TransformReport, Error> {
        self.ensure_engine_document(document)?;
        let report = self.transform.run_with_flatten_groups_guards(
            document.core_mut().__texform_engine_ast_mut(),
            self.parser.inner(),
            config,
            overlay,
        )?;
        debug_assert_conformant(document);
        Ok(report)
    }

    /// Parse, transform, and serialize a LaTeX formula.
    ///
    /// This is the string-to-string convenience path. Use
    /// [`parser`](Self::parser) plus [`transform`](Self::transform) when you
    /// need to keep editing the live [`Document`] before serialization.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] if the source does not parse into a complete
    /// tree, [`Error::Transform`] if a rule fails, or [`Error::Serialize`] if
    /// the normalized tree cannot be serialized.
    ///
    /// # Examples
    ///
    /// ```
    /// use texform::{Profile, TransformEngine};
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let engine = TransformEngine::builder().profile(Profile::Corpus).build()?;
    /// assert_eq!(engine.normalize(r"a \over b")?, r"\frac { a } { b }");
    /// # Ok(())
    /// # }
    /// ```
    pub fn normalize(&self, src: &str) -> Result<String, Error> {
        self.normalize_with(src, &self.default_normalize_config())
    }

    /// Parse, transform, and serialize a LaTeX formula with explicit configs.
    ///
    /// # Errors
    ///
    /// Same failure modes as [`normalize`](Self::normalize), but using the
    /// supplied [`NormalizeConfig`] for both parsing and
    /// transformation. The call does not collect a report.
    pub fn normalize_with(&self, src: &str, config: &NormalizeConfig) -> Result<String, Error> {
        let (normalized, ()) =
            self.normalize_with_scratch(src, config, |ast, parse_ctx, transform_scratch| {
                self.transform.run_with_scratch(
                    ast,
                    parse_ctx,
                    &config.transform,
                    transform_scratch,
                )
            })?;
        Ok(normalized)
    }

    /// Parse, transform, and serialize a formula, returning text and a diagnostic report.
    ///
    /// The config is the same [`NormalizeConfig`] accepted by
    /// [`normalize_with`](Self::normalize_with). There is no default-config
    /// overload; pass [`default_normalize_config`](Self::default_normalize_config)
    /// when the engine defaults should apply. Output text and errors match
    /// [`normalize`](Self::normalize). A failure does not return a partial report.
    pub fn normalize_with_report(
        &self,
        src: &str,
        config: &NormalizeConfig,
    ) -> Result<NormalizeReportResult, Error> {
        let (normalized, report) =
            self.normalize_with_scratch(src, config, |ast, parse_ctx, transform_scratch| {
                self.transform.run_with_report_and_scratch(
                    ast,
                    parse_ctx,
                    &config.transform,
                    transform_scratch,
                )
            })?;
        Ok(NormalizeReportResult { normalized, report })
    }

    /// Unstable research entry for string-to-string FlattenGroups guard overlays.
    ///
    /// This method is not part of the stable facade, always collects a report,
    /// and may change without notice.
    #[doc(hidden)]
    pub fn normalize_with_flatten_groups_guards(
        &self,
        src: &str,
        config: &NormalizeConfig,
        overlay: &texform_transform::FlattenGroupsGuardsOverlay,
    ) -> Result<NormalizeReportResult, Error> {
        let (normalized, report) =
            self.normalize_with_scratch(src, config, |ast, parse_ctx, transform_scratch| {
                self.transform.run_with_flatten_groups_guards_and_scratch(
                    ast,
                    parse_ctx,
                    &config.transform,
                    overlay,
                    transform_scratch,
                )
            })?;
        Ok(NormalizeReportResult { normalized, report })
    }

    fn normalize_with_scratch<T>(
        &self,
        src: &str,
        config: &NormalizeConfig,
        run: impl FnOnce(
            &mut texform_core::ast::Ast,
            &texform_core::parse::KnowledgeBase,
            &mut texform_transform::TransformScratch,
        ) -> Result<T, texform_transform::TransformError>,
    ) -> Result<(String, T), Error> {
        let mut guard = ScratchGuard::checkout();
        let scratch = guard.get_mut();
        let parse_ctx = self.parser.inner();
        self.parse_ast_complete_with_scratch(src, config, &mut scratch.parse)?;
        #[cfg(debug_assertions)]
        {
            scratch.parse.ast.assert_invariants();
            debug_assert_ast_conformant(&scratch.parse.ast, parse_ctx, "parse output");
        }
        let extra = run(&mut scratch.parse.ast, parse_ctx, &mut scratch.transform)?;
        #[cfg(debug_assertions)]
        {
            scratch.parse.ast.assert_invariants();
            debug_assert_ast_conformant(&scratch.parse.ast, parse_ctx, "transform output");
        }
        // `Document::to_latex` delegates directly to `serialize(&self.ast)`.
        let normalized = texform_core::serialize::serialize(&scratch.parse.ast);
        Ok((normalized, extra))
    }

    fn parse_ast_complete_with_scratch(
        &self,
        src: &str,
        config: &NormalizeConfig,
        scratch: &mut texform_core::parse::ParseScratch,
    ) -> Result<(), Error> {
        self.parser
            .inner()
            .parse_ast_complete_with_scratch(src, &config.parse, scratch)
            .map_err(|err| {
                Error::Parse(crate::parse_result::ParseError {
                    document: err.document.map(|doc| Box::new(Document::from_core(*doc))),
                    diagnostics: err.diagnostics,
                })
            })
    }

    fn ensure_engine_document(&self, document: &Document) -> Result<(), Error> {
        if !document.knowledge_base().ptr_eq(self.knowledge_base()) {
            return Err(Error::KnowledgeBaseMismatch);
        }
        if document.has_errors() {
            return Err(Error::IncompleteTree);
        }
        Ok(())
    }

    /// Default transform configuration used by [`transform`](Self::transform).
    pub fn default_transform_config(&self) -> &TransformConfig {
        self.transform.default_config()
    }

    /// Combined parse and transform defaults used by [`normalize`](Self::normalize).
    ///
    /// Parse defaults come from this engine's parser; transform defaults come
    /// from the selected profile. Language bindings should take the normalize
    /// baseline from this method rather than reassembling the two halves.
    pub fn default_normalize_config(&self) -> NormalizeConfig {
        NormalizeConfig {
            parse: self.parser.default_parse_config().clone(),
            transform: *self.transform.default_config(),
        }
    }
}

impl TransformEngineBuilder {
    /// Share an existing immutable knowledge-base instance with the engine.
    pub fn knowledge_base(mut self, knowledge_base: crate::KnowledgeBase) -> Self {
        self.parser = self.parser.knowledge_base(knowledge_base);
        self
    }

    /// Set the default [`ParseConfig`] for the engine's parser.
    ///
    /// The engine defaults to [`ParseConfig::LENIENT`].
    pub fn default_parse_config(mut self, config: ParseConfig) -> Self {
        self.parser = self.parser.default_parse_config(config);
        self
    }

    /// Select the normalization [`Profile`].
    ///
    /// A profile is required: [`build`](Self::build) fails with
    /// [`Error::MissingProfile`] if none is set. Setting a profile also resets
    /// the build configuration to that profile's defaults.
    pub fn profile(mut self, profile: Profile) -> Self {
        self.profile = Some(profile);
        self.build_config = Some(BuildConfig::profile(profile));
        self
    }

    /// Disable a specific transform rule by [`RuleKey`](crate::RuleKey).
    ///
    /// Disabled rules accumulate across calls.
    pub fn disable_rule(mut self, key: crate::RuleKey) -> Self {
        self.disabled_rules.push(key);
        self
    }

    /// Disable a specific transform rule by its stable string name.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownRule`] if no rule carries the given name.
    pub fn disable_rule_by_name(self, name: impl AsRef<str>) -> Result<Self, Error> {
        let name = name.as_ref();
        let key =
            crate::rule_key_from_name(name).ok_or_else(|| Error::UnknownRule(name.to_owned()))?;
        Ok(self.disable_rule(key))
    }

    /// Build the [`TransformEngine`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::MissingProfile`] if no profile was selected,
    /// or [`Error::TransformBuild`] if the transform plan cannot be built.
    pub fn build(self) -> Result<TransformEngine, Error> {
        let mut build_config = self
            .build_config
            .or_else(|| self.profile.map(BuildConfig::profile))
            .ok_or(Error::MissingProfile)?;
        for key in self.disabled_rules {
            build_config = build_config.disable_rule(key);
        }
        let parser = self.parser.build();
        let transform = TransformContext::from_build_config(build_config, parser.inner())?;
        Ok(TransformEngine { parser, transform })
    }
}

fn debug_assert_conformant(document: &Document) {
    debug_assert!(
        document.__validate_conformance().is_ok(),
        "transform output violates document conformance"
    );
}

#[cfg(debug_assertions)]
fn debug_assert_ast_conformant(
    ast: &texform_core::ast::Ast,
    kb: &texform_core::parse::KnowledgeBase,
    stage: &str,
) {
    if let Err(error) = texform_core::document::__validate_ast_conformance(ast, kb) {
        panic!("{stage} violates document conformance: {error}");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn normalize_scratch_reuses_pool_across_errors_and_reentrant_calls() {
        let engine = TransformEngine::builder()
            .profile(Profile::Corpus)
            .build()
            .expect("corpus engine should build");
        let strict = NormalizeConfig {
            parse: ParseConfig::STRICT,
            transform: *engine.default_transform_config(),
        };

        assert_eq!(
            engine.normalize(r"a \over b").unwrap(),
            r"\frac { a } { b }"
        );

        // Trigger a parse error (partial recovery) and verify the next call reuses a clean scratch.
        assert!(matches!(
            engine.normalize_with(r"\unknownCmd + { a", &strict),
            Err(Error::Parse(_))
        ));
        assert_eq!(
            engine.normalize_with(r"x^2 + y_1", &strict).unwrap(),
            "x ^ { 2 } + y _ { 1 }"
        );

        // Trigger an unrecoverable parse error, then run with report.
        assert!(matches!(
            engine.normalize_with(r"\begin{matrix} x", &strict),
            Err(Error::Parse(_))
        ));
        let reported = engine
            .normalize_with_report(r"{ a \over b }", &strict)
            .unwrap();
        assert_eq!(reported.normalized, r"\frac { a } { b }");

        // Hold the thread-local lease to exercise reentrant fallback without panicking.
        {
            let _held = ScratchGuard::checkout();
            assert_eq!(engine.normalize(r"{ x } ^ { 2 }").unwrap(), "x ^ { 2 }");
            assert!(matches!(
                engine.normalize_with(r"\unknownCmd", &strict),
                Err(Error::Parse(_))
            ));
        }

        // Subsequent call after dropping the held lease still succeeds.
        assert_eq!(
            engine.normalize(r"a \over b").unwrap(),
            r"\frac { a } { b }"
        );
    }

    #[test]
    fn normalize_scratch_is_isolated_across_threads() {
        let engine = Arc::new(
            TransformEngine::builder()
                .profile(Profile::Corpus)
                .build()
                .expect("corpus engine should build"),
        );
        let strict = NormalizeConfig {
            parse: ParseConfig::STRICT,
            transform: *engine.default_transform_config(),
        };

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let engine = Arc::clone(&engine);
                let strict = strict.clone();
                std::thread::spawn(move || {
                    for _ in 0..8 {
                        assert_eq!(
                            engine.normalize(r"a \over b").unwrap(),
                            r"\frac { a } { b }"
                        );
                        assert!(matches!(
                            engine.normalize_with(r"\unknownCmd", &strict),
                            Err(Error::Parse(_))
                        ));
                        let result = engine
                            .normalize_with_report(r"\mathbf{x}^2", &strict)
                            .unwrap();
                        assert_eq!(result.normalized, r"\mathbf { x } ^ { 2 }");
                    }
                })
            })
            .collect();

        for handle in handles {
            handle.join().expect("worker thread should not panic");
        }
    }
}
