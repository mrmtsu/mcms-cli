"""Check the entire release before publishing, including interrupted runs."""
import base64
import hashlib
import json
from pathlib import Path
import sys
import tarfile
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import urlopen


def lookup(name, version):
    url = "https://registry.npmjs.org/" + quote(name, safe="@")
    try:
        with urlopen(url, timeout=30) as response:
            metadata = json.load(response)
    except HTTPError as error:
        if error.code == 404:
            return None
        raise
    if metadata["name"] != name:
        raise ValueError("Registry returned an unexpected package")
    versions = metadata["versions"]
    if version not in versions:
        return None
    integrity = versions[version]["dist"]["integrity"]
    if not isinstance(integrity, str):
        raise ValueError("Missing registry integrity")
    return integrity


def pending(folder, read=lookup):
    package = json.loads((Path(__file__).parents[1] / "package.json").read_bytes())
    version = package["version"]
    names = [*package["optionalDependencies"], package["name"]]
    entries = (folder / "SHA256SUMS").read_text("ascii").splitlines()
    if len(entries) != len(names):
        raise ValueError("Incomplete package set")
    files = []
    for name, entry in zip(names, entries):
        sha, filename = entry.split()
        if filename != f"{name[1:].replace('/', '-')}-{version}.tgz":
            raise ValueError("Unexpected package filename or publication order")
        path = folder / filename
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != sha:
            raise ValueError("Package checksum mismatch")
        with tarfile.open(path) as archive:
            meta = json.load(archive.extractfile("package/package.json"))
        if (meta["name"], meta["version"]) != (name, version):
            raise ValueError("Unexpected package name or version")
        existing = read(name, version)
        expected = "sha512-" + base64.b64encode(hashlib.sha512(data).digest()).decode("ascii")
        if existing is None:
            files.append(filename)
        elif existing != expected:
            raise ValueError(f"Published bytes differ for {name}@{version}. Stop to investigate.")
        else:
            print(f"Already published with matching integrity: {name}@{version}", file=sys.stderr)
    return files


if __name__ == "__main__":
    for filename in pending(Path(sys.argv[1])):
        print(filename)
