//! `texform info`: knowledge-base entry for a command, character, or
//! environment, and reverse lookup of a Unicode character.

use serde::Serialize;
use texform::bindings::{
    CharacterInfoDto, CommandInfoDto, DelimiterInfoDto, EnvInfoDto, character_info_to_dto,
    command_info_to_dto, delimiter_info_to_dto, env_info_to_dto,
};
use texform::{ContentMode, KnowledgeBase};

use super::argspec::describe_slots;
use crate::output::{FAILURE, SUCCESS, eprint_line, json_line, print_line, usage_error};
use crate::packages;

#[derive(clap::Args)]
pub struct Args {
    /// Control sequence such as `\frac` or `\alpha`, one non-ASCII character such as `α`, or an environment name with `--env`
    #[arg(value_name = "NAME")]
    name: String,

    /// Look up an environment instead of a control sequence
    #[arg(long)]
    env: bool,

    /// Content mode to look the name up in
    #[arg(long, value_enum, default_value = "math")]
    mode: Mode,

    /// Print the records as one JSON object (`null` when none is found)
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Mode {
    Math,
    Text,
}

impl From<Mode> for ContentMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Math => ContentMode::Math,
            Mode::Text => ContentMode::Text,
        }
    }
}

/// Knowledge-base records found for a name, as the bindings' info DTOs.
///
/// Character commands such as `\alpha` have a character record and also
/// parse as commands without arguments, and a few names such as `\div` are
/// an ordinary command in one package and a character in another, so a
/// control sequence reports both records.
#[derive(Serialize)]
struct Entries {
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<CommandInfoDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    character: Option<CharacterInfoDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment: Option<EnvInfoDto>,
}

/// Every record whose Unicode value is the queried character.
#[derive(Serialize)]
struct UnicodeEntries {
    characters: Vec<CharacterInfoDto>,
    delimiters: Vec<DelimiterInfoDto>,
}

impl UnicodeEntries {
    fn lookup(knowledge_base: &KnowledgeBase, value: &str, mode: ContentMode) -> Self {
        Self {
            characters: knowledge_base
                .characters(mode)
                .into_iter()
                .filter(|record| record.unicode_value == value)
                .map(character_info_to_dto)
                .collect(),
            delimiters: knowledge_base
                .delimiters()
                .into_iter()
                .filter(|record| record.unicode_value == value && record.allowed_mode.allows(mode))
                .map(delimiter_info_to_dto)
                .collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.characters.is_empty() && self.delimiters.is_empty()
    }
}

impl Entries {
    fn is_empty(&self) -> bool {
        self.command.is_none() && self.character.is_none() && self.environment.is_none()
    }
}

pub fn run(args: Args, packages: &[String]) -> u8 {
    let parser = match packages::parser(packages) {
        Ok(parser) => parser,
        Err(error) => return usage_error(error),
    };
    let mode = ContentMode::from(args.mode);
    if !args.env && is_unicode_character(&args.name) {
        let entries = UnicodeEntries::lookup(parser.knowledge_base(), &args.name, mode);
        let found = !entries.is_empty();
        return report(&args, found.then_some(&entries), describe_unicode, || {
            format!(
                "no character or delimiter with Unicode value `{}`",
                args.name
            )
        });
    }
    let entries = if args.env {
        Entries {
            command: None,
            character: None,
            environment: parser
                .knowledge_base()
                .lookup_env(&args.name, mode)
                .map(env_info_to_dto),
        }
    } else if let Some(name) = args.name.strip_prefix('\\') {
        Entries {
            command: parser
                .knowledge_base()
                .lookup_command(name, mode)
                .map(command_info_to_dto),
            character: parser
                .knowledge_base()
                .lookup_character(name, mode)
                .map(character_info_to_dto),
            environment: None,
        }
    } else {
        return usage_error(format_args!(
            "`{}` is not a control sequence or a single non-ASCII character; write a control sequence with a backslash, such as `\\frac`, or use `--env` for an environment",
            args.name
        ));
    };
    let found = !entries.is_empty();
    report(&args, found.then_some(&entries), describe, || {
        let what = if args.env {
            "environment"
        } else {
            "command or character"
        };
        format!("no {what} `{}`", args.name)
    })
}

/// Unicode values in the knowledge base are literal text. ASCII input is left
/// to the control-sequence lookup, so a missing backslash stays an error.
fn is_unicode_character(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| !c.is_ascii()) && chars.next().is_none()
}

