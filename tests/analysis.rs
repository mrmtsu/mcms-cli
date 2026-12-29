use serde_json::{Value, json};
use std::fs;

mod common;
#[path = "common/store.rs"]
mod store;
use store::Store;

fn setup() -> Store {
    Store::new(include_str!("fixtures/analysis/store.json"))
}

fn offline() -> Store {
    let mut store = setup();
    fs::write(
        store.path("saved.json"),
        include_bytes!("fixtures/analysis/saved.json"),
    )
    .unwrap();
    store.offline = true;
    store
}

fn find<'a>(rows: &'a Value, key: &str, value: &str) -> &'a Value {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|entry| entry[key] == value)
        .unwrap_or_else(|| panic!("missing {key}={value} in {rows}"))
}

#[test]
fn snapshot_is_private_by_default_and_distinguishes_unreadable_from_empty() {
    let mut store = offline();
    store.offline = false;
    let path = store.path("snapshot.json");
    fs::write(&path, "old").unwrap();
    let result = store.run(&["content", "snapshot", "--out", "snapshot.json"]);
    assert_eq!(result["scope"]["complete"], false);
    assert_eq!(result["summary"]["records"], 8);
    assert_eq!(result["summary"]["unknownEndpoints"], 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let doc = store.json("snapshot.json");
    assert_eq!(doc["version"], "content-snapshot/v1");
    assert_eq!(doc["pulledAt"], result["pulledAt"]);
    doc["pulledAt"]
        .as_str()
        .unwrap()
        .parse::<jiff::Timestamp>()
        .unwrap();
    let scope = &doc["scope"];
    assert_eq!(scope["full"], false);
    assert_eq!(scope["publishedOnly"], true);
    let news = find(&scope["endpoints"], "endpoint", "news");
    assert_eq!(news.get("recordCount"), Some(&Value::Null));
    assert_eq!(
        find(&scope["endpoints"], "endpoint", "empty")["recordCount"],
        0
    );
    assert_eq!(scope["unknownEndpoints"][0]["endpoint"], "news");
    let snapshot = fs::read_to_string(path).unwrap();
    for hidden in [
        "secret body",
        "private",
        "expanded body",
        "body only",
        "mock-only",
    ] {
        assert!(!snapshot.contains(hidden), "leaked {hidden}");
    }
    store.offline = true;
    let diff = store.run(&[
        "content",
        "snapshot",
        "diff",
        "saved.json",
        "snapshot.json",
        "--exit-code",
    ]);
    assert_eq!(diff["hasDiff"], false);
    assert_eq!(diff["notComparedEndpoints"][0]["endpoint"], "news");
    assert_eq!(diff["removedContents"], json!([]));
}

#[test]
#[cfg(unix)]
fn snapshot_refuses_a_symlinked_file_or_output_directory() {
    use std::os::unix::fs::symlink;
    let store = setup();
    let target = store.path("private");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("saved.json"), "keep this").unwrap();
    symlink(target.join("saved.json"), store.path("file.json")).unwrap();
    symlink(&target, store.path("redirect")).unwrap();
    for name in ["file.json", "redirect/saved.json"] {
        store.invalid(&["content", "snapshot", "--out", name, "--full"]);
        assert_eq!(
            fs::read_to_string(target.join("saved.json")).unwrap(),
            "keep this"
        );
    }
}

#[test]
fn full_snapshot_preserves_nested_values_and_diff_names_only_changed_fields() {
    let mut store = setup();
    let result = store.run(&[
        "content",
        "snapshot",
        "--full",
        "--endpoints",
        "posts",
        "--out",
        "full.json",
    ]);
    assert_eq!(result["scope"]["full"], true);
    assert_eq!(result["scope"]["complete"], true);
    assert!(result["warnings"].to_string().contains("sensitive"));
    let mut doc = store.json("full.json");
    let rows = doc["contents"][0]["records"].as_array_mut().unwrap();
    let row = rows.iter_mut().find(|row| row["id"] == "p1").unwrap();
    assert_eq!(row["body"], "secret body");
    assert_eq!(row["categories"][1]["body"], "expanded body");
    row["blocks"][1]["note"] = json!("new private note");
    fs::write(store.path("after.json"), doc.to_string()).unwrap();
    store.offline = true;
    let args = [
        "content",
        "snapshot",
        "diff",
        "full.json",
        "after.json",
        "--exit-code",
    ];
    let diff = store.difference(&args);
    assert_eq!(diff["hasDiff"], true);
    assert_eq!(
        diff["changedContents"][0]["changedFields"],
        json!(["blocks"])
    );
    assert!(!diff.to_string().contains("private note"));
    assert_eq!(store.run(&args[..5])["hasDiff"], true);
    doc["serviceDomain"] = json!("unrelated");
    fs::write(store.path("after.json"), doc.to_string()).unwrap();
    store.invalid(&args);
}

