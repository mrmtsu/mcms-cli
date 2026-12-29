use super::{Requests, SYSTEM_FIELDS};
use crate::{
    Error, Output, Result,
    args::{
        Arguments, Choice, Format, Matches, Number, OFFSET, OutputOptions, PAGE_SIZE, Range,
        choice, draft_key, endpoint, flag, id, ids, number, offset, option, output, page_size,
    },
    auth::Session,
    client, now, schema,
    values::{ContentId, Endpoint},
};
use clap::{Arg, ValueHint};
use indexmap::IndexSet;
use serde_json::{Value, json};
use std::{env, path::Path};

pub(super) fn draft_query(key: Option<&str>) -> Value {
    match key {
        Some(key) => json!({"draftKey":key}),
        None => json!({}),
    }
}

const DEPTH: Range = Range {
    id: "depth",
    min: 0,
    max: 3,
};

pub(crate) struct List {
    pub endpoint: Endpoint,
    pub limit: Number,
    pub offset: Number,
    pub orders: Option<String>,
    pub q: Option<String>,
    pub filters: Option<String>,
    pub fields: Option<String>,
    /// The text of `--ids`, which the API receives as given. Its IDs are
    /// checked when the arguments are parsed.
    pub ids: Option<String>,
    pub depth: Number,
    pub draft_key: Option<String>,
    pub all: bool,
}

impl Arguments for List {
    const EXAMPLE: Option<&'static str> =
        Some("microcms content list posts --orders=-createdAt --limit 10 --json");

