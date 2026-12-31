//! The installed CLI's real transport, constrained to two isolated loopback APIs.
//! Read the entire request before injecting failures, just as a server may commit
//! a mutation before its response is lost.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

mod common;

const KEY: &str = "test-loopback-only-key";
const MEDIA: &[u8] = b"\x89PNG\r\n\x1a\n\x00\xff";
const PAYLOAD: &str = r#"{"title":"新しい記事"}"#;
const SCHEMA: &str = r#"{"name":"Notes","endpoint":"notes","type":"list","apiFields":[{"fieldId":"title","name":"Title","kind":"text","required":true}],"customFields":[]}"#;

fn command(home: &std::path::Path) -> Command {
    let mut cmd = common::isolated(env!("CARGO_BIN_EXE_microcms"), home);
    cmd.env("MICROCMS_SERVICE_DOMAIN", "mock")
        .env("MICROCMS_API_KEY", KEY)
        .args(["--retry-max-delay", "100", "--json"]);
    cmd
}

#[derive(Debug)]
struct Request {
    role: &'static str,
    method: String,
    path: String,
    kind: String,
    body: Vec<u8>,
}

impl Request {
    fn read(role: &'static str, stream: &TcpStream) -> Self {
        // macOS inherits O_NONBLOCK from the listening socket.
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap().to_owned();
        let path = parts.next().unwrap().to_owned();
        assert!(!path.contains(KEY));
        let mut credential_count = 0;
        let mut length = 0;
        let mut kind = String::new();
        for line in reader.by_ref().lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.parse().unwrap(),
                "content-type" => kind = value.to_owned(),
                "x-microcms-api-key" => {
                    credential_count += 1;
                    assert!(value == KEY, "credential did not match synthetic test key");
                }
                "idempotency-key" | "x-idempotency-key" => panic!("unrequested write replay key"),
                _ => assert!(!value.contains(KEY)),
            }
        }
        assert_eq!(credential_count, 1);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        assert!(!String::from_utf8_lossy(&body).contains(KEY));
        Self {
            role,
            method,
            path,
            kind,
            body,
        }
    }
}