#[test]
fn references_respect_nested_definitions_and_distinguish_missing_targets() {
    let mut store = offline();
    let args = [
        "content",
        "references",
        "categories",
        "A",
        "--snapshot",
        "saved.json",
    ];
    let data = store.run(&args);
    assert_eq!(data["source"]["kind"], "snapshot");
    assert_eq!(data["checkedAt"], store.json("saved.json")["pulledAt"]);
    assert_eq!(data["target"]["displayName"], "Alpha");
    assert_eq!(data["scope"]["complete"], false);
    assert_eq!(data["summary"]["referencingContents"], 3);
    assert_eq!(data["summary"]["referencePlaces"], 7);
    let paths = data["references"].as_array().unwrap();
    assert!(
        paths
            .iter()
            .any(|entry| entry["fieldPath"] == "blocks[1].link")
    );
    assert!(
        !paths
            .iter()
            .any(|entry| entry["fieldPath"] == "blocks[0].link")
    );
    let places: Vec<_> = paths
        .iter()
        .filter(|entry| entry["fieldPath"] == "seo.related")
        .map(|entry| entry["index"].as_u64().unwrap())
        .collect();
    assert_eq!(places, [0, 2]);

    let tags = store.run(&[
        "content",
        "references",
        "tags",
        "A",
        "--snapshot",
        "saved.json",
    ]);
    assert_eq!(tags["target"]["displayNameStatus"], "unknown");
    assert_eq!(tags["summary"]["referencePlaces"], 1);
    assert_eq!(tags["references"][0]["fieldPath"], "blocks[0].link");
    store.offline = false;
    let scoped = store.run(&[
        "content",
        "references",
        "categories",
        "A",
        "--endpoints",
        "posts",
    ]);
    assert_eq!(scoped["source"]["kind"], "live");
    assert_eq!(scoped["scope"]["complete"], true);
    assert_eq!(scoped["summary"]["referencePlaces"], 6);
    let absent = store.run(&["content", "references", "categories", "Z"]);
    assert_eq!(absent["target"]["displayNameStatus"], "not-found");
    assert_eq!(absent["references"], json!([]));
    assert_eq!(absent["scope"]["complete"], false);
}

