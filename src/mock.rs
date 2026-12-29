//! The file-backed test store (`MICROCMS_CONTENT_MOCK_FILE`). It answers
//! requests from a JSON file. Failures are consumed in request order.
use crate::{
    Error, Output, Result,
    error::{Access, merge},
    schema,
    values::{ContentId, Endpoint},
};
use serde_json::{Value, json};
use std::fs;

/// A request that the store can answer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op<'a> {
    Apis,
    Info(&'a Endpoint),
    List(&'a Endpoint),
    Get(&'a Endpoint, &'a ContentId),
    Create(&'a Endpoint),
    Update(&'a Endpoint, &'a ContentId),
    Delete(&'a Endpoint, &'a ContentId),
    Status(&'a Endpoint, &'a ContentId),
}

impl<'a> Op<'a> {
    /// The name that a `failures` entry of the store uses for the request.
    fn name(self) -> &'static str {
        match self {
            Self::Apis => "apis",
            Self::Info(_) => "info",
            Self::List(_) => "list",
            Self::Get(..) => "get",
            Self::Create(_) => "create",
            Self::Update(..) => "update",
            Self::Delete(..) => "delete",
            Self::Status(..) => "status",
        }
    }

    /// Whether the request carries a record, which the store checks against
    /// the schema.
    fn sends_record(self) -> bool {
        match self {
            Self::Create(_) | Self::Update(..) => true,
            Self::Apis
            | Self::Info(_)
            | Self::List(_)
            | Self::Get(..)
            | Self::Delete(..)
            | Self::Status(..) => false,
        }
    }

    fn endpoint(self) -> &'a str {
        match self {
            Self::Apis => "",
            Self::Info(endpoint) | Self::List(endpoint) | Self::Create(endpoint) => endpoint,
            Self::Get(endpoint, _)
            | Self::Update(endpoint, _)
            | Self::Delete(endpoint, _)
            | Self::Status(endpoint, _) => endpoint,
        }
    }

    fn id(self) -> Option<&'a str> {
        match self {
            Self::Apis | Self::Info(_) | Self::List(_) | Self::Create(_) => None,
            Self::Get(_, id) | Self::Update(_, id) | Self::Delete(_, id) | Self::Status(_, id) => {
                Some(id)
            }
        }
    }
}

