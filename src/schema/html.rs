//! Standalone, offline browser view. Only the bundled UI translations enter
//! the script. All schema and command-line data stays in escaped HTML.
use super::{
    array,
    diagram::{outside, text},
    graph::{Layout, Node, layout},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    sync::LazyLock,
};

static MESSAGES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("messages.json")).unwrap());

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn label(key: &str) -> String {
    format!(
        r#"<span data-label="{key}">{}</span>"#,
        escape(text(&MESSAGES[key]["en"]))
    )
}

fn joined(values: &Value, separator: &str) -> String {
    escape(
        &array(values)
            .iter()
            .map(text)
            .collect::<Vec<_>>()
            .join(separator),
    )
}

fn fields(items: &Value) -> String {
    let mut output = String::new();
    for field in array(items) {
        let id = escape(text(&field["fieldId"]));
        let name = if field["name"] == field["fieldId"] {
            String::new()
        } else {
            escape(text(&field["name"]))
        };
        let kind = escape(text(&field["kind"]));
        let reference = if let Some(endpoint) = field["referencedApiEndpoint"].as_str() {
            format!("→ {}", escape(endpoint))
        } else {
            joined(&field["customFieldIds"], ", ")
        };
        let mut flags = String::new();
        for (key, flag) in [("required", "required"), ("isUnique", "unique")] {
            if field[key] == true {
                write!(flags, " · {}", label(flag)).unwrap();
            }
        }
        let mut values = String::new();
        if !array(&field["selectValues"]).is_empty() {
            write!(
                values,
                "<small>{}</small>",
                joined(&field["selectValues"], " / ")
            )
            .unwrap();
        }
        write!(
            output,
            r#"<div class="field">
    <div><code>{id}</code> {name}</div>
    <small>{kind} {reference} {flags}</small>
    {values}
  </div>"#
        )
        .unwrap();
    }
    output
}

fn definition(api: &Value) -> String {
    let id = escape(text(&api["endpoint"]));
    let mut custom = String::new();
    for def in array(&api["customFields"]) {
        write!(
            custom,
            "<details><summary>{} · {}</summary>{}</details>",
            escape(text(&def["name"])),
            escape(text(&def["fieldId"])),
            fields(&def["fields"])
        )
        .unwrap();
    }
    format!(
        r#"<details class="definition" data-id="{id}" hidden>
    <summary>{} · {id} ({})</summary>
    {}
    {custom}
  </details>"#,
        label("fields"),
        array(&api["fields"]).len(),
        fields(&api["fields"])
    )
}

