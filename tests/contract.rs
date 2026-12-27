//! Replays isolated calls from the original contract and workflow suites.
//! This executable also speaks the same fake stdio protocol as the old fixture.
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, Write},
    path::Path,
    process::Stdio,
    sync::LazyLock,
};

mod common;

fn fake_docs() {
    for name in [
        "MICROCMS_API_KEY",
        "MICROCMS_SERVICE_DOMAIN",
        "MCMS_CLI_SECURITY_COMMAND",
    ] {
        assert!(
            std::env::var_os(name).is_none(),
            "{name} reached docs helper"
        );
    }
    let mut docs = json!({"content-api":["コンテンツ一覧取得API.md","コンテンツ詳細取得API.md"],"manual":["はじめに.md"]});
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let q: Value = serde_json::from_str(&line).unwrap();
        if q["id"].is_null() {
            continue;
        }
        let args = &q["params"]["arguments"];
        let result = if q["method"] == "initialize" {
            json!({"protocolVersion":"2025-06-18","capabilities":{}})
        } else {
            let text=match q["params"]["name"].as_str().unwrap(){
                "fetch_general"=>"general".into(),
                "list_documents"=>{
                    let cats:Vec<_>=docs.as_object_mut().unwrap().iter().filter(|(k,_)|args["category"].is_null()||args["category"]==**k).map(|(k,v)|json!({"category":k,"files":v})).collect();
                    json!({"categories":cats}).to_string()
                }
                "search_document"=>match args["filename"].as_str().unwrap(){
                    "はじめに.md"=>"---\ncontentId: introduction\ndirectory: manual\n---\n\n# はじめに\n\nManual introduction.".to_owned(),
                    "コンテンツ一覧取得API.md"=>"---\ncontentId: get-list-contents\ndirectory: content-api\n---\n\n# GET /api/v1/{endpoint}\n\nList endpoint docs body.".to_owned(),
                    _=>panic!("unexpected document")
                },
                _=>panic!("unexpected tool")
            };
            json!({"content":[{"type":"text","text":text}]})
        };
        println!("{}", json!({"jsonrpc":"2.0","id":q["id"],"result":result}));
    }
}
type Tree = BTreeMap<String, Value>;

// The CLI echoes user input and also constructs native paths with Path::join.
// Only convert separators within a fixture path, preserving e.g. JSON '\n'.
fn fixture_paths(text: &str, root: &str) -> String {
    if !root.contains('\\') {
        return text.replace(root, "$ROOT");
    }
    static RAW: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\$ROOT(?:[/\\][A-Za-z0-9._-]+)+").unwrap());
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\$ROOT(?:(?:/|\\\\)[A-Za-z0-9._-]+)+").unwrap());
    let quoted = root.replace('\\', "\\\\");
    let (dir, separator, pattern) = if text.contains(&quoted) {
        (quoted.as_str(), "\\\\", &QUOTED)
    } else {
        (root, "\\", &RAW)
    };
    let text = text
        .replace(dir, "$ROOT")
        .replace(&root.replace('\\', "/"), "$ROOT");
    pattern
        .replace_all(&text, |c: &regex::Captures<'_>| {
            c[0].replace(separator, "/")
        })
        .into_owned()
}

fn check_windows_paths() {
    let root = r"C:\Users\Test Runner\.tmp";
    let file = format!(r"{root}/p1\managed\notes.json");
    assert_eq!(fixture_paths(&file, root), "$ROOT/p1/managed/notes.json");
    let actual = json!({"file":format!("{file}\n"), "other":r"x\y"}).to_string();
    let expected = json!({"file":"$ROOT/p1/managed/notes.json\n", "other":r"x\y"}).to_string();
    assert_eq!(fixture_paths(&actual, root), expected);
}

