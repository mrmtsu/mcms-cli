//! Validate and order API definitions before generating either the preview or the request.
use super::fields::{array, value_type};
use crate::{Error, Result};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Default)]
struct Issues {
    items: Vec<Value>,
    // Refinements (duplicate and layout checks) require a well-typed subtree.
    type_errors: usize,
}

impl Issues {
    fn report(&mut self, path: &str, message: impl AsRef<str>) {
        self.items
            .push(json!({"path":path,"message":message.as_ref()}));
    }

    fn check_type(&mut self, value: Option<&Value>, path: &str, expected: &str) -> bool {
        let actual = value.map_or("undefined", value_type);
        if actual == expected || expected == "record" && actual == "object" {
            return true;
        }
        self.report(
            path,
            format!("Invalid input: expected {expected}, received {actual}"),
        );
        self.type_errors += 1;
        false
    }

    fn string<'a>(
        &mut self,
        value: Option<&'a Value>,
        path: &str,
        min: usize,
        max: usize,
    ) -> Option<&'a str> {
        self.check_type(value, path, "string");
        let s = value?.as_str()?;
        let len = s.encode_utf16().count();
        if len < min || len > max {
            let (size, bound) = if len < min {
                ("small", format!(">={min}"))
            } else {
                ("big", format!("<={max}"))
            };
            let limit = if min == max {
                format!("exactly {min}")
            } else {
                bound
            };
            self.report(
                path,
                format!("Too {size}: expected string to have {limit} characters"),
            );
        }
        Some(s)
    }

    fn id(&mut self, value: Option<&Value>, path: &str) {
        let Some(id) = self.string(value, path, 2, 20) else {
            return;
        };
        if id.is_empty() || !valid_id_chars(id) {
            self.report(
                path,
                "Invalid string: must match pattern /^[A-Za-z0-9_-]+$/",
            );
        }
        if matches!(
            id.to_ascii_lowercase().as_str(),
            "id" | "createdat" | "updatedat" | "publishedat" | "revisedat" | "fieldid"
        ) {
            self.report(path, "reserved field ID");
        }
    }

    fn select_items(&mut self, value: &Value, path: &str) {
        let prev = self.type_errors;
        self.check_type(Some(value), path, "array");
        for (index, item) in array(value).iter().enumerate() {
            let p = format!("{path}.{index}");
            if self.check_type(Some(item), &p, "object") {
                self.string(item.get("id"), &format!("{p}.id"), 10, 10);
            }
        }
        // These are custom issues on an otherwise pass-through property.
        self.type_errors = prev;
    }

    fn fields(&mut self, value: Option<&Value>, path: &str, custom: bool) {
        let prev = self.type_errors;
        if !self.check_type(value, path, "array") {
            return;
        }
        let fields = array(value.unwrap());
        for (index, field) in fields.iter().enumerate() {
            let p = format!("{path}.{index}");
            let before = self.type_errors;
            if !self.check_type(Some(field), &p, "object") {
                continue;
            }
            self.id(field.get("fieldId"), &format!("{p}.fieldId"));
            self.string(
                field.get("name"),
                &format!("{p}.name"),
                1,
                if custom { 300 } else { 100 },
            );
            if custom {
                self.fields(field.get("fields"), &format!("{p}.fields"), false);
                self.columns(field, &p, before);
            } else {
                self.string(field.get("kind"), &format!("{p}.kind"), 1, usize::MAX);
                if self.type_errors == before
                    && field["kind"] == "select"
                    && let Some(items) = field.get("selectItems")
                {
                    self.select_items(items, &format!("{p}.selectItems"));
                }
            }
        }
        if !custom && fields.is_empty() {
            self.report(path, "Too small: expected array to have >=1 items");
        }
        if custom && fields.len() > 99 {
            self.report(path, "Too big: expected array to have <=99 items");
        }
        if prev == self.type_errors {
            let mut seen = HashSet::new();
            let label = if custom { "custom field" } else { "field" };
            for (index, field) in fields.iter().enumerate() {
                let id = field["fieldId"].as_str().unwrap();
                if !seen.insert(id) {
                    self.report(
                        &format!("{path}.{index}.fieldId"),
                        format!("duplicate {label} ID: {id}"),
                    );
                }
            }
        }
    }

    fn columns(&mut self, field: &Value, path: &str, before: usize) {
        let p = format!("{path}.fieldOrderByColumn");
        if !self.check_type(field.get("fieldOrderByColumn"), &p, "array") {
            return;
        }
        let columns = array(&field["fieldOrderByColumn"]);
        if columns.len() > 2 {
            self.report(&p, "Too big: expected array to have <=2 items");
            self.type_errors += 1;
            return;
        }
        if columns.is_empty() {
            self.report(&p, "Too small: expected array to have >=1 items");
        }
        for (i, col) in columns.iter().enumerate() {
            if !self.check_type(Some(col), &format!("{p}.{i}"), "array") {
                continue;
            }
            if array(col).is_empty() {
                self.report(
                    &format!("{p}.{i}"),
                    "Too small: expected array to have >=1 items",
                );
            }
            for (j, id) in array(col).iter().enumerate() {
                self.id(Some(id), &format!("{p}.{i}.{j}"));
            }
        }
        if before != self.type_errors {
            return;
        }
        let fields = array(&field["fields"]);
        let known: HashSet<_> = fields
            .iter()
            .filter_map(|f| f["fieldId"].as_str())
            .collect();
        let mut ordered = HashSet::new();
        for (i, col) in columns.iter().enumerate() {
            for (j, id) in array(col).iter().filter_map(Value::as_str).enumerate() {
                if !known.contains(id) {
                    self.report(&format!("{p}.{i}.{j}"), format!("unknown field ID: {id}"));
                } else if !ordered.insert(id) {
                    self.report(&format!("{p}.{i}.{j}"), format!("duplicate field ID: {id}"));
                }
            }
        }
        for (i, id) in fields
            .iter()
            .filter_map(|f| f["fieldId"].as_str())
            .enumerate()
        {
            if !ordered.contains(id) {
                self.report(
                    &format!("{path}.fields.{i}.fieldId"),
                    format!("field ID is missing from fieldOrderByColumn: {id}"),
                );
            }
        }
    }

    fn check(&mut self, data: &Value) {
        self.string(data.get("name"), "name", 1, 300);
        if let Some(endpoint) = self.string(data.get("endpoint"), "endpoint", 0, usize::MAX)
            && (!(3..=32).contains(&endpoint.len())
                || !valid_id_chars(endpoint)
                || endpoint.bytes().any(|b| b.is_ascii_uppercase()))
        {
            self.report(
                "endpoint",
                "Invalid string: must match pattern /^[a-z0-9_-]{3,32}$/",
            );
        }
        if data["type"] != "list" && data["type"] != "object" {
            self.report("type", r#"Invalid option: expected one of "list"|"object""#);
        }
        self.fields(data.get("apiFields"), "apiFields", false);
        if let Some(custom) = data.get("customFields") {
            self.fields(Some(custom), "customFields", true);
        }
        let extra: Vec<_> = data
            .as_object()
            .unwrap()
            .keys()
            .filter(|key| !KEYS.contains(&key.as_str()))
            .map(|k| format!("\"{k}\""))
            .collect();
        if !extra.is_empty() {
            let label = if extra.len() > 1 { "keys" } else { "key" };
            self.report("", format!("Unrecognized {label}: {}", extra.join(", ")));
        }
    }
}

