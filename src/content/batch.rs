//! Imports and bulk operations validate the full input before any mutation.
//! Partial results include the completed prefix, never a recommendation to replay it.

use super::{Requests, nonempty};
use crate::{
    Error, Output, Result, Written,
    args::{
        Arguments, INTERVAL, Matches, Number, OutputOptions, WriteMode, WriteOperation, endpoint,
        flag, input, interval, strict,
    },
    auth::Session,
    client,
    error::{Kind, Recovery},
    read_json, schema,
    values::{ContentId, Endpoint, PublishStatus, is_dot_segment},
};
use clap::Arg;
use serde_json::{Value, json};
use std::{collections::HashMap, thread::sleep, time::Duration};

/// What `content import` and `content bulk` have in common.
struct Batch<'a> {
    output: &'a OutputOptions,
    operation: WriteOperation,
    mode: WriteMode,
    file: &'a str,
    interval: u64,
    strict: bool,
    requests: Requests,
}
impl<'a> Batch<'a> {
    fn progress(&self, line: impl std::fmt::Display) {
        if !self.output.json {
            eprintln!("{line}")
        }
    }

    /// Ends the command with a report that also says how risky the change is.
    fn done(self, data: Value) -> Written {
        let output = self.requests.done(self.operation.describe(data));
        match self.mode {
            WriteMode::Preview => Written::Preview(output),
            WriteMode::Execute => Written::Done(output),
        }
    }

    fn wait(&self, index: usize, total: usize) {
        if self.interval > 0 && index < total {
            sleep(Duration::from_millis(self.interval))
        }
    }

    fn check(&self, mut entry: Value, payload: &Value, schema: &Value) -> Value {
        let mut validation = schema::validate_fields(payload, schema, entry["action"] == "update");
        let warnings = validation["warnings"]
            .as_array()
            .is_some_and(|v| !v.is_empty());
        entry["valid"] = json!(validation["valid"] == true && !(warnings && self.strict));
        for key in ["errors", "warnings", "issues"] {
            entry[key] = validation[key].take();
        }
        entry
    }

    fn ensure_valid(&self, checks: &[Value], import: Option<&Endpoint>) -> Result<()> {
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
            let name = if self.mode == WriteMode::Preview {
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
    source: Option<ContentId>,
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
            let source = match fields.shift_remove("id") {
                None => None,
                Some(Value::String(id)) if !id.trim().is_empty() && !is_dot_segment(id.trim()) => {
                    Some(ContentId::parse(&id).ok_or_else(|| {
                        Error::invalid(format!(
                            "Invalid id in import item #{}. Remove the whitespace around the id or omit id for a new record.",
                            index + 1
                        ))
                    })?)
                }
                Some(_) => return Err(Error::invalid(format!(
                    "Invalid id in import item #{}. Supply a nonempty string or omit id for a new record.",
                    index + 1
                ))),
            };
            Ok(Item { source, payload })
        })
        .collect()
}

