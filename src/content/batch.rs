//! Imports and bulk operations validate the full input before any mutation.
//! Partial results include the completed prefix, never a recommendation to replay it.

use super::{Requests, aggregate_recovery, nonempty, recovery};
use crate::{Ctx, Error, Output, Result, client, confirm, integer, read_json, schema};
use serde_json::{Value, json};
use std::{collections::HashMap, thread::sleep, time::Duration};

struct Batch<'a> {
    ctx: &'a Ctx,
    file: &'a str,
    interval: u64,
    strict: bool,
    dry: bool,
    requests: Requests,
}
impl<'a> Batch<'a> {
    fn new(ctx: &'a Ctx) -> Result<Self> {
        Ok(Self {
            ctx,
            file: ctx.get("file").unwrap_or_default(),
            interval: integer("interval", ctx.get("interval"), Some(0), Some(60_000))?.unwrap_or(0),
            strict: ctx.has("strict-warnings"),
            dry: ctx.has("dry-run"),
            requests: Requests::default(),
        })
    }

    fn progress(&self, line: impl std::fmt::Display) {
        if !self.ctx.json {
            eprintln!("{line}")
        }
    }

    fn wait(&self, index: usize, total: usize) {
        if self.interval > 0 && index < total {
            sleep(Duration::from_millis(self.interval))
        }
    }

    fn check(&self, mut entry: Value, payload: &Value, schema: &Value) -> Value {
        let mut validation = schema::validate_payload(payload, schema);
        let warnings = validation["warnings"]
            .as_array()
            .is_some_and(|v| !v.is_empty());
        entry["valid"] = json!(validation["valid"] == true && !(warnings && self.strict));
        for key in ["errors", "warnings", "issues"] {
            entry[key] = validation[key].take();
        }
        entry
    }

    fn ensure_valid(&self, checks: &[Value], import: Option<&str>) -> Result<()> {
        let invalid: Vec<_> = checks.iter().filter(|c| c["valid"] != true).collect();
        let Some(first) = invalid.first() else {
            return Ok(());
        };
        let reason = first["errors"][0]
            .as_str()
            .or_else(|| first["warnings"][0].as_str())
            .unwrap_or("validation failed");
        let mut details = json!({});
        let id = first["id"].as_str();
        let index = &first["index"];
        let prefix = if let Some(endpoint) = import {
            details["endpoint"] = json!(endpoint);
            let name = if self.dry {
                "Import dry-run"
            } else {
                "Import payload"
            };
            let label = id.map(|id| format!(" (id: {id})")).unwrap_or_default();
            format!("{name} validation failed: item #{index}{label}")
        } else {
            let label = id.map(|id| format!("/{id}")).unwrap_or_default();
            let action = first["action"].as_str().unwrap();
            let endpoint = first["endpoint"].as_str().unwrap();
            format!("Bulk payload validation failed: op #{index} ({action} {endpoint}{label})")
        };
        details["file"] = json!(self.file);
        details["invalidCount"] = json!(invalid.len());
        details["strictWarnings"] = json!(self.strict);
        details["items"] = json!(invalid);
        Err(Error::invalid(format!("{prefix}: {reason}")).always(details))
    }
}

struct Item {
    source: Option<String>,
    payload: Value,
}

fn import_items(mut input: Value) -> Result<Vec<Item>> {
    let items = if input.is_array() {
        input
    } else if input["contents"].is_array() {
        input["contents"].take()
    } else if input["data"]["contents"].is_array() {
        input["data"]["contents"].take()
    } else if input.is_object() {
        Value::Array(vec![input])
    } else {
        return Err(Error::invalid(
            "Import file must be a JSON object/array with content items.",
        ));
    };
    let Value::Array(items) = items else {
        unreachable!()
    };
    items
        .into_iter()
        .enumerate()
        .map(|(index, mut payload)| {
            let fields = payload.as_object_mut().ok_or_else(|| {
                Error::invalid(format!(
                    "Import item at index {index} must be a JSON object."
                ))
            })?;
            let source = fields
                .shift_remove("id")
                .as_ref()
                .and_then(nonempty)
                .map(|s| s.trim().to_owned());
            Ok(Item { source, payload })
        })
        .collect()
}

fn upsert(ctx: &Ctx, endpoint: &str, id: Option<&str>, payload: &Value) -> Result<(Output, bool)> {
    if let Some(id) = id {
        match client::update_content(ctx, endpoint, id, payload) {
            Ok(output) => return Ok((output, true)),
            Err(e) if e.code == "NOT_FOUND" => {}
            Err(e) => return Err(e),
        }
    }
    Ok((client::create_content(ctx, endpoint, payload)?, false))
}

