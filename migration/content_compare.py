"""Optional differential and rollback checks against the isolated, built TS archive.

python3 migration/content_compare.py /tmp/baseline/dist/cli.js target/release/microcms
"""
import argparse
from datetime import datetime
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


FIXTURE = json.loads((Path(__file__).parent.parent / "tests/fixtures/content-managed.json").read_bytes())
KEY = "mock-not-a-credential"
# No remote writes. "push" previews unless --execute is supplied.
WRITES = {"create", "update", "delete", "status", "import", "bulk"}


def save(root, name, value):
    (root / name).write_bytes(json.dumps(value, ensure_ascii=False).encode())


def init(root, failures=()):
    save(root, "store.json", {**FIXTURE["store"], "failures": failures})
    save(root, "payload.json", {"title": "変更", "intent": "comparison"})
    save(root, "bad.json", {"unknown": True})
    save(root, "import.json", {"contents": [{"title": "one"}, {"title": "two"}]})
    save(root, "batch.json", {"operations": [
        {"endpoint": "notes", "payload": {"title": "new"}, "action": "create"},
        {"action": "delete", "id": "a", "endpoint": "notes"},
    ]})
    save(root, "bad-batch.json", {"operations": [
        {"action": "create", "endpoint": "notes"},
        {"action": "status", "endpoint": "notes", "id": "a", "status": "invalid"},
        {"action": "delete", "id": 5, "unknown": True},
    ]})


def files(root):
    entries = {}
    for path in root.rglob("*"):
        if not path.is_file():
            continue
        raw = path.read_bytes()
        if path.name in {"_manifest.json", "export.json"}:
            name = "pulledAt" if path.name == "_manifest.json" else "exportedAt"
            stamp = json.loads(raw)[name]
            if not re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z", stamp):
                raise AssertionError("invalid generated timestamp")
            datetime.strptime(stamp, "%Y-%m-%dT%H:%M:%S.%fZ")
            raw = raw.replace(stamp.encode(), b"<time>", 1)
        if KEY.encode() in raw:
            raise AssertionError("test key leaked into files")
        entries[path.relative_to(root)] = raw
    return entries


def invoke(binary, root, args, *, code=0, ok=True):
    env = {key: os.environ[key] for key in ("SystemRoot",) if key in os.environ}
    env.update(HOME=str(root), USERPROFILE=str(root),
               MICROCMS_CLI_CONFIG_HOME=str(root), MICROCMS_API_KEY=KEY,
               MCMS_CLI_SECURITY_COMMAND=str(root / "no-security"),
               MICROCMS_MANAGEMENT_API_BASE_URL="http://127.0.0.1:1",
               MICROCMS_CONTENT_API_BASE_URL="http://127.0.0.1:1",
               MICROCMS_CONTENT_MOCK_FILE=str(root / "store.json"),
               MICROCMS_SERVICE_DOMAIN="mock")
    result = subprocess.run([*binary, "content", *args, "--json"],
                            cwd=root, env=env, capture_output=True,
                            stdin=subprocess.DEVNULL, timeout=15, check=False)
    if KEY.encode() in result.stdout + result.stderr:
        raise AssertionError("test key leaked into output")
    if result.returncode != code:
        raise AssertionError((args, result.returncode, code))
    raw, other = (result.stdout, result.stderr) if ok else (result.stderr, result.stdout)
    if other or not raw.endswith(b"\n"):
        raise AssertionError((args, "unexpected output channel"))
    envelope = json.loads(raw)
    if envelope.get("ok") is not ok:
        raise AssertionError((args, "unexpected envelope"))
    # Object key order may vary. Keep number, boolean and null types distinct.
    return json.dumps(envelope, sort_keys=True), files(root)


def exercise(binary, root, args, failures, code, ok):
    init(root, failures)
    trace = []
    if args[0] in WRITES and "--dry-run" not in args:
        before = files(root)
        trace.append(invoke(binary, root, [*args, "--dry-run"]))
        if before != trace[-1][1]:
            raise AssertionError((args, "preview changed files"))
    trace.append(invoke(binary, root, args, code=code, ok=ok))
    return trace


