use serde_json::Value;
use std::{fs, path::Path, process::Output};

mod common;

fn cli(home: &Path, args: &[&str]) -> Output {
    common::isolated(env!("CARGO_BIN_EXE_microcms"), home)
        .args(args)
        .arg("--json")
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("PATH", "")
        .output()
        .unwrap()
}

fn success(result: Output) -> Value {
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let body: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(body["ok"], true);
    assert_eq!(body["meta"]["schemaVersion"], 1);
    assert_eq!(body["meta"]["version"], env!("CARGO_PKG_VERSION"));
    body["data"].clone()
}

fn invalid(result: Output) -> String {
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    let body: Value = serde_json::from_slice(&result.stderr).unwrap();
    assert_eq!(body["ok"], false);
    assert_eq!(body["meta"]["schemaVersion"], 1);
    assert_eq!(body["meta"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["error"]["code"], "INVALID_INPUT");
    body["error"]["message"].as_str().unwrap().to_owned()
}

fn data(args: &[&str]) -> Value {
    let home = tempfile::tempdir().unwrap();
    success(cli(home.path(), args))
}

#[test]
fn spec_covers_every_operation_and_matches_live_help() {
    let spec = data(&["spec"]);
    assert_eq!(spec["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(spec["jsonContractVersion"], 1);
    let commands = spec["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 58);
    assert_eq!(
        commands
            .iter()
            .filter(|c| c["requiresExecute"] == true)
            .count(),
        11
    );
    for cmd in commands {
        let path = cmd["path"].as_str().unwrap();
        let mut args: Vec<_> = path.split_whitespace().collect();
        args.push("--help");
        let out = data(&args);
        let help = out["help"].as_str().unwrap();
        assert!(help.contains(&format!("Usage: microcms {path}")), "{path}");
        assert!(help.contains("--json"));
        let options = cmd["options"].as_array().unwrap();
        for spec in options {
            let opt = spec.as_str().unwrap();
            assert!(help.contains(opt), "{path}, {opt}");
        }
        let write = cmd["requiresExecute"] == true;
        assert_eq!(options.iter().any(|s| s == "--execute"), write);
        assert_eq!(options.iter().any(|s| s == "--dry-run"), write);
        if write {
            assert_eq!(cmd["readOnly"], false);
            assert!(cmd["riskLevel"].is_string());
            assert!(cmd["requiresConfirmation"].is_boolean());
        }
        for related in cmd["relatedCommands"].as_array().unwrap() {
            assert!(
                commands.iter().any(|c| c["path"] == *related),
                "{path} -> {related}"
            );
        }
    }
}

#[test]
fn spec_of_one_command_is_its_entry_in_the_full_spec() {
    let spec = data(&["spec"]);
    for cmd in spec["commands"].as_array().unwrap() {
        let path = cmd["path"].as_str().unwrap();
        let mut args = vec!["spec"];
        args.extend(path.split(' '));
        assert_eq!(data(&args), *cmd, "{path}");
    }
    let push = data(&["spec", "content", "push"]);
    assert_eq!(push["path"], "content push");
    assert_eq!(push["requiresExecute"], true);
    // The dotted name that previews and errors report names the same command.
    assert_eq!(data(&["spec", "content.push"]), push);
    assert_eq!(data(&["spec", "content push"]), push);
}

#[test]
fn spec_of_an_unknown_command_lists_similar_names() {
    let dir = tempfile::tempdir().unwrap();
    let candidates = |args: &[&str]| {
        let result = cli(dir.path(), args);
        let body: Value = serde_json::from_slice(&result.stderr).unwrap();
        let message = invalid(result);
        assert!(
            message.starts_with("No command has that name."),
            "{message}"
        );
        body["error"]["details"]["candidates"].clone()
    };
    assert_eq!(
        candidates(&["spec", "content", "pus"]),
        serde_json::json!(["content push"])
    );
    assert_eq!(
        candidates(&["spec", "contnet.push"]),
        serde_json::json!(["content push"])
    );
    assert_eq!(
        candidates(&["spec", "status"]),
        serde_json::json!(["auth status", "content status set"])
    );
    let group = candidates(&["spec", "media"]);
    assert_eq!(
        group,
        serde_json::json!(["media list", "media unused", "media upload", "media delete"])
    );
    assert_eq!(candidates(&["spec", "nonsense"]), serde_json::json!([]));
    // A word given as a command name is never repeated in the answer.
    let result = cli(dir.path(), &["spec", "SECRET", "push", "--verbose"]);
    assert!(!String::from_utf8_lossy(&result.stderr).contains("SECRET"));
    invalid(result);
}

#[test]
fn help_version_and_errors_use_the_same_json_contract() {
    assert_eq!(data(&["--version"])["version"], env!("CARGO_PKG_VERSION"));
    let expected = data(&["content", "list", "--help"]);
    assert_eq!(data(&["help", "content", "list"]), expected);
    assert_eq!(data(&["content", "help", "list"]), expected);
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &[][..],
        &["content"],
        &["content", "status", "set"],
        &["content", "get", "books"],
        &[
            "docs",
            "get",
            "manual/getting-started",
            "--offline",
            "--refresh",
        ],
        &["--table", "content", "get", "posts", "a"],
        &["completion", "generate", "unsupported"],
        &["content", "push", "--dir", ".", "--execute", "--dry-run"],
    ] {
        invalid(cli(dir.path(), args));
    }
    let tip = invalid(cli(
        dir.path(),
        &["content", "list", "books", "--limt", "3"],
    ));
    assert!(tip.contains("--limit"));
    let out = common::isolated(env!("CARGO_BIN_EXE_microcms"), dir.path())
        .args(["--json", "content", "get"])
        .output()
        .unwrap();
    assert!(invalid(out).contains("<id>"));
}

#[test]
fn parser_does_not_echo_secrets_or_unknown_values() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["auth", "login", "--api-key", "SECRET"][..],
        &["auth", "login", "--api-key=SECRET"],
        &["--api-key-stdin=SECRET"],
        &["--timeout", "SECRET", "spec"],
        &[
            "content",
            "list",
            "posts",
            "--draft-key",
            "SECRET",
            "--draft-key",
            "SECRET",
        ],
        &[
            "content",
            "list",
            "posts",
            "--orders",
            "SECRET",
            "--bad-flag=SECRET",
        ],
        &["content", "get", "posts", "record", "SECRET"],
    ] {
        let mut command = args.to_vec();
        command.push("--verbose");
        let result = cli(dir.path(), &command);
        assert!(!String::from_utf8_lossy(&result.stderr).contains("SECRET"));
        invalid(result);
    }
}

#[test]
fn documentation_search_and_offline_reads_are_isolated() {
    let docs = data(&["docs", "list", "--category", "tutorial", "--limit", "1"]);
    let rows = docs["docs"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["category"], "tutorial");
    let hit = data(&[
        "search",
        "コンテンツ",
        "--scope",
        "docs",
        "--category",
        "content-api",
        "--limit",
        "1",
    ]);
    assert_eq!(hit["hits"][0]["category"], "content-api");
    let dir = tempfile::tempdir().unwrap();
    let msg = invalid(cli(
        dir.path(),
        &["docs", "get", "manual/getting-started", "--offline"],
    ));
    assert!(msg.contains("No cached document"));
}

#[test]
fn generated_completions_cover_the_current_grammar() {
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let result = data(&["completion", "generate", shell]);
        let script = result.as_str().unwrap();
        for keyword in [
            "microcms",
            "execute",
            "dry-run",
            "sync-status",
            "api-key-stdin",
        ] {
            assert!(script.contains(keyword), "{shell} missing {keyword}");
        }
        assert!(!script.contains("--api-key "));
        if shell == "zsh" {
            assert!(script.starts_with("#compdef microcms"));
        }
    }
}