#[derive(Clone, Copy)]
enum Reply {
    Status(u16),
    /// What microCMS sends after deleting content: 202 with plain text.
    Accepted,
    Drop,
    Truncate,
    Timeout,
    Redirect,
    InvalidBody(&'static str),
    EchoKey,
    EchoRequestId,
    Media,
}

impl Reply {
    fn send(self, mut stream: TcpStream, req: &Request, redirect: &str, held: &mut Vec<TcpStream>) {
        let (status, extra, body) = match self {
            Self::Drop => return,
            Self::Timeout => {
                held.push(stream);
                return;
            }
            Self::Truncate => {
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\nConnection: close\r\n\r\n{\"id\":").unwrap();
                return;
            }
            Self::Redirect => (
                307,
                format!("Location: {redirect}/unexpected\r\n"),
                "{}".to_owned(),
            ),
            Self::Accepted => (202, String::new(), "Accepted".into()),
            Self::InvalidBody(body) => (200, String::new(), body.into()),
            Self::EchoKey => (
                400,
                String::new(),
                json!({"errors":[{"message":format!("key={KEY}"),(format!("ref-{KEY}")):"bad"}]})
                    .to_string(),
            ),
            Self::Media => (
                200,
                String::new(),
                json!({"media":[{"url":"https://example.invalid/a.png"}],"totalCount":1})
                    .to_string(),
            ),
            Self::EchoRequestId => (200, String::new(), "{}".into()),
            Self::Status(code) => {
                let extra = if code == 429 {
                    "Retry-After: 0\r\n"
                } else {
                    ""
                };
                let body = match code {
                    204 => "",
                    200 if req.path.starts_with("/api/v1/apis/") => SCHEMA,
                    200 | 201 => r#"{"id":"posted"}"#,
                    _ => r#"{"message":"denied"}"#,
                };
                (code, extra.into(), body.into())
            }
        };
        let request_id = if matches!(self, Self::EchoRequestId) {
            KEY
        } else {
            "req-1"
        };
        write!(stream,"HTTP/1.1 {status} Mock\r\nConnection: close\r\nContent-Length: {}\r\nContent-Type: application/json\r\nX-Request-Id: {request_id}\r\n{extra}\r\n{body}",body.len()).unwrap();
    }
}

struct Run {
    json: Value,
    requests: Vec<Request>,
    stderr: String,
}

fn run(args: &[&str], replies: &[Reply], exit: i32) -> Run {
    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    fs::write(home.join("item.json"), PAYLOAD).unwrap();
    fs::write(home.join("api.json"), SCHEMA).unwrap();
    fs::write(home.join("image.png"), MEDIA).unwrap();
    let content = TcpListener::bind("127.0.0.1:0").unwrap();
    let management = TcpListener::bind("127.0.0.1:0").unwrap();
    let sink = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = |listener: &TcpListener| format!("http://{}", listener.local_addr().unwrap());
    let mut cmd = command(home);
    cmd.env("MICROCMS_CONTENT_API_BASE_URL", origin(&content))
        .env("MICROCMS_MANAGEMENT_API_BASE_URL", origin(&management))
        .args(args);
    let sockets = [
        ("content", &content),
        ("management", &management),
        ("unexpected", &sink),
    ];
    for (_, listener) in sockets {
        listener.set_nonblocking(true).unwrap();
    }
    let finished = AtomicBool::new(false);
    let mut requests = vec![];
    let output = thread::scope(|scope| {
        scope.spawn(|| {
            // Keep timed-out connections alive, but do not block the other API.
            let mut held = vec![];
            while !finished.load(Ordering::Acquire) {
                for (role, listener) in sockets {
                    if let Ok((stream, _)) = listener.accept() {
                        let request = Request::read(role, &stream);
                        let reply = replies
                            .get(requests.len())
                            .copied()
                            .unwrap_or(Reply::Status(500));
                        reply.send(stream, &request, &origin(&sink), &mut held);
                        requests.push(request);
                    }
                }
                thread::sleep(Duration::from_millis(1));
            }
        });
        let output = cmd.output();
        finished.store(true, Ordering::Release);
        output.unwrap()
    });
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        !stdout.contains(KEY) && !stderr.contains(KEY),
        "test key leaked to a stream"
    );
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{args:?} {stdout} {stderr}"
    );
    assert_eq!(requests.len(), replies.len(), "{args:?}: {requests:?}");
    assert!(requests.iter().all(|r| r.role != "unexpected"));
    if !args.contains(&"--execute") {
        assert!(requests.iter().all(|r| r.method == "GET"))
    }
    let text = if exit == 0 {
        stdout.as_str()
    } else {
        stderr.as_str()
    };
    let json: Value = serde_json::from_str(text).unwrap();
    assert_eq!(json["ok"], exit == 0);
    if exit == 0 && !requests.is_empty() {
        let expected = if matches!(replies.last(), Some(Reply::EchoRequestId)) {
            "[redacted]"
        } else {
            "req-1"
        };
        assert_eq!(json["meta"]["requestId"], expected)
    }
    Run {
        json,
        requests,
        stderr,
    }
}

const OK: Reply = Reply::Status(200);
const CREATE: &[&str] = &["content", "create", "notes", "--file", "item.json"];

fn execute(args: &[&str], replies: &[Reply], exit: i32) -> Run {
    let mut call = args.to_vec();
    call.push("--execute");
    run(&call, replies, exit)
}

fn preview(args: &[&str], schema_read: bool) {
    let default = run(args, if schema_read { &[OK] } else { &[] }, 0);
    assert_eq!(default.json["data"]["dryRun"], true);
    assert_eq!(default.json["data"]["requiresExecute"], true);

    let mut preview = args.to_vec();
    preview.push("--dry-run");
    let out = run(&preview, if schema_read { &[OK] } else { &[] }, 0);
    assert_eq!(out.json["data"]["dryRun"], true);
    if schema_read {
        assert_eq!(out.requests[0].role, "management");
        assert_eq!(out.requests[0].path, "/api/v1/apis/notes");
    }
}