const KEYS: &[&str] = &["name", "endpoint", "type", "apiFields", "customFields"];

fn valid_id_chars(id: &str) -> bool {
    id.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The old parser emits declared properties first, including inside field
/// definitions. Preserve that ordering for HTTP request bodies and plain output.
fn order(value: &mut Value, keys: &[&str]) {
    let map = value.as_object_mut().unwrap();
    let mut old = std::mem::take(map);
    for &key in keys {
        if let Some(v) = old.shift_remove(key) {
            map.insert(key.into(), v);
        }
    }
    map.extend(old);
}

fn order_fields(fields: &mut Value) {
    for field in fields.as_array_mut().unwrap() {
        order(field, &["fieldId", "name", "kind"]);
    }
}

pub(super) fn payload(
    mut data: Value,
    name: Option<&str>,
    endpoint: Option<&str>,
    api_type: Option<&str>,
) -> Result<Value> {
    let mut issues = Issues::default();
    let raw_type = api_type;
    let api_type = api_type.map(|s| s.trim().to_ascii_lowercase());
    if let Some(ty) = &api_type
        && ty != "list"
        && ty != "object"
    {
        return Err(Error::invalid(format!(
            "Invalid API type: {}. Expected list or object.",
            raw_type.unwrap_or_default()
        )));
    }
    if issues.check_type(Some(&data), "", "record") {
        for (key, value) in [
            ("name", name),
            ("endpoint", endpoint),
            ("type", api_type.as_deref()),
        ] {
            if let Some(s) = value {
                data[key] = json!(s);
            }
        }
        issues.check(&data);
    }
    if !issues.items.is_empty() {
        return Err(
            Error::invalid("Invalid API create payload").always(json!({"issues":issues.items}))
        );
    }
    order(&mut data, KEYS);
    order_fields(&mut data["apiFields"]);
    if let Some(customs) = data.get_mut("customFields").and_then(Value::as_array_mut) {
        for custom in customs {
            order(custom, &["fieldId", "name", "fields", "fieldOrderByColumn"]);
            order_fields(&mut custom["fields"]);
        }
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_fill_in_settings_and_order_keys() {
        let data =
            json!({"apiFields":[{"kind":"text","required":true,"name":"Title","fieldId":"title"}]});
        let output = payload(data, Some("Blog"), Some("blogs"), Some(" List ")).unwrap();
        assert_eq!(
            output.to_string(),
            r#"{"name":"Blog","endpoint":"blogs","type":"list","apiFields":[{"fieldId":"title","name":"Title","kind":"text","required":true}]}"#
        );
    }

    #[test]
    fn rejects_unexpected_keys_reserved_ids_and_invalid_column_references() {
        let data = json!({"name":"Blog","endpoint":"blogs","type":"list","apiFields":[{"fieldId":"CreatedAt","name":"Date","kind":"text"}],
            "unexpected":true,"customFields":[{"fieldId":"seo","name":"SEO","fields":[{"fieldId":"title","kind":"text","name":"Title"}],"fieldOrderByColumn":[["missing"]]}]});
        let mut issues = Issues::default();
        issues.check(&data);
        assert_eq!(issues.items[0]["message"], "reserved field ID");
        assert_eq!(issues.items[1]["message"], "unknown field ID: missing");
        assert_eq!(issues.items[2]["path"], "customFields.0.fields.0.fieldId");
        assert_eq!(
            issues.items[3]["message"],
            "Unrecognized key: \"unexpected\""
        );
    }

    #[test]
    fn validates_nested_and_top_level_select_ids() {
        let field = json!({"fieldId":"category","kind":"select","name":"Category","selectItems":[{"id":"1234567890","value":"Tech"}]});
        let mut data = json!({"name":"Blog","endpoint":"blogs","type":"list","apiFields":[field],
            "customFields":[{"fieldId":"seo","name":"SEO","fields":[field],"fieldOrderByColumn":[["category"]]}]});
        assert_eq!(payload(data.clone(), None, None, None).unwrap(), data);
        data["apiFields"][0]["selectItems"][0]["id"] = json!("short");
        data["customFields"][0]["fields"][0]["selectItems"][0]["id"] = json!("12345678901");
        let mut issues = Issues::default();
        issues.check(&data);
        assert_eq!(issues.items[0]["path"], "apiFields.0.selectItems.0.id");
        assert_eq!(
            issues.items[1]["path"],
            "customFields.0.fields.0.selectItems.0.id"
        );
    }
}
