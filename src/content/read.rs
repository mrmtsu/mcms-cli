use super::{Requests, SYSTEM_FIELDS, api_error};
use crate::{Ctx, Error, Output, Result, client, integer, locale_cmp, now, schema};
use indexmap::IndexSet;
use serde_json::{Value, json};
use std::{env, fs, path::Path};

pub(super) fn draft_query(ctx: &Ctx) -> Value {
    match ctx.get("draft-key") {
        Some(key) => json!({"draftKey":key}),
        None => json!({}),
    }
}

pub(super) fn list(ctx: &Ctx, endpoint: &str) -> Result<Output> {
    let mut query = json!({});
    for (key, min, max) in [("limit", 1, 100), ("offset", 0, 100_000)] {
        if let Some(n) = integer(key, ctx.get(key), Some(min), Some(max))? {
            query[key] = json!(n)
        }
    }
    if ctx.path == "content meta list" {
        return client::list_content_meta(ctx, endpoint, &query);
    }
    for key in ["orders", "q", "filters", "fields", "ids"] {
        if let Some(s) = ctx.get(key) {
            query[key] = json!(s)
        }
    }
    if let Some(depth) = integer("depth", ctx.get("depth"), Some(0), Some(3))? {
        query["depth"] = json!(depth)
    }
    if let Some(key) = ctx.get("draft-key") {
        query["draftKey"] = json!(key)
    }
    if ctx.has("all") {
        list_all(ctx, endpoint, &query)
    } else {
        client::list_content(ctx, endpoint, &query)
    }
}

const MAX_PAGES: usize = 10_000;
const BAD_SHAPE: &str = "--all requires a list response containing `contents` and `totalCount`.";

pub(crate) fn list_all(ctx: &Ctx, endpoint: &str, query: &Value) -> Result<Output> {
    let max_items = env::var("MICROCMS_CONTENT_ALL_MAX_ITEMS")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(100_000);
    paginate(endpoint, query.clone(), max_items, ctx.verbose, |next| {
        client::list_content(ctx, endpoint, next)
    })
}