    fn define() -> Vec<Arg> {
        vec![
            endpoint(),
            page_size(),
            offset(),
            // A leading minus indicates descending order. Avoid consuming a missing
            // value's next option (especially --json) as a sort expression.
            option(
                "orders",
                "FIELDS",
                "Comma-separated sort fields, e.g. --orders=-createdAt",
            )
            .allow_hyphen_values(true)
            .value_parser(|s: &str| {
                if s.is_empty() || s.starts_with("--") {
                    Err("Expected one or more sort fields")
                } else {
                    Ok(s.to_owned())
                }
            }),
            option("q", "TEXT", "Full-text query"),
            option("filters", "EXPRESSION", "Filter expression"),
            option("fields", "FIELDS", "Comma-separated fields to request"),
            ids(),
            number(DEPTH, "Reference depth (0-3)"),
            draft_key(),
            flag("all", "Fetch all pages"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        m.content_ids()?;
        Ok(Self {
            endpoint: m.endpoint(),
            limit: m.number(PAGE_SIZE),
            offset: m.number(OFFSET),
            orders: m.text("orders"),
            q: m.text("q"),
            filters: m.text("filters"),
            fields: m.text("fields"),
            ids: m.text("ids"),
            depth: m.number(DEPTH),
            draft_key: m.text("draft-key"),
            all: m.flag("all"),
        })
    }
}

fn page_query(limit: &Number, offset: &Number) -> Result<Value> {
    let mut query = json!({});
    for (key, number) in [("limit", limit), ("offset", offset)] {
        if let Some(n) = number.get()? {
            query[key] = json!(n)
        }
    }
    Ok(query)
}

pub(crate) fn list(session: &Session, output: &OutputOptions, args: &List) -> Result<Output> {
    let mut query = page_query(&args.limit, &args.offset)?;
    for (key, value) in [
        ("orders", &args.orders),
        ("q", &args.q),
        ("filters", &args.filters),
        ("fields", &args.fields),
        ("ids", &args.ids),
    ] {
        if let Some(s) = value {
            query[key] = json!(s)
        }
    }
    if let Some(depth) = args.depth.get()? {
        query["depth"] = json!(depth)
    }
    if let Some(key) = &args.draft_key {
        query["draftKey"] = json!(key)
    }
    if args.all {
        list_all(session, &args.endpoint, &query, output.verbose)
    } else {
        client::list_content(session, &args.endpoint, &query)
    }
}

pub(crate) struct MetaList {
    pub endpoint: Endpoint,
    pub limit: Number,
    pub offset: Number,
}

impl Arguments for MetaList {
    fn define() -> Vec<Arg> {
        vec![endpoint(), page_size(), offset()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
            limit: m.number(PAGE_SIZE),
            offset: m.number(OFFSET),
        })
    }
}

pub(crate) fn meta_list(session: &Session, args: &MetaList) -> Result<Output> {
    let query = page_query(&args.limit, &args.offset)?;
    client::list_content_meta(session, &args.endpoint, &query)
}

const MAX_PAGES: usize = 10_000;

/// Every page of a list endpoint as one response.
pub(crate) fn list_all(
    session: &Session,
    endpoint: &Endpoint,
    query: &Value,
    verbose: bool,
) -> Result<Output> {
    try_list_all(session, endpoint, query, verbose)?.ok_or_else(|| {
        Error::api("--all requires a list response containing `contents` and `totalCount`.")
    })
}

/// `None` if the endpoint does not answer with a list, as an object API does.
fn try_list_all(
    session: &Session,
    endpoint: &Endpoint,
    query: &Value,
    verbose: bool,
) -> Result<Option<Output>> {
    let max_items = env::var("MICROCMS_CONTENT_ALL_MAX_ITEMS")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(100_000);
    paginate(endpoint, query.clone(), max_items, verbose, |next| {
        client::list_content(session, endpoint, next)
    })
}

fn paginate(
    endpoint: &str,
    mut query: Value,
    max: usize,
    verbose: bool,
    mut fetch: impl FnMut(&Value) -> Result<Output>,
) -> Result<Option<Output>> {
    let limit = query["limit"].as_u64().unwrap_or(100);
    let start = query["offset"].as_u64().unwrap_or(0);
    query["limit"] = json!(limit);
    let mut merged = Vec::new();
    let mut total = None;
    for _ in 0..MAX_PAGES {
        let offset = start + merged.len() as u64;
        query["offset"] = json!(offset);
        let mut output = fetch(&query)?;
        let Some(count) = output.data["totalCount"].as_u64() else {
            return Ok(None);
        };
        let Some(page) = output
            .data
            .get_mut("contents")
            .and_then(Value::as_array_mut)
        else {
            return Ok(None);
        };
        if total.is_some_and(|previous| previous != count) {
            let err = Error::api(
                "--all detected inconsistent `totalCount` between pages. Stop and rerun without --all.",
            );
            return Err(if verbose {
                err.details(json!({"endpoint":endpoint,"previousTotalCount":total,"currentTotalCount":count,"offset":offset}))
            } else {
                err
            });
        }
        total = Some(count);
        let empty = page.is_empty();
        merged.append(page);
        if merged.len() > max {
            let err = Error::api(format!(
                "--all exceeded safety limit ({max} items). Narrow filters or disable --all."
            ));
            return Err(if verbose {
                err.details(json!({"endpoint":endpoint,"mergedCount":merged.len(),"limit":max}))
            } else {
                err
            });
        }
        if empty || merged.len() as u64 >= count {
            let mut data = json!({"contents":null,"totalCount":count,"offset":start,"limit":limit});
            data["contents"] = Value::Array(merged);
            return Ok(Some(Output::with_id(data, output.request_id)));
        }
    }
    let err = Error::api(format!(
        "--all stopped after {MAX_PAGES} pages (safety cap). Narrow filters or lower result size."
    ));
    Err(if verbose {
        err.details(json!({"endpoint":endpoint,"pages":MAX_PAGES}))
    } else {
        err
    })
}

pub(super) fn object_api(info: &Value) -> bool {
    for key in ["apiType", "type", "apiTypeName"] {
        if let Some(name) = info[key].as_str() {
            match name.trim().to_lowercase().as_str() {
                "object" => return true,
                "list" => return false,
                _ => {}
            }
        }
    }
    false
}

pub(super) fn all_endpoints(session: &Session, requests: &mut Requests) -> Result<Vec<Endpoint>> {
    Ok(schema::api_endpoints(
        &requests.track(client::list_apis(session)?),
    ))
}

/// Splits `endpoints` into list APIs and a note for each object API.
pub(super) fn list_apis_of(
    session: &Session,
    requests: &mut Requests,
    endpoints: Vec<Endpoint>,
) -> Result<(Vec<Endpoint>, Vec<Value>)> {
    let (mut targets, mut skipped) = (vec![], vec![]);
    for endpoint in endpoints {
        let info = requests.track(client::get_api_info(session, &endpoint)?);
        if object_api(&info) {
            skipped.push(json!({"endpoint":endpoint,"reason":"object_api"}))
        } else {
            targets.push(endpoint)
        }
    }
    Ok((targets, skipped))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportFormat {
    Json,
    Csv,
}

impl Choice for ExportFormat {
    const CHOICES: &'static [(&'static str, Self)] = &[("json", Self::Json), ("csv", Self::Csv)];
}

/// One endpoint, or every list API of the service.
pub(crate) enum Scope {
    One(Endpoint),
    All,
}

pub(crate) struct Export {
    pub scope: Scope,
    pub out: String,
    pub format: ExportFormat,
}

