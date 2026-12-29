mod commands;
mod spec;

use crate::{Ctx, Error, Exit, Output, Result, output};
use clap::{
    ArgMatches, Command,
    error::{ContextKind, ErrorKind},
    parser::ValueSource,
};
use clap_complete::Shell;
use commands::cli;
use serde_json::json;
pub(crate) use spec::spec;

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

pub(crate) fn parse(ctx: &mut Ctx, argv: &[String]) -> Result<Option<Exit>> {
    // Errors and help can short-circuit clap before it returns ArgMatches.
    let options = argv.iter().take_while(|s| *s != "--");
    ctx.json = options.clone().any(|s| s == "--json");
    ctx.verbose = options.clone().any(|s| s == "--verbose");
    if argv
        .iter()
        .any(|s| s == "--api-key" || s.starts_with("--api-key="))
    {
        return Err(Error::invalid(
            "Use --api-key-stdin or auth login --prompt. API keys in arguments are unsupported.",
        ));
    }
    let mut command = cli();
    let args = std::iter::once("microcms").chain(argv.iter().map(String::as_str));
    let matches = match command.try_get_matches_from_mut(args) {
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
                ErrorKind::DisplayHelp if ctx.json => json!({"help":error.to_string()}),
                ErrorKind::DisplayHelp => json!(error.to_string().trim_end()),
                ErrorKind::DisplayVersion if ctx.json => {
                    json!({"name":command.get_name(),"version":command.get_version()})
                }
                ErrorKind::DisplayVersion => json!(command.get_version()),
                _ => return Err(invalid(error)),
            };
            return Ok(Some(output::success(ctx, &Output::new(data))));
        }
    };
    collect(ctx, &command, &matches)?;
    Ok(None)
}

fn collect(ctx: &mut Ctx, mut command: &Command, mut matches: &ArgMatches) -> Result<()> {
    while let Some((name, sub)) = matches.subcommand() {
        if let Some(arg) = command.get_arguments().find(|arg| {
            !arg.is_global_set()
                && matches.value_source(arg.get_id().as_str()) == Some(ValueSource::CommandLine)
        }) {
            return Err(Error::invalid(format!("{arg} cannot be used with {name}.")));
        }
        if !ctx.path.is_empty() {
            ctx.path.push(' ');
        }
        ctx.path.push_str(name);
        command = command.find_subcommand(name).expect("parsed subcommand");
        matches = sub;
    }
    ctx.json = matches.get_flag("json");
    ctx.verbose = matches.get_flag("verbose");
    if let Some(id) = commands::required_global(&ctx.path)
        && !matches.contains_id(id)
    {
        return Err(Error::invalid(format!("{} requires --{id}.", ctx.path)));
    }
    ctx.timeout = *matches.get_one("timeout").expect("default timeout");
    ctx.retry = *matches.get_one("retry").expect("default retry");
    ctx.max_delay = *matches
        .get_one("retry-max-delay")
        .expect("default retry delay");
    if let Some(fields) = matches.get_one::<String>("select") {
        ctx.select = selected_fields(fields)?;
    }

    // Domain handlers consume positional arguments in declaration order and named
    // options by ID. Keep the original spelling of typed values, never absent flags.
    for arg in command.get_arguments() {
        let id = arg.get_id().as_str();
        let supplied = matches.value_source(id) == Some(ValueSource::CommandLine);
        if !arg.get_action().takes_values() && !supplied {
            continue;
        }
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
        if let Some(value) = matches.get_raw(id).and_then(|mut values| values.next()) {
            let value = value.to_str().expect("argv is UTF-8").to_owned();
            if value.trim().is_empty() {
                return Err(Error::invalid(format!("{arg} cannot be blank.")));
            }
            if arg.is_positional() {
                ctx.args.push(value);
            } else {
                ctx.options.insert(id.to_owned(), value);
            }
        }
    }
    Ok(())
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
    use crate::error::Kind;

    fn input(command: &str) -> Result<Ctx> {
        let mut ctx = Ctx::default();
        let argv = command
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert_eq!(parse(&mut ctx, &argv)?, None);
        Ok(ctx)
    }

    #[test]
    fn grammar_and_examples_are_self_consistent() {
        cli().debug_assert();
        for cmd in spec()["commands"].as_array().unwrap() {
            for example in cmd["examples"].as_array().into_iter().flatten() {
                let line = example.as_str().unwrap().strip_prefix("microcms ").unwrap();
                let ctx = input(line).unwrap_or_else(|e| panic!("{line}: {e}"));
                assert_eq!(ctx.path, cmd["path"]);
                assert!(!ctx.has("execute"));
            }
        }
    }

    #[test]
    fn global_values_survive_subcommand_boundaries() {
        let ctx = input("--profile staging content --timeout 123 list posts --orders=-publishedAt --retry 0 --verbose").unwrap();
        assert_eq!(ctx.path, "content list");
        assert_eq!(ctx.args, ["posts"]);
        assert_eq!(ctx.get("profile"), Some("staging"));
        assert_eq!(ctx.get("orders"), Some("-publishedAt"));
        let ordered = input("content list posts --orders -publishedAt,id").unwrap();
        assert_eq!(ordered.get("orders"), Some("-publishedAt,id"));
        assert_eq!((ctx.timeout, ctx.retry, ctx.max_delay), (123, 0, 3000));
        assert!(ctx.verbose && !ctx.json && !ctx.has("all"));
        let ctx = input("content snapshot --json diff before after --exit-code").unwrap();
        assert_eq!(ctx.args, ["before", "after"]);
        assert!(ctx.json && ctx.has("exit-code"));
        assert!(input("--service-domain sample auth profile add stage").is_ok());
        let ctx = input("search -- --json").unwrap();
        assert!(!ctx.json);
        assert_eq!(ctx.args, ["--json"]);
        let ctx = input("spec --plain --select id,title,id,author.name").unwrap();
        assert_eq!(ctx.select, ["id", "title", "author.name"]);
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
            assert!(!input(line).unwrap().has("execute"));
            let preview = input(&format!("{line} --dry-run")).unwrap();
            assert!(preview.has("dry-run") && !preview.has("execute"));
            assert!(input(&format!("{line} --execute")).unwrap().has("execute"));
            assert!(input(&format!("{line} --dry-run --execute")).is_err());
        }
    }
}
