//! Expectations from e731cb0's dist/cli.js with the synthetic store in
//! tests/fixtures/analysis. Only a live scan's UTC clock is variable.
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Output;

mod common;

fn setup() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in ["store.json", "rules.json", "saved.json"] {
        fs::copy(
            Path::new("tests/fixtures/analysis").join(name),
            dir.path().join(name),
        )
        .unwrap();
    }
    dir
}

fn run(home: &Path, args: &[&str]) -> Output {
    common::isolated(env!("CARGO_BIN_EXE_microcms"), home)
        .env("MICROCMS_CONTENT_MOCK_FILE", home.join("store.json"))
        .env("MICROCMS_SERVICE_DOMAIN", "mock")
        .env("MICROCMS_API_KEY", "dummy-key")
        .arg("content")
        .args(args)
        .arg("--json")
        .output()
        .unwrap()
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["ok"], true);
    result
}

fn clock(value: &Value) {
    let stamp = value.as_str().unwrap();
    assert!(stamp.ends_with('Z') && stamp.len() == 24);
    stamp.parse::<jiff::Timestamp>().unwrap();
}

#[test]
fn compare_analysis_with_typescript_contracts() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/analysis/cases.json")).unwrap();
    for case in cases {
        let dir = setup();
        let args: Vec<_> = case["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect();
        let mut body = success(run(dir.path(), &args));
        if !args.contains(&"--snapshot") {
            clock(&body["data"]["checkedAt"]);
            body["data"]["checkedAt"] = Value::from("$NOW");
        }
        assert_eq!(body, case["expected"], "{args:?}");
        assert_eq!(
            fs::read(dir.path().join("store.json")).unwrap(),
            include_bytes!("fixtures/analysis/store.json")
        );
    }
}

#[test]
fn snapshot_roundtrip_including_existing_file_mode() {
    let dir = setup();
    let path = dir.path().join("snapshot.json");
    fs::write(&path, "old").unwrap();
    let response = success(run(dir.path(), &["snapshot", "--out", "snapshot.json"]));
    let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    clock(&doc["pulledAt"]);
    assert_eq!(response["data"]["pulledAt"], doc["pulledAt"]);
    assert_eq!(response["data"]["scope"]["complete"], false);
    assert_eq!(response["data"]["summary"]["records"], 8);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/analysis/saved.json")).unwrap();
    doc["pulledAt"] = expected["pulledAt"].clone();
    assert_eq!(doc, expected);
    let same = success(run(
        dir.path(),
        &[
            "snapshot",
            "diff",
            "saved.json",
            "snapshot.json",
            "--exit-code",
        ],
    ));
    assert_eq!(same["data"]["hasDiff"], false);
    success(run(
        dir.path(),
        &[
            "snapshot",
            "--full",
            "--endpoints",
            "posts",
            "--out",
            "snapshot.json",
        ],
    ));
    assert!(fs::read_to_string(path).unwrap().contains("expanded body"));
}

#[test]
fn numeric_values_match_legacy_diffs_doctor_and_snapshot_bytes() {
    let dir = setup();
    let home = dir.path();
    let first = json!({"n":1.0,"nested":[0.0,{"value":2.0}],"meta":{"a":2,"2":1},"money":1e-7});
    let second = json!({"n":1,"nested":[0,{"value":2}],"meta":{"2":1,"a":2},"money":1e-7});
    let store = json!({
        "endpoints":{"notes":{"a": first, "b": second}},
        "schemas":{"notes":{"apiFields":[{"fieldId":"n","kind":"number","isUnique":true}]}},
        "drafts":{"notes":{"a":{"draft":second}}}
    });
    fs::write(home.join("store.json"), store.to_string()).unwrap();
    let diff = success(run(home, &["diff", "notes", "a", "--draft-key", "draft"]));
    assert_eq!(diff["data"]["changed"], json!([]));
    let doctor = success(run(home, &["doctor", "notes"]));
    let finding = &doctor["data"]["endpoints"][0]["findings"][0];
    assert_eq!(finding["check"], "unique-duplicate");
    assert_eq!(
        finding["examples"][0]["detail"],
        "duplicates a (schema isUnique): 1"
    );

    success(run(home, &["snapshot", "--full", "--out", "full.json"]));
    let raw = fs::read_to_string(home.join("full.json")).unwrap();
    assert!(raw.ends_with('}'));
    assert!(raw.contains("\"n\": 1,"));
    assert!(raw.contains("\"money\": 1e-7"));
    assert!(raw.find("\"2\": 1").unwrap() < raw.find("\"a\": 2").unwrap());
    let mut other: Value = serde_json::from_str(&raw).unwrap();
    other["contents"][0]["records"][0]["nested"] = first["nested"].clone();
    fs::write(home.join("other.json"), other.to_string()).unwrap();
    let args = ["snapshot", "diff", "full.json", "other.json", "--exit-code"];
    let result = success(run(home, &args));
    assert_eq!(result["data"]["hasDiff"], false);
    other["contents"][0]["records"][0]["nested"][1]["value"] = json!("2");
    fs::write(home.join("other.json"), other.to_string()).unwrap();
    let out = run(home, &args);
    assert_eq!(out.status.code(), Some(1));
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(
        result["data"]["changedContents"][0]["changedFields"],
        json!(["nested"])
    );
}

#[test]
fn failed_and_missing_scopes_never_invent_contents() {
    let dir = setup();
    for (args, reason) in [
        (
            vec![
                "references",
                "categories",
                "A",
                "--snapshot",
                "saved.json",
                "--endpoints",
                "missing",
            ],
            "not in snapshot",
        ),
        (vec!["snapshot"], "Missing --out"),
        (
            vec!["merge-plan", "categories", "--from", "A", "--to", "A"],
            "must be different",
        ),
        (
            vec!["doctor", "posts", "--endpoints", "posts"],
            "Do not pass",
        ),
    ] {
        let out = run(dir.path(), &args);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let result: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(result["ok"], false);
        assert!(
            result["error"]["message"]
                .as_str()
                .unwrap()
                .contains(reason),
            "{result}"
        );
    }
}
