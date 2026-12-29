//! Published content analysis. Unreadable endpoints always retain their
//! failure reason and never become empty result sets.
use crate::{
    Ctx, Error, Output, Result, client, integer, now, read_json, schema, values::Endpoint,
};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

mod diff;
mod doctor;
mod graph;
mod index;
mod media;
mod references;
mod snapshot;
#[cfg(test)]
mod tests;

use index::{Model, Name, label_of, record_id};

// A later row must never silently replace a previous one in a diff or graph.
// Object APIs can have one record without an explicit id.
fn check_record_ids(endpoint: &str, records: &[Value]) -> std::result::Result<(), String> {
    let mut seen = HashSet::with_capacity(records.len());
    for record in records {
        if !seen.insert(record_id(record, endpoint)) {
            return Err(format!("duplicate record id in endpoint \"{endpoint}\""));
        }
    }
    Ok(())
}

/// Analysis keeps endpoint names as text because they are also read from
/// snapshots. A request takes the checked type.
fn endpoint(name: &str) -> Result<Endpoint> {
    Endpoint::parse(name).ok_or_else(|| Error::invalid("Endpoint must not be empty."))
}

fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn csv(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect::<IndexSet<_>>()
        .into_iter()
        .collect()
}

fn timestamp(s: &str) -> Option<i64> {
    use jiff::{
        Timestamp,
        civil::{Date, DateTime},
        fmt::rfc2822::DateTimeParser,
        tz::Offset,
    };
    s.parse::<Timestamp>()
        .or_else(|_| DateTimeParser::new().parse_timestamp(s))
        .or_else(|_| {
            let civil = if s.len() == 10 {
                s.parse::<Date>()?.at(0, 0, 0, 0)
            } else {
                s.parse::<DateTime>()?
            };
            Offset::UTC.to_timestamp(civil)
        })
        .ok()
        .map(Timestamp::as_millisecond)
}

#[derive(Default)]
struct Report {
    request_id: Option<String>,
    warnings: Vec<String>,
}

impl Report {
    fn take(&mut self, output: Output) -> Value {
        if output.request_id.is_some() {
            self.request_id = output.request_id;
        }
        output.data
    }

    fn discover(&mut self, ctx: &Ctx, doctor: bool) -> Result<Vec<String>> {
        let list = client::list_apis(ctx).map_err(|mut err| {
            let option = if doctor {"[endpoint] or --endpoints"} else {"--endpoints"};
            err.message = format!("Could not list APIs to discover endpoints: {} Pass {option}, or use an API key with Management API access.",err.message);
            err
        })?;
        let data = self.take(list);
        if doctor {
            return Ok(schema::api_endpoints(&data)
                .iter()
                .map(Endpoint::to_string)
                .collect());
        }
        let endpoints: Vec<_> = schema::api_entries(&data)
            .iter()
            .map(|v| text(&v["endpoint"]).to_owned())
            .collect();
        if endpoints.is_empty() {
            return Err(Error::invalid(
                "No endpoints were found. Specify --endpoints or check API permissions.",
            ));
        }
        Ok(endpoints)
    }
}

#[derive(serde::Serialize)]
struct Unknown {
    endpoint: String,
    reason: String,
}

#[derive(Default)]
struct Dataset {
    domain: Option<String>,
    pulled_at: String,
    published: bool,
    full: bool,
    endpoints: Vec<String>,
    unknown: Vec<Unknown>,
    records: HashMap<String, Vec<Value>>,
    model: Model,
}
impl Dataset {
    fn scope(&self, complete: bool) -> Value {
        let endpoints: Vec<_> = self
            .endpoints
            .iter()
            .map(|ep| json!({"endpoint":ep,"recordCount":self.records.get(ep).map(Vec::len)}))
            .collect();
        let mut scope = json!({"publishedOnly":self.published,"full":self.full,"endpoints":endpoints,"unknownEndpoints":self.unknown});
        if complete {
            scope["complete"] = json!(self.unknown.is_empty());
        }
        scope
    }

