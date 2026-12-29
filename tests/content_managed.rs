//! Real CLI processes, synthetic credentials, isolated file-backed transport.
use serde_json::{Value, json};
use std::{fs, path::Path};

mod common;

struct Sandbox(tempfile::TempDir);

impl Sandbox {
    fn pulled() -> Self {
        let this = Self::with_store(|_| {});
        this.run(&["pull", "notes", "--out", "managed", "--all"], 0);
        this
    }
    /// A service that has not been pulled yet. `change` edits the fixture.
    fn with_store(change: impl FnOnce(&mut Value)) -> Self {
        let mut fixture: Value =
            serde_json::from_str(include_str!("fixtures/content-managed.json")).unwrap();
        change(&mut fixture);
        let this = Self(tempfile::tempdir().unwrap());
        this.save("store.json", &fixture);
        this
    }
    /// A service with a second list API, `posts`, next to `notes`.
    fn two_apis() -> Self {
        Self::with_store(|store| {
            store["schemas"]["posts"] = json!({"endpoint":"posts","apiType":"list",
                "apiFields":[{"fieldId":"title","kind":"text","required":true}]});
            store["endpoints"]["posts"] = json!({
                "p1":{"title":"first","updatedAt":"2026-03-10T00:00:00.000Z"},
                "p2":{"title":"second","updatedAt":"2026-03-11T00:00:00.000Z"}});
        })
    }
    /// Changes the remote copy of a record, as an edit in the service would.
    fn edit_remote(&self, endpoint: &str, id: &str, title: &str) {
        let mut store = self.read("store.json");
        let record = &mut store["endpoints"][endpoint][id];
        record["title"] = json!(title);
        record["updatedAt"] = json!("2026-12-01T00:00:00.000Z");
        self.save("store.json", &store);
    }
    /// Every file under `dir` with its content, to show that nothing changed.
    fn files(&self, dir: &str) -> Vec<(std::path::PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, found: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found)
                } else {
                    found.push((path.clone(), fs::read(&path).unwrap()))
                }
            }
        }
        let mut found = vec![];
        walk(&self.dir().join(dir), &mut found);
        found.sort();
        found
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
        let data = if exit == 0 {
            assert!(output.stderr.is_empty(), "{output:?}");
            let v: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(v["ok"], true);
            v["data"].clone()
        } else {
            assert!(output.stdout.is_empty());
            let v: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(v["ok"], false);
            v["error"]["details"].clone()
        };
        assert!(!data.to_string().contains("test-only-fake"));
        data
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
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains(&message.to_lowercase()),
            "{args:?}: {v}"
        );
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
    let s = Sandbox::pulled();
    let path = "managed/notes/_manifest.json";
    let original = s.read(path);
    for (key, value) in [
        ("/records", json!({})),
        ("/records/0/id", Value::Null),
        ("/records/0/id", json!("b")),
        ("/records/0/file", json!("records/b.json")),
        ("/endpoint", json!("posts")),
        ("/formatVersion", json!("managed-json/v1")),
        ("/totalCount", json!(0)),
        ("/serviceDomain", json!("another-service")),
        ("/records/0/sha256", json!("broken")),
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
    let s = Sandbox::pulled();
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
    let s = Sandbox::pulled();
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
    let s = Sandbox::pulled();
    let record = s.dir().join("managed/notes/records/a.json");
    let original = s.dir().join("original.json");
    fs::rename(&record, &original).unwrap();
    std::os::unix::fs::symlink(original, record).unwrap();
    fs::create_dir_all(s.dir().join("managed/notes/deletions")).unwrap();
    s.save("managed/notes/deletions/a.json", &json!({}));
    s.assert_rejected(&["push", "notes", "--dir", "managed"], "symbolic link");
}

