"""Pack exactly one native target and verify the extracted CLI with an empty PATH.

Run from a clean source checkout after the test gate. No upload, signing or publishing.
"""
import argparse
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = ('aarch64-apple-darwin', 'x86_64-apple-darwin', 'aarch64-unknown-linux-musl',
           'x86_64-unknown-linux-musl', 'x86_64-pc-windows-msvc')
VERSION = tomllib.loads((ROOT / 'Cargo.toml').read_text('utf-8'))['package']['version']


def filename(target, version=VERSION):
    suffix = 'zip' if target.endswith('msvc') else 'tar.gz'
    return f'mcms-cli-{version}-{target}.{suffix}'


def program(target):
    return 'microcms.exe' if target.endswith('msvc') else 'microcms'


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def check_source():
    if command('git', 'status', '--porcelain', '--untracked-files=no'):
        raise SystemExit('Tracked source is dirty. Commit it before archiving.')
    extra = command('git', 'ls-files', '--others', '--exclude=.DS_Store', '--', 'src', 'assets',
                    'skills/mcms-cli', 'distribution/musl-COPYRIGHT', 'build.rs',
                    '.cargo/config', '.cargo/config.toml', 'rust-toolchain', 'rust-toolchain.toml')
    if extra:
        raise SystemExit(f'Untracked build inputs must be reviewed before archiving:\n{extra}')


def digest(data):
    return hashlib.sha256(data).hexdigest()


def resources(target, source):
    names = ['LICENSE', 'THIRD_PARTY.md']
    if target.endswith('musl'):
        names.append('distribution/musl-COPYRIGHT')
    names.extend(command('git', 'ls-files', '--', 'skills/mcms-cli').splitlines())
    if 'skills/mcms-cli/SKILL.md' not in names:
        raise SystemExit('Missing tracked Skill')
    files = {'SOURCE': (source + '\n').encode()}
    for name in names:
        path = ROOT / name
        if path.is_symlink() or not path.is_file() or path.resolve() != path:
            raise SystemExit(f'Unexpected release input: {name}')
        files[name] = path.read_bytes()
    return files


def local_paths():
    """Map each path of the build machine to its replacement in the executable."""
    cargo = Path(os.getenv('CARGO_HOME', Path.home() / '.cargo')).resolve()
    return {cargo: '/cargo', ROOT: '/workspace'}


def check_paths(binary):
    """Reject an executable that names the build machine's directories."""
    for path in (*local_paths(), Path.home()):
        if f'{path}{os.sep}'.encode() in binary:
            raise SystemExit(f'Executable contains a local path: {path}')


LC_UUID = 0x1B
LC_CODE_SIGNATURE = 0x1D


def macho_differences(first, second):
    """Classify a mismatch without patching the executable or accepting a partial digest."""
    if len(first) != len(second) or first[:4] != bytes.fromhex('cffaedfe'):
        return 'unclassified'
    offset = 32
    spans = []
    for _ in range(struct.unpack_from('<I', first, 16)[0]):
        cmd, size = struct.unpack_from('<II', first, offset)
        if cmd == LC_UUID and size == 24:
            spans.append((offset+8, offset+size))
        if cmd == LC_CODE_SIGNATURE and size == 16:
            start, length = struct.unpack_from('<II', first, offset+8)
            spans.append((start, start+length))
        offset += size
    previous = 0
    for start, end in sorted(spans):
        if first[previous:start] != second[previous:start]:
            return 'other'
        previous = end
    if first[previous:] != second[previous:]:
        return 'other'
    return 'confined to LC_UUID and ad hoc code signature'


def pack(files, windows):
    output = io.BytesIO()
    if windows:
        with zipfile.ZipFile(output, 'w') as archive:
            for name, data in files.items():
                info = zipfile.ZipInfo(name)
                info.create_system = 3
                info.external_attr = (stat.S_IFREG | 0o644) << 16
                archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED)
    else:
        with gzip.GzipFile(fileobj=output, mode='wb', mtime=0) as compressed:
            with tarfile.open(mode='w', fileobj=compressed, format=tarfile.USTAR_FORMAT) as archive:
                for name, data in files.items():
                    entry = tarfile.TarInfo(name)
                    entry.size = len(data)
                    entry.mode = 0o755 if name == 'microcms' else 0o644
                    archive.addfile(entry, io.BytesIO(data))
    return output.getvalue()


def unpack(path, target, source):
    """Validate the exact allowlist before reading. Never extract paths from the archive."""
    expected = resources(target, source)
    names = {program(target), 'THIRD_PARTY.txt', *expected}
    files = {}
    if target.endswith('msvc'):
        with zipfile.ZipFile(path) as archive:
            for entry in archive.infolist():
                if entry.filename not in names or entry.external_attr >> 16 != (stat.S_IFREG | 0o644):
                    raise SystemExit(f'Unexpected ZIP member: {entry.filename}')
                names.remove(entry.filename)
                files[entry.filename] = archive.read(entry)
    else:
        with tarfile.open(path, 'r:gz') as archive:
            for entry in archive:
                mode = 0o755 if entry.name == 'microcms' else 0o644
                if entry.name not in names or not entry.isfile() or entry.mode != mode:
                    raise SystemExit(f'Unexpected tar member: {entry.name}')
                names.remove(entry.name)
                files[entry.name] = archive.extractfile(entry).read()
    if target.endswith("msvc") and re.search(rb"(?:vcruntime|msvcp|concrt)\d+(?:_\d+)?d?\.dll\x00",
                                               files[program(target)], re.IGNORECASE):
        raise SystemExit("Windows executable requires an external Visual C++ runtime")
    if names or not files['THIRD_PARTY.txt'].strip() or not files[program(target)]:
        raise SystemExit(f'Incomplete archive: {path.name}')
    for name, content in expected.items():
        if files[name] != content:
            raise SystemExit(f'Wrong archive content: {name}')
    return files