#[test]
fn merge_plan_deduplicates_references_and_scopes_exclusions_without_writes() {
    let mut store = offline();
    let plan = |exclude: &str| {
        store.run(&[
            "content",
            "merge-plan",
            "categories",
            "--from",
            "A",
            "--to",
            "B",
            "--snapshot",
            "saved.json",
            "--exclude",
            exclude,
            "--only-changed",
        ])
    };
    let all = plan("p1");
    assert_eq!(all["summary"]["remainingSourceContents"], 2);
    assert_eq!(all["filter"]["returnedContents"], 1);
    assert_eq!(all["contents"][0]["contentId"], "p2");
    let scoped = plan("posts:p1");
    assert_eq!(scoped["summary"]["remainingSourceContents"], 1);
    assert_eq!(scoped["filter"]["returnedContents"], 2);
    assert_eq!(
        find(&scoped["contents"], "contentId", "p1")["endpoint"],
        "pages"
    );
    assert_eq!(
        fs::read(store.path("saved.json")).unwrap(),
        include_bytes!("fixtures/analysis/saved.json")
    );

    store.offline = false;
    let result = store.run(&[
        "content",
        "merge-plan",
        "categories",
        "--from",
        "A",
        "--to",
        "B",
        "--only-changed",
    ]);
    assert_eq!(result["summary"]["changedContents"], 3);
    assert_eq!(result["summary"]["duplicatesRemoved"], 3);
    assert_eq!(result["scope"]["complete"], false);
    let row = result["contents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["endpoint"] == "posts" && row["contentId"] == "p1")
        .unwrap();
    let fields = &row["fields"];
    assert_eq!(
        find(fields, "fieldPath", "categories")["after"],
        json!(["B", "C"])
    );
    let nested = find(fields, "fieldPath", "seo.related");
    assert_eq!(nested["before"], json!(["A", "B", "A"]));
    assert_eq!(nested["after"], json!(["B"]));
    assert_eq!(nested["duplicatesRemoved"], 2);
}

#[test]
fn graph_does_not_mistake_unscanned_endpoints_for_empty_ones() {
    let store = offline();
    let graph = store.run(&["content", "graph", "--snapshot", "saved.json"]);
    assert_eq!(graph["summary"]["nodes"], 8);
    assert_eq!(graph["summary"]["edges"], 13);
    assert_eq!(graph["summary"]["missingTargets"], 1);
    assert_eq!(graph["summary"]["unscannedTargets"], 1);
    let endpoints = &graph["endpointSummary"];
    assert_eq!(
        find(endpoints, "endpoint", "news").get("nodes"),
        Some(&Value::Null)
    );
    assert_eq!(find(endpoints, "endpoint", "empty")["nodes"], 0);
    assert_eq!(
        find(endpoints, "endpoint", "categories")["incomingEdges"],
        12
    );
    let subset = store.run(&[
        "content",
        "graph",
        "--snapshot",
        "saved.json",
        "--endpoints",
        "posts",
    ]);
    assert_eq!(subset["scope"]["complete"], true);
    assert_eq!(subset["summary"]["nodes"], 3);
    assert_eq!(subset["summary"]["missingTargets"], 0);
    assert_eq!(subset["summary"]["unscannedTargets"], 5);
}

#[test]
fn doctor_limits_examples_without_losing_findings_or_double_counting_rules() {
    let store = setup();
    fs::write(
        store.path("rules.json"),
        include_bytes!("fixtures/analysis/rules.json"),
    )
    .unwrap();
    let run = |limit: &str| {
        store.run(&[
            "content",
            "doctor",
            "--rules",
            "rules.json",
            "--max-examples",
            limit,
        ])
    };
    let report = run("1");
    assert_eq!(report["rulesApplied"], true);
    assert_eq!(report["summary"]["errors"], 3);
    assert_eq!(report["summary"]["warnings"], 5);
    assert!(report["warnings"].to_string().contains("news"));
    let posts = find(&report["endpoints"], "endpoint", "posts");
    for (check, count) in [
        ("required-empty", 2),
        ("relation-broken", 1),
        ("select-invalid", 1),
        ("unique-duplicate", 1),
        ("rule-required-empty", 2),
        ("stale", 1),
    ] {
        let finding = find(&posts["findings"], "check", check);
        assert_eq!(finding["count"], count);
        assert_eq!(finding["examples"].as_array().unwrap().len(), 1);
    }
    let no_examples = run("0");
    assert_eq!(no_examples["summary"], report["summary"]);
    for endpoint in no_examples["endpoints"].as_array().unwrap() {
        for finding in endpoint["findings"].as_array().unwrap() {
            assert_eq!(finding["examples"], json!([]));
        }
    }
}

#[test]
fn numeric_fields_round_trip_without_losing_integer_precision_or_diffing_object_order() {
    let first = json!({"n":9_007_199_254_740_993_u64,"nested":{"x":1,"y":2},"small":1e-7});
    let second = json!({"n":9_007_199_254_740_992_u64,"nested":{"y":2,"x":1},"small":1e-7});
    let mut store = Store::new(
        &json!({
            "endpoints":{"notes":{"a":first,"b":second}},
            "schemas":{"notes":{"apiFields":[{"fieldId":"n","kind":"number","isUnique":true}]}},
            "drafts":{"notes":{"a":{"draft":second}}}
        })
        .to_string(),
    );
    let diff = store.run(&["content", "diff", "notes", "a", "--draft-key", "draft"]);
    assert_eq!(diff["changed"].as_array().unwrap().len(), 1);
    assert_eq!(diff["changed"][0]["field"], "n");
    assert_eq!(diff["changed"][0]["before"], first["n"]);
    assert_eq!(diff["changed"][0]["after"], second["n"]);
    let doctor = store.run(&["content", "doctor", "notes"]);
    assert_eq!(doctor["summary"]["errors"], 0);
    store.run(&["content", "snapshot", "--full", "--out", "full.json"]);
    let mut saved = store.json("full.json");
    let a = &mut saved["contents"][0]["records"][0];
    assert_eq!(a["n"], first["n"]);
    assert_eq!(a["small"], first["small"]);
    a["nested"] = second["nested"].clone();
    fs::write(store.path("reordered.json"), saved.to_string()).unwrap();
    store.offline = true;
    let result = store.run(&[
        "content",
        "snapshot",
        "diff",
        "full.json",
        "reordered.json",
        "--exit-code",
    ]);
    assert_eq!(result["hasDiff"], false);
}

#[test]
fn invalid_arguments_and_missing_scope_stop_analysis() {
    let store = offline();
    for args in [
        &["content", "snapshot"][..],
        &["content", "doctor", "posts", "--endpoints", "posts"],
        &[
            "content",
            "references",
            "categories",
            "A",
            "--snapshot",
            "saved.json",
            "--endpoints",
            "missing",
        ],
        &[
            "content",
            "merge-plan",
            "categories",
            "--from",
            "A",
            "--to",
            "A",
            "--snapshot",
            "saved.json",
        ],
    ] {
        store.invalid(args);
    }
    let mut future = store.json("saved.json");
    future["version"] = json!("content-snapshot/future");
    fs::write(store.path("future.json"), future.to_string()).unwrap();
    let error = store.invalid(&[
        "content",
        "merge-plan",
        "categories",
        "--from",
        "A",
        "--to",
        "B",
        "--snapshot",
        "future.json",
    ]);
    assert!(error["message"].as_str().unwrap().contains("version"));
}
