"""Build optional npm tarballs *only* from checked, local native release archives."""
import argparse
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = json.loads((ROOT / "package.json").read_text("utf8"))
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["package"]["version"]
TARGETS = {
    "darwin-arm64": "aarch64-apple-darwin",
    "darwin-x64": "x86_64-apple-darwin",
    "linux-arm64": "aarch64-unknown-linux-gnu",
    "linux-x64": "x86_64-unknown-linux-gnu",
    "win32-x64": "x86_64-pc-windows-msvc",
}
NAME = PACKAGE["name"]


def check(condition, message):
    if not condition:
        raise SystemExit(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def npm_env(home, node):
    # No credentials, real HOME, package manager hooks, or registry access.
    env = {k: os.environ[k] for k in ("SystemRoot", "ComSpec", "PATHEXT") if k in os.environ}
    env.update({
        "PATH": str(node.parent) + os.pathsep + os.environ["PATH"],
        "HOME": str(home), "USERPROFILE": str(home), "TMPDIR": str(home),
        "TEMP": str(home), "TMP": str(home),
        "MICROCMS_CLI_CONFIG_HOME": str(home / "config"),
        "MCMS_CLI_SECURITY_COMMAND": str(home / "no-keychain"),
        "npm_config_cache": str(home / "cache"),
        "npm_config_userconfig": str(home / "empty.npmrc"),
        "npm_config_offline": "true", "npm_config_ignore_scripts": "true",
        "npm_config_audit": "false", "npm_config_fund": "false",
        "npm_config_update_notifier": "false",
    })
    return env


def archive_files(base, key, source_sha):
    triple = TARGETS[key]
    win = key.startswith("win32-")
    suffix = "zip" if win else "tar.gz"
    name = f"microcms-{VERSION}-{triple}.{suffix}"
    path = base / name
    if not path.is_file():
        path = base / f"microcms-{triple}" / name
    manifest = json.loads(Path(str(path) + ".json").read_text("utf8"))
    archive_hash = digest(path.read_bytes())
    check(Path(str(path) + ".sha256").read_bytes() == f"{archive_hash}  {name}\n".encode("ascii"),
          f"{name} checksum failed")
    for field, expected in [("sha256", archive_hash), ("sourceSha", source_sha),
                            ("target", triple), ("version", VERSION),
                            ("cargoLockSha256", digest((ROOT / "Cargo.lock").read_bytes()))]:
        check(manifest.get(field) == expected, f"{name} unexpected manifest {field}")

    # Do not extract arbitrary archive paths or follow archive links.
    program = "microcms.exe" if win else "microcms"
    names = [program, "LICENSE", "THIRD_PARTY.md", "THIRD_PARTY.txt", "SOURCE"]
    if win:
        with zipfile.ZipFile(path) as z:
            check(sorted(z.namelist()) == sorted(names), "Unexpected ZIP members")
            check(all(stat.S_IFMT(entry.external_attr >> 16) in (0, stat.S_IFREG)
                      for entry in z.infolist()), "Expected regular files")
            files = {k: z.read(k) for k in names}
    else:
        with tarfile.open(path) as t:
            check(sorted(t.getnames()) == sorted(names), "Unexpected tar members")
            check(all(t.getmember(k).isfile() for k in names), "Expected regular files")
            files = {k: t.extractfile(k).read() for k in names}
    check(files["SOURCE"] == (source_sha + "\n").encode("ascii"), "Wrong archive source")
    check(digest(files[program]) == manifest["executableSha256"], "Native executable hash mismatch")
    return files, program


def npm_tool(program, env):
    if os.name == "nt":
        # Invoke npm's JavaScript entry directly to avoid cmd.exe interpreting
        # shell metacharacters in file names during the Windows tests.
        base = Path(env["PATH"].split(os.pathsep)[0])
        script = base / "node_modules" / "npm" / "bin" / f"{program}-cli.js"
        return [str(base / "node.exe"), str(script)]
    return [program]


def pack(folder, dist, env):
    output = subprocess.check_output(
        [*npm_tool("npm", env), "pack", "--json", "--pack-destination", str(dist)],
        env=env, cwd=folder, text=True, encoding="utf8",
    )
    meta, = json.loads(output)
    check(meta["version"] == VERSION, "Packed wrong version")
    print(json.dumps({k: meta[k] for k in ("name", "version", "filename", "size", "unpackedSize", "integrity")}))
    return dist / meta["filename"]


def native_package(home, dist, env, key, files, program):
    staging = home / key
    staging.mkdir()
    platform, arch = key.split("-")
    manifest = {
        "name": f"{NAME}-{key}", "version": VERSION,
        "description": f"Native microcms executable for {key}",
        "os": [platform], "cpu": [arch], "license": PACKAGE["license"],
        "repository": PACKAGE["repository"], "files": list(files),
    }
    if platform == "linux":
        manifest["libc"] = "glibc"
    (staging / "package.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf8")
    for name, data in files.items():
        (staging / name).write_bytes(data)
    (staging / program).chmod(0o755)
    tarball = pack(staging, dist, env)
    with tarfile.open(tarball) as t:
        for name, data in files.items():
            check(t.extractfile("package/" + name).read() == data, f"{name} changed in npm pack")
        check(t.getmember("package/" + program).mode & 0o111 or os.name == "nt",
              "Native executable bit lost")
    return tarball


def test_local(home, env, wrapper, native, host, binary_hash, node):
    # Install both local tarballs into an empty project. The exact version
    # resolves locally with npm's registry disabled, even with an empty cache.
    project = home / "local install"
    project.mkdir()
    (project / "package.json").write_text('{"private":true}', encoding="utf8")
    subprocess.run([*npm_tool("npm", env), "install", "--offline", "--include=optional", str(native), str(wrapper)],
                   cwd=project, env=env, check=True)
    exe = "microcms.exe" if host.startswith("win32-") else "microcms"
    installed = project / "node_modules" / f"{NAME}-{host}" / exe
    check(digest(installed.read_bytes()) == binary_hash, "Installed executable differs from direct release")
    if os.name != "nt":
        check(os.access(installed, os.X_OK), "Installed executable lost execute permissions")
    launcher = project / "node_modules" / NAME / "npm" / "launch.cjs"
    check((launcher.parents[1] / "skills/mcms-cli/SKILL.md").is_file(), "Missing Agent Skill")

    def invoke(args, stdin="", cwd=project, program="microcms"):
        return subprocess.run([*npm_tool("npx", env), "--offline", program, *args], cwd=cwd,
                              input=stdin, env=env, capture_output=True, encoding="utf8")

    auth = invoke(["--service-domain", "mock", "auth", "status", "--api-key-stdin", "--json"],
                  stdin="fake-stdin-token\n", program=NAME)
    check("fake-stdin-token" not in auth.stdout + auth.stderr, "A secret appeared in npx output")
    check(auth.returncode == 0, "npx package invocation failed: " + auth.stderr)
    reply = json.loads(auth.stdout)
    check(reply["ok"] is True and reply["data"]["apiKeySourceDetail"] == "stdin", "stdin lost")
    result = invoke(["spec", "--json"])
    check(result.returncode == 0 and json.loads(result.stdout)["ok"] is True,
          "npx microcms spec failed: " + result.stderr)

    before = "before $1.json"
    after = "差分 & after.json"
    fixture = ROOT / "tests/fixtures/analysis/saved.json"
    shutil.copyfile(fixture, project / before)
    doc = json.loads(fixture.read_text("utf8"))
    doc["contents"][0]["records"][0]["name"] = "changed"
    (project / after).write_text(json.dumps(doc), encoding="utf8")
    result = invoke(["content", "snapshot", "diff", before, after, "--exit-code", "--json"])
    check(result.returncode == 1, "Diff exit code not preserved")
    reply = json.loads(result.stdout)
    check(reply["ok"] is True and reply["data"]["hasDiff"] is True and
          reply["data"]["after"]["path"] == after, "Arguments changed")
    result = invoke(["content", "snapshot", "--json"])
    check(result.returncode == 2 and not result.stdout and json.loads(result.stderr)["ok"] is False,
          f"Input error or stderr lost {result!r}")

    unsupported = subprocess.run([node, "-e", "require(process.argv[1])('unsupported','cpu')", launcher],
                                 cwd=project, env=env, capture_output=True, encoding="utf8")
    check(unsupported.returncode != 0 and "Unsupported platform" in unsupported.stderr,
          "Missing unsupported-platform guidance")
    omitted = home / "omitted"
    omitted.mkdir()
    (omitted / "package.json").write_text('{"private":true}', encoding="utf8")
    subprocess.run([*npm_tool("npm", env), "install", "--offline", "--omit=optional", str(wrapper)],
                   cwd=omitted, env=env, check=True)
    result = invoke(["spec", "--json"], cwd=omitted)
    check(result.returncode != 0 and "--include=optional" in result.stderr,
          "Missing --omit=optional guidance")
    print(f"offline npm install / npx OK ({host}), executable SHA-256 {binary_hash}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--all", action="store_true", help="Require all five release targets")
    parser.add_argument("--test", action="store_true", help="Test local npm install and npx on host")
    parser.add_argument("--artifacts", default=ROOT / "artifacts", type=Path)
    args = parser.parse_args()
    artifacts = args.artifacts.resolve()
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    check(re.fullmatch("[0-9a-f]{40}", source), "Expected full source SHA")
    changes = subprocess.check_output(
        ["git", "status", "--porcelain", "--untracked-files=all", "--", "npm", "skills", "LICENSE",
         "README.md", "README.ja.md", "package.json", "Cargo.toml", "Cargo.lock"], cwd=ROOT,
    )
    check(not changes, "Commit launcher, package metadata and Skill changes before packing")
    check(PACKAGE["version"] == VERSION, "Update package.json version to match Cargo.toml")
    check(PACKAGE["optionalDependencies"] == {NAME + "-" + k: VERSION for k in TARGETS},
          "Pin every native package to the Cargo version")
    node = Path(subprocess.check_output(["node", "-p", "process.execPath"], text=True).strip())
    host = subprocess.check_output([node, "-p", "process.platform+'-'+process.arch"], text=True).strip()
    check(host in TARGETS, f"Unsupported packaging host {host}")
    dist = artifacts / "npm"
    dist.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        env = npm_env(home, node)
        wrapper = pack(ROOT, dist, env)
        pack_list = []
        for key in TARGETS if args.all else [host]:
            files, program = archive_files(artifacts, key, source)
            tarball = native_package(home, dist, env, key, files, program)
            pack_list.append(tarball)
            if key == host and args.test:
                test_local(home, env, wrapper, tarball, host, digest(files[program]), node)
        pack_list.append(wrapper)
        # Publish native packages first so the launcher always has its dependencies.
        checksums = "".join(f"{digest(path.read_bytes())}  {path.name}\n" for path in pack_list)
        (dist / "SHA256SUMS").write_text(checksums, encoding="utf8")


if __name__ == "__main__":
    main()
