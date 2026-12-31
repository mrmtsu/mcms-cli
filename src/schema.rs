//! API discovery, reusable schema exports, and offline schema operations.
mod convert;
mod create;
mod diagram;
mod diff;
mod fields;
mod graph;
mod html;
mod types;
mod update;
mod validation;

use crate::{
    Error, Output, Result, Written,
    args::{
        Arguments, Choice, Matches, WriteMode, WriteOperation, choice, endpoint, endpoints,
        exit_code, file, flag, input, option, output, schema_file, strict,
    },
    client::{PreviewOrWrite, Reader},
    now, read_json,
    values::Endpoint,
};
use clap::Arg;
use fields::{array, string};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::path::Path;

pub(crate) use create::ApiType;
pub use diagram::diagram_model;
pub(crate) use diagram::{Diagram, Relations, view};
pub use fields::{allowed, fields, kind, multiple, normalize_payload};
pub(crate) use types::{TypesGenerate, TypesSync, types_generate, types_sync};
pub use validation::validate_payload;
pub(crate) use validation::{failure_summary, validate_fields};

fn save(path: &str, data: impl AsRef<[u8]>) -> Result<()> {
    crate::files::write(Path::new(path), data)
}

fn save_json(path: &str, data: &Value) -> Result<()> {
    crate::files::write_json(Path::new(path), data)
}

/// The argument of the commands that inspect one API.
pub(crate) struct Api {
    pub endpoint: Endpoint,
}

impl Arguments for Api {
    fn define() -> Vec<Arg> {
        vec![endpoint()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
        })
    }
}

pub(crate) struct Create {
    pub mode: WriteMode,
    file: String,
    name: Option<String>,
    /// Replaces the endpoint name in the file. It stays text here: the check
    /// of the whole schema reports a bad name together with other problems.
    endpoint: Option<String>,
    api_type: Option<ApiType>,
    allow_additional_charge: bool,
}

impl Arguments for Create {
    const EXAMPLE: Option<&'static str> =
        Some("microcms api create --file schema.json --dry-run --json");

    fn define() -> Vec<Arg> {
        vec![
            input(),
            option("name", "NAME", "Override the API name"),
            option("endpoint", "ENDPOINT", "Override the API endpoint"),
            choice::<ApiType>("type", "TYPE", "Override the API type"),
            flag(
                "allow-additional-charge",
                "Allow creation even if it incurs additional charges",
            ),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            file: m.required("file"),
            name: m.text("name"),
            endpoint: m.text("endpoint"),
            api_type: m.choice("type"),
            allow_additional_charge: m.flag("allow-additional-charge"),
        })
    }
}

pub(crate) fn create(remote: &PreviewOrWrite, args: &Create) -> Result<Written> {
    let operation = WriteOperation::ApiCreate;
    let file = &args.file;
    let payload = create::payload(
        "create",
        read_json(file)?,
        args.name.as_deref(),
        args.endpoint.as_deref(),
        args.api_type,
    )?;
    let allow = args.allow_additional_charge;
    if let Some(writer) = remote.writer() {
        return writer.create_api(&payload, allow).map(Written::Done);
    }
    let data = json!({
        "dryRun":true,"operation":operation.name(),"file":file,"payload":payload,"allowAdditionalCharge":allow
    });
    Ok(Written::Preview(Output::new(operation.describe(data))))
}

pub(crate) struct Update {
    pub mode: WriteMode,
    endpoint: Endpoint,
    file: String,
    name: Option<String>,
    /// Text for the same reason as `Create::endpoint`.
    new_endpoint: Option<String>,
}

impl Arguments for Update {
    const EXAMPLE: Option<&'static str> =
        Some("microcms api update blogs --file blogs-api-schema.json --dry-run --json");

