//! Draft-07 export compatible with @mrmtsu/microcms-schema-adapter 0.1.0.
//! Custom field references use creation timestamps in this format. Definitions
//! may be reused, so recursion is guarded per path, never across siblings.
use super::{Error, Result, array, fields::flag};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(super) fn convert(apis: &[Value], extensions: bool) -> Result<Value> {
    let mut output = json!({});
    for entry in apis {
        let schema = &entry["api"];
        let definitions = array(&schema["customFields"])
            .iter()
            .map(|def| (def.get("createdAt"), def))
            .collect();
        let mut adapter = Adapter {
            definitions,
            extensions,
            active: Vec::new(),
        };
        let fields = schema["apiFields"]
            .as_array()
            .ok_or_else(|| type_error("schema.apiFields is not iterable"))?;
        let id = entry["endpoint"].as_str().unwrap();
        let result = adapter.object(fields, Some(id))?;
        if apis.len() == 1 {
            return Ok(result);
        }
        output[id] = result;
    }
    Ok(output)
}

fn type_error(message: &str) -> Error {
    Error::new("UNKNOWN_ERROR", message, 1).details(json!({"name":"TypeError","message":message}))
}

struct Adapter<'a> {
    // Keep numeric, string, null and missing keys distinct, as in the adapter's Map.
    definitions: HashMap<Option<&'a Value>, &'a Value>,
    extensions: bool,
    active: Vec<Option<&'a Value>>,
}

impl<'a> Adapter<'a> {
    fn object(&mut self, fields: &'a [Value], title: Option<&str>) -> Result<Value> {
        let mut properties = json!({});
        let mut required = vec![];
        for field in fields {
            let id = field["fieldId"].as_str().unwrap_or("undefined");
            properties[id] = self.property(field)?;
            if flag(&field["required"]) {
                required.push(id);
            }
        }
        let mut result = json!({});
        if title.is_some() {
            result["$schema"] = json!("http://json-schema.org/draft-07/schema#");
        }
        result["type"] = json!("object");
        result["properties"] = properties;
        if title.is_some() {
            result["title"] = json!(title);
        }
        if !required.is_empty() {
            result["required"] = json!(required);
        }
        Ok(result)
    }

    fn custom(&mut self, id: Option<&'a Value>) -> Result<Option<Value>> {
        let Some(def) = self.definitions.get(&id).copied() else {
            return Ok(None);
        };
        if self.active.contains(&id) {
            return Ok(Some(json!({"type":"object"})));
        }
        self.active.push(id);
        let fields = def["fields"]
            .as_array()
            .ok_or_else(|| type_error("def.fields is not iterable"))?;
        let object = self.object(fields, None)?;
        self.active.pop();
        Ok(Some(object))
    }

