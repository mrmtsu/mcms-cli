"""Offline release tests with miniature tar/zip fixtures, without invoking a CLI or a keychain."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import archive
import release
from test_install import Install  # noqa: F401

SOURCE = "a" * 40


class Archive(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.inputs = self.root / "artifacts"
        self.inputs.mkdir()
        self.output = self.root / "release-index"

    def fixture(self, target, /, *, changes=None, **metadata):
        path = self.inputs / archive.filename(target)
        binary = b"native executable"
        files = {archive.program(target): binary, **archive.resources(target, SOURCE),
                 "THIRD_PARTY.txt": b"notices"}
        files.update(changes or {})
        data = archive.pack(files, target.endswith("msvc"))
        self.assertEqual(archive.pack(files, target.endswith("msvc")), data)
        path.write_bytes(data)
        checksum = archive.digest(data)
        manifest = {
            "sha256": checksum, "executableSha256": archive.digest(binary),
            "target": target, "sourceSha": SOURCE, "version": archive.VERSION,
            "cargoLockSha256": archive.digest((archive.ROOT / "Cargo.lock").read_bytes()),
            "archiveBytes": len(data), "binaryBytes": len(binary),
            "unpackedBytes": sum(map(len, files.values())),
            "rebuild": {"identical": True, "sha256": archive.digest(binary)},
            **metadata,
        }
        Path(str(path) + ".json").write_bytes(json.dumps(manifest).encode())
        Path(str(path) + ".sha256").write_bytes(f"{checksum}  {path.name}\n".encode())
        return path

    def test_windows_rejects_dynamic_visual_cpp_runtime(self):
        target = "x86_64-pc-windows-msvc"
        path = self.fixture(target, changes={"microcms.exe": b"MZ...VCRUNTIME140.dll\0"})
        with self.assertRaisesRegex(SystemExit, "Visual C"):
            archive.unpack(path, target, SOURCE)

    def test_exact_members_and_contents(self):
        for target in archive.TARGETS:
            for name, message in (("../extra", "Unexpected"), ("SOURCE", "Wrong archive content"),
                                  ("skills/mcms-cli/SKILL.md", "Wrong archive content")):
                with self.subTest(target=target, name=name):
                    path = self.fixture(target, changes={name: b"altered"})
                    with self.assertRaisesRegex(SystemExit, message):
                        release.verify(path, target, SOURCE, True)

    def test_bind_filename_content_and_metadata(self):
        target = "x86_64-unknown-linux-musl"
        path = self.fixture(target)
        checksum = Path(str(path) + ".sha256")
        checksum.write_bytes(checksum.read_bytes().replace(path.name.encode(), b"other.tar.gz"))
        with self.assertRaisesRegex(SystemExit, "checksum failed"):
            release.verify(path, target, SOURCE, True)
        for key in ("cargoLockSha256", "sourceSha", "target", "version", "sha256",
                    "executableSha256", "binaryBytes", "archiveBytes", "unpackedBytes"):
            with self.subTest(key=key):
                self.fixture(target, **{key: "0" * 64})
                with self.assertRaisesRegex(SystemExit, key):
                    release.verify(path, target, SOURCE, True)

    def test_require_identical_rebuild_when_releasing(self):
        target = "x86_64-pc-windows-msvc"
        path = self.fixture(target, rebuild=None)
        release.verify(path, target, SOURCE, False)
        with self.assertRaisesRegex(SystemExit, "rebuild"):
            release.verify(path, target, SOURCE, True)
        self.fixture(target, rebuild={"sha256": "0" * 64, "identical": True})
        with self.assertRaisesRegex(SystemExit, "rebuild"):
            release.verify(path, target, SOURCE, True)

    def test_all_assets_and_homebrew_urls(self):
        paths = [self.fixture(target) for target in archive.TARGETS]
        release.assemble(self.inputs, self.output, SOURCE, True)
        sums = (self.output / "SHA256SUMS").read_text().splitlines()
        self.assertEqual(len(sums), 15)
        formula = (self.output / "Formula/mcms-cli.rb").read_text()
        self.assertEqual(formula.count("sha256 "), 4)
        self.assertNotIn("windows", formula)
        self.assertNotIn('  version "', formula)
        for path in paths:
            checksum = archive.digest(path.read_bytes())
            self.assertIn(f"{checksum}  {path.name}", sums)
            if path.suffix != ".zip":
                self.assertIn(f"/releases/download/v{archive.VERSION}/{path.name}", formula)
                self.assertIn(f'sha256 "{checksum}"', formula)
        paths[0].rename(self.inputs / "unexpected")
        with self.assertRaisesRegex(SystemExit, "Unexpected release files"):
            release.assemble(self.inputs, self.output, SOURCE, True)

    def test_executable_must_not_name_local_paths(self):
        archive.check_paths(b"panicked at /cargo/registry/src/lib.rs and /workspace/src/main.rs")
        for path in (archive.ROOT, Path.home(), *archive.local_paths()):
            with self.subTest(path=path):
                with self.assertRaisesRegex(SystemExit, "local path"):
                    archive.check_paths(b"\0" + str(path / "src" / "lib.rs").encode() + b"\0")

    def test_untracked_build_inputs(self):
        subprocess.run(["git", "init", "-q", "--template="], cwd=self.root, check=True)
        (self.root / "notes.md").touch()
        with patch.object(archive, "ROOT", self.root):
            archive.check_source()
            for name in ("build.rs", "src/new.rs", "assets/extra.json", "skills/mcms-cli/extra",
                         ".cargo/config.toml", "distribution/musl-COPYRIGHT"):
                with self.subTest(name=name):
                    path = self.root / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.touch()
                    with self.assertRaisesRegex(SystemExit, "Untracked build inputs"):
                        archive.check_source()
                    path.unlink()


if __name__ == "__main__":
    unittest.main()
