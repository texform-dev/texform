//! Immutable knowledge construction and the internal parser integration.
//!
//! [`KnowledgeBase`] shares a stable package-backed view across documents
//! and parser calls.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

pub use texform_argspec::ArgSpecParseError;
pub use texform_interface::syntax_node::ContentMode;
use texform_knowledge::builtin::PackageName;
pub use texform_knowledge::specs::{
    ActiveCharacterRecord, ActiveCommandRecord, ActiveDelimiterRecord, ActiveEnvironmentRecord,
    AllowedMode, CommandKind,
};

use crate::knowledge::Catalog;
pub use crate::knowledge::PackageLoadError;
use crate::knowledge::default_package_names;

use super::result::ParseResult;
use crate::parse::ParseConfig;

/// A runtime-injectable definition that augments the knowledge base.
///
/// Context items let callers add temporary commands, environments, or
/// delimiter controls without modifying the underlying package specs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextItem {
    /// A command definition (prefix, infix, or declarative)
    Command(CommandItem),
    /// An environment definition
    Environment(EnvironmentItem),
    /// A delimiter control sequence (e.g. `langle`, `rangle`)
    DelimiterControl(DelimiterControlItem),
}

impl ContextItem {
    /// Return the name of the underlying item (command name, env name, etc.)
    pub fn name(&self) -> &str {
        match self {
            ContextItem::Command(item) => item.name.as_str(),
            ContextItem::Environment(item) => item.name.as_str(),
            ContextItem::DelimiterControl(item) => item.name.as_str(),
        }
    }
}

/// Runtime command definition to be injected into a [`KnowledgeBase`].
///
/// The `spec` field uses the xparse-style argument specification string
/// (e.g. `"m m"` for two mandatory args, `"s o m"` for star + optional + mandatory).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandItem {
    /// Command name without leading backslash
    pub name: String,
    /// Prefix, infix, or declarative
    pub kind: CommandKind,
    /// Which content modes this command may appear in
    pub allowed_mode: AllowedMode,
    /// xparse-style argument specification string
    pub spec: String,
    /// Descriptive metadata; neither the parser nor the transform reads it
    pub tags: Vec<String>,
}

impl CommandItem {
    /// Create a command item with no tags.
    pub fn new(
        name: impl Into<String>,
        kind: CommandKind,
        allowed_mode: AllowedMode,
        spec: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            kind,
            allowed_mode,
            spec: spec.into(),
            tags: Vec::new(),
        }
    }

    /// Builder method to attach metadata tags.
    pub fn with_tags<I, T>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.tags = tags.into_iter().map(Into::into).collect();
        self
    }
}

/// Runtime environment definition to be injected into a [`KnowledgeBase`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentItem {
    /// Environment name (e.g. `"matrix"`, `"align"`)
    pub name: String,
    /// Which content modes this environment may appear in
    pub allowed_mode: AllowedMode,
    /// Content mode used to parse the environment body
    pub body_mode: ContentMode,
    /// xparse-style argument specification string
    pub spec: String,
    /// Descriptive metadata; neither the parser nor the transform reads it
    pub tags: Vec<String>,
}

impl EnvironmentItem {
    /// Create an environment item with no tags.
    pub fn new(
        name: impl Into<String>,
        allowed_mode: AllowedMode,
        body_mode: ContentMode,
        spec: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            allowed_mode,
            body_mode,
            spec: spec.into(),
            tags: Vec::new(),
        }
    }

    /// Builder method to attach metadata tags.
    pub fn with_tags<I, T>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.tags = tags.into_iter().map(Into::into).collect();
        self
    }
}

/// Runtime delimiter control sequence to be registered in the knowledge base.
///
/// Delimiter controls are names (without backslash) that may appear after
/// `\left` / `\right` or in delimiter-typed argument slots (e.g. `langle`,
/// `rangle`, `|`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelimiterControlItem {
    /// Delimiter name without leading backslash
    pub name: String,
}

impl DelimiterControlItem {
    /// Create a delimiter control item.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl From<CommandItem> for ContextItem {
    fn from(item: CommandItem) -> Self {
        ContextItem::Command(item)
    }
}

impl From<EnvironmentItem> for ContextItem {
    fn from(item: EnvironmentItem) -> Self {
        ContextItem::Environment(item)
    }
}

