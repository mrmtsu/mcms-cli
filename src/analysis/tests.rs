use super::*;
use crate::Exit;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../tests/fixtures/analysis/saved.json")).unwrap()
}

fn compare(before: &Value, after: &Value) -> Result<Value> {
    let dir = tempfile::tempdir().unwrap();
    let [before, after] =
        [("before.json", before), ("after.json", after)].map(|(name, snapshot)| {
            let path = dir.path().join(name);
            std::fs::write(&path, snapshot.to_string()).unwrap();
            path.to_string_lossy().into_owned()
        });
    let out = snapshot_diff(&SnapshotDiff {
        before,
        after,
        exit_code: true,
    })?;
    assert_eq!(out.exit == Exit::Failure, out.data["hasDiff"] == true);
    Ok(out.data)
}

#[test]
fn duplicate_record_ids_must_not_hide_a_change() {
    let mut before = fixture();
    before["scope"]["full"] = json!(true);
    before["contents"][3]["records"][0]["id"] = json!("p2");
    let mut after = before.clone();
    after["contents"][3]["records"][0]["title"] = json!("changed");
    let error = compare(&before, &after).unwrap_err();
    assert_eq!(error.exit(), Exit::InvalidInput);
    assert!(error.message().contains("duplicate record id"));
}

#[test]
fn invalid_scope_is_never_treated_as_empty() {
    let s = fixture();
    for (path, value, reason) in [
        ("", Value::Null, "expected a JSON object"),
        ("/version", json!(false), "missing \"version\""),
        (
            "/version",
            json!("content-snapshot/v3"),
            "Unsupported content snapshot version",
        ),
        ("/pulledAt", json!("not a date"), "ISO 8601"),
        ("/serviceDomain", json!(123), "string or null"),
        ("/scope/endpoints", json!([]), "non-empty array"),
        (
            "/scope/endpoints/0/recordCount",
            json!(99),
            "recordCount is 99 but 4 records are stored",
        ),
        (
            "/scope/endpoints/1/recordCount",
            Value::Null,
            "not listed as unknown",
        ),
        (
            "/scope/endpoints/2/recordCount",
            json!(0),
            "listed as unknown but has a recordCount",
        ),
        (
            "/scope/unknownEndpoints/0/endpoint",
            json!("outside"),
            "not in the scope",
        ),
        ("/contents", json!([]), "schema or contents are missing"),
        (
            "/contents/1/endpoint",
            json!("news"),
            "schema or contents are missing",
        ),
        (
            "/apis/1/endpoint",
            json!("categories"),
            "duplicate endpoint",
        ),
        ("/apis/0/api", Value::Null, "entries must be"),
        ("/contents/1/records", json!([false]), "records: object[]"),
    ] {
        let mut item = s.clone();
        *item.pointer_mut(path).unwrap() = value;
        let error = snapshot::parse(item, "test.json").err().unwrap();
        assert_eq!(error.exit(), Exit::InvalidInput);
        assert!(
            error.message().contains(reason) && error.message().contains("test.json"),
            "{}",
            error.message()
        );
    }
    let mut unknown = s;
    unknown["contents"]
        .as_array_mut()
        .unwrap()
        .push(json!({"endpoint":"news","records":[]}));
    assert!(
        snapshot::parse(unknown, "x")
            .err()
            .unwrap()
            .message()
            .contains("unknown but carries contents")
    );
}

