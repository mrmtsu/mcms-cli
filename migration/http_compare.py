"""Compare isolated TS and Rust requests on loopback; no external endpoints.

python3 migration/http_compare.py /tmp/baseline/dist/cli.js target/release/microcms
"""
import argparse
from contextlib import ExitStack, contextmanager
from email.parser import BytesParser
from email.policy import default as mail_policy
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import socket
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread
from time import sleep
from urllib.parse import parse_qs, urlsplit

KEY = "fake-key-for-loopback-test"
IMAGE = b"\x89PNG\r\n\x1a\n\x00\x01\x02\x03\xff"
SCHEMA = {
    "name": "Notes", "endpoint": "notes", "type": "list",
    "apiFields": [{"fieldId": "title", "name": "Title", "kind": "text", "required": True}],
    "customFields": [],
}
PAYLOAD = {"title": "文字列 & spaces + %"}
WRITE_CASES = (
    (["api", "create", "--file", "api.json", "--allow-additional-charge"], "POST", "management"),
    (["content", "create", "notes", "--file", "item.json"], "POST", "content"),
    (["content", "update", "notes", "a/b", "--file", "item.json"], "PATCH", "content"),
    (["content", "delete", "notes", "a/b"], "DELETE", "content"),
    (["content", "import", "notes", "--file", "items.json"], "POST", "content"),
    (["content", "bulk", "--file", "batch.json", "--validate-payload"], "POST", "content"),
    (["content", "status", "set", "notes", "a/b", "--status", "draft"], "PATCH", "management"),
    (["content", "created-by", "set", "notes", "a/b", "--member", "m/a"], "PATCH", "management"),
    (["media", "upload", "file.png"], "POST", "management"),
    (["media", "delete", "--url", "https://images.example.invalid/画像.png?q=1&a=b"], "DELETE", "management"),
)
READ_CASES = (
    (["member", "get", "人/1 ?#"], "management"),
    (["content", "meta", "list", "notes", "--limit", "2", "--offset", "3"], "management"),
    (["content", "meta", "get", "notes", "a/b"], "management"),
    (["api", "list"], "management"),
    (["api", "info", "notes"], "management"),
    (["media", "list", "--limit", "5", "--image-only", "--file-name", "a b.png", "--token", "a+b="], "management"),
    (["content", "get", "notes", "f/?# %", "--draft-key", "x+y&z"], "content"),
    (["content", "list", "notes", "--limit", "1", "--offset", "0", "--all", "--q", "語 +",
      "--filters", "title[contains]日 &月", "--fields", "id,title", "--ids", "1,2",
      "--orders", "-updatedAt", "--depth", "1", "--draft-key", "key?"], "content"),
)


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def multipart(content_type, body):
    # Check the boundary actually delimits the body. The clients generate
    # different random boundaries and part header order.
    message = BytesParser(policy=mail_policy).parsebytes(
        b"Content-Type: " + content_type.encode() + b"\r\n\r\n" + body
    )
    boundary = message.get_boundary()
    require(boundary and re.fullmatch("[A-Za-z0-9_-]{8,70}", boundary), "invalid boundary")
    require(body.startswith(b"--" + boundary.encode() + b"\r\n"), "invalid form prefix")
    require(body.rstrip(b"\r\n").endswith(b"--" + boundary.encode() + b"--"), "invalid form suffix")
    parts = [
        (p.get_content_disposition(), p.get_param("name", header="Content-Disposition"),
         p.get_filename(), p.get_content_type(), p.get_payload(decode=True))
        for p in message.iter_parts()
    ]
    require(parts == [("form-data", "file", "file.png", "image/png", IMAGE)], "bad file part")
    return parts


