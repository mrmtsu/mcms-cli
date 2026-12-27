use super::{
    fields::{allowed, fields, flag, hint, kind, string},
    locale_cmp, normalize_schemas,
};
use indexmap::IndexMap;
use serde_json::{Value, json};

fn comparable(api: &Value) -> IndexMap<&str, Value> {
    let mut result = IndexMap::new();
    for field in fields(api) {
        let Some(id) = string(&field["fieldId"]) else {
            continue;
        };
        let kind = hint(field).unwrap_or_else(|| kind(&field["kind"]));
        let mut values = allowed(field);
        values.sort_by(|a, b| locale_cmp(a, b));
        result.insert(
            id,
            json!({
                "fieldId":id,"kind":(!kind.is_empty()).then_some(kind),
                "required":flag(&field["required"]),"allowedValues":values
            }),
        );
    }
    result.sort_by(|a, _, b, _| locale_cmp(a, b));
    result
}

fn extras<'a, T>(a: &IndexMap<&'a str, T>, b: &IndexMap<&str, T>) -> Vec<&'a str> {
    a.keys().copied().filter(|k| !b.contains_key(*k)).collect()
}

pub(super) fn compare(before: &Value, after: &Value) -> Value {
    let previous: IndexMap<_, _> = normalize_schemas(before).into_iter().collect();
    let current: IndexMap<_, _> = normalize_schemas(after).into_iter().collect();
    let endpoints_added = extras(&current, &previous);
    let endpoints_removed = extras(&previous, &current);
    let mut endpoints = vec![];
    let (mut added_count, mut removed_count, mut changed_count) = (0, 0, 0);
    for (id, api) in current {
        let Some(original) = previous.get(id) else {
            continue;
        };
        let old = comparable(original);
        let new = comparable(api);
        let added = extras(&new, &old);
        let removed = extras(&old, &new);
        let mut changed = vec![];
        for (field, after) in &new {
            let Some(before) = old.get(field) else {
                continue;
            };
            let changes: Vec<_> = ["kind", "required", "allowedValues"]
                .into_iter()
                .filter(|k| before[k] != after[k])
                .map(|k| json!({"key":k,"before":before[k],"after":after[k]}))
                .collect();
            if !changes.is_empty() {
                changed
                    .push(json!({"fieldId":field,"changes":changes,"before":before,"after":after}));
            }
        }
        if added.is_empty() && removed.is_empty() && changed.is_empty() {
            continue;
        }
        added_count += added.len();
        removed_count += removed.len();
        changed_count += changed.len();
        endpoints.push(json!({"endpoint":id,"added":added,"removed":removed,"changed":changed}));
    }
    json!({
        "hasDiff":!endpoints_added.is_empty()||!endpoints_removed.is_empty()||!endpoints.is_empty(),
        "summary":{"endpointsAdded":endpoints_added.len(),"endpointsRemoved":endpoints_removed.len(),
            "fieldsAdded":added_count,"fieldsRemoved":removed_count,"fieldsChanged":changed_count},
        "endpointsAdded":endpoints_added,"endpointsRemoved":endpoints_removed,"endpoints":endpoints
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_semantic_changes_in_common_endpoints() {
        let before = json!({"apis":[{"endpoint":"news"},{"endpoint":"posts","api":{"apiFields":[
            {"fieldId":"legacy","kind":"text"},
            {"fieldId":"views","kind":"number"},
            {"fieldId":"title","kind":"text","required":true},
            {"fieldId":"status","kind":"select","selectItems":["draft","published"]}
        ]}}]});
        assert_eq!(compare(&before, &before)["hasDiff"], false);
        let after = json!({"apis":[{"endpoint":"pages"},{"endpoint":"posts","api":{"apiFields":[
            {"fieldId":"title","kind":"text","required":true},
            {"fieldId":"views","kind":"text","required":true},
            {"fieldId":"author","kind":"text"},
            {"fieldId":"status","kind":"select","selectItems":["published","draft","archived"]}
        ]}}]});
        let diff = compare(&before, &after);
        assert_eq!(
            diff["summary"],
            json!({"endpointsAdded":1,"endpointsRemoved":1,"fieldsAdded":1,"fieldsRemoved":1,"fieldsChanged":2})
        );
        assert_eq!(diff["endpointsAdded"], json!(["pages"]));
        assert_eq!(diff["endpointsRemoved"], json!(["news"]));
        assert_eq!(diff["endpoints"][0]["added"], json!(["author"]));
        assert_eq!(diff["endpoints"][0]["removed"], json!(["legacy"]));
        assert_eq!(
            diff["endpoints"][0]["changed"][0]["changes"][0]["key"],
            "allowedValues"
        );
        assert_eq!(
            diff["endpoints"][0]["changed"][1]["changes"],
            json!([
                {"key":"kind","before":"number","after":"text"},{"key":"required","before":false,"after":true}
            ])
        );
    }
}
