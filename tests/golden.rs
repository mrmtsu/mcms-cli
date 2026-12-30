//! Byte-exact records of what a user or a script can observe: help, the
//! machine-readable description of the commands (`microcms spec`), shell
//! completions, and representative failures and previews.
//!
//! The expected output lives in `tests/golden/`, outside the implementation, so
//! a change to any of it shows up as a file diff. After an intended change,
//! regenerate the files and review that diff:
//!
//! ```sh
//! UPDATE_GOLDEN=1 cargo test --locked --test golden
//! ```
mod common;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fmt::Write as _, fs, net::TcpListener, path::Path, process::Output};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const KEY: &str = "synthetic-golden-key";

/// Credentials and transport available to a case.
#[derive(Clone, Copy)]
enum Env {
    /// No service domain and no API key.
    Bare,
    /// A service domain without an API key.
    Keyless,
    /// A service domain and key, with both APIs pointing at a closed loopback port.
    Unreachable,
    /// A service domain and key, served by the file-backed store in `store.json`.
    Store,
}

struct Case {
    env: Env,
    /// Files written to the working directory before the command runs.
    files: &'static [(&'static str, &'static str)],
    /// Commands that prepare the working directory. They must succeed.
    setup: &'static [&'static [&'static str]],
    /// Files written after `setup`, for example a local edit to a pulled record.
    /// An empty body removes the file instead.
    edits: &'static [(&'static str, &'static str)],
    args: &'static [&'static str],
}

const fn case(env: Env, args: &'static [&'static str]) -> Case {
    Case {
        env,
        files: &[],
        setup: &[],
        edits: &[],
        args,
    }
}

const fn with(
    files: &'static [(&'static str, &'static str)],
    args: &'static [&'static str],
) -> Case {
    Case {
        env: Env::Store,
        files,
        setup: &[],
        edits: &[],
        args,
    }
}

const STORE: &str = r#"{
  "endpoints": {"notes": {"a": {"title": "one"}, "b": {"title": "two"}}},
  "schemas": {"notes": {"endpoint": "notes", "apiType": "list", "apiFields": [
    {"fieldId": "title", "kind": "text", "required": true}
  ]}},
  "drafts": {"notes": {"a": {"preview": {"title": "draft"}}}}
}"#;
const ITEM: &str = r#"{"title":"new"}"#;
const ITEMS: &str = r#"[{"title":"first"},{"id":"a","title":"second"}]"#;
const API: &str = r#"{"name":"Notes","endpoint":"notes","type":"list","apiFields":[{"fieldId":"title","name":"Title","kind":"text","required":true}],"customFields":[]}"#;
const BULK: &str = r#"{"operations":[
  {"action":"create","endpoint":"notes","payload":{"title":"first"}},
  {"action":"delete","endpoint":"notes","id":"absent"},
  {"action":"status","endpoint":"notes","id":"a","status":"DRAFT"}
]}"#;

fn store(extra: Value) -> String {
    let mut store: Value = serde_json::from_str(STORE).unwrap();
    for (key, value) in extra.as_object().unwrap() {
        store[key] = value.clone();
    }
    store.to_string()
}

fn run(case: &Case, extra_store: Option<&Value>) -> Output {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let content = extra_store.map_or_else(|| STORE.to_owned(), |extra| store(extra.clone()));
    fs::write(dir.join("store.json"), content).unwrap();
    let write = |files: &[(&str, &str)]| {
        for (name, body) in files {
            let path = dir.join(name);
            if body.is_empty() {
                fs::remove_file(path).unwrap();
                continue;
            }
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
        }
    };
    write(case.files);
    let command = |args: &[&str]| {
        let mut cmd = common::isolated(env!("CARGO_BIN_EXE_microcms"), dir);
        cmd.env("XDG_CACHE_HOME", dir.join("cache")).env("PATH", "");
        match case.env {
            Env::Bare => {}
            Env::Keyless => {
                cmd.env("MICROCMS_SERVICE_DOMAIN", "mock");
            }
            Env::Unreachable => {
                // A port that was just released refuses connections immediately.
                let port = TcpListener::bind("127.0.0.1:0")
                    .unwrap()
                    .local_addr()
                    .unwrap()
                    .port();
                let origin = format!("http://127.0.0.1:{port}");
                cmd.env("MICROCMS_SERVICE_DOMAIN", "mock")
                    .env("MICROCMS_API_KEY", KEY)
                    .env("MICROCMS_CONTENT_API_BASE_URL", &origin)
                    .env("MICROCMS_MANAGEMENT_API_BASE_URL", &origin);
            }
            Env::Store => {
                cmd.env("MICROCMS_SERVICE_DOMAIN", "mock")
                    .env("MICROCMS_API_KEY", KEY)
                    .env("MICROCMS_CONTENT_MOCK_FILE", "store.json");
            }
        }
        cmd.args(args);
        cmd
    };
    for step in case.setup {
        let output = command(step).output().unwrap();
        assert!(output.status.success(), "setup {step:?}: {output:?}");
    }
    write(case.edits);
    command(case.args).output().unwrap()
}

fn quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./=:,<>@".contains(&b))
    {
        arg.to_owned()
    } else {
        format!("'{arg}'")
    }
}