#[test]
fn reads_use_the_right_api_and_escape_each_path_and_query_component() {
    let cases: &[(&[&str], &str, &str)] = &[
        (
            &[
                "content", "list", "notes", "--limit", "1", "--offset", "0", "--q", "日本 +",
            ],
            "content",
            "/api/v1/notes?limit=1&offset=0&q=%E6%97%A5%E6%9C%AC+%2B",
        ),
        (
            &["content", "get", "notes", "a/b?#", "--draft-key", "x&y"],
            "content",
            "/api/v1/notes/a%2Fb%3F%23?draftKey=x%26y",
        ),
        (&["api", "list"], "management", "/api/v1/apis"),
        (
            &["api", "info", "notes"],
            "management",
            "/api/v1/apis/notes",
        ),
        (
            &[
                "content", "meta", "list", "notes", "--offset", "2", "--limit", "3",
            ],
            "management",
            "/api/v1/contents/notes?limit=3&offset=2",
        ),
        (
            &["content", "meta", "get", "notes", "a b"],
            "management",
            "/api/v1/contents/notes/a%20b",
        ),
        (
            &["member", "get", "m/1"],
            "management",
            "/api/v1/members/m%2F1",
        ),
        (
            &[
                "media",
                "list",
                "--limit",
                "2",
                "--image-only",
                "--file-name",
                "a b",
                "--token",
                "x=",
            ],
            "management",
            "/api/v2/media?limit=2&imageOnly=true&fileName=a+b&token=x%3D",
        ),
    ];
    for &(args, role, path) in cases {
        let result = run(args, &[OK], 0);
        let req = &result.requests[0];
        assert_eq!(
            (req.role, req.method.as_str(), req.path.as_str()),
            (role, "GET", path)
        );
        assert_eq!(req.kind, "application/json");
        assert!(req.body.is_empty());
    }
}

#[test]
fn write_routes_bodies_and_charge_opt_in() {
    let cases: &[(&[&str], &str, &str, &str, &str)] = &[
        (
            &["api", "create", "--file", "api.json"],
            "management",
            "POST",
            "/api/v1/apis",
            SCHEMA,
        ),
        (
            &[
                "api",
                "create",
                "--file",
                "api.json",
                "--allow-additional-charge",
            ],
            "management",
            "POST",
            "/api/v1/apis?allowAdditionalCharge=true",
            SCHEMA,
        ),
        (CREATE, "content", "POST", "/api/v1/notes", PAYLOAD),
        (
            &["content", "update", "notes", "a/b", "--file", "item.json"],
            "content",
            "PATCH",
            "/api/v1/notes/a%2Fb",
            PAYLOAD,
        ),
        (
            &["content", "delete", "notes", "a/b"],
            "content",
            "DELETE",
            "/api/v1/notes/a%2Fb",
            "",
        ),
        (
            &[
                "content",
                "created-by",
                "set",
                "notes",
                "a/b",
                "--member",
                "a user",
            ],
            "management",
            "PATCH",
            "/api/v1/contents/notes/a%2Fb/createdBy",
            r#"{"createdBy":"a user"}"#,
        ),
        (
            &[
                "content", "status", "set", "notes", "a/b", "--status", "draft",
            ],
            "management",
            "PATCH",
            "/api/v1/contents/notes/a%2Fb/status",
            r#"{"status":["DRAFT"]}"#,
        ),
        (
            &["media", "delete", "--url", "https://img.invalid/a.png?x=y"],
            "management",
            "DELETE",
            "/api/v2/media?url=https%3A%2F%2Fimg.invalid%2Fa.png%3Fx%3Dy",
            "",
        ),
    ];
    for &(args, role, method, path, body) in cases {
        let schema_read = role == "content" && method != "DELETE";
        preview(args, schema_read);
        let mut replies = vec![];
        if schema_read {
            replies.push(OK)
        }
        replies.push(match (role, method) {
            ("content", "DELETE") => Reply::Accepted,
            (_, "POST") => Reply::Status(201),
            _ => OK,
        });
        let result = execute(args, &replies, 0);
        let req = result.requests.last().unwrap();
        assert_eq!(
            (req.role, req.method.as_str(), req.path.as_str()),
            (role, method, path)
        );
        assert_eq!(req.kind, "application/json");
        if body.is_empty() {
            assert!(req.body.is_empty())
        } else {
            assert_eq!(
                serde_json::from_slice::<Value>(&req.body).unwrap(),
                serde_json::from_str::<Value>(body).unwrap()
            );
        }
        if role == "content" && method == "DELETE" {
            assert_eq!(result.json["data"], json!({"id":"a/b","deleted":true}));
        }
    }
}