fn capture(root: &Path, path: &Path, files: &mut Tree) {
    for item in fs::read_dir(path).unwrap() {
        let p = item.unwrap().path();
        let key = format!(
            "$ROOT/{}",
            p.strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        );
        let v = if p.is_symlink() {
            json!({"link":fixture_paths(&fs::read_link(&p).unwrap().to_string_lossy(), root.to_str().unwrap())})
        } else if p.is_dir() {
            capture(root, &p, files);
            json!({"dir":true})
        } else {
            json!(fixture_paths(
                &fs::read_to_string(p).unwrap(),
                root.to_str().unwrap()
            ))
        };
        files.insert(key, v);
    }
}
fn delta(before: &Tree, after: &Tree) -> Tree {
    let mut result = Tree::new();
    for k in before.keys().chain(after.keys()) {
        if before.get(k) != after.get(k) {
            result.insert(k.to_owned(), after.get(k).cloned().unwrap_or_default());
        }
    }
    result
}
fn normalize(s: &str) -> String {
    static TIMES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#""(checkedAt|pulledAt|exportedAt)":( ?)"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)""#,
        )
        .unwrap()
    });
    TIMES
        .replace_all(s, |c: &regex::Captures<'_>| {
            c[3].parse::<jiff::Timestamp>().unwrap();
            format!("\"{}\":{}\"$TIME\"", &c[1], &c[2])
        })
        .into_owned()
}
fn layout(s: &str) -> String {
    // All strings and scripts remain in the comparison. See tests/schema.rs for geometry counts.
    let mut text = s.to_string();
    for p in [
        r#"(<svg class="(?:wide|narrow)" width=")\d+" height="\d+""#,
        r#"(<g data-link="\d+"><title>[^<]*</title><path d=")[MLCQ0-9,. -]+"/><text x="[0-9.]+" y="[0-9.]+""#,
        r#"(data-wide=")[a-z0-9:;. -]+" data-narrow="[a-z0-9:;. -]+""#,
    ] {
        text = Regex::new(p)
            .unwrap()
            .replace_all(&text, "${1}geometry\"")
            .into_owned();
    }
    text
}
fn compare_text(key: &str, want: &str, actual: &str) -> std::result::Result<(), String> {
    if want == actual {
        return Ok(());
    }
    let at = want
        .chars()
        .zip(actual.chars())
        .take_while(|(a, b)| a == b)
        .count();
    Err(format!(
        "{key} differs at {at}: expected {:?}, got {:?}",
        want.chars().skip(at).take(90).collect::<String>(),
        actual.chars().skip(at).take(90).collect::<String>()
    ))
}
fn compare_stream(
    key: &str,
    args: &[String],
    expected: &str,
    actual: &str,
) -> std::result::Result<(), String> {
    if args == ["--version"] && key == "stdout" {
        assert_eq!(expected, "0.12.0\n");
        return compare_text(key, concat!(env!("CARGO_PKG_VERSION"), "\n"), actual);
    }
    let (a, b) = (normalize(expected), normalize(actual));
    if args.iter().any(|s| s == "--json")
        && a.starts_with('{')
        && b.ends_with('\n')
        && b.lines().count() == 1
    {
        let left: Value = serde_json::from_str(&a).unwrap();
        let mut right: Value = serde_json::from_str(&b).unwrap();
        if args[0] == "spec" {
            assert_eq!(left["data"]["version"], "0.12.0");
            assert_eq!(right["data"]["version"], env!("CARGO_PKG_VERSION"));
            right["data"]["version"] = left["data"]["version"].clone();
        }
        if left == right {
            return Ok(());
        }
    }
    compare_text(key, &a, &b)
}
fn replay(c: &Value, exe: &str) -> std::result::Result<bool, String> {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let dir = base.to_str().unwrap();
    let before: Tree = serde_json::from_value(c["before"].clone()).unwrap();
    let script = std::env::current_exe().unwrap();
    let translate = |s: &str| {
        s.replace("$ROOT", dir)
            .replace("$MCP", script.to_str().unwrap())
    };
    for (key, value) in &before {
        assert!(key.starts_with("$ROOT/p") && !key.contains("/.."));
        let name = translate(key);
        if value["dir"] == true {
            fs::create_dir_all(name).unwrap()
        } else if let Some(link) = value["link"].as_str() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(translate(link), name).unwrap();
            #[cfg(windows)]
            if let Err(err) = std::os::windows::fs::symlink_file(translate(link), name) {
                if err.raw_os_error() == Some(1314) {
                    // ERROR_PRIVILEGE_NOT_HELD when Developer Mode is disabled.
                    eprintln!("Skipping {}: {err}", c["test"]["name"]);
                    return Ok(false);
                }
                return Err(format!("could not create fixture symlink: {err}"));
            }
        } else {
            fs::write(name, translate(value.as_str().unwrap())).unwrap()
        }
    }
    let args: Vec<String> = serde_json::from_value(c["args"].clone()).unwrap();
    let home = translate(c["configRoot"].as_str().unwrap());
    let home = Path::new(&home);
    // Docker's x86 emulator creates empty cache directories at exec time.
    // Seed them before measuring the delta. Contents and removals still count.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    let before = {
        // Completion fixtures override HOME separately from the config root.
        let runtime_home = c["env"]["HOME"].as_str().map(translate);
        let cache_home = runtime_home.as_deref().map(Path::new).unwrap_or(home);
        fs::create_dir_all(cache_home.join(".cache/rosetta")).unwrap();
        let mut initial = Tree::new();
        capture(base, base, &mut initial);
        initial
    };
    let mut cmd = if args.starts_with(&["content".into(), "doctor".into()]) {
        let mut test = common::isolated(&script, home);
        test.arg("--fixed-clock");
        test
    } else {
        common::isolated(exe, home)
    };
    cmd.current_dir(base)
        .env("MICROCMS_DOC_MCP_COMMAND", &script);
    for (k, v) in c["env"].as_object().unwrap() {
        cmd.env(k, translate(v.as_str().unwrap()));
    }
    let mut child = cmd
        .args(args.iter().map(|a| translate(a)))
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = c["stdin"].as_str() {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap()
    }
    let out = child.wait_with_output().unwrap();
    if Some(c["status"].as_i64().unwrap() as i32) != out.status.code() {
        return Err(format!("status {} != {}", c["status"], out.status));
    }
    for (k, v) in [("stdout", out.stdout), ("stderr", out.stderr)] {
        let actual = fixture_paths(&String::from_utf8(v).unwrap(), dir);
        compare_stream(k, &args, c[k].as_str().unwrap(), &actual)?;
    }
    let mut after = Tree::new();
    capture(base, base, &mut after);
    let changes = delta(&before, &after);
    let expected: Tree = serde_json::from_value(c["after"].clone()).unwrap();
    if !changes.keys().eq(expected.keys()) {
        return Err(format!(
            "changed files {:?} != {:?}",
            changes.keys(),
            expected.keys()
        ));
    }
    for (key, value) in expected {
        let actual = &changes[&key];
        if let Some(text) = value.as_str() {
            let got = actual.as_str().ok_or_else(|| format!("not a file {key}"))?;
            if key.ends_with(".html") {
                compare_text(&key, &layout(text), &layout(got))?
            } else {
                compare_text(&key, &normalize(text), &normalize(got))?
            }
        } else if &value != actual {
            return Err(format!("changed file type: {key}"));
        }
    }
    Ok(true)
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--fixed-clock") {
        std::process::exit(mcms_cli::run_with_clock(
            std::env::args().skip(2).collect(),
            || "2026-01-02T03:04:05.678Z".parse().unwrap(),
        ))
    }
    if std::env::var_os("CARGO").is_none()
        && std::env::var_os("PATH").is_none()
        && std::env::var_os("HOME").is_some()
    {
        fake_docs();
        return;
    }
    check_windows_paths();
    let exe =
        std::env::var("MCMS_TEST_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_microcms").into());
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/contract.json")).unwrap();
    let mut injected = cases[0].clone();
    injected["status"] = json!(123);
    assert!(replay(&injected, &exe).unwrap_err().starts_with("status "));
    injected = cases[0].clone();
    injected["after"].as_object_mut().unwrap().clear();
    assert!(
        replay(&injected, &exe)
            .unwrap_err()
            .starts_with("changed files")
    );
    let mut failures = vec![];
    let mut skipped = 0;
    for (i, c) in cases.iter().enumerate() {
        match replay(c, &exe) {
            Ok(true) => {}
            Ok(false) => skipped += 1,
            Err(e) => failures.push(format!("case #{i} {}: {e}", c["test"]["name"])),
        }
    }
    eprintln!(
        "{} of {} archived calls passed, {skipped} skipped",
        cases.len() - failures.len() - skipped,
        cases.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
