//! Real CLI processes, synthetic credentials, isolated file-backed transport.
//! fixtures/content-managed.json contains the byte strings from the legacy
//! "content pull notes --out managed --all --json" output files.
use serde_json::{Value, json};
use std::{fs, path::Path};

mod common;

struct Sandbox(tempfile::TempDir);

impl Sandbox {
    fn legacy() -> Self {
        let fixture: Value =
            serde_json::from_str(include_str!("fixtures/content-managed.json")).unwrap();
        let this = Self(tempfile::tempdir().unwrap());
        this.save("store.json", &fixture["store"]);
        for (file, data) in fixture["files"].as_object().unwrap() {
            let path = this.dir().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data.as_str().unwrap()).unwrap();
        }
        this
    }
    fn dir(&self) -> &Path {
        self.0.path()
    }
    fn save(&self, file: &str, data: &Value) {
        fs::write(self.dir().join(file), data.to_string()).unwrap()
    }
    fn read(&self, file: &str) -> Value {
        serde_json::from_slice(&fs::read(self.dir().join(file)).unwrap()).unwrap()
    }
    fn run(&self, args: &[&str], exit: i32) -> Value {
        let output = self.invoke(args);
        assert_eq!(output.status.code(), Some(exit), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let v: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(v["ok"], true);
        assert!(!v.to_string().contains("test-only-fake"));
        v["data"].clone()
    }
    fn invoke(&self, args: &[&str]) -> std::process::Output {
        common::isolated(env!("CARGO_BIN_EXE_microcms"), self.dir())
            .env("MICROCMS_CONTENT_MOCK_FILE", self.dir().join("store.json"))
            .env("MICROCMS_SERVICE_DOMAIN", "mock")
            .env("MICROCMS_API_KEY", "test-only-fake")
            .arg("content")
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    }
    fn assert_rejected(&self, args: &[&str], message: &str) {
        let store = self.read("store.json");
        let output = self.invoke(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty());
        let v: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["code"], "INVALID_INPUT");
        assert!(v["error"]["message"].as_str().unwrap().contains(message));
        assert_eq!(self.read("store.json"), store);
    }
    fn preview(&self, id: &str) {
        let before = self.read("store.json");
        let data = self.run(&["push", "notes", "--dir", "managed", "--id", id], 0);
        assert_eq!(data["execute"], false);
        assert_eq!(data["totalRecords"], 1);
        assert_eq!(self.read("store.json"), before);
    }
}

#[test]
fn invalid_manifest_cannot_turn_an_update_into_a_create() {
    let s = Sandbox::legacy();
    let path = "managed/notes/_manifest.json";
    let original = s.read(path);
    for (key, value) in [
        ("/records", json!({})),
        ("/records/0/id", Value::Null),
        ("/records/0/id", json!("b")),
        ("/records/0/file", json!("records/b.json")),
        ("/endpoint", json!("posts")),
        ("/formatVersion", json!("managed-json/v2")),
        ("/totalCount", json!(0)),
    ] {
        let mut broken = original.clone();
        *broken.pointer_mut(key).unwrap() = value;
        s.save(path, &broken);
        s.assert_rejected(&["push", "notes", "--dir", "managed"], "manifest");
        assert_eq!(s.read(path), broken);
    }
    s.save("managed/schema/notes.json", &json!({"keep":"untouched"}));
    s.assert_rejected(&["pull", "notes", "--out", "managed"], "manifest");
    assert_eq!(s.read("managed/schema/notes.json")["keep"], "untouched");
}

#[test]
fn empty_explicit_filters_cannot_expand_a_push_to_every_record() {
    let s = Sandbox::legacy();
    s.save(
        "managed/notes/records/a.json",
        &json!({"title":"local edit"}),
    );
    s.assert_rejected(&["push", "", "--dir", "managed"], "Endpoint");
    s.assert_rejected(&["push", "notes", "--dir", ""], "--dir");
    for (option, value) in [
        ("--id", ""),
        ("--ids", ""),
        ("--ids", " , "),
        ("--endpoints", ""),
        ("--endpoints", " , "),
    ] {
        s.assert_rejected(&["push", "--dir", "managed", option, value], option);
        s.assert_rejected(
            &[
                "push",
                "--dir",
                "managed",
                option,
                value,
                "--execute",
                "--force",
            ],
            option,
        );
    }
}

#[test]
fn full_pull_cannot_turn_a_missing_remote_record_into_a_local_create() {
    let s = Sandbox::legacy();
    let mut store = s.read("store.json");
    store["endpoints"]["notes"]
        .as_object_mut()
        .unwrap()
        .shift_remove("a");
    s.save("store.json", &store);
    s.save("managed/schema/notes.json", &json!({"keep":"local schema"}));
    s.save(
        "managed/notes/records/b.json",
        &json!({"title":"local edit"}),
    );
    let files = [
        "managed/schema/notes.json",
        "managed/notes/_manifest.json",
        "managed/notes/records/a.json",
        "managed/notes/records/b.json",
    ];
    let snapshot = || files.map(|path| fs::read(s.dir().join(path)).unwrap());
    let before = snapshot();
    s.assert_rejected(&["pull", "notes", "--out", "managed"], "notes/a");
    assert_eq!(snapshot(), before);
    let preview = s.run(&["push", "notes", "--dir", "managed", "--only-changed"], 0);
    assert_eq!(preview["endpoints"][0]["counts"]["create"], 0);
    assert_eq!(preview["endpoints"][0]["counts"]["update"], 1);
}