fn upsert(
    session: &Session,
    mode: WriteMode,
    endpoint: &Endpoint,
    id: Option<&ContentId>,
    payload: &Value,
) -> Result<(Output, bool)> {
    if let Some(id) = id {
        match client::update_content(session, mode, endpoint, id, payload) {
            Ok(output) => return Ok((output, true)),
            Err(e) if e.kind() == Kind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok((
        client::create_content(session, mode, endpoint, payload)?,
        false,
    ))
}

fn progress_error(mut err: Error, results: Vec<Value>, total: usize) -> Error {
    let completed = results.len();
    if completed > 0 {
        err = err.partial(format!(
            "Import stopped after {completed} of {total} records. Inspect details.importProgress, verify which records landed, and resume only with the missing ones; re-running the whole file may duplicate records."
        ));
    }
    err.hide_api_details()
        .always(json!({"importProgress":{"completed":completed,"total":total,"results":results}}))
}

pub(crate) struct Import {
    pub mode: WriteMode,
    pub endpoint: Endpoint,
    pub file: String,
    pub upsert: bool,
    pub interval: Number,
    pub strict: bool,
}

impl Arguments for Import {
    fn define() -> Vec<Arg> {
        vec![
            endpoint(),
            input(),
            flag(
                "upsert",
                "Update by ID or create with a new ID if missing. Replays can duplicate records",
            ),
            interval(),
            strict(),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            endpoint: m.endpoint(),
            file: m.required("file"),
            upsert: m.flag("upsert"),
            interval: m.number(INTERVAL),
            strict: m.flag("strict-warnings"),
        })
    }
}

pub(crate) fn import(session: &Session, output: &OutputOptions, args: &Import) -> Result<Written> {
    let endpoint = &args.endpoint;
    let mut batch = Batch {
        output,
        operation: WriteOperation::ContentImport,
        mode: args.mode,
        file: &args.file,
        interval: args.interval.get()?.unwrap_or(0),
        strict: args.strict,
        requests: Requests::default(),
    };
    let items = import_items(read_json(batch.file)?)?;
    let total = items.len();
    let by_id = args.upsert;
    let mut checks = vec![];
    let info = batch
        .requests
        .track(client::get_api_info(session, endpoint)?);
    for (index, item) in items.iter().enumerate() {
        let action = if by_id && item.source.is_some() {
            "update-or-create"
        } else {
            "create"
        };
        checks.push(batch.check(
            json!({"index":index+1,"id":item.source,"action":action}),
            &item.payload,
            &info,
        ));
    }
    batch.ensure_valid(&checks, Some(endpoint))?;
    let preview = batch.mode == WriteMode::Preview;
    let mut data = json!({});
    if preview {
        data["dryRun"] = json!(true)
    }
    data["operation"] = json!(batch.operation.name());
    data["endpoint"] = json!(endpoint);
    data["file"] = json!(batch.file);
    data["total"] = json!(total);
    data["upsert"] = json!(by_id);
    data["intervalMs"] = json!(batch.interval);
    data["strictWarnings"] = json!(batch.strict);
    if preview {
        data["checked"] = Value::Array(checks);
        return Ok(batch.done(data));
    }
    let mut results = Vec::with_capacity(total);
    let mut updates = 0;
    for (i, item) in items.into_iter().enumerate() {
        let index = i + 1;
        let normalized = schema::normalize_payload(&item.payload, &info);
        let (output, updated) = match upsert(
            session,
            batch.mode,
            endpoint,
            item.source.as_ref().filter(|_| by_id),
            &normalized,
        ) {
            Ok(result) => result,
            Err(e) => return Err(progress_error(e, results, total)),
        };
        let source = item.source.as_ref().map(ContentId::as_str);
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
    Ok(batch.done(data))
}

/// One entry of a bulk file as written. Its names are checked by `Change::new`.
#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Entry {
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

/// A bulk entry whose endpoint, ID and status have been checked.
#[derive(Debug, serde::Serialize)]
#[serde(tag = "action", rename_all = "lowercase")]
enum Change {
    Create {
        endpoint: Endpoint,
        payload: Value,
    },
    Update {
        endpoint: Endpoint,
        id: ContentId,
        payload: Value,
    },
    Delete {
        endpoint: Endpoint,
        id: ContentId,
    },
    Status {
        endpoint: Endpoint,
        id: ContentId,
        status: PublishStatus,
    },
}

impl Change {
    /// Reports every problem of one entry under `path`, in field order.
    fn new(entry: Entry, path: &str, issues: &mut Vec<Value>) -> Option<Self> {
        let known = issues.len();
        let mut issue = |field: &str, message: &str| {
            issues.push(json!({"path":format!("{path}.{field}"),"message":message}))
        };
        let (name, id, payload, status) = match &entry {
            Entry::Create { endpoint, payload } => (endpoint, None, Some(payload), None),
            Entry::Update {
                endpoint,
                id,
                payload,
            } => (endpoint, Some(id), Some(payload), None),
            Entry::Delete { endpoint, id } => (endpoint, Some(id), None, None),
            Entry::Status {
                endpoint,
                id,
                status,
            } => (endpoint, Some(id), None, Some(status)),
        };
        let endpoint = Endpoint::parse(name).filter(|_| !is_dot_segment(name));
        if endpoint.is_none() {
            issue("endpoint", "Supply a valid identifier.");
        }
        let id = match id {
            None => None,
            Some(id) if id.trim().is_empty() || is_dot_segment(id) => {
                issue("id", "Supply a valid identifier.");
                None
            }
            Some(id) => {
                let id = ContentId::parse(id);
                if id.is_none() {
                    issue("id", "Remove the whitespace around the identifier.");
                }
                id
            }
        };
        if payload.is_some_and(|v| !v.is_object()) {
            issue("payload", "Expected a JSON object.");
        }
        let status = status.and_then(|status| {
            let status = PublishStatus::parse(status);
            if status.is_none() {
                issue("status", "Use PUBLISH or DRAFT.");
            }
            status
        });
        if issues.len() != known {
            return None;
        }
        let endpoint = endpoint?;
        Some(match entry {
            Entry::Create { payload, .. } => Self::Create { endpoint, payload },
            Entry::Update { payload, .. } => Self::Update {
                endpoint,
                id: id?,
                payload,
            },
            Entry::Delete { .. } => Self::Delete { endpoint, id: id? },
            Entry::Status { .. } => Self::Status {
                endpoint,
                id: id?,
                status: status?,
            },
        })
    }

    fn parts(&self) -> (&'static str, &Endpoint, Option<&ContentId>) {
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
            Self::Delete { .. } | Self::Status { .. } => None,
        }
    }

    fn execute(
        &self,
        session: &Session,
        mode: WriteMode,
        schemas: &mut HashMap<String, Value>,
    ) -> Result<Output> {
        let mut normalized = |endpoint: &Endpoint, payload: &Value| {
            let schema = schemas.entry(endpoint.to_string()).or_insert_with(|| {
                client::get_api_info(session, endpoint)
                    .map(|output| output.data)
                    .unwrap_or_default()
            });
            schema::normalize_payload(payload, schema)
        };
        match self {
            Self::Create { endpoint, payload } => {
                client::create_content(session, mode, endpoint, &normalized(endpoint, payload))
            }
            Self::Update {
                endpoint,
                id,
                payload,
            } => {
                client::update_content(session, mode, endpoint, id, &normalized(endpoint, payload))
            }
            Self::Delete { endpoint, id } => client::delete_content(session, mode, endpoint, id),
            Self::Status {
                endpoint,
                id,
                status,
            } => client::patch_content_status(session, mode, endpoint, id, *status),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BulkFile {
    operations: Vec<Value>,
}

fn operations(input: Value) -> Result<Vec<Change>> {
    let file: BulkFile = serde_json::from_value(input)
        .map_err(|e| Error::invalid(format!("Invalid bulk file: {e}")))?;
    if file.operations.is_empty() {
        return Err(Error::invalid("Provide at least one operation."));
    }
    let mut issues = Vec::new();
    let mut changes = Vec::with_capacity(file.operations.len());
    for (index, raw) in file.operations.into_iter().enumerate() {
        let path = format!("operations.{index}");
        match serde_json::from_value(raw) {
            Ok(entry) => changes.extend(Change::new(entry, &path, &mut issues)),
            Err(e) => issues.push(json!({"path":path,"message":e.to_string()})),
        }
    }
    if !issues.is_empty() {
        return Err(Error::invalid("Invalid bulk operation file").always(json!({"issues":issues})));
    }
    Ok(changes)
}

pub(crate) struct Bulk {
    pub mode: WriteMode,
    pub file: String,
    pub interval: Number,
    pub continue_on_error: bool,
    pub validate_payload: bool,
    pub strict: bool,
}

impl Arguments for Bulk {
    fn define() -> Vec<Arg> {
        vec![
            input(),
            interval(),
            flag(
                "continue-on-error",
                "Continue after a failed operation (default is to stop)",
            ),
            flag(
                "validate-payload",
                "Validate payloads against their schemas",
            ),
            strict(),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            file: m.required("file"),
            interval: m.number(INTERVAL),
            continue_on_error: m.flag("continue-on-error"),
            validate_payload: m.flag("validate-payload"),
            strict: m.flag("strict-warnings"),
        })
    }
}

pub(crate) fn bulk(session: &Session, output: &OutputOptions, args: &Bulk) -> Result<Written> {
    let mut batch = Batch {
        output,
        operation: WriteOperation::ContentBulk,
        mode: args.mode,
        file: &args.file,
        interval: args.interval.get()?.unwrap_or(0),
        strict: args.strict,
        requests: Requests::default(),
    };
    let ops = operations(read_json(batch.file)?)?;
    let total = ops.len();
    let stop = !args.continue_on_error;
    let validate = args.validate_payload || batch.strict;
    let mut schemas = HashMap::new();
    let mut checks = vec![];
    if validate {
        for (i, op) in ops.iter().enumerate() {
            let Some(payload) = op.payload() else {
                continue;
            };
            let (action, endpoint, id) = op.parts();
            if !schemas.contains_key(endpoint.as_str()) {
                schemas.insert(
                    endpoint.to_string(),
                    batch
                        .requests
                        .track(client::get_api_info(session, endpoint)?),
                );
            }
            checks.push(batch.check(
                json!({"index":i+1,"action":action,"endpoint":endpoint,"id":id}),
                payload,
                &schemas[endpoint.as_str()],
            ));
        }
        batch.ensure_valid(&checks, None)?;
    }
    let preview = batch.mode == WriteMode::Preview;
    let mut data = json!({});
    if preview {
        data["dryRun"] = json!(true)
    }
    data["operation"] = json!(batch.operation.name());
    data["file"] = json!(batch.file);
    data["total"] = json!(total);
    data["intervalMs"] = json!(batch.interval);
    data["stopOnError"] = json!(stop);
    data["validatePayload"] = json!(validate);
    data["strictWarnings"] = json!(batch.strict);
    if preview {
        data["checked"] = Value::Array(checks);
        data["operations"] = json!(ops);
        return Ok(batch.done(data));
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
        let label = match id {
            Some(id) => format!("{action} {endpoint}/{id}"),
            None => format!("{action} {endpoint}"),
        };
        match op.execute(session, batch.mode, &mut schemas) {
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
            Err(e) => {
                batch.progress(format_args!(
                    "[{index}/{total}] Failed: {label} ({})",
                    e.kind()
                ));
                result["status"] = json!("failed");
                let e = e.hide_api_details();
                result["error"] = e.to_json(output.verbose);
                failures.push(e.recovery().clone());
                if stop {
                    batch.progress("Stopped at the first error.")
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
    let verdict = (!failures.is_empty()).then(|| Recovery::batch(succeeded, &failures));
    if let Some(verdict) = &verdict {
        data["recovery"] = verdict.to_json()
    }
    data["results"] = Value::Array(results);
    match verdict {
        None => Ok(batch.done(data)),
        Some(verdict) => Err(Error::bulk_failed(
            format!(
                "{} of {total} operations failed. Inspect the results before resuming.",
                failures.len()
            ),
            verdict,
        )
        .always(batch.operation.describe(data))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Access;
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
            {"action":"custom"},
            {"action":"create","endpoint":" ","payload":[]},
            {"action":"status","endpoint":"notes","id":"a","status":"draft"}
        ]}))
        .unwrap_err();
        assert_eq!(err.kind(), Kind::InvalidInput);
        let details = &err.to_json(false)["details"];
        let paths = details["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["path"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            paths,
            [
                "operations.0",
                "operations.1",
                "operations.2",
                "operations.3.endpoint",
                "operations.3.payload",
                "operations.4.status"
            ]
        );
        assert!(operations(json!({"operations":[]})).is_err());
    }
    #[test]
    fn import_envelopes_and_source_ids() {
        let row = json!({"title":"note","id":"1"});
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
        for id in [json!(" 1"), json!("1 "), json!(""), json!(".."), json!(1)] {
            assert!(import_items(json!([{"id":id}])).is_err(), "{id}");
        }
    }
    #[test]
    fn progress_keeps_first_failure_uncertain_and_hides_cause() {
        let e = Error::http(
            500,
            "write failed",
            json!({"marker":"sensitive"}),
            Access::Write,
        );
        let first = progress_error(e.clone(), vec![], 3).to_json(false);
        assert_eq!(first["outcome"], "unknown");
        assert_eq!(
            first["details"],
            json!({"importProgress":{"completed":0,"total":3,"results":[]}})
        );
        let partial = progress_error(e, vec![json!({"index":1})], 3);
        assert_eq!(partial.to_json(false)["outcome"], "partial");
        assert_eq!(partial.to_json(true)["details"]["marker"], "sensitive");
        assert!(partial.to_json(false)["details"].get("marker").is_none());
    }
}
