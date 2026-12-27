"""Build miniature release archives and verify the npm inputs without Node or a network."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import pack

sys.path.insert(0, str(pack.ROOT / "scripts"))
import archive

SOURCE = "a" * 40


class Archive(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def fixture(self, key, **additional):
        target = pack.TARGETS[key]
        windows = key.startswith("win32-")
        program = "microcms.exe" if windows else "microcms"
        suffix = "zip" if windows else "tar.gz"
        path = self.root / f"microcms-{pack.VERSION}-{target}.{suffix}"
        files = {program: b"test executable", "SOURCE": (SOURCE + "\n").encode(),
                 "LICENSE": b"license", "THIRD_PARTY.md": b"index", "THIRD_PARTY.txt": b"notices",
                 **additional}
        data = archive.pack(files, windows)
        path.write_bytes(data)
        manifest = {
            "sha256": pack.digest(data), "executableSha256": pack.digest(files[program]),
            "target": target, "sourceSha": SOURCE, "version": pack.VERSION,
            "cargoLockSha256": pack.digest((pack.ROOT / "Cargo.lock").read_bytes()),
        }
        Path(str(path) + ".json").write_bytes(json.dumps(manifest).encode())
        Path(str(path) + ".sha256").write_bytes(f"{manifest['sha256']}  {path.name}\n".encode())
        return path

    def test_native_formats_and_exact_members(self):
        for key in pack.TARGETS:
            with self.subTest(key=key):
                self.fixture(key)
                files, program = pack.archive_files(self.root, key, SOURCE)
                self.assertEqual(files[program], b"test executable")
                self.fixture(key, extra=b"unexpected")
                with self.assertRaisesRegex(SystemExit, "Unexpected .* members"):
                    pack.archive_files(self.root, key, SOURCE)

    def test_sidecar_binds_the_filename_and_lockfile(self):
        key = "linux-x64"
        path = self.fixture(key)
        checksum = Path(str(path) + ".sha256")
        original = checksum.read_bytes()
        checksum.write_bytes(original.replace(path.name.encode(), b"some-other.tar.gz"))
        with self.assertRaisesRegex(SystemExit, "checksum failed"):
            pack.archive_files(self.root, key, SOURCE)
        checksum.write_bytes(original)
        sidecar = Path(str(path) + ".json")
        manifest = json.loads(sidecar.read_bytes())
        manifest["cargoLockSha256"] = "0" * 64
        sidecar.write_bytes(json.dumps(manifest).encode())
        with self.assertRaisesRegex(SystemExit, "cargoLockSha256"):
            pack.archive_files(self.root, key, SOURCE)

    def test_embedded_source_must_match_even_with_valid_archive_checksum(self):
        for key in ("linux-x64", "win32-x64"):
            with self.subTest(key=key):
                self.fixture(key, SOURCE=b"b" * 40 + b"\n")
                with self.assertRaisesRegex(SystemExit, "Wrong archive source"):
                    pack.archive_files(self.root, key, SOURCE)

    def test_executable_must_match_its_separate_digest(self):
        for key in ("linux-x64", "win32-x64"):
            with self.subTest(key=key):
                path = self.fixture(key)
                sidecar = Path(str(path) + ".json")
                manifest = json.loads(sidecar.read_bytes())
                manifest["executableSha256"] = pack.digest(b"another executable")
                sidecar.write_bytes(json.dumps(manifest).encode())
                with self.assertRaisesRegex(SystemExit, "Native executable hash mismatch"):
                    pack.archive_files(self.root, key, SOURCE)

    def test_untracked_build_inputs(self):
        subprocess.run(["git", "init", "-q", "--template="], cwd=self.root, check=True)
        (self.root / "notes.md").touch()
        with patch.object(archive, "ROOT", self.root):
            archive.check_source()
            for name in ("build.rs", "src/new.rs", "assets/commands.json", ".cargo/config.toml"):
                with self.subTest(name=name):
                    path = self.root / name
                    path.parent.mkdir(exist_ok=True)
                    path.touch()
                    with self.assertRaisesRegex(SystemExit, "Untracked build inputs"):
                        archive.check_source()
                    path.unlink()


if __name__ == "__main__":
    unittest.main()
