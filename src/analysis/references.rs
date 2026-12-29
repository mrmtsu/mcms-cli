use super::*;
use index::Content;

fn not_found(report: &mut Report, ep: &str, id: &str) -> Value {
    report.warnings.push(format!("Target content \"{id}\" was not found among the published contents of \"{ep}\"; its display name is unavailable."));
    Name::NotFound.json()
}

fn expanded<'a>(contents: &[Content<'a>], id: &str) -> Option<Name<'a>> {
    contents.iter().flat_map(|c| &c.fields).find_map(|field| {
        let position = field.ids.iter().position(|k| *k == id)?;
        field.names[position]
    })
}

fn fetch_names(
    reader: &Reader,
    ep: &str,
    ids: &[&str],
    field: Option<&str>,
    report: &mut Report,
) -> Result<HashMap<String, Value>> {
    let name = endpoint(ep)?;
    let mut names = HashMap::new();
    let fields = field.map_or_else(|| "id".into(), |f| format!("id,{f}"));
    for chunk in ids.chunks(100) {
        let query = json!({"ids":chunk.join(","),"limit":100,"fields":fields});
        let data = report.take(reader.list_content(&name, &query)?);
        if !data.is_object() {
            continue;
        }
        let records = data["contents"]
            .as_array()
            .map_or(std::slice::from_ref(&data), Vec::as_slice);
        for item in records.iter().filter(|v| v.is_object()) {
            names
                .entry(record_id(item, ep).to_owned())
                .or_insert_with(|| Name::Checked(label_of(item, field)).json());
        }
    }
    Ok(names)
}

/// What a scan found, as the reports below need it.
pub(super) struct Found<'a, 'b> {
    pub source: &'a Source,
    pub data: &'a Dataset,
    pub contents: &'a [Content<'b>],
    /// The number of endpoints that could not be read.
    pub unknown: usize,
}

/// The display name of each of `ids` in the endpoint `ep`, with how far it
/// can be trusted. Names missing from the scan are fetched if the source is
/// the live service.
fn names(found: &Found, ep: &str, ids: &[&str], report: &mut Report) -> Value {
    let Found { data, contents, .. } = *found;
    let mut names = json!({});
    let mut pending = Vec::new();
    let records = data.records.get(ep);
    let field = data.model.label(ep);
    let mut by_id = HashMap::new();
    if let Some(records) = records {
        for record in records {
            by_id.entry(record_id(record, ep)).or_insert(record);
        }
    }
    for &id in ids {
        names[id] = if let Some(record) = by_id.get(id) {
            Name::Checked(label_of(record, field)).json()
        } else if let Some(expanded) = expanded(contents, id) {
            expanded.json()
        } else if records.is_some() {
            not_found(report, ep, id)
        } else if let Some(unknown) = data.unknown.iter().find(|item| item.endpoint == ep) {
            report.warnings.push(format!(
                "The display name of \"{ep}/{id}\" is unknown: \"{ep}\" could not be read ({}).",
                unknown.reason
            ));
            Name::Unknown.json()
        } else {
            match found.source {
                Source::Snapshot(_) => report.warnings.push(format!("The display name of \"{ep}/{id}\" is unknown: \"{ep}\" is not in the snapshot scope ({}).",data.endpoints.join(", "))),
                Source::Live(_) => pending.push(id),
            }
            Name::Unknown.json()
        };
    }
    let reader = match found.source {
        Source::Snapshot(_) => return names,
        Source::Live(reader) => reader,
    };
    if pending.is_empty() {
        return names;
    }
    let field = if data.model.labels.contains_key(ep) {
        field
    } else {
        let schema = endpoint(ep)
            .and_then(|name| reader.get_api_info(&name))
            .and_then(|output| Model::new(&[json!({"endpoint":ep,"api":report.take(output)})]));
        match schema {
            Ok(model) => model.label(ep),
            Err(err) => {
                for id in pending {
                    report.warnings.push(format!("Could not fetch the schema of \"{ep}\" ({}); the display name of \"{ep}/{id}\" is unknown, not empty.",err.message()));
                }
                return names;
            }
        }
    };
    match fetch_names(reader, ep, &pending, field, report) {
        Ok(mut fetched) => {
            for id in pending {
                names[id] = fetched
                    .remove(id)
                    .unwrap_or_else(|| not_found(report, ep, id));
            }
        }
        Err(err) => {
            for id in pending {
                report.warnings.push(format!("Could not fetch the display name of \"{ep}/{id}\" ({}); it is unknown, not empty.",err.message()));
            }
        }
    }
    names
}

