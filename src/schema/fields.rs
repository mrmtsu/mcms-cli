//! Shared interpretation of the field metadata used by commands and content operations.
use indexmap::IndexSet;
use serde_json::Value;

pub(super) fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn string(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

pub(super) fn value_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

pub fn fields(schema: &Value) -> &[Value] {
    ["apiFields", "fields", "customFields"]
        .iter()
        .find_map(|k| schema[k].as_array())
        .map_or(&[], Vec::as_slice)
}

pub fn kind(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_default()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '-'))
        .collect()
}

pub(super) fn hint(field: &Value) -> Option<String> {
    ["type", "fieldType", "inputType"]
        .iter()
        .map(|k| kind(&field[k]))
        .find(|t| !t.is_empty())
}

// Legacy exports can use numeric flags. Validation, type generation and write
// normalization used Boolean(value), whereas diagrams require literal true.
pub(super) fn flag(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Object(_) | Value::Array(_) => true,
    }
}

pub fn multiple(field: &Value) -> bool {
    ["multiple", "isMultiple", "multipleSelect"]
        .iter()
        .any(|k| flag(&field[k]))
}

pub fn allowed(field: &Value) -> Vec<String> {
    for key in ["selectItems", "options"] {
        let values = array(&field[key])
            .iter()
            .filter_map(|item| {
                item.as_str().or_else(|| {
                    string(if item["value"].is_null() {
                        &item["id"]
                    } else {
                        &item["value"]
                    })
                })
            })
            .collect::<IndexSet<_>>();
        if !values.is_empty() {
            return values.into_iter().map(str::to_owned).collect();
        }
    }
    vec![]
}

pub fn normalize_payload(payload: &Value, schema: &Value) -> Value {
    let mut normalized = payload.clone();
    for field in fields(schema) {
        let Some(id) = field["fieldId"].as_str() else {
            continue;
        };
        let Some(value) = payload.get(id) else {
            continue;
        };
        if kind(&field["kind"]) != "select" {
            continue;
        }
        normalized[id] = match value {
            Value::Array(items) if !multiple(field) => {
                Value::Array(items.iter().take(1).cloned().collect())
            }
            Value::Array(_) => value.clone(),
            _ if value.is_null() || value == "" => Value::Array(vec![]),
            _ => Value::Array(vec![value.clone()]),
        };
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numeric_flags_preserve_multi_select_values() {
        let schema = json!({"fields":[
            {"fieldId":"tags","kind":"select","isMultiple":1},
            {"fieldId":"state","kind":"select","multiple":0}
        ]});
        let data = json!({"tags":["one","two"],"state":["one","two"]});
        assert_eq!(
            normalize_payload(&data, &schema),
            json!({"tags":["one","two"],"state":["one"]})
        );
    }

    #[test]
    fn normalize_select_keeps_multiselect_and_does_not_mutate_input() {
        let fields = json!({"fields":[
            {"fieldId":"a","kind":"se-LE_ct"},
            {"fieldId":"b","kind":"select","isMultiple":true},
            {"fieldId":"c","kind":"select"}, {"fieldId":"d","kind":"select"},
            {"fieldId":"e","kind":"select"}, {"fieldId":"f","kind":"select"}
        ]});
        let input = json!({"a":["a","b"],"b":["b","c"],"c":null,"d":"","e":"v","x":"x"});
        assert_eq!(
            normalize_payload(&input, &fields),
            json!({"a":["a"],"b":["b","c"],"c":[],"d":[],"e":["v"],"x":"x"})
        );
        assert_eq!(input["a"], json!(["a", "b"]));
    }
}
