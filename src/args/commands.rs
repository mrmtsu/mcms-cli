//! The clap command tree, built from the table of operations. It drives
//! parsing, help, shell completion and `microcms spec`.
use super::{
    define::{Range, flag, number, option},
    operation::{GROUPS, Operation},
};
use clap::Command;

pub(super) const TIMEOUT: Range = Range {
    id: "timeout",
    min: 1,
    max: 120_000,
};
pub(super) const RETRY: Range = Range {
    id: "retry",
    min: 0,
    max: 10,
};
pub(super) const RETRY_MAX_DELAY: Range = Range {
    id: "retry-max-delay",
    min: 100,
    max: 120_000,
};

fn group(name: &'static str, summary: &'static str) -> Command {
    Command::new(name)
        .about(summary)
        .subcommand_required(true)
        .arg_required_else_help(true)
}

pub(super) fn cli() -> Command {
    let globals = [
        flag("json", "Emit a JSON envelope for success or failure")
            .conflicts_with_all(["plain", "table", "select"]),
        flag("plain", "Print tab-separated values (TSV)").conflicts_with("table"),
        flag("table", "Print a table"),
        option(
            "select",
            "FIELDS",
            "Select fields for --plain or --table, e.g. id,title,author.name",
        ),
        option("profile", "NAME", "Use this configuration profile"),
        option(
            "service-domain",
            "DOMAIN",
            "Use this microCMS service domain",
        ),
        flag("api-key-stdin", "Read the API key from standard input"),
        number(TIMEOUT, "Request timeout in milliseconds (1-120000)").default_value("10000"),
        number(RETRY, "Maximum retries for read requests (0-10)").default_value("2"),
        number(
            RETRY_MAX_DELAY,
            "Maximum retry delay in milliseconds (100-120000)",
        )
        .default_value("3000"),
        flag("verbose", "Include diagnostic details"),
    ];
    let root = group("microcms", "Unofficial microCMS CLI")
        .version(env!("CARGO_PKG_VERSION"))
        .args(globals.map(|arg| arg.global(true).help_heading("Global options")))
        .after_help("Remote changes are previews by default. Review --dry-run before using --execute.\n\nExamples\n  microcms auth status\n  microcms content list posts --limit 5 --json\n  microcms content create posts --file post.json --dry-run --json");
    Operation::ALL.iter().fold(root, |root, operation| {
        let words: Vec<_> = operation.path().split(' ').collect();
        insert(root, "", &words, *operation)
    })
}

/// Adds `operation` below `parent`, creating the command groups on its path.
fn insert(parent: Command, prefix: &str, words: &[&'static str], operation: Operation) -> Command {
    let (word, rest) = words.split_first().expect("a path has a word");
    if rest.is_empty() {
        return parent.subcommand(leaf(word, operation));
    }
    let path = format!("{prefix}{word}");
    let parent = if parent.find_subcommand(word).is_some() {
        parent
    } else {
        let (_, about) = GROUPS
            .iter()
            .find(|(group, _)| *group == path)
            .unwrap_or_else(|| panic!("the command group `{path}` has no description"));
        parent.subcommand(group(word, about))
    };
    parent.mut_subcommand(word, |child| {
        // A command with its own arguments can also have subcommands
        // (`content snapshot diff`); those do not need the parent's arguments.
        let child = if child.is_subcommand_required_set() {
            child
        } else {
            child.subcommand_negates_reqs(true)
        };
        insert(child, &format!("{path} "), rest, operation)
    })
}

fn leaf(name: &'static str, operation: Operation) -> Command {
    let definition = operation.definition();
    let mut command = Command::new(name).about(operation.about());
    if operation.write().is_some() {
        // All remote changes share the same explicit opt-in.
        command = command.args([
            flag("dry-run", "Preview without writing to microCMS (default)")
                .conflicts_with("execute"),
            flag(
                "execute",
                "Apply the change to microCMS after reviewing the preview",
            ),
        ]);
    }
    command = command.args(definition.arguments);
    match definition.example {
        Some(example) => command.after_help(format!("Example\n  {example}")),
        None => command,
    }
}