fn references(contents: &[Content<'_>], id: &str) -> (Vec<Value>, usize) {
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for c in contents {
        for field in &c.fields {
            for (i, &target) in field.ids.iter().enumerate() {
                if target != id {
                    continue;
                }
                seen.insert(c.node.key);
                let multiple = field.relation.multiple;
                items.push(json!({"endpoint":c.node.key.0,"contentId":c.node.key.1,"displayName":c.node.label,
                    "fieldPath":field.path,"index":multiple.then_some(i),"multiple":multiple}));
            }
        }
    }
    (items, seen.len())
}

struct Plan<'a> {
    summary: Value,
    contents: Vec<Value>,
    ids: Vec<&'a str>,
    warnings: Vec<String>,
}

/// One item of `--exclude`: a record to leave unchanged, written as a content
/// ID (in any endpoint) or as `endpoint:ID`. The ID follows the rule for every
/// content ID: no whitespace around it.
#[derive(PartialEq, Eq, Hash, serde::Serialize)]
#[serde(transparent)]
pub(crate) struct Exclusion(String);

impl Exclusion {
    fn parse(item: &str) -> Option<Self> {
        let id = item.split_once(':').map_or(item, |(_, id)| id);
        (item.trim() == item && id.trim_start() == id).then(|| Self(item.to_owned()))
    }

    /// A comma-separated list as accepted by `--exclude`. Empty items are
    /// skipped and a repeated item is kept once. `None` if an ID has
    /// whitespace around it, including a space after a comma.
    pub fn list(text: &str) -> Option<Vec<Self>> {
        let mut items = IndexSet::new();
        for item in text.split(',').filter(|item| !item.trim().is_empty()) {
            items.insert(Self::parse(item)?);
        }
        Some(items.into_iter().collect())
    }

    fn covers(&self, endpoint: &str, id: &str) -> bool {
        let scoped = self
            .0
            .strip_prefix(endpoint)
            .and_then(|rest| rest.strip_prefix(':'));
        self.0 == id || scoped == Some(id)
    }

    /// The ID, if the item names no endpoint.
    fn in_any_endpoint(&self) -> Option<&str> {
        (!self.0.contains(':')).then_some(&self.0)
    }
}

