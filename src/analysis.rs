//! Published content analysis. Unreadable endpoints always retain their
//! failure reason and never become empty result sets.
use crate::{
    Error, Output, Result,
    args::{
        Arguments, Matches, Number, Operation, OutputOptions, Range, endpoint as endpoint_arg,
        endpoints, exit_code, file, flag, id, number, option, output, required, snapshot_file,
    },
    auth::Session,
    client, now, read_json, schema,
    values::{ContentId, Endpoint},
};
use clap::{Arg, ValueHint};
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

pub(crate) use diff::{SnapshotDiff, snapshot_diff};
pub(crate) use doctor::{Doctor, doctor};
use index::{Model, Name, label_of, record_id};
pub(crate) use media::{MediaUnused, media_unused};
pub(crate) use snapshot::{Snapshot, snapshot};

/// Where the content to analyze comes from.
pub(crate) enum Source {
    /// A file written by `content snapshot`.
    Snapshot(String),
    Live(Session),
}

impl Source {
    /// A snapshot needs no connection, so `connect` runs only without one.
    pub fn open(snapshot: Option<&str>, connect: impl FnOnce() -> Result<Session>) -> Result<Self> {
        match snapshot {
            Some(path) => Ok(Self::Snapshot(path.to_owned())),
            None => connect().map(Self::Live),
        }
    }
}

/// The names in `--endpoints`, as text.
fn selected(m: &Matches) -> Vec<String> {
    let names = m.endpoints().unwrap_or_default();
    names.iter().map(Endpoint::to_string).collect()
}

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