#[test]
fn pull_preserves_untouched_files_and_has_stable_hashes() {
    let s = Sandbox::pulled();
    let data = s.run(
        &["verify", "notes", "--dir", "managed", "--only-changed"],
        0,
    );
    assert_eq!(data["totalRecords"], 0);
    let data = s.run(&["pull", "notes", "--all", "--out", "new"], 0);
    assert_eq!(data["endpoints"][0]["count"], 2);
    let manifest = s.read("new/notes/_manifest.json");
    assert_eq!(manifest["formatVersion"], "managed-json/v2");
    assert!(
        manifest["pulledAt"]
            .as_str()
            .unwrap()
            .parse::<jiff::Timestamp>()
            .is_ok()
    );
    assert_eq!(
        manifest["records"],
        s.read("managed/notes/_manifest.json")["records"]
    );
    assert_eq!(s.read("new/notes/records/a.json")["category"], "abc");
    // A partial pull must leave manifest entries for all unselected records.
    s.run(&["pull", "notes", "--id", "b", "--out", "managed"], 0);
    assert_eq!(s.read("managed/notes/_manifest.json")["totalCount"], 2);
}

#[test]
fn force_cannot_bypass_validation_or_write_a_valid_prefix() {
    let s = Sandbox::pulled();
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
    let s = Sandbox::pulled();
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
    let s = Sandbox::pulled();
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

#[test]
fn force_preview_and_execution_agree_on_stale_timestamps() {
    let s = Sandbox::pulled();
    let mut remote = s.read("store.json");
    remote["endpoints"]["notes"]["a"]["updatedAt"] = json!("2026-11-01T00:00:00.000Z");
    s.save("store.json", &remote);
    s.save("managed/notes/records/a.json", &json!({"title":"local"}));
    let mut args = vec![
        "push",
        "notes",
        "--dir",
        "managed",
        "--id",
        "a",
        "--dry-run",
    ];
    assert_eq!(s.run(&args, 6)["blocked"], true);
    args.push("--force");
    let plan = s.run(&args, 0);
    assert_eq!(plan["hasConflicts"], true);
    assert_eq!(plan["blocked"], false);
    assert_eq!(plan["hasFailures"], false);
    assert_eq!(plan["endpoints"][0]["counts"]["conflicts"], 1);
    assert_eq!(plan["endpoints"][0]["counts"]["failed"], 0);
    assert_eq!(s.read("store.json"), remote);
    args[6] = "--execute";
    let result = s.run(&args, 0);
    assert_eq!(result["execution"]["succeeded"], 1);
    assert_eq!(result["endpoints"], plan["endpoints"]);
    assert_eq!(
        s.read("store.json")["endpoints"]["notes"]["a"]["title"],
        "local"
    );
}

#[test]
fn mismatched_response_id_cannot_replace_a_record() {
    let s = Sandbox::pulled();
    let path = "managed/notes/records/a.json";
    let before = s.read(path);
    let manifest = s.read("managed/notes/_manifest.json");
    let mut remote = s.read("store.json");
    remote["endpoints"]["notes"]["a"]["id"] = json!("unrelated");
    s.save("store.json", &remote);
    let result = s.invoke(&["pull", "notes", "--out", "managed", "--id", "a"]);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stderr).unwrap()["ok"],
        false
    );
    assert_eq!(s.read(path), before);
    assert_eq!(s.read("managed/notes/_manifest.json"), manifest);
}

#[test]
fn pull_protects_edits_and_a_lost_manifest_never_turns_an_update_into_a_create() {
    let s = Sandbox::pulled();
    let record = "managed/notes/records/a.json";
    s.save(record, &json!({"title":"edited"}));
    let manifest = "managed/notes/_manifest.json";
    let before = s.read(manifest);
    s.assert_rejected(
        &["pull", "notes", "--id", "a", "--out", "managed"],
        "overwrite local changes",
    );
    assert_eq!(s.read(manifest), before);
    assert_eq!(s.read(record)["title"], "edited");
    fs::rename(s.dir().join(manifest), s.dir().join("saved-manifest.json")).unwrap();
    // An unrelated partial pull must not reclassify existing files as new creates.
    let mut store = s.read("store.json");
    store["endpoints"]["notes"]["c"] = json!({"title":"new"});
    s.save("store.json", &store);
    s.assert_rejected(
        &["pull", "notes", "--id", "c", "--out", "managed"],
        "manifest",
    );
    assert!(!s.dir().join(manifest).exists());
    assert!(!s.dir().join("managed/notes/records/c.json").exists());
    assert_eq!(s.read(record)["title"], "edited");
    s.assert_rejected(
        &["push", "notes", "--dir", "managed", "--dry-run"],
        "manifest",
    );
    s.assert_rejected(
        &["push", "notes", "--dir", "managed", "--execute", "--force"],
        "manifest",
    );
}