def capture(handler):
    headers = handler.headers
    body = handler.rfile.read(int(headers.get("Content-Length", "0")))
    require(KEY.encode() not in body and KEY not in handler.path, "key in body or URL")
    key_matches = headers.get_all("X-MICROCMS-API-KEY", []) == [KEY]
    if handler.server.role != "sink":
        require(key_matches, "missing or duplicate credential header")
    kind = headers.get("Content-Type", "")
    if kind.startswith("multipart/form-data;"):
        body = multipart(kind, body)
        kind = "multipart/form-data"
    else:
        require(kind == "application/json", "bad content type")
        if body:
            # Validate and compare JSON wire bytes, including order and escapes.
            json.loads(body)
    # Exclude client-controlled transport headers, e.g. undici's UA and language.
    ignored = {"host", "content-type", "x-microcms-api-key", "connection", "accept-encoding",
               "user-agent", "accept-language", "sec-fetch-mode", "content-length"}
    other = sorted((k.lower(), v) for k, v in headers.items() if k.lower() not in ignored)
    require(all(KEY not in value for _, value in other), "credential in unrelated header")
    return (handler.server.role, handler.command, handler.path, key_matches, kind, other, body)


class LocalHandler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        state = self.server.state
        try:
            request = capture(self)
            state["requests"].append(request)
            self.respond(state)
        except (ConnectionResetError, BrokenPipeError):
            pass
        except Exception as exc:
            state["error"] = exc

    do_POST = do_PATCH = do_DELETE = do_GET

    def respond(self, state):
        mode = state["mode"]
        status, payload = 200, {"id": "x"}
        parsed = urlsplit(self.path)
        query = parse_qs(parsed.query)
        if self.server.role == "sink":
            payload = {"id": "redirected"}
        elif self.command == "GET" and parsed.path == "/api/v1/apis/notes":
            payload = SCHEMA
        elif mode == "redirect":
            status = 307
        elif mode == "timeout":
            sleep(0.7)
        elif mode == "drop":
            # Body fully received before close, representing an ambiguous commit.
            self.connection.shutdown(socket.SHUT_RDWR)
            self.close_connection = True
            return
        elif mode == "truncate":
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", "20")
            self.end_headers()
            self.wfile.write(b'{"id":')
            self.close_connection = True
            return
        elif mode == "retry" and len(state["requests"]) == 1:
            status = 429
        elif isinstance(mode, int) and (self.command != "GET" or state["read"]):
            status = mode
        elif parsed.path == "/api/v1/notes" and self.command == "GET":
            offset = int(query.get("offset", ["0"])[0])
            payload = {"contents": [{"id": str(offset)}], "totalCount": 2}
        elif self.command == "DELETE":
            status, payload = 204, None
        if status >= 400:
            payload = {"message": "simulated error"}
        raw = b"" if payload is None else json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("X-Request-Id", "loopback-request")
        if status == 307:
            self.send_header("Location", state["sink"] + "/redirected")
        if status == 429:
            self.send_header("Retry-After", "0")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)


@contextmanager
def server(role):
    with ThreadingHTTPServer(("127.0.0.1", 0), LocalHandler) as http:
        http.role = role
        worker = Thread(target=http.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True)
        worker.start()
        try:
            yield http
        finally:
            http.shutdown()
            worker.join()


def origin(http):
    return "http://127.0.0.1:" + str(http.server_port)


