use serde_json::{Value, json};
use std::fs;

mod common;
#[path = "common/store.rs"]
mod store;
use store::Store;

fn setup() -> Store {
    Store::new(include_str!("fixtures/schema/store.json"))
}

#[test]
fn api_discovery_and_single_schema_exports_agree() {
    let mut store = setup();
    let apis = store.run(&["api", "list"]);
    assert_eq!(apis["totalCount"], 4);
    let info = store.run(&["api", "info", "authors"]);
    assert_eq!(info["name"], "執筆者");
    let settings = store.run(&["api", "schema", "inspect", "settings"]);
    assert_eq!(settings["type"], "object");
    let exported = store.run(&["api", "schema", "export", "authors"]);
    assert_eq!(exported["format"], "api-export");
    assert_eq!(store.json("authors-api-schema.json"), info);
    let single = store.run(&[
        "schema",
        "pull",
        "--format",
        "api-export",
        "--endpoints",
        "authors,authors",
    ]);
    assert_eq!(single["endpointCount"], 1);
    assert_eq!(store.json("microcms-schema.json"), info);
    store.offline = true;
    store.invalid(&["api", "list"]);
}

#[test]
fn missing_schemas_and_invalid_formats_preserve_existing_artifacts() {
    let mut store = setup();
    for name in [
        "microcms-schema.json",
        "microcms-types.d.ts",
        "missing-api-schema.json",
    ] {
        fs::write(store.path(name), "keep").unwrap();
    }
    for args in [
        &["api", "info", "missing"][..],
        &["api", "schema", "inspect", "missing"],
        &["api", "schema", "export", "missing"],
        &["schema", "pull", "--endpoints", "articles,missing"],
        &["types", "sync", "--endpoints", "missing"],
    ] {
        assert_eq!(store.check(args, 2, false)["code"], "NOT_FOUND");
    }
    store.invalid(&["schema", "pull", "--format", "api-export"]);
    store.invalid(&["schema", "pull", "--format", "invalid"]);
    store.offline = true;
    store.invalid(&["schema", "pull"]);
    fs::write(store.path("empty.json"), "{}").unwrap();
    store.invalid(&["types", "generate", "--schema", "empty.json"]);
    for name in [
        "microcms-schema.json",
        "microcms-types.d.ts",
        "missing-api-schema.json",
    ] {
        assert_eq!(fs::read_to_string(store.path(name)).unwrap(), "keep");
    }
}

#[test]
fn create_previews_validate_fields_and_disclose_charge_risk_without_writing() {
    let store = setup();
    let definition =
        json!({"apiFields":[{"kind":"text","name":"Title","fieldId":"title","required":true}]});
    let input = store.path("new.json");
    fs::write(&input, definition.to_string()).unwrap();
    let preview = store.run(&[
        "api",
        "create",
        "--file",
        "new.json",
        "--name",
        "Blog",
        "--endpoint",
        "blogs",
        "--type",
        "list",
        "--dry-run",
        "--allow-additional-charge",
    ]);
    assert_eq!(preview["dryRun"], true);
    assert_eq!(preview["requiresConfirmation"], true);
    assert_eq!(preview["riskLevel"], "high");
    assert_eq!(preview["allowAdditionalCharge"], true);
    assert_eq!(preview["payload"]["endpoint"], "blogs");
    assert_eq!(preview["payload"]["apiFields"], definition["apiFields"]);
    assert_eq!(store.json("new.json"), definition);
    store.invalid(&[
        "api",
        "create",
        "--file",
        "new.json",
        "--dry-run",
        "--type",
        "bad",
    ]);
    store.invalid(&["api", "create", "--file", "new.json", "--dry-run"]);
    let bad = json!({"name":"Bad","type":"list","endpoint":"bad","apiFields":[
        {"fieldId":"CreatedAt", "kind":"text", "name":"Created"},
        {"fieldId":"tag","kind":"select","name":"Tag","selectItems":[{"id":"short"}]}
    ]});
    fs::write(input, bad.to_string()).unwrap();
    let error = store.invalid(&["api", "create", "--file", "new.json", "--dry-run"]);
    let issues = error["details"]["issues"].as_array().unwrap();
    for path in ["apiFields.0.fieldId", "apiFields.1.selectItems.0.id"] {
        assert!(issues.iter().any(|issue| issue["path"] == path), "{error}");
    }
}