fn load(path: &str, verbose: bool) -> Value {
    let mut store = json!({"nextId":1,"endpoints":{},"schemas":{},"drafts":{},"failures":[]});
    match fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
    {
        Some(mut raw) => {
            for key in ["nextId", "endpoints", "schemas", "drafts", "failures"] {
                if std::mem::discriminant(&raw[key]) == std::mem::discriminant(&store[key]) {
                    store[key] = raw[key].take()
                }
            }
        }
        None if verbose => {
            eprintln!("[client] failed to read mock store {path}; using empty fallback store")
        }
        None => {}
    }
    store
}
fn save(path: &str, v: &Value) -> Result<()> {
    fs::write(path, serde_json::to_vec_pretty(v)?)?;
    Ok(())
}
fn inject(store: &mut Value, path: &str, op: Op, details: &Value) -> Result<()> {
    let (ep, id) = (op.endpoint(), op.id());
    let failures = store["failures"].as_array_mut().unwrap();
    let Some(index) = failures.iter().position(|f| {
        f["operation"] == op.name()
            && f.get("endpoint").is_none_or(|e| e == ep)
            && f.get("contentId").is_none_or(|i| i.as_str() == id)
    }) else {
        return Ok(());
    };
    let f = &mut failures[index];
    let skip = f["skip"].as_u64().unwrap_or(0);
    if skip > 0 {
        f["skip"] = json!(skip - 1);
        return save(path, store);
    }
    let err = Error::http(
        f["status"].as_u64().unwrap_or(500) as u16,
        f["message"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("mock {} failure", op.name())),
        f.get("details").unwrap_or(details).clone(),
        match op {
            Op::Get(..) => Access::Read,
            Op::Apis
            | Op::Info(_)
            | Op::List(_)
            | Op::Create(_)
            | Op::Update(..)
            | Op::Delete(..)
            | Op::Status(..) => Access::Write,
        },
    );
    let count = f["times"].as_u64().unwrap_or(1);
    if count > 1 {
        f["times"] = json!(count - 1)
    } else {
        failures.remove(index);
    }
    save(path, store)?;
    Err(err)
}
fn object(id: &str, payload: &Value) -> Value {
    let mut v = json!({"id":id});
    merge(&mut v, payload);
    v
}
pub fn run(path: &str, op: Op, query: &Value, body: &Value, verbose: bool) -> Result<Output> {
    let mut store = load(path, verbose);
    let ep = op.endpoint();
    let id = op.id();
    let mut details = json!({"endpoint":ep});
    if let Some(id) = id {
        details["contentId"] = json!(id)
    }
    inject(&mut store, path, op, &details)?;
    let id = id.unwrap_or_default();
    let records = &store["endpoints"][ep];
    let schema = &store["schemas"][ep];
    if op.sends_record() {
        for f in schema::fields(schema) {
            let Some(k) = f["fieldId"].as_str() else {
                continue;
            };
            let Some(v) = body.get(k) else { continue };
            if schema::kind(&f["kind"]) != "select" {
                continue;
            }
            details["field"] = json!(k);
            let Some(a) = v.as_array() else {
                return Err(Error::http(
                    400,
                    "mock select payload must be an array",
                    details,
                    Access::Write,
                ));
            };
            if !schema::multiple(f) && a.len() > 1 {
                return Err(Error::http(
                    400,
                    "mock single select payload must contain at most one value",
                    details,
                    Access::Write,
                ));
            }
        }
    }
    let missing = |details| Error::http(404, "mock content not found", details, Access::Write);
    let data = match op {
        Op::Apis => {
            let mut eps: Vec<_> = ["endpoints", "schemas", "drafts"]
                .into_iter()
                .flat_map(|k| store[k].as_object().unwrap().keys())
                .collect();
            eps.sort();
            eps.dedup();
            json!({"contents":eps.iter().map(|e|json!({"endpoint":e})).collect::<Vec<_>>(),"totalCount":eps.len()})
        }
        Op::Info(_) => {
            if let Some(status) = schema["__mockErrorStatus"].as_u64() {
                return Err(Error::http(
                    status as u16,
                    "mock schema error",
                    details,
                    Access::Write,
                ));
            }
            if schema.is_object() {
                schema.clone()
            } else {
                let Some(items) = records.as_object() else {
                    return Err(Error::http(
                        404,
                        "mock api not found",
                        details,
                        Access::Read,
                    ));
                };
                let fields: Vec<_> = items
                    .values()
                    .next()
                    .and_then(|v| v.as_object())
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| {
                        let kind = match v {
                            Value::Number(_) => "number",
                            Value::Bool(_) => "boolean",
                            Value::Array(_) => "array",
                            Value::Object(_) => "object",
                            _ => "text",
                        };
                        json!({"fieldId":k,"kind":kind})
                    })
                    .collect();
                json!({"endpoint":ep,"apiFields":fields})
            }
        }
        Op::List(_) => {
            let num = |k: &str, default| {
                query[k]
                    .as_u64()
                    .or_else(|| query[k].as_str()?.parse().ok())
                    .unwrap_or(default) as usize
            };
            let limit = num("limit", 10);
            let offset = num("offset", 0);
            let items: Vec<_> = records.as_object().into_iter().flatten().collect();
            let contents: Vec<_> = items
                .iter()
                .skip(offset)
                .take(limit)
                .map(|(id, v)| object(id, v))
                .collect();
            json!({"contents":contents,"totalCount":items.len(),"offset":offset,"limit":limit})
        }
        Op::Get(..) => {
            let record = if let Some(key) = query["draftKey"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                store["drafts"][ep][id].get(key).ok_or_else(|| {
                    Error::http(404, "mock draft content not found", details, Access::Read)
                })?
            } else {
                records.get(id).ok_or_else(|| {
                    Error::http(404, "mock content not found", details, Access::Read)
                })?
            };
            object(id, record)
        }
        Op::Create(_) => {
            let n = store["nextId"].as_u64().unwrap_or(1);
            let id = format!("mock-created-{n}");
            store["nextId"] = json!(n + 1);
            store["endpoints"][ep][&id] = body.clone();
            save(path, &store)?;
            object(&id, body)
        }
        Op::Update(..) => {
            if records.get(id).is_none() {
                return Err(missing(details));
            }
            merge(&mut store["endpoints"][ep][id], body);
            save(path, &store)?;
            json!({"id":id})
        }
        Op::Status(..) => {
            if records.get(id).is_none() {
                return Err(missing(details));
            }
            store["endpoints"][ep][id]["_status"] = body["status"][0].clone();
            save(path, &store)?;
            json!({"id":id,"status":body["status"]})
        }
        Op::Delete(..) => {
            if records.get(id).is_none() {
                return Err(missing(details));
            }
            let records = store["endpoints"][ep].as_object_mut().unwrap();
            records.shift_remove(id);
            save(path, &store)?;
            json!({"id":id,"deleted":true})
        }
    };
    Ok(Output::with_id(data, Some("mock-file-request".into())))
}
