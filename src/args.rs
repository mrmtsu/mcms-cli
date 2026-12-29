//! From the command line to a typed [`Invocation`].
mod commands;
mod define;
mod operation;
mod spec;

use crate::{Error, Exit, Output, Result, output};
use clap::{
    ArgMatches,
    error::{ContextKind, ErrorKind},
    parser::ValueSource,
};
use clap_complete::Shell;
use commands::cli;
pub(crate) use define::*;
pub(crate) use operation::{Command, Operation, Risk, Shape, WriteOperation, risk_fields};
use serde_json::json;
pub(crate) use spec::spec;

/// How results and errors are printed.
#[derive(Default)]
pub(crate) struct OutputOptions {
    pub json: bool,
    pub verbose: bool,
    pub format: Format,
    /// Field paths of `--select`, in the order given.
    pub select: Vec<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Format {
    /// JSON, or a table for list commands on a terminal.
    #[default]
    Auto,
    Plain,
    Table,
}

impl OutputOptions {
    /// Whether progress and retry notes may be written to standard error.
    /// A caller that asked for JSON gets JSON only.
    pub fn diagnostics(&self) -> bool {
        self.verbose && !self.json
    }

    /// Whether the caller chose a machine-readable or tabular format.
    pub fn structured(&self) -> bool {
        self.json || self.format != Format::Auto || !self.select.is_empty()
    }
}

/// The service and credentials named on the command line, before they are
/// combined with the environment and the saved configuration.
pub(crate) struct ConnectionOptions {
    pub profile: Option<String>,
    pub service_domain: Option<String>,
    pub api_key_stdin: bool,
}

/// Limits for each request, in milliseconds where they are durations.
#[derive(Clone, Copy)]
pub(crate) struct TransportOptions {
    pub timeout: u64,
    pub retry: u64,
    pub max_delay: u64,
}

/// One command line, checked and converted.
pub(crate) struct Invocation {
    pub operation: Operation,
    pub command: Command,
    pub connection: ConnectionOptions,
    pub transport: TransportOptions,
}

pub(crate) enum Parse {
    /// Help or the version was printed; exit with this status.
    Printed(Exit),
    Run(Box<Invocation>),
}

pub(crate) fn completion(shell: Shell) -> String {
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut cli(), "microcms", &mut script);
    String::from_utf8(script).expect("completion scripts are UTF-8")
}

/// Keep parser diagnostics useful without ever interpolating untrusted argument values.
fn invalid(error: clap::Error) -> Error {
    let mut message = match error.kind() {
        ErrorKind::MissingSubcommand
        | ErrorKind::MissingRequiredArgument
        | ErrorKind::ArgumentConflict
        | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            let text = error.to_string();
            return Error::invalid(text.trim_start_matches("error: ").trim_end());
        }
        ErrorKind::InvalidSubcommand => "Unrecognized subcommand.".to_owned(),
        ErrorKind::UnknownArgument => "Unexpected argument.".to_owned(),
        _ => match error.get(ContextKind::InvalidArg) {
            Some(arg) => format!("Invalid or missing value for {arg}."),
            None => "Invalid arguments.".to_owned(),
        },
    };
    for key in [
        ContextKind::SuggestedSubcommand,
        ContextKind::SuggestedArg,
        ContextKind::SuggestedValue,
    ] {
        if let Some(hint) = error.get(key) {
            message.push_str(&format!(" Did you mean {hint}?"));
            break;
        }
    }
    if let Some(values) = error.get(ContextKind::ValidValue)
        && !values.to_string().is_empty()
    {
        message.push_str(&format!(" Choose from {values}."));
    }
    if let Some(usage) = error.get(ContextKind::Usage) {
        message.push_str(&format!("\n\n{usage}"));
    }
    message.push_str("\nRun with --help for available commands and options.");
    Error::invalid(message)
}