#[test]
fn schema_bundle_enables_offline_diffs_and_reports_relation_retargets() {
    let mut store = setup();
    let pulled = store.run(&["schema", "pull", "--out", "bundle.json"]);
    assert_eq!(
        pulled["endpoints"],
        json!(["articles", "authors", "companies", "settings"])
    );
    let mut baseline = store.json("bundle.json");
    assert_eq!(baseline["version"], "schema/v1");
    assert_eq!(baseline["serviceDomain"], "mock");
    baseline["pulledAt"]
        .as_str()
        .unwrap()
        .parse::<jiff::Timestamp>()
        .unwrap();
    let fields = &mut baseline["apis"][0]["api"]["apiFields"];
    fields[0]["required"] = json!(false);
    fields[2]["referencedApiEndpoint"] = json!("old");
    fs::write(store.path("before.json"), baseline.to_string()).unwrap();

    let diff = store.difference(&["schema", "diff", "--baseline", "before.json", "--exit-code"]);
    assert_eq!(diff["hasDiff"], true);
    assert_eq!(diff["summary"]["fieldsChanged"], 1);
    assert_eq!(diff["endpoints"][0]["changed"][0]["fieldId"], "title");
    store.offline = true;
    let relation = store.difference(&[
        "schema",
        "diff",
        "--baseline",
        "before.json",
        "--schema",
        "bundle.json",
        "--relations-only",
        "--exit-code",
    ]);
    assert_eq!(relation["removed"][0]["to"], "old");
    assert_eq!(relation["added"][0]["to"], "authors");
    let same = store.run(&[
        "schema",
        "diff",
        "--baseline",
        "bundle.json",
        "--schema",
        "bundle.json",
        "--exit-code",
    ]);
    assert_eq!(same["hasDiff"], false);
    assert_eq!(store.json("before.json"), baseline);
    fs::write(store.path("broken.json"), r#"{"apis":[]}"#).unwrap();
    store.invalid(&[
        "schema",
        "diff",
        "--baseline",
        "bundle.json",
        "--schema",
        "broken.json",
    ]);
}

#[test]
fn relations_and_diagrams_keep_external_nodes_and_nested_paths() {
    let mut store = setup();
    let incoming = store.run(&["schema", "relations", "authors", "--incoming"]);
    assert_eq!(incoming["relationCount"], 3);
    assert!(
        incoming["relations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|edge| edge["to"] == "authors")
    );
    store.invalid(&["schema", "relations", "products", "--outgoing"]);
    store.invalid(&["schema", "relations", "--outgoing"]);
    store.invalid(&["schema", "relations", "authors", "--incoming", "--outgoing"]);
    store.invalid(&["schema", "diagram", "--format", "xml"]);
    store.run(&["schema", "pull", "--out", "bundle.json"]);
    store.offline = true;
    store.invalid(&[
        "schema",
        "relations",
        "--schema",
        "bundle.json",
        "--endpoints",
        "missing",
    ]);
    let graph = store.run(&["schema", "diagram", "--schema", "bundle.json"]);
    assert_eq!(graph["externalEndpoints"], json!(["products"]));
    assert!(
        graph["relations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["fieldPath"] == "body[].product" && edge["to"] == "products")
    );
    for (format, file) in [("mermaid", "graph.mmd"), ("html", "graph.html")] {
        let saved = store.run(&[
            "schema",
            "diagram",
            "--schema",
            "bundle.json",
            "--format",
            format,
            "--out",
            file,
        ]);
        assert_eq!(saved["relationCount"], graph["relationCount"]);
        let text = fs::read_to_string(store.path(file)).unwrap();
        assert!(text.contains("products"));
        if format == "mermaid" {
            assert_eq!(text, graph["diagram"]);
            assert!(text.contains("flowchart LR"));
        } else {
            assert!(text.contains("class=\"wide\"") && text.contains("class=\"narrow\""));
            assert!(text.contains("data-target=\"products\""));
            assert!(!text.contains("mock-only"));
        }
    }
}

#[test]
fn json_schema_maps_required_fields_choices_and_nested_html() {
    let store = setup();
    store.run(&["schema", "pull", "--format", "json-schema"]);
    let all = store.json("microcms-schema.json");
    let articles = &all["articles"];
    assert_eq!(articles["required"], json!(["title"]));
    let props = &articles["properties"];
    assert_eq!(props["state"]["enum"], json!(["Draft", "Live"]));
    assert_eq!(
        props["body"]["items"]["properties"]["description"]["contentMediaType"],
        "text/html"
    );
    assert!(props["title"].get("x-microcms-kind").is_none());
    store.run(&[
        "schema",
        "pull",
        "--format",
        "json-schema",
        "--endpoints",
        "articles",
        "--include-extensions",
    ]);
    let one = store.json("microcms-schema.json");
    assert_eq!(
        one["properties"]["title"]["x-microcms-field-name"],
        "タイトル"
    );
}

#[test]
fn generated_types_round_trip_through_an_offline_schema_bundle() {
    let mut store = setup();
    let sync = store.run(&["types", "sync", "--schema-out", "bundle.json"]);
    assert_eq!(sync["endpointCount"], 4);
    assert_eq!(store.json("bundle.json")["version"], "schema/v1");
    let generated = fs::read_to_string(store.path("microcms-types.d.ts")).unwrap();
    assert!(generated.contains("title: string;"));
    assert!(generated.contains(r#"state?: "Draft" | "Live";"#));
    assert!(generated.contains(r#""articles": ArticlesContent;"#));
    let subset = store.run(&[
        "types",
        "generate",
        "--endpoints",
        "authors",
        "--out",
        "authors.d.ts",
    ]);
    assert_eq!(subset["endpointCount"], 1);
    assert!(
        !fs::read_to_string(store.path("authors.d.ts"))
            .unwrap()
            .contains("ArticlesContent")
    );
    store.offline = true;
    let offline = store.run(&[
        "types",
        "generate",
        "--schema",
        "bundle.json",
        "--out",
        "offline.d.ts",
    ]);
    assert_eq!(offline["source"], "schema_file");
    assert_eq!(
        fs::read_to_string(store.path("offline.d.ts")).unwrap(),
        generated
    );
}

#[test]
fn validation_separates_unknown_fields_strict_warnings_and_invalid_values() {
    let store = setup();
    let file = store.path("input.json");
    let args = ["validate", "articles", "--file", "input.json"];
    store.invalid(&args);
    for malformed in ["{", "[]"] {
        fs::write(&file, malformed).unwrap();
        store.invalid(&args);
    }
    fs::write(
        &file,
        r#"{"title":"こんにちは","state":["Live"],"extra":1}"#,
    )
    .unwrap();
    let result = store.run(&args);
    assert_eq!(result["valid"], true);
    assert_eq!(result["issues"][0]["code"], "UNKNOWN_FIELD");
    let strict = store.invalid(&[
        "validate",
        "articles",
        "--file",
        "input.json",
        "--strict-warnings",
    ]);
    assert_eq!(strict["details"]["strictWarnings"], true);
    assert_eq!(strict["details"]["issues"], result["issues"]);
    fs::write(&file, r#"{"state":"Other"}"#).unwrap();
    let invalid = store.invalid(&args);
    let issues = &invalid["details"]["issues"];
    assert_eq!(issues[0]["code"], "REQUIRED_FIELD_MISSING");
    assert_eq!(issues[1]["code"], "FIELD_VALUE_OUT_OF_RANGE");
    assert_eq!(issues[1]["allowedValues"], json!(["Draft", "Live"]));
}

#[test]
fn numeric_field_ids_flags_and_bounds_remain_valid_data() {
    let store = Store::new(&json!({"schemas":{"posts":{"endpoint":"posts","apiFields":[
        {"fieldId":"title","kind":"text","required":1},
        {"fieldId":"topics","kind":"select","multipleSelect":1,"selectItems":[{"value":"A"},{"value":"B"}]},
        {"fieldId":"321","kind":"number","numberMin":1.0},
        {"fieldId":"10","kind":"number","numberMin":0.000001}
    ]}}}).to_string());
    let payload = json!({"title":"x","topics":["A","B"],"10":0.1,"321":1});
    fs::write(store.path("input.json"), payload.to_string()).unwrap();
    let preview = store.run(&[
        "content",
        "create",
        "posts",
        "--file",
        "input.json",
        "--dry-run",
    ]);
    assert_eq!(preview["normalizedPayload"]["topics"], payload["topics"]);
    assert_eq!(store.json("input.json"), payload);
    store.run(&["schema", "pull", "--format", "json-schema"]);
    let schema: Value = store.json("microcms-schema.json");
    assert_eq!(schema["required"], json!(["title"]));
    let props = &schema["properties"];
    assert_eq!(props["topics"]["type"], "array");
    assert_eq!(props["321"]["minimum"].as_f64(), Some(1.0));
    assert_eq!(props["10"]["minimum"].as_f64(), Some(1e-6));
}