#[test]
fn completion_install_and_uninstall_preserve_unrelated_files() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    for shell in ["bash", "zsh", "fish"] {
        let command = ["completion", "install", shell];
        let result = success(cli(home, &command));
        let file = Path::new(result["path"].as_str().unwrap());
        assert!(file.starts_with(home));
        assert!(fs::read_to_string(file).unwrap().contains("sync-status"));
        success(cli(home, &command));
        success(cli(home, &["completion", "uninstall"]));
        assert!(!file.exists());
    }
    let bash = home.join(".local/share/bash-completion/completions/microcms");
    let install = ["completion", "install", "bash"];
    success(cli(home, &install));
    let modified = format!("# hand edit\n{}", fs::read_to_string(&bash).unwrap());
    for contents in ["custom script", &modified] {
        fs::write(&bash, contents).unwrap();
        for args in [&install[..], &["completion", "uninstall"]] {
            invalid(cli(home, args));
            assert_eq!(fs::read_to_string(&bash).unwrap(), contents);
        }
    }
}

#[cfg(unix)]
#[test]
fn completion_operations_refuse_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let zsh = home.join(".zfunc/_microcms");
    fs::create_dir_all(zsh.parent().unwrap()).unwrap();
    let target = home.join("important-file");
    fs::write(&target, "unchanged").unwrap();
    std::os::unix::fs::symlink(&target, &zsh).unwrap();
    for args in [
        &["completion", "install", "zsh"][..],
        &["completion", "uninstall"],
    ] {
        let message = invalid(cli(home, args));
        assert!(message.contains("symbolic link"));
        assert!(zsh.is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "unchanged");
    }
}

