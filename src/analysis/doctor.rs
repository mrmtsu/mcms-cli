use super::*;
use crate::content::list_all;

fn validate_rules(raw: &Value) -> Result<()> {
    if !raw.is_object() {
        return Err(Error::invalid("Doctor rules file must be a JSON object."));
    }
    if raw["endpoints"].is_null() {
        return Ok(());
    }
    let Some(endpoints) = raw["endpoints"].as_object() else {
        return Err(Error::invalid(
            "Doctor rules `endpoints` must be an object keyed by endpoint.",
        ));
    };
    for (ep, rules) in endpoints {
        if !rules.is_object() {
            return Err(Error::invalid(format!(
                "Doctor rules for endpoint \"{ep}\" must be an object."
            )));
        }
        let prefix = format!("Doctor rules endpoints.{ep}");
        for key in ["requireFields", "unique"] {
            if rules
                .get(key)
                .is_some_and(|v| !v.as_array().is_some_and(|a| a.iter().all(Value::is_string)))
            {
                return Err(Error::invalid(format!(
                    "{prefix}.{key} must be an array of strings."
                )));
            }
        }
        if rules.get("orphan").is_some_and(|v| !v.is_boolean()) {
            return Err(Error::invalid(format!(
                "{prefix}.orphan must be a boolean."
            )));
        }
        if let Some(stale) = rules.get("stale") {
            let Some(stale) = stale.as_array() else {
                return Err(Error::invalid(format!("{prefix}.stale must be an array.")));
            };
            for (i, item) in stale.iter().enumerate() {
                let name = format!("{prefix}.stale[{i}]");
                if !item.is_object() {
                    return Err(Error::invalid(format!("{name} must be an object.")));
                }
                if !item["field"].is_string() || !item["equals"].is_string() {
                    return Err(Error::invalid(format!(
                        "{name} requires string \"field\" and \"equals\"."
                    )));
                }
                if item["days"].as_f64().is_none_or(|n| n < 0.0) {
                    return Err(Error::invalid(format!(
                        "{name} requires a non-negative number \"days\"."
                    )));
                }
                if item.get("since").is_some_and(|v| !v.is_string()) {
                    return Err(Error::invalid(format!(
                        "{name}.since must be a string when present."
                    )));
                }
            }
        }
    }
    Ok(())
}

fn empty(v: &Value) -> bool {
    v.is_null()
        || v.as_str().is_some_and(|s| s.trim().is_empty())
        || v.as_array().is_some_and(Vec::is_empty)
}

fn selects(v: &Value) -> Vec<String> {
    index::items(v, true)
        .iter()
        .filter_map(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_number().map(ToString::to_string))
        })
        .collect()
}

fn ids(v: &Value) -> Vec<&str> {
    match v {
        Value::Array(items) => items.iter().flat_map(ids).collect(),
        Value::Object(_) => v["id"].as_str().into_iter().collect(),
        _ => v.as_str().filter(|s| !s.is_empty()).into_iter().collect(),
    }
}

fn relations(fields: &[Value]) -> impl Iterator<Item = (&str, &str)> {
    fields.iter().filter_map(|f| {
        let id = text(&f["fieldId"]);
        let to = text(&f["referencedApiEndpoint"]);
        (!id.is_empty() && !to.is_empty() && schema::kind(&f["kind"]) == "relation")
            .then_some((id, to))
    })
}

