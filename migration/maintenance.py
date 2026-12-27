"""Replay a hypothetical Node floor bump, using only temporary trees for edits.

On macOS/Linux with Python 3.12+, Node 24.24.0, npm 11 and a locked release build:
    python3 migration/maintenance.py > migration/maintenance.json
Only npm ci fetches packages. No package scripts or real credentials are used.
"""
import argparse
import difflib
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
BASE = "e731cb05217e9088a27fa0724c2b1ec0b4bb80d2"
PR84 = "4b98dab44da2d88599b0fc383899e1542758312e"
OLD, NEW = "24.24.0", "24.24.1"  # Hypothetical only. Do not assume a published patch.


def run(*args, cwd=ROOT, env=None):
    return subprocess.check_output(args, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                                   text=True).strip()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def isolated(tmp, node_dir):
    return {
        "PATH": os.pathsep.join([str(node_dir), os.defpath]),
        "HOME": str(tmp), "USERPROFILE": str(tmp), "TMPDIR": str(tmp),
        "MICROCMS_CLI_CONFIG_HOME": str(tmp / "empty-config"),
        "MCMS_CLI_SECURITY_COMMAND": str(tmp / "absent"),
        "npm_config_userconfig": str(tmp / "empty-user.npmrc"),
        "npm_config_globalconfig": str(tmp / "empty-global.npmrc"),
        "npm_config_cache": str(tmp / "cache"),
        "npm_config_fetch_retries": "1",
        "npm_config_update_notifier": "false",
    }


def production(old, node, npm, env):
    package = json.loads((old / "package.json").read_bytes())
    opts = ["ci", "--omit=dev", "--ignore-scripts", "--no-audit", "--no-fund"]
    run(node, npm, *opts, cwd=old, env=env)
    modules = old / "node_modules"
    lock = modules / ".package-lock.json"
    installed = json.loads(lock.read_bytes())["packages"]
    versions = set()
    for location, metadata in installed.items():
        actual = json.loads((old / location / "package.json").read_bytes())
        assert metadata["version"] == actual["version"] and not metadata.get("dev")
        versions.add((actual["name"], actual["version"]))
    files = [p for p in modules.rglob("*") if not p.is_symlink() and p.is_file()]
    return {
        "command": "npm " + " ".join(opts),
        "node": run(node, "-v", env=env, cwd=old),
        "nodeExecutableBytes": node.stat().st_size,
        "nodeExecutableSha256": digest(node),
        "npm": run(node, npm, "-v", env=env, cwd=old),
        "packageVersion": package["version"],
        "packageLockSha256": digest(old / "package-lock.json"),
        "directDependencies": len(package["dependencies"]),
        "directOptionalDependencies": len(package["optionalDependencies"]),
        "installedPackageLocations": len(installed),
        "uniqueNameVersionPairs": len(versions),
        "regularFiles": len(files),
        "nodeModulesBytes": sum(p.stat().st_size for p in files),
        "includedHiddenLockBytes": lock.stat().st_size,
        "keytarInstalled": (modules / "keytar/package.json").is_file(),
        "nativeBindingFiles": len([p for p in files if p.suffix == ".node"]),
        "method": "Logical bytes, including hidden lock, excluding symlinks, npm cache and CLI. "
                  "Lifecycle scripts skipped. Optional native builds may increase the installed size. "
                  "Node is shared and measured separately. npm itself is excluded.",
    }


def archive(old):
    data = subprocess.check_output(["git", "archive", BASE], cwd=ROOT)
    with tarfile.open(fileobj=io.BytesIO(data)) as files:
        files.extractall(old, filter="data")


def history():
    changes = {}
    for line in run("git", "diff", "--numstat", PR84 + "^", PR84).splitlines():
        added, removed, path = line.split("\t")
        changes[path] = {"additions": int(added), "deletions": int(removed)}
    for line in run("git", "diff", "--name-status", BASE, "--", *changes).splitlines():
        status, path = line.split("\t")
        changes[path]["migrationStatus"] = status
    assert len(changes) == 10
    return {
        "commit": PR84, "changedFiles": len(changes), "changes": changes,
        "additions": sum(f["additions"] for f in changes.values()),
        "deletions": sum(f["deletions"] for f in changes.values()),
        "scope": "Node 26.15.0 to 26.15.1 plus cross-spawn and semver. "
                 "migrationStatus is git diff --name-status from the TS baseline to this checkout.",
    }


def edit(tree, path, find, replacement):
    file = tree / path
    before = file.read_text()
    after = before.replace(find, replacement)
    assert after != before, path
    file.write_text(after)
    return list(difflib.unified_diff(before.splitlines(), after.splitlines(),
                                     fromfile="a/" + path, tofile="b/" + path, n=0, lineterm=""))


