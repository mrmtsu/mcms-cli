"""Optional rollback check against the actual 0.12.0 public npm tarball.

Use the dependency tree prepared by baseline.sh, with its native keytar disabled.
Only the package download uses the network. No lifecycle scripts are executed.
"""
import base64
from hashlib import sha512
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
from urllib.request import urlopen

from content_compare import rollback
from auth_compare import rollback as credentials

VERSION = '0.12.0'
INTEGRITY = 'B99sAF5Ym5M9UhGCo9iv0aniaHSq+w3MsO5v19QR399/UOlfNVE0LOcs8E31vDiCfhbxJCToqnqMv4Nd2ClFQw=='
PACKAGE = 'https://registry.npmjs.org/@mrmtsu/mcms-cli/-/mcms-cli-' + VERSION + '.tgz'


def main():
    root = Path(sys.argv[1]).resolve()
    candidate = [Path(sys.argv[2]).resolve()]
    modules = root / 'node_modules'
    if not modules.is_dir() or (modules/'keytar').exists():
        raise SystemExit('Run migration/baseline.sh first to isolate native keytar')
    with tempfile.TemporaryDirectory() as tmp:
        cache = Path(tmp)
        archive = cache/'published.tgz'
        with urlopen(PACKAGE, timeout=30) as response:
            body = response.read(2_000_000)
        if sha512(body).digest() != base64.b64decode(INTEGRITY):
            raise SystemExit('Public archive failed integrity check')
        archive.write_bytes(body)
        with tarfile.open(archive) as tar:
            tar.extractall(cache, filter='data')
        pkg = cache/'package'
        (pkg/'node_modules').symlink_to(modules, target_is_directory=True)
        package = json.loads((pkg/'package.json').read_bytes())
        assert package['version'] == VERSION and package['name'] == '@mrmtsu/mcms-cli'
        baseline = json.loads((root/'package.json').read_bytes())
        for key in ['dependencies','optionalDependencies']:
            assert package.get(key) == baseline.get(key)
        node = subprocess.check_output(['node','-p','process.execPath'], text=True).strip()
        previous = [node, pkg/'dist/cli.js']
        rollback(previous, candidate)
        rollback(candidate, previous)
        shim = Path(__file__).with_name('fake_keytar.mjs').resolve()
        credentials([node,'--import',str(shim),pkg/'dist/cli.js'], candidate, 'keytar')
        print(f'Published {VERSION}, {len(body)} bytes, verified SHA-512, managed files and fake service/profile credentials round-trip')


if __name__ == '__main__':
    main()