/// One command as a reader would see it in a terminal: the invocation, the exit
/// status, then every line of stdout (`1>`) and stderr (`2>`).
fn transcript(args: &[&str], output: &Output) -> String {
    let mut text = String::from("$ microcms");
    for arg in args {
        write!(text, " {}", quote(arg)).unwrap();
    }
    writeln!(text, "\nexit {}", output.status.code().unwrap()).unwrap();
    for (prefix, bytes) in [("1>", &output.stdout), ("2>", &output.stderr)] {
        let stream = String::from_utf8(bytes.clone()).unwrap();
        assert!(!stream.contains(KEY), "{args:?} printed the API key");
        let stream = stream.replace(VERSION, "<VERSION>");
        let mut lines = stream.split('\n').peekable();
        while let Some(line) = lines.next() {
            if lines.peek().is_none() {
                // Every stream ends with a newline. Make an exception visible.
                if !line.is_empty() {
                    writeln!(text, "{prefix} {line}\n{prefix}(no newline at end)").unwrap();
                }
            } else if line.is_empty() {
                writeln!(text, "{prefix}").unwrap();
            } else {
                writeln!(text, "{prefix} {line}").unwrap();
            }
        }
    }
    text
}

fn section(title: &str, cases: &[Case]) -> String {
    let mut text = format!("# {title}\n");
    for case in cases {
        text.push('\n');
        text.push_str(&transcript(case.args, &run(case, None)));
    }
    text
}

fn check(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("Missing {}. Run with UPDATE_GOLDEN=1.", path.display()));
    if expected == actual {
        return;
    }
    let line = expected
        .lines()
        .zip(actual.lines())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
    panic!(
        "{name} differs from the recorded output at line {}.\n expected: {}\n   actual: {}\n\
         If the change is intended, run `UPDATE_GOLDEN=1 cargo test --locked --test golden` and review the diff.",
        line + 1,
        expected.lines().nth(line).unwrap_or("(end of file)"),
        actual.lines().nth(line).unwrap_or("(end of file)"),
    );
}

fn stdout(args: &[&str]) -> String {
    let home = tempfile::tempdir().unwrap();
    let output = common::isolated(env!("CARGO_BIN_EXE_microcms"), home.path())
        .env("PATH", "")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{args:?}: {output:?}"
    );
    String::from_utf8(output.stdout).unwrap()
}

fn spec() -> Value {
    serde_json::from_str(&stdout(&["spec", "--json"])).unwrap()
}

#[test]
fn spec_matches_the_recorded_output() {
    let raw = stdout(&["spec", "--json"]);
    let envelope: Value = serde_json::from_str(&raw).unwrap();
    // The pretty-printed file is reviewable. This equality ties it to the raw bytes.
    assert_eq!(raw, format!("{envelope}\n"));
    let pretty = serde_json::to_string_pretty(&envelope).unwrap();
    check(
        "spec.json",
        &format!("{}\n", pretty.replace(VERSION, "<VERSION>")),
    );
}

#[test]
fn help_for_every_command_and_group_matches_the_recorded_output() {
    let spec = spec();
    let mut paths = vec![String::new()];
    for command in spec["data"]["commands"].as_array().unwrap() {
        let path = command["path"].as_str().unwrap();
        let words: Vec<_> = path.split(' ').collect();
        for end in 1..=words.len() {
            let prefix = words[..end].join(" ");
            if !paths.contains(&prefix) {
                paths.push(prefix);
            }
        }
    }
    let mut text = String::from("# Help for the root, every group and every command\n");
    for path in &paths {
        let mut args: Vec<_> = path.split(' ').filter(|word| !word.is_empty()).collect();
        args.push("--help");
        let help = stdout(&args);
        writeln!(text, "\n$ microcms {}", args.join(" ")).unwrap();
        for line in help.split_terminator('\n') {
            if line.is_empty() {
                text.push_str("1>\n");
            } else {
                writeln!(text, "1> {line}").unwrap();
            }
        }
    }
    check("help.txt", &text);
}

#[test]
fn completions_match_the_recorded_output() {
    let mut text = String::from(
        "# SHA-256 of `microcms completion generate <shell>`. To inspect a change,\n\
         # compare the scripts generated before and after it.\n",
    );
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let script = stdout(&["completion", "generate", shell]);
        for byte in Sha256::digest(script.as_bytes()) {
            write!(text, "{byte:02x}").unwrap();
        }
        writeln!(text, "  {shell}").unwrap();
    }
    check("completions.sha256", &text);
}

