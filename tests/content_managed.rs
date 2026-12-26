//! Real CLI processes, synthetic credentials, isolated file-backed transport.
//! fixtures/content-managed.json contains the byte strings from the legacy
//! "content pull notes --out managed --all --json" output files.
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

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
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_microcms"));
        cmd.env_clear()
            .current_dir(self.dir())
            .env("HOME", self.dir())
            .env("USERPROFILE", self.dir())
            .env("MICROCMS_CLI_CONFIG_HOME", self.dir())
            .env("MICROCMS_CONTENT_MOCK_FILE", self.dir().join("store.json"))
            .env("MICROCMS_SERVICE_DOMAIN", "mock")
            .env("MICROCMS_API_KEY", "test-only-fake")
            .arg("content")
            .args(args)
            .arg("--json");
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(exit), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let v: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(v["ok"], true);
        assert!(!v.to_string().contains("test-only-fake"));
        v["data"].clone()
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
            assert!(chrono::DateTime::parse_from_rfc3339(&pulled_at).is_ok());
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