/// Print the records, or report on stderr that nothing was found.
fn report<T: Serialize>(
    args: &Args,
    entries: Option<&T>,
    describe: impl FnOnce(&T) -> String,
    missing: impl FnOnce() -> String,
) -> u8 {
    let text = match entries {
        _ if args.json => json_line(&entries),
        Some(entries) => describe(entries),
        None => {
            let mode = match args.mode {
                Mode::Math => "math",
                Mode::Text => "text",
            };
            eprint_line(format_args!("error: {} in {mode} mode", missing()));
            return FAILURE;
        }
    };
    if let Err(error) = print_line(text) {
        return usage_error(format_args!("cannot write stdout: {error}"));
    }
    if entries.is_some() { SUCCESS } else { FAILURE }
}

/// One block of aligned fields per record, separated by blank lines.
fn describe(entries: &Entries) -> String {
    let mut blocks = Vec::new();
    if let Some(info) = &entries.command {
        let mut text = fields(&[
            ("command", format!("\\{}", info.name)),
            ("kind", info.kind.to_owned()),
            ("mode", info.allowed_mode.to_owned()),
            ("packages", info.from_packages.join(", ")),
            ("tags", info.tags.join(", ")),
            ("argspec", argspec(&info.spec_string)),
        ]);
        text.push_str(&describe_slots(&info.args));
        blocks.push(text);
    }
    if let Some(info) = &entries.character {
        blocks.push(describe_character(info));
    }
    if let Some(info) = &entries.environment {
        let mut text = fields(&[
            ("environment", info.name.clone()),
            ("mode", info.allowed_mode.to_owned()),
            ("body", info.body_mode.to_owned()),
            ("packages", info.from_packages.join(", ")),
            ("tags", info.tags.join(", ")),
            ("argspec", argspec(&info.spec_string)),
        ]);
        text.push_str(&describe_slots(&info.args));
        blocks.push(text);
    }
    if entries.command.is_some() && entries.character.is_some() {
        blocks.push(
            "Parsing uses the command record above. The character record is separate metadata."
                .to_owned(),
        );
    }
    blocks.join("\n\n")
}

/// One block per record: characters first, then delimiters.
fn describe_unicode(entries: &UnicodeEntries) -> String {
    entries
        .characters
        .iter()
        .map(describe_character)
        .chain(entries.delimiters.iter().map(describe_delimiter))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn describe_character(info: &CharacterInfoDto) -> String {
    fields(&[
        ("character", format!("\\{}", info.name)),
        ("unicode", info.unicode_value.clone()),
        ("mode", info.allowed_mode.to_owned()),
        (
            "variant",
            info.attributes.mathvariant.clone().unwrap_or_default(),
        ),
        ("package", info.package.clone()),
    ])
}

fn describe_delimiter(info: &DelimiterInfoDto) -> String {
    let name = if info.is_control_sequence {
        format!("\\{}", info.name)
    } else {
        info.name.clone()
    };
    fields(&[
        ("delimiter", name),
        ("unicode", info.unicode_value.clone()),
        ("mode", info.allowed_mode.to_owned()),
        (
            "variant",
            info.attributes.mathvariant.clone().unwrap_or_default(),
        ),
        ("package", info.package.clone()),
    ])
}

fn argspec(spec: &str) -> String {
    if spec.is_empty() {
        "(no arguments)".to_owned()
    } else {
        spec.to_owned()
    }
}

/// Aligned `key: value` lines, skipping empty values.
fn fields(rows: &[(&str, String)]) -> String {
    let width = rows.iter().map(|(key, _)| key.len()).max().unwrap_or(0) + 1;
    rows.iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| format!("{:width$} {value}", format!("{key}:")))
        .collect::<Vec<_>>()
        .join("\n")
}