    fn fetch_records(ctx: &Ctx, ep: &str) -> Result<Output> {
        let name = endpoint(ep)?;
        let mut report = Report::default();
        let mut records = Vec::new();
        let mut offset = 0;
        loop {
            let page =
                client::list_content(ctx, &name, &json!({"limit":100,"offset":offset,"depth":1}))?;
            let mut data = report.take(page);
            if !data.is_object() {
                return Err(Error::new("API_ERROR", "unexpected response shape", 1));
            }
            if !data["contents"].is_array() {
                records.push(data);
                break;
            }
            let total = data["totalCount"].as_u64();
            let items = data["contents"].as_array_mut().unwrap();
            offset += items.len();
            let empty = items.is_empty();
            records.extend(items.drain(..).filter(Value::is_object));
            if empty || total.is_none_or(|total| offset as u64 >= total) {
                break;
            }
        }
        check_record_ids(ep, &records).map_err(|reason| Error::new("API_ERROR", reason, 1))?;
        Ok(Output::with_id(Value::Array(records), report.request_id))
    }

    fn load_records(&mut self, ctx: &Ctx, ep: &str, report: &mut Report) {
        match Self::fetch_records(ctx, ep) {
            Ok(output) => {
                if let Value::Array(records) = report.take(output) {
                    self.records.insert(ep.to_owned(), records);
                }
            }
            Err(err) => self.unknown.push(Unknown {
                endpoint: ep.to_owned(),
                reason: format!("contents: {}", err.message),
            }),
        }
    }

    fn live(
        ctx: &Ctx,
        selected: Vec<String>,
        target: Option<&str>,
        report: &mut Report,
    ) -> Result<(Self, Vec<Value>)> {
        let capture = ctx.path == "content snapshot";
        let mut data = Self {
            domain: ctx.service_domain.clone(),
            published: true,
            full: ctx.has("full"),
            ..Self::default()
        };
        let endpoints = if selected.is_empty() {
            report.discover(ctx, false)?
        } else {
            selected
        };
        let mut apis = vec![];
        // Snapshot capture reads each schema and its contents together.
        // Reverse lookups first narrow the set using all available schemas.
        for ep in &endpoints {
            match endpoint(ep).and_then(|name| client::get_api_info(ctx, &name)) {
                Ok(output) => {
                    apis.push(json!({"endpoint":ep,"api":report.take(output)}));
                    if capture {
                        data.load_records(ctx, ep, report);
                    }
                }
                Err(err) => data.unknown.push(Unknown {
                    endpoint: ep.clone(),
                    reason: format!("schema: {}", err.message),
                }),
            }
        }
        data.model = Model::new(&apis)?;
        if !capture {
            for ep in data.model.candidates(&endpoints, target) {
                if data.model.labels.contains_key(&ep) {
                    data.load_records(ctx, &ep, report);
                }
            }
        }
        data.endpoints = endpoints;
        data.pulled_at = now();
        Ok((data, apis))
    }
}

fn unknown_warning(item: &Unknown, graph: bool) -> String {
    let ep = &item.endpoint;
    let graph_suffix = "its contents and references are unknown, not zero.";
    if let Some(reason) = item.reason.strip_prefix("schema: ") {
        let suffix = if graph {
            graph_suffix
        } else {
            "whether it references the target is unknown."
        };
        format!("Could not fetch the schema for \"{ep}\" ({reason}); {suffix}")
    } else {
        let reason = item
            .reason
            .strip_prefix("contents: ")
            .unwrap_or(&item.reason);
        let suffix = if graph {
            graph_suffix
        } else {
            "references from it are unknown, not zero."
        };
        format!("Could not scan \"{ep}\" ({reason}); {suffix}")
    }
}