fn progress_error(mut err: Error, results: Vec<Value>, total: usize) -> Error {
    let completed = results.len();
    if completed > 0 {
        err.recovery = recovery(
            "partial",
            false,
            "verify-state",
            format!(
                "Import stopped after {completed} of {total} records. Inspect details.importProgress, verify which records landed, and resume only with the missing ones; re-running the whole file may duplicate records."
            ),
        );
    }
    if err.visibility != "always" {
        err.visibility = "verbose-only"
    }
    err.always(json!({"importProgress":{"completed":completed,"total":total,"results":results}}))
}

pub(super) fn import(ctx: &Ctx, endpoint: &str) -> Result<Output> {
    let mut batch = Batch::new(ctx)?;
    let items = import_items(read_json(batch.file)?)?;
    let total = items.len();
    let mut checks = vec![];
    let info = if batch.dry || batch.strict {
        let info = batch.requests.track(client::get_api_info(ctx, endpoint)?);
        for (index, item) in items.iter().enumerate() {
            checks.push(batch.check(
                json!({"index":index+1,"id":item.source}),
                &item.payload,
                &info,
            ));
        }
        batch.ensure_valid(&checks, Some(endpoint))?;
        info
    } else if items.is_empty() {
        Value::Null
    } else {
        client::get_api_info(ctx, endpoint)
            .map(|output| output.data)
            .unwrap_or_default()
    };
    let by_id = ctx.has("upsert");
    let mut data = json!({});
    if batch.dry {
        data["dryRun"] = json!(true)
    }
    data["operation"] = json!("content.import");
    data["endpoint"] = json!(endpoint);
    data["file"] = json!(batch.file);
    data["total"] = json!(total);
    data["upsert"] = json!(by_id);
    data["intervalMs"] = json!(batch.interval);
    data["strictWarnings"] = json!(batch.strict);
    if batch.dry {
        data["checked"] = Value::Array(checks);
        return Ok(batch.requests.done(confirm("content.import", data)));
    }
    let mut results = Vec::with_capacity(total);
    let mut updates = 0;
    for (i, item) in items.into_iter().enumerate() {
        let index = i + 1;
        let normalized = schema::normalize_payload(&item.payload, &info);
        let source = item.source.as_deref();
        let (output, updated) = match upsert(ctx, endpoint, source.filter(|_| by_id), &normalized) {
            Ok(result) => result,
            Err(e) => return Err(progress_error(e, results, total)),
        };
        let response = batch.requests.track(output);
        let (action, verb, id) = if updated {
            updates += 1;
            ("update", "Updated", source)
        } else {
            ("create", "Created", nonempty(&response["id"]))
        };
        results.push(json!({"index":index,"action":action,"id":id,"sourceId":source}));
        let label = id.or(source).unwrap_or("(unknown-id)");
        batch.progress(format_args!("[{index}/{total}] {verb}: {label}"));
        batch.wait(index, total);
    }
    data["created"] = json!(total - updates);
    data["updated"] = json!(updates);
    data["results"] = Value::Array(results);
    Ok(batch.requests.done(confirm("content.import", data)))
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
enum Operation {
    Create {
        endpoint: String,
        payload: Value,
    },
    Update {
        endpoint: String,
        id: String,
        payload: Value,
    },
    Delete {
        endpoint: String,
        id: String,
    },
    Status {
        endpoint: String,
        id: String,
        status: String,
    },
}

impl Operation {
    fn parts(&self) -> (&'static str, &str, Option<&str>) {
        match self {
            Self::Create { endpoint, .. } => ("create", endpoint, None),
            Self::Update { endpoint, id, .. } => ("update", endpoint, Some(id)),
            Self::Delete { endpoint, id } => ("delete", endpoint, Some(id)),
            Self::Status { endpoint, id, .. } => ("status", endpoint, Some(id)),
        }
    }

    fn payload(&self) -> Option<&Value> {
        match self {
            Self::Create { payload, .. } | Self::Update { payload, .. } => Some(payload),
            _ => None,
        }
    }

    fn execute(&self, ctx: &Ctx, schemas: &mut HashMap<String, Value>) -> Result<Output> {
        match self {
            Self::Create { endpoint, payload }
            | Self::Update {
                endpoint, payload, ..
            } => {
                let schema = schemas.entry(endpoint.clone()).or_insert_with(|| {
                    client::get_api_info(ctx, endpoint)
                        .map(|output| output.data)
                        .unwrap_or_default()
                });
                let payload = schema::normalize_payload(payload, schema);
                if let Self::Update { id, .. } = self {
                    client::update_content(ctx, endpoint, id, &payload)
                } else {
                    client::create_content(ctx, endpoint, &payload)
                }
            }
            Self::Delete { endpoint, id } => client::delete_content(ctx, endpoint, id),
            Self::Status {
                endpoint,
                id,
                status,
            } => client::patch_content_status(ctx, endpoint, id, status),
        }
    }
}

fn type_issue(path: &str, expected: &str, input: Option<&Value>) -> Value {
    let actual = match input {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::String(_)) => "string",
        Some(Value::Number(_)) => "number",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    };
    json!({"path":path,"message":format!("Invalid input: expected {expected}, received {actual}")})
}