#[test]
fn argument_errors_match_the_recorded_output() {
    let bare = |args| case(Env::Bare, args);
    let cases = [
        bare(&[]),
        bare(&["--json"]),
        bare(&["content"]),
        bare(&["content", "get"]),
        bare(&["content", "get", "--json"]),
        bare(&["content", "get", "posts"]),
        bare(&["content", "get", "posts", "1", "extra"]),
        bare(&["contnt", "list"]),
        bare(&["content", "list", "posts", "--limt", "3"]),
        bare(&["content", "list", "posts", "--limt", "3", "--json"]),
        bare(&["content", "list", "posts", "--limit", "0"]),
        bare(&["content", "list", "posts", "--limit", "many", "--json"]),
        bare(&["content", "list", "posts", "--depth", "4"]),
        bare(&["content", "list", "posts", "--orders", "--json"]),
        bare(&[
            "content", "status", "set", "posts", "1", "--status", "ARCHIVED",
        ]),
        bare(&["content", "get", "posts", ""]),
        bare(&["content", "get", "posts", " "]),
        bare(&["content", "get", "", "1", "--json"]),
        bare(&[
            "content",
            "created-by",
            "set",
            "posts",
            "1",
            "--member",
            " ",
        ]),
        bare(&["spec", "--json", "--table"]),
        bare(&["spec", "member", "get", "--json"]),
        bare(&["spec", "content", "pus"]),
        bare(&["spec", "contnet.push", "--json"]),
        bare(&["spec", "nonsense", "--json"]),
        bare(&["spec", ""]),
        bare(&["--json", "content", "list", "posts", "--plain"]),
        bare(&["--json", "config", "doctor", "--select", "title"]),
        bare(&["--plain", "content", "--table", "get", "posts", "1"]),
        bare(&["content", "snapshot", "--full", "diff", "a", "b"]),
        bare(&["content", "snapshot"]),
        bare(&["content", "push", "--dir", ".", "--execute", "--dry-run"]),
        bare(&["content", "pull", "--out", "local"]),
        bare(&[
            "content", "pull", "posts", "--out", "local", "--all", "--id", "1",
        ]),
        bare(&["content", "export", "--out", "posts.json"]),
        bare(&["content", "export", "posts", "--all", "--out", "exports"]),
        bare(&[
            "content", "verify", "--dir", "managed", "--id", "1", "--ids", "2",
        ]),
        bare(&["content", "diff", "posts", "1"]),
        bare(&["auth", "login", "--api-key", "SECRET"]),
        bare(&["auth", "login", "--api-key=SECRET", "--json"]),
        bare(&["--api-key-stdin=SECRET", "spec"]),
        bare(&["auth", "login", "--prompt", "--api-key-stdin"]),
        bare(&["auth", "profile", "add", "stage"]),
        bare(&["auth", "profile", "add", "stage", "--json"]),
        bare(&["spec", "--select", "a..b"]),
        bare(&["spec", "--timeout", "0"]),
        bare(&["spec", "--retry", "11"]),
        bare(&["spec", "--retry-max-delay", "99"]),
        bare(&[
            "docs",
            "get",
            "manual/getting-started",
            "--offline",
            "--refresh",
        ]),
        bare(&["docs", "list", "--category", "wrong"]),
        bare(&["completion", "generate", "unsupported"]),
        bare(&["completion", "install", "tcsh"]),
        bare(&["schema", "relations", "--incoming"]),
        bare(&["schema", "relations", "posts", "--incoming", "--outgoing"]),
        bare(&["api", "create", "--file", "api.json", "--type", "table"]),
        bare(&["media", "delete"]),
        bare(&["media", "delete", "--url", ""]),
        bare(&["task", "guide"]),
        bare(&["search"]),
        bare(&["--version"]),
        bare(&["--version", "--json"]),
        bare(&["content", "meta", "get", "--help", "--json"]),
    ];
    check(
        "arguments.txt",
        &section("Argument errors, with no credentials configured", &cases),
    );
}