/// Checks run in a fixed order, so that a command line with two problems
/// always reports the same one. `output` is filled in as early as possible
/// because it also decides how an error from this function is printed.
pub(crate) fn parse(output: &mut OutputOptions, argv: &[String]) -> Result<Parse> {
    // Errors and help can short-circuit clap before it returns ArgMatches.
    let options = argv.iter().take_while(|s| *s != "--");
    output.json = options.clone().any(|s| s == "--json");
    output.verbose = options.clone().any(|s| s == "--verbose");
    if argv
        .iter()
        .any(|s| s == "--api-key" || s.starts_with("--api-key="))
    {
        return Err(Error::invalid(
            "Use --api-key-stdin or auth login --prompt. API keys in arguments are unsupported.",
        ));
    }
    let mut root = cli();
    let args = std::iter::once("microcms").chain(argv.iter().map(String::as_str));
    let matches = match root.try_get_matches_from_mut(args) {
        Ok(matches) => matches,
        Err(mut error) => {
            // clap interprets every token after its built-in "help" command as a
            // command name. Permit a trailing --json there, for help output only.
            if error.kind() == ErrorKind::InvalidSubcommand
                && argv.last().is_some_and(|s| s == "--json")
                && argv.iter().any(|s| s == "help")
                && let Err(help) = cli().try_get_matches_from(
                    std::iter::once("microcms")
                        .chain(argv[..argv.len() - 1].iter().map(String::as_str)),
                )
                && help.kind() == ErrorKind::DisplayHelp
            {
                error = help;
            }
            let data = match error.kind() {
                ErrorKind::DisplayHelp if output.json => json!({"help":error.to_string()}),
                ErrorKind::DisplayHelp => json!(error.to_string().trim_end()),
                ErrorKind::DisplayVersion if output.json => {
                    json!({"name":root.get_name(),"version":root.get_version()})
                }
                ErrorKind::DisplayVersion => json!(root.get_version()),
                _ => return Err(invalid(error)),
            };
            let exit = output::success(output, Shape::Value, &Output::new(data));
            return Ok(Parse::Printed(exit));
        }
    };

    let mut command = &root;
    let mut matches = &matches;
    let mut path = String::new();
    while let Some((name, sub)) = matches.subcommand() {
        if let Some(arg) = command.get_arguments().find(|arg| {
            !arg.is_global_set()
                && matches.value_source(arg.get_id().as_str()) == Some(ValueSource::CommandLine)
        }) {
            return Err(Error::invalid(format!("{arg} cannot be used with {name}.")));
        }
        if !path.is_empty() {
            path.push(' ');
        }
        path.push_str(name);
        command = command.find_subcommand(name).expect("parsed subcommand");
        matches = sub;
    }
    let operation = *Operation::ALL
        .iter()
        .find(|operation| operation.path() == path)
        .expect("the command tree is built from the operations");
    output.json = matches.get_flag("json");
    output.verbose = matches.get_flag("verbose");
    // Global options are propagated after clap checks local requirements.
    if let Some(id) = operation.definition().required_global
        && !matches.contains_id(id)
    {
        return Err(Error::invalid(format!("{path} requires --{id}.")));
    }
    let number = |id: &str| *matches.get_one::<u64>(id).expect("default value");
    let transport = TransportOptions {
        timeout: number(commands::TIMEOUT.id),
        retry: number(commands::RETRY.id),
        max_delay: number(commands::RETRY_MAX_DELAY.id),
    };
    if let Some(fields) = matches.get_one::<String>("select") {
        output.select = selected_fields(fields)?;
    }

    for arg in command.get_arguments() {
        let id = arg.get_id().as_str();
        let supplied = matches.value_source(id) == Some(ValueSource::CommandLine);
        // clap checks conflicts at each level before propagating global options.
        // Check the merged set too, e.g. --json content list posts --plain.
        if supplied
            && let Some(other) = command
                .get_arg_conflicts_with(arg)
                .into_iter()
                .find(|other| {
                    matches.value_source(other.get_id().as_str()) == Some(ValueSource::CommandLine)
                })
        {
            return Err(Error::invalid(format!("{arg} conflicts with {other}.")));
        }
        if arg.get_action().takes_values()
            && let Some(value) = matches.get_raw(id).and_then(|mut values| values.next())
            && value.to_str().expect("argv is UTF-8").trim().is_empty()
        {
            return Err(Error::invalid(format!("{arg} cannot be blank.")));
        }
    }
    output.format = if matches.get_flag("plain") {
        Format::Plain
    } else if matches.get_flag("table") {
        Format::Table
    } else {
        Format::Auto
    };
    let connection = ConnectionOptions {
        profile: text(matches, "profile"),
        service_domain: text(matches, "service-domain"),
        api_key_stdin: matches.get_flag("api-key-stdin"),
    };
    let command = operation.parse(&Matches::new(command, matches))?;
    Ok(Parse::Run(Box::new(Invocation {
        operation,
        command,
        connection,
        transport,
    })))
}

