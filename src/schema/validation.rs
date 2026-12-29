use super::fields::{allowed, fields, flag, kind, multiple, value_type};
use serde_json::{Value, json};
use std::collections::HashMap;

fn expected_type(field: &Value) -> Option<&'static str> {
    for key in ["type", "fieldType", "inputType"] {
        match kind(&field[key]).as_str() {
            "string" | "text" => return Some("string"),
            "number" | "int" | "integer" | "float" | "double" | "decimal" => return Some("number"),
            "boolean" | "bool" => return Some("boolean"),
            "array" | "list" => return Some("array"),
            "object" | "group" => return Some("object"),
            _ => {}
        }
    }
    match kind(&field["kind"]).as_str() {
        "number" | "int" | "integer" | "float" | "double" | "decimal" => Some("number"),
        "boolean" | "switch" | "checkbox" => Some("boolean"),
        "repeater" | "array" | "list" => Some("array"),
        "group" | "object" => Some("object"),
        "text" | "textarea" | "richtext" | "richeditor" | "wysiwyg" | "date" | "datetime"
        | "time" | "slug" | "url" | "radio" => Some("string"),
        "select" | "relation" if multiple(field) => Some("array"),
        _ => None,
    }
}

fn issue(code: &str, key: &str, reason: String, expected: &str, actual: Value) -> Value {
    json!({
        "level": if code=="UNKNOWN_FIELD" { "warning" } else { "error" },
        "code":code,"path":format!("$.{key}"),"field":key,"reason":reason,
        "expected":expected,"actual":actual
    })
}

fn mismatch(field: &Value, value: &Value) -> Option<(&'static str, &'static str)> {
    // Single selects allow either representation even with a string type hint.
    if kind(&field["kind"]) == "select" {
        if multiple(field) {
            let valid = value
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string));
            return (!valid).then_some(("string[]", "array of strings"));
        }
        let valid = value.is_string()
            || value
                .as_array()
                .is_some_and(|items| items.len() <= 1 && items.iter().all(Value::is_string));
        return (!valid).then_some(("string|string[]", "string or single-item array"));
    }
    let expected = expected_type(field)?;
    (value_type(value) != expected).then_some((expected, expected))
}

fn range_issue(key: &str, value: &Value, options: &[String]) -> Option<Value> {
    if options.is_empty() {
        return None;
    }
    let (suffix, expected, actual) = match value {
        Value::String(s) if !options.contains(s) => (
            format!("must be one of [{}]", options.join(", ")),
            "value in allowed set",
            value.clone(),
        ),
        Value::Array(items) => {
            let invalid: Vec<_> = items
                .iter()
                .filter_map(Value::as_str)
                .filter(|item| !options.iter().any(|s| s == item))
                .collect();
            if invalid.is_empty() {
                return None;
            }
            (
                format!("has invalid values [{}]", invalid.join(", ")),
                "all items in allowed set",
                json!(invalid),
            )
        }
        _ => return None,
    };
    let mut out = issue(
        "FIELD_VALUE_OUT_OF_RANGE",
        key,
        format!("Field value out of range: {key} {suffix}"),
        expected,
        actual,
    );
    out["allowedValues"] = json!(options);
    Some(out)
}

/// Keep the order of required fields, unknown keys, then value issues. Scripts
/// consume both the short reason arrays and these structured diagnostics.
pub fn validate_payload(payload: &Value, schema: &Value) -> Value {
    validate_fields(payload, schema, false)
}

