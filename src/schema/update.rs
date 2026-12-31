//! Compare an API definition with its replacement before the replacement is sent.
//!
//! microCMS replaces the whole definition: whatever the request leaves out is
//! deleted. The comparison names every part that would be added, removed or
//! changed.
use super::{
    create::{self, ApiType},
    fields::array,
};
use crate::{Error, Result, args::Choice, values::Endpoint};
use serde_json::{Map, Value, json};

pub(super) struct Plan {
    /// The complete current definition, in the form a later update accepts.
    pub previous: Value,
    pub payload: Value,
    pub changes: Value,
    pub has_changes: bool,
}

/// The definition the service has now. `settings` is the API's entry in the
/// list of APIs, because the schema response has no name and type.
fn current(endpoint: &Endpoint, settings: &Value, schema: &Value) -> Result<Value> {
    let unusable = || {
        Error::api_shape(format!(
            "Could not read the current name, type and schema of \"{endpoint}\"."
        ))
    };
    let api_type = settings["type"].as_str().ok_or_else(unusable)?;
    if !ApiType::CHOICES.iter().any(|(name, _)| *name == api_type) {
        return Err(unusable());
    }
    let name = settings["name"].as_str().ok_or_else(unusable)?;
    let fields = schema["apiFields"].as_array().ok_or_else(unusable)?;
    let custom = match &schema["customFields"] {
        Value::Null => &[],
        custom => custom.as_array().ok_or_else(unusable)?.as_slice(),
    };
    Ok(
        json!({"name":name,"endpoint":endpoint,"type":api_type,"apiFields":fields,"customFields":custom}),
    )
}

/// Settings that the file leaves out keep their current value. Fields are
/// never filled in, because leaving one out is how it is deleted.
pub(super) fn plan(
    mut data: Value,
    endpoint: &Endpoint,
    name: Option<&str>,
    new_endpoint: Option<&str>,
    settings: &Value,
    schema: &Value,
) -> Result<Plan> {
    let previous = current(endpoint, settings, schema)?;
    if let Some(file) = data.as_object_mut() {
        if let Some(named) = file.get("endpoint").and_then(Value::as_str)
            && named != endpoint.as_str()
            && new_endpoint != Some(named)
        {
            return Err(Error::invalid(format!(
                "The file describes \"{named}\", not \"{endpoint}\". To rename the endpoint, pass --new-endpoint {named}."
            )));
        }
        if let Some(stated) = file.get("type").and_then(Value::as_str)
            && previous["type"] != stated
        {
            return Err(Error::invalid(format!(
                "The type of an API cannot be changed. \"{endpoint}\" has the type {}.",
                previous["type"]
            )));
        }
        if !file.contains_key("customFields") && !array(&previous["customFields"]).is_empty() {
            return Err(Error::invalid(
                "The API has custom fields, but the file has no customFields. Leaving them out would delete all of them. Add the custom fields to keep, or an empty array to delete them.",
            )
            .always(json!({"customFields":ids(&previous["customFields"])})));
        }
        for key in ["name", "type"] {
            if !file.contains_key(key) {
                file.insert(key.into(), previous[key].clone());
            }
        }
    }
    let target = new_endpoint.unwrap_or(endpoint.as_str());
    let payload = create::payload("update", data, name, Some(target), None)?;
    let settings: Vec<_> = ["name", "endpoint"]
        .into_iter()
        .filter(|key| previous[key] != payload[key])
        .map(|key| json!({"key":key,"before":previous[key],"after":payload[key]}))
        .collect();
    let mut has_changes = !settings.is_empty();
    let mut changes = json!({"settings":settings});
    for key in ["apiFields", "customFields"] {
        let before = significant(&json!(array(&previous[key])));
        let after = significant(&json!(array(&payload[key])));
        has_changes |= before != after;
        changes[key] = compare(&before, &after);
    }
    Ok(Plan {
        previous,
        payload,
        changes,
        has_changes,
    })
}

/// The service reports attributes that were never set as `null`, or as
/// `false` for these two. A file may leave them out.
fn significant(value: &Value) -> Value {
    match value {
        Value::Object(object) => object
            .iter()
            .filter(|(key, value)| {
                !value.is_null()
                    && !(matches!(key.as_str(), "required" | "isUnique") && **value == false)
            })
            .map(|(key, value)| (key.clone(), significant(value)))
            .collect::<Map<_, _>>()
            .into(),
        Value::Array(items) => items.iter().map(significant).collect(),
        _ => value.clone(),
    }
}

fn ids(fields: &Value) -> Vec<&str> {
    array(fields)
        .iter()
        .filter_map(|field| field["fieldId"].as_str())
        .collect()
}