def cases():
    for cmd in (
        ["list", "notes", "--all", "--limit", "1", "--offset", "1"],
        ["get", "notes", "b"],
        ["export", "notes", "--out", "export.json"],
        ["export", "notes", "--format", "csv", "--out", "export.csv"],
        ["export", "--all", "--format", "csv", "--out", "./backup//nested/"],
        ["pull", "notes", "--out", "managed"],
        ["pull", "notes", "--out", "./managed"],
        ["pull", "notes", "--out", "."],
        ["pull", "notes", "--ids", "b,a", "--out", "partial"],
    ):
        yield cmd, [], 0, True
    for cmd in (
        ["create", "notes", "--file", "bad.json", "--dry-run"],
        ["import", "notes", "--file", "bad.json", "--dry-run"],
        ["bulk", "--file", "bad-batch.json", "--dry-run", "--verbose"],
    ):
        yield cmd, [], 2, False
    for command, operation in (
        (["create", "notes", "--file", "payload.json"], "create"),
        (["update", "notes", "a", "--file", "payload.json"], "update"),
        (["delete", "notes", "b"], "delete"),
        (["status", "set", "notes", "a", "--status", "draft"], "status"),
        (["import", "notes", "--file", "import.json"], "create"),
        (["bulk", "--file", "batch.json", "--validate-payload"], "create"),
    ):
        yield command, [], 0, True
        for http, exit_code in [(403, 4), (409, 6), (500, 5)]:
            bulk = command[0] == "bulk"
            failure = {"operation": operation, "endpoint": "notes", "status": http}
            yield command, [failure], 1 if bulk else exit_code, bulk
    for args in ([], ["--verbose"]):
        failure = {"operation": "create", "skip": 1, "status": 500, "details": {"marker": "private"}}
        yield ["import", "notes", "--file", "import.json", *args], [failure], 5, False
        failure = {"operation": "delete", "status": 500, "details": {"marker": "private"}}
        yield ["bulk", "--file", "batch.json", *args], [failure], 1, True


def rollback(writer, reader):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        init(root)
        invoke(writer, root, ["pull", "notes", "--out", "managed"])
        record = "managed/notes/records/a.json"
        save(root, record, {"title": "cross-version", "intent": "comparison"})
        args = ["notes", "--dir", "managed", "--only-changed"]
        before = files(root)
        preview = invoke(reader, root, ["push", *args])
        if json.loads(preview[0])["data"]["totalRecords"] != 1 or files(root) != before:
            raise AssertionError("rollback preview did not find exactly one change")
        result = invoke(reader, root, ["push", *args, "--execute"])
        if json.loads(result[0])["data"]["execution"]["succeeded"] != 1:
            raise AssertionError("rollback failed")
        state = invoke(writer, root, ["verify", *args])
        if json.loads(state[0])["data"]["totalRecords"] != 0:
            raise AssertionError("manifest hashes changed across runtimes")
        remote = json.loads((root / "store.json").read_bytes())["endpoints"]["notes"]["a"]
        if remote["title"] != "cross-version" or remote["intent"] != ["comparison"]:
            raise AssertionError("unexpected write during rollback")


def managed(binary, root, action, failure):
    init(root)
    invoke(binary, root, ["pull", "notes", "--out", "managed"])
    record = "managed/notes/records/a.json"
    if action == "delete":
        (root / record).unlink()
        save(root, "managed/notes/deletions/a.json", {"delete": True})
    else:
        if action == "create":
            record = "managed/notes/records/local.json"
        save(root, record, {"title": "updated"})
    args = ["push", "notes", "--dir", "managed", "--only-changed"]
    before = files(root)
    preview = invoke(binary, root, args)
    if before != preview[1] or json.loads(preview[0])["data"]["totalRecords"] != 1:
        raise AssertionError("bad managed preview")
    # Inject only after a verified preview. For updates, the first GET during
    # --execute checks conflicts and the second GET is the actual read-back.
    if failure:
        store = json.loads((root / "store.json").read_bytes())
        store["failures"] = [failure]
        save(root, "store.json", store)
    code = {None: 0, 403: 4, 409: 6, 500: 5}[failure and failure["status"]]
    result = invoke(binary, root, [*args, "--execute"], code=code)
    execution = json.loads(result[0])["data"]["execution"]
    if execution["attempted"] != 1 or execution["failed"] != int(bool(failure)):
        raise AssertionError("unexpected managed execution")
    if failure and failure["status"] == 500:
        error = execution["results"][0]["error"]
        expected = "partial" if failure["operation"] == "get" else "unknown"
        if error["outcome"] != expected or error["safeToRepeat"] is not False:
            raise AssertionError("unsafe recovery")
        if expected == "partial" and error["details"]["landedOperation"]["action"] != action:
            raise AssertionError("missing landed operation")
    return preview, result


def managed_cases():
    for action in ("create", "update", "delete"):
        yield action, None
        for status in (403, 409, 500):
            yield action, {"operation": action, "status": status}
    yield "create", {"operation": "get", "contentId": "mock-created-11", "status": 500}
    yield "update", {"operation": "get", "contentId": "a", "skip": 1, "status": 500}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("legacy", type=Path)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    node = subprocess.check_output(["node", "-p", "process.execPath"], text=True).strip()
    legacy = [node, args.legacy.resolve()]
    rust = [args.binary.resolve()]
    count = 0
    for runner, scenarios in ((exercise, cases()), (managed, managed_cases())):
        for case in scenarios:
            with tempfile.TemporaryDirectory() as left, tempfile.TemporaryDirectory() as right:
                old = runner(legacy, Path(left), *case)
                new = runner(rust, Path(right), *case)
                if old != new:
                    raise AssertionError((case, "output or file mismatch"))
                count += 1
    rollback(legacy, rust)
    rollback(rust, legacy)
    print(f"{count} differential cases and both rollback directions passed")


if __name__ == "__main__":
    main()