#[test]
fn search_and_tasks_preserve_order_aliases_and_limits() {
    for (query, id) in [
        ("delete", "content-delete"),
        ("schema export", "api-schema-export"),
        ("create api", "api-create"),
    ] {
        let results = data(&["task", "suggest", query, "--limit", "1"]);
        assert_eq!(results["total"], 1);
        assert_eq!(results["suggestions"][0]["id"], id);
    }
    let plain = data(&["search", "content", "--scope", "spec", "--limit", "3"]);
    let wide = data(&[
        "search",
        "ＣＯＮＴＥＮＴ",
        "--scope",
        "spec",
        "--limit",
        "3",
    ]);
    assert_eq!(plain["hits"], wide["hits"]);
    assert_eq!(plain["hits"].as_array().unwrap().len(), 3);
    for t in data(&["task", "list"])["tasks"].as_array().unwrap() {
        let guide = data(&["task", "guide", t["aliases"][0].as_str().unwrap()]);
        assert_eq!(guide["id"], t["id"]);
        assert_eq!(guide["riskLevel"], t["riskLevel"]);
        assert_eq!(guide["requiresConfirmation"], t["requiresConfirmation"]);
        let steps = guide["steps"].as_array().unwrap();
        for (i, step) in steps.iter().enumerate() {
            let command = step["command"].as_str().unwrap();
            assert!(
                command.split_whitespace().any(|flag| flag == "--json"),
                "{command}"
            );
            if command.contains("--execute") {
                let preview = command.replace("--execute", "--dry-run");
                assert!(
                    steps[..i].iter().any(|s| s["command"] == preview),
                    "Missing preview for {command}"
                );
                assert!(i + 1 < steps.len(), "Missing verification after {command}");
            }
        }
    }
}
#[test]
fn guides_and_generated_skill_preserve_write_safety() {
    let checked = include_str!("../skills/mcms-cli/SKILL.md");
    assert_eq!(checked, mcms_cli::skill());
    for phrase in [
        "generatedBy: src/bin/generate-skill.rs",
        "meta.schemaVersion",
        "requiresExecute",
        "error.safeToRepeat",
        "error.nextAction",
        "Never repeat an uncertain write automatically",
        "`partial`, verify remote state first",
    ] {
        assert!(
            checked.contains(phrase),
            "Missing safety guidance: {phrase}"
        );
    }
    for (task, before, apply, after) in [
        (
            "content-delete",
            "content references",
            "content delete",
            "content meta get",
        ),
        (
            "content-status-set",
            "content references",
            "content status set",
            "content meta get",
        ),
        ("media-delete", "media unused", "media delete", "media list"),
        (
            "content-create",
            "validate",
            "content create",
            "content get",
        ),
        ("content-bulk", "--dry-run", "content bulk", "content get"),
        (
            "content-import",
            "--dry-run",
            "content import",
            "content get",
        ),
    ] {
        let g = data(&["task", "guide", task]);
        let commands: Vec<_> = g["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["command"].as_str().unwrap())
            .collect();
        let i = commands
            .iter()
            .position(|c| c.contains(apply) && c.contains("--execute"))
            .unwrap();
        assert!(commands[..i].iter().any(|c| c.contains(before)));
        assert!(commands[..i].iter().any(|c| c.contains("--dry-run")));
        let j = commands.iter().rposition(|c| c.contains(after)).unwrap();
        assert!(j > i);
        if matches!(task, "content-import" | "content-bulk") {
            assert!(commands[j + 1].contains("content doctor"))
        }
        if task == "content-create" {
            assert!(
                g["steps"][j]["note"]
                    .as_str()
                    .unwrap()
                    .contains("do not create it again blindly")
            )
        }
    }
    let create = data(&["task", "guide", "api-create"]);
    assert!(
        create["steps"][0]["confirmationReason"]
            .as_str()
            .unwrap()
            .contains("charges")
    );
    let import = data(&["task", "guide", "api-schema-import-compat"]);
    assert!(
        import["steps"][0]["command"]
            .as_str()
            .unwrap()
            .contains("docs get")
    );
    assert!(
        import["steps"][1]["command"]
            .as_str()
            .unwrap()
            .contains("schema pull --format api-export")
    );
}
