"""Cross-read keytar accounts, macOS security fallback and configuration in fake stores.

python3 migration/auth_compare.py /tmp/baseline/dist/cli.js target/debug/microcms
Requires POSIX and an isolated archive prepared with migration/prepare.py.
"""
import json
import os
from pathlib import Path
import pty
import select
import signal
import stat
import subprocess
import sys
import tempfile
import termios
import time

HERE = Path(__file__).resolve().parent
SECURITY = HERE.parent / "tests/fixtures/fake-security"
KEY = 'dummy-"quoted"\\key'


def check(condition, description):
    if not condition:
        raise AssertionError(description)


def environment(root, mode):
    return {
        "HOME": str(root),
        "MICROCMS_CLI_CONFIG_HOME": str(root),
        "MCMS_CLI_SECURITY_COMMAND": str(SECURITY if mode != "keytar" else root/"no-security"),
        "FAKE_MODE": mode,
        "FAKE_STORE": str(root),
        "FAKE_KEY": KEY,
        "FAKE_QUOTED": KEY.replace("\\", "\\\\").replace('"', '\\"'),
    }


def invoke(root, binary, args, mode="fallback", *, stdin="", tty=False, code=0, extra=None):
    env = environment(root, mode)
    env.update(extra or {})
    master, slave = pty.openpty() if tty else (None, None)
    try:
        result = subprocess.run([*binary, *args.split(), "--json"], cwd=root,
                                env=env, capture_output=True, timeout=10,
                                stdin=slave, input=None if tty else stdin.encode())
    finally:
        if tty:
            os.close(master)
            os.close(slave)
    check(result.returncode == code, f"{args}: exit {result.returncode}, expected {code}")
    raw, other = (result.stdout, result.stderr) if code == 0 else (result.stderr, result.stdout)
    check(b"dummy-" not in raw + other, f"{args}: secret in output")
    check(not other and raw.endswith(b"\n"), f"{args}: unexpected output stream")
    envelope = json.loads(raw)
    check(envelope.get("ok") is (code == 0), f"{args}: unexpected ok")
    return envelope


def files(root):
    values = {}
    for path in root.rglob("*"):
        if path.is_file():
            raw = path.read_bytes()
            check(b"dummy-" not in raw, "credential in file")
            values[str(path.relative_to(root))] = (stat.S_IMODE(path.stat().st_mode), raw)
    return values


def prompt(root, binary, mode):
    # Each child receives its own controlling terminal. Wait until echo is
    # actually disabled before sending the dummy credential.
    child, terminal = pty.fork()
    if child == 0:
        os.chdir(root)
        os.execve(binary[0], [*binary, "auth", "login", "--service-domain", "mock",
                              "--prompt", "--json"], environment(root, mode))
    output = b""
    sent = False
    status = None
    deadline = time.monotonic() + 10
    try:
        while time.monotonic() < deadline:
            if select.select([terminal], [], [], 0.02)[0]:
                try:
                    part = os.read(terminal, 8192)
                except OSError:
                    break
                if not part:
                    break
                output += part
            if not sent and b"API key: " in output and not termios.tcgetattr(terminal)[3] & termios.ECHO:
                os.write(terminal, KEY.encode() + b"\r")
                sent = True
        else:
            raise AssertionError("prompt timed out")
        _, status = os.waitpid(child, 0)
    finally:
        os.close(terminal)
        if status is None:
            try:
                os.kill(child, signal.SIGKILL)
            except ProcessLookupError:
                pass
            os.waitpid(child, 0)
    check(status == 0 and sent and b"dummy-" not in output, "interactive prompt failed or echoed input")
    check(output.startswith(b"API key: "), "missing prompt")
    envelope = json.loads(output[len("API key: "):])
    check(envelope.get("ok") is True and envelope["data"]["apiKeyStored"] is True, "TTY save failed")
    return envelope


def compare(ts, native):
    steps = [
        ("auth status --profile work", {}),
        ("auth login --service-domain mock --api-key-stdin", {"stdin": KEY + "\n"}),
        ("auth status", {}),
        ("auth profile add work --service-domain mock --set-default", {}),
        ("auth status", {}),
        ("auth login --service-domain second --profile work --api-key-stdin", {"stdin": KEY}),
        ("auth profile list", {}),
        ("auth status", {}),
        ("auth profile add other --service-domain mock", {}),
        ("auth profile use other", {}),
        ("auth profile remove other", {}),
        ("auth profile use work", {}),
        ("auth status --profile other", {"extra": {"MICROCMS_PROFILE": "work",
                                                 "MICROCMS_SERVICE_DOMAIN": "mock"}}),
        ("auth status --api-key-stdin", {"stdin": " ", "code": 2}),
        ("auth status --api-key-stdin", {"tty": True, "code": 2}),
        ("auth login --prompt", {"code": 2}),
        ("auth login --prompt --api-key-stdin", {"code": 2}),
        ("auth login --service-domain mock --api-key-stdin", {"stdin": KEY, "extra": {"FAKE_FAILURE": "yes"}}),
    ]
    with tempfile.TemporaryDirectory() as tmp:
        old, new = Path(tmp) / "ts", Path(tmp) / "rs"
        old.mkdir()
        new.mkdir()
        for args, options in steps:
            a = invoke(old, ts, args, **options)
            b = invoke(new, native, args, **options)
            check(json.dumps(a, sort_keys=True) == json.dumps(b, sort_keys=True), f"{args}: envelope")
            check(files(old) == files(new), f"{args}: persisted bytes or modes differ")
        check(prompt(old, ts, "fallback") == prompt(new, native, "fallback"), "prompt mismatch")
        check(files(old) == files(new), "prompt files differ")
    return len(steps) + 1


def rollback(ts, native, mode):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for account, profile, source in (("service:mock", "", "keychain_service"),
                                         ("profile:work", " --profile work", "keychain_profile")):
            for writer, writer_mode, reader, reader_mode in (
                (ts, mode, native, "fallback"), (native, "fallback", ts, mode)
            ):
                (root / account).unlink(missing_ok=True)
                saved = invoke(root, writer, "auth login --service-domain mock --api-key-stdin" + profile,
                               writer_mode, stdin=KEY)
                check(saved["data"]["apiKeyStored"] is True and (root / account).is_file(),
                      f"{mode}: missing account {account}")
                before = files(root)
                check(before["mcms-cli/config.json"][0] == 0o600, "config permissions")
                status = invoke(root, reader, "auth status" + profile, reader_mode)
                check(status["data"]["apiKeySourceDetail"] == source and
                      status["data"]["serviceDomain"] == "mock", f"{mode}: failed reading {account}")
                check(files(root) == before, "status changed files")


if __name__ == "__main__":
    baseline, rust = (Path(s).resolve() for s in sys.argv[1:])
    check(not (baseline.parents[1]/"node_modules/keytar").exists(), "Run migration/prepare.py first")
    check(os.access(SECURITY, os.X_OK), "POSIX fake security command unavailable")
    node = subprocess.check_output(["node", "-p", "process.execPath"], text=True).strip()
    previous = [node, "--import", str(HERE / "fake_keytar.mjs"), str(baseline)]
    current = [str(rust)]
    count = compare(previous, current)
    for adapter in ("keytar", "fallback"):
        rollback(previous, current, adapter)
    print(f"auth: {count} comparisons, 8 cross-version reads across two fake adapters")