#[test]
fn moves_ignore_list_order_and_respect_block_definitions() {
    let mut a = fixture();
    let blocks = json!([
        {"fieldId":"product","link":{"id":"A"}},
        {"fieldId":"product","link":{"id":"B"}}
    ]);
    a["contents"][3]["records"][0]["blocks"] = blocks;
    let mut b = a.clone();
    b["contents"][3]["records"][0]["categories"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert_eq!(compare(&a, &b).unwrap()["hasDiff"], false);
    b["contents"][3]["records"][0]["blocks"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let diff = compare(&a, &b).unwrap();
    assert_eq!(diff["addedReferences"], json!([]));
    assert_eq!(diff["removedReferences"], json!([]));
    assert_eq!(diff["summary"]["movedReferences"], 2);
    let moved = &diff["movedReferences"][0];
    assert_eq!(moved["toContentId"], "A");
    assert_eq!(moved["fieldPath"], "blocks[].link");
    assert_eq!(moved["beforeFieldPath"], "blocks[0].link");
    assert_eq!(moved["afterFieldPath"], "blocks[1].link");
    assert_eq!(moved["toDisplayName"], "Alpha");
    b["contents"][3]["records"][0]["blocks"][1]["link"]["id"] = json!("C");
    let mixed = compare(&a, &b).unwrap();
    assert_eq!(mixed["summary"]["movedReferences"], 1);
    assert_eq!(mixed["removedReferences"][0]["toContentId"], "A");
    assert_eq!(mixed["addedReferences"][0]["toContentId"], "C");
    for doc in [&mut a, &mut b] {
        doc["apis"][3]["api"]["customFields"][1]["fields"][0]["referencedApiEndpoint"] =
            json!("categories");
        doc["contents"][3]["records"][0]["blocks"][1]["fieldId"] = json!("event");
    }
    b["contents"][3]["records"][0]["blocks"][1]["link"]["id"] = json!("A");
    let diff = compare(&a, &b).unwrap();
    assert_eq!(diff["movedReferences"], json!([]));
    assert_eq!(diff["summary"]["addedReferences"], 2);
    assert_eq!(diff["summary"]["removedReferences"], 2);
}

#[test]
fn missing_duplicate_and_changed_fields() {
    let mut a = fixture();
    let mut b = a.clone();
    b["contents"][0]["records"][0]["name"] = json!("renamed");
    b["contents"][0]["records"][1]["id"] = json!("E");
    let post = &mut b["contents"][3]["records"][0];
    post["categories"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"B"}));
    post["body"] = json!("private edit");
    let diff = compare(&a, &b).unwrap();
    assert_eq!(diff["addedContents"][0]["contentId"], "E");
    assert_eq!(diff["removedContents"][0]["contentId"], "B");
    assert_eq!(diff["renamedContents"][0]["afterDisplayName"], "renamed");
    assert_eq!(
        diff["addedReferences"][0]["toDisplayNameStatus"],
        "not-found"
    );
    assert_eq!(diff["addedReferences"][0]["index"], 3);
    assert_eq!(diff["changedContents"], json!([]));
    a["scope"]["full"] = json!(true);
    assert_eq!(compare(&a, &b).unwrap()["changedContents"], json!([]));
    b["scope"]["full"] = json!(true);
    b["apis"][3]["api"]["apiFields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"fieldId":"self","kind":"relation","referencedApiEndpoint":"posts"}));
    let diff = compare(&a, &b).unwrap();
    assert_eq!(
        diff["changedContents"][1]["changedFields"],
        json!(["body", "categories"])
    );
    assert!(!diff.to_string().contains("private edit"));
    assert_eq!(
        diff["schemaChanges"]["addedRelationFields"],
        json!([
            {"endpoint":"posts","fieldPath":"self","toEndpoint":"posts","multiple":false,"required":false}
        ])
    );
}

#[test]
fn different_services_and_incomplete_scopes() {
    let a = fixture();
    let mut b = a.clone();
    b["serviceDomain"] = json!("other");
    assert!(
        compare(&a, &b)
            .unwrap_err()
            .message()
            .contains("different services")
    );
    b["serviceDomain"] = Value::Null;
    b["pulledAt"] = json!("2024-01-01T00:00:00Z");
    b["scope"]["publishedOnly"] = json!(false);
    b["scope"]["endpoints"].as_array_mut().unwrap().pop();
    b["apis"].as_array_mut().unwrap().pop();
    b["contents"].as_array_mut().unwrap().pop();
    let diff = compare(&a, &b).unwrap();
    assert_eq!(diff["hasDiff"], false);
    assert_eq!(
        diff["notComparedEndpoints"][1],
        json!({"endpoint":"posts","before":"scanned","after":"not in scope"})
    );
    assert_eq!(array(&diff["warnings"]).len(), 5);
    b["scope"]["unknownEndpoints"] = json!([]);
    b["scope"]["endpoints"][2]["recordCount"] = json!(1);
    b["apis"]
        .as_array_mut()
        .unwrap()
        .push(json!({"endpoint":"news","api":{}}));
    b["contents"]
        .as_array_mut()
        .unwrap()
        .push(json!({"endpoint":"news","records":[{"id":"test"}]}));
    assert_eq!(compare(&a, &b).unwrap()["addedContents"], json!([]));
}

#[test]
fn graph_cycles_and_expanded_targets() {
    let mut snapshot = fixture();
    snapshot["apis"][3]["api"]["apiFields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"fieldId":"self","kind":"relation","referencedApiEndpoint":"posts"}));
    let post = &mut snapshot["contents"][3]["records"][0];
    post["self"] = json!("p1");
    post["categories"] = json!([{"id":"unknown","name":" Expanded "},{"id":"missing","body":"ignored"},{"id":"unlabelled"}]);
    let data = snapshot::parse(snapshot, "test.json").unwrap();
    let contents = index::build(&data, &data.endpoints, None, &data.endpoints);
    let scanned: Vec<_> = data
        .endpoints
        .iter()
        .filter(|s| s.as_str() != "news")
        .collect();
    let mut output = json!({});
    graph::append(
        &mut output,
        &contents,
        &data.endpoints,
        &scanned,
        &data.unknown.iter().collect::<Vec<_>>(),
    );
    let edge = |id: &str| {
        array(&output["edges"])
            .iter()
            .find(|edge| edge["toContentId"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(edge("unknown")["toDisplayName"], "Expanded");
    assert_eq!(edge("missing")["toDisplayNameStatus"], "none");
    assert_eq!(edge("unlabelled")["toDisplayNameStatus"], "not-found");
    assert_eq!(edge("p1")["toDisplayName"], "本文あり");
    assert_eq!(output["summary"]["missingTargets"], 4);
    let node = array(&output["nodes"])
        .iter()
        .find(|v| v["contentId"] == "A")
        .unwrap();
    assert!(node["incomingEdges"].as_u64() > node["referencingContents"].as_u64());
}

#[test]
fn exclusions_name_a_record_everywhere_or_in_one_endpoint() {
    let list = |text| references::Exclusion::list(text);
    let items = list("p1,,posts:p2,p1").unwrap();
    assert_eq!(json!(items), json!(["p1", "posts:p2"]));
    assert!(list(" , ").unwrap().is_empty());
    for padded in [" p1", "p1 ", "p1, p2", "posts: p2", "posts:p2 "] {
        assert!(list(padded).is_none(), "{padded:?}");
    }
}

#[test]
fn timestamps_accept_the_same_forms_and_precision() {
    for (text, expected) in [
        ("2026-12-30T01:02:03.456Z", Some(1_798_592_523_456)),
        ("2026-12-30T01:02:03.4569Z", Some(1_798_592_523_456)),
        ("2026-12-30T10:02:03.456+09:00", Some(1_798_592_523_456)),
        ("Wed, 30 Dec 2026 01:02:03 GMT", Some(1_798_592_523_000)),
        // Without an offset, a time is read as UTC.
        ("2026-12-30T01:02:03", Some(1_798_592_523_000)),
        ("2026-12-30", Some(1_798_588_800_000)),
        ("1969-12-31T23:59:59.999Z", Some(-1)),
        ("2026-02-30", None),
        ("yesterday", None),
        ("", None),
    ] {
        assert_eq!(timestamp(text), expected, "{text}");
    }
}