#[test]
fn multipart_upload_preserves_name_type_and_binary_bytes() {
    let args = &["media", "upload", "image.png"];
    preview(args, false);
    let result = execute(args, &[OK], 0);
    let req = &result.requests[0];
    assert_eq!(
        (req.role, req.method.as_str(), req.path.as_str()),
        ("management", "POST", "/api/v1/media")
    );
    let boundary = req
        .kind
        .strip_prefix("multipart/form-data; boundary=")
        .unwrap();
    assert!(!boundary.is_empty());
    let header = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\n"
    );
    let footer = format!("\r\n--{boundary}--\r\n");
    assert_eq!(
        req.body,
        [header.as_bytes(), MEDIA, footer.as_bytes()].concat()
    );
}

#[test]
fn read_retry_and_retry_after_diagnostics() {
    let args = &["content", "get", "notes", "a"];
    let silent = run(args, &[Reply::Status(429), OK], 0);
    assert!(silent.stderr.is_empty());
    let verbose = run(
        &["content", "get", "notes", "a", "--verbose"],
        &[Reply::Status(429), OK],
        0,
    );
    assert!(verbose.stderr.is_empty());
    let exhausted = run(args, &[Reply::Status(503); 3], 5);
    let error = &exhausted.json["error"];
    assert_eq!(error["outcome"], "failed");
    assert_eq!(error["safeToRepeat"], true);
    assert_eq!(
        error["details"]["retry"],
        json!({"attempts":3,"retriesUsed":2,"maxAttempts":3,"policy":{"allowed":true,"reason":"safe_method"}})
    );
    let timed_out = run(
        &["member", "get", "id", "--timeout", "300", "--retry", "0"],
        &[Reply::Timeout],
        5,
    );
    assert_eq!(timed_out.json["error"]["code"], "NETWORK_ERROR");
    assert_eq!(timed_out.json["error"]["safeToRepeat"], true);
}