fn extra_keys(issues: &mut Vec<Value>, path: &str, input: &Value, allowed: &[&str]) {
    let extras: Vec<_> = input
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| !allowed.contains(&k.as_str()))
        .map(|k| json!(k).to_string())
        .collect();
    if !extras.is_empty() {
        let suffix = if extras.len() == 1 { "" } else { "s" };
        issues.push(json!({"path":path,"message":format!("Unrecognized key{suffix}: {}",extras.join(", "))}));
    }
}

// Keep the paths and diagnostics of the previous strict discriminated union.
// Collect all structural errors before decoding, including unknown keys.
fn validate_operation(issues: &mut Vec<Value>, index: usize, op: &Value) {
    let path = format!("operations.{index}");
    if !op.is_object() {
        issues.push(type_issue(&path, "object", Some(op)));
        return;
    }
    let keys: &[&str] = match op["action"].as_str() {
        Some("create") => &["action", "endpoint", "payload"],
        Some("update") => &["action", "endpoint", "id", "payload"],
        Some("delete") => &["action", "endpoint", "id"],
        Some("status") => &["action", "endpoint", "id", "status"],
        _ => {
            issues.push(json!({"path":format!("{path}.action"),"message":"Invalid discriminator value. Expected 'create' | 'update' | 'delete' | 'status'"}));
            return;
        }
    };
    for &key in &keys[1..] {
        let field = format!("{path}.{key}");
        let value = &op[key];
        match key {
            "payload" => {
                if !value.is_object() {
                    issues.push(type_issue(&field, "record", op.get(key)))
                }
            }
            "status" => {
                if !matches!(value.as_str(), Some("PUBLISH" | "DRAFT")) {
                    issues.push(json!({"path":field,"message":"Invalid option: expected one of \"PUBLISH\"|\"DRAFT\""}));
                }
            }
            _ if !value.is_string() => issues.push(type_issue(&field, "string", op.get(key))),
            _ if value == "" => issues.push(
                json!({"path":field,"message":"Too small: expected string to have >=1 characters"}),
            ),
            _ => {}
        }
    }
    extra_keys(issues, &path, op, keys);
}

fn operations(mut input: Value) -> Result<Vec<Operation>> {
    let mut issues = vec![];
    if input.is_object() {
        if let Some(ops) = input["operations"].as_array() {
            if ops.is_empty() {
                issues.push(json!({"path":"operations","message":"Too small: expected array to have >=1 items"}))
            }
            for (i, op) in ops.iter().enumerate() {
                validate_operation(&mut issues, i, op)
            }
        } else {
            issues.push(type_issue("operations", "array", input.get("operations")));
        }
        extra_keys(&mut issues, "", &input, &["operations"]);
    } else {
        issues.push(type_issue("", "object", Some(&input)))
    }
    if !issues.is_empty() {
        return Err(Error::invalid("Invalid bulk operation file").details(json!({"issues":issues})));
    }
    Ok(serde_json::from_value(input["operations"].take())?)
}