    fn property(&mut self, f: &'a Value) -> Result<Value> {
        let mut result = match f["kind"].as_str().unwrap_or_default() {
            "text" | "textArea" => json!({"type":"string"}),
            "richEditorV2" => json!({"type":"string","contentMediaType":"text/html"}),
            "select" => {
                let items = f["selectItems"].as_array().ok_or_else(|| {
                    type_error(match f.get("selectItems") {
                        None => "Cannot read properties of undefined (reading 'map')",
                        Some(Value::Null) => "Cannot read properties of null (reading 'map')",
                        _ => "field.selectItems.map is not a function",
                    })
                })?;
                let options: Vec<_> = items.iter().map(|item| &item["value"]).collect();
                let item = json!({"type":"string","enum":options});
                if flag(&f["multipleSelect"]) {
                    json!({"type":"array","items":item})
                } else {
                    item
                }
            }
            "number" => {
                let mut n = json!({"type":"number"});
                if let Some(v) = f.get("numberMin") {
                    n["minimum"] = v.clone();
                }
                if let Some(v) = f.get("numberMax") {
                    n["maximum"] = v.clone();
                }
                n
            }
            "date" => json!({"type":"string","format":"date-time"}),
            "boolean" => {
                let mut b = json!({"type":"boolean"});
                if let Some(v) = f.get("booleanInitialValue") {
                    b["default"] = v.clone();
                }
                b
            }
            "media" => json!({"type":"object","properties":{
                "url":{"type":"string","format":"uri"},"height":{"type":"number"},"width":{"type":"number"}
            },"required":["url"]}),
            "relation" | "relationList" => {
                let object = json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"]});
                if f["kind"] == "relationList" {
                    json!({"type":"array","items":object})
                } else {
                    object
                }
            }
            "custom" => self
                .custom(f.get("customFieldCreatedAt"))?
                .unwrap_or_else(|| json!({"type":"object"})),
            "repeater" => {
                let ids = f["customFieldCreatedAtList"]
                    .as_array()
                    .ok_or_else(|| type_error("createdAtList is not iterable"))?;
                let mut schemas = vec![];
                for id in ids {
                    if let Some(obj) = self.custom(Some(id))? {
                        schemas.push(obj);
                    }
                }
                match schemas.len() {
                    0 => json!({"type":"array"}),
                    1 => json!({"type":"array","items":schemas[0]}),
                    _ => json!({"type":"array","items":{"oneOf":schemas}}),
                }
            }
            _ => json!({}),
        };
        if self.extensions {
            for (key, name) in [
                ("fieldId", "x-microcms-field-id"),
                ("name", "x-microcms-field-name"),
                ("kind", "x-microcms-kind"),
            ] {
                if let Some(value) = f.get(key) {
                    result[name] = value.clone();
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_seven_for_one_or_many_endpoints_and_opt_in_extensions() {
        let blogs = json!({"endpoint":"blogs","api":{"apiFields":[
            {"fieldId":"title","kind":"text","name":"Title","required":true},
            {"fieldId":"body","kind":"richEditorV2","required":true},
            {"fieldId":"category","kind":"select","selectItems":[{"value":"Tech"},{"value":"Life"}]},
            {"fieldId":"views","kind":"number","numberMin":0,"numberMax":20},
            {"fieldId":"hidden","kind":"boolean","booleanInitialValue":false},
            {"fieldId":"date","kind":"date"},{"fieldId":"cover","kind":"media"},
            {"fieldId":"authors","kind":"relationList"},{"fieldId":"editor","kind":"relation"},
            {"fieldId":"extra","kind":"other"}
        ]}});
        let schema = convert(std::slice::from_ref(&blogs), false).unwrap();
        assert_eq!(schema["$schema"], "http://json-schema.org/draft-07/schema#");
        assert_eq!(schema["required"], json!(["title", "body"]));
        let props = &schema["properties"];
        assert_eq!(props["title"], json!({"type":"string"}));
        assert_eq!(props["body"]["contentMediaType"], "text/html");
        assert_eq!(props["category"]["enum"], json!(["Tech", "Life"]));
        assert_eq!(
            props["views"],
            json!({"type":"number","minimum":0,"maximum":20})
        );
        assert_eq!(props["hidden"]["default"], false);
        assert_eq!(props["date"]["format"], "date-time");
        assert_eq!(props["cover"]["required"], json!(["url"]));
        assert_eq!(props["authors"]["items"], props["editor"]);
        assert_eq!(props["extra"], json!({}));
        let tags = json!({"endpoint":"tags","api":{"apiFields":[{"fieldId":"name","kind":"textArea","required":true}]}});
        let many = convert(&[blogs, tags], true).unwrap();
        assert_eq!(many["blogs"]["title"], "blogs");
        assert_eq!(many["tags"]["required"], json!(["name"]));
        assert_eq!(
            many["blogs"]["properties"]["title"],
            json!({"type":"string","x-microcms-field-id":"title","x-microcms-field-name":"Title","x-microcms-kind":"text"})
        );
    }

    #[test]
    fn custom_field_keys_do_not_alias_distinct_timestamps() {
        let entry = json!({"endpoint":"posts","api":{
            "apiFields":[{"fieldId":"body","kind":"repeater","customFieldCreatedAtList":[1,"1",2]}],
            "customFields":[
                {"createdAt":1,"fields":[{"fieldId":"first","kind":"text"}]},
                {"createdAt":"1","fields":[{"fieldId":"second","kind":"text"}]},
                {"createdAt":2,"fields":[{"fieldId":"third","kind":"text"}]}
            ]
        }});
        let schema = convert(&[entry], false).unwrap();
        let choices = &schema["properties"]["body"]["items"]["oneOf"];
        for (i, id) in ["first", "second", "third"].into_iter().enumerate() {
            assert_eq!(choices[i]["properties"][id]["type"], "string");
        }
    }

    #[test]
    fn recursive_custom_fields_and_repeated_definitions() {
        let entry = json!({"endpoint":"pages","api":{"apiFields":[
        {"fieldId":"body","kind":"repeater","customFieldCreatedAtList":["a","b","missing"]},
        {"fieldId":"other","kind":"custom","customFieldCreatedAt":"a"}],
        "customFields":[
            {"createdAt":"a","fields":[{"fieldId":"self","kind":"custom","customFieldCreatedAt":"a","required":true}]},
            {"createdAt":"b","fields":[]}
        ]}});
        let schema = convert(&[entry], false).unwrap();
        let props = &schema["properties"];
        assert_eq!(props["body"]["items"]["oneOf"][0], props["other"]);
        assert_eq!(
            props["other"]["properties"]["self"],
            json!({"type":"object"})
        );
        assert_eq!(props["other"]["required"], json!(["self"]));
    }
}
