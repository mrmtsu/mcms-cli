"""Optional integration test with real mise, two simulated releases and a temporary HOME."""

from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
from threading import Thread
import tomllib

from archive import TARGETS, digest, filename, pack, program

REPO = "mrmtsu/mcms-cli"
TOOL = "github:" + REPO
PLATFORMS = {
    "macos-arm64": "aarch64-apple-darwin",
    "macos-x64": "x86_64-apple-darwin",
    "linux-arm64": "aarch64-unknown-linux-musl",
    "linux-arm64-musl": "aarch64-unknown-linux-musl",
    "linux-x64": "x86_64-unknown-linux-musl",
    "linux-x64-musl": "x86_64-unknown-linux-musl",
    "windows-x64": "x86_64-pc-windows-msvc",
}


def release(version, blobs):
    assets = []

    def asset(name, data):
        blobs[name] = data
        number = len(assets) + 1
        assets.append({
            "name": name, "id": number, "size": len(data), "digest": "sha256:" + digest(data),
            "url": f"https://api.github.com/repos/{REPO}/releases/assets/{number}",
            "browser_download_url": f"https://github.com/{REPO}/releases/download/v{version}/{name}",
        })

    for target in TARGETS:
        name = filename(target, version)
        data = pack({program(target): f"#!/bin/sh\necho {version} {target}\n".encode(),
                     "skills/mcms-cli/SKILL.md": b"fixture"}, target.endswith("msvc"))
        asset(name, data)
        asset(name + ".sha256", f"{digest(data)}  {name}\n".encode())
        asset(name + ".json", b"{}")
    asset("SHA256SUMS", b"fixture")
    return {"tag_name": "v" + version, "name": "v" + version, "id": 1, "draft": False,
            "prerelease": False, "assets": assets, "created_at": "2026-01-01T00:00:00Z",
            "published_at": "2026-01-01T00:00:00Z"}


def test_mise():
    mise = shutil.which("mise")
    if not mise or platform.system() not in ("Darwin", "Linux"):
        raise SystemExit("Requires mise on macOS or Linux")
    arch = {"arm64": "aarch64"}.get(platform.machine(), platform.machine())
    target = arch + ("-apple-darwin" if platform.system() == "Darwin" else "-unknown-linux-musl")
    blobs = {}
    releases = []

    class Handler(BaseHTTPRequestHandler):
        def do_HEAD(self):
            self.send_response(200)
            self.end_headers()

        def do_GET(self):
            name = self.path.split("?")[0].split("/")[-1]
            if "/attestations/" in self.path:
                data = b'{"attestations":[]}'
            elif name == "releases":
                data = json.dumps(releases).encode()
            elif name in ("latest", releases[0]["tag_name"]):
                data = json.dumps(releases[0]).encode()
            elif name in blobs:
                data = blobs[name]
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Content-Type", "application/octet-stream" if name in blobs else "application/json")
            self.end_headers()
            self.wfile.write(data)

    with HTTPServer(("127.0.0.1", 0), Handler) as server, tempfile.TemporaryDirectory() as temp:
        origin = f"http://127.0.0.1:{server.server_port}/"
        env = dict(HOME=temp, PATH="/bin:/usr/bin", MISE_YES="1", MISE_USE_VERSIONS_HOST="0",
                   MISE_GITHUB_GH_CLI_TOKENS="0",
                   MISE_URL_REPLACEMENTS=json.dumps({"https://api.github.com/": origin,
                                                     "https://github.com/": origin}),
                   HTTPS_PROXY="http://127.0.0.1:1", HTTP_PROXY="http://127.0.0.1:1",
                   NO_PROXY="127.0.0.1", MISE_HTTP_RETRIES="0")

        def run(*args):
            return subprocess.check_output(args, env=env, cwd=temp, text=True, timeout=30).strip()

        Thread(target=server.serve_forever, daemon=True).start()
        try:
            for version in ("0.1.0", "0.2.0"):
                releases.insert(0, release(version, blobs))
                if len(releases) == 1:
                    run(mise, "use", "-g", TOOL)
                else:
                    run(mise, "cache", "clear")
                    run(mise, "upgrade", "--global", TOOL)
                binary = Path(run(mise, "which", "microcms")).resolve()
                expected = f"#!/bin/sh\necho {version} {target}\n".encode()
                if not binary.is_relative_to(Path(temp).resolve()) or binary.read_bytes() != expected:
                    raise SystemExit(f"Unexpected binary for {target}")
                if run(binary) != f"{version} {target}" or not (binary.parent / "skills/mcms-cli/SKILL.md").is_file():
                    raise SystemExit("Bad mise installation")
            run(mise, "lock", "--global", "--platform", ",".join(PLATFORMS))
            # Move our test lock out of the way so unuse can prune both releases.
            lock = (Path(temp) / ".config/mise/mise.lock").rename(Path(temp) / "result.toml")
            tool = tomllib.loads(lock.read_text())["tools"][TOOL][0]
            for key, selected in PLATFORMS.items():
                entry = tool["platforms." + key]
                name = filename(selected, version)
                if not entry["url"].endswith("/" + name) or entry["checksum"] != "sha256:" + digest(blobs[name]):
                    raise SystemExit(f"Wrong release selection for {key}")
            run(mise, "unuse", "-g", TOOL)
            if binary.exists():
                raise SystemExit("Installation still present")
        finally:
            server.shutdown()


if __name__ == "__main__":
    test_mise()