#[cfg(unix)]
#[test]
fn symlinked_record_cannot_hide_a_delete_conflict() {
    let s = Sandbox::legacy();
    let record = s.dir().join("managed/notes/records/a.json");
    let original = s.dir().join("original.json");
    fs::rename(&record, &original).unwrap();
    std::os::unix::fs::symlink(original, record).unwrap();
    fs::create_dir_all(s.dir().join("managed/notes/deletions")).unwrap();
    s.save("managed/notes/deletions/a.json", &json!({}));
    s.assert_rejected(&["push", "notes", "--dir", "managed"], "symbolic link");
}

#[test]
fn accepts_legacy_files_and_emits_identical_bytes() {
    let s = Sandbox::legacy();
    let data = s.run(
        &["verify", "notes", "--dir", "managed", "--only-changed"],
        0,
    );
    assert_eq!(data["totalRecords"], 0);
    let data = s.run(&["pull", "notes", "--all", "--out", "new"], 0);
    assert_eq!(data["endpoints"][0]["count"], 2);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/content-managed.json")).unwrap();
    for (path, legacy) in fixture["files"].as_object().unwrap() {
        let new = path.replacen("managed/", "new/", 1);
        let mut text = fs::read_to_string(s.dir().join(&new)).unwrap();
        if path.ends_with("_manifest.json") {
            let pulled_at = s.read(&new)["pulledAt"].as_str().unwrap().to_owned();
            assert!(pulled_at.parse::<jiff::Timestamp>().is_ok());
            assert_eq!(pulled_at.len(), 24);
            text = text.replace(&pulled_at, s.read(path)["pulledAt"].as_str().unwrap());
        }
        assert_eq!(text, legacy.as_str().unwrap(), "{path}");
    }
    // A partial pull must leave manifest entries for all unselected records.
    s.run(&["pull", "notes", "--id", "b", "--out", "managed"], 0);
    assert_eq!(s.read("managed/notes/_manifest.json")["totalCount"], 2);
}

#[test]
fn force_cannot_bypass_validation_or_write_a_valid_prefix() {
    let s = Sandbox::legacy();
    s.save(
        "managed/notes/records/a.json",
        &json!({"title":"must not land"}),
    );
    s.save("managed/notes/records/b.json", &json!({}));
    let store = s.read("store.json");
    let data = s.run(&["push", "--dir", "managed"], 2);
    assert_eq!(data["hasFailures"], true);
    assert_eq!(s.read("store.json"), store);
    let blocked = s.run(&["push", "--dir", "managed", "--execute", "--force"], 2);
    assert_eq!(blocked["blocked"], true);
    assert_eq!(blocked["execution"]["attempted"], 0);
    assert_eq!(s.read("store.json"), store);
}

#[test]
fn readback_failure_after_update_is_partial_and_retains_the_remote_id() {
    let s = Sandbox::legacy();
    s.save("managed/notes/records/a.json", &json!({"title":"landed"}));
    s.preview("a");
    let mut store = s.read("store.json");
    store["failures"] = json!([{"operation":"get","endpoint":"notes","contentId":"a","skip":1,"status":500,"details":{"private":"hidden"}}]);
    s.save("store.json", &store);
    let manifest = s.read("managed/notes/_manifest.json");
    let data = s.run(
        &[
            "push",
            "notes",
            "--dir",
            "managed",
            "--id",
            "a",
            "--execute",
        ],
        5,
    );
    let execution = &data["execution"];
    assert_eq!(execution["recovery"]["outcome"], "partial");
    assert_eq!(execution["recovery"]["safeToRepeat"], false);
    assert_eq!(
        execution["results"][0]["error"]["details"],
        json!({"landedOperation":{"action":"update","endpoint":"notes","id":"a"}})
    );
    assert_eq!(
        s.read("store.json")["endpoints"]["notes"]["a"]["title"],
        "landed"
    );
    assert_eq!(s.read("managed/notes/_manifest.json"), manifest);
}

#[test]
fn local_writeback_failure_after_create_preserves_both_files() {
    let s = Sandbox::legacy();
    s.save("managed/notes/records/draft.json", &json!({"title":"new"}));
    s.save(
        "managed/notes/records/mock-created-11.json",
        &json!({"title":"unrelated"}),
    );
    s.preview("draft");
    let data = s.run(
        &[
            "push",
            "notes",
            "--dir",
            "managed",
            "--id",
            "draft",
            "--execute",
        ],
        2,
    );
    let error = &data["execution"]["results"][0]["error"];
    assert_eq!(error["outcome"], "partial");
    assert_eq!(error["safeToRepeat"], false);
    assert_eq!(error["details"]["landedOperation"]["id"], "mock-created-11");
    assert_eq!(
        s.read("managed/notes/records/mock-created-11.json")["title"],
        "unrelated"
    );
    assert_eq!(s.read("managed/notes/records/draft.json")["title"], "new");
    let store = s.read("store.json");
    assert_eq!(store["nextId"], 12);
    assert_eq!(
        store["endpoints"]["notes"]["mock-created-11"]["title"],
        "new"
    );
}
