"""Offline tests for install.sh with miniature archives, a loopback server and a temporary HOME."""

from http.server import BaseHTTPRequestHandler, HTTPServer
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
from threading import Thread
import unittest

from archive import ROOT, TARGETS, digest, filename, pack

SCRIPT = ROOT / "install.sh"
SHELL = shutil.which("dash") or "/bin/sh"


@unittest.skipUnless(platform.system() in ("Darwin", "Linux"), "install.sh supports macOS and Linux")
class Install(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.home = Path(folder.name).resolve()
        self.binary = self.home / ".local/bin/microcms"
        self.temp = self.home / "tmp"
        self.temp.mkdir()
        self.files = files = {}
        self.requests = requests = []

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                requests.append(self.path)
                data = files.get(self.path)
                self.send_response(404 if data is None else 200)
                self.send_header("Content-Length", str(len(data or b"")))
                self.end_headers()
                self.wfile.write(data or b"")

            def log_message(self, *args):
                pass

        server = HTTPServer(("127.0.0.1", 0), Handler)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        Thread(target=server.serve_forever, daemon=True).start()
        self.origin = f"http://127.0.0.1:{server.server_port}"
        self.publish("0.1.0")
        self.publish("0.2.0")

    def publish(self, version, reported=None):
        """Add a release and make it the latest. Its executables print a version and their target."""
        sums = []
        for target in TARGETS:
            name = filename(target, version)
            script = f'#!/bin/sh\n# {target}\necho {reported or version}\n'.encode()
            data = pack({"microcms": script, "LICENSE": b"license"}, name.endswith(".zip"))
            self.files[f"/download/v{version}/{name}"] = data
            sums += [f"{digest(data)}  {name}", f"{digest(b'{}')}  {name}.json",
                     f"{digest(b'sum')}  {name}.sha256"]
        self.sums(version, sums)

    def sums(self, version, lines):
        data = "".join(line + "\n" for line in lines).encode()
        self.files[f"/download/v{version}/SHA256SUMS"] = data
        self.files["/latest/download/SHA256SUMS"] = data

    def run_script(self, *args, path=None, script=None):
        env = {"HOME": str(self.home), "PATH": path or os.defpath + ":/usr/bin:/bin",
               "TMPDIR": str(self.temp), "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1",
               "MCMS_CLI_RELEASES_URL": self.origin}
        # Read the program from stdin, as `curl ... | sh` does.
        result = subprocess.run([SHELL, "-s", "--", *args], input=script or SCRIPT.read_bytes(),
                                env=env, cwd=self.home, capture_output=True, timeout=30)
        self.assertEqual(list(self.temp.iterdir()), [], "Temporary files remain")
        if self.binary.parent.is_dir():
            self.assertEqual(list(self.binary.parent.glob(".microcms*")), [])
        return result.returncode, result.stderr.decode()

    def fake_uname(self, system, machine):
        """Return a PATH where uname reports another platform, sysctl fails and curl is real."""
        tools = self.home / "tools"
        tools.mkdir(exist_ok=True)
        for name, body in (("uname", f'[ "$1" = -s ] && echo {system} || echo {machine}'),
                           ("sysctl", "exit 1")):
            (tools / name).write_text(f"#!/bin/sh\n{body}\n")
            (tools / name).chmod(0o755)
        return f"{tools}:{os.defpath}:/usr/bin:/bin"

    def test_latest_then_update_then_pin(self):
        self.assertEqual(self.run_script("--version", "0.1.0")[0], 0)
        self.assertIn(b"echo 0.1.0", self.binary.read_bytes())
        code, message = self.run_script()
        self.assertEqual(code, 0, message)
        self.assertIn(b"echo 0.2.0", self.binary.read_bytes())
        self.assertEqual(self.binary.stat().st_mode & 0o777, 0o755)
        self.assertEqual([p.name for p in self.binary.parent.iterdir()], ["microcms"])
        self.assertEqual(self.run_script("--version", "v0.1.0")[0], 0)
        self.assertIn(b"echo 0.1.0", self.binary.read_bytes())

    def test_choose_each_target(self):
        for system, machine, target in (
                ("Darwin", "arm64", "aarch64-apple-darwin"), ("Darwin", "x86_64", "x86_64-apple-darwin"),
                ("Linux", "aarch64", "aarch64-unknown-linux-musl"),
                ("Linux", "x86_64", "x86_64-unknown-linux-musl")):
            with self.subTest(target=target):
                code, message = self.run_script(path=self.fake_uname(system, machine))
                self.assertEqual(code, 0, message)
                self.assertIn(f"# {target}\n".encode(), self.binary.read_bytes())

    def test_unsupported_platform_makes_no_request(self):
        for system, machine in (("MINGW64_NT-10.0", "x86_64"), ("FreeBSD", "amd64"), ("Linux", "riscv64")):
            with self.subTest(system=system, machine=machine):
                code, message = self.run_script(path=self.fake_uname(system, machine))
                self.assertEqual(code, 1)
                self.assertIn("distribution/README.md", message)
        self.assertEqual(self.requests, [])

    def test_failures_keep_the_installed_executable(self):
        self.assertEqual(self.run_script("--version", "0.1.0")[0], 0)
        before = self.binary.read_bytes()

        def rejects(expected, *args):
            code, message = self.run_script(*args)
            self.assertEqual(code, 1, message)
            self.assertIn(expected, message)
            self.assertEqual(self.binary.read_bytes(), before)

        rejects("Download failed", "--version", "9.9.9")
        rejects("Invalid version", "--version", "../0.1.0")
        rejects("Unknown option", "--force")
        rejects("needs a value", "--bin-dir")

        self.publish("0.3.0", reported="0.2.9")
        rejects("Expected version 0.3.0")
        good = self.files["/latest/download/SHA256SUMS"].decode().splitlines()
        self.sums("0.3.0", ["0" * 64 + line[64:] for line in good])
        rejects("Checksum mismatch")
        self.sums("0.3.0", good + good)
        rejects("Expected one archive")
        self.sums("0.3.0", [line for line in good if not line.endswith(".tar.gz")])
        rejects("Expected one archive")
        self.sums("0.3.0", good)
        self.files["/download/v0.4.0/SHA256SUMS"] = self.files["/download/v0.3.0/SHA256SUMS"]
        rejects("lists version 0.3.0", "--version", "0.4.0")

    def test_leave_links_and_directories_alone(self):
        self.binary.parent.mkdir(parents=True)
        managed = self.home / "managed"
        managed.write_text("other tool")
        self.binary.symlink_to(managed)
        code, message = self.run_script()
        self.assertEqual((code, managed.read_text(), self.binary.is_symlink()), (1, "other tool", True), message)
        self.binary.unlink()
        self.binary.mkdir()
        self.assertEqual(self.run_script()[0], 1)
        self.assertEqual(self.requests, [])

    def test_report_path_problems(self):
        self.assertIn("to PATH", self.run_script()[1])
        base = os.defpath + ":/usr/bin:/bin"
        message = self.run_script(path=f"{self.binary.parent}:{base}")[1]
        self.assertEqual(len(message.splitlines()), 2, message)
        old = self.home / "old"
        old.mkdir()
        (old / "microcms").write_text("#!/bin/sh\n")
        (old / "microcms").chmod(0o755)
        message = self.run_script(path=f"{old}:{self.binary.parent}:{base}")[1]
        self.assertIn(f"runs {old}/microcms first", message)
        self.assertIn("npm uninstall -g @mrmtsu/mcms-cli", message)

    def test_custom_directory_with_a_space(self):
        folder = self.home / "my tools"
        code, message = self.run_script("--bin-dir", str(folder))
        self.assertEqual(code, 0, message)
        self.assertTrue((folder / "microcms").is_file())
        self.assertFalse(self.binary.exists())

    def test_truncated_script_installs_nothing(self):
        source = SCRIPT.read_bytes()
        for size in (len(source) // 2, source.rindex(b'main "$@"')):
            self.run_script(script=source[:size])
        self.assertFalse(self.binary.exists())
        self.assertEqual(self.requests, [])


if __name__ == "__main__":
    unittest.main()
