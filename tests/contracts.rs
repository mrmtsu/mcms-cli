//! Classification tables that scripts and agents rely on, checked against the
//! compiled CLI. The expected values live in `tests/fixtures/contracts/`.
mod common;

use serde_json::{Value, json};
use std::fs;

fn table(name: &str) -> Vec<Value> {
    let path = format!(
        "{}/tests/fixtures/contracts/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// Run one command against a file-backed store that fails the next matching request.
fn fail(operation: &str, status: u64, args: &[&str]) -> (i32, Value) {
    let home = tempfile::tempdir().unwrap();
    let store = json!({
        "endpoints": {"notes": {"a": {"title": "one"}}},
        "failures": [{"operation": operation, "status": status, "details": {"status": status}}]
    });
    fs::write(home.path().join("store.json"), store.to_string()).unwrap();
    let output = common::isolated(env!("CARGO_BIN_EXE_microcms"), home.path())
        .env("MICROCMS_CONTENT_MOCK_FILE", "store.json")
        .env("MICROCMS_SERVICE_DOMAIN", "mock")
        .env("MICROCMS_API_KEY", "synthetic-only")
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
    let envelope: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(envelope["ok"], false);
    (output.status.code().unwrap(), envelope["error"].clone())
}

#[test]
fn recovery_depends_on_the_http_status_and_on_whether_the_request_was_a_read() {
    for row in table("http-recovery.json") {
        let status = row["status"].as_u64().unwrap();
        let (operation, args): (_, &[&str]) = if row["read"] == true {
            ("get", &["content", "get", "notes", "a"])
        } else {
            ("delete", &["content", "delete", "notes", "a", "--execute"])
        };
        let (exit, error) = fail(operation, status, args);
        assert_eq!(exit, row["exitCode"], "{row}");
        assert_eq!(error["code"], row["code"], "{row}");
        assert_eq!(error["retryable"], exit == 5, "{row}");
        assert_eq!(error["outcome"], row["outcome"], "{row}");
        assert_eq!(error["safeToRepeat"], row["safeToRepeat"], "{row}");
        assert_eq!(error["nextAction"]["code"], row["nextAction"], "{row}");
        // Only an unclassified API error discloses the response without --verbose.
        assert_eq!(
            error.get("details").is_some(),
            row["code"] == "API_ERROR",
            "{row}"
        );
        let mut verbose = args.to_vec();
        verbose.push("--verbose");
        let (_, error) = fail(operation, status, &verbose);
        assert_eq!(error["details"]["status"], status, "{row}");
    }
}

#[test]
fn every_remote_change_declares_its_risk() {
    let policies: Value = serde_json::from_slice(
        &fs::read(format!(
            "{}/tests/fixtures/contracts/write-policies.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap();
    let policies = policies.as_object().unwrap();
    let home = tempfile::tempdir().unwrap();
    let output = common::isolated(env!("CARGO_BIN_EXE_microcms"), home.path())
        .args(["spec", "--json"])
        .output()
        .unwrap();
    let spec: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut declared = vec![];
    for command in spec["data"]["commands"].as_array().unwrap() {
        let operation = command["path"].as_str().unwrap().replace(' ', ".");
        let Some(policy) = policies.get(&operation) else {
            assert_eq!(command["requiresExecute"], false, "{operation}");
            assert!(command.get("riskLevel").is_none(), "{operation}");
            continue;
        };
        assert_eq!(command["requiresExecute"], true, "{operation}");
        assert_eq!(command["readOnly"], false, "{operation}");
        assert_eq!(command["riskLevel"], policy["riskLevel"], "{operation}");
        assert_eq!(
            command["requiresConfirmation"], policy["requiresConfirmation"],
            "{operation}"
        );
        assert_eq!(
            command["confirmationReason"],
            policy.get("reason").cloned().unwrap_or(Value::Null),
            "{operation}"
        );
        declared.push(operation);
    }
    assert_eq!(declared.len(), policies.len(), "{declared:?}");
}
