//! The same relation paths drive the diagram, references, and snapshot commands.
use super::{
    Bundle, Source, array,
    fields::{allowed, string},
    html, save,
};
use crate::{
    Error, Output, Result,
    args::{
        Arguments, Choice, Matches, OutputOptions, choice, endpoint, endpoints, flag, output,
        schema_file,
    },
    values::Endpoint,
};
use clap::Arg;
use indexmap::IndexSet;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

pub(super) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn diagram_fields(value: &Value, by_date: &HashMap<&str, &str>) -> Vec<Value> {
    array(value)
        .iter()
        .filter_map(|field| {
            let id = string(&field["fieldId"])?;
            let kind = string(&field["kind"]).unwrap_or("unknown");
            let mut custom = IndexSet::new();
            custom.extend(
                std::iter::once(&field["customFieldId"])
                    .chain(array(&field["customFieldIds"]))
                    .filter_map(string),
            );
            custom.extend(
                std::iter::once(&field["customFieldCreatedAt"])
                    .chain(array(&field["customFieldCreatedAtList"]))
                    .filter_map(string)
                    .filter_map(|date| by_date.get(date).copied()),
            );
            let values = if kind == "select" {
                allowed(field)
            } else {
                vec![]
            };
            Some(json!({
                "fieldId":id,"name":string(&field["name"]).unwrap_or(id),"kind":kind,
                "required":field["required"]==true,"isUnique":field["isUnique"]==true,
                "referencedApiEndpoint":string(&field["referencedApiEndpoint"]),
                "selectValues":values,"customFieldIds":custom.into_iter().collect::<Vec<_>>()
            }))
        })
        .collect()
}

fn relations_for(
    endpoint: &str,
    fields: &[Value],
    definitions: &[Value],
    relations: &mut Vec<Value>,
) {
    let by_id: HashMap<_, _> = definitions
        .iter()
        .map(|def| (text(&def["fieldId"]), array(&def["fields"])))
        .collect();
    // Track only active definitions. Two sibling fields reusing a definition
    // produce two distinct paths. Explicit stack handles deeply nested imports.
    let mut stack: Vec<_> = fields
        .iter()
        .rev()
        .map(|f| (f, String::new(), Vec::<Option<&str>>::new()))
        .collect();
    while let Some((field, mut path, definitions)) = stack.pop() {
        path.push_str(text(&field["fieldId"]));
        if let Some(target) = field["referencedApiEndpoint"].as_str() {
            let mut segments = definitions.clone();
            segments.push(None);
            relations.push(
                json!({"from":endpoint,"fieldPath":path,"definitionPath":segments,"to":target,
                "multiple":field["kind"]=="relationList","required":field["required"]}),
            );
        }
        path.push_str(if field["kind"] == "repeater" {
            "[]."
        } else {
            "."
        });
        for id in array(&field["customFieldIds"]).iter().rev().map(text) {
            if definitions.contains(&Some(id)) {
                continue;
            }
            if let Some(items) = by_id.get(id) {
                let mut next = definitions.clone();
                next.push(Some(id));
                stack.extend(items.iter().rev().map(|f| (f, path.clone(), next.clone())));
            }
        }
    }
}

pub fn diagram_model(apis: &[Value]) -> Value {
    let mut endpoints = vec![];
    let mut relations = vec![];
    for entry in apis {
        let endpoint = text(&entry["endpoint"]);
        let api = &entry["api"];
        let definitions = array(&api["customFields"]);
        let by_date = definitions
            .iter()
            .filter_map(|def| Some((string(&def["createdAt"])?, string(&def["fieldId"])?)))
            .collect();
        let fields = diagram_fields(
            if api["apiFields"].is_null() {
                &api["fields"]
            } else {
                &api["apiFields"]
            },
            &by_date,
        );
        let custom:Vec<_> = definitions.iter().filter_map(|def| {
            let id = string(&def["fieldId"])?;
            Some(json!({"fieldId":id,"name":string(&def["name"]).unwrap_or(id),"fields":diagram_fields(&def["fields"],&by_date)}))
        }).collect();
        relations_for(endpoint, &fields, &custom, &mut relations);
        endpoints.push(json!({
            "endpoint":endpoint,"name":entry["name"].as_str().or_else(|| string(&api["name"])).unwrap_or(endpoint),
            "type":entry["type"].as_str().or_else(||string(&api["type"])),"fields":fields,"customFields":custom
        }));
    }
    let mut model = json!({});
    model["endpoints"] = Value::Array(endpoints);
    model["relations"] = Value::Array(relations);
    model
}