fn compare(before: &Value, after: &Value) -> Value {
    let (old, new) = (ids(before), ids(after));
    let without = |a: &[&str], b: &[&str]| -> Vec<String> {
        a.iter()
            .filter(|id| !b.contains(id))
            .map(ToString::to_string)
            .collect()
    };
    let common = |a: &[&str], b: &[&str]| -> Vec<String> {
        a.iter()
            .filter(|id| b.contains(id))
            .map(ToString::to_string)
            .collect()
    };
    let changed: Vec<_> = array(after)
        .iter()
        .filter_map(|field| {
            let original = array(before)
                .iter()
                .find(|old| old["fieldId"] == field["fieldId"])?;
            let changes = attributes(original, field);
            (!changes.is_empty()).then(|| json!({"fieldId":field["fieldId"],"changes":changes}))
        })
        .collect();
    json!({
        "added":without(&new, &old),
        "removed":without(&old, &new),
        "changed":changed,
        "reordered":common(&old, &new) != common(&new, &old),
    })
}

fn attributes(before: &Value, after: &Value) -> Vec<Value> {
    let empty = Map::new();
    let old = before.as_object().unwrap_or(&empty);
    let new = after.as_object().unwrap_or(&empty);
    let removed = old.keys().filter(|key| !new.contains_key(*key));
    new.keys()
        .chain(removed)
        .filter(|key| old.get(*key) != new.get(*key))
        .map(|key| {
            // The fields inside a custom field are compared one by one.
            if key == "fields" {
                return json!({"key":key,"fields":compare(&before[key], &after[key])});
            }
            json!({"key":key,"before":old.get(key),"after":new.get(key)})
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> Value {
        json!({
            "apiFields":[
                {"fieldId":"title","name":"Title","kind":"text","description":null,"required":false,"isUnique":false},
                {"fieldId":"body","name":"Body","kind":"textArea","required":true},
                {"fieldId":"seo","name":"SEO","kind":"custom","customFieldId":"seo"}
            ],
            "customFields":[{"fieldId":"seo","name":"SEO","fieldOrderByColumn":[["description"]],
                "fields":[{"fieldId":"description","name":"Description","kind":"text","required":false}]}]
        })
    }

    fn run(data: Value, name: Option<&str>, new_endpoint: Option<&str>) -> Result<Plan> {
        let endpoint = Endpoint::parse("news").unwrap();
        let settings = json!({"name":"News","endpoint":"news","type":"list"});
        plan(data, &endpoint, name, new_endpoint, &settings, &schema())
    }

    #[test]
    fn an_exported_schema_is_no_change_and_unset_attributes_may_be_left_out() {
        let exported = run(schema(), None, None).unwrap();
        assert!(!exported.has_changes);
        assert_eq!(exported.payload, exported.previous);
        let mut short = schema();
        short["apiFields"][0] = json!({"kind":"text","name":"Title","fieldId":"title"});
        assert!(!run(short, None, None).unwrap().has_changes);
    }

    #[test]
    fn every_kind_of_change_is_named() {
        let mut data = schema();
        data["apiFields"] = json!([
            {"fieldId":"seo","name":"SEO","kind":"custom","customFieldId":"seo"},
            {"fieldId":"title","name":"Headline","kind":"text","required":true},
            {"fieldId":"date","name":"Date","kind":"date"}
        ]);
        data["customFields"][0]["fields"][0]["kind"] = json!("textArea");
        let plan = run(data, Some("Topics"), Some("topics")).unwrap();
        assert!(plan.has_changes);
        assert_eq!(
            plan.changes,
            json!({
                "settings":[
                    {"key":"name","before":"News","after":"Topics"},
                    {"key":"endpoint","before":"news","after":"topics"}
                ],
                "apiFields":{"added":["date"],"removed":["body"],"changed":[{"fieldId":"title","changes":[
                    {"key":"name","before":"Title","after":"Headline"},
                    {"key":"required","before":null,"after":true}
                ]}],"reordered":true},
                "customFields":{"added":[],"removed":[],"changed":[{"fieldId":"seo","changes":[{"key":"fields","fields":{
                    "added":[],"removed":[],"changed":[{"fieldId":"description","changes":[
                        {"key":"kind","before":"text","after":"textArea"}
                    ]}],"reordered":false
                }}]}],"reordered":false}
            })
        );
        assert_eq!(plan.payload["endpoint"], "topics");
        assert_eq!(plan.previous["endpoint"], "news");
    }

    #[test]
    fn an_ambiguous_target_or_an_implied_deletion_stops() {
        let with = |key: &str, value: Value| {
            let mut data = schema();
            data[key] = value;
            data
        };
        let other = with("endpoint", json!("topics"));
        assert!(run(other.clone(), None, None).is_err());
        assert!(run(other.clone(), None, Some("pages")).is_err());
        assert!(run(other, None, Some("topics")).is_ok());
        assert!(run(with("type", json!("object")), None, None).is_err());
        assert!(run(json!([]), None, None).is_err());
        assert!(run(json!({"customFields":[]}), None, None).is_err());

        let mut data = schema();
        data.as_object_mut().unwrap().remove("customFields");
        let error = run(data.clone(), None, None).err().unwrap();
        assert_eq!(error.to_json(false)["details"]["customFields"][0], "seo");
        data["customFields"] = json!([]);
        let plan = run(data, None, None).unwrap();
        assert_eq!(plan.changes["customFields"]["removed"], json!(["seo"]));
    }
}
