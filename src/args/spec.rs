//! Machine-readable view of the same clap definitions used to parse each invocation.
use super::{cli, operation::Operation};
use crate::Exit;
use clap::{Arg, Command};
use serde_json::{Map, Value, json};
use std::any::TypeId;

/// The entry of `commands` for one command.
pub(crate) fn command_spec(operation: Operation) -> Value {
    let mut root = cli();
    root.build();
    describe_command(&root, operation)
}

pub(crate) fn spec() -> Value {
    let mut root = cli();
    root.build();
    let commands: Vec<_> = Operation::ALL
        .iter()
        .map(|operation| describe_command(&root, *operation))
        .collect();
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

fn describe_command(root: &Command, operation: Operation) -> Value {
    let path = operation.path();
    let cmd = path.split(' ').fold(root, |parent, word| {
        parent.find_subcommand(word).expect("built from the table")
    });
    let definition = operation.definition();
    let local = || {
        cmd.get_arguments().filter(|arg| {
            !arg.is_global_set() && !matches!(arg.get_id().as_str(), "version" | "help")
        })
    };
    let options = || local().filter(|arg| !arg.is_positional());
    let write = operation.write();
    let local_change = operation.writes_local_files();
    let mut required: Vec<_> = options()
        .filter(|arg| arg.is_required_set())
        .map(|a| format!("--{}", a.get_id()))
        .collect();
    if let Some(id) = definition.required_global {
        required.push(format!("--{id}"));
    }
    let related: Vec<_> = operation.related().iter().map(|op| op.path()).collect();
    let mut descriptor = json!({
        "path":path,
        "description":operation.about(),
        "args":cmd.get_positionals().map(ToString::to_string).collect::<Vec<_>>(),
        "options":options().map(ToString::to_string).collect::<Vec<_>>(),
        "parameters":local().map(|arg| describe(cmd, arg)).collect::<Vec<_>>(),
        "requiredOptions":required,
        "readOnly":write.is_none() && !local_change,
        "mayWriteLocalFiles":local_change,
        "requiresExecute":write.is_some(),
        "relatedCommands":related,
    });
    if let Some(write) = write {
        descriptor = write.describe(descriptor);
    }
    if let Some(example) = definition.example {
        descriptor["examples"] = json!([example]);
    }
    descriptor
}