pub(super) fn outside(model: &Value) -> Vec<&str> {
    let known: HashSet<_> = array(&model["endpoints"])
        .iter()
        .map(|a| text(&a["endpoint"]))
        .collect();
    let mut ids: Vec<_> = array(&model["relations"])
        .iter()
        .map(|r| text(&r["to"]))
        .filter(|id| !known.contains(id))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

pub(super) fn diff(before: &[Value], after: &[Value]) -> Value {
    let a = diagram_model(before);
    let b = diagram_model(after);
    let difference = |left: &Value, right: &Value| {
        let keys: HashSet<_> = array(&right["relations"]).iter().collect();
        array(&left["relations"])
            .iter()
            .filter(|item| !keys.contains(item))
            .cloned()
            .collect::<Vec<_>>()
    };
    let added = difference(&b, &a);
    let removed = difference(&a, &b);
    json!({"hasDiff":!added.is_empty()||!removed.is_empty(),"added":added,"removed":removed})
}

fn render_text(model: &Value) -> String {
    let outside = outside(model);
    let mut connected = HashSet::new();
    let mut lines = vec![];
    for r in array(&model["relations"]) {
        let (from, to) = (text(&r["from"]), text(&r["to"]));
        connected.extend([from, to]);
        let multi = if r["multiple"] == true { "[]" } else { "" };
        let suffix = if from == to {
            " (self)"
        } else if outside.contains(&to) {
            " (outside scope)"
        } else {
            ""
        };
        let required = if r["required"] == true {
            " (required)"
        } else {
            ""
        };
        lines.push(format!(
            "{from}.{}{multi} → {to}{suffix}{required}",
            text(&r["fieldPath"])
        ));
    }
    for item in array(&model["endpoints"]) {
        let id = text(&item["endpoint"]);
        if !connected.contains(id) {
            lines.push(format!("{id} (no matching references)"));
        }
    }
    lines.join("\n") + "\n"
}

fn label(s: &str) -> String {
    let mut escaped = String::new();
    for c in s.chars() {
        if c.is_control() {
            escaped.push(' ');
        } else if matches!(c, '"' | '&' | '<' | '>' | '#' | '|' | '%') {
            write!(escaped, "#{};", c as u32).unwrap();
        } else {
            escaped.push(c);
        }
    }
    escaped
}

fn mermaid(model: &Value) -> String {
    let mut output = String::from("flowchart LR\n");
    let mut ids = HashMap::new();
    for api in array(&model["endpoints"]) {
        let endpoint = text(&api["endpoint"]);
        let name = text(&api["name"]);
        let title = if name == endpoint {
            name.to_string()
        } else {
            format!("{name} ({endpoint})")
        };
        let id = ids.len();
        ids.insert(endpoint, id);
        writeln!(output, "  api{id}[\"{}\"]", label(&title)).unwrap();
    }
    for endpoint in outside(model) {
        let id = ids.len();
        ids.insert(endpoint, id);
        writeln!(output, "  api{id}[\"{} (outside scope)\"]", label(endpoint)).unwrap();
    }
    for edge in array(&model["relations"]) {
        let from = ids[text(&edge["from"])];
        let to = ids[text(&edge["to"])];
        let path = label(text(&edge["fieldPath"]));
        let suffix = if edge["multiple"] == true { "[]" } else { "" };
        writeln!(output, "  api{from} -->|\"{path}{suffix}\"| api{to}").unwrap();
    }
    output
}

fn focus(model: &mut Value, id: &str, incoming: bool, outgoing: bool) -> Result<()> {
    let included = array(&model["endpoints"])
        .iter()
        .any(|api| api["endpoint"] == id);
    if !included {
        if !outside(model).contains(&id) {
            return Err(Error::invalid(format!("Unknown endpoint: {id}")));
        }
        if !incoming {
            return Err(Error::invalid(format!(
                "Source schema unavailable for {id}. Use --incoming or include its schema."
            )));
        }
    }
    let mut visible = HashSet::from([id.to_owned()]);
    model["relations"].as_array_mut().unwrap().retain(|r| {
        let matched = (!incoming && r["from"] == id) || (!outgoing && r["to"] == id);
        if matched {
            visible.insert(text(&r["from"]).to_owned());
            visible.insert(text(&r["to"]).to_owned());
        }
        matched
    });
    model["endpoints"]
        .as_array_mut()
        .unwrap()
        .retain(|api| visible.contains(text(&api["endpoint"])));
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Mermaid,
    Html,
}

impl Choice for Format {
    const CHOICES: &'static [(&'static str, Self)] = &[
        ("text", Self::Text),
        ("mermaid", Self::Mermaid),
        ("html", Self::Html),
    ];
}