def replay(old, node, env, files):
    def probe():
        script = """
            import { isSupportedNodeVersion as accepts } from './src/core/node-version.ts';
            console.log(JSON.stringify(Object.fromEntries(process.argv.slice(1).map(
                v => [v, accepts(v)]))));
        """
        return json.loads(run(node, "--experimental-strip-types", "--input-type=module",
                              "-e", script, OLD, NEW, cwd=old, env=env))

    before = probe()
    marker = "## [Unreleased]\n\n"
    special = {
        "src/core/node-version.ts": ("[24, [24, 0]]", "[24, [24, 1]]"),
        "tests/unit/node-version.test.ts": (
            f'["{OLD}", true]', f'["{OLD}", false],\n    ["{NEW}", true]'),
        "CHANGELOG.md": (marker, marker + "### Security\n\n"
                         f"- Require Node.js {NEW} or newer on the 24.x line.\n\n"),
        "CHANGELOG.ja.md": (marker, marker + "### セキュリティ\n\n"
                            f"- Node.js 24.x の最小対応バージョンを {NEW} に引き上げた。\n\n"),
    }
    diffs = {path: edit(old, path, *special.get(path, (OLD, NEW))) for path in files}
    after = probe()
    assert before == {OLD: True, NEW: True} and after == {OLD: False, NEW: True}
    pkg = json.loads((old / "package.json").read_bytes())
    lock = json.loads((old / "package-lock.json").read_bytes())
    assert pkg["engines"] == lock["packages"][""]["engines"]
    added = sum(s.startswith("+") and not s.startswith("+++") for d in diffs.values() for s in d)
    removed = sum(s.startswith("-") and not s.startswith("---") for d in diffs.values() for s in d)
    return {
        "changedFiles": len(diffs), "changelogsIncluded": 2, "diffs": diffs,
        "additions": added, "deletions": removed,
        "isSupportedNodeVersion": {"before": before, "after": after},
        "inferredNpmReleasesForNewGuard": 1,
        "scope": "Hypothetical patch only. Real guard executed with version strings. "
                 "Shipping the changed guard would require rebuilding and publishing the CLI. "
                 "Users also update their Node runtime. No release or runtime update performed.",
    }


def rust_dependencies():
    def count(*args):
        tree = run("cargo", "tree", "--locked", "--offline", "--edges", "normal",
                   "--prefix", "none", "--format", "{p}", *args)
        return len({tuple(row.split()[:2]) for row in tree.splitlines()[1:]})

    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())
    return {
        "cargoLockSha256": digest(ROOT / "Cargo.lock"),
        "hostDirectNormal": count("--depth", "1"),
        "hostNormalNameVersionPairs": count(),
        "lockedExternalIncludingBuildDevAndOtherTargets": sum(
            "source" in pkg for pkg in lock["package"]),
        "method": "cargo tree --locked --offline --edges normal on this host, "
                  "excluding root. These crates are build inputs. They are not npm install counts.",
    }


def native(home, binary, env):
    # No Node in the execution environment. Compare a spec read before and after
    # staging optional CI overrides, with a short-lived copy of the release.
    exe = home / "microcms"
    shutil.copy2(binary, exe)
    env = {**env, "PATH": str(home / "empty-path")}

    def probe():
        result = json.loads(run(exe, "spec", "--json", cwd=home, env=env))
        assert result["ok"] is True
        return digest(exe), result["data"]

    original, spec = probe()
    package = json.loads((ROOT / "package.json").read_bytes())
    assert package["version"] == tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    assert not package.get("engines", {}).get("node")
    scope = ["src", "Cargo.toml", "Cargo.lock", "npm", "package.json", "package-lock.json",
             ".github/workflows", "README.md", "README.ja.md", "CONTRIBUTING.md"]
    files = run("git", "ls-files", "--", *scope).splitlines()
    pins = [path for path in files if OLD in (ROOT / path).read_text()]
    assert not pins, pins
    jobs = {}
    for workflow, selector in [("ci", "24.x"), ("npm", "24")]:
        path = f".github/workflows/{workflow}.yml"
        (home / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / path, home / path)
        delta = edit(home, path, f"node-version: '{selector}'", f"node-version: '{NEW}'")
        jobs[workflow] = {
            "selector": selector,
            "jobs": sum(line.startswith("+ ") for line in delta),
            "requiredFileChangesWithFloatingSelector": 0,
            "optionalExactPinDiff": delta,
        }
    assert probe() == (original, spec)
    return {
        "version": package["version"], "scanScope": scope, "oldPatchPins": pins,
        "native": {
            "requiredFileChanges": len(pins), "inferredRedistributions": 0,
            "binaryBytes": exe.stat().st_size, "binarySha256": original,
            "specOkWithoutNodeBeforeAndAfter": True, "dependencies": rust_dependencies(),
        },
        "npm": {
            "runtimeDependencies": len(package.get("dependencies", {})),
            "optionalPlatformPackages": len(package["optionalDependencies"]),
            "requiredLauncherChanges": 0, "inferredPackageReleases": 0,
            "userAction": "Update Node separately for the launcher. Direct installs skip Node.",
        },
        "nodeJobs": jobs,
        "scope": "The transition comparison and npm smoke tests use ci.yml. npm.yml packages and publishes. "
                 "Existing selectors admit a new patch but can select an older cached runtime. "
                 "For an enforced patch, verify the runner version or pin explicitly as simulated. "
                 "No job was dispatched. A Node-only update leaves native and npm artifacts "
                 "unchanged. Security updates to compiled Rust dependencies may require rebuilding "
                 "all platforms and redistributing binaries.",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/microcms")
    parser.add_argument("--npm-cli", type=Path, help="Path to npm-cli.js for nonstandard Node installs")
    args = parser.parse_args()
    node = Path(run("node", "-p", "process.execPath"))
    npm = args.npm_cli or node.parents[1] / "lib/node_modules/npm/bin/npm-cli.js"
    with tempfile.TemporaryDirectory() as root:
        home = Path(root)
        old = home / "ts"
        env = isolated(home, node.parent)
        archive(old)
        pr = history()
        result = {
            "host": platform.platform(), "rustc": run("rustc", "-Vv"),
            "baseline": BASE, "pr84": pr,
            "simulation": {"from": OLD, "to": NEW, "hypothetical": True},
            "rust": native(home, args.binary, env),
            "tsInstall": production(old, node, npm.resolve(), env),
            "tsSimulation": replay(old, node, env, pr["changes"]),
        }
        print(json.dumps(result, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
