"""Offline checks against the six local release tarballs. Never runs npm publish."""
import base64
import hashlib
import io
import json
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest

from publish_plan import pending


def metadata_only(folder):
    """Unit-test fixture outside the artifact directory. Contains no executables."""
    pkg = json.loads((Path(__file__).parents[1] / "package.json").read_bytes())
    sums = []
    for name in [*pkg["optionalDependencies"], pkg["name"]]:
        path = folder / f"{name[1:].replace('/', '-')}-{pkg['version']}.tgz"
        with tarfile.open(path, "w:gz") as archive:
            data = json.dumps({"name": name, "version": pkg["version"]}).encode()
            member = tarfile.TarInfo("package/package.json")
            member.size = len(data)
            archive.addfile(member, io.BytesIO(data))
        sums.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n")
    (folder / "SHA256SUMS").write_text("".join(sums))


release = None


class Publication(unittest.TestCase):
    def test_partial_release(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = release or Path(tmp)
            if release is None:
                metadata_only(folder)
            self.check_plan(folder)

    def check_plan(self, folder):
        integrity = {}

        def missing(name, version):
            filename = f"{name[1:].replace('/', '-')}-{version}.tgz"
            digest = hashlib.sha512((folder / filename).read_bytes()).digest()
            integrity[name] = "sha512-" + base64.b64encode(digest).decode("ascii")
            return None

        all_files = pending(folder, missing)
        self.assertEqual(len(all_files), 6)
        self.assertEqual(list(integrity)[-1], "@mrmtsu/mcms-cli")
        partial = dict(list(integrity.items())[:2])
        self.assertEqual(pending(folder, lambda name, _: partial.get(name)), all_files[2:])
        self.assertEqual(pending(folder, lambda name, _: integrity[name]), [])
        integrity["@mrmtsu/mcms-cli"] = "sha512-wrong"
        with self.assertRaisesRegex(ValueError, "Published bytes differ"):
            pending(folder, lambda name, _: integrity[name])


if __name__ == "__main__":
    if len(sys.argv) > 1:
        release = Path(sys.argv.pop(1))
    unittest.main()
