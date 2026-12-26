//! Content command dispatch. Reads needed for validation never authorize writes.
mod batch;
mod layout;
mod managed;
mod read;

use crate::{Ctx, Error, Output, Result, client, confirm, read_json, schema};
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

pub(crate) use read::list_all;

const SYSTEM_FIELDS: [&str; 5] = ["id", "createdAt", "updatedAt", "publishedAt", "revisedAt"];

// Match path.join when deriving child names, without resolving symlinks or
// requiring the output directory to exist. The top-level "out" stays verbatim.
fn joined_dir(path: &Path) -> PathBuf {
    let mut dir = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if dir.file_name().is_some() => {
                dir.pop();
            }
            Component::ParentDir if dir.has_root() => {}
            _ => dir.push(part.as_os_str()),
        }
    }
    dir
}

pub fn run(ctx: &Ctx) -> Result<Output> {
    let endpoint = ctx.args.first().map_or("", String::as_str);
    let id = ctx.args.get(1).map_or("", String::as_str);
    match ctx.path.as_str() {
        "content list" | "content meta list" => read::list(ctx, endpoint),
        "content get" => client::get_content(ctx, endpoint, id, &read::draft_query(ctx)),
        "content meta get" => client::get_content_meta(ctx, endpoint, id),
        "content export" => read::export(ctx, endpoint),
        "content diff" => read::diff(ctx, endpoint, id),
        "content pull" => managed::pull(ctx, endpoint),
        "content verify" | "content push" | "content sync-status" => managed::run(ctx, endpoint),
        "content create" | "content update" => write_record(ctx, endpoint, id),
        "content import" => batch::import(ctx, endpoint),
        "content bulk" => batch::bulk(ctx),
        "content delete" | "content status set" | "content created-by set" => {
            modify(ctx, endpoint, id)
        }
        _ => Err(Error::invalid("Unknown content command")),
    }
}

fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.trim().is_empty())
}

fn object_file(file: &str) -> Result<Value> {
    let data = read_json(file)?;
    if !data.is_object() {
        return Err(Error::invalid("Payload must be a JSON object"));
    }
    Ok(data)
}

// Calls updating more than one object report the most recent non-null request id.
#[derive(Default)]
struct Requests(Option<String>);
impl Requests {
    fn track(&mut self, output: Output) -> Value {
        if output.request_id.is_some() {
            self.0 = output.request_id;
        }
        output.data
    }
    fn done(self, data: Value) -> Output {
        Output::with_id(data, self.0)
    }
}

fn api_error(message: impl Into<String>) -> Error {
    Error::new("API_ERROR", message, 1)
}

fn write_record(ctx: &Ctx, endpoint: &str, id: &str) -> Result<Output> {
    let create = ctx.path == "content create";
    let action = if create { "create" } else { "update" };
    let file = ctx.get("file").unwrap_or_default();
    let payload = object_file(file)?;
    // Schema discovery is best effort for normal writes and single-record previews,
    // so content-only credentials keep working without Management API permissions.
    let mut requests = Requests::default();
    let info = client::get_api_info(ctx, endpoint)
        .map(|output| requests.track(output))
        .unwrap_or_default();
    let normalized = schema::normalize_payload(&payload, &info);
    if !ctx.has("dry-run") {
        return if create {
            client::create_content(ctx, endpoint, &normalized)
        } else {
            client::update_content(ctx, endpoint, id, &normalized)
        };
    }
    let validation = schema::validate_payload(&payload, &info);
    if validation["valid"] != true {
        let mut message = format!("Content {action} dry-run validation failed");
        let reasons = validation["errors"]
            .as_array()
            .filter(|v| !v.is_empty())
            .or_else(|| validation["warnings"].as_array());
        if let Some(reasons) = reasons.filter(|v| !v.is_empty()) {
            message.push_str(": ");
            message.push_str(
                &reasons
                    .iter()
                    .take(3)
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; "),
            );
            if reasons.len() > 3 {
                message.push_str(&format!(" (+{} more)", reasons.len() - 3))
            }
        }
        let mut details = json!({"endpoint":endpoint});
        if !create {
            details["id"] = json!(id)
        }
        details["file"] = json!(file);
        details
            .as_object_mut()
            .unwrap()
            .extend(validation.as_object().unwrap().clone());
        return Err(Error::invalid(message).always(details));
    }
    let operation = format!("content.{action}");
    let mut data = json!({"dryRun":true,"operation":operation,"endpoint":endpoint});
    if !create {
        data["id"] = json!(id)
    }
    data["payload"] = payload;
    data["normalizedPayload"] = normalized;
    data["validation"] = validation;
    Ok(requests.done(confirm(&operation, data)))
}

fn modify(ctx: &Ctx, endpoint: &str, id: &str) -> Result<Output> {
    let operation = ctx.path.replace(' ', ".");
    let mut data = json!({"dryRun":true,"operation":operation,"endpoint":endpoint,"id":id});
    let dry = ctx.has("dry-run");
    match ctx.path.as_str() {
        "content status set" => {
            let raw = ctx.get("status").unwrap_or_default();
            let status = raw.trim().to_uppercase();
            if !matches!(status.as_str(), "DRAFT" | "PUBLISH") {
                return Err(Error::invalid(format!(
                    "Invalid status: {raw}. Expected PUBLISH or DRAFT."
                )));
            }
            if !dry {
                return client::patch_content_status(ctx, endpoint, id, &status);
            }
            data["status"] = json!(status);
        }
        "content created-by set" => {
            let member = ctx.get("member").unwrap_or_default().trim();
            if member.is_empty() {
                return Err(Error::invalid("Invalid member ID: value is empty."));
            }
            if !dry {
                return client::patch_content_created_by(ctx, endpoint, id, member);
            }
            data["memberId"] = json!(member);
        }
        _ if !dry => return client::delete_content(ctx, endpoint, id),
        _ => {}
    }
    Ok(Output::new(confirm(&operation, data)))
}