/// Which references of the chosen endpoint to keep.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Both,
    Incoming,
    Outgoing,
}

impl Direction {
    fn name(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Incoming => "incoming",
            Self::Outgoing => "outgoing",
        }
    }
}

/// The arguments of `schema relations` and `schema diagram`. The two
/// commands differ only in their default format.
pub(crate) struct View {
    pub schema: Option<String>,
    endpoint: Option<Endpoint>,
    direction: Direction,
    format: Format,
    out: Option<String>,
    endpoints: Vec<Endpoint>,
}

impl View {
    fn define(format: &'static str) -> Vec<Arg> {
        vec![
            endpoint().required(false),
            flag("incoming", "Show incoming references")
                .requires("endpoint")
                .conflicts_with("outgoing"),
            flag("outgoing", "Show outgoing references").requires("endpoint"),
            schema_file(),
            choice::<Format>("format", "FORMAT", "Output format").default_value(format),
            output(),
            endpoints(),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        let direction = match (m.flag("incoming"), m.flag("outgoing")) {
            (false, false) => Direction::Both,
            (true, false) => Direction::Incoming,
            (false, true) => Direction::Outgoing,
            (true, true) => unreachable!("the option parser rejects the pair"),
        };
        Ok(Self {
            schema: m.text("schema"),
            endpoint: m.optional_endpoint(),
            direction,
            format: m.choice("format").expect("default value"),
            out: m.text("out"),
            endpoints: m.endpoints().unwrap_or_default(),
        })
    }
}

pub(crate) struct Relations(pub View);

impl Arguments for Relations {
    fn define() -> Vec<Arg> {
        View::define(Format::Text.name())
    }

    fn parse(m: &Matches) -> Result<Self> {
        View::parse(m).map(Self)
    }
}

pub(crate) struct Diagram(pub View);

impl Arguments for Diagram {
    fn define() -> Vec<Arg> {
        View::define(Format::Mermaid.name())
    }