#[test]
fn credential_and_target_errors_match_the_recorded_output() {
    let bare = |args| case(Env::Bare, args);
    let keyless = |args| case(Env::Keyless, args);
    let files = |args| Case {
        env: Env::Keyless,
        files: &[
            ("item.json", ITEM),
            ("items.json", ITEMS),
            ("api.json", API),
            ("image.png", "PNG"),
        ],
        setup: &[],
        edits: &[],
        args,
    };
    let mut text = section(
        "Without a service domain or an API key",
        &[
            bare(&["content", "get", "posts", "1"]),
            bare(&["content", "get", "posts", "1", "--json"]),
            bare(&["api", "list"]),
            bare(&["--profile", "missing", "content", "list", "posts"]),
            bare(&["--profile", "bad name", "api", "list"]),
            bare(&[
                "--profile",
                "bad name",
                "api",
                "list",
                "--json",
                "--verbose",
            ]),
            bare(&["--service-domain", "Bad_Domain", "api", "list"]),
            bare(&["--service-domain", "Bad_Domain", "api", "list", "--verbose"]),
            bare(&["--service-domain", " ", "api", "list"]),
            bare(&["--profile", " ", "api", "list", "--json"]),
            bare(&["auth", "status"]),
            bare(&["auth", "status", "--json"]),
            bare(&["auth", "login"]),
            bare(&["auth", "profile", "list", "--json"]),
            bare(&["auth", "profile", "use", "missing"]),
            bare(&["auth", "profile", "remove", "missing", "--json"]),
            bare(&[
                "auth",
                "profile",
                "add",
                "bad name",
                "--service-domain",
                "example",
            ]),
            bare(&[
                "auth",
                "profile",
                "add",
                "stage",
                "--service-domain",
                "Bad_Domain",
            ]),
            bare(&[
                "--api-key-stdin",
                "--service-domain",
                "example",
                "api",
                "list",
            ]),
            bare(&["content", "delete", "posts", "1"]),
            bare(&["content", "delete", "posts", "1", "--execute"]),
            bare(&["content", "snapshot", "diff", "before.json", "after.json"]),
            bare(&[
                "content",
                "references",
                "posts",
                "1",
                "--snapshot",
                "missing.json",
            ]),
            bare(&[
                "schema",
                "diff",
                "--baseline",
                "missing.json",
                "--schema",
                "missing.json",
            ]),
            bare(&["task", "guide", "unknown-task"]),
            bare(&["task", "suggest", "zzzzzz"]),
            bare(&["docs", "get", "manual/unknown-page"]),
            bare(&[
                "docs",
                "get",
                "manual/getting-started",
                "--offline",
                "--json",
            ]),
        ],
    );
    text.push('\n');
    text.push_str(&section(
        "With a service domain but no API key",
        &[
            keyless(&["content", "get", "posts", "1"]),
            keyless(&["content", "get", "posts", "1", "--json"]),
            keyless(&["auth", "status", "--json"]),
            keyless(&["auth", "login"]),
            keyless(&["api", "list", "--json"]),
            files(&["content", "delete", "notes", "a", "--json"]),
            files(&["content", "delete", "notes", "a", "--execute", "--json"]),
            files(&[
                "content", "status", "set", "notes", "a", "--status", "draft", "--json",
            ]),
            files(&[
                "content",
                "created-by",
                "set",
                "notes",
                "a",
                "--member",
                " m1 ",
                "--json",
            ]),
            files(&[
                "media",
                "delete",
                "--url",
                "https://example.com/a.png",
                "--json",
            ]),
            files(&["media", "delete", "--url", "not a url", "--json"]),
            files(&["media", "delete", "--url", "ftp://example.com/a.png"]),
            files(&["media", "upload", "image.png", "--json"]),
            files(&["media", "upload", "missing.png", "--json"]),
            files(&["api", "create", "--file", "api.json", "--json"]),
            files(&["api", "create", "--file", "api.json", "--execute", "--json"]),
            files(&[
                "content",
                "create",
                "notes",
                "--file",
                "item.json",
                "--json",
            ]),
            files(&[
                "content",
                "create",
                "notes",
                "--file",
                "item.json",
                "--execute",
                "--json",
            ]),
            files(&[
                "content",
                "update",
                "notes",
                "a",
                "--file",
                "item.json",
                "--json",
            ]),
            files(&[
                "content",
                "import",
                "notes",
                "--file",
                "items.json",
                "--json",
            ]),
        ],
    ));
    check("credentials.txt", &text);
}

#[test]
fn transport_errors_match_the_recorded_output() {
    let down = |args| case(Env::Unreachable, args);
    let files = |args| Case {
        env: Env::Unreachable,
        files: &[("item.json", ITEM)],
        setup: &[],
        edits: &[],
        args,
    };
    let cases = [
        down(&["content", "get", "notes", ".."]),
        down(&["content", "get", "notes", ".", "--json"]),
        down(&["content", "get", "..", "a", "--json"]),
        down(&["member", "get", "..", "--json"]),
        down(&["content", "delete", "notes", "..", "--json"]),
        down(&["content", "delete", "notes", "..", "--execute", "--json"]),
        down(&["content", "get", "notes", "a", "--retry", "0"]),
        down(&["content", "get", "notes", "a", "--retry", "0", "--json"]),
        down(&[
            "content",
            "get",
            "notes",
            "a",
            "--retry",
            "1",
            "--retry-max-delay",
            "100",
            "--verbose",
        ]),
        down(&[
            "content",
            "get",
            "notes",
            "a",
            "--retry",
            "0",
            "--json",
            "--verbose",
        ]),
        down(&["content", "delete", "notes", "a", "--execute", "--json"]),
        down(&["content", "delete", "notes", "a", "--execute", "--verbose"]),
        files(&[
            "content",
            "create",
            "notes",
            "--file",
            "item.json",
            "--execute",
            "--json",
        ]),
        down(&["api", "list", "--retry", "0", "--json"]),
        down(&["media", "list", "--retry", "0"]),
    ];
    check(
        "transport.txt",
        &section(
            "With credentials, while both APIs refuse connections",
            &cases,
        ),
    );
}