fn recovery(outcome: &str, safe: bool, code: &str, message: impl AsRef<str>) -> Value {
    json!({"outcome":outcome,"safeToRepeat":safe,"nextAction":{"code":code,"message":message.as_ref()}})
}

// A batch can be unsafe to repeat even if no write landed (for example, 409).
fn aggregate_recovery(succeeded: usize, failures: &[Value]) -> Value {
    if succeeded > 0 || failures.iter().any(|f| f["outcome"] == "partial") {
        return recovery(
            "partial",
            false,
            "verify-state",
            "Some operations landed and others did not. Inspect results, verify the current state, and run only the missing operations; repeating the whole batch may duplicate changes.",
        );
    }
    if failures.iter().any(|f| f["outcome"] == "unknown") {
        return recovery(
            "unknown",
            false,
            "verify-state",
            "No operation is confirmed to have landed, but at least one outcome is unknown. Verify the current state before repeating the batch.",
        );
    }
    if failures.iter().any(|f| f["safeToRepeat"] != true) {
        if failures
            .iter()
            .any(|f| f["nextAction"]["code"] == "resolve-conflict")
        {
            return recovery(
                "failed",
                false,
                "resolve-conflict",
                "No operation landed, but at least one was rejected with a conflict. Re-read the current state and resolve the conflict before re-running the batch.",
            );
        }
        return recovery(
            "failed",
            false,
            "inspect-details",
            "No operation landed, but repeating the batch unchanged is not safe. Inspect the per-operation errors before re-running.",
        );
    }
    let outcome = if failures.iter().all(|f| f["outcome"] == "not-started") {
        "not-started"
    } else {
        "failed"
    };
    recovery(
        outcome,
        true,
        "inspect-details",
        "No operation landed. Fix the cause shown in the per-operation errors, then re-run the batch.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_paths_follow_legacy_join_without_canonicalization() {
        for (input, expected) in [
            (".", ""),
            ("./old/../new", "new"),
            ("./dir//sub/.", "dir/sub"),
            ("../../old/../new", "../../new"),
        ] {
            assert_eq!(
                joined_dir(Path::new(input)).as_os_str(),
                Path::new(expected)
                    .components()
                    .collect::<PathBuf>()
                    .as_os_str()
            );
        }
    }

    #[test]
    fn confirmation_policies_cover_mutations_and_default() {
        for (operation, risk, reason) in [
            ("api.create", "high", Some("Creates an API")),
            ("content.create", "low", None),
            ("content.update", "medium", None),
            ("content.delete", "high", Some("Deletes content")),
            ("content.import", "high", Some("Writes many records")),
            (
                "content.bulk",
                "high",
                Some("Runs multiple write operations"),
            ),
            (
                "content.status.set",
                "medium",
                Some("Changes published/draft"),
            ),
            ("content.created-by.set", "medium", Some("Changes creator")),
            ("media.upload", "low", None),
            ("media.delete", "high", Some("Deletes media assets")),
            ("unknown.operation", "low", None),
        ] {
            let data = confirm(operation, json!({}));
            assert_eq!(data["requiresConfirmation"], reason.is_some());
            assert_eq!(data["riskLevel"], risk);
            if let Some(prefix) = reason {
                assert!(
                    data["confirmationReason"]
                        .as_str()
                        .unwrap()
                        .starts_with(prefix)
                );
            } else {
                assert_eq!(data.get("confirmationReason"), Some(&Value::Null));
            }
        }
    }

    #[test]
    fn batch_recovery_precedence() {
        let conflict = recovery("failed", false, "resolve-conflict", "");
        let timeout = recovery("unknown", false, "verify-state", "");
        let partial = recovery("partial", false, "verify-state", "");
        let validation = recovery("not-started", true, "fix-input", "");
        let denied = recovery("failed", true, "fix-permissions", "");
        for (succeeded, errors, outcome, safe, action) in [
            (1, vec![timeout.clone()], "partial", false, "verify-state"),
            (
                0,
                vec![partial, timeout.clone()],
                "partial",
                false,
                "verify-state",
            ),
            (
                0,
                vec![timeout, conflict.clone()],
                "unknown",
                false,
                "verify-state",
            ),
            (
                0,
                vec![conflict.clone(), conflict],
                "failed",
                false,
                "resolve-conflict",
            ),
            (
                0,
                vec![denied, validation.clone()],
                "failed",
                true,
                "inspect-details",
            ),
            (0, vec![validation], "not-started", true, "inspect-details"),
        ] {
            let verdict = aggregate_recovery(succeeded, &errors);
            assert_eq!(verdict["outcome"], outcome);
            assert_eq!(verdict["safeToRepeat"], safe);
            assert_eq!(verdict["nextAction"]["code"], action);
        }
    }
}
