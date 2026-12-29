//! API discovery, reusable schema exports, and offline schema operations.
mod convert;
mod create;
mod diagram;
mod diff;
mod fields;
mod graph;
mod html;
mod types;
mod validation;

use crate::{Ctx, Error, Output, Result, client, confirm, now, read_json, values::Endpoint};
use fields::{array, string};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::path::Path;

pub use diagram::diagram_model;
pub use fields::{allowed, fields, kind, multiple, normalize_payload};
pub use validation::validate_payload;
pub(crate) use validation::{failure_summary, validate_fields};

pub fn run(ctx: &Ctx) -> Result<Output> {
    let endpoint =
        || Endpoint::parse(&ctx.args[0]).expect("the parser requires a non-blank endpoint");
    match ctx.path.as_str() {
        "api create" => create_api(ctx),
        "api list" => client::list_apis(ctx),
        "api info" | "api schema inspect" => client::get_api_info(ctx, &endpoint()),
        "api schema export" => export_api(ctx, &endpoint()),
        "schema pull" => pull(ctx),
        "schema diff" => compare(ctx),
        "schema relations" | "schema diagram" => diagram::run(ctx),
        "types generate" | "types sync" => types::run(ctx),
        "validate" => validate(ctx, &endpoint()),
        _ => Err(Error::invalid("Unknown schema command")),
    }
}

fn save(path: &str, data: impl AsRef<[u8]>) -> Result<()> {
    crate::files::write(Path::new(path), data)
}

fn save_json(path: &str, data: &Value) -> Result<()> {
    crate::files::write_json(Path::new(path), data)
}

fn create_api(ctx: &Ctx) -> Result<Output> {
    let file = ctx.get("file").unwrap_or_default();
    let payload = create::payload(
        read_json(file)?,
        ctx.get("name"),
        ctx.get("endpoint"),
        ctx.get("type"),
    )?;
    let allow = ctx.has("allow-additional-charge");
    if !ctx.has("execute") {
        return Ok(Output::new(confirm(
            "api.create",
            json!({
                "dryRun":true,"operation":"api.create","file":file,"payload":payload,"allowAdditionalCharge":allow
            }),
        )));
    }
    client::create_api(ctx, &payload, allow)
}

fn export_api(ctx: &Ctx, endpoint: &Endpoint) -> Result<Output> {
    let response = client::get_api_info(ctx, endpoint)?;
    let default = format!("{endpoint}-api-schema.json");
    let out = ctx.get("out").unwrap_or(&default);
    save_json(out, &response.data)?;
    Ok(Output::with_id(
        json!({
            "out":out,"format":"api-export","endpointCount":1,"endpoints":[endpoint],
            "canonicalCommand":format!("microcms schema pull --format api-export --endpoints {endpoint} --out {out} --json")
        }),
        response.request_id,
    ))
}

fn validate(ctx: &Ctx, endpoint: &Endpoint) -> Result<Output> {
    let payload = read_json(ctx.get("file").unwrap_or_default())?;
    if !payload.is_object() {
        return Err(Error::invalid("Payload must be a JSON object"));
    }
    let api = client::get_api_info(ctx, endpoint)?;
    let mut result = validate_payload(&payload, &api.data);
    let strict = ctx.has("strict-warnings");
    if result["valid"] != true || strict && !array(&result["warnings"]).is_empty() {
        let summary = validation::failure_summary(&result, strict);
        result["strictWarnings"] = json!(strict);
        return Err(Error::invalid(format!("Payload validation failed: {summary}")).always(result));
    }
    let mut data = json!({"endpoint":endpoint});
    data.as_object_mut()
        .unwrap()
        .extend(result.as_object().unwrap().clone());
    Ok(Output::with_id(data, api.request_id))
}

fn endpoint_name(item: &Value) -> Option<&str> {
    ["endpoint", "apiId", "id"]
        .iter()
        .find_map(|k| string(&item[k]))
}

pub fn api_entries(data: &Value) -> Vec<Value> {
    let items = data.as_array().or_else(|| {
        ["contents", "apis", "items"]
            .iter()
            .find_map(|k| data[k].as_array())
    });
    // Keep insertion order for distinct names that compare equal in the locale.
    let mut by_id = IndexMap::new();
    for item in items.into_iter().flatten() {
        let Some(endpoint) = endpoint_name(item) else {
            continue;
        };
        let mut entry = json!({"endpoint":endpoint});
        for key in ["name", "type"] {
            if let Some(s) = string(&item[key]) {
                entry[key] = json!(s);
            }
        }
        by_id.insert(endpoint, entry);
    }
    let mut entries: Vec<_> = by_id.into_iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    entries.into_iter().map(|(_, v)| v).collect()
}