#[test]
fn input_errors_and_previews_match_the_recorded_output() {
    const FILES: &[(&str, &str)] = &[
        ("item.json", ITEM),
        ("items.json", ITEMS),
        ("api.json", API),
        ("bulk.json", BULK),
        ("image.png", "PNG"),
        ("invalid.json", "{"),
        ("array.json", "[]"),
        ("unknown-field.json", r#"{"title":"ok","extra":1}"#),
        ("wrong-type.json", r#"{"title":42}"#),
        ("items-padded-id.json", r#"[{"id":" a ","title":"padded"}]"#),
        (
            "items-dot-id.json",
            r#"[{"title":"ok"},{"id":"..","title":"dot"}]"#,
        ),
        ("items-number-id.json", r#"[{"id":7,"title":"number"}]"#),
        ("items-scalar.json", r#"[1]"#),
        (
            "bulk-padded-id.json",
            r#"{"operations":[{"action":"delete","endpoint":"notes","id":" a "}]}"#,
        ),
        (
            "bulk-invalid.json",
            r#"{"operations":[
                {"action":"create","endpoint":"notes"},
                {"action":"status","endpoint":"notes","id":"a","status":"draft"},
                {"action":"archive"},
                {"action":"create","endpoint":" ","payload":[]},
                {"action":"delete","endpoint":"notes","id":".."}
            ]}"#,
        ),
        ("bulk-empty.json", r#"{"operations":[]}"#),
        ("bulk-extra.json", r#"{"operations":[],"comment":true}"#),
    ];
    let on = |args| with(FILES, args);
    let previews = [
        on(&["api", "create", "--file", "api.json", "--json"]),
        on(&[
            "api",
            "create",
            "--file",
            "api.json",
            "--name",
            "Renamed",
            "--endpoint",
            "renamed",
            "--type",
            "object",
            "--allow-additional-charge",
            "--json",
        ]),
        on(&[
            "content",
            "create",
            "notes",
            "--file",
            "item.json",
            "--json",
        ]),
        on(&["content", "create", "notes", "--file", "item.json"]),
        on(&[
            "content",
            "update",
            "notes",
            "a",
            "--file",
            "item.json",
            "--json",
        ]),
        on(&["content", "delete", "notes", "a", "--json"]),
        on(&["content", "delete", "notes", "a", "--dry-run"]),
        on(&[
            "content",
            "import",
            "notes",
            "--file",
            "items.json",
            "--json",
        ]),
        on(&[
            "content",
            "import",
            "notes",
            "--file",
            "items.json",
            "--upsert",
            "--interval",
            "5",
            "--strict-warnings",
            "--json",
        ]),
        on(&["content", "bulk", "--file", "bulk.json", "--json"]),
        on(&[
            "content",
            "bulk",
            "--file",
            "bulk.json",
            "--validate-payload",
            "--continue-on-error",
            "--json",
        ]),
        on(&[
            "content", "status", "set", "notes", "a", "--status", "PUBLISH", "--json",
        ]),
        on(&[
            "content", "status", "set", "notes", "a", "--status", "draft", "--json",
        ]),
        on(&[
            "content",
            "created-by",
            "set",
            "notes",
            "a",
            "--member",
            "member-1",
            "--json",
        ]),
        on(&["media", "upload", "image.png", "--json"]),
        on(&[
            "media",
            "delete",
            "--url",
            "https://example.com/a.png",
            "--json",
        ]),
    ];
    let inputs = [
        on(&["content", "create", "notes", "--file", "missing.json"]),
        on(&[
            "content",
            "create",
            "notes",
            "--file",
            "missing.json",
            "--json",
            "--verbose",
        ]),
        on(&[
            "content",
            "create",
            "notes",
            "--file",
            "invalid.json",
            "--json",
        ]),
        on(&[
            "content",
            "create",
            "notes",
            "--file",
            "array.json",
            "--json",
        ]),
        on(&[
            "content",
            "create",
            "notes",
            "--file",
            "unknown-field.json",
            "--json",
        ]),
        on(&["content", "create", "notes", "--file", "wrong-type.json"]),
        on(&[
            "content",
            "update",
            "notes",
            "a",
            "--file",
            "wrong-type.json",
            "--json",
        ]),
        on(&["validate", "notes", "--file", "wrong-type.json", "--json"]),
        on(&["validate", "notes", "--file", "item.json", "--json"]),
        on(&[
            "content",
            "import",
            "notes",
            "--file",
            "items-dot-id.json",
            "--json",
        ]),
        on(&[
            "content",
            "import",
            "notes",
            "--file",
            "items-number-id.json",
            "--json",
        ]),
        on(&[
            "content",
            "import",
            "notes",
            "--file",
            "items-scalar.json",
            "--json",
        ]),
        on(&[
            "content",
            "import",
            "notes",
            "--file",
            "array.json",
            "--json",
        ]),
        on(&["content", "bulk", "--file", "bulk-invalid.json", "--json"]),
        on(&["content", "bulk", "--file", "bulk-invalid.json"]),
        on(&["content", "bulk", "--file", "bulk-empty.json", "--json"]),
        on(&["content", "bulk", "--file", "bulk-extra.json", "--json"]),
        on(&["content", "bulk", "--file", "array.json", "--json"]),
        on(&["media", "upload", "missing.png", "--json"]),
        on(&["media", "upload", ".", "--json"]),
        on(&["media", "delete", "--url", "example.com/a.png", "--json"]),
        on(&[
            "content",
            "merge-plan",
            "notes",
            "--from",
            "a",
            "--to",
            "a",
            "--json",
        ]),
        on(&["content", "export", "notes", "--out", " ", "--json"]),
        on(&["content", "get", "notes", "missing"]),
        on(&["content", "get", "notes", "missing", "--json"]),
        on(&["content", "get", "notes", "missing", "--json", "--verbose"]),
        on(&["content", "get", "notes", "a", "--json"]),
        on(&[
            "content",
            "get",
            "notes",
            "a",
            "--draft-key",
            "preview",
            "--json",
        ]),
        on(&["content", "get", "notes", "a/b", "--json"]),
        on(&["content", "list", "notes", "--json"]),
        on(&["content", "list", "notes", "--plain"]),
        on(&[
            "content", "list", "notes", "--table", "--select", "id,title",
        ]),
        on(&[
            "content",
            "diff",
            "notes",
            "a",
            "--draft-key",
            "preview",
            "--json",
        ]),
        on(&[
            "content",
            "diff",
            "notes",
            "a",
            "--draft-key",
            "preview",
            "--plain",
        ]),
        on(&["api", "info", "missing", "--json"]),
        on(&["completion", "endpoints"]),
        on(&["completion", "endpoints", "--json"]),
    ];
    // Content IDs that carry surrounding whitespace, on every route that takes one.
    let padded = [
        on(&["content", "get", "notes", " a ", "--json"]),
        on(&["content", "meta", "get", "notes", " a ", "--json"]),
        on(&[
            "content",
            "diff",
            "notes",
            " a ",
            "--draft-key",
            "preview",
            "--json",
        ]),
        on(&[
            "content",
            "update",
            "notes",
            " a ",
            "--file",
            "item.json",
            "--json",
        ]),
        on(&["content", "delete", "notes", " a ", "--json"]),
        on(&["content", "delete", "notes", "a ", "--execute", "--json"]),
        on(&[
            "content", "status", "set", "notes", " a", "--status", "DRAFT", "--json",
        ]),
        on(&[
            "content",
            "created-by",
            "set",
            "notes",
            " a ",
            "--member",
            "member-1",
            "--json",
        ]),
        on(&["content", "list", "notes", "--ids", " a , b ", "--json"]),
        on(&[
            "content",
            "pull",
            "notes",
            "--out",
            "managed",
            "--id",
            " missing ",
            "--json",
        ]),
        on(&[
            "content",
            "pull",
            "notes",
            "--out",
            "managed",
            "--ids",
            "a, missing",
            "--json",
        ]),
        on(&[
            "content",
            "import",
            "notes",
            "--file",
            "items-padded-id.json",
            "--json",
        ]),
        on(&[
            "content",
            "import",
            "notes",
            "--file",
            "items-padded-id.json",
            "--upsert",
            "--execute",
            "--json",
        ]),
        on(&["content", "bulk", "--file", "bulk-padded-id.json", "--json"]),
        on(&[
            "content",
            "bulk",
            "--file",
            "bulk-padded-id.json",
            "--execute",
            "--json",
        ]),
        on(&[
            "content",
            "merge-plan",
            "notes",
            "--from",
            "a",
            "--to",
            "b",
            "--exclude",
            " a ",
            "--json",
        ]),
        on(&[
            "content",
            "merge-plan",
            "notes",
            "--from",
            "a",
            "--to",
            "b",
            "--exclude",
            "b, a",
            "--json",
        ]),
        on(&[
            "content",
            "merge-plan",
            "notes",
            "--from",
            "a",
            "--to",
            "b",
            "--exclude",
            "notes: a",
            "--json",
        ]),
    ];
    let mut text = section("Previews of every remote change", &previews);
    text.push('\n');
    text.push_str(&section("Invalid input and plain reads", &inputs));
    text.push('\n');
    text.push_str(&section(
        "Content IDs with leading or trailing whitespace",
        &padded,
    ));
    check("inputs.txt", &text);
}

#[test]
fn managed_content_results_match_the_recorded_output() {
    const PULL: &[&[&str]] = &[&["content", "pull", "notes", "--out", "managed"]];
    const EDIT: &[(&str, &str)] = &[
        ("managed/notes/records/a.json", r#"{"title":"local edit"}"#),
        (
            "managed/notes/records/new.json",
            r#"{"title":"created locally"}"#,
        ),
        ("managed/notes/deletions/b.json", "{}"),
        ("managed/notes/records/b.json", ""),
    ];
    let managed = |edits, args| Case {
        env: Env::Store,
        files: &[],
        setup: PULL,
        edits,
        args,
    };
    let cases = [
        managed(
            &[],
            &["content", "verify", "notes", "--dir", "managed", "--json"],
        ),
        managed(
            EDIT,
            &[
                "content",
                "verify",
                "--dir",
                "managed",
                "--only-changed",
                "--json",
            ],
        ),
        managed(
            EDIT,
            &[
                "content",
                "sync-status",
                "notes",
                "--dir",
                "managed",
                "--json",
            ],
        ),
        managed(
            EDIT,
            &["content", "push", "notes", "--dir", "managed", "--json"],
        ),
        managed(
            EDIT,
            &[
                "content", "push", "notes", "--dir", "managed", "--id", "a", "--json",
            ],
        ),
        managed(
            EDIT,
            &[
                "content", "push", "notes", "--dir", "managed", "--ids", "a,new", "--json",
            ],
        ),
        // A file name is not an ID.
        managed(
            EDIT,
            &[
                "content",
                "push",
                "notes",
                "--dir",
                "managed",
                "--ids",
                "a,new.json",
                "--json",
            ],
        ),
        managed(
            EDIT,
            &[
                "content", "push", "notes", "--dir", "managed", "--ids", "a, new", "--json",
            ],
        ),
        managed(
            EDIT,
            &[
                "content", "push", "notes", "--dir", "managed", "--id", " a ", "--json",
            ],
        ),
        managed(
            EDIT,
            &[
                "content", "push", "notes", "--dir", "managed", "--ids", " , ", "--json",
            ],
        ),
        managed(
            EDIT,
            &[
                "content",
                "push",
                "--dir",
                "managed",
                "--endpoints",
                "notes, other",
                "--json",
            ],
        ),
        managed(
            EDIT,
            &[
                "content",
                "push",
                "notes",
                "--dir",
                "managed",
                "--execute",
                "--json",
            ],
        ),
        managed(
            &[("managed/notes/records/a.json", r#"{"title":42}"#)],
            &[
                "content",
                "push",
                "notes",
                "--dir",
                "managed",
                "--execute",
                "--json",
            ],
        ),
        managed(
            &[("managed/notes/records/a.json", r#"{"title":42}"#)],
            &["content", "push", "notes", "--dir", "managed"],
        ),
        managed(
            &[(
                "managed/notes/records/ padded .json",
                r#"{"title":"padded file name"}"#,
            )],
            &["content", "push", "notes", "--dir", "managed", "--json"],
        ),
        managed(
            &[],
            &["content", "push", "missing", "--dir", "managed", "--json"],
        ),
        // A folder that `content pull` did not make. Its name is taken as an
        // endpoint as it is, so the service answers for it. The name is an
        // ideographic space: blank, and a valid folder name on Windows too.
        managed(
            &[(
                "managed/\u{3000}/_manifest.json",
                "{\"formatVersion\":\"managed-json/v2\",\"serviceDomain\":\"mock\",\"endpoint\":\"\u{3000}\",\"records\":[]}",
            )],
            &["content", "verify", "--dir", "managed", "--json"],
        ),
        managed(
            &[],
            &["content", "push", "a/b", "--dir", "managed", "--json"],
        ),
        managed(
            &[],
            &["content", "pull", "a/b", "--out", "managed", "--json"],
        ),
        managed(
            &[],
            &[
                "content", "pull", "notes", "--out", "managed", "--format", "csv", "--json",
            ],
        ),
    ];
    let mut text = section("Managed files pulled from the store, then edited", &cases);

    // A record whose ID is valid for the API but cannot be a file name.
    let slash = json!({"endpoints":{"notes":{"a/b":{"title":"slash"}}}});
    let direct = [
        with(&[], &["content", "get", "notes", "a/b", "--json"]),
        with(
            &[],
            &[
                "content", "pull", "notes", "--out", "managed", "--id", "a/b", "--json",
            ],
        ),
        with(
            &[],
            &["content", "pull", "notes", "--out", "managed", "--json"],
        ),
    ];
    text.push_str("\n# A remote record named a/b\n");
    for case in &direct {
        text.push('\n');
        text.push_str(&transcript(case.args, &run(case, Some(&slash))));
    }

    // A record whose ID the service returns with whitespace around it. It can
    // be listed, but no command can name it and no managed file can hold it.
    let padded = json!({"endpoints":{"notes":{" a ":{"title":"padded"}}}});
    let remote = [
        with(
            &[],
            &["content", "list", "notes", "--fields", "id", "--json"],
        ),
        with(
            &[],
            &["content", "pull", "notes", "--out", "managed", "--json"],
        ),
    ];
    text.push_str("\n# A remote record whose ID has whitespace around it\n");
    for case in &remote {
        text.push('\n');
        text.push_str(&transcript(case.args, &run(case, Some(&padded))));
    }
    check("managed.txt", &text);
}

#[test]
fn partial_results_match_the_recorded_output() {
    const FILES: &[(&str, &str)] = &[("items.json", ITEMS), ("bulk.json", BULK)];
    const THREE: &[(&str, &str)] = &[(
        "three.json",
        r#"[{"title":"first"},{"title":"second"},{"title":"third"}]"#,
    )];
    let runs: [(Value, Case); 8] = [
        (
            json!({}),
            with(
                FILES,
                &[
                    "content",
                    "bulk",
                    "--file",
                    "bulk.json",
                    "--execute",
                    "--json",
                ],
            ),
        ),
        (
            json!({}),
            with(
                FILES,
                &["content", "bulk", "--file", "bulk.json", "--execute"],
            ),
        ),
        (
            json!({}),
            with(
                FILES,
                &[
                    "content",
                    "bulk",
                    "--file",
                    "bulk.json",
                    "--continue-on-error",
                    "--execute",
                    "--json",
                ],
            ),
        ),
        (
            json!({}),
            with(
                FILES,
                &[
                    "content",
                    "bulk",
                    "--file",
                    "bulk.json",
                    "--continue-on-error",
                    "--execute",
                    "--json",
                    "--verbose",
                ],
            ),
        ),
        (
            json!({"failures":[{"operation":"create","status":409}]}),
            with(
                FILES,
                &[
                    "content",
                    "bulk",
                    "--file",
                    "bulk.json",
                    "--execute",
                    "--json",
                ],
            ),
        ),
        (
            json!({"failures":[{"operation":"create","skip":1,"status":503,"details":{"private":"hidden"}}]}),
            with(
                THREE,
                &[
                    "content",
                    "import",
                    "notes",
                    "--file",
                    "three.json",
                    "--execute",
                    "--json",
                ],
            ),
        ),
        (
            json!({"failures":[{"operation":"create","status":503}]}),
            with(
                THREE,
                &[
                    "content",
                    "import",
                    "notes",
                    "--file",
                    "three.json",
                    "--execute",
                ],
            ),
        ),
        (
            json!({}),
            with(
                FILES,
                &[
                    "content",
                    "import",
                    "notes",
                    "--file",
                    "items.json",
                    "--upsert",
                    "--execute",
                    "--json",
                ],
            ),
        ),
    ];
    let mut text = String::from("# Batches that stop or continue after a failed operation\n");
    for (extra, case) in &runs {
        text.push('\n');
        if extra != &json!({}) {
            writeln!(text, "# store: {extra}").unwrap();
        }
        text.push_str(&transcript(case.args, &run(case, Some(extra))));
    }
    check("partial.txt", &text);
}

#[test]
fn edge_cases_match_the_recorded_output() {
    const FILES: &[(&str, &str)] = &[("item.json", ITEM), ("items.json", ITEMS)];
    let bare = |args| (json!({}), case(Env::Bare, args));
    let stored = |args| (json!({}), with(FILES, args));
    let failing = |operation: &str, args| {
        (
            json!({"failures":[{"operation":operation,"status":500}]}),
            with(FILES, args),
        )
    };
    let runs = [
        // A leading plus sign passes clap and is rejected when the command uses the number.
        stored(&["content", "list", "notes", "--limit", "+5", "--json"]),
        stored(&["content", "list", "notes", "--offset", "+5", "--json"]),
        stored(&["content", "list", "notes", "--depth", "+1", "--json"]),
        stored(&["content", "meta", "list", "notes", "--limit", "+5"]),
        stored(&[
            "content",
            "import",
            "notes",
            "--file",
            "items.json",
            "--interval",
            "+5",
            "--json",
        ]),
        stored(&["content", "doctor", "notes", "--max-examples", "+5"]),
        stored(&["media", "list", "--limit", "+5", "--json"]),
        bare(&["search", "schema", "--limit", "+5", "--json"]),
        bare(&["task", "suggest", "--limit", "+5"]),
        bare(&["docs", "list", "--limit", "+5", "--json"]),
        bare(&[
            "docs",
            "get",
            "manual/getting-started",
            "--offline",
            "--max-chars",
            "+5",
        ]),
        bare(&["--timeout", "+5", "task", "guide", "nope"]),
        // Which problem is reported when an invocation has two.
        bare(&[
            "--profile",
            "nosuch",
            "content",
            "list",
            "notes",
            "--limit",
            "+5",
            "--json",
        ]),
        bare(&["--profile", "nosuch", "media", "upload", "missing.png"]),
        bare(&[
            "--profile",
            "nosuch",
            "content",
            "pull",
            "notes",
            "--out",
            "managed",
            "--ids",
            ",",
        ]),
        bare(&[
            "--profile",
            "nosuch",
            "media",
            "delete",
            "--url",
            "not-a-url",
            "--json",
        ]),
        stored(&[
            "content",
            "verify",
            "--dir",
            "nodir",
            "--api-key-stdin",
            "--json",
        ]),
        stored(&["content", "delete", "notes", "a", "--api-key-stdin"]),
        stored(&["content", "verify", "--dir", "nodir", "--ids", ","]),
        bare(&["--json", "content", "list", " ", "--plain"]),
        bare(&["auth", "profile", "add", " "]),
        bare(&["bogus", "--api-key", "x"]),
        bare(&["search", "--", "--api-key"]),
        bare(&["search", "--", "--json"]),
        // Values that are forwarded or trimmed rather than rejected.
        stored(&["content", "list", "notes", "--ids", ",", "--json"]),
        stored(&["content", "list", "notes", "--ids", "a,,b", "--json"]),
        stored(&["content", "get", " notes ", "a", "--json"]),
        stored(&["content", "delete", "notes", "..", "--execute", "--json"]),
        stored(&[
            "content",
            "created-by",
            "set",
            "notes",
            "a",
            "--member",
            " member-1 ",
            "--json",
        ]),
        stored(&[
            "content",
            "merge-plan",
            "notes",
            "--from",
            " a",
            "--to",
            " a",
            "--json",
        ]),
        stored(&[
            "content", "pull", "notes", "--out", "managed", "--ids", " , ", "--json",
        ]),
        stored(&[
            "content",
            "pull",
            "notes",
            "--out",
            "managed",
            "--endpoints",
            "x",
        ]),
        // A write preview works without a service domain or an API key.
        (
            json!({}),
            Case {
                env: Env::Bare,
                files: FILES,
                setup: &[],
                edits: &[],
                args: &[
                    "content",
                    "create",
                    "notes",
                    "--file",
                    "item.json",
                    "--json",
                ],
            },
        ),
        (
            json!({}),
            Case {
                env: Env::Bare,
                files: FILES,
                setup: &[],
                edits: &[],
                args: &[
                    "content",
                    "create",
                    "notes",
                    "--file",
                    "item.json",
                    "--execute",
                    "--json",
                ],
            },
        ),
        // The file-backed store reports a failed list or schema read like a failed write.
        failing("list", &["content", "list", "notes", "--json"]),
        failing("info", &["api", "info", "notes", "--json"]),
        failing("apis", &["api", "list", "--json"]),
        failing("get", &["content", "get", "notes", "a", "--json"]),
        failing(
            "list",
            &["content", "export", "notes", "--out", "out.json", "--json"],
        ),
    ];
    let mut text = String::from("# Inputs with more than one problem, and other corner cases\n");
    for (extra, case) in &runs {
        text.push('\n');
        if extra != &json!({}) {
            writeln!(text, "# store: {extra}").unwrap();
        }
        text.push_str(&transcript(case.args, &run(case, Some(extra))));
    }
    check("edges.txt", &text);
}