#[test]
fn an_id_selects_one_record_and_never_a_file_of_another_name() {
    let s = Sandbox::with_store(|store| {
        store["endpoints"]["notes"]["a.json"] =
            json!({"title":"named like a file","updatedAt":"2026-03-12T00:00:00.000Z"});
    });
    s.run(&["pull", "notes", "--out", "managed"], 0);
    // The record `a` is saved as a.json, and the record `a.json` as a.json.json.
    for id in ["a", "a.json", "b"] {
        let file = format!("managed/notes/records/{id}.json");
        s.save(&file, &json!({"title":format!("edited {id}")}));
    }
    let selected = |command: &str, option: &str, value: &str| -> Vec<String> {
        let data = s.run(&[command, "notes", "--dir", "managed", option, value], 0);
        data["endpoints"][0]["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|record| record["id"].as_str().unwrap().to_owned())
            .collect()
    };
    for command in ["push", "verify", "sync-status"] {
        assert_eq!(selected(command, "--id", "a.json"), ["a.json"], "{command}");
        assert_eq!(selected(command, "--id", "a"), ["a"], "{command}");
        assert_eq!(
            selected(command, "--ids", "a.json"),
            ["a.json"],
            "{command}"
        );
        assert_eq!(selected(command, "--ids", "b,a"), ["a", "b"], "{command}");
    }
    let pushed = s.run(
        &[
            "push",
            "notes",
            "--dir",
            "managed",
            "--id",
            "a.json",
            "--execute",
        ],
        0,
    );
    assert_eq!(pushed["totalRecords"], 1);
    assert_eq!(pushed["execution"]["succeeded"], 1);
    let notes = s.read("store.json")["endpoints"]["notes"].clone();
    assert_eq!(notes["a.json"]["title"], "edited a.json");
    assert_eq!(notes["a"]["title"], "旧版のデータ");
    assert_eq!(notes["b"]["title"], "second");
    // The same holds for a deletion: only the named record is removed.
    fs::create_dir_all(s.dir().join("managed/notes/deletions")).unwrap();
    for id in ["a", "a.json"] {
        fs::rename(
            s.dir().join(format!("managed/notes/records/{id}.json")),
            s.dir().join(format!("managed/notes/deletions/{id}.json")),
        )
        .unwrap();
    }
    let deleted = s.run(
        &[
            "push",
            "notes",
            "--dir",
            "managed",
            "--id",
            "a.json",
            "--execute",
        ],
        0,
    );
    assert_eq!(deleted["endpoints"][0]["counts"]["delete"], 1);
    assert_eq!(deleted["execution"]["succeeded"], 1);
    let notes = s.read("store.json")["endpoints"]["notes"].clone();
    assert!(notes.get("a.json").is_none());
    assert_eq!(notes["a"]["title"], "旧版のデータ");
    assert_eq!(notes["b"]["title"], "second");
}

#[test]
fn an_id_that_matches_no_managed_file_stops_the_command() {
    let s = Sandbox::pulled();
    s.save("managed/notes/records/b.json", &json!({"title":"edited"}));
    // `b.json` is the name of the file. The ID of the record is `b`.
    let store = s.read("store.json");
    for [option, value] in [["--id", "b.json"], ["--ids", "b,b.json"], ["--id", "B"]] {
        let missing = "No managed file has the content ID";
        for command in ["push", "verify", "sync-status"] {
            s.assert_rejected(
                &[command, "notes", "--dir", "managed", option, value],
                missing,
            );
        }
        let execute = ["--dir", "managed", option, value, "--execute", "--force"];
        s.assert_rejected(&[&["push"], &execute[..]].concat(), missing);
    }
    assert_eq!(s.read("store.json"), store);
    let output = s.invoke(&["push", "notes", "--dir", "managed", "--ids", "b,c,b.json"]);
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        error["error"]["details"]["unmatchedIds"],
        json!(["c", "b.json"])
    );
}