const UPDATE: &[&str] = &["api", "update", "notes", "--file", "api.json"];
const APIS: Reply =
    Reply::InvalidBody(r#"{"apis":[{"name":"Old notes","endpoint":"notes","type":"list"}]}"#);
const SAME_APIS: Reply =
    Reply::InvalidBody(r#"{"apis":[{"name":"Notes","endpoint":"notes","type":"list"}]}"#);
const EMPTY: Reply = Reply::InvalidBody(r#"{"contents":[],"totalCount":0,"offset":0,"limit":1}"#);
const DRAFT: Reply = Reply::InvalidBody(
    r#"{"contents":[{"id":"a","status":["DRAFT"]}],"totalCount":1,"offset":0,"limit":1}"#,
);

#[test]
fn api_update_previews_the_change_and_sends_the_whole_definition_once() {
    let out = run(UPDATE, &[OK, APIS, EMPTY], 0);
    let paths: Vec<_> = out.requests.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/api/v1/apis/notes",
            "/api/v1/apis",
            "/api/v1/contents/notes?limit=1"
        ]
    );
    let data = &out.json["data"];
    assert_eq!(data["dryRun"], true);
    assert_eq!(data["contentCheck"], "empty");
    assert_eq!(data["hasChanges"], true);
    assert_eq!(
        data["changes"]["settings"],
        json!([{"key":"name","before":"Old notes","after":"Notes"}])
    );
    assert_eq!(data["payload"].to_string(), SCHEMA);

    let mut rename = UPDATE.to_vec();
    rename.extend(["--new-endpoint", "memos"]);
    let out = execute(&rename, &[OK, APIS, EMPTY, OK], 0);
    let sent = &out.requests[3];
    assert_eq!(
        (sent.role, sent.method.as_str(), sent.path.as_str()),
        ("management", "PUT", "/api/v1/apis/notes")
    );
    let body: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(body["endpoint"], "memos");
    assert_eq!(body["customFields"], json!([]));
    let data = &out.json["data"];
    assert_eq!(data["updated"], true);
    assert_eq!(data["endpoint"], "memos");
    assert_eq!(data["previous"]["endpoint"], "notes");
    assert_eq!(data["previous"]["name"], "Old notes");
}

#[test]
fn api_update_stops_before_a_change_that_is_refused_or_not_needed() {
    let out = execute(UPDATE, &[OK, SAME_APIS, EMPTY], 0);
    assert_eq!(out.json["data"]["updated"], false);

    let out = execute(UPDATE, &[OK, APIS, DRAFT], 2);
    assert_eq!(out.json["error"]["outcome"], "not-started");
    assert_eq!(
        out.json["error"]["details"]["changes"]["settings"][0]["key"],
        "name"
    );

    // The key may lack the permission to list content. microCMS then decides.
    let out = run(UPDATE, &[OK, APIS, Reply::Status(403)], 0);
    assert_eq!(out.json["data"]["contentCheck"], "unknown");

    // An API that the list does not name has no known type to compare with.
    execute(UPDATE, &[OK, Reply::InvalidBody(r#"{"apis":[]}"#)], 2);
}

#[test]
fn a_failed_api_update_explains_itself_and_keeps_the_previous_definition() {
    for reply in [Reply::Drop, Reply::Status(500), Reply::InvalidBody("ok")] {
        let exit = if matches!(reply, Reply::InvalidBody(_)) {
            1
        } else {
            5
        };
        let out = execute(UPDATE, &[OK, APIS, EMPTY, reply], exit);
        let error = &out.json["error"];
        assert_eq!(error["outcome"], "unknown");
        assert_eq!(error["safeToRepeat"], false);
        assert_eq!(error["details"]["previous"]["name"], "Old notes");
    }
    for (status, exit) in [(400, 1), (403, 4), (409, 6)] {
        let out = execute(UPDATE, &[OK, APIS, EMPTY, Reply::Status(status)], exit);
        let error = &out.json["error"];
        assert_eq!(error["outcome"], "failed");
        assert_eq!(error["details"]["message"], "denied");
        assert_eq!(error["details"].get("previous"), None);
    }
}

#[test]
fn ambiguous_commits_are_never_automatically_replayed() {
    for (reply, exit) in [
        (Reply::Drop, 5),
        (Reply::Truncate, 5),
        (Reply::Status(500), 5),
        (Reply::Timeout, 5),
        (Reply::Redirect, 1),
    ] {
        preview(CREATE, true);
        let mut args = CREATE.to_vec();
        args.extend(["--timeout", "350"]);
        let out = execute(&args, &[OK, reply], exit);
        assert_eq!(out.requests[0].method, "GET");
        assert_eq!(out.requests[1].method, "POST");
        assert_eq!(out.requests[1].body, PAYLOAD.as_bytes());
        let error = &out.json["error"];
        assert_eq!(error["outcome"], "unknown");
        assert_eq!(error["safeToRepeat"], false);
        if let Some(retry) = error["details"].get("retry") {
            assert_eq!(
                *retry,
                json!({"attempts":1,"retriesUsed":0,"maxAttempts":1,"policy":{"allowed":false,"reason":"unsafe_method"}})
            );
        }
    }
    preview(CREATE, true);
    let conflict = execute(CREATE, &[OK, Reply::Status(409)], 6);
    assert_eq!(conflict.json["error"]["outcome"], "failed");
    assert_eq!(conflict.json["error"]["safeToRepeat"], false);
    assert_eq!(
        conflict.json["error"]["nextAction"]["code"],
        "resolve-conflict"
    );
}

#[test]
fn secrets_stay_out_of_logs_and_redirects() {
    let read = &["member", "get", "m"];
    run(read, &[Reply::Redirect], 1);
    let ok = run(read, &[Reply::EchoRequestId], 0);
    assert_eq!(ok.json["meta"]["requestId"], "[redacted]");
    let body = run(read, &[Reply::EchoKey], 1);
    assert_eq!(
        body.json["error"]["details"]["errors"][0]["message"],
        "key=[redacted]"
    );
    let args = &[
        "media",
        "delete",
        "--url",
        "https://img.invalid/a.png?token=hidden",
        "--verbose",
    ];
    preview(args, false);
    let out = execute(args, &[Reply::Status(500)], 5);
    assert_eq!(out.json["error"]["nextAction"]["code"], "verify-state");
    assert!(!out.stderr.contains("hidden"));
    assert!(!out.stderr.contains("img.invalid"));
}

#[test]
fn rejects_untrusted_origins_before_dispatch() {
    for (key, args) in [
        (
            "MICROCMS_CONTENT_API_BASE_URL",
            vec!["content", "list", "notes"],
        ),
        ("MICROCMS_MANAGEMENT_API_BASE_URL", vec!["api", "list"]),
    ] {
        for origin in [
            "bad URL",
            "http://example.invalid",
            "https://microcms.io.example.invalid",
            "https://other.microcms.io",
            "https://other.microcms-management.io",
            "http://u:p@127.0.0.1:1",
        ] {
            let root = tempfile::tempdir().unwrap();
            let output = command(root.path())
                .env(key, origin)
                .args(&args)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2));
            assert!(output.stdout.is_empty());
            let error: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(error["ok"], false);
            assert_eq!(error["error"]["code"], "INVALID_INPUT");
            assert!(error["error"]["message"].as_str().unwrap().contains(key));
            assert!(!error.to_string().contains(KEY));
        }
    }
}

#[test]
fn store_is_selected_at_runtime() {
    let home = tempfile::tempdir().unwrap();
    for (path, records, count) in [
        ("one.json", json!({"a":{}}), 1),
        ("two.json", json!({"a":{},"b":{}}), 2),
    ] {
        let file = home.path().join(path);
        fs::write(&file, json!({"endpoints":{"notes":records}}).to_string()).unwrap();
        let output = command(home.path())
            .env("MICROCMS_CONTENT_MOCK_FILE", file)
            .args(["content", "list", "notes"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0));
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["ok"], true);
        assert_eq!(response["data"]["totalCount"], count);
    }
}

#[test]
fn incomplete_media_scans_never_mark_an_asset_safe_to_delete() {
    let result = run(
        &["media", "unused", "--endpoints", "posts,news"],
        &[Reply::Media, OK, Reply::Status(403)],
        0,
    );
    let data = &result.json["data"];
    assert_eq!(data["scope"]["complete"], false);
    assert_eq!(data["summary"]["unknown"], 1);
    assert_eq!(data["summary"]["unreferenced"], 0);
    assert_eq!(data["unreferencedCandidates"][0]["status"], "unknown");
}

#[test]
fn unexpected_success_bodies_are_not_accepted_as_content_or_replayed() {
    for invalid in ["", "{", "null", "<html>private text</html>"] {
        let response = Reply::InvalidBody(invalid);
        let failed = execute(CREATE, &[OK, response], 1);
        assert_eq!(failed.json["error"]["outcome"], "unknown");
        assert_eq!(failed.json["error"]["safeToRepeat"], false);
        assert!(!failed.stderr.contains("private text"));
        let read = run(&["content", "get", "notes", "a"], &[response], 1);
        assert_eq!(read.json["error"]["safeToRepeat"], true);
    }
}

#[test]
fn a_deletion_succeeds_whatever_text_comes_with_it() {
    let args = &["content", "delete", "notes", "a"];
    for reply in [Reply::Accepted, Reply::Status(204)] {
        let deleted = execute(args, &[reply], 0);
        assert_eq!(deleted.json["data"], json!({"id":"a","deleted":true}));
        assert_eq!(deleted.json["meta"]["requestId"], "req-1");
    }
    // An answer in JSON is passed on, as it is for every other request.
    let deleted = execute(args, &[Reply::Status(202)], 0);
    assert_eq!(
        deleted.json["data"],
        json!({"id":"a","deleted":true,"message":"denied"})
    );
    // Only a deletion may succeed without a body that names the record.
    let created = execute(CREATE, &[OK, Reply::Accepted], 1);
    assert_eq!(created.json["error"]["outcome"], "unknown");
    // A deletion of media is accepted the same way.
    let media = &["media", "delete", "--url", "https://img.invalid/a.png"];
    assert_eq!(
        execute(media, &[Reply::Accepted], 0).json["data"],
        json!({})
    );
    assert_eq!(
        execute(media, &[Reply::Status(202)], 0).json["data"],
        json!({"message":"denied"})
    );
    assert_eq!(
        execute(media, &[OK], 0).json["data"],
        json!({"id":"posted"})
    );
}

#[test]
fn a_bulk_run_continues_after_a_deletion() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("bulk.json");
    let operations = json!({"operations":[
        {"action":"delete","endpoint":"notes","id":"a"},
        {"action":"delete","endpoint":"notes","id":"b"},
    ]});
    fs::write(&file, operations.to_string()).unwrap();
    let args = &["content", "bulk", "--file", file.to_str().unwrap()];
    let bulk = execute(args, &[Reply::Accepted, Reply::Accepted], 0);
    let paths: Vec<_> = bulk.requests.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["/api/v1/notes/a", "/api/v1/notes/b"]);
}