def run(servers, binary, args, mode="ok", read=False):
    state = {"mode": mode, "read": read, "requests": [], "sink": origin(servers["sink"])}
    for http in servers.values():
        http.state = state
    with TemporaryDirectory() as tmp:
        home = Path(tmp)
        env = {key: os.environ[key] for key in ("SystemRoot",) if key in os.environ}
        env.update(HOME=tmp, USERPROFILE=tmp, MICROCMS_CLI_CONFIG_HOME=tmp,
                   MCMS_CLI_SECURITY_COMMAND=str(home / "no-security"),
                   MICROCMS_SERVICE_DOMAIN="mock", MICROCMS_API_KEY=KEY,
                   MICROCMS_CONTENT_API_BASE_URL=origin(servers["content"]),
                   MICROCMS_MANAGEMENT_API_BASE_URL=origin(servers["management"]))
        for name, value in (
            ("api.json", SCHEMA), ("item.json", PAYLOAD), ("items.json", [PAYLOAD]),
            ("batch.json", {"operations": [{"action": "create", "endpoint": "notes", "payload": PAYLOAD}]}),
        ):
            (home / name).write_bytes(json.dumps(value).encode())
        (home / "file.png").write_bytes(IMAGE)
        before = {p.relative_to(home): p.read_bytes() for p in home.rglob("*") if p.is_file()}
        flags = ["--json", "--retry-max-delay", "100"]
        if mode == "timeout":
            flags += ["--timeout", "250", "--retry", "0"]
        proc = subprocess.run([*binary, *args, *flags], env=env, cwd=tmp, capture_output=True,
                              stdin=subprocess.DEVNULL, timeout=12, check=False)
        after = {p.relative_to(home): p.read_bytes() for p in home.rglob("*") if p.is_file()}
        require(before == after, "unexpected file change")
    if "error" in state:
        raise state["error"]
    require(KEY.encode() not in proc.stdout + proc.stderr, "test key leaked")
    stderr = proc.stderr
    if "--verbose" in args and mode == "retry":
        require(stderr == b"[retry] NETWORK_ERROR on attempt 1/3, retrying attempt 2 in 0ms\n",
                "unexpected retry diagnostic")
        stderr = b""
    if "--verbose" in args and mode == 500 and not read:
        # Diagnostic URLs must omit the query, particularly the full media URL.
        expected = ("[retry] skipped for DELETE " + origin(servers["management"])
                    + "/api/v2/media because request is not retry-safe "
                    + "(set an idempotency key to enable)\n").encode()
        require(stderr.startswith(expected), "unsanitized or unexpected write retry diagnostic")
        stderr = stderr[len(expected):]
    require(bool(proc.stdout) != bool(stderr), "unexpected output channels")
    raw = proc.stdout or stderr
    require(raw.endswith(b"\n"), "missing final newline")
    envelope = json.loads(raw)
    require(envelope["ok"] is bool(proc.stdout), "wrong JSON channel")
    return proc.returncode, envelope, state["requests"]


def compare(left, right, label):
    old_code, old_json, old_trace = left
    new_code, new_json, new_trace = right
    require(old_trace == new_trace, (label, "request difference", old_trace, new_trace))
    require(old_code == new_code, (label, "exit difference", old_code, new_code))
    require(json.dumps(old_json, sort_keys=True) == json.dumps(new_json, sort_keys=True),
            (label, "JSON difference", old_json, new_json))


def check_preview(result, label):
    code, envelope, trace = result
    require(code == 0 and envelope["ok"] is True and envelope["data"]["dryRun"] is True,
            (label, "dry-run failed", code, envelope))
    require(all(req[1] == "GET" for req in trace), "mutation during preview")


def check_write(result, args, method, destination, mode):
    code, envelope, trace = result
    writes = [(req[1], req[0]) for req in trace if req[1] != "GET"]
    require(writes == [(method, destination)], (args, mode, "extra or missing mutation", writes))
    bulk = args[:2] == ["content", "bulk"]
    if mode == "ok":
        require(code == 0 and envelope["ok"] is True, (args, "write failed", envelope))
        if bulk:
            require(envelope["data"]["succeeded"] == 1, "bulk operation failed")
        return
    require(envelope["ok"] is bulk, (args, mode, "bad error channel"))
    if mode not in {"drop", "truncate"}:
        expected = 1 if bulk else {403: 4, 500: 5, "timeout": 5}[mode]
        require(code == expected, (args, mode, "bad exit", code))
    else:
        require(code != 0, "disconnected write appeared successful")
    error = envelope["data"]["recovery"] if bulk else envelope["error"]
    if mode == 403:
        require(error["outcome"] == "failed" and error["safeToRepeat"] is True,
                (args, mode, "denial recovery", error))
    else:
        require(error["outcome"] == "unknown" and error["safeToRepeat"] is False,
                (args, mode, "unsafe write recovery", error))