#[test]
fn a_pull_of_several_apis_writes_nothing_unless_every_api_passes() {
    // A problem in the API that is fetched last: an ID that cannot be saved,
    // a failed request, and a response without an ID.
    let breaks: [fn(&mut Value); 3] = [
        |store| store["endpoints"]["posts"][" padded"] = json!({"title":"x"}),
        |store| {
            store["failures"] =
                json!([{"operation":"list","endpoint":"posts","status":500,"times":2}])
        },
        |store| store["endpoints"]["posts"]["p2"]["id"] = json!(""),
    ];
    for broken in breaks {
        let s = Sandbox::two_apis();
        s.run(&["pull", "--all", "--out", "managed"], 0);
        let before = s.files("managed");
        assert_eq!(before.len(), 8);
        s.edit_remote("notes", "a", "changed remotely");
        let mut store = s.read("store.json");
        broken(&mut store);
        s.save("store.json", &store);
        for out in ["managed", "fresh"] {
            let output = s.invoke(&["pull", "--all", "--out", out]);
            assert_ne!(output.status.code(), Some(0), "{output:?}");
            assert!(output.stdout.is_empty());
        }
        assert_eq!(s.files("managed"), before);
        assert!(!s.dir().join("fresh").exists());
    }
    // A local edit in the last API protects the files of every API.
    let s = Sandbox::two_apis();
    s.run(&["pull", "--all", "--out", "managed"], 0);
    s.edit_remote("notes", "a", "changed remotely");
    s.save(
        "managed/posts/records/p2.json",
        &json!({"title":"local edit"}),
    );
    let before = s.files("managed");
    s.assert_rejected(
        &["pull", "--all", "--out", "managed"],
        "overwrite local changes to posts/p2",
    );
    assert_eq!(s.files("managed"), before);
}

