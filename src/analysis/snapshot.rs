use super::*;
use index::{Relation, items, relation_id};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

pub(super) const VERSION: &str = "content-snapshot/v1";

fn copy_field(
    source: &Value,
    dest: &mut Value,
    relation: &Relation,
    remaining: &str,
    depth: usize,
) {
    let (segment, tail) = remaining
        .split_once('.')
        .map_or((remaining, None), |(a, b)| (a, Some(b)));
    let key = segment.strip_suffix("[]").unwrap_or(segment);
    let child = &source[key];
    let Some(tail) = tail else {
        if relation.multiple {
            let ids: Vec<_> = items(child, true)
                .iter()
                .filter_map(relation_id)
                .map(|id| json!({"id":id}))
                .collect();
            if !ids.is_empty() || dest.get(key).is_none() {
                dest[key] = Value::Array(ids);
            }
        } else if let Some(id) = relation_id(child) {
            dest[key] = json!({"id":id});
        }
        return;
    };
    let copy = |item: &Value, kept: &mut Value| {
        if !kept.is_object() {
            *kept = json!({});
        }
        if item["fieldId"].is_string() {
            kept["fieldId"] = item["fieldId"].clone();
        }
        if item.is_object() && relation.matches(depth, item) {
            copy_field(item, kept, relation, tail, depth + 1);
        }
    };
    if key != segment {
        let Some(children) = child.as_array() else {
            return;
        };
        if !dest[key].is_array() {
            dest[key] = json!([]);
        }
        let kept = dest[key].as_array_mut().unwrap();
        // Preserve even non-matching items so concrete paths remain stable.
        kept.resize(children.len(), Value::Null);
        for (item, slot) in children.iter().zip(kept) {
            copy(item, slot);
        }
    } else if child.is_object() && relation.matches(depth, child) {
        copy(child, &mut dest[key]);
    }
}

fn prune(record: &Value, label: Option<&str>, relations: &[&Relation]) -> Value {
    let mut kept = json!({});
    for key in std::iter::once("id").chain(label) {
        if !text(&record[key]).is_empty() {
            kept[key] = record[key].clone();
        }
    }
    for relation in relations {
        copy_field(record, &mut kept, relation, &relation.field_path, 0);
    }
    kept
}

fn document(mut data: Dataset, apis: Vec<Value>) -> Value {
    let scope = data.scope(false);
    let mut contents = vec![];
    for ep in &data.endpoints {
        let Some(mut records) = data.records.remove(ep) else {
            continue;
        };
        if !data.full {
            let fields = data.model.fields(ep, None);
            for record in &mut records {
                *record = prune(record, data.model.label(ep), &fields);
            }
        }
        let mut entry = json!({"endpoint":ep});
        entry["records"] = Value::Array(records);
        contents.push(entry);
    }
    let mut doc = json!({"version":VERSION,"pulledAt":data.pulled_at,"serviceDomain":data.domain,"scope":scope});
    doc["apis"] = Value::Array(apis);
    doc["contents"] = Value::Array(contents);
    doc
}

fn save(path: &Path, doc: &Value) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.set_len(0)?;
    let mut writer = std::io::BufWriter::new(file);
    crate::js_json::write_pretty(&mut writer, doc)?;
    writer.flush()?;
    Ok(())
}

pub(super) fn capture(ctx: &Ctx) -> Result<Output> {
    let path=ctx.get("out").filter(|s|!s.is_empty()).ok_or_else(||Error::invalid("Missing --out <path>: the snapshot file to write. Use `microcms content snapshot diff <before> <after>` to compare snapshots."))?;
    let mut report = Report::default();
    let (data, apis) = Dataset::live(ctx, csv(ctx.get("endpoints")), None, &mut report)?;
    report.warnings.push(if data.full {
        "The snapshot stores full published contents, including bodies. Treat the file as sensitive: do not commit or share it as-is."
    } else {
        "The snapshot stores content ids, display labels and reference values only; bodies and other fields are not stored. Use --full to store records as fetched."
    }.into());
    for Unknown { endpoint, reason } in &data.unknown {
        report.warnings.push(if let Some(reason)=reason.strip_prefix("schema: ") {
            format!("Could not fetch the schema for \"{endpoint}\" ({reason}); it is recorded as unknown in the snapshot.")
        } else {
            let reason=reason.strip_prefix("contents: ").unwrap_or(reason);
            format!("Could not scan \"{endpoint}\" ({reason}); it is recorded as unknown in the snapshot, not as zero records.")
        });
    }
    let records: usize = data.records.values().map(Vec::len).sum();
    let response = json!({
        "operation":"content.snapshot","out":path,"version":VERSION,"serviceDomain":data.domain,"pulledAt":data.pulled_at,
        "scope":data.scope(true),
        "summary":{"endpoints":data.endpoints.len(),"records":records,"unknownEndpoints":data.unknown.len()},
        "warnings":report.warnings
    });
    save(Path::new(path), &document(data, apis))?;
    Ok(Output::with_id(response, report.request_id))
}