impl From<DelimiterControlItem> for ContextItem {
    fn from(item: DelimiterControlItem) -> Self {
        ContextItem::DelimiterControl(item)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MutationSummary {
    pub touched_commands: HashSet<String>,
    pub touched_environments: HashSet<String>,
}

enum BuilderOp {
    Insert(ContextItem),
    RemoveCommand(String),
    RemoveEnvironment(String),
    RemoveDelimiterControl(String),
}

fn record_insert(summary: &mut MutationSummary, item: &ContextItem) {
    match item {
        ContextItem::Command(command) => {
            summary.touched_commands.insert(command.name.clone());
        }
        ContextItem::Environment(environment) => {
            summary
                .touched_environments
                .insert(environment.name.clone());
        }
        ContextItem::DelimiterControl(_) => {}
    }
}

/// Error returned by [`KnowledgeBaseBuilder::build`].
#[derive(Debug)]
#[non_exhaustive]
pub enum KnowledgeBaseBuildError {
    /// A requested package name is not a built-in package.
    PackageLoad(PackageLoadError),
    /// The parser could never match an item with this name: the lexer cannot produce it, or the parser reads it as syntax.
    InvalidName {
        /// The rejected item name.
        name: String,
    },
    /// An item's argument specification failed to parse.
    InvalidContextItem {
        /// Name of the rejected item.
        name: String,
        /// The argument-specification error.
        source: ArgSpecParseError,
    },
}

impl std::fmt::Display for KnowledgeBaseBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PackageLoad(error) => error.fmt(f),
            Self::InvalidName { name } => write!(f, "invalid context item name '{name}'"),
            Self::InvalidContextItem { name, source } => {
                write!(f, "invalid context item '{name}': {source}")
            }
        }
    }
}

impl std::error::Error for KnowledgeBaseBuildError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PackageLoad(error) => Some(error),
            Self::InvalidName { .. } => None,
            Self::InvalidContextItem { source, .. } => Some(source),
        }
    }
}

/// Builder for an immutable [`KnowledgeBase`].
///
/// Operations apply in call order on top of the selected packages, so a later
/// `remove_*` hides an earlier [`item`](Self::item) with the same name.
#[derive(Default)]
pub struct KnowledgeBaseBuilder {
    packages: Option<Vec<String>>,
    ops: Vec<BuilderOp>,
}

impl KnowledgeBaseBuilder {
    #[doc(hidden)]
    pub fn empty() -> Self {
        Self::default().packages(&[])
    }

    /// Load exactly these built-in packages instead of the defaults.
    ///
    /// Order sets precedence: if `base` is included it is always imported
    /// first, and all other packages follow in the given order (deduplicated
    /// by first occurrence), with later incompatible definitions overriding
    /// earlier ones just like LaTeX `\usepackage`. To match MathJax when
    /// loading both `physics` and `braket`, place `braket` after `physics`.
    /// When loading both `ams` and `mathtools`, place `mathtools` after `ams`.
    /// An empty slice loads no built-in knowledge.
    pub fn packages(mut self, packages: &[&str]) -> Self {
        self.packages = Some(packages.iter().map(|name| (*name).to_string()).collect());
        self
    }

    /// Add a runtime command, environment, or delimiter control.
    pub fn item(mut self, item: impl Into<ContextItem>) -> Self {
        self.ops.push(BuilderOp::Insert(item.into()));
        self
    }

    /// Remove a command by name in both content modes.
    pub fn remove_command(mut self, name: impl Into<String>) -> Self {
        self.ops.push(BuilderOp::RemoveCommand(name.into()));
        self
    }

    /// Remove an environment by name in both content modes.
    pub fn remove_environment(mut self, name: impl Into<String>) -> Self {
        self.ops.push(BuilderOp::RemoveEnvironment(name.into()));
        self
    }

    /// Remove a delimiter control by name.
    pub fn remove_delimiter_control(mut self, name: impl Into<String>) -> Self {
        self.ops
            .push(BuilderOp::RemoveDelimiterControl(name.into()));
        self
    }