#[test]
fn a_pull_that_stopped_while_saving_can_be_run_again() {
    let s = Sandbox::two_apis();
    s.run(&["pull", "--all", "--out", "managed"], 0);
    s.edit_remote("posts", "p1", "changed remotely");
    s.edit_remote("posts", "p2", "also changed");
    // A record created in the service since the last pull, listed first.
    let mut store = s.read("store.json");
    let mut posts = json!({"p0":{"title":"new","updatedAt":"2026-12-02T00:00:00.000Z"}});
    for (id, record) in store["endpoints"]["posts"].as_object().unwrap() {
        posts[id] = record.clone();
    }
    store["endpoints"]["posts"] = posts;
    s.save("store.json", &store);
    let manifest = s.read("managed/posts/_manifest.json");
    // A directory where a file belongs makes that save fail.
    let obstacle = |id: &str| s.dir().join(format!("managed/posts/records/{id}.json"));
    let no_new_work = || {
        let plan = s.invoke(&["push", "posts", "--dir", "managed"]);
        let plan: Value = serde_json::from_slice(&[plan.stdout, plan.stderr].concat()).unwrap();
        let data = plan.get("data").unwrap_or(&plan["error"]["details"]);
        assert_eq!(data["endpoints"][0]["counts"]["create"], 0, "{plan}");
        data.clone()
    };

    // The save stops at p2, after p1 was replaced and before the manifest.
    fs::remove_file(obstacle("p2")).unwrap();
    fs::create_dir(obstacle("p2")).unwrap();
    let output = s.invoke(&["pull", "posts", "--out", "managed"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    // The error says that files changed and that the pull can be repeated.
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    let error = &error["error"];
    let message = error["message"].as_str().unwrap();
    assert!(
        message.starts_with("Pull stopped while saving posts: "),
        "{message}"
    );
    assert_eq!(error["outcome"], "failed");
    assert_eq!(error["safeToRepeat"], true);
    assert_eq!(error["nextAction"]["code"], "inspect-details");
    assert!(message.ends_with("p2.json"), "{message}");
    assert_eq!(
        error["details"],
        json!({"savedEndpoints":[],"stoppedAt":"posts","unsavedEndpoints":[]})
    );
    assert_eq!(
        s.read("managed/posts/records/p1.json")["title"],
        "changed remotely"
    );
    assert_eq!(s.read("managed/posts/_manifest.json"), manifest);
    // The new record has no file yet, so nothing looks like a record to
    // create. The replaced file is reported as a conflict.
    assert!(!obstacle("p0").exists());
    let plan = no_new_work();
    assert_eq!(plan["blocked"], true);
    assert_eq!(plan["hasConflicts"], true);
    fs::remove_dir(obstacle("p2")).unwrap();

    // The save stops at the new record, after the manifest was saved.
    fs::create_dir(obstacle("p0")).unwrap();
    let output = s.invoke(&["pull", "posts", "--out", "managed"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(s.read("managed/posts/_manifest.json")["totalCount"], 3);
    let plan = no_new_work();
    assert_eq!(plan["blocked"], false);
    assert_eq!(plan["totalRecords"], 2);
    let clean = s.run(
        &["verify", "posts", "--dir", "managed", "--only-changed"],
        0,
    );
    assert_eq!(clean["totalRecords"], 0);
    fs::remove_dir(obstacle("p0")).unwrap();

    // With the obstacles gone, the same pull completes. Files that an
    // earlier attempt saved are not mistaken for local edits.
    let pulled = s.run(&["pull", "posts", "--out", "managed"], 0);
    assert_eq!(pulled["endpoints"][0]["count"], 3);
    assert_eq!(s.read("managed/posts/records/p0.json")["title"], "new");
    assert_eq!(
        s.read("managed/posts/records/p2.json")["title"],
        "also changed"
    );
    let status = s.run(&["sync-status", "posts", "--dir", "managed"], 0);
    assert_eq!(status["endpoints"][0]["counts"]["in_sync"], 3);
    // A real local edit is still protected.
    s.edit_remote("posts", "p1", "changed again");
    s.save(
        "managed/posts/records/p1.json",
        &json!({"title":"local edit"}),
    );
    s.assert_rejected(
        &["pull", "posts", "--out", "managed"],
        "overwrite local changes to posts/p1",
    );
}

#[test]
fn a_save_that_stops_between_two_apis_names_what_was_saved() {
    let s = Sandbox::two_apis();
    s.run(&["pull", "--all", "--out", "managed"], 0);
    s.edit_remote("notes", "a", "changed remotely");
    s.edit_remote("posts", "p1", "changed remotely");
    let obstacle = s.dir().join("managed/schema/posts.json");
    fs::remove_file(&obstacle).unwrap();
    fs::create_dir(&obstacle).unwrap();
    let output = s.invoke(&["pull", "--all", "--out", "managed"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        error["error"]["details"],
        json!({"savedEndpoints":["notes"],"stoppedAt":"posts","unsavedEndpoints":[]})
    );
    assert_eq!(error["error"]["safeToRepeat"], true);
    assert_eq!(
        s.read("managed/notes/records/a.json")["title"],
        "changed remotely"
    );
    assert_eq!(s.read("managed/posts/records/p1.json")["title"], "first");
    fs::remove_dir(&obstacle).unwrap();
    s.run(&["pull", "--all", "--out", "managed"], 0);
    for endpoint in ["notes", "posts"] {
        let status = s.run(&["sync-status", endpoint, "--dir", "managed"], 0);
        assert_eq!(status["endpoints"][0]["counts"]["in_sync"], 2, "{endpoint}");
    }
}

#[test]
fn a_pull_never_replaces_a_tombstone_or_a_draft_under_the_id_of_a_record() {
    let s = Sandbox::pulled();
    let rejected = |args: &[&str], message: &str| {
        let before = s.files("managed");
        s.assert_rejected(args, message);
        assert_eq!(s.files("managed"), before);
    };
    // A file that the manifest does not list is local work.
    let mut store = s.read("store.json");
    store["endpoints"]["notes"]["c"] =
        json!({"title":"third","updatedAt":"2026-03-12T00:00:00.000Z"});
    s.save("store.json", &store);
    s.save(
        "managed/notes/records/c.json",
        &json!({"title":"a draft of my own"}),
    );
    for selection in [&["--id", "c"][..], &[]] {
        let args = [&["pull", "notes", "--out", "managed"], selection].concat();
        rejected(&args, "overwrite local changes to notes/c");
    }
    fs::remove_file(s.dir().join("managed/notes/records/c.json")).unwrap();
    // A record that is marked for deletion is not brought back.
    fs::create_dir_all(s.dir().join("managed/notes/deletions")).unwrap();
    fs::rename(
        s.dir().join("managed/notes/records/a.json"),
        s.dir().join("managed/notes/deletions/a.json"),
    )
    .unwrap();
    rejected(
        &["pull", "notes", "--out", "managed"],
        "overwrite local changes to notes/a",
    );
    rejected(
        &["pull", "notes", "--out", "managed", "--id", "a"],
        "overwrite local changes to notes/a",
    );
    // If the service no longer has that record, a full pull says so.
    store["endpoints"]["notes"]
        .as_object_mut()
        .unwrap()
        .shift_remove("a");
    s.save("store.json", &store);
    rejected(
        &["pull", "notes", "--out", "managed"],
        "missing from full pull: notes/a",
    );
}

#[test]
fn a_pull_repairs_a_file_whose_manifest_entry_was_never_saved() {
    // A push that creates a record renames the file to the new ID and then
    // saves the manifest. If it stops in between, the file holds what the
    // service has, and the manifest does not list it.
    for selection in [&["--id", "c"][..], &[]] {
        let s = Sandbox::pulled();
        let mut store = s.read("store.json");
        store["endpoints"]["notes"]["c"] =
            json!({"title":"third","updatedAt":"2026-03-12T00:00:00.000Z"});
        s.save("store.json", &store);
        s.save("managed/notes/records/c.json", &json!({"title":"third"}));
        let plan = s.run(&["push", "notes", "--dir", "managed", "--only-changed"], 0);
        assert_eq!(plan["endpoints"][0]["counts"]["create"], 1);

        let args = [&["pull", "notes", "--out", "managed"], selection].concat();
        s.run(&args, 0);
        let manifest = s.read("managed/notes/_manifest.json");
        assert_eq!(manifest["totalCount"], 3);
        assert_eq!(manifest["records"][2]["id"], "c");
        let plan = s.run(&["push", "notes", "--dir", "managed", "--only-changed"], 0);
        assert_eq!(plan["totalRecords"], 0);
    }
}

#[test]
fn a_pull_of_one_id_renews_its_manifest_entry_and_keeps_the_others() {
    let s = Sandbox::pulled();
    let before = s.read("managed/notes/_manifest.json");
    s.edit_remote("notes", "b", "changed remotely");
    s.run(&["pull", "notes", "--out", "managed", "--id", "b"], 0);
    let after = s.read("managed/notes/_manifest.json");
    assert_eq!(after["totalCount"], 2);
    assert_eq!(after["records"][0], before["records"][0]);
    assert_eq!(
        after["records"][1]["remoteUpdatedAt"],
        "2026-12-01T00:00:00.000Z"
    );
    assert_ne!(
        after["records"][1]["sha256"],
        before["records"][1]["sha256"]
    );
    let status = s.run(&["sync-status", "notes", "--dir", "managed"], 0);
    assert_eq!(status["endpoints"][0]["counts"]["in_sync"], 2);
}

#[test]
fn an_id_has_to_match_in_one_of_the_selected_apis_only() {
    let s = Sandbox::two_apis();
    s.run(&["pull", "--all", "--out", "managed"], 0);
    let records = |args: &[&str]| -> Vec<Value> {
        let data = s.run(&[&["sync-status", "--dir", "managed"], args].concat(), 0);
        data["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|endpoint| json!(endpoint["records"].as_array().unwrap().len()))
            .collect()
    };
    assert_eq!(records(&["--id", "p1"]), [0, 1]);
    assert_eq!(records(&["--ids", "a,p1,p2"]), [1, 2]);
    s.assert_rejected(
        &["sync-status", "--dir", "managed", "--ids", "a,p1,p3"],
        "content ID: p3.",
    );
    // An ID of another API does not count when the command names one.
    s.assert_rejected(
        &["sync-status", "notes", "--dir", "managed", "--id", "p1"],
        "content ID: p1.",
    );
}

/// Pulls every API from a loopback service with the list APIs `notes` and
/// `posts`. `before_posts` runs when the records of `posts`, which are
/// fetched last, have been requested and before they are sent.
fn pull_from_loopback(
    home: &Path,
    title: &str,
    before_posts: &(dyn Fn() + Sync),
) -> std::process::Output {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::atomic::{AtomicBool, Ordering},
        thread,
        time::Duration,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let finished = AtomicBool::new(false);
    let list = |record: Value| json!({"contents":[record],"totalCount":1,"offset":0,"limit":100});
    thread::scope(|scope| {
        scope.spawn(|| {
            while !finished.load(Ordering::Acquire) {
                let Ok((mut stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                };
                // macOS inherits O_NONBLOCK from the listening socket.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
                let target = first.split_whitespace().nth(1).unwrap();
                let body = match target.split('?').next().unwrap() {
                    "/api/v1/apis" => {
                        json!({"contents":[{"endpoint":"notes"},{"endpoint":"posts"}]})
                    }
                    "/api/v1/apis/notes" | "/api/v1/apis/posts" => {
                        json!({"apiType":"list","apiFields":[{"fieldId":"title","kind":"text"}]})
                    }
                    "/api/v1/notes" => list(json!({"id":"a","title":title,"updatedAt":title})),
                    "/api/v1/posts" => {
                        before_posts();
                        list(json!({"id":"p1","title":"post","updatedAt":"same"}))
                    }
                    other => panic!("unexpected request: {other}"),
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let output = common::isolated(env!("CARGO_BIN_EXE_microcms"), home)
            .env("MICROCMS_CONTENT_API_BASE_URL", &origin)
            .env("MICROCMS_MANAGEMENT_API_BASE_URL", &origin)
            .env("MICROCMS_SERVICE_DOMAIN", "mock")
            .env("MICROCMS_API_KEY", "test-only-fake")
            .args(["content", "pull", "--all", "--out", "managed", "--json"])
            .output();
        finished.store(true, Ordering::Release);
        output.unwrap()
    })
}

#[test]
fn a_file_edited_while_another_api_is_fetched_is_not_replaced() {
    let home = tempfile::tempdir().unwrap();
    let pulled = pull_from_loopback(home.path(), "first", &|| {});
    assert_eq!(pulled.status.code(), Some(0), "{pulled:?}");
    let record = home.path().join("managed/notes/records/a.json");
    let manifest = home.path().join("managed/notes/_manifest.json");
    let before = fs::read(&manifest).unwrap();
    // The record changes in the service. Its file passed the checks when
    // `notes` was fetched, and it is edited while `posts` is still on the way.
    let edited = r#"{"title":"edited during the pull"}"#;
    let output = pull_from_loopback(home.path(), "second", &|| {
        fs::write(&record, edited).unwrap()
    });
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    let message = error["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("overwrite local changes to notes/a"),
        "{message}"
    );
    assert_eq!(fs::read_to_string(&record).unwrap(), edited);
    assert_eq!(fs::read(&manifest).unwrap(), before);
}

#[test]
fn a_manifest_that_changes_while_a_pull_runs_stops_it_before_it_writes() {
    let home = tempfile::tempdir().unwrap();
    let pulled = pull_from_loopback(home.path(), "first", &|| {});
    assert_eq!(pulled.status.code(), Some(0), "{pulled:?}");
    let record = home.path().join("managed/notes/records/a.json");
    let manifest = home.path().join("managed/notes/_manifest.json");
    let before = fs::read(&record).unwrap();
    // Another command saves the manifest of `notes` while `posts` is on the
    // way. The pull would put back the entries it read at the start.
    let mut other: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    other["records"][0]["remoteUpdatedAt"] = json!("2026-12-24T00:00:00.000Z");
    let other = serde_json::to_vec_pretty(&other).unwrap();
    let output = pull_from_loopback(home.path(), "second", &|| {
        fs::write(&manifest, &other).unwrap()
    });
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    let error = &error["error"];
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("manifest of notes changed while the pull was running"),
        "{message}"
    );
    // Nothing was written, and the same pull can simply be run again.
    assert_eq!(error["retryable"], true);
    assert_eq!(error["outcome"], "failed");
    assert_eq!(error["safeToRepeat"], true);
    assert_eq!(error["nextAction"]["code"], "retry");
    assert_eq!(fs::read(&record).unwrap(), before);
    assert_eq!(fs::read(&manifest).unwrap(), other);
    let again = pull_from_loopback(home.path(), "second", &|| {});
    assert_eq!(again.status.code(), Some(0), "{again:?}");
}