def smoke(binary, version):
    temp = binary.parent
    env = {k: os.environ[k] for k in ('SystemRoot', 'WINDIR', 'ComSpec') if k in os.environ}
    env.update(PATH='', HOME=str(temp), USERPROFILE=str(temp), MICROCMS_CLI_CONFIG_HOME=str(temp),
               MCMS_CLI_SECURITY_COMMAND=str(temp / 'no-keychain'),
               MICROCMS_MANAGEMENT_API_BASE_URL='http://127.0.0.1:1',
               MICROCMS_CONTENT_API_BASE_URL='http://127.0.0.1:1')

    def run(*args):
        return subprocess.check_output([binary, *args], env=env, cwd=temp, encoding='utf-8', timeout=30)

    assert run('--version').strip().split()[-1] == version
    spec = json.loads(run('spec', '--json'))
    assert spec['ok'] is True and spec['data']['version'] == version
    assert spec['data']['commands']
    assert json.loads(run('auth', 'status', '--json'))['ok'] is True
    docs = json.loads(run('docs', 'list', '--json'))
    assert docs['ok'] is True and docs['data']['total'] > 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--target', choices=TARGETS)
    parser.add_argument('--rebuild', action='store_true', help='Compile again in an independent target directory')
    parser.add_argument('--out', type=Path, default=ROOT / 'artifacts')
    args = parser.parse_args()
    if not __debug__:
        raise SystemExit('Run with Python assertions enabled')
    check_source()
    host = next(line[6:] for line in command('rustc', '-vV').splitlines() if line.startswith('host: '))
    target = host.replace('-linux-gnu', '-linux-musl')
    if target not in TARGETS or (args.target and target != args.target):
        raise SystemExit('Build and test on a native runner matching the target architecture')
    source = command('git', 'rev-parse', 'HEAD')
    windows = target.endswith('msvc')
    executable = program(target)
    out = args.out.resolve()
    out.mkdir(exist_ok=True, parents=True)
    path = out / filename(target)
    build = ['cargo', 'build', '--locked', '--offline', '--release', '--bin', 'microcms']
    flags = [f'--remap-path-prefix={path}={name}' for path, name in local_paths().items()]
    if target.endswith('apple-darwin'):
        flags.extend(['-Csplit-debuginfo=off', '-Clink-arg=-Wl,-reproducible,-S'])
    if windows:
        flags.extend(['-Clink-arg=/Brepro', '-Ctarget-feature=+crt-static'])
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS=chr(31).join(flags), CARGO_NET_OFFLINE='true')
    # Keep target flags away from host build scripts and proc macros.
    explicit_target = host != target or windows
    if explicit_target:
        build.extend(['--target', target])
    if target.endswith('musl'):
        env["CARGO_TARGET_" + target.upper().replace('-', '_') + "_LINKER"] = 'musl-gcc'

    def compile_in(folder):
        subprocess.run(build + ['--target-dir', folder], cwd=ROOT, check=True, env=env)
        output = folder / target if explicit_target else folder
        binary = output / 'release' / executable
        if target.endswith('musl'):
            headers = command('readelf', '-l', '-d', binary)
            if 'INTERP' in headers or 'NEEDED' in headers:
                raise SystemExit('Linux executable requires a dynamic linker or shared library')
        data = binary.read_bytes()
        check_paths(data)
        return data

    with tempfile.TemporaryDirectory() as scratch:
        work = Path(scratch)
        binary = compile_in(work / 'first')
        rebuild = None
        if args.rebuild:
            rebuilt = compile_in(work / 'second')
            rebuild = {'sha256': digest(rebuilt), 'identical': binary == rebuilt}
            if not rebuild['identical'] and target.endswith('apple-darwin'):
                rebuild['difference'] = macho_differences(binary, rebuilt)
            print('Pre-signing rebuild', rebuild, flush=True)
        notice = work / 'THIRD_PARTY.txt'
        subprocess.run([sys.executable, 'scripts/audit.py', '--licenses-only', '--notices', notice],
                       cwd=ROOT, env=env, check=True)
        files = {executable: binary, **resources(target, source), 'THIRD_PARTY.txt': notice.read_bytes()}
        data = pack(files, windows)
        assert data == pack(files, windows)
        path.write_bytes(data)
        extracted = unpack(path, target, source)
        assert extracted == files
        check = work / 'consumer' / executable
        check.parent.mkdir()
        check.write_bytes(extracted[executable])
        check.chmod(0o755)
        smoke(check, VERSION)
    manifest = {
        'sourceSha': source, 'version': VERSION, 'target': target, 'rustc': command('rustc', '-V'),
        'executableSha256': digest(binary), 'sha256': digest(data), 'rebuild': rebuild,
        'binaryBytes': len(binary), 'archiveBytes': len(data), 'unpackedBytes': sum(map(len, files.values())),
        'cargoLockSha256': digest((ROOT / 'Cargo.lock').read_bytes()),
    }
    Path(str(path) + '.json').write_text(json.dumps(manifest, indent=2) + '\n', encoding='utf-8', newline='\n')
    Path(str(path) + '.sha256').write_text(f'{digest(data)}  {path.name}\n', encoding='ascii', newline='\n')
    print(path, manifest)


if __name__ == '__main__':
    main()