    fn parse(m: &Matches) -> Result<Self> {
        View::parse(m).map(Self)
    }
}

pub(crate) fn view(source: &Source, output: &OutputOptions, args: &View) -> Result<Output> {
    let format = args.format;
    let incoming = args.direction == Direction::Incoming;
    let outgoing = args.direction == Direction::Outgoing;
    let endpoint = args.endpoint.as_deref();
    let selection = &args.endpoints;
    let bundle = Bundle::load(source, selection)?;
    let mut model = diagram_model(&bundle.apis);
    if let Some(id) = endpoint {
        focus(&mut model, id, incoming, outgoing)?;
    }
    let direction = args.direction.name();
    let content = match format {
        Format::Html => html::render(
            &model,
            bundle.service_domain.as_deref(),
            &selection.iter().map(|e| e.as_str()).collect::<Vec<_>>(),
            endpoint,
            direction,
        ),
        Format::Mermaid => mermaid(&model),
        Format::Text => render_text(&model),
    };
    let mut data = json!({});
    if let Some(out) = &args.out {
        save(out, &content)?;
        data["out"] = json!(out);
    } else if !output.json {
        return Ok(Output::with_id(
            json!(content.trim_end()),
            bundle.request_id,
        ));
    }
    let sources: Vec<_> = bundle.apis.iter().map(|a| &a["endpoint"]).collect();
    let endpoints: Vec<_> = array(&model["endpoints"])
        .iter()
        .map(|a| &a["endpoint"])
        .collect();
    data["format"] = json!(format.name());
    data["scope"] = json!({"sources":sources,"endpoint":endpoint,"direction":direction});
    data["endpointCount"] = json!(endpoints.len());
    data["endpoints"] = json!(endpoints);
    data["externalEndpoints"] = json!(outside(&model));
    data["relationCount"] = json!(array(&model["relations"]).len());
    data["relations"] = model["relations"].take();
    if data.get("out").is_none() && format != Format::Text {
        data["diagram"] = Value::String(content);
    }
    Ok(Output::with_id(data, bundle.request_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traverses_nested_repeaters_and_stops_recursive_definitions_per_path() {
        let model = diagram_model(&[json!({"endpoint":"articles","api":{"apiFields":[
            {"fieldId":"top","kind":"custom","customFieldCreatedAt":"t"},
            {"fieldId":"blocks","kind":"repeater","customFieldIds":["body","seo"],"customFieldCreatedAtList":["t"]}
        ],"customFields":[
            {"fieldId":"body","fields":[
                {"fieldId":"criteria","kind":"relationList","referencedApiEndpoint":"criteria"},
                {"fieldId":"inner","kind":"custom","customFieldId":"seo"}
            ]},
            {"fieldId":"seo","createdAt":"t","fields":[
                {"fieldId":"again","kind":"custom","customFieldId":"seo"},
                {"fieldId":"related","kind":"relation","referencedApiEndpoint":"articles"}
            ]},
            {"fieldId":"unused","fields":[{"fieldId":"unused","referencedApiEndpoint":"unused"}]}
        ]}})]);
        let paths: Vec<_> = array(&model["relations"])
            .iter()
            .map(|r| text(&r["fieldPath"]))
            .collect();
        assert_eq!(
            paths,
            [
                "top.related",
                "blocks[].criteria",
                "blocks[].inner.related",
                "blocks[].related"
            ]
        );
        assert_eq!(
            model["relations"][2]["definitionPath"],
            json!(["body", "seo", null])
        );
        assert!(render_text(&model).contains("articles.top.related → articles (self)"));
        assert!(mermaid(&model).contains("api0 -->|\"blocks[].criteria[]\"| api1"));
    }

    #[test]
    fn escapes_delimiters_and_keeps_ids_distinct() {
        let model = diagram_model(&[
            json!({"endpoint":"my-api","name":"a\"\n|","api":{}}),
            json!({"endpoint":"my_api","api":{}}),
        ]);
        assert_eq!(
            mermaid(&model),
            "flowchart LR\n  api0[\"a#34; #124; (my-api)\"]\n  api1[\"my_api\"]\n"
        );
    }

    #[test]
    fn scopes_sources_and_detects_constraint_changes() {
        let mut api = json!({"endpoint":"posts","api":{"apiFields":[{"fieldId":"author","kind":"relation","referencedApiEndpoint":"authors"}]}});
        let mut model = diagram_model(std::slice::from_ref(&api));
        assert_eq!(outside(&model), ["authors"]);
        assert!(focus(&mut model, "authors", false, false).is_err());
        focus(&mut model, "authors", true, false).unwrap();
        let previous = api.clone();
        api["api"]["apiFields"][0]["required"] = json!(true);
        let changes = diff(&[previous], &[api]);
        assert_eq!(changes["added"][0]["required"], true);
        assert_eq!(changes["removed"][0]["required"], false);
    }
}