pub fn api_endpoints(data: &Value) -> Vec<Endpoint> {
    api_entries(data)
        .iter()
        .filter_map(|item| Endpoint::parse(string(&item["endpoint"])?))
        .collect()
}

/// Type generation and full diffs accept legacy single schemas and arrays.
/// Relation analysis requires a validated bundle and cannot silently skip data.
fn normalize_schemas(input: &Value) -> Vec<(&str, &Value)> {
    let mut entries = IndexMap::new();
    for item in array(&input["apis"]) {
        if let Some(id) = string(&item["endpoint"]) {
            entries.insert(
                id,
                if item["api"].is_null() {
                    item
                } else {
                    &item["api"]
                },
            );
        }
    }
    if entries.is_empty() {
        for item in array(input).iter().chain(std::iter::once(input)) {
            if let Some(id) = endpoint_name(item) {
                entries.insert(id, item);
            }
        }
    }
    let mut schemas: Vec<_> = entries.into_iter().collect();
    schemas.sort_by(|a, b| a.0.cmp(b.0));
    schemas
}

fn selected(ctx: &Ctx) -> Vec<Endpoint> {
    Endpoint::list(ctx.get("endpoints").unwrap_or_default())
}

struct Bundle {
    apis: Vec<Value>,
    service_domain: Option<String>,
    request_id: Option<String>,
}

impl Bundle {
    fn encode(&self) -> Value {
        json!({"version":"schema/v1","pulledAt":now(),"serviceDomain":self.service_domain,"apis":self.apis})
    }

    fn parse(input: &Value, selection: &[Endpoint]) -> Result<Self> {
        let invalid = || Error::invalid("Expected a non-empty microcms bundle from schema pull.");
        let domain = &input["serviceDomain"];
        if !domain.is_null() && !domain.is_string() {
            return Err(invalid());
        }
        let mut entries = IndexMap::new();
        for entry in array(&input["apis"]) {
            let id = string(&entry["endpoint"]).ok_or_else(invalid)?;
            let fields = entry["api"]["apiFields"].as_array().ok_or_else(invalid)?;
            if fields
                .iter()
                .any(|field| field["fieldId"].as_str().is_none_or(|s| s.is_empty()))
            {
                return Err(invalid());
            }
            let mut item = json!({"endpoint":id});
            for key in ["name", "type"] {
                if let Some(value) = entry.get(key) {
                    if !value.is_string() {
                        return Err(invalid());
                    }
                    item[key] = value.clone();
                }
            }
            item["api"] = entry["api"].clone();
            if entries.insert(id, item).is_some() {
                return Err(Error::invalid("Duplicate endpoint in schema bundle."));
            }
        }
        if entries.is_empty() {
            return Err(invalid());
        }
        let apis = if selection.is_empty() {
            entries.into_values().collect()
        } else {
            selection
                .iter()
                .map(|id| {
                    entries.swap_remove(id.as_str()).ok_or_else(|| {
                        Error::invalid(format!("Endpoint missing from bundle: {id}"))
                    })
                })
                .collect::<Result<_>>()?
        };
        Ok(Self {
            apis,
            service_domain: domain.as_str().map(str::to_owned),
            request_id: None,
        })
    }

    fn load(ctx: &Ctx, selection: &[Endpoint]) -> Result<Self> {
        if let Some(file) = ctx.get("schema").filter(|s| !s.is_empty()) {
            return Self::parse(&read_json(file)?, selection);
        }
        Self::fetch(ctx, selection)
    }