fn lines(layout: &Layout<'_>, mode: &str) -> String {
    let mut output = format!(
        r#"<svg class="{mode}" width="{}" height="{}" aria-hidden="true">
    <defs>"#,
        layout.width, layout.height
    );
    for state in ["normal", "active"] {
        write!(output,r#"<marker id="{mode}-{state}" markerWidth="10" markerHeight="10" refX="9" refY="5" orient="auto" markerUnits="userSpaceOnUse"><path d="M0 0L10 5L0 10Z"/></marker>"#).unwrap();
    }
    output.push_str("</defs>\n    ");
    for (index, path) in layout.paths.iter().enumerate() {
        write!(output,r#"<g data-link="{index}"><title>{}</title><path d="{}"/><text x="{}" y="{}" dy=".35em">{}</text></g>"#,
            escape(&path.text),path.d,path.x,path.y,escape(&path.caption)).unwrap();
    }
    output.push_str("\n    </svg>");
    output
}

fn bounds(node: &Node<'_>) -> String {
    format!(
        "left:{}px;top:{}px;width:{}px;height:{}px",
        node.left, node.top, node.width, node.height
    )
}

fn network(relations: &[Value], node: &impl Fn(&str) -> String) -> String {
    if relations.is_empty() {
        return String::new();
    }
    let wide = layout(relations, false);
    let narrow = layout(relations, true);
    let mut vertices = String::new();
    for (w, n) in wide.nodes.iter().zip(&narrow.nodes) {
        write!(
            vertices,
            r#"<div class="vertex" data-wide="{}" data-narrow="{}">{}</div>"#,
            bounds(w),
            bounds(n),
            node(w.id)
        )
        .unwrap();
    }
    format!(
        r#"<div id="network">
    <div class="tools">
      <span>{} → {}</span>
      <label><input type="checkbox" checked id="paths"> {}</label>
      <div><button id="minus">−</button><button id="plus">+</button><button id="fit">{}</button></div>
    </div>
    <div id="viewport" tabindex="0"><div id="paper"><div id="canvas">
      {}{}
      {vertices}
    </div></div></div>
    <small>{}</small>
  </div>"#,
        label("incoming"),
        label("outgoing"),
        label("paths"),
        label("fit"),
        lines(&wide, "wide"),
        lines(&narrow, "narrow"),
        label("legend")
    )
}

fn relation_list(relations: &[Value], node: &impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    // Traversal emits links grouped by source in endpoint order. Use the same
    // index here and in both SVGs so search and hover highlight the right path.
    let mut index = 0;
    for links in relations.chunk_by(|a, b| a["from"] == b["from"]) {
        let from = text(&links[0]["from"]);
        write!(
            out,
            r#"
    <section class="group" data-source="{}">
      <div class="source">{}</div>
      <div class="branches">"#,
            escape(from),
            node(from)
        )
        .unwrap();
        for r in links {
            let to = text(&r["to"]);
            let count = label(if r["multiple"] == true {
                "multiple"
            } else {
                "single"
            });
            let required = label(if r["required"] == true {
                "required"
            } else {
                "optional"
            });
            let self_ref = if from == to {
                format!(" · {}", label("self"))
            } else {
                String::new()
            };
            write!(
                out,
                r#"
        <div class="branch" data-index="{index}" data-target="{}">
          <div class="edge"><code>{}</code>
          <small>{count} · {required}{self_ref}</small></div>
          {}
        </div>"#,
                escape(to),
                escape(text(&r["fieldPath"])),
                node(to)
            )
            .unwrap();
            index += 1;
        }
        out.push_str("</div>\n    </section>");
    }
    out
}

pub(super) fn render(
    model: &Value,
    service: Option<&str>,
    sources: &[&str],
    focus: Option<&str>,
    direction: &str,
) -> String {
    let service = service.filter(|s| !s.is_empty());
    let title = service.map(escape).unwrap_or_else(|| label("schema"));
    let endpoints = array(&model["endpoints"]);
    let relations = array(&model["relations"]);
    let apis: HashMap<_, _> = endpoints
        .iter()
        .map(|a| (text(&a["endpoint"]), text(&a["name"])))
        .collect();
    let ids: Vec<_> = endpoints
        .iter()
        .map(|a| text(&a["endpoint"]))
        .chain(outside(model))
        .collect();
    let connected: HashSet<_> = relations
        .iter()
        .flat_map(|r| [text(&r["from"]), text(&r["to"])])
        .collect();
    let node = |id: &str| {
        let name = apis.get(id).copied().unwrap_or(id);
        let title = if name == id {
            escape(id)
        } else {
            format!("{} ({})", escape(name), escape(id))
        };
        let class = if apis.contains_key(id) {
            ""
        } else {
            " external"
        };
        let extra = if !apis.contains_key(id) {
            format!("<small>{}</small>", label("outside"))
        } else if name != id {
            format!("<code>{}</code>", escape(id))
        } else {
            String::new()
        };
        format!(
            r#"<button class="node{class}" title="{title}" data-id="{}">
      <b>{}</b>{extra}
    </button>"#,
            escape(id),
            escape(name)
        )
    };
    let mut counts = HashMap::new();
    for &id in &ids {
        *counts
            .entry(apis.get(id).copied().unwrap_or(id))
            .or_insert(0) += 1;
    }
    let mut navigation = String::new();
    let mut isolated = String::new();
    for id in ids {
        let name = apis.get(id).copied().unwrap_or(id);
        let suffix = if counts[name] > 1 && name != id {
            format!(" ({})", escape(id))
        } else {
            String::new()
        };
        let (class, extra) = if apis.contains_key(id) {
            ("", String::new())
        } else {
            (r#" class="external""#, format!(" · {}", label("outside")))
        };
        write!(
            navigation,
            r#"<button data-id="{}"{class}><span>{}{suffix}</span>{extra}</button>"#,
            escape(id),
            escape(name)
        )
        .unwrap();
        if !connected.contains(id) {
            isolated.push_str(&node(id));
        }
    }
    let focus = focus.unwrap_or_default();
    let scope = if !focus.is_empty() || !sources.is_empty() {
        format!("<small>{}</small>", label("scope"))
    } else {
        String::new()
    };
    let source_note = if sources.is_empty() {
        String::new()
    } else {
        format!(
            "<p>{} · {}</p>",
            label("sources"),
            escape(&sources.join(", "))
        )
    };
    let filter_note = if focus.is_empty() {
        String::new()
    } else {
        format!(
            "<p>{} · {} · {}</p>",
            label("filtered"),
            escape(focus),
            label(direction)
        )
    };
    let script = include_str!("diagram.js").replace(
        "/*messages*/{}",
        &MESSAGES.to_string().replace('<', "\\u003c"),
    );
    format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{} · {}</title>
<style>{}</style></head>
<body data-focus="{}">
<header><strong>mcms-cli</strong><span class="slash">/</span><span id="service">{title}</span>
<div id="language" role="group" aria-label="Language">
<button lang="ja" type="button">日本語</button><button lang="en" type="button">EN</button>
</div></header>
<main>
<aside><div class="filters">
<input type="search" placeholder="{search}" aria-label="{search}">
<div id="inspector" hidden>
<button id="clear">← {}</button>
<div id="references"></div>
{}
{scope}
</div>
<nav aria-label="Endpoints">
<button data-id="">{}</button>
{navigation}
</nav>
</div></aside>
<article>
<div class="toolbar"><div><h1 tabindex="-1">API references</h1>
<div id="stats" aria-live="polite"></div></div>
<div class="toggle"><button aria-pressed="true" id="map">{}</button><button aria-pressed="false" id="list">{}</button></div></div>
{source_note}
{filter_note}
{}
<div id="views" class="list">
<div id="rows" hidden>{}</div>
<section id="isolated"><h2>{}</h2><div>{isolated}</div></section>
</div>
<p id="empty" hidden>{}</p>
<footer>{}</footer>
</article></main>
<script>{script}</script>
</body></html>
"#,
        escape(service.unwrap_or(text(&MESSAGES["schema"]["en"]))),
        text(&MESSAGES["title"]["en"]),
        include_str!("diagram.css"),
        escape(focus),
        label("close"),
        endpoints.iter().map(definition).collect::<String>(),
        label("all"),
        label("map"),
        label("list"),
        network(relations, &node),
        relation_list(relations, &node),
        label("isolated"),
        label("empty"),
        label("note"),
        search = escape(text(&MESSAGES["search"]["en"]))
    )
}

#[cfg(test)]
mod tests {
    use super::super::diagram_model;
    use super::*;
    use serde_json::json;

    #[test]
    fn escapes_names_and_paths_disambiguates_navigation_and_keeps_isolated_apis() {
        let model = diagram_model(&[
            json!({"endpoint":"articles","name":"記事","api":{"apiFields":[
                {"fieldId":"x</text><script>","name":"<b>Title</b>","kind":"relation","referencedApiEndpoint":"authors"},
                {"fieldId":"tags","kind":"relationList","referencedApiEndpoint":"authors"},
                {"fieldId":"choice","kind":"select","isUnique":true,"selectItems":[{"value":"ウォッシュド"},{"value":"ナチュラル"}]}
            ]}}),
            json!({"endpoint":"news","name":"記事","api":{}}),
            json!({"endpoint":"settings","api":{}}),
        ]);
        let html = render(&model, Some("example"), &[], None, "both");
        for token in [
            "example · API references",
            "ウォッシュド / ナチュラル",
            "unique",
            "tags[]",
            "Outside scope",
            "<details",
            "</script>",
            "x&lt;/text&gt;&lt;script&gt;",
            "&lt;b&gt;Title&lt;/b&gt;",
            "記事 (news)",
            "記事 (articles)",
            "<span>settings</span>",
        ] {
            assert!(html.contains(token), "{token}");
        }
        assert_eq!(html.matches("class=\"vertex\"").count(), 2);
        assert!(!html.contains("x</text><script>"));
        assert!(!html.contains("http"));
        assert!(
            html.split("id=\"isolated\"")
                .nth(1)
                .unwrap()
                .contains("data-id=\"settings\"")
        );
    }

    #[test]
    fn no_canvas_without_links_and_no_schema_data_in_script() {
        let model = diagram_model(&[
            json!({"endpoint":"settings","name":"<script>alert(1)</script>","api":{}}),
        ]);
        let html = render(&model, None, &[], None, "both");
        assert!(!html.contains("id=\"canvas\""));
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;"));
        let script = html.split("<script>").nth(1).unwrap();
        assert!(script.contains("APIの参照関係"));
        assert!(script.contains("navigator.languages"));
        assert!(!script.contains("alert(1)"));
    }
}
