//! Content command dispatch. Reads needed for validation never authorize writes.
mod batch;
mod layout;
mod managed;
mod read;

use crate::{
    Ctx, Error, Output, Result, client, confirm, read_json, schema,
    values::{ContentId, Endpoint, PublishStatus},
};
pub(crate) use read::list_all;
use serde_json::{Value, json};

const SYSTEM_FIELDS: [&str; 5] = ["id", "createdAt", "updatedAt", "publishedAt", "revisedAt"];

/// A content ID given on the command line, named in errors as the parser shows it.
pub(crate) fn content_id(name: &str, text: &str) -> Result<ContentId> {
    ContentId::parse(text)
        .ok_or_else(|| Error::invalid(format!("{name} must not start or end with whitespace.")))
}

/// IDs given as a comma-separated option value.
pub(crate) fn content_ids(name: &str, text: &str) -> Result<Vec<ContentId>> {
    ContentId::list(text).ok_or_else(|| {
        Error::invalid(format!(
            "{name} must not contain whitespace around an ID. Separate IDs with commas only."
        ))
    })
}

pub fn run(ctx: &Ctx) -> Result<Output> {
    let endpoint = ctx.args.first().and_then(|name| Endpoint::parse(name));
    let required = || endpoint.clone().expect("the parser requires an endpoint");
    let id = || content_id("<id>", &ctx.args[1]);
    match ctx.path.as_str() {
        "content list" | "content meta list" => read::list(ctx, &required()),
        "content get" => {
            let id = id()?;
            client::get_content(ctx, &required(), &id, &read::draft_query(ctx))
        }
        "content meta get" => client::get_content_meta(ctx, &required(), &id()?),
        "content export" => read::export(ctx, endpoint.as_ref()),
        "content diff" => read::diff(ctx, &required(), &id()?),
        "content pull" => managed::pull(ctx, endpoint.as_ref()),
        "content verify" | "content push" | "content sync-status" => {
            managed::run(ctx, endpoint.as_ref())
        }
        "content create" => write_record(ctx, &required(), None),
        "content update" => write_record(ctx, &required(), Some(&id()?)),
        "content import" => batch::import(ctx, &required()),
        "content bulk" => batch::bulk(ctx),
        "content delete" | "content status set" | "content created-by set" => {
            modify(ctx, &required(), &id()?)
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

fn write_record(ctx: &Ctx, endpoint: &Endpoint, id: Option<&ContentId>) -> Result<Output> {
    let action = if id.is_none() { "create" } else { "update" };
    let file = ctx.get("file").unwrap_or_default();
    let payload = object_file(file)?;
    // Schema discovery is best effort for normal writes and single-record previews,
    // so content-only credentials keep working without Management API permissions.
    let mut requests = Requests::default();
    let info = client::get_api_info(ctx, endpoint)
        .map(|output| requests.track(output))
        .unwrap_or_default();
    let mut validation = schema::validate_fields(&payload, &info, id.is_some());
    if info.is_null() {
        validation["warnings"] =
            json!(["Schema unavailable. Only the JSON object shape was checked."]);
    }
    if validation["valid"] != true {
        let reason = schema::failure_summary(&validation, false);
        validation["endpoint"] = json!(endpoint);
        if let Some(id) = id {
            validation["id"] = json!(id);
        }
        validation["file"] = json!(file);
        return Err(
            Error::invalid(format!("Content {action} validation failed: {reason}"))
                .always(validation),
        );
    }
    let normalized = schema::normalize_payload(&payload, &info);
    if ctx.has("execute") {
        return match id {
            None => client::create_content(ctx, endpoint, &normalized),
            Some(id) => client::update_content(ctx, endpoint, id, &normalized),
        };
    }
    let operation = format!("content.{action}");
    let mut data = json!({"dryRun":true,"operation":operation,"endpoint":endpoint});
    if let Some(id) = id {
        data["id"] = json!(id)
    }
    data["payload"] = payload;
    data["normalizedPayload"] = normalized;
    data["validation"] = validation;
    Ok(requests.done(confirm(&operation, data)))
}

fn modify(ctx: &Ctx, endpoint: &Endpoint, id: &ContentId) -> Result<Output> {
    let operation = ctx.path.replace(' ', ".");
    let mut data = json!({"dryRun":true,"operation":operation,"endpoint":endpoint,"id":id});
    let dry = !ctx.has("execute");
    match ctx.path.as_str() {
        "content status set" => {
            let status = PublishStatus::parse_any_case(ctx.get("status").unwrap_or_default())
                .expect("the parser accepts DRAFT and PUBLISH only");
            if !dry {
                return client::patch_content_status(ctx, endpoint, id, status);
            }
            data["status"] = json!(status);
        }
        "content created-by set" => {
            let member = ctx.get("member").unwrap_or_default().trim();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_policies_cover_mutations_and_default() {
        let policies: Value = serde_json::from_str(include_str!(
            "../tests/fixtures/contracts/write-policies.json"
        ))
        .unwrap();
        for (operation, policy) in policies.as_object().unwrap() {
            let data = confirm(operation, json!({}));
            assert_eq!(data["requiresExecute"], true, "{operation}");
            assert_eq!(data["riskLevel"], policy["riskLevel"], "{operation}");
            assert_eq!(
                data["requiresConfirmation"], policy["requiresConfirmation"],
                "{operation}"
            );
            assert_eq!(
                data["confirmationReason"],
                policy.get("reason").cloned().unwrap_or(Value::Null),
                "{operation}"
            );
        }
        let data = confirm("unknown.operation", json!({}));
        assert_eq!(data["requiresConfirmation"], false);
        assert_eq!(data["riskLevel"], "low");
        assert_eq!(data.get("confirmationReason"), Some(&Value::Null));
    }
}