pub(crate) fn validate_fields(payload: &Value, schema: &Value, partial: bool) -> Value {
    let Some(object) = payload.as_object() else {
        let actual = value_type(payload);
        let reason = format!("Invalid input: expected record, received {actual}");
        return json!({"valid":false,"errors":[reason],"warnings":[],"issues":[{
            "level":"error","code":"INVALID_PAYLOAD_SHAPE","path":"$","reason":reason,"actual":actual,"expected":"object"
        }]});
    };
    let mut issues = vec![];
    let mut known = HashMap::new();
    for field in fields(schema) {
        let Some(key) = field["fieldId"].as_str().filter(|k| !k.is_empty()) else {
            continue;
        };
        known.insert(key, field);
        if !partial && flag(&field["required"]) && !object.contains_key(key) {
            issues.push(issue(
                "REQUIRED_FIELD_MISSING",
                key,
                format!("Required field is missing: {key}"),
                "present",
                json!("missing"),
            ));
        }
    }
    if !known.is_empty() {
        for (key, _) in object
            .iter()
            .filter(|(key, _)| !known.contains_key(key.as_str()))
        {
            issues.push(issue(
                "UNKNOWN_FIELD",
                key,
                format!("Unknown field in payload: {key}"),
                "known field",
                json!("unknown field"),
            ));
        }
    }
    for (key, value) in object {
        let Some(field) = known.get(key.as_str()) else {
            continue;
        };
        if let Some((expected, display)) = mismatch(field, value) {
            let actual = value_type(value);
            let reason = format!("Field type mismatch: {key} expected {display} (actual {actual})");
            issues.push(issue(
                "FIELD_TYPE_MISMATCH",
                key,
                reason,
                expected,
                json!(actual),
            ));
        } else if let Some(issue) = range_issue(key, value, &allowed(field)) {
            issues.push(issue);
        }
    }
    let reasons = |level: &str| {
        issues
            .iter()
            .filter(|i| i["level"] == level)
            .map(|i| &i["reason"])
            .collect::<Vec<_>>()
    };
    let errors = reasons("error");
    json!({"valid": errors.is_empty(),"errors":errors,"warnings":reasons("warning"),"issues":issues})
}

pub(crate) fn failure_summary(result: &Value, strict: bool) -> String {
    let reasons = ["errors", "warnings"]
        .iter()
        .take(if strict { 2 } else { 1 })
        .flat_map(|k| super::array(&result[k]))
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let mut summary = reasons[..3.min(reasons.len())].join("; ");
    if reasons.len() > 3 {
        summary.push_str(&format!(" (+{} more)", reasons.len() - 3));
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_typed_errors_and_warnings_in_order() {
        let schema = json!({"apiFields":[
            {"fieldId":"title","required":true,"kind":"text"},
            {"fieldId":"views","kind":"number"},
            {"fieldId":"status","kind":"select","selectItems":[{"value":"draft"},{"value":"published"}]}
        ]});
        let result = validate_payload(
            &json!({"views":"10","status":"archived","extra":true}),
            &schema,
        );
        assert_eq!(result["valid"], false);
        let issues = &result["issues"];
        assert_eq!(issues[0]["code"], "REQUIRED_FIELD_MISSING");
        assert_eq!(issues[1]["level"], "warning");
        assert_eq!(issues[2]["code"], "FIELD_TYPE_MISMATCH");
        assert_eq!(issues[2]["path"], "$.views");
        assert_eq!(issues[3]["code"], "FIELD_VALUE_OUT_OF_RANGE");
        assert_eq!(issues[3]["allowedValues"], json!(["draft", "published"]));
        assert!(failure_summary(&result, true).ends_with("(+1 more)"));
    }

    #[test]
    fn accepts_single_select_arrays_despite_hints_and_skips_unknown_kinds() {
        let schema = json!({"apiFields":[
            {"fieldId":"intent","kind":"select","type":"string","options":["comparison","guide"]},
            {"fieldId":"widget","kind":"custom-widget"}
        ]});
        for intent in [json!("comparison"), json!(["guide"]), json!([])] {
            let result =
                validate_payload(&json!({"intent":intent,"widget":{"any":"shape"}}), &schema);
            assert_eq!(result["issues"], json!([]));
            assert_eq!(result["valid"], true);
        }
        let rejected = validate_payload(&json!({"intent":["comparison","guide"]}), &schema);
        assert!(
            rejected["errors"][0]
                .as_str()
                .unwrap()
                .contains("single-item array")
        );
        let invalid = validate_payload(&json!({"intent":["unknown"]}), &schema);
        assert_eq!(invalid["issues"][0]["actual"], json!(["unknown"]));
        assert_eq!(
            validate_payload(&json!([]), &schema)["issues"][0]["code"],
            "INVALID_PAYLOAD_SHAPE"
        );
    }
}