    fn fetch(ctx: &Ctx, selection: &[Endpoint]) -> Result<Self> {
        let types = ctx.path.starts_with("types ");
        let mut request_id = None;
        let mut apis: Vec<(Endpoint, Value)> = if selection.is_empty() {
            let list = client::list_apis(ctx).map_err(|mut err| {
                if !types {
                    err.message = format!("Could not list APIs to discover endpoints: {} This command reads schemas through the Management API. Use an API key with Management API access, or pass --endpoints.",err.message);
                }
                err
            })?;
            request_id = list.request_id;
            api_entries(&list.data)
                .into_iter()
                .filter_map(|entry| Some((Endpoint::parse(entry["endpoint"].as_str()?)?, entry)))
                .collect()
        } else {
            selection
                .iter()
                .map(|id| (id.clone(), json!({"endpoint":id})))
                .collect()
        };
        if apis.is_empty() {
            let tip = if ctx.path == "types generate" {
                "provide --schema"
            } else {
                "check API permissions"
            };
            return Err(Error::invalid(format!(
                "No endpoints were found. Specify --endpoints or {tip}."
            )));
        }
        for (endpoint, entry) in &mut apis {
            let info = client::get_api_info(ctx, endpoint).map_err(|mut err| {
                if !types {
                    err.message = format!("Could not fetch the schema for \"{endpoint}\": {} This command needs the schema of every included endpoint. Use an API key with Management API access.", err.message);
                }
                err
            })?;
            if types {
                *entry = json!({"endpoint":endpoint});
            }
            entry["api"] = info.data;
            request_id = info.request_id.or(request_id);
        }
        Ok(Self {
            apis: apis.into_iter().map(|(_, entry)| entry).collect(),
            service_domain: ctx.service_domain.clone(),
            request_id,
        })
    }
}

fn pull(ctx: &Ctx) -> Result<Output> {
    let format = ctx.get("format").unwrap_or("microcms");
    if !matches!(format, "microcms" | "json-schema" | "api-export") {
        return Err(Error::invalid(format!(
            "Unknown format: \"{format}\". Use \"microcms\", \"json-schema\", or \"api-export\"."
        )));
    }
    let bundle = Bundle::fetch(ctx, &selected(ctx))?;
    let out = ctx.get("out").unwrap_or("microcms-schema.json");
    let apis = &bundle.apis;
    match format {
        "json-schema" => save_json(out, &convert::convert(apis, ctx.has("include-extensions"))?)?,
        "api-export" if apis.len() == 1 => save_json(out, &apis[0]["api"])?,
        "api-export" => {
            return Err(Error::invalid(
                "Format \"api-export\" requires exactly one endpoint. Specify a single endpoint via --endpoints or use `microcms api schema export <endpoint>`.",
            ));
        }
        _ => save_json(out, &bundle.encode())?,
    }
    let endpoints: Vec<_> = apis.iter().map(|v| &v["endpoint"]).collect();
    Ok(Output::with_id(
        json!({"out":out,"format":format,"endpointCount":apis.len(),"endpoints":endpoints}),
        bundle.request_id,
    ))
}

fn compare(ctx: &Ctx) -> Result<Output> {
    let path = ctx.get("baseline").unwrap_or_default();
    let baseline = read_json(path)?;
    let current = Bundle::load(ctx, &[])?;
    let mut data = json!({"baseline":path});
    let diff = if ctx.has("relations-only") {
        diagram::diff(&Bundle::parse(&baseline, &[])?.apis, &current.apis)
    } else {
        diff::compare(&baseline, &current.encode())
    };
    let exit_code = i32::from(ctx.has("exit-code") && diff["hasDiff"] == true);
    data.as_object_mut()
        .unwrap()
        .extend(diff.as_object().unwrap().clone());
    Ok(Output::with_id(data, current.request_id).exit(exit_code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_supports_aliases_deduplication_and_names() {
        let entries = json!({"items":[{"endpoint":"tags"},{"apiId":"blogs"},{"id":"tags", "name":" Tags ","type":"list"}]});
        assert_eq!(
            api_entries(&entries),
            vec![
                json!({"endpoint":"blogs"}),
                json!({"endpoint":"tags","name":"Tags","type":"list"})
            ]
        );
    }

    #[test]
    fn endpoint_order_is_deterministic_and_duplicates_use_the_last_value() {
        let input = json!([{"id":"é"},{"id":"e\u{301}"},{"id":"é","name":"last"}]);
        let entries = api_entries(&input);
        assert_eq!(entries[1], json!({"endpoint":"é","name":"last"}));
        assert_eq!(entries[0]["endpoint"], "e\u{301}");
        let schemas = normalize_schemas(&input);
        assert_eq!(schemas, [("e\u{301}", &input[1]), ("é", &input[2])]);
    }

    #[test]
    fn bundle_requires_unambiguous_endpoint_metadata() {
        let entry = json!({"endpoint":"posts","api":{"apiFields":[]}});
        assert!(Bundle::parse(&json!({"apis":[entry,entry]}), &[]).is_err());
        let missing = Endpoint::list("missing");
        assert!(Bundle::parse(&json!({"apis":[entry]}), &missing).is_err());
        assert!(
            Bundle::parse(
                &json!({"apis":[{"endpoint":"posts","api":{"apiFields":[{}]}}]}),
                &[]
            )
            .is_err()
        );
    }
}