fn csv(value: &str) -> Vec<String> {
    value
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

    fn discover(&mut self, session: &Session, doctor: bool) -> Result<Vec<String>> {
        let list = client::list_apis(session).map_err(|err| {
            let option = if doctor {"[endpoint] or --endpoints"} else {"--endpoints"};
            err.reword(|cause| format!("Could not list APIs to discover endpoints: {cause} Pass {option}, or use an API key with Management API access."))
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

/// Why live content is read.
#[derive(Clone, Copy)]
enum Reading<'a> {
    /// Every selected endpoint, to save it. `full` keeps all field values.
    Capture { full: bool },
    /// The endpoints that can reference `target`, or all without a target.
    Scan { target: Option<&'a str> },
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

    fn fetch_records(session: &Session, ep: &str) -> Result<Output> {
        let name = endpoint(ep)?;
        let mut report = Report::default();
        let mut records = Vec::new();
        let mut offset = 0;
        loop {
            let page = client::list_content(
                session,
                &name,
                &json!({"limit":100,"offset":offset,"depth":1}),
            )?;
            let mut data = report.take(page);
            if !data.is_object() {
                return Err(Error::api("unexpected response shape"));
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
        check_record_ids(ep, &records).map_err(Error::api)?;
        Ok(Output::with_id(Value::Array(records), report.request_id))
    }

    fn load_records(&mut self, session: &Session, ep: &str, report: &mut Report) {
        match Self::fetch_records(session, ep) {
            Ok(output) => {
                if let Value::Array(records) = report.take(output) {
                    self.records.insert(ep.to_owned(), records);
                }
            }
            Err(err) => self.unknown.push(Unknown {
                endpoint: ep.to_owned(),
                reason: format!("contents: {}", err.message()),
            }),
        }
    }

    fn live(
        session: &Session,
        selected: Vec<String>,
        reading: Reading,
        report: &mut Report,
    ) -> Result<(Self, Vec<Value>)> {
        let (capture, full, target) = match reading {
            Reading::Capture { full } => (true, full, None),
            Reading::Scan { target } => (false, false, target),
        };
        let mut data = Self {
            domain: session.service_domain.clone(),
            published: true,
            full,
            ..Self::default()
        };
        let endpoints = if selected.is_empty() {
            report.discover(session, false)?
        } else {
            selected
        };
        let mut apis = vec![];
        // Snapshot capture reads each schema and its contents together.
        // Reverse lookups first narrow the set using all available schemas.
        for ep in &endpoints {
            match endpoint(ep).and_then(|name| client::get_api_info(session, &name)) {
                Ok(output) => {
                    apis.push(json!({"endpoint":ep,"api":report.take(output)}));
                    if capture {
                        data.load_records(session, ep, report);
                    }
                }
                Err(err) => data.unknown.push(Unknown {
                    endpoint: ep.clone(),
                    reason: format!("schema: {}", err.message()),
                }),
            }
        }
        data.model = Model::new(&apis)?;
        if !capture {
            for ep in data.model.candidates(&endpoints, target) {
                if data.model.labels.contains_key(&ep) {
                    data.load_records(session, &ep, report);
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

pub(crate) struct References {
    endpoint: Endpoint,
    id: ContentId,
    endpoints: Vec<String>,
    pub snapshot: Option<String>,
}

impl Arguments for References {
    fn define() -> Vec<Arg> {
        vec![endpoint_arg(), id(), endpoints(), snapshot_file()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
            id: m.id()?,
            endpoints: selected(m),
            snapshot: m.text("snapshot"),
        })
    }
}

pub(crate) fn references(source: &Source, args: &References) -> Result<Output> {
    scan(source, &args.endpoints, Query::References(args))
}

pub(crate) struct MergePlan {
    endpoint: Endpoint,
    from: ContentId,
    to: ContentId,
    /// Content IDs or `endpoint:ID` pairs to leave unchanged.
    exclude: Vec<String>,
    only_changed: bool,
    endpoints: Vec<String>,
    pub snapshot: Option<String>,
}

impl Arguments for MergePlan {
    fn define() -> Vec<Arg> {
        vec![
            endpoint_arg(),
            option("from", "ID", "Source content ID").required(true),
            option("to", "ID", "Target content ID").required(true),
            option(
                "exclude",
                "LIST",
                "Comma-separated IDs or endpoint:ID pairs",
            ),
            flag("only-changed", "Return only records that would change"),
            endpoints(),
            snapshot_file(),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
            from: m.content_id("from")?.expect("required argument"),
            to: m.content_id("to")?.expect("required argument"),
            exclude: csv(&m.text("exclude").unwrap_or_default()),
            only_changed: m.flag("only-changed"),
            endpoints: selected(m),
            snapshot: m.text("snapshot"),
        })
    }
}

pub(crate) fn merge_plan(source: &Source, args: &MergePlan) -> Result<Output> {
    if args.from == args.to {
        return Err(Error::invalid(
            "--from and --to must be different content ids.",
        ));
    }
    scan(source, &args.endpoints, Query::MergePlan(args))
}

pub(crate) struct Graph {
    endpoints: Vec<String>,
    pub snapshot: Option<String>,
}

impl Arguments for Graph {
    fn define() -> Vec<Arg> {
        vec![endpoints(), snapshot_file()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoints: selected(m),
            snapshot: m.text("snapshot"),
        })
    }
}

pub(crate) fn graph(source: &Source, args: &Graph) -> Result<Output> {
    scan(source, &args.endpoints, Query::Graph)
}

/// What a scan of references reports.
#[derive(Clone, Copy)]
enum Query<'a> {
    References(&'a References),
    MergePlan(&'a MergePlan),
    Graph,
}

fn scan(source: &Source, selected: &[String], query: Query) -> Result<Output> {
    let (operation, target) = match query {
        Query::References(args) => (Operation::ContentReferences, Some(args.endpoint.as_str())),
        Query::MergePlan(args) => (Operation::ContentMergePlan, Some(args.endpoint.as_str())),
        Query::Graph => (Operation::ContentGraph, None),
    };
    let graph = matches!(query, Query::Graph);
    let mut report = Report::default();
    let narrowed = !selected.is_empty();
    let (data, origin) = match source {
        Source::Snapshot(path) => {
            let data = snapshot::parse(read_json(path)?, path)?;
            for ep in selected {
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
            let origin =
                json!({"kind":"snapshot","path":path,"pulledAt":data.pulled_at,"full":data.full});
            (data, origin)
        }
        Source::Live(session) => {
            let reading = Reading::Scan { target };
            (
                Dataset::live(session, selected.to_vec(), reading, &mut report)?.0,
                json!({"kind":"live"}),
            )
        }
    };
    let endpoints = if narrowed { selected } else { &data.endpoints };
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
    let mut payload = json!({"operation":operation.name(),"serviceDomain":data.domain,"checkedAt":data.pulled_at,"source":origin});
    let found = references::Found {
        source,
        data: &data,
        contents: &contents,
        unknown: unknown.len(),
    };
    match query {
        Query::Graph => {
            payload["scope"] = scope;
            graph::append(&mut payload, &contents, endpoints, &scanned, &unknown);
        }
        Query::References(args) => {
            references::append_references(args, &found, scope, &mut report, &mut payload)
        }
        Query::MergePlan(args) => {
            references::append_plan(args, &found, scope, &mut report, &mut payload)
        }
    }
    payload["unknownEndpoints"] = json!(unknown);
    payload["warnings"] = json!(report.warnings);
    Ok(Output::with_id(payload, report.request_id))
}