impl Arguments for Export {
    fn define() -> Vec<Arg> {
        vec![
            endpoint()
                .required(false)
                .required_unless_present("all")
                .conflicts_with("all"),
            flag("all", "Export all list APIs"),
            output().required(true).value_hint(ValueHint::AnyPath),
            choice::<ExportFormat>("format", "FORMAT", "Export format").default_value("json"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        let endpoint = m.optional_endpoint();
        let scope = match (m.flag("all"), endpoint) {
            (false, Some(endpoint)) => Scope::One(endpoint),
            (true, None) => Scope::All,
            (true, Some(_)) | (false, None) => {
                unreachable!("the option parser requires either an endpoint or --all")
            }
        };
        Ok(Self {
            scope,
            out: m.required("out").trim().to_owned(),
            format: m.choice("format").expect("default value"),
        })
    }
}

fn export_page(
    path: &Path,
    format: ExportFormat,
    endpoint: &str,
    mut page: Value,
) -> Result<usize> {
    let rows = page["contents"].as_array().unwrap();
    let count = rows.len();
    match format {
        ExportFormat::Csv => crate::files::write(path, csv(rows))?,
        ExportFormat::Json => {
            let mut payload =
                json!({"endpoint":endpoint,"totalCount":page["totalCount"],"exportedAt":now()});
            payload["contents"] = page["contents"].take();
            crate::files::write_json(path, &payload)?;
        }
    }
    Ok(count)
}

pub(crate) fn export(session: &Session, output: &OutputOptions, args: &Export) -> Result<Output> {
    let format = args.format.name();
    let out = &args.out;
    let path = Path::new(out);
    let mut requests = Requests::default();
    let endpoint = match &args.scope {
        Scope::One(endpoint) => endpoint,
        Scope::All => return export_all(session, output, args, requests),
    };
    let page = requests.track(list_all(session, endpoint, &json!({}), output.verbose)?);
    let count = export_page(path, args.format, endpoint, page)?;
    Ok(requests.done(json!({"operation":"content.export","endpoint":endpoint,"format":format,"out":out,"count":count})))
}

fn export_all(
    session: &Session,
    output: &OutputOptions,
    args: &Export,
    mut requests: Requests,
) -> Result<Output> {
    let format = args.format.name();
    let out = &args.out;
    let path = Path::new(out);
    let dir = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(format))
    {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let endpoints = all_endpoints(session, &mut requests)?;
    if endpoints.is_empty() {
        return Err(Error::invalid(
            "No endpoints were found. Check API permissions.",
        ));
    }
    let (targets, mut skipped) = list_apis_of(session, &mut requests, endpoints)?;
    let mut exported = vec![];
    for name in targets {
        let Some(output) = try_list_all(session, &name, &json!({}), output.verbose)? else {
            skipped.push(json!({"endpoint":name,"reason":"non_list_endpoint"}));
            continue;
        };
        let page = requests.track(output);
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let file = dir.join(format!("{safe}.{format}"));
        let count = export_page(&file, args.format, &name, page)?;
        exported.push(json!({"endpoint":name,"out":file,"count":count}));
    }
    Ok(requests.done(json!({"operation":"content.export","mode":"all","format":format,"out":out,"endpointCount":exported.len(),"exported":exported,"skipped":skipped})))
}

fn stringify(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => v.to_string(),
    }
}

fn escape_csv(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

fn csv(rows: &[Value]) -> String {
    let mut columns = IndexSet::new();
    for row in rows {
        if let Some(fields) = row.as_object() {
            for (key, value) in fields {
                if !value.is_object() && !value.is_array() {
                    columns.insert(key.as_str());
                }
            }
        } else if !row.is_array() {
            columns.insert("value");
        }
    }
    if columns.is_empty() {
        return String::new();
    }
    let mut text = columns
        .iter()
        .map(|key| escape_csv(key))
        .collect::<Vec<_>>()
        .join(",");
    text.push('\n');
    for row in rows {
        for (i, key) in columns.iter().enumerate() {
            if i > 0 {
                text.push(',')
            }
            let cell = if *key == "value" && !row.is_object() {
                row
            } else {
                &row[*key]
            };
            if !cell.is_array() && !cell.is_object() && !cell.is_null() {
                text.push_str(&escape_csv(&stringify(cell)))
            }
        }
        text.push('\n');
    }
    text
}

pub(crate) struct Diff {
    pub endpoint: Endpoint,
    pub id: ContentId,
    pub draft_key: String,
}

impl Arguments for Diff {
    fn define() -> Vec<Arg> {
        vec![endpoint(), id(), draft_key().required(true)]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
            id: m.id()?,
            draft_key: m.required("draft-key"),
        })
    }
}