    fn define() -> Vec<Arg> {
        vec![
            endpoint(),
            file(
                "file",
                "Read the complete new schema from this file. Fields left out are deleted",
            )
            .required(true),
            option("name", "NAME", "Change the API name"),
            option("new-endpoint", "ENDPOINT", "Rename the API endpoint"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            endpoint: m.endpoint(),
            file: m.required("file"),
            name: m.text("name"),
            new_endpoint: m.text("new-endpoint"),
        })
    }
}

/// Whether the API is known to hold content. microCMS refuses to update an API
/// that holds any, drafts included. The answer needs a permission that the
/// update itself does not need, so without it the check is left to microCMS.
fn has_content(reader: &Reader, endpoint: &Endpoint) -> Result<Option<bool>> {
    match reader.list_content_meta(endpoint, &json!({"limit":1})) {
        // An object API answers with its one record instead of a list.
        Ok(found) if found.data["id"].is_string() => Ok(Some(true)),
        Ok(found) => Ok(found.data["contents"]
            .as_array()
            .map(|contents| !contents.is_empty())),
        Err(err) if err.retryable() => Err(err),
        Err(_) => Ok(None),
    }
}

pub(crate) fn update(reader: &Reader, args: &Update) -> Result<Written> {
    let operation = WriteOperation::ApiUpdate;
    let endpoint = &args.endpoint;
    let data = read_json(&args.file)?;
    let schema = reader.get_api_info(endpoint)?;
    let apis = reader.list_apis()?;
    let settings = api_items(&apis.data)
        .iter()
        .find(|item| endpoint_name(item) == Some(endpoint.as_str()))
        .unwrap_or(&Value::Null);
    let plan = update::plan(
        data,
        endpoint,
        args.name.as_deref(),
        args.new_endpoint.as_deref(),
        settings,
        &schema.data,
    )?;
    let content = has_content(reader, endpoint)?;
    if content == Some(true) {
        return Err(Error::invalid(format!(
            "\"{endpoint}\" has content. microCMS can update only an API without any content, including drafts. Change this API in the admin console, or create a new one."
        ))
        .always(json!({"changes":plan.changes})));
    }
    if let WriteMode::Execute(proof) = args.mode {
        if !plan.has_changes {
            return Ok(Written::Done(Output::with_id(
                json!({"endpoint":endpoint,"updated":false,"changes":plan.changes}),
                schema.request_id,
            )));
        }
        let previous = plan.previous;
        let response = reader
            .writer(proof)
            .update_api(endpoint, &plan.payload)
            .map_err(|err| err.show_details().with_previous(&previous))?;
        return Ok(Written::Done(Output::with_id(
            json!({
                "endpoint":plan.payload["endpoint"],"updated":true,"changes":plan.changes,
                "previous":previous,"api":response.data
            }),
            response.request_id,
        )));
    }
    let data = json!({
        "dryRun":true,"operation":operation.name(),"endpoint":endpoint,"file":args.file,
        "hasChanges":plan.has_changes,"changes":plan.changes,
        "contentCheck":if content.is_some() { "empty" } else { "unknown" },
        "payload":plan.payload
    });
    Ok(Written::Preview(Output::with_id(
        operation.describe(data),
        schema.request_id,
    )))
}

pub(crate) struct Export {
    endpoint: Endpoint,
    out: Option<String>,
}

impl Arguments for Export {
    fn define() -> Vec<Arg> {
        vec![endpoint(), output()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
            out: m.text("out"),
        })
    }
}

pub(crate) fn export_api(reader: &Reader, args: &Export) -> Result<Output> {
    let endpoint = &args.endpoint;
    let response = reader.get_api_info(endpoint)?;
    let default = format!("{endpoint}-api-schema.json");
    let out = args.out.as_ref().unwrap_or(&default);
    save_json(out, &response.data)?;
    Ok(Output::with_id(
        json!({
            "out":out,"format":"api-export","endpointCount":1,"endpoints":[endpoint],
            "canonicalCommand":format!("microcms schema pull --format api-export --endpoints {endpoint} --out {out} --json")
        }),
        response.request_id,
    ))
}