def compare_reads(servers, binaries):
    count = 0
    for args, destination in READ_CASES:
        results = [run(servers, binary, args, read=True) for binary in binaries]
        compare(*results, args)
        code, envelope, trace = results[1]
        require(code == 0 and envelope["ok"] is True, (args, envelope))
        require(len(trace) == (2 if "--all" in args else 1), "pagination count")
        require(all(req[:2] == (destination, "GET") for req in trace), "wrong API")
        count += 1
    args = ["content", "get", "notes", "a"]
    for mode, expected, calls in (("retry", 0, 2), (429, 5, 3), (500, 5, 3),
                                  (401, 3, 1), (403, 4, 1), ("timeout", 5, 1),
                                  ("drop", 1, 1), ("truncate", 1, 1)):
        options = ["--verbose"] if mode in ("retry", "drop", "truncate", "timeout") else []
        results = [run(servers, binary, [*args, *options], mode, read=True) for binary in binaries]
        compare(*results, mode)
        code, envelope, trace = results[1]
        require(code == expected and envelope["ok"] is (expected == 0), (mode, envelope))
        require(len(trace) == calls, (mode, "read attempts"))
        count += 1
    return count


def compare_writes(servers, binaries):
    count = 0
    for args, method, destination in WRITE_CASES:
        modes = ["ok", 403, 500, "drop"]
        if args[:2] == ["content", "create"]:
            modes.extend(["timeout", "truncate"])
        for mode in modes:
            verbose = mode in ("timeout", "truncate", "drop") or (mode == 500 and args[0:2] == ["media", "delete"])
            argv = [*args, "--verbose"] if verbose else args
            previews = [run(servers, binary, [*argv, "--dry-run"]) for binary in binaries]
            compare(*previews, (args, "dry-run"))
            for result in previews:
                check_preview(result, args)
            writes = [run(servers, binary, argv, mode) for binary in binaries]
            for result in writes:
                check_write(result, args, method, destination, mode)
            compare(*writes, (args, mode))
            count += 1
    return count


def check_redirects(servers, binaries):
    # TS fetch follows redirects, forwarding its custom credential header.
    # Rust rejects them, so another origin never sees the key or the body.
    for args in (["content", "get", "notes", "a"], WRITE_CASES[1][0]):
        write = args[1] == "create"
        if write:
            for binary in binaries:
                check_preview(run(servers, binary, [*args, "--dry-run"]), args)
        old, new = [run(servers, binary, args, "redirect") for binary in binaries]
        old_code, old_envelope, old_trace = old
        code, envelope, trace = new
        require(old_code == 0 and old_envelope["ok"] is True, "unexpected TS redirect policy")
        require(old_trace[-1][0] == "sink" and old_trace[:-1] == trace, "unexpected redirect trace")
        require(code != 0 and envelope["ok"] is False, "Rust followed a redirect")
        require(all(req[0] != "sink" for req in trace), "Rust sent a cross-origin request")
        if write:
            error = envelope["error"]
            require(error["outcome"] == "unknown" and error["safeToRepeat"] is False,
                    "unconfirmed redirect must not be replayed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("legacy", type=Path)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    node = subprocess.check_output(["node", "-p", "process.execPath"], text=True).strip()
    binaries = [[node, args.legacy.resolve()], [args.binary.resolve()]]
    with ExitStack() as stack:
        servers = {role: stack.enter_context(server(role)) for role in ("content", "management", "sink")}
        reads = compare_reads(servers, binaries)
        writes = compare_writes(servers, binaries)
        check_redirects(servers, binaries)
    print(f"{reads} HTTP read cases, {writes} mutation cases with dry-runs, 2 redirect checks passed")


if __name__ == "__main__":
    main()
