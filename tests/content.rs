//! Exercise workflows against a disposable store and inspect both streams and state.
mod common;

use serde_json::{Value, json};
use std::fs;

struct Fixture(tempfile::TempDir);
impl Fixture {
    fn new() -> Self {
        let this = Self(tempfile::tempdir().unwrap());
        this.write(
            "store.json",
            json!({
                "endpoints":{"notes":{"a":{"title":"one"},"b":{"title":"two"}}},
                "schemas":{"notes":{"apiFields":[{"fieldId":"title","kind":"text","required":true},
                {"fieldId":"state","kind":"select","selectItems":["a","b"]}]}}
            }),
        );
        this
    }
    fn write(&self, name: &str, value: Value) {
        fs::write(self.0.path().join(name), value.to_string()).unwrap();
    }
    fn read(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.0.path().join(name)).unwrap()).unwrap()
    }
    fn run(&self, args: &[&str], code: i32) -> Value {
        let output = common::isolated(env!("CARGO_BIN_EXE_microcms"), self.0.path())
            .env("MICROCMS_CONTENT_MOCK_FILE", "store.json")
            .env("MICROCMS_SERVICE_DOMAIN", "mock")
            .env("MICROCMS_API_KEY", "synthetic-only")
            .arg("content")
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        let (body, empty) = if code == 0 {
            (&output.stdout, &output.stderr)
        } else {
            (&output.stderr, &output.stdout)
        };
        assert!(empty.is_empty());
        let mut envelope: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(envelope["ok"], code == 0);
        assert!(!envelope.to_string().contains("synthetic-only"));
        envelope[if code == 0 { "data" } else { "error" }].take()
    }
    fn preview(&self, args: &[&str]) {
        let original = self.read("store.json");
        let preview = self.run(args, 0);
        assert_eq!(preview["dryRun"], true);
        assert_eq!(preview["requiresExecute"], true);
        assert_eq!(self.read("store.json"), original);
        let mut explicit = args.to_vec();
        explicit.push("--dry-run");
        assert_eq!(self.run(&explicit, 0), preview);
        assert_eq!(self.read("store.json"), original);
    }
}

#[test]
fn paginated_reads_and_exports_preserve_ids_and_numbers() {
    let s = Fixture::new();
    let mut data = s.read("store.json");
    data["endpoints"]["notes"]["b"]["count"] = json!(9007199254740993u64);
    s.write("store.json", data);
    let page = s.run(
        &["list", "notes", "--all", "--limit", "1", "--offset", "1"],
        0,
    );
    assert_eq!(page["contents"][0]["id"], "b");
    assert_eq!(page["contents"].as_array().unwrap().len(), 1);
    s.run(&["export", "--all", "--out", "backup"], 0);
    let saved = s.read("backup/notes.json");
    assert_eq!(saved["totalCount"], 2);
    assert_eq!(saved["contents"][1]["count"], 9007199254740993u64);
    s.run(
        &["export", "notes", "--out", "notes.csv", "--format", "csv"],
        0,
    );
    let csv = fs::read_to_string(s.0.path().join("notes.csv")).unwrap();
    assert!(csv.contains("9007199254740993"));
}

#[test]
fn draft_diffs_preserve_precision_and_never_return_the_draft_key() {
    let s = Fixture::new();
    let mut data = s.read("store.json");
    data["endpoints"]["notes"]["a"]["n"] = json!(9007199254740992u64);
    data["drafts"] =
        json!({"notes":{"a":{"fixture-draft":{"title":"one","n":9007199254740993u64}}}});
    s.write("store.json", data);
    let diff = s.run(&["diff", "notes", "a", "--draft-key", "fixture-draft"], 0);
    assert!(!diff.to_string().contains("fixture-draft"));
    assert_eq!(diff["changed"][0]["field"], "n");
    assert_eq!(diff["changed"][0]["after"], 9007199254740993u64);
}

#[test]
fn updates_validate_only_supplied_fields_and_apply_the_previewed_normalization() {
    let s = Fixture::new();
    let mut cmd = vec!["update", "notes", "a", "--file", "item.json"];
    s.write("item.json", json!({"state":"a"}));
    s.preview(&cmd);
    cmd.push("--execute");
    s.run(&cmd, 0);
    let applied = s.read("store.json");
    assert_eq!(
        applied["endpoints"]["notes"]["a"],
        json!({"title":"one","state":["a"]})
    );
    s.write("item.json", json!({"state":["a","b"]}));
    assert_eq!(s.run(&cmd, 2)["outcome"], "not-started");
    assert_eq!(s.read("store.json"), applied);
}