    /// Build a new knowledge-base instance with its own identity.
    ///
    /// # Errors
    ///
    /// Returns [`KnowledgeBaseBuildError`] for an unknown package, an invalid
    /// argument specification, or an item name the parser would never look up:
    /// one the lexer cannot produce, a command named `end`, or a command named
    /// `left`, `right`, or `begin` that is allowed in math mode.
    pub fn build(self) -> Result<KnowledgeBase, KnowledgeBaseBuildError> {
        let names = self
            .packages
            .as_ref()
            .map(|names| names.iter().map(String::as_str).collect::<Vec<_>>())
            .unwrap_or_else(|| default_package_names().to_vec());
        let enabled_packages = resolved_enabled_package_names(&names)?;
        let mut math_catalog = Catalog::try_build_from_packages_for_mode(&names, ContentMode::Math)
            .map_err(KnowledgeBaseBuildError::PackageLoad)?;
        let mut text_catalog = Catalog::try_build_from_packages_for_mode(&names, ContentMode::Text)
            .map_err(KnowledgeBaseBuildError::PackageLoad)?;

        let mut mutation_summary = MutationSummary::default();

        for op in self.ops {
            match op {
                BuilderOp::Insert(item) => {
                    let valid_name = match &item {
                        ContextItem::Command(command) => {
                            // The parser consumes these names as syntax before
                            // it consults the catalog of the given mode.
                            let reserved = match command.name.as_str() {
                                "end" => true,
                                "left" | "right" | "begin" => {
                                    command.allowed_mode.allows(ContentMode::Math)
                                }
                                _ => false,
                            };
                            !reserved
                                && crate::document::conformance::valid_command_name(item.name())
                        }
                        ContextItem::DelimiterControl(_) => {
                            crate::document::conformance::valid_control_name(item.name())
                        }
                        ContextItem::Environment(_) => {
                            crate::document::conformance::valid_environment_name(item.name())
                        }
                    };
                    if !valid_name {
                        return Err(KnowledgeBaseBuildError::InvalidName {
                            name: item.name().to_string(),
                        });
                    }
                    record_insert(&mut mutation_summary, &item);
                    insert_item_into_lane(&mut math_catalog, &item, ContentMode::Math).map_err(
                        |source| KnowledgeBaseBuildError::InvalidContextItem {
                            name: item.name().to_string(),
                            source,
                        },
                    )?;
                    insert_item_into_lane(&mut text_catalog, &item, ContentMode::Text).map_err(
                        |source| KnowledgeBaseBuildError::InvalidContextItem {
                            name: item.name().to_string(),
                            source,
                        },
                    )?;
                }
                BuilderOp::RemoveCommand(name) => {
                    mutation_summary.touched_commands.insert(name.clone());
                    math_catalog.remove_command_by_name(name.as_str());
                    text_catalog.remove_command_by_name(name.as_str());
                }
                BuilderOp::RemoveEnvironment(name) => {
                    mutation_summary.touched_environments.insert(name.clone());
                    math_catalog.remove_environment_by_name(name.as_str());
                    text_catalog.remove_environment_by_name(name.as_str());
                }
                BuilderOp::RemoveDelimiterControl(name) => {
                    let item = DelimiterControlItem::new(name);
                    math_catalog.remove_item(item.clone());
                    text_catalog.remove_item(item);
                }
            }
        }

        Ok(ParseContext::from_parts(
            math_catalog,
            text_catalog,
            mutation_summary,
            enabled_packages,
        ))
    }
}

fn resolved_enabled_package_names(
    requested: &[&str],
) -> Result<Vec<PackageName>, KnowledgeBaseBuildError> {
    let mut packages = Vec::new();
    for requested_name in crate::knowledge::package_import_order(requested) {
        let package = PackageName::from_str(requested_name).ok_or_else(|| {
            KnowledgeBaseBuildError::PackageLoad(PackageLoadError::UnknownPackage {
                name: requested_name.to_string(),
            })
        })?;
        packages.push(package);
    }

    Ok(packages)
}

fn insert_item_into_lane(
    kb: &mut Catalog,
    item: &ContextItem,
    mode: ContentMode,
) -> Result<(), ArgSpecParseError> {
    match item {
        ContextItem::Command(command) => {
            if command.allowed_mode.allows(mode) {
                kb.insert_item(command.clone())?;
            }
            Ok(())
        }
        ContextItem::Environment(environment) => {
            if environment.allowed_mode.allows(mode) {
                kb.insert_item(environment.clone())?;
            }
            Ok(())
        }
        ContextItem::DelimiterControl(item) => kb.insert_item(item.clone()),
    }
}

/// Immutable command, environment, character, and delimiter knowledge.
///
/// A knowledge base holds one catalog per content mode and never changes after
/// [`KnowledgeBaseBuilder::build`]. Cloning is cheap and preserves identity:
/// two handles are the same knowledge base only when [`ptr_eq`](Self::ptr_eq)
/// holds, even if independently built instances have identical contents.
/// [`Default`] returns a process-wide shared instance with the default packages.
#[derive(Clone, Debug)]
pub struct KnowledgeBase(Arc<KnowledgeBaseInner>);