// Validate the entire scope before making any result available. In
// particular a failed capture cannot be interpreted as zero records.
pub(super) fn parse(mut raw: Value, path: &str) -> Result<Dataset> {
    let invalid = |problem: &str| {
        Error::invalid(format!(
            "Invalid content snapshot in {path}: {problem}. Create one with `microcms content snapshot --out <file>`."
        ))
    };
    if !raw.is_object() {
        return Err(invalid("expected a JSON object"));
    }
    let version = text(&raw["version"]);
    if version.is_empty() {
        return Err(invalid(&format!("missing \"version\": \"{VERSION}\"")));
    }
    if version != VERSION {
        return Err(Error::invalid(format!(
            "Unsupported content snapshot version in {path}: \"{version}\". This CLI reads \"{VERSION}\"; re-create the snapshot with `microcms content snapshot --out <file>`."
        )));
    }
    let pulled_at = text(&raw["pulledAt"]).to_owned();
    if timestamp(&pulled_at).is_none() {
        return Err(invalid("\"pulledAt\" must be an ISO 8601 timestamp string"));
    }
    if !raw
        .get("serviceDomain")
        .is_some_and(|v| v.is_string() || v.is_null())
    {
        return Err(invalid("\"serviceDomain\" must be a string or null"));
    }
    let scope = &raw["scope"];
    if !scope.is_object() {
        return Err(invalid("\"scope\" must be an object"));
    }
    let (Some(published), Some(full)) = (scope["publishedOnly"].as_bool(), scope["full"].as_bool())
    else {
        return Err(invalid(
            "\"scope.publishedOnly\" and \"scope.full\" must be booleans",
        ));
    };
    let entries = array(&scope["endpoints"]);
    if entries.is_empty() {
        return Err(invalid("\"scope.endpoints\" must be a non-empty array"));
    }
    let named = |entry: &Value| !text(&entry["endpoint"]).trim().is_empty();
    if entries.iter().any(|v| {
        !named(v)
            || !v.get("recordCount").is_some_and(|n| {
                n.is_null() || n.as_f64().is_some_and(|n| n >= 0.0 && n.fract() == 0.0)
            })
    }) {
        return Err(invalid(
            "\"scope.endpoints\" entries must be {endpoint, recordCount: number | null}",
        ));
    }
    let unknown_entries = scope["unknownEndpoints"]
        .as_array()
        .ok_or_else(|| invalid("\"scope.unknownEndpoints\" must be an array"))?;
    if unknown_entries
        .iter()
        .any(|v| !named(v) || text(&v["reason"]).is_empty())
    {
        return Err(invalid(
            "\"scope.unknownEndpoints\" entries must be {endpoint, reason}",
        ));
    }
    let (Some(apis), Some(contents)) = (raw["apis"].as_array(), raw["contents"].as_array()) else {
        return Err(invalid("\"apis\" and \"contents\" must be arrays"));
    };
    if apis.iter().any(|v| !named(v) || !v["api"].is_object()) {
        return Err(invalid("\"apis\" entries must be {endpoint, api}"));
    }
    if contents.iter().any(|v| {
        !named(v)
            || !v["records"]
                .as_array()
                .is_some_and(|r| r.iter().all(Value::is_object))
    }) {
        return Err(invalid(
            "\"contents\" entries must be {endpoint, records: object[]}",
        ));
    }
    let names: HashSet<_> = entries.iter().map(|v| text(&v["endpoint"])).collect();
    for (label, list) in [
        ("scope.endpoints", entries),
        ("scope.unknownEndpoints", unknown_entries),
        ("apis", apis),
        ("contents", contents),
    ] {
        let list_names: IndexSet<_> = list.iter().map(|v| text(&v["endpoint"])).collect();
        if list_names.len() != list.len() {
            return Err(invalid(&format!("duplicate endpoint in \"{label}\"")));
        }
        if let Some(name) = list_names.iter().find(|n| !names.contains(**n)) {
            return Err(invalid(&format!(
                "\"{label}\" lists \"{name}\", which is not in the scope"
            )));
        }
    }
    let mut data = Dataset {
        domain: raw["serviceDomain"].as_str().map(str::to_owned),
        pulled_at,
        published,
        full,
        model: Model::new(apis)?,
        endpoints: entries
            .iter()
            .map(|v| text(&v["endpoint"]).to_owned())
            .collect(),
        unknown: unknown_entries
            .iter()
            .map(|v| Unknown {
                endpoint: text(&v["endpoint"]).to_owned(),
                reason: text(&v["reason"]).to_owned(),
            })
            .collect(),
        records: HashMap::new(),
    };
    for entry in entries {
        let ep = text(&entry["endpoint"]);
        let unknown = data.unknown.iter().any(|u| u.endpoint == ep);
        let records = contents
            .iter()
            .find(|v| v["endpoint"] == ep)
            .map(|v| array(&v["records"]));
        let Some(count) = entry["recordCount"].as_f64() else {
            if !unknown {
                return Err(invalid(&format!(
                    "\"{ep}\" has no recordCount but is not listed as unknown"
                )));
            }
            if records.is_some() {
                return Err(invalid(&format!(
                    "\"{ep}\" is unknown but carries contents"
                )));
            }
            continue;
        };
        if unknown {
            return Err(invalid(&format!(
                "\"{ep}\" is listed as unknown but has a recordCount"
            )));
        }
        let Some(records) = records.filter(|_| data.model.labels.contains_key(ep)) else {
            return Err(invalid(&format!(
                "\"{ep}\" is counted as scanned but its schema or contents are missing"
            )));
        };
        if records.len() as f64 != count {
            return Err(invalid(&format!(
                "\"{ep}\" recordCount is {count} but {} records are stored",
                records.len()
            )));
        }
        check_record_ids(ep, records).map_err(|reason| invalid(&reason))?;
    }
    for entry in raw["contents"].as_array_mut().unwrap() {
        if let Value::Array(records) = entry["records"].take() {
            data.records
                .insert(text(&entry["endpoint"]).to_owned(), records);
        }
    }
    Ok(data)
}