pub(crate) fn diff(session: &Session, output: &OutputOptions, args: &Diff) -> Result<Output> {
    let Diff {
        endpoint,
        id,
        draft_key,
    } = args;
    let mut requests = Requests::default();
    let published = requests.track(client::get_content(session, endpoint, id, &json!({}))?);
    let draft = requests.track(client::get_content(
        session,
        endpoint,
        id,
        &draft_query(Some(draft_key)),
    )?);
    let before = published.as_object().ok_or_else(|| {
        Error::api("content diff requires published response to be a JSON object.")
    })?;
    let after = draft
        .as_object()
        .ok_or_else(|| Error::api("content diff requires draft response to be a JSON object."))?;
    let mut keys: IndexSet<_> = before
        .keys()
        .chain(after.keys())
        .filter(|key| !SYSTEM_FIELDS.contains(&key.as_str()))
        .collect();
    keys.sort();
    let (mut added, mut removed, mut changed) = (vec![], vec![], vec![]);
    for key in keys {
        match (before.get(key), after.get(key)) {
            (None, Some(v)) => added.push(json!({"field":key,"value":v})),
            (Some(v), None) => removed.push(json!({"field":key,"value":v})),
            (Some(a), Some(b)) if a != b => changed.push(json!({"field":key,"before":a,"after":b})),
            _ => {}
        }
    }
    let has_diff = !added.is_empty() || !removed.is_empty() || !changed.is_empty();
    let data = match output.format {
        Format::Plain => {
            let mut lines = vec![];
            if !has_diff {
                lines.push("No differences.".to_owned())
            }
            for (symbol, entries) in [("+", added), ("-", removed), ("~", changed)] {
                for entry in entries {
                    let field = entry["field"].as_str().unwrap();
                    let value = if symbol == "~" {
                        format!(
                            "{} -> {}",
                            stringify(&entry["before"]),
                            stringify(&entry["after"])
                        )
                    } else {
                        stringify(&entry["value"])
                    };
                    lines.push(format!("{symbol} {field}: {value}"));
                }
            }
            Value::String(lines.join("\n"))
        }
        Format::Table => {
            let mut rows = vec![];
            for (kind, entries) in [("added", added), ("removed", removed), ("changed", changed)] {
                for entry in entries {
                    let mut row = json!({"type":kind});
                    row.as_object_mut()
                        .unwrap()
                        .extend(entry.as_object().unwrap().clone());
                    rows.push(row);
                }
            }
            Value::Array(rows)
        }
        Format::Auto => {
            json!({"operation":"content.diff","endpoint":endpoint,"id":id,"hasDiff":has_diff,"added":added,"removed":removed,"changed":changed})
        }
    };
    Ok(requests.done(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Kind;
    #[test]
    fn list_all_guards_total_and_limit() {
        let mut pages = [3, 2].into_iter();
        let result = paginate("notes", json!({"limit":1}), 100, true, |q| {
            assert_eq!(q["offset"], 2 - pages.len());
            Ok(Output::new(
                json!({"contents":[1],"totalCount":pages.next().unwrap()}),
            ))
        });
        let err = result.err().unwrap();
        assert_eq!(err.kind(), Kind::Api);
        assert_eq!(err.to_json(false)["details"]["previousTotalCount"], 3);
        let error = paginate("notes", json!({}), 1, false, |_| {
            Ok(Output::new(json!({"contents":[1,2],"totalCount":2})))
        })
        .err()
        .unwrap();
        assert!(error.message().contains("safety limit"));
        assert!(error.to_json(true).get("details").is_none());
    }
    #[test]
    fn offset_and_early_empty_page() {
        let output = paginate(
            "notes",
            json!({"limit":2,"offset":2,"q":"新"}),
            10,
            false,
            |q| {
                assert_eq!(q["q"], "新");
                let contents = if q["offset"] == 2 { vec![3] } else { vec![] };
                Ok(Output::with_id(
                    json!({"contents":contents,"totalCount":3}),
                    Some(q["offset"].to_string()),
                ))
            },
        )
        .unwrap()
        .expect("a list");
        assert_eq!(
            output.data,
            json!({"contents":[3],"totalCount":3,"offset":2,"limit":2})
        );
        assert_eq!(output.request_id.as_deref(), Some("3"));
    }
    #[test]
    fn csv_escapes_keeps_column_order_and_skips_nested_cells() {
        assert_eq!(
            csv(&[
                json!({"x":"one,\ntwo","skip":{},"z":true}),
                json!({"x":null,"y":"\"","z":[]})
            ]),
            "x,z,y\n\"one,\ntwo\",true,\n,,\"\"\"\"\n"
        );
        assert_eq!(csv(&[json!(1.0), json!(false)]), "value\n1.0\nfalse\n");
        assert_eq!(csv(&[json!({"nested":[]})]), "");
        assert_eq!(
            csv(&[json!({"id":"row","10":1.0,"2":0.000001,"01":true})]),
            "id,10,2,01\nrow,1.0,1e-6,true\n"
        );
    }
}