fn plan<'a>(
    contents: &[Content<'a>],
    from: &'a str,
    to: &'a str,
    excluded: &[Exclusion],
    only_changed: bool,
) -> Plan<'a> {
    let (mut referencing, mut changed, mut duplicates, mut remaining, mut before, mut after) =
        (0, 0, 0, 0, 0, 0);
    let mut returned = vec![];
    let mut by_id: HashMap<&str, IndexSet<&str>> = HashMap::new();
    let mut ids = BTreeSet::from([from, to]);
    for content in contents {
        let (ep, id) = content.node.key;
        let excluded = excluded.iter().any(|e| e.covers(ep, id));
        let mut fields = Vec::new();
        let (mut source, mut target) = (false, false);
        let mut mentioned = vec![];
        for f in &content.fields {
            let has_source = f.ids.contains(&from);
            let has_target = f.ids.contains(&to);
            if !has_source && !has_target {
                continue;
            }
            source |= has_source;
            target |= has_target;
            let replaced = if !excluded && has_source {
                f.ids
                    .iter()
                    .map(|&id| if id == from { to } else { id })
                    .collect::<IndexSet<_>>()
                    .into_iter()
                    .collect()
            } else {
                f.ids.clone()
            };
            let removed = f.ids.len() - replaced.len();
            duplicates += removed;
            mentioned.extend_from_slice(&f.ids);
            fields.push(json!({"fieldPath":f.path,"multiple":f.relation.multiple,"before":f.ids,"after":replaced,"duplicatesRemoved":removed}));
        }
        if fields.is_empty() {
            continue;
        }
        by_id.entry(id).or_default().insert(ep);
        let changes = source && !excluded;
        referencing += usize::from(source);
        remaining += usize::from(source && excluded);
        changed += usize::from(changes);
        before += usize::from(target);
        after += usize::from(target || changes);
        if !only_changed || changes {
            ids.extend(mentioned);
            returned.push(json!({"endpoint":ep,"contentId":id,"displayName":content.node.label,"excluded":excluded,"changed":changes,"fields":fields}));
        }
    }
    let mut warnings = vec![];
    for entry in excluded.iter().filter_map(Exclusion::in_any_endpoint) {
        if let Some(endpoints) = by_id.get(entry).filter(|e| e.len() > 1) {
            let list = endpoints.iter().copied().collect::<Vec<_>>().join(", ");
            warnings.push(format!("--exclude \"{entry}\" has no endpoint and matched contents in {list}. Use endpoint:contentId to exclude only one."));
        }
    }
    let summary = json!({"scannedContents":contents.len(),"referencingContents":referencing,"changedContents":changed,
        "duplicatesRemoved":duplicates,"remainingSourceContents":remaining,"targetContentsBefore":before,"targetContentsAfter":after});
    Plan {
        summary,
        contents: returned,
        ids: ids.into_iter().collect(),
        warnings,
    }
}

pub(super) fn append_references(
    args: &References,
    found: &Found,
    scope: Value,
    report: &mut Report,
    payload: &mut Value,
) {
    let ep = args.endpoint.as_str();
    let id = args.id.as_str();
    let (items, count) = references(found.contents, id);
    let resolved = names(found, ep, &[id], report);
    payload["target"] = json!({"endpoint":ep,"contentId":id,"displayName":resolved[id]["displayName"],"displayNameStatus":resolved[id]["displayNameStatus"]});
    payload["scope"] = scope;
    payload["summary"] = json!({"referencingContents":count,"referencePlaces":items.len(),"unknownEndpoints":found.unknown});
    payload["references"] = Value::Array(items);
}

pub(super) fn append_plan(
    args: &MergePlan,
    found: &Found,
    scope: Value,
    report: &mut Report,
    payload: &mut Value,
) {
    let ep = args.endpoint.as_str();
    let from = args.from.as_str();
    let to = args.to.as_str();
    let excluded = &args.exclude;
    let only = args.only_changed;
    let mut plan = plan(found.contents, from, to, excluded, only);
    let resolved = names(found, ep, &plan.ids, report);
    report.warnings.extend(plan.warnings);
    payload["target"] = json!({"endpoint":ep,"from":from,"to":to,
        "fromDisplayName":resolved[from]["displayName"],"fromDisplayNameStatus":resolved[from]["displayNameStatus"],
        "toDisplayName":resolved[to]["displayName"],"toDisplayNameStatus":resolved[to]["displayNameStatus"]});
    payload["excluded"] = json!(excluded);
    payload["scope"] = scope;
    plan.summary["unknownEndpoints"] = json!(found.unknown);
    payload["summary"] = plan.summary;
    payload["filter"] = json!({"onlyChanged":only,"returnedContents":plan.contents.len()});
    payload["entities"] = json!({(ep):resolved});
    payload["contents"] = Value::Array(plan.contents);
}
