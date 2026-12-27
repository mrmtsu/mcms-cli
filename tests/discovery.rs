use serde_json::Value;
use std::{fs, path::Path};

mod common;

fn cli(home: &Path, args: &[&str]) -> std::process::Output {
    common::isolated(env!("CARGO_BIN_EXE_microcms"), home)
        .args(args)
        .arg("--json")
        .env("PATH", "")
        .output()
        .unwrap()
}
fn data(args: &[&str]) -> Value {
    let home = tempfile::tempdir().unwrap();
    let r = cli(home.path(), args);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let body: Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(body["ok"], true);
    body["data"].clone()
}
#[test]
fn catalog_covers_every_registered_leaf_and_help_screen() {
    let table: Value = serde_json::from_str(include_str!("../assets/commands.json")).unwrap();
    let spec = data(&["spec"]);
    assert_eq!(spec["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(spec["commands"], table["spec"]["commands"]);
    let cmds = spec["commands"].as_array().unwrap();
    let home = tempfile::tempdir().unwrap();
    for (path, entry) in table["tree"].as_object().unwrap() {
        if entry["children"].as_array().unwrap().is_empty() {
            assert!(cmds.iter().any(|c| c["path"] == *path));
        }
        let out = common::isolated(env!("CARGO_BIN_EXE_microcms"), home.path())
            .args(path.split_whitespace())
            .arg("--help")
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty());
        assert_eq!(String::from_utf8(out.stdout).unwrap(), entry["help"]);
    }
    for cmd in cmds {
        let p = cmd["path"].as_str().unwrap();
        assert!(table["tree"][p].is_object());
        for related in cmd["relatedCommands"].as_array().into_iter().flatten() {
            assert!(
                cmds.iter().any(|c| c["path"] == *related),
                "{p} -> {related}"
            );
        }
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
    }
}
#[test]
fn guides_and_generated_skill_preserve_write_safety() {
    let checked = include_str!("../skills/mcms-cli/SKILL.md");
    assert_eq!(checked, mcms_cli::skill());
    for phrase in [
        "generatedBy: src/bin/generate-skill.rs",
        "partial results",
        "do not re-run it blindly",
        "verify remote state before retrying",
        "Outcome may be unknown",
        "safeToRepeat",
    ] {
        assert!(checked.contains(phrase));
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
        (
            "content-bulk",
            "--dry-run",
            "--stop-on-error",
            "content get",
        ),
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
            .position(|c| c.contains(apply) && !c.contains("--dry-run"))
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
#[test]
fn default_docs_do_not_need_a_process_and_never_trust_corrupt_cache() {
    let all = data(&["docs", "list"]);
    assert_eq!(all["sourceResolved"], "mcp");
    assert_eq!(all["total"], 85);
    assert_eq!(
        data(&["docs", "list", "--source", "local"])["docs"],
        all["docs"]
    );
    assert_eq!(
        data(&["docs", "list", "--source", "mcp", "--limit", "3"])["total"],
        3
    );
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
    let path = dir.path().join("mcms-cli");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("documents-0.2.5.tgz"), "tampered").unwrap();
    let doc = &all["docs"][0];
    let res = cli(
        dir.path(),
        &[
            "docs",
            "get",
            "--source",
            "local",
            "--category",
            doc["category"].as_str().unwrap(),
            "--file",
            doc["filename"].as_str().unwrap(),
        ],
    );
    assert_eq!(res.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&res.stderr).unwrap();
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("SHA-512")
    );
}

#[cfg(unix)]
#[test]
fn external_docs_accept_blank_lines_and_preserve_tool_errors() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let helper = home.join("mock-docs");
    fs::write(&helper, r#"#!/bin/sh
read -r init
printf '\r\n%s\n' '{"id":1,"jsonrpc":"2.0","result":{}}'
read -r notification
read -r general
printf '%s\n' '{"id":2,"jsonrpc":"2.0","result":"general"}'
read -r query
case "$query" in
  *list_documents*) printf '%s\n' '{"id":3,"jsonrpc":"2.0","result":"{\"categories\":[{\"category\":\"sample\",\"files\":[\"Test.MD\"]}]}"}' ;;
  *search_document*) printf '%s\n' '{"id":3,"jsonrpc":"2.0","error":{"message":"Not found","data":{"category":"sample"}}}' ;;
esac
"#).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |args: &[&str]| {
        common::isolated(env!("CARGO_BIN_EXE_microcms"), home)
            .args(args)
            .args(["--source", "mcp", "--json"])
            .env("MICROCMS_DOC_MCP_COMMAND", &helper)
            .output()
            .unwrap()
    };
    let out = run(&["search", "test", "--scope", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let response: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(response["ok"], true);
    assert_eq!(response["data"]["hits"][0]["title"], "Test");
    let out = run(&[
        "docs",
        "get",
        "--category",
        "sample",
        "--file",
        "missing.md",
    ]);
    assert_eq!(out.status.code(), Some(2));
    let response: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(
        response["error"]["message"],
        r#"MCP tool call failed (search_document): Not found ({"category":"sample"})"#
    );
}

#[test]
fn parser_preserves_root_errors_suggestions_and_nested_help() {
    let dir = tempfile::tempdir().unwrap();
    let invoke = |args: &[&str], exit| {
        let out = common::isolated(env!("CARGO_BIN_EXE_microcms"), dir.path())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(exit));
        out
    };
    let registry: Value = serde_json::from_str(include_str!("../assets/commands.json")).unwrap();
    let help = |path: &str| registry["tree"][path]["help"].as_str().unwrap();
    assert_eq!(
        invoke(&[], 2).stderr,
        format!("{}[INVALID_INPUT] (outputHelp)\n", help("")).as_bytes()
    );
    for (arg, message) in [
        (
            "--jsno",
            "error: unknown option '--jsno'\n(Did you mean --json?)",
        ),
        (
            "cont",
            "error: unknown command 'cont'\n(Did you mean one of config, content?)",
        ),
    ] {
        let out = invoke(&[arg, "--json"], 2);
        assert!(out.stdout.is_empty());
        let result: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(result["ok"], false);
        assert_eq!(result["error"]["message"], message);
    }
    assert_eq!(
        invoke(&["help", "content", "list"], 0).stdout,
        help("content").as_bytes()
    );
    assert_eq!(
        invoke(&["content", "help", "list"], 0).stdout,
        help("content list").as_bytes()
    );
    assert_eq!(
        invoke(&["content", "gte"], 1).stderr,
        format!(
            "error: unknown command 'gte'\n(Did you mean get?)\n\n{}",
            help("content")
        )
        .as_bytes()
    );
}
