//! Machine-readable view of the same clap definitions used to parse each invocation.
use super::cli;
use crate::Exit;
use clap::{Arg, Command};
use serde_json::{Map, Value, json};
use std::any::TypeId;

pub(crate) fn spec() -> Value {
    let mut root = cli();
    root.build();
    let mut commands = Vec::new();
    visit(&root, "", &mut commands);
    let globals: Vec<_> = root
        .get_arguments()
        .filter(|a| a.is_global_set())
        .map(|arg| describe(&root, arg))
        .collect();
    let exit_codes: Map<String, Value> = Exit::ALL
        .into_iter()
        .map(|exit| (exit.name().to_owned(), json!(exit.code())))
        .collect();
    json!({
        "name": root.get_name(),
        "version": root.get_version(),
        "jsonContractVersion": 1,
        "globalOptions": globals,
        "commands": commands,
        "exitCodes": exit_codes,
    })
}

fn describe(command: &Command, arg: &Arg) -> Value {
    let typed = arg.get_value_parser().type_id();
    let kind = if typed == TypeId::of::<bool>() {
        "boolean"
    } else if typed == TypeId::of::<u64>() {
        "integer"
    } else {
        "string"
    };
    let mut value = json!({
        "name":arg.to_string(),
        "description":arg.get_help().map(ToString::to_string),
        "type":kind,
        "required":arg.is_required_set(),
    });
    let conflicts = command.get_arg_conflicts_with(arg);
    if !conflicts.is_empty() {
        value["conflictsWith"] = json!(
            conflicts
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        );
    }
    if kind != "boolean" {
        if let Some(default) = arg.get_default_values().first() {
            let default = default.to_string_lossy();
            value["default"] = if kind == "integer" {
                json!(default.parse::<u64>().expect("integer default"))
            } else {
                json!(default)
            };
        }
        let choices = arg.get_possible_values();
        if !choices.is_empty() {
            value["choices"] = json!(choices.iter().map(|c| c.get_name()).collect::<Vec<_>>());
        }
    }
    value
}

fn visit(parent: &Command, prefix: &str, commands: &mut Vec<Value>) {
    for cmd in parent.get_subcommands().filter(|c| c.get_name() != "help") {
        let path = format!("{prefix}{}", cmd.get_name());
        // A command can have its own handler as well as subcommands (snapshot).
        if !cmd.is_subcommand_required_set() {
            commands.push(describe_command(cmd, &path));
        }
        visit(cmd, &format!("{path} "), commands);
    }
}

fn describe_command(cmd: &Command, path: &str) -> Value {
    let local = || {
        cmd.get_arguments().filter(|arg| {
            !arg.is_global_set() && !matches!(arg.get_id().as_str(), "version" | "help")
        })
    };
    let options = || local().filter(|arg| !arg.is_positional());
    let writes = options().any(|arg| arg.get_id() == "execute");
    let local_change = options().any(|arg| arg.get_id() == "out")
        || matches!(
            path,
            "auth login"
                | "content push"
                | "docs get"
                | "auth profile add"
                | "auth profile use"
                | "auth profile remove"
                | "completion install"
                | "completion uninstall"
        );
    let mut required: Vec<_> = options()
        .filter(|arg| arg.is_required_set())
        .map(|a| format!("--{}", a.get_id()))
        .collect();
    if let Some(id) = super::commands::required_global(path) {
        required.push(format!("--{id}"));
    }
    let mut descriptor = json!({
        "path":path,
        "description":cmd.get_about().map(ToString::to_string),
        "args":cmd.get_positionals().map(ToString::to_string).collect::<Vec<_>>(),
        "options":options().map(ToString::to_string).collect::<Vec<_>>(),
        "parameters":local().map(|arg| describe(cmd, arg)).collect::<Vec<_>>(),
        "requiredOptions":required,
        "readOnly":!writes && !local_change,
        "mayWriteLocalFiles":local_change,
        "requiresExecute":writes,
        "relatedCommands":related(path),
    });
    if writes {
        descriptor = crate::confirm(&path.replace(' ', "."), descriptor);
    }
    if let Some(examples) = cmd.get_after_help() {
        descriptor["examples"] = json!(
            examples
                .to_string()
                .lines()
                .map(str::trim)
                .filter(|s| s.starts_with("microcms "))
                .collect::<Vec<_>>()
        );
    }
    descriptor
}

// Discovery links are recommendations, independent of the parser's grammar.
fn related(path: &str) -> &'static [&'static str] {
    match path {
        "api create" | "api list" => &["api info", "api schema export", "schema pull"],
        "api info" | "api schema inspect" => &["api schema export", "schema pull", "api create"],
        "api schema export" => &["schema pull", "api schema inspect", "api create"],
        "content snapshot" => &[
            "content snapshot diff",
            "content references",
            "content graph",
        ],
        "content snapshot diff" => &["content snapshot", "content graph", "schema diff"],
        "content references" => &["content graph", "content merge-plan", "content snapshot"],
        "content merge-plan" | "content graph" => {
            &["content references", "content snapshot", "schema relations"]
        }
        "content push" => &["content verify", "content sync-status", "content pull"],
        "media unused" => &["media list", "content doctor"],
        "schema pull" => &[
            "api schema export",
            "schema diff",
            "schema relations",
            "schema diagram",
        ],
        "schema relations" | "schema diagram" => {
            &["schema pull", "api schema inspect", "schema diff"]
        }
        "docs get" => &["docs list", "search", "spec"],
        "search" => &["docs get", "spec", "task suggest"],
        "task list" | "task guide" | "spec" => &["task suggest", "search", "docs get"],
        "task suggest" => &["task guide", "search", "spec"],
        _ => &[],
    }
}