fn paginate(
    endpoint: &str,
    mut query: Value,
    max: usize,
    verbose: bool,
    mut fetch: impl FnMut(&Value) -> Result<Output>,
) -> Result<Output> {
    let limit = query["limit"].as_u64().unwrap_or(100);
    let start = query["offset"].as_u64().unwrap_or(0);
    query["limit"] = json!(limit);
    let mut merged = Vec::new();
    let mut total = None;
    for _ in 0..MAX_PAGES {
        let offset = start + merged.len() as u64;
        query["offset"] = json!(offset);
        let mut output = fetch(&query)?;
        let count = output.data["totalCount"]
            .as_u64()
            .ok_or_else(|| api_error(BAD_SHAPE))?;
        let page = output
            .data
            .get_mut("contents")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| api_error(BAD_SHAPE))?;
        if total.is_some_and(|previous| previous != count) {
            let err = api_error(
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
            let err = api_error(format!(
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
            return Ok(Output::with_id(data, output.request_id));
        }
    }
    let err = api_error(format!(
        "--all stopped after {MAX_PAGES} pages (safety cap). Narrow filters or lower result size."
    ));
    Err(if verbose {
        err.details(json!({"endpoint":endpoint,"pages":MAX_PAGES}))
    } else {
        err
    })
}

pub(super) fn out_path(ctx: &Ctx) -> Result<&str> {
    ctx.get("out")
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::invalid("Output path is required."))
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

pub(super) fn targets(ctx: &Ctx, requests: &mut Requests) -> Result<(Vec<String>, Vec<Value>)> {
    let endpoints = schema::api_endpoints(&requests.track(client::list_apis(ctx)?));
    if endpoints.is_empty() && ctx.path == "content export" {
        return Err(Error::invalid(
            "No endpoints were found. Check API permissions.",
        ));
    }
    let (mut targets, mut skipped) = (vec![], vec![]);
    for endpoint in endpoints {
        let info = requests.track(client::get_api_info(ctx, &endpoint)?);
        if object_api(&info) {
            skipped.push(json!({"endpoint":endpoint,"reason":"object_api"}))
        } else {
            targets.push(endpoint)
        }
    }
    Ok((targets, skipped))
}

fn export_page(path: &Path, format: &str, endpoint: &str, mut page: Value) -> Result<usize> {
    let rows = page["contents"].as_array().unwrap();
    let count = rows.len();
    let body = if format == "csv" {
        csv(rows)
    } else {
        let mut payload =
            json!({"endpoint":endpoint,"totalCount":page["totalCount"],"exportedAt":now()});
        payload["contents"] = page["contents"].take();
        crate::js_json::json_file(&payload)
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?
    }
    fs::write(path, body)?;
    Ok(count)
}

pub(super) fn export(ctx: &Ctx, endpoint: &str) -> Result<Output> {
    let raw = ctx.get("format").unwrap_or("json");
    let format = raw.trim().to_lowercase();
    if !matches!(format.as_str(), "json" | "csv") {
        return Err(Error::invalid(format!(
            "Invalid format: {raw}. Expected json or csv."
        )));
    }
    let out = out_path(ctx)?;
    let path = Path::new(out);
    let mut requests = Requests::default();
    if !ctx.has("all") {
        if endpoint.is_empty() {
            return Err(Error::invalid("Endpoint is required unless --all is set."));
        }
        let page = requests.track(list_all(ctx, endpoint, &json!({}))?);
        let count = export_page(path, &format, endpoint, page)?;
        return Ok(requests.done(json!({"operation":"content.export","endpoint":endpoint,"format":format,"out":out,"count":count})));
    }
    if !endpoint.is_empty() {
        return Err(Error::invalid(
            "Do not pass <endpoint> together with --all.",
        ));
    }
    let dir = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(&format))
    {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let dir = super::joined_dir(dir);
    let (targets, mut skipped) = targets(ctx, &mut requests)?;
    let mut exported = vec![];
    for name in targets {
        let page = match list_all(ctx, &name, &json!({})) {
            Ok(output) => requests.track(output),
            Err(e)
                if e.code == "API_ERROR"
                    && e.message
                        .contains("list response containing `contents` and `totalCount`") =>
            {
                skipped.push(json!({"endpoint":name,"reason":"non_list_endpoint"}));
                continue;
            }
            Err(e) => return Err(e),
        };
        let safe: String = name
            .encode_utf16()
            .map(|c| match u8::try_from(c) {
                Ok(b) if b.is_ascii_alphanumeric() || b"._-".contains(&b) => b as char,
                _ => '_',
            })
            .collect();
        let file = dir.join(format!("{safe}.{format}"));
        let count = export_page(&file, &format, &name, page)?;
        exported.push(json!({"endpoint":name,"out":file,"count":count}));
    }
    Ok(requests.done(json!({"operation":"content.export","mode":"all","format":format,"out":out,"endpointCount":exported.len(),"exported":exported,"skipped":skipped})))
}

fn stringify(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => crate::js_json::compact_json(v),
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
            let mut entries: Vec<_> = fields.iter().collect();
            entries.sort_by_key(|(key, _)| crate::js_json::index_key(key));
            for (key, value) in entries {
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

pub(super) fn diff(ctx: &Ctx, endpoint: &str, id: &str) -> Result<Output> {
    let mut requests = Requests::default();
    let published = requests.track(client::get_content(ctx, endpoint, id, &json!({}))?);
    let draft = requests.track(client::get_content(ctx, endpoint, id, &draft_query(ctx))?);
    let before = published.as_object().ok_or_else(|| {
        api_error("content diff requires published response to be a JSON object.")
    })?;
    let after = draft
        .as_object()
        .ok_or_else(|| api_error("content diff requires draft response to be a JSON object."))?;
    let mut keys: IndexSet<_> = before
        .keys()
        .chain(after.keys())
        .filter(|key| !SYSTEM_FIELDS.contains(&key.as_str()))
        .collect();
    keys.sort_by(|l, r| locale_cmp(l, r));
    let (mut added, mut removed, mut changed) = (vec![], vec![], vec![]);
    for key in keys {
        match (before.get(key), after.get(key)) {
            (None, Some(v)) => added.push(json!({"field":key,"value":v})),
            (Some(v), None) => removed.push(json!({"field":key,"value":v})),
            (Some(a), Some(b)) if !crate::js_json::same_json(a, b, true) => {
                changed.push(json!({"field":key,"before":a,"after":b}))
            }
            _ => {}
        }
    }
    let has_diff = !added.is_empty() || !removed.is_empty() || !changed.is_empty();
    let data = if ctx.has("plain") {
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
    } else if ctx.has("table") {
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
    } else {
        json!({"operation":"content.diff","endpoint":endpoint,"id":id,"draftKey":ctx.get("draft-key"),"hasDiff":has_diff,"added":added,"removed":removed,"changed":changed})
    };
    Ok(requests.done(data))
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(err.code, "API_ERROR");
        assert_eq!(err.details.unwrap()["previousTotalCount"], 3);
        let error = paginate("notes", json!({}), 1, false, |_| {
            Ok(Output::new(json!({"contents":[1,2],"totalCount":2})))
        })
        .err()
        .unwrap();
        assert!(error.message.contains("safety limit"));
        assert!(error.details.is_none());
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
        .unwrap();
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
        assert_eq!(csv(&[json!(1.0), json!(false)]), "value\n1\nfalse\n");
        assert_eq!(csv(&[json!({"nested":[]})]), "");
        assert_eq!(
            csv(&[json!({"id":"row","10":1.0,"2":0.000001,"01":true})]),
            "2,10,id,01\n0.000001,1,row,true\n"
        );
    }
}