/// Parses a command line whose words are separated by whitespace.
#[cfg(test)]
pub(crate) fn parse_line(line: &str) -> Result<(OutputOptions, Command)> {
    let words: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
    parse_words(&words)
}

#[cfg(test)]
pub(crate) fn parse_words(argv: &[String]) -> Result<(OutputOptions, Command)> {
    let mut output = OutputOptions::default();
    match parse(&mut output, argv)? {
        Parse::Run(invocation) => Ok((output, invocation.command)),
        Parse::Printed(_) => panic!("{argv:?} printed help"),
    }
}

fn text(matches: &ArgMatches, id: &str) -> Option<String> {
    matches.get_one::<String>(id).cloned()
}

fn selected_fields(fields: &str) -> Result<Vec<String>> {
    let fields: indexmap::IndexSet<_> = fields
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if fields.is_empty()
        || fields.iter().any(|s| {
            s.split('.').any(|segment| {
                segment.is_empty()
                    || !segment
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
        })
    {
        return Err(Error::invalid(
            "Use comma-separated field paths with --select, e.g. id,title,author.name.",
        ));
    }
    Ok(fields.into_iter().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{content, error::Kind};

    fn input(line: &str) -> Result<(OutputOptions, Invocation)> {
        let mut output = OutputOptions::default();
        let argv = line
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        match parse(&mut output, &argv)? {
            Parse::Run(invocation) => Ok((output, *invocation)),
            Parse::Printed(_) => panic!("{line} printed help"),
        }
    }

    fn mode(line: &str) -> WriteMode {
        use Command::*;
        let (_, invocation) = input(line).unwrap();
        assert!(invocation.operation.write().is_some(), "{line}");
        let execute = matches!(
            invocation.command,
            ApiCreate(crate::schema::Create {
                mode: WriteMode::Execute,
                ..
            }) | ContentCreate(content::Create {
                mode: WriteMode::Execute,
                ..
            }) | ContentUpdate(content::Update {
                mode: WriteMode::Execute,
                ..
            }) | ContentDelete(content::Delete {
                mode: WriteMode::Execute,
                ..
            }) | ContentImport(content::Import {
                mode: WriteMode::Execute,
                ..
            }) | ContentBulk(content::Bulk {
                mode: WriteMode::Execute,
                ..
            }) | ContentPush(content::Push {
                mode: WriteMode::Execute,
                ..
            }) | ContentStatusSet(content::StatusSet {
                mode: WriteMode::Execute,
                ..
            }) | ContentCreatedBySet(content::CreatedBySet {
                mode: WriteMode::Execute,
                ..
            }) | MediaUpload(crate::client::MediaUpload {
                mode: WriteMode::Execute,
                ..
            }) | MediaDelete(crate::client::MediaDelete {
                mode: WriteMode::Execute,
                ..
            })
        );
        if execute {
            WriteMode::Execute
        } else {
            WriteMode::Preview
        }
    }

    /// A command line with a value for every positional and required option.
    fn sample(operation: Operation) -> String {
        let root = cli();
        let command = operation.path().split(' ').fold(&root, |parent, word| {
            parent.find_subcommand(word).expect("built from the table")
        });
        let mut line = String::new();
        if let Some(id) = operation.definition().required_global {
            line.push_str(&format!("--{id} sample "));
        }
        line.push_str(operation.path());
        for arg in command.get_arguments() {
            let value = match arg.get_possible_values().first() {
                Some(choice) => choice.get_name().to_owned(),
                None => "sample".to_owned(),
            };
            if arg.is_positional() {
                line.push_str(&format!(" {value}"));
            } else if arg.is_required_set() {
                line.push_str(&format!(" --{} {value}", arg.get_id()));
            }
        }
        line
    }

    #[test]
    fn every_operation_parses_and_reads_all_of_its_arguments() {
        for operation in Operation::ALL {
            let line = sample(*operation);
            let (_, invocation) = input(&line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(invocation.operation, *operation, "{line}");
        }
    }

    #[test]
    fn grammar_and_examples_are_self_consistent() {
        cli().debug_assert();
        for cmd in spec()["commands"].as_array().unwrap() {
            for example in cmd["examples"].as_array().into_iter().flatten() {
                let line = example.as_str().unwrap().strip_prefix("microcms ").unwrap();
                let (_, invocation) = input(line).unwrap_or_else(|e| panic!("{line}: {e}"));
                assert_eq!(invocation.operation.path(), cmd["path"]);
                if invocation.operation.write().is_some() {
                    assert_eq!(mode(line), WriteMode::Preview);
                }
            }
        }
    }

    #[test]
    fn global_values_survive_subcommand_boundaries() {
        let (output, invocation) = input("--profile staging content --timeout 123 list posts --orders=-publishedAt --retry 0 --verbose").unwrap();
        let Command::ContentList(list) = &invocation.command else {
            panic!("expected content list")
        };
        assert_eq!(list.endpoint.as_str(), "posts");
        assert_eq!(invocation.connection.profile.as_deref(), Some("staging"));
        assert_eq!(list.orders.as_deref(), Some("-publishedAt"));
        let (_, ordered) = input("content list posts --orders -publishedAt,id").unwrap();
        let Command::ContentList(ordered) = &ordered.command else {
            panic!("expected content list")
        };
        assert_eq!(ordered.orders.as_deref(), Some("-publishedAt,id"));
        let transport = invocation.transport;
        assert_eq!(
            (transport.timeout, transport.retry, transport.max_delay),
            (123, 0, 3000)
        );
        assert!(output.verbose && !output.json && !list.all);
        let (output, invocation) =
            input("content snapshot --json diff before after --exit-code").unwrap();
        let Command::ContentSnapshotDiff(diff) = &invocation.command else {
            panic!("expected content snapshot diff")
        };
        assert_eq!(
            (diff.before.as_str(), diff.after.as_str()),
            ("before", "after")
        );
        assert!(output.json && diff.exit_code);
        assert!(input("--service-domain sample auth profile add stage").is_ok());
        let (output, invocation) = input("search -- --json").unwrap();
        assert!(!output.json);
        let Command::Search(search) = &invocation.command else {
            panic!("expected search")
        };
        assert_eq!(search.query, "--json");
        let (output, _) = input("spec --plain --select id,title,id,author.name").unwrap();
        assert_eq!(output.select, ["id", "title", "author.name"]);
    }

    #[test]
    fn invalid_values_and_conflicts_fail_before_dispatch() {
        for line in [
            "spec --json --table",
            "--json content list posts --plain",
            "--json config doctor --select title",
            "--plain content --table get posts 1",
            "--api-key-stdin auth login --prompt",
            "auth login --prompt --api-key-stdin",
            "auth profile add stage",
            "content list posts --limit 101",
            "content list posts --depth 4",
            "content list posts --limit 0",
            "content list posts --orders --json",
            "content snapshot --full diff a b",
            "content pull --out local",
            "spec --select a..b",
            "spec --retry 11",
            "spec --retry-max-delay 99",
            "spec --timeout 0",
            "spec --timeout 120001",
            "docs get manual/getting-started --offline --refresh",
            "docs list --category wrong",
        ] {
            let Some(err) = input(line).err() else {
                panic!("accepted {line}")
            };
            assert_eq!(err.kind(), Kind::InvalidInput, "{line}");
        }
    }

    #[test]
    fn preview_is_default_and_execution_is_always_explicit() {
        for line in [
            "api create --file api.json",
            "content create books --file book.json",
            "content update books 1 --file book.json",
            "content delete books 1",
            "content import books --file books.json",
            "content bulk --file operations.json",
            "content push --dir content",
            "content status set books 1 --status DRAFT",
            "content created-by set books 1 --member editor",
            "media upload example.png",
            "media delete --url https://example.com/image.png",
        ] {
            assert_eq!(mode(line), WriteMode::Preview);
            assert_eq!(mode(&format!("{line} --dry-run")), WriteMode::Preview);
            assert_eq!(mode(&format!("{line} --execute")), WriteMode::Execute);
            assert!(input(&format!("{line} --dry-run --execute")).is_err());
        }
    }
}