fn scan(ctx: &Ctx) -> Result<Output> {
    let graph = ctx.path == "content graph";
    let target = ctx.args.first().map(String::as_str);
    if ctx.path == "content references" {
        crate::content::content_id("<id>", &ctx.args[1])?;
    }
    for (name, option) in [("--from <ID>", "from"), ("--to <ID>", "to")] {
        if let Some(id) = ctx.get(option) {
            crate::content::content_id(name, id)?;
        }
    }
    if ctx.path == "content merge-plan" && ctx.get("from") == ctx.get("to") {
        return Err(Error::invalid(
            "--from and --to must be different content ids.",
        ));
    }
    let mut report = Report::default();
    let selected = csv(ctx.get("endpoints"));
    let narrowed = !selected.is_empty();
    let (data, source) = if let Some(path) = ctx.get("snapshot").filter(|p| !p.is_empty()) {
        let data = snapshot::parse(read_json(path)?, path)?;
        for ep in &selected {
            if !data.endpoints.contains(ep) {
                return Err(Error::invalid(format!(
                    "Endpoint \"{ep}\" is not in snapshot {path}. Snapshot scope: {}.",
                    data.endpoints.join(", ")
                )));
            }
        }
        report.warnings.push(format!(
            "Analyzed the snapshot pulled at {} ({path}); the live service may have changed since.",
            data.pulled_at
        ));
        let source =
            json!({"kind":"snapshot","path":path,"pulledAt":data.pulled_at,"full":data.full});
        (data, source)
    } else {
        (
            Dataset::live(ctx, selected.clone(), target, &mut report)?.0,
            json!({"kind":"live"}),
        )
    };
    let endpoints = if narrowed { &selected } else { &data.endpoints };
    let candidates = data.model.candidates(endpoints, target);
    let scanned: Vec<_> = candidates
        .iter()
        .filter(|ep| data.records.contains_key(*ep))
        .collect();
    let mut unknown: Vec<_> = data
        .unknown
        .iter()
        .filter(|u| {
            endpoints.contains(&u.endpoint)
                && (graph || u.reason.starts_with("schema: ") || candidates.contains(&u.endpoint))
        })
        .collect();
    unknown.sort_by(|a, b| a.endpoint.cmp(&b.endpoint));
    if data.published {
        report.warnings.push("Only published contents returned by the Content API were scanned. References from drafts are not included.".into());
    }
    if graph && narrowed {
        report.warnings.push(format!("The graph is limited to the endpoints in scope ({}); contents outside that scope appear only as edge targets, without nodes.",endpoints.join(", ")));
    }
    report
        .warnings
        .extend(unknown.iter().map(|u| unknown_warning(u, graph)));
    if graph && !unknown.is_empty() {
        report.warnings.push("Counts cover the scanned endpoints only; contents in unreadable endpoints may reference nodes counted as unreferenced here.".into());
    }
    let contents = index::build(&data, &candidates, target, endpoints);
    let key = if graph {
        "endpoints"
    } else {
        "candidateEndpoints"
    };
    let scope = json!({(key):candidates,"scannedEndpoints":scanned,"recordsScanned":contents.len(),"publishedOnly":data.published,"complete":unknown.is_empty()});
    let mut payload = json!({"operation":ctx.path.replace(' ',"."),"serviceDomain":data.domain,"checkedAt":data.pulled_at,"source":source});
    if graph {
        payload["scope"] = scope;
        graph::append(&mut payload, &contents, endpoints, &scanned, &unknown);
    } else {
        references::append(
            ctx,
            &data,
            &contents,
            &mut report,
            &mut payload,
            scope,
            unknown.len(),
        );
    }
    payload["unknownEndpoints"] = json!(unknown);
    payload["warnings"] = json!(report.warnings);
    Ok(Output::with_id(payload, report.request_id))
}

pub fn run(ctx: &Ctx) -> Result<Output> {
    match ctx.path.as_str() {
        "content doctor" => doctor::run(ctx),
        "media unused" => media::run(ctx),
        "content snapshot" => snapshot::capture(ctx),
        "content snapshot diff" => diff::run(ctx),
        "content references" | "content merge-plan" | "content graph" => scan(ctx),
        _ => Err(Error::invalid("Unknown analysis command")),
    }
}
