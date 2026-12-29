//! File-backed simulator. Failures are consumed in request order.
use crate::{
    Error, Output, Result,
    error::{Access, merge},
    schema,
};
use serde_json::{Value, json};
use std::fs;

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
fn inject(
    store: &mut Value,
    path: &str,
    op: &str,
    ep: &str,
    id: Option<&str>,
    details: &Value,
) -> Result<()> {
    let failures = store["failures"].as_array_mut().unwrap();
    let Some(index) = failures.iter().position(|f| {
        f["operation"] == op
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
            .unwrap_or_else(|| format!("mock {op} failure")),
        f.get("details").unwrap_or(details).clone(),
        if op == "get" {
            Access::Read
        } else {
            Access::Write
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
pub fn run(
    path: &str,
    op: &str,
    parts: &[&str],
    query: &Value,
    body: &Value,
    verbose: bool,
) -> Result<Output> {
    let mut store = load(path, verbose);
    let ep = parts.first().copied().unwrap_or_default();
    let id = parts.get(1).copied();
    let mut details = json!({"endpoint":ep});
    if let Some(id) = id {
        details["contentId"] = json!(id)
    }
    inject(&mut store, path, op, ep, id, &details)?;
    let id = id.unwrap_or_default();
    let records = &store["endpoints"][ep];
    let schema = &store["schemas"][ep];
    if matches!(op, "create" | "update") {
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
    let data = match op {
        "apis" => {
            let mut eps: Vec<_> = ["endpoints", "schemas", "drafts"]
                .into_iter()
                .flat_map(|k| store[k].as_object().unwrap().keys())
                .collect();
            eps.sort();
            eps.dedup();
            json!({"contents":eps.iter().map(|e|json!({"endpoint":e})).collect::<Vec<_>>(),"totalCount":eps.len()})
        }
        "info" => {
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
        "list" => {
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
        "get" => {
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
        "create" => {
            let n = store["nextId"].as_u64().unwrap_or(1);
            let id = format!("mock-created-{n}");
            store["nextId"] = json!(n + 1);
            store["endpoints"][ep][&id] = body.clone();
            save(path, &store)?;
            object(&id, body)
        }
        _ => {
            if records.get(id).is_none() {
                return Err(Error::http(
                    404,
                    "mock content not found",
                    details,
                    Access::Write,
                ));
            }
            let mut data = json!({"id":id});
            let target = &mut store["endpoints"][ep];
            match op {
                "update" => merge(&mut target[id], body),
                "status" => {
                    target[id]["_status"] = body["status"][0].clone();
                    data["status"] = body["status"].clone()
                }
                "delete" => {
                    target.as_object_mut().unwrap().shift_remove(id);
                    data["deleted"] = json!(true)
                }
                _ => return Err(Error::invalid("Unsupported mock operation")),
            }
            save(path, &store)?;
            data
        }
    };
    Ok(Output::with_id(data, Some("mock-file-request".into())))
}
