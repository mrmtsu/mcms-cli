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
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = {'aarch64-apple-darwin','x86_64-apple-darwin','aarch64-unknown-linux-gnu',
           'x86_64-unknown-linux-gnu','x86_64-pc-windows-msvc'}


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def check_source():
    if command('git', 'status', '--porcelain', '--untracked-files=no'):
        raise SystemExit('Tracked source is dirty. Commit it before archiving.')
    # Cargo can compile an untracked build.rs or use local compiler settings.
    # Unrelated notes and previous release artifacts are not build inputs.
    extra = command('git', 'ls-files', '--others', '--exclude=.DS_Store', '--', 'src', 'assets', 'build.rs',
                    '.cargo/config', '.cargo/config.toml', 'rust-toolchain', 'rust-toolchain.toml')
    if extra:
        raise SystemExit(f'Untracked build inputs must be reviewed before archiving:\n{extra}')


def digest(data):
    return hashlib.sha256(data).hexdigest()


def macho_differences(first, second):
    """Classify a mismatch without patching the executable or accepting a partial digest."""
    if len(first) != len(second) or first[:4] != bytes.fromhex('cffaedfe'):
        return 'unclassified'
    offset = 32
    spans = []
    for _ in range(struct.unpack_from('<I', first, 16)[0]):
        cmd, size = struct.unpack_from('<II', first, offset)
        if cmd == 0x1B and size == 24:  # LC_UUID
            spans.append((offset+8, offset+size))
        if cmd == 0x1D and size == 16:  # LC_CODE_SIGNATURE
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
                info.external_attr = 0o644 << 16
                archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED)
    else:
        with gzip.GzipFile(fileobj=output, mode='wb', mtime=0) as compressed:
            with tarfile.open(mode='w', fileobj=compressed, format=tarfile.USTAR_FORMAT) as archive:
                for name, data in files.items():
                    entry = tarfile.TarInfo(name)
                    entry.size = len(data)
                    entry.mode = 0o755 if name=='microcms' else 0o644
                    archive.addfile(entry, io.BytesIO(data))
    return output.getvalue()


def smoke(binary, version):
    temp = binary.parent
    env = {k:os.environ[k] for k in ('SystemRoot','WINDIR','ComSpec') if k in os.environ}
    env.update(PATH='', HOME=str(temp), USERPROFILE=str(temp), MICROCMS_CLI_CONFIG_HOME=str(temp),
               MCMS_CLI_SECURITY_COMMAND=str(temp/'no-keychain'))
    def run(*args):
        # The CLI always emits UTF-8, even under a non-UTF-8 Windows locale.
        return subprocess.check_output([binary,*args],env=env,cwd=temp,encoding='utf-8',timeout=30)
    assert run('--version') == version+'\n'
    spec = json.loads(run('spec','--json'))
    assert spec['ok'] is True and spec['data']['version']==version
    assert len(spec['data']['commands'])==len(json.loads((ROOT/'assets/commands.json').read_bytes())['spec']['commands'])
    assert json.loads(run('auth','status','--json'))['ok'] is True
    docs = json.loads(run('docs','list','--source','local','--json'))
    assert docs['ok'] is True and docs['data']['total']>0


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--target', choices=TARGETS)
    parser.add_argument('--rebuild',action='store_true', help='Compile again in an independent target directory')
    parser.add_argument('--out',type=Path,default=ROOT/'artifacts')
    args=parser.parse_args()
    if not __debug__:
        raise SystemExit('Run with Python assertions enabled')
    check_source()
    host=next(line[6:] for line in command('rustc','-vV').splitlines() if line.startswith('host: '))
    if host not in TARGETS or (args.target and host!=args.target):
        raise SystemExit('Build and test on a native runner matching the target architecture')
    source=command('git','rev-parse','HEAD')
    version=tomllib.loads((ROOT/'Cargo.toml').read_text())['package']['version']
    windows=host.endswith('msvc')
    program='microcms.exe' if windows else 'microcms'
    suffix='zip' if windows else 'tar.gz'
    out=args.out.resolve()
    out.mkdir(exist_ok=True,parents=True)
    path=out/f'microcms-{version}-{host}.{suffix}'
    build=['cargo','build','--locked','--offline','--release','--bin','microcms']
    # Keep developer names and local Cargo paths out of compiled panic locations.
    # A fresh target directory also prevents reusing an unmanaged local binary.
    flags = [f"--remap-path-prefix={Path(os.getenv('CARGO_HOME', Path.home()/'.cargo')).resolve()}=/cargo",
             f"--remap-path-prefix={ROOT}=/workspace"]
    if host.endswith('apple-darwin'):
        flags.extend(['-Csplit-debuginfo=off', '-Clink-arg=-Wl,-reproducible,-S'])
    if windows:
        flags.append('-Clink-arg=/Brepro')
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS=chr(31).join(flags), CARGO_NET_OFFLINE='true')
    def compile_in(folder):
        subprocess.run(build+['--target-dir',folder],cwd=ROOT,check=True,env=env)
        return (folder/'release'/program).read_bytes()
    with tempfile.TemporaryDirectory() as scratch:
        work=Path(scratch)
        binary=compile_in(work/'first')
        rebuild=None
        if args.rebuild:
            rebuilt=compile_in(work/'second')
            rebuild={'sha256':digest(rebuilt),'identical':binary==rebuilt}
            if not rebuild['identical'] and host.endswith('apple-darwin'):
                rebuild['difference'] = macho_differences(binary, rebuilt)
            print('Pre-signing rebuild',rebuild,flush=True)
        notice=work/'THIRD_PARTY.txt'
        subprocess.run([sys.executable,'scripts/audit.py','--licenses-only','--notices',notice],cwd=ROOT,check=True)
        files={program:binary,'LICENSE':(ROOT/'LICENSE').read_bytes(),
               'THIRD_PARTY.md':(ROOT/'THIRD_PARTY.md').read_bytes(),'THIRD_PARTY.txt':notice.read_bytes(),
               'SOURCE':(source+'\n').encode()}
        data=pack(files,windows)
        assert data==pack(files,windows)
        path.write_bytes(data)
        check=work/'consumer'
        check.mkdir()
        if windows:
            with zipfile.ZipFile(path) as z:
                assert z.namelist() == list(files)
                for name in files:
                    (check/name).write_bytes(z.read(name))
        else:
            # The writer produces exactly these regular files. Read by trusted
            # name, even on Python versions without tarfile's extraction filter.
            with tarfile.open(path) as tar:
                assert tar.getnames() == list(files)
                for name in files:
                    member = tar.getmember(name)
                    assert member.isfile()
                    assert member.mode == (0o755 if name == program else 0o644)
                    (check/name).write_bytes(tar.extractfile(member).read())
                    (check/name).chmod(member.mode)
        assert all((check/name).read_bytes()==data for name,data in files.items())
        smoke(check/program,version)
    manifest={'sourceSha':source,'version':version,'target':host,'rustc':command('rustc','-V'),
              'executableSha256':digest(binary),'sha256':digest(data),'rebuild':rebuild,
              'binaryBytes':len(binary),'archiveBytes':len(data),'unpackedBytes':sum(map(len,files.values())),
              'cargoLockSha256':digest((ROOT/'Cargo.lock').read_bytes())}
    Path(str(path)+'.json').write_text(json.dumps(manifest,indent=2)+'\n',encoding='utf-8',newline='\n')
    Path(str(path)+'.sha256').write_text(f'{digest(data)}  {path.name}\n',encoding='ascii',newline='\n')
    print(path,manifest)


if __name__=='__main__':
    main()