pub(super) fn bulk(ctx: &Ctx) -> Result<Output> {
    let mut batch = Batch::new(ctx)?;
    let ops = operations(read_json(batch.file)?)?;
    let total = ops.len();
    if ctx.has("continue-on-error") && ctx.has("stop-on-error") {
        return Err(Error::invalid(
            "--continue-on-error and --stop-on-error cannot be used together.",
        ));
    }
    let stop = !ctx.has("continue-on-error");
    let validate = ctx.has("validate-payload") || batch.strict;
    let mut schemas = HashMap::new();
    let mut checks = vec![];
    if validate {
        for (i, op) in ops.iter().enumerate() {
            let Some(payload) = op.payload() else {
                continue;
            };
            let (action, endpoint, id) = op.parts();
            if !schemas.contains_key(endpoint) {
                schemas.insert(
                    endpoint.to_owned(),
                    batch.requests.track(client::get_api_info(ctx, endpoint)?),
                );
            }
            checks.push(batch.check(
                json!({"index":i+1,"action":action,"endpoint":endpoint,"id":id}),
                payload,
                &schemas[endpoint],
            ));
        }
        batch.ensure_valid(&checks, None)?;
    }
    let mut data = json!({});
    if batch.dry {
        data["dryRun"] = json!(true)
    }
    data["operation"] = json!("content.bulk");
    data["file"] = json!(batch.file);
    data["total"] = json!(total);
    data["intervalMs"] = json!(batch.interval);
    data["stopOnError"] = json!(stop);
    data["validatePayload"] = json!(validate);
    data["strictWarnings"] = json!(batch.strict);
    if batch.dry {
        data["checked"] = Value::Array(checks);
        data["operations"] = json!(ops);
        return Ok(batch.requests.done(confirm("content.bulk", data)));
    }
    let mut results = Vec::with_capacity(total);
    let mut failures = vec![];
    let mut succeeded = 0;
    for (i, op) in ops.iter().enumerate() {
        let index = i + 1;
        let (action, endpoint, id) = op.parts();
        let mut result = json!({"index":index,"action":action,"endpoint":endpoint,"id":id});
        if stop && !failures.is_empty() {
            result["status"] = json!("skipped");
            results.push(result);
            continue;
        }
        let label = match id.filter(|v| !v.trim().is_empty()) {
            Some(id) => format!("{action} {endpoint}/{id}"),
            None => format!("{action} {endpoint}"),
        };
        match op.execute(ctx, &mut schemas) {
            Ok(output) => {
                let response = batch.requests.track(output);
                succeeded += 1;
                if id.is_none() {
                    result["id"] = json!(nonempty(&response["id"]))
                }
                result["status"] = json!("succeeded");
                result["data"] = response;
                batch.progress(format_args!("[{index}/{total}] Succeeded: {label}"));
            }
            Err(mut e) => {
                batch.progress(format_args!(
                    "[{index}/{total}] Failed: {label} ({})",
                    e.code
                ));
                result["status"] = json!("failed");
                if e.visibility != "always" {
                    e.visibility = "verbose-only"
                }
                result["error"] = e.to_json(ctx.verbose);
                failures.push(e.recovery);
                if stop {
                    batch.progress("Stopping due to error (--stop-on-error).")
                }
            }
        }
        results.push(result);
        if !stop || failures.is_empty() {
            batch.wait(index, total)
        }
    }
    data["succeeded"] = json!(succeeded);
    data["failed"] = json!(failures.len());
    data["skipped"] = json!(total - succeeded - failures.len());
    if !failures.is_empty() {
        data["recovery"] = aggregate_recovery(succeeded, &failures)
    }
    data["results"] = Value::Array(results);
    Ok(batch
        .requests
        .done(confirm("content.bulk", data))
        .exit(i32::from(!failures.is_empty())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_definitions_round_trip() {
        let file = json!({"operations":[
            {"action":"create","endpoint":"notes","payload":{"title":"a"}},
            {"action":"update","endpoint":"notes","id":"id-1","payload":{"title":"b"}},
            {"action":"delete","endpoint":"notes","id":"id-2"},
            {"action":"status","endpoint":"notes","id":"id-3","status":"PUBLISH"}
        ]});
        assert_eq!(json!(operations(file.clone()).unwrap()), file["operations"]);
    }
    #[test]
    fn invalid_definitions_report_detailed_paths() {
        let err = operations(json!({"operations":[
            {"action":"create","endpoint":"notes"},
            {"action":"status","endpoint":"n","id":"a","status":"draft","x":true},
            {"action":"custom"}
        ]}))
        .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");
        let details = err.details.unwrap();
        let paths = details["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["path"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            paths,
            [
                "operations.0.payload",
                "operations.1.status",
                "operations.1",
                "operations.2.action"
            ]
        );
        assert!(operations(json!({"operations":[]})).is_err());
    }
    #[test]
    fn import_envelopes_and_source_ids() {
        let row = json!({"title":"note","id":"  1  "});
        for input in [
            json!([row]),
            json!({"contents":[row]}),
            json!({"data":{"contents":[row]}}),
            row,
        ] {
            let items = import_items(input).unwrap();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].source.as_deref(), Some("1"));
            assert_eq!(items[0].payload, json!({"title":"note"}));
        }
        assert!(import_items(json!([{}, 1])).is_err());
    }
    #[test]
    fn progress_keeps_first_failure_uncertain_and_hides_cause() {
        let e = Error::http(500, "write failed", json!({"marker":"sensitive"}), false);
        let first = progress_error(e.clone(), vec![], 3).to_json(false);
        assert_eq!(first["outcome"], "unknown");
        assert_eq!(
            first["details"],
            json!({"importProgress":{"completed":0,"total":3,"results":[]}})
        );
        let partial = progress_error(e, vec![json!({"index":1})], 3);
        assert_eq!(partial.recovery["outcome"], "partial");
        assert_eq!(partial.to_json(true)["details"]["marker"], "sensitive");
        assert!(partial.to_json(false)["details"].get("marker").is_none());
    }
}