pub(crate) struct Validate {
    endpoint: Endpoint,
    file: String,
    strict: bool,
}

impl Arguments for Validate {
    fn define() -> Vec<Arg> {
        vec![endpoint(), input(), strict()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
            file: m.required("file"),
            strict: m.flag("strict-warnings"),
        })
    }
}

pub(crate) fn validate(reader: &Reader, args: &Validate) -> Result<Output> {
    let endpoint = &args.endpoint;
    let payload = read_json(&args.file)?;
    if !payload.is_object() {
        return Err(Error::invalid("Payload must be a JSON object"));
    }
    let api = reader.get_api_info(endpoint)?;
    let mut result = validate_payload(&payload, &api.data);
    let strict = args.strict;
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

/// The APIs in a response to the list request.
fn api_items(data: &Value) -> &[Value] {
    data.as_array()
        .or_else(|| {
            ["contents", "apis", "items"]
                .iter()
                .find_map(|k| data[k].as_array())
        })
        .map_or(&[], Vec::as_slice)
}

pub fn api_entries(data: &Value) -> Vec<Value> {
    // Keep insertion order for distinct names that compare equal in the locale.
    let mut by_id = IndexMap::new();
    for item in api_items(data) {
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
        .filter_map(|item| string(&item["endpoint"]).map(Endpoint::existing))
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

/// Where a command reads schemas from.
pub(crate) enum Source {
    /// A bundle saved by `schema pull`.
    File(String),
    Service(Reader),
}

impl Source {
    /// Reads from the saved file if one is given. `connect` runs only
    /// otherwise, so working from a file needs no API key.
    pub fn open(file: Option<&str>, connect: impl FnOnce() -> Result<Reader>) -> Result<Self> {
        match file {
            Some(file) => Ok(Self::File(file.to_owned())),
            None => connect().map(Self::Service),
        }
    }
}

/// What fetched schemas are used for. A failure is explained differently
/// to someone who asked for schemas than to someone who asked for types.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Schemas,
    /// `types generate`, which can read a saved bundle instead.
    TypesFromFileOrService,
    /// `types sync`.
    TypesFromService,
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

    fn load(source: &Source, selection: &[Endpoint]) -> Result<Self> {
        match source {
            Source::File(file) => Self::parse(&read_json(file)?, selection),
            Source::Service(reader) => Self::fetch(reader, Purpose::Schemas, selection),
        }
    }

    fn fetch(reader: &Reader, purpose: Purpose, selection: &[Endpoint]) -> Result<Self> {
        let (types, tip) = match purpose {
            Purpose::Schemas => (false, "check API permissions"),
            Purpose::TypesFromFileOrService => (true, "provide --schema"),
            Purpose::TypesFromService => (true, "check API permissions"),
        };
        let mut request_id = None;
        let mut apis: Vec<(Endpoint, Value)> = if selection.is_empty() {
            let list = reader.list_apis().map_err(|err| {
                if types {
                    return err;
                }
                err.reword(|cause| format!("Could not list APIs to discover endpoints: {cause} This command reads schemas through the Management API. Use an API key with Management API access, or pass --endpoints."))
            })?;
            request_id = list.request_id;
            api_entries(&list.data)
                .into_iter()
                .filter_map(|entry| Some((Endpoint::existing(entry["endpoint"].as_str()?), entry)))
                .collect()
        } else {
            selection
                .iter()
                .map(|id| (id.clone(), json!({"endpoint":id})))
                .collect()
        };
        if apis.is_empty() {
            return Err(Error::invalid(format!(
                "No endpoints were found. Specify --endpoints or {tip}."
            )));
        }
        for (endpoint, entry) in &mut apis {
            let info = reader.get_api_info(endpoint).map_err(|err| {
                if types {
                    return err;
                }
                err.reword(|cause| format!("Could not fetch the schema for \"{endpoint}\": {cause} This command needs the schema of every included endpoint. Use an API key with Management API access."))
            })?;
            if types {
                *entry = json!({"endpoint":endpoint});
            }
            entry["api"] = info.data;
            request_id = info.request_id.or(request_id);
        }
        Ok(Self {
            apis: apis.into_iter().map(|(_, entry)| entry).collect(),
            service_domain: reader.service_domain().map(str::to_owned),
            request_id,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PullFormat {
    Microcms,
    JsonSchema,
    ApiExport,
}

impl Choice for PullFormat {
    const CHOICES: &'static [(&'static str, Self)] = &[
        ("microcms", Self::Microcms),
        ("json-schema", Self::JsonSchema),
        ("api-export", Self::ApiExport),
    ];
}

pub(crate) struct Pull {
    out: String,
    endpoints: Vec<Endpoint>,
    format: PullFormat,
    include_extensions: bool,
}

impl Arguments for Pull {
    fn define() -> Vec<Arg> {
        vec![
            output().default_value("microcms-schema.json"),
            endpoints(),
            choice::<PullFormat>("format", "FORMAT", "Output format").default_value("microcms"),
            flag(
                "include-extensions",
                "Include microCMS extensions in JSON Schema",
            ),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            out: m.required("out"),
            endpoints: m.endpoints().unwrap_or_default(),
            format: m.choice("format").expect("default value"),
            include_extensions: m.flag("include-extensions"),
        })
    }
}

pub(crate) fn pull(reader: &Reader, args: &Pull) -> Result<Output> {
    let bundle = Bundle::fetch(reader, Purpose::Schemas, &args.endpoints)?;
    let out = &args.out;
    let apis = &bundle.apis;
    match args.format {
        PullFormat::JsonSchema => {
            save_json(out, &convert::convert(apis, args.include_extensions)?)?
        }
        PullFormat::ApiExport if apis.len() == 1 => save_json(out, &apis[0]["api"])?,
        PullFormat::ApiExport => {
            return Err(Error::invalid(
                "Format \"api-export\" requires exactly one endpoint. Specify a single endpoint via --endpoints or use `microcms api schema export <endpoint>`.",
            ));
        }
        PullFormat::Microcms => save_json(out, &bundle.encode())?,
    }
    let endpoints: Vec<_> = apis.iter().map(|v| &v["endpoint"]).collect();
    Ok(Output::with_id(
        json!({"out":out,"format":args.format.name(),"endpointCount":apis.len(),"endpoints":endpoints}),
        bundle.request_id,
    ))
}

pub(crate) struct Diff {
    baseline: String,
    pub schema: Option<String>,
    relations_only: bool,
    exit_code: bool,
}

impl Arguments for Diff {
    fn define() -> Vec<Arg> {
        vec![
            file("baseline", "Baseline schema file").required(true),
            schema_file(),
            flag("relations-only", "Compare only references"),
            exit_code(),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            baseline: m.required("baseline"),
            schema: m.text("schema"),
            relations_only: m.flag("relations-only"),
            exit_code: m.flag("exit-code"),
        })
    }
}

pub(crate) fn diff(source: &Source, args: &Diff) -> Result<Output> {
    let path = &args.baseline;
    let baseline = read_json(path)?;
    let current = Bundle::load(source, &[])?;
    let mut data = json!({"baseline":path});
    let diff = if args.relations_only {
        diagram::diff(&Bundle::parse(&baseline, &[])?.apis, &current.apis)
    } else {
        diff::compare(&baseline, &current.encode())
    };
    let differs = args.exit_code && diff["hasDiff"] == true;
    data.as_object_mut()
        .unwrap()
        .extend(diff.as_object().unwrap().clone());
    Ok(Output::with_id(data, current.request_id).fail_if(differs))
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