fn projection(fields: &[Value], rules: &Value) -> String {
    let targets: HashSet<_> = relations(fields).map(|(field, _)| field).collect();
    let mut keys: IndexSet<String> = ["id", "createdAt", "updatedAt"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let project = |id: &str| {
        if targets.contains(id) {
            format!("{id}.id")
        } else {
            id.to_owned()
        }
    };
    for field in fields {
        let id = text(&field["fieldId"]);
        if !id.is_empty()
            && (field["required"] == true
                || field["isUnique"] == true
                || matches!(schema::kind(&field["kind"]).as_str(), "select" | "relation"))
        {
            keys.insert(project(id));
        }
    }
    for key in ["requireFields", "unique"] {
        keys.extend(array(&rules[key]).iter().map(|id| project(text(id))));
    }
    for item in array(&rules["stale"]) {
        keys.insert(project(text(&item["field"])));
        keys.insert(item["since"].as_str().unwrap_or("updatedAt").into());
    }
    keys.into_iter().collect::<Vec<_>>().join(",")
}

#[derive(Default)]
struct Data {
    fields: Vec<Value>,
    records: Vec<Value>,
    total: usize,
}

fn fetch(
    session: &Session,
    verbose: bool,
    ep: &str,
    rules: &Value,
    report: &mut Report,
) -> Result<Data> {
    let mut data = Data::default();
    let name = &endpoint(ep)?;
    match client::get_api_info(session, name) {
        Ok(output)=>data.fields=schema::fields(&report.take(output)).to_vec(),
        Err(e)=>report.warnings.push(format!("Could not fetch the schema for \"{ep}\" ({}); schema-derived checks were skipped for it. Rules checks still ran.",e.message())),
    }
    let fields = projection(&data.fields, rules);
    let mut last_error = None;
    for query in [json!({"fields":fields,"limit":100}), json!({"limit":100})] {
        match list_all(session, name, &query, verbose) {
            Ok(output) => {
                let mut result = report.take(output);
                data.total = result["totalCount"].as_u64().unwrap_or_default() as usize;
                if let Value::Array(items) = result["contents"].take() {
                    data.records = items.into_iter().filter(Value::is_object).collect();
                    return Ok(data);
                }
            }
            Err(err) => last_error = Some(err),
        }
    }
    let single = report.take(client::list_content(session, name, &json!({}))?);
    if !single.is_object() {
        return Err(last_error.unwrap_or_else(|| {
            Error::api(format!("Failed to fetch contents for endpoint \"{ep}\"."))
        }));
    }
    report.warnings.push(format!(
        "Endpoint \"{ep}\" did not return a list; treated as a single-record API."
    ));
    data.records.push(single);
    data.total = 1;
    Ok(data)
}

fn content_ids(items: &[Value]) -> HashSet<String> {
    items
        .iter()
        .filter_map(|v| v["id"].as_str().map(str::to_owned))
        .collect()
}

fn fetch_ids(session: &Session, verbose: bool, target: &str) -> Option<HashSet<String>> {
    let target = &Endpoint::parse(target)?;
    for query in [json!({"fields":"id","limit":100}), json!({"limit":100})] {
        if let Ok(output) = list_all(session, target, &query, verbose) {
            return Some(content_ids(array(&output.data["contents"])));
        }
    }
    None
}

#[derive(serde::Serialize)]
struct Finding {
    check: &'static str,
    severity: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<String>,
    count: usize,
    examples: Vec<Value>,
}

fn id(v: &Value) -> &str {
    v["id"].as_str().unwrap_or("(no id)")
}

fn checks(
    data: &Data,
    rules: &Value,
    targets: &HashMap<&str, HashSet<String>>,
    incoming: Option<&HashSet<&str>>,
    now: i64,
    max: usize,
) -> Vec<Finding> {
    let mut findings = IndexMap::new();
    let mut add =
        |check: &'static str, severity: &'static str, field: &str, record: &Value, detail: &str| {
            let entry = findings
                .entry((check, field.to_owned()))
                .or_insert_with(|| Finding {
                    check,
                    severity,
                    field: (!field.is_empty()).then(|| field.to_owned()),
                    count: 0,
                    examples: vec![],
                });
            entry.count += 1;
            if entry.examples.len() < max {
                entry
                    .examples
                    .push(json!({"id":id(record),"detail":detail}));
            }
        };
    let mut unique = IndexMap::new();
    for field in &data.fields {
        let key = text(&field["fieldId"]);
        if key.is_empty() {
            continue;
        }
        if field["required"] == true {
            for record in &data.records {
                if empty(&record[key]) {
                    add(
                        "required-empty",
                        "warning",
                        key,
                        record,
                        "required field is empty",
                    );
                }
            }
        }
        match schema::kind(&field["kind"]).as_str() {
            "select" => {
                let allowed = schema::allowed(field);
                if !allowed.is_empty() {
                    for record in &data.records {
                        let bad: Vec<_> = selects(&record[key])
                            .into_iter()
                            .filter(|v| !allowed.contains(v))
                            .collect();
                        if !bad.is_empty() {
                            add(
                                "select-invalid",
                                "error",
                                key,
                                record,
                                &format!("value(s) not in schema options: {}", bad.join(", ")),
                            );
                        }
                    }
                }
            }
            "relation" => {
                let target = text(&field["referencedApiEndpoint"]);
                if let Some(found) = targets.get(target) {
                    for record in &data.records {
                        let broken: Vec<_> = ids(&record[key])
                            .into_iter()
                            .filter(|id| !found.contains(*id))
                            .collect();
                        if !broken.is_empty() {
                            add(
                                "relation-broken",
                                "error",
                                key,
                                record,
                                &format!(
                                    "referenced {target} id(s) not found: {}",
                                    broken.join(", ")
                                ),
                            );
                        }
                    }
                }
            }
            _ => {}
        }
        if field["isUnique"] == true {
            unique.insert(key, "schema isUnique");
        }
    }
    for key in array(&rules["unique"]).iter().map(text) {
        unique.entry(key).or_insert("rules.unique");
    }
    for (key, source) in unique {
        let mut seen = HashMap::new();
        for record in &data.records {
            let value = &record[key];
            if empty(value) {
                continue;
            }
            let value = value.to_string();
            if let Some(first) = seen.get(&value) {
                add(
                    "unique-duplicate",
                    "error",
                    key,
                    record,
                    &format!("duplicates {first} ({source}): {value}"),
                );
            } else {
                seen.insert(value, id(record));
            }
        }
    }
    for key in array(&rules["requireFields"]).iter().map(text) {
        for record in &data.records {
            if empty(&record[key]) {
                add(
                    "rule-required-empty",
                    "warning",
                    key,
                    record,
                    "field required by doctor rules is empty",
                );
            }
        }
    }
    for item in array(&rules["stale"]) {
        let key = text(&item["field"]);
        let equals = text(&item["equals"]);
        let days = item["days"].as_f64().unwrap_or_default();
        let since = item["since"].as_str().unwrap_or("updatedAt");
        for record in &data.records {
            let date = text(&record[since]);
            if selects(&record[key]).iter().any(|s| s == equals)
                && timestamp(date).is_some_and(|t| (now - t) as f64 > days * 86_400_000.0)
            {
                add(
                    "stale",
                    "warning",
                    key,
                    record,
                    &format!("{key}={equals} for more than {days} day(s) ({since}: {date})"),
                );
            }
        }
    }
    if rules["orphan"] != false
        && let Some(incoming) = incoming
    {
        for record in &data.records {
            if record["id"]
                .as_str()
                .is_some_and(|id| !incoming.contains(id))
            {
                add(
                    "orphan",
                    "info",
                    "",
                    record,
                    "not referenced by any checked endpoint",
                );
            }
        }
    }
    findings.into_values().collect()
}

const MAX_EXAMPLES: Range = Range {
    id: "max-examples",
    min: 0,
    max: 50,
};

pub(crate) struct Doctor {
    /// The one endpoint to check. The option parser rejects it next to
    /// `--endpoints`.
    endpoint: Option<Endpoint>,
    endpoints: Vec<String>,
    rules: Option<String>,
    max_examples: Number,
}

impl Arguments for Doctor {
    fn define() -> Vec<Arg> {
        vec![
            endpoint_arg().required(false).conflicts_with("endpoints"),
            endpoints(),
            file("rules", "JSON rules file"),
            number(MAX_EXAMPLES, "Maximum examples per issue (0-50)").default_value("5"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.optional_endpoint(),
            endpoints: selected(m),
            rules: m.text("rules"),
            max_examples: m.number(MAX_EXAMPLES),
        })
    }
}

pub(crate) fn doctor(session: &Session, output: &OutputOptions, args: &Doctor) -> Result<Output> {
    let verbose = output.verbose;
    let mut report = Report::default();
    let rules = if let Some(path) = &args.rules {
        let raw = read_json(path)?;
        validate_rules(&raw)?;
        raw
    } else {
        Value::Null
    };
    let mut endpoints = args.endpoints.clone();
    if let Some(ep) = &args.endpoint {
        endpoints.push(ep.to_string());
    } else if endpoints.is_empty() {
        endpoints = report.discover(session, true)?;
    }
    let max = args.max_examples.get()?.expect("default value") as usize;
    let mut datasets = IndexMap::new();
    for ep in &endpoints {
        datasets.insert(
            ep.as_str(),
            fetch(session, verbose, ep, &rules["endpoints"][ep], &mut report)?,
        );
    }
    let mut incoming: IndexMap<&str, HashSet<&str>> = IndexMap::new();
    for dataset in datasets.values() {
        for (field, to) in relations(&dataset.fields) {
            incoming
                .entry(to)
                .or_default()
                .extend(dataset.records.iter().flat_map(|r| ids(&r[field])));
        }
    }
    let mut targets = HashMap::new();
    for &to in incoming.keys() {
        if let Some(ids) = datasets
            .get(to)
            .map(|d| content_ids(&d.records))
            .or_else(|| fetch_ids(session, verbose, to))
        {
            targets.insert(to, ids);
        } else {
            report.warnings.push(format!(
                "Could not fetch relation target \"{to}\"; relation checks for it were skipped."
            ));
        }
    }
    let checked_at = now();
    let clock = timestamp(&checked_at).unwrap_or_default();
    let mut results = vec![];
    let mut totals = HashMap::from([("warning", 0usize), ("error", 0), ("info", 0)]);
    let mut records = 0;
    for (ep, data) in &datasets {
        let findings = checks(
            data,
            &rules["endpoints"][*ep],
            &targets,
            incoming.get(*ep),
            clock,
            max,
        );
        records += data.records.len();
        for finding in &findings {
            *totals.entry(finding.severity).or_default() += finding.count;
        }
        results.push(json!({"endpoint":ep,"totalCount":data.total,"checked":data.records.len(),"findings":findings}));
    }
    let mut payload = json!({"operation":"content.doctor","serviceDomain":session.service_domain,"checkedAt":checked_at,
        "rulesApplied":!rules.is_null(),"endpoints":results,"summary":{"endpoints":results.len(),"records":records,
        "errors":totals["error"],"warnings":totals["warning"],"infos":totals["info"]}});
    if !report.warnings.is_empty() {
        payload["warnings"] = json!(report.warnings);
    }
    Ok(Output::with_id(payload, report.request_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Exit;

    #[test]
    fn rules_reject_invalid_types() {
        for rules in [
            json!("invalid"),
            json!({"endpoints":[]}),
            json!({"endpoints":{"a":null}}),
            json!({"endpoints":{"a":{"requireFields":"x"}}}),
            json!({"endpoints":{"a":{"unique":[null]}}}),
            json!({"endpoints":{"a":{"orphan":"no"}}}),
            json!({"endpoints":{"a":{"stale":false}}}),
            json!({"endpoints":{"a":{"stale":[{}]}}}),
            json!({"endpoints":{"a":{"stale":[{"field":"s","equals":"x","days":-1}]}}}),
            json!({"endpoints":{"a":{"stale":[{"field":"s","equals":"x","days":0,"since":2}]}}}),
        ] {
            assert_eq!(
                validate_rules(&rules).unwrap_err().exit(),
                Exit::InvalidInput
            );
        }
        assert!(
            validate_rules(&json!({"endpoints":{"a":{"requireFields":[],"orphan":false}}})).is_ok()
        );
    }

    #[test]
    fn projection_and_counts_keep_zero_false_and_deduplicate_unique_sources() {
        let data = Data {
            fields: vec![
                json!({"fieldId":"title","required":true}),
                json!({"fieldId":"count","required":true}),
                json!({"fieldId":"flag","required":true}),
                json!({"fieldId":"key","isUnique":true}),
                json!({"fieldId":"feature","kind":"relation","referencedApiEndpoint":"features"}),
                json!({"fieldId":"status","kind":"select","options":["draft","done"]}),
            ],
            records: vec![
                json!({"id":"a","title":" ","count":0,"flag":false,"key":"same","status":"draft","createdAt":"2026-11-01","feature":{"id":"f1"}}),
                json!({"id":"b","title":null,"count":1,"flag":false,"key":"same","status":["draft"],"createdAt":"2026-11-10","feature":[{"id":"f1"},"bad"]}),
                json!({"id":"c","title":"Title","count":1,"flag":true,"key":"","status":"review","feature":{"id":"missing"}}),
            ],
            total: 3,
        };
        let rules = json!({"unique":["key"],"requireFields":["memo"],"stale":[{"field":"status","equals":"draft","days":7,"since":"createdAt"}]});
        assert_eq!(
            projection(&data.fields, &rules),
            "id,createdAt,updatedAt,title,count,flag,key,feature.id,status,memo"
        );
        let targets = HashMap::from([("features", HashSet::from(["f1".to_owned()]))]);
        let clock = timestamp("2026-11-14T00:00:00.000Z").unwrap();
        let findings = checks(&data, &rules, &targets, None, clock, 1);
        assert_eq!(
            findings
                .iter()
                .map(|f| (f.check, f.count))
                .collect::<Vec<_>>(),
            [
                ("required-empty", 2),
                ("relation-broken", 2),
                ("select-invalid", 1),
                ("unique-duplicate", 1),
                ("rule-required-empty", 3),
                ("stale", 1)
            ]
        );
        assert!(findings.iter().all(|f| f.examples.len() == 1));
        assert_eq!(findings[5].examples[0]["id"], "a");
        let incoming = HashSet::from(["a"]);
        let orphan = checks(&data, &rules, &targets, Some(&incoming), clock, 0);
        assert_eq!(orphan.last().unwrap().check, "orphan");
        assert_eq!(orphan.last().unwrap().count, 2);
        assert!(orphan.iter().all(|f| f.examples.is_empty()));
        let disabled = checks(
            &data,
            &json!({"orphan":false}),
            &targets,
            Some(&incoming),
            clock,
            5,
        );
        assert!(!disabled.iter().any(|f| f.check == "orphan"));
    }
}