#[test]
fn import_rejects_invalid_ids_before_applying_any_records() {
    let s = Fixture::new();
    let store = s.read("store.json");
    for id in [json!(null), json!(12), json!(" "), json!("..")] {
        s.write(
            "items.json",
            json!([{"title":"first"},{"id":id,"title":"second"}]),
        );
        for mode in ["--dry-run", "--execute"] {
            let err = s.run(
                &["import", "notes", "--file", "items.json", "--upsert", mode],
                2,
            );
            assert_eq!(err["outcome"], "not-started");
            assert!(err["message"].as_str().unwrap().contains("#2"));
            assert_eq!(s.read("store.json"), store);
        }
    }
}

#[test]
fn upsert_updates_existing_records_and_only_creates_when_missing() {
    let s = Fixture::new();
    s.write(
        "items.json",
        json!({"contents":[{"id":"a","title":"updated"},{"id":"absent","title":"new"}]}),
    );
    let mut cmd = vec!["import", "notes", "--file", "items.json", "--upsert"];
    s.preview(&cmd);
    assert_eq!(s.run(&cmd, 0)["checked"][1]["action"], "update-or-create");
    cmd.push("--execute");
    let result = s.run(&cmd, 0);
    assert_eq!(result["created"], 1);
    assert_eq!(result["updated"], 1);
    assert_eq!(
        s.read("store.json")["endpoints"]["notes"]["a"]["title"],
        "updated"
    );
}

#[test]
fn import_reports_the_completed_prefix_when_a_response_is_lost() {
    let s = Fixture::new();
    let mut store = s.read("store.json");
    store["failures"] =
        json!([{"operation":"create","skip":1,"status":503,"details":{"private":"hidden"}}]);
    s.write("store.json", store);
    s.write(
        "items.json",
        json!([{"title":"first"},{"title":"second"},{"title":"third"}]),
    );
    let mut cmd = vec!["import", "notes", "--file", "items.json"];
    s.preview(&cmd);
    cmd.push("--execute");
    let error = s.run(&cmd, 5);
    assert_eq!(error["outcome"], "partial");
    assert_eq!(error["safeToRepeat"], false);
    assert_eq!(error["details"]["importProgress"]["completed"], 1);
    assert!(!error.to_string().contains("hidden"));
    assert_eq!(s.read("store.json")["nextId"], 2);
}

#[test]
fn invalid_later_operations_block_the_entire_batch() {
    let s = Fixture::new();
    let before = s.read("store.json");
    for invalid in [
        json!({"action":"delete","endpoint":"notes","id":"a","extra":true}),
        json!({"action":"create","endpoint":"notes","payload":{"title":true}}),
        json!({"action":"create","endpoint":"notes","payload":{"title":"ok","unknown":"field"}}),
    ] {
        s.write(
            "batch.json",
            json!({"operations":[{"action":"delete","endpoint":"notes","id":"b"},invalid]}),
        );
        for mode in ["--dry-run", "--execute"] {
            let err = s.run(
                &["bulk", "--file", "batch.json", "--strict-warnings", mode],
                2,
            );
            assert_eq!(err["outcome"], "not-started");
            assert_eq!(s.read("store.json"), before);
        }
    }
}

#[test]
fn partial_bulk_results_distinguish_skips_from_continued_execution() {
    for resume in [false, true] {
        let s = Fixture::new();
        s.write(
            "batch.json",
            json!({"operations":[
                {"action":"create","endpoint":"notes","payload":{"title":"first"}},
                {"action":"delete","endpoint":"notes","id":"absent"},
                {"action":"status","endpoint":"notes","id":"a","status":"DRAFT"}
            ]}),
        );
        let mut cmd = vec!["bulk", "--file", "batch.json", "--validate-payload"];
        if resume {
            cmd.push("--continue-on-error");
        }
        s.preview(&cmd);
        cmd.push("--execute");
        let err = s.run(&cmd, 1);
        assert_eq!(err["code"], "BULK_FAILED");
        assert_eq!(err["outcome"], "partial");
        assert_eq!(err["safeToRepeat"], false);
        assert_eq!(err["details"]["failed"], 1);
        assert_eq!(err["details"]["skipped"], u64::from(!resume));
        assert_eq!(err["details"]["results"][1]["error"]["code"], "NOT_FOUND");
        assert_eq!(
            s.read("store.json")["endpoints"]["notes"]["a"]["_status"] == "DRAFT",
            resume
        );
    }
}

#[test]
fn non_string_elements_in_multiple_selects_are_rejected_before_import() {
    let s = Fixture::new();
    let mut store = s.read("store.json");
    store["schemas"]["notes"]["apiFields"][1]["multipleSelect"] = json!(true);
    s.write("store.json", store.clone());
    s.write("items.json", json!([{"title":"note","state":["a",42]}]));
    let error = s.run(
        &[
            "import",
            "notes",
            "--file",
            "items.json",
            "--dry-run",
            "--strict-warnings",
        ],
        2,
    );
    assert_eq!(
        error["details"]["items"][0]["issues"][0]["code"],
        "FIELD_TYPE_MISMATCH"
    );
    assert_eq!(s.read("store.json"), store);
}