#[derive(Debug)]
struct KnowledgeBaseInner {
    math_catalog: Catalog,
    text_catalog: Catalog,
    mutation_summary: MutationSummary,
    enabled_packages: Vec<PackageName>,
}

// Internal aliases of the `KnowledgeBase*` types, kept for parser and transform internals.
#[doc(hidden)]
pub type ParseContext = KnowledgeBase;
#[doc(hidden)]
pub type ParseContextBuilder = KnowledgeBaseBuilder;
#[doc(hidden)]
pub type ParseContextBuildError = KnowledgeBaseBuildError;

impl Default for KnowledgeBase {
    fn default() -> Self {
        Self::shared().clone()
    }
}

impl KnowledgeBase {
    /// Start building a knowledge base from the default packages.
    pub fn builder() -> KnowledgeBaseBuilder {
        KnowledgeBaseBuilder::default()
    }

    fn from_parts(
        math_catalog: Catalog,
        text_catalog: Catalog,
        mutation_summary: MutationSummary,
        enabled_packages: Vec<PackageName>,
    ) -> Self {
        Self(Arc::new(KnowledgeBaseInner {
            math_catalog,
            text_catalog,
            mutation_summary,
            enabled_packages,
        }))
    }

    /// Whether both handles share the same immutable knowledge instance.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Process-local identity for host-language identity hashing.
    #[doc(hidden)]
    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    /// Loaded packages in effective import order (`base` first when present,
    /// followed by the remaining packages in request order).
    pub fn packages(&self) -> Vec<&'static str> {
        self.0
            .enabled_packages
            .iter()
            .map(|package| package.as_str())
            .collect()
    }

    /// Active commands in `mode`, sorted by name.
    pub fn commands(&self, mode: ContentMode) -> Vec<&ActiveCommandRecord> {
        self.catalog(mode).commands()
    }

    /// Environments in `mode`, sorted by name.
    pub fn environments(&self, mode: ContentMode) -> Vec<&ActiveEnvironmentRecord> {
        self.catalog(mode).environments()
    }

    /// Characters in `mode`, sorted by name.
    pub fn characters(&self, mode: ContentMode) -> Vec<&ActiveCharacterRecord> {
        self.catalog(mode).characters()
    }

    /// Delimiters of both modes, deduplicated and sorted by name and control-sequence flag.
    pub fn delimiters(&self) -> Vec<&ActiveDelimiterRecord> {
        let mut records = self.0.math_catalog.delimiters();
        records.extend(self.0.text_catalog.delimiters());
        records.sort_by_key(|record| (record.name, record.is_control_sequence));
        records.dedup_by_key(|record| (record.name, record.is_control_sequence));
        records
    }

    #[doc(hidden)]
    pub fn mutation_summary(&self) -> &MutationSummary {
        &self.0.mutation_summary
    }

    #[doc(hidden)]
    pub fn enabled_packages(&self) -> &[PackageName] {
        self.0.enabled_packages.as_slice()
    }

    /// Build an empty context with no package specs loaded.
    #[doc(hidden)]
    pub fn empty() -> Self {
        KnowledgeBaseBuilder::empty()
            .build()
            .expect("empty parse context should build")
    }

    /// Panicking variant of [`try_from_packages`](Self::try_from_packages) for tests.
    #[doc(hidden)]
    pub fn from_packages(packages: &[&str]) -> Self {
        Self::try_from_packages(packages).expect("package knowledge base should build")
    }

    /// Build knowledge from explicit packages, returning unknown-package errors.
    #[doc(hidden)]
    pub fn try_from_packages(packages: &[&str]) -> Result<Self, PackageLoadError> {
        KnowledgeBaseBuilder::empty()
            .packages(packages)
            .build()
            .map_err(|error| match error {
                KnowledgeBaseBuildError::PackageLoad(error) => error,
                _ => unreachable!("package-only builds have no items"),
            })
    }

    /// Borrow the lazily-initialized default-package knowledge base.
    #[doc(hidden)]
    pub fn shared() -> &'static ParseContext {
        shared_parser()
    }

    /// Whether `name` is a registered delimiter control sequence in either mode.
    pub fn is_delimiter_control(&self, name: &str) -> bool {
        self.0.math_catalog.is_delimiter_control(name)
            || self.0.text_catalog.is_delimiter_control(name)
    }

    #[doc(hidden)]
    pub fn lookup_delimiter_control(&self, name: &str) -> Option<&'static str> {
        self.0
            .math_catalog
            .lookup_delimiter_control(name)
            .or_else(|| self.0.text_catalog.lookup_delimiter_control(name))
    }

    #[doc(hidden)]
    pub fn lookup_delimiter(
        &self,
        name: &str,
        is_control_sequence: bool,
        mode: ContentMode,
    ) -> Option<&ActiveDelimiterRecord> {
        self.catalog(mode)
            .lookup_delimiter(name, is_control_sequence)
    }

    /// Parse a LaTeX formula; the facade `Parser` is the public entry point.
    #[doc(hidden)]
    pub fn parse(&self, src: &str, config: &ParseConfig) -> ParseResult {
        super::parse_with_context_mode(self, src, config, ContentMode::Math)
    }

    /// Parse a LaTeX formula directly into `scratch.ast`, reusing its buffers.
    #[doc(hidden)]
    pub fn parse_ast_complete_with_scratch(
        &self,
        src: &str,
        config: &ParseConfig,
        scratch: &mut super::ParseScratch,
    ) -> Result<(), super::result::ParseError> {
        super::parse_ast_complete_with_scratch(self, src, config, ContentMode::Math, scratch)
    }

    /// Parse a LaTeX formula directly into `scratch.ast`, returning `true` only
    /// when parsing succeeds with zero diagnostics and no error nodes.
    #[doc(hidden)]
    pub fn parse_ast_clean_with_scratch(
        &self,
        src: &str,
        config: &ParseConfig,
        scratch: &mut super::ParseScratch,
    ) -> bool {
        super::parse_ast_clean_with_scratch(self, src, config, ContentMode::Math, scratch)
    }

    #[doc(hidden)]
    pub fn catalog(&self, mode: ContentMode) -> &Catalog {
        match mode {
            ContentMode::Math => &self.0.math_catalog,
            ContentMode::Text => &self.0.text_catalog,
        }
    }

    #[doc(hidden)]
    pub fn math_catalog(&self) -> &Catalog {
        &self.0.math_catalog
    }

    #[doc(hidden)]
    pub fn text_catalog(&self) -> &Catalog {
        &self.0.text_catalog
    }

    /// Look up the active command for `name` in `mode`.
    ///
    /// The active entry may be an explicit command or a zero-argument view of
    /// a character. Returns `None` if the name is unknown or was removed.
    pub fn lookup_command(&self, name: &str, mode: ContentMode) -> Option<&ActiveCommandRecord> {
        self.catalog(mode).lookup_command(name)
    }

    /// Look up only an explicit (non-character-derived) command for `name` in `mode`.
    pub fn lookup_explicit_command(
        &self,
        name: &str,
        mode: ContentMode,
    ) -> Option<&ActiveCommandRecord> {
        self.catalog(mode).lookup_explicit_command(name)
    }

    /// Look up character metadata for a control-sequence name in `mode`.
    pub fn lookup_character(
        &self,
        name: &str,
        mode: ContentMode,
    ) -> Option<&ActiveCharacterRecord> {
        self.catalog(mode).lookup_character(name)
    }

    /// Look up character metadata for `name` in `mode` only when its active
    /// parser-facing command view comes from a character rather than an explicit command.
    #[doc(hidden)]
    pub fn lookup_active_character(
        &self,
        name: &str,
        mode: ContentMode,
    ) -> Option<&ActiveCharacterRecord> {
        self.catalog(mode).lookup_active_character(name)
    }

    /// Look up environment metadata by name in `mode`.
    pub fn lookup_env(&self, name: &str, mode: ContentMode) -> Option<&ActiveEnvironmentRecord> {
        self.catalog(mode).lookup_env(name)
    }

    /// Whether `name` is an active command in either mode.
    pub fn knows_command_name(&self, name: &str) -> bool {
        self.lookup_command(name, ContentMode::Math).is_some()
            || self.lookup_command(name, ContentMode::Text).is_some()
    }

    /// Whether `name` is an environment in either mode.
    pub fn knows_env_name(&self, name: &str) -> bool {
        self.lookup_env(name, ContentMode::Math).is_some()
            || self.lookup_env(name, ContentMode::Text).is_some()
    }

    /// Whether `name` is a character in either mode.
    pub fn knows_character_name(&self, name: &str) -> bool {
        self.lookup_character(name, ContentMode::Math).is_some()
            || self.lookup_character(name, ContentMode::Text).is_some()
    }
}

fn shared_parser() -> &'static ParseContext {
    static DEFAULT: OnceLock<ParseContext> = OnceLock::new();
    DEFAULT.get_or_init(|| {
        KnowledgeBase::builder()
            .build()
            .expect("default knowledge packages must build")
    })
}
