"""Historical repository inventory for the Rust port. Python 3.11+ and Git only.

From the repository root, with all three commits available locally:
    python3 maintenance.py <native-commit> > maintenance.json
Or use --repo /path/to/microcms-cli. No checkout, install, build or network required.
The two earlier revisions are immutable. The third is resolved once, before counting.
"""

import argparse
import json
from pathlib import Path
import subprocess
import tomllib


TYPESCRIPT = "e731cb05217e9088a27fa0724c2b1ec0b4bb80d2"
COMPATIBLE_RUST = "3a8d4ce05db2ff296eb0c0803745cbdf1906e27c"

# Exclusive file groups. Inline test lines have a separate subtotal below.
GROUPS = {
    "production": "TS/Rust source under src/, including shared runtime and mock support. Excludes test modules and standalone skill generation tools.",
    "assets": "assets/ plus src/ resources such as JSON, browser JS and CSS. Includes templates and compact data files.",
    "tests": "Standalone tests, helpers and src/**/tests.rs. Excludes test fixtures and packaging tests.",
    "fixtures": "tests/fixtures/ including executable fakes, input data and expected results.",
    "distribution": "Release archive, packaging, publishing and launcher code. Includes npm/ and scripts/archive.py and scripts/release.py.",
    "distributionTests": "Packaging tests in npm/ and scripts/test_*.py.",
    "workflows": "GitHub Actions workflows, including release workflows.",
    "scripts": "Development scripts, Git hooks and dedicated index and skill generators, excluding packaging and migration tools.",
    "migrationTools": "All scripts in migration/, including the comparison suite used in CI and one-off measurement tools.",
    "manifests": "Root package manifests, including inline npm scripts.",
    "locks": "Dependency lockfiles, including both JS lockfiles where present.",
    "configuration": "Other project configuration, dotfiles, GitHub templates and dependency automation.",
    "skills": "Generated agent skill and its versioned references under skills/.",
    "documentation": "User and contributor documentation, distribution instructions and changelogs.",
    "licenses": "Project license and bundled third-party notices.",
    "archive": "history/ and non-script migration/ records, including guides and historic results. Reported separately from the current product.",
}
METHOD = {
    "unit": "Git blobs at each resolved commit, independent of checkout line endings and local changes. Physical lines include comments and blank lines. Count each LF plus one for an unterminated final line. Bytes are uncompressed blob sizes.",
    "scope": "All tracked paths. Untracked and ignored build outputs, installed dependencies, caches and CI artifacts are absent. A path is counted once even if another path uses identical bytes.",
    "active": "All groups except archive. Includes manifests, lockfiles, fixtures, generated documentation and notices because they are versioned deliverables or build inputs. migrationTools includes one-off scripts, so also see activeWithoutMigrationTools.",
    "embeddedTests": "For these formatted Rust sources, split the trailing #[cfg(test)] mod tests { ... } or the two-line external mod tests declaration. Only the lines and bytes move. Files remain in production. embeddedTestFiles counts mixed files and must not be added to active.files.",
    "rollups": "Each total is independent. Do not add overlapping totals. srcDirectory and scriptsDirectory are unadjusted path counts. testsWithEmbedded counts standalone test files and test lines inside source files, excluding fixtures and distribution tests.",
    "dependencies": "Direct names are unique per manifest section, across all targets. npm optionals in compatible Rust are first-party OS binary packages. Cargo dependencies are build inputs, not packages installed by CLI users. Lock counts include development, optional and other-platform entries. Root projects are excluded. npm uses package-lock.json only to avoid counting the pnpm resolution twice. A missing manifest or lock is represented by null, not zero.",
    "interpretation": "Inventory, not engineering hours or functional test counts. TS includes templates, completion and help text in source. Rust also uses assets/. Compare productionWithAssets as well as source alone. Compact JSON, comments and formatter changes affect physical lines. Use bytes and the path ledger to check outliers.",
}


def git(repo, *args):
    return subprocess.check_output(
        ["git", "-C", str(repo), "--no-replace-objects", *args],
        stdin=subprocess.DEVNULL,
    )


def group(path):
    if path.startswith("history/"):
        return "archive"
    if path.startswith("migration/"):
        return "migrationTools" if path.endswith((".py", ".mjs", ".sh")) else "archive"
    if path.startswith("tests/fixtures/"):
        return "fixtures"
    if path.startswith("tests/") or (path.startswith("src/") and path.endswith("/tests.rs")):
        return "tests"
    if path in ("examples/docs-index.rs", "src/bin/generate-skill.rs", "src/core/agent-skill.ts"):
        return "scripts"
    if path.startswith("src/") and path.endswith((".rs", ".ts")):
        return "production"
    if path.startswith(("src/", "assets/")):
        return "assets"
    if path.startswith(".github/workflows/"):
        return "workflows"
    if path.startswith(("npm/test_", "scripts/test_")):
        return "distributionTests"
    if path.startswith("npm/") or path in ("scripts/archive.py", "scripts/release.py"):
        return "distribution"
    if path.startswith(("scripts/", ".githooks/")):
        return "scripts"
    if path in ("Cargo.toml", "package.json"):
        return "manifests"
    if path in ("Cargo.lock", "package-lock.json", "pnpm-lock.yaml"):
        return "locks"
    if path.startswith("skills/"):
        return "skills"
    if path in ("LICENSE", "THIRD_PARTY.md", "distribution/musl-COPYRIGHT"):
        return "licenses"
    if path.startswith(".") or path.startswith(("tsconfig", "vitest.config")):
        return "configuration"
    if path.endswith(".md"):
        return "documentation"
    if path.startswith("distribution/"):
        return "distribution"
    raise ValueError(f"Review unclassified file: {path}")


def test_section(path, data):
    """Handle the two rustfmt layouts in this comparison, refusing ambiguous cases."""
    lines = data.splitlines(keepends=True)
    markers = [i for i, line in enumerate(lines) if line.strip() == b"#[cfg(test)]"]
    if not markers:
        return b""
    if len(markers) == 1:
        start = markers[0]
        declaration = lines[start + 1].rstrip()
        if declaration == b"mod tests;":
            return b"".join(lines[start:start + 2])
        if declaration == b"mod tests {":
            closing = [i for i in range(start + 2, len(lines)) if lines[i].rstrip() == b"}"]
            if closing == [len(lines) - 1]:
                return b"".join(lines[start:])
    raise ValueError(f"Review #[cfg(test)] layout: {path}")


def size(data, files=1):
    return {
        "files": files,
        "lines": data.count(b"\n") + int(bool(data) and not data.endswith(b"\n")),
        "bytes": len(data),
    }


def total(items):
    result = size(b"", 0)
    for item in items:
        for key in result:
            result[key] += item[key]
    return result


def direct(groups):
    return {key: {"count": len(names), "names": sorted(names)} for key, names in groups.items()}


def dependencies(blobs):
    result = {"npm": None, "cargo": None}
    if "package.json" in blobs:
        package = json.loads(blobs["package.json"])
        groups = {
            key: set(package.get(key, {}))
            for key in ("dependencies", "optionalDependencies", "devDependencies", "peerDependencies")
        }
        locked = None
        if "package-lock.json" in blobs:
            entries = json.loads(blobs["package-lock.json"])["packages"]
            packages = {
                path: (meta.get("name", path.rsplit("node_modules/", 1)[-1]), meta["version"])
                for path, meta in entries.items() if path
            }
            locked = {
                "externalLocations": len(packages),
                "uniqueNameVersionPairs": len(set(packages.values())),
                "nonDevNameVersionPairs": len({
                    pair for path, pair in packages.items() if not entries[path].get("dev")
                }),
            }
        result["npm"] = {
            "direct": direct(groups),
            "allDirectNames": len(set.union(*groups.values())),
            "packageScripts": sorted(package.get("scripts", {})),
            "lock": locked,
        }
    if "Cargo.toml" in blobs:
        package = tomllib.loads(blobs["Cargo.toml"].decode())
        targets = list(package.get("target", {}).values())
        groups = {
            section: {name for table in [package, *targets] for name in table.get(section, {})}
            for section in ("dependencies", "dev-dependencies", "build-dependencies")
        }
        locked = None
        if "Cargo.lock" in blobs:
            entries = tomllib.loads(blobs["Cargo.lock"].decode())["package"]
            external = [p for p in entries if "source" in p]
            locked = {
                "externalEntries": len(external),
                "uniqueNameVersionPairs": len({(p["name"], p["version"]) for p in external}),
            }
        result["cargo"] = {
            "direct": direct(groups),
            "allDirectNames": len(set.union(*groups.values())),
            "targetOnlyNormal": sorted(groups["dependencies"] - set(package.get("dependencies", {}))),
            "lock": locked,
        }
    return result


def inventory(repo, commit, cache):
    entries = git(repo, "ls-tree", "-r", "-z", "--full-tree", commit)
    ledger, manifests = {}, {}
    mixed = []
    for raw in entries.split(b"\0"):
        if not raw:
            continue
        meta, raw_path = raw.split(b"\t", 1)
        mode, kind, oid = meta.decode().split()
        path = raw_path.decode()
        if kind != "blob" or mode not in ("100644", "100755"):
            raise ValueError(f"Review non-regular path: {path}")
        if oid not in cache:
            cache[oid] = git(repo, "show", "--no-ext-diff", "--no-textconv", oid)
        data = cache[oid]
        if b"\0" in data:
            raise ValueError(f"Review binary file: {path}")
        category = group(path)
        item = {"group": category, **size(data)}
        if category in ("manifests", "locks"):
            manifests[path] = data
        if category == "production" and path.endswith(".rs"):
            part = test_section(path, data)
            if part:
                item["embeddedTests"] = size(part, 0)
                mixed.append(item["embeddedTests"])
        ledger[path] = item

    by_group = {
        key: total(item for item in ledger.values() if item["group"] == key)
        for key in GROUPS
    }
    by_group["embeddedTests"] = total(mixed)
    for field, amount in by_group["embeddedTests"].items():
        by_group["production"][field] -= amount

    def combine(*keys):
        return total(by_group[key] for key in keys)

    current = [key for key in by_group if key != "archive"]
    sums = {
        "tracked": total(ledger.values()),
        "active": combine(*current),
        "activeWithoutMigrationTools": combine(*(k for k in current if k != "migrationTools")),
        "srcDirectory": total(v for p, v in ledger.items() if p.startswith("src/")),
        "scriptsDirectory": total(v for p, v in ledger.items() if p.startswith("scripts/")),
        "productionWithAssets": combine("production", "assets"),
        "testsWithEmbedded": combine("tests", "embeddedTests"),
        "testsWithEmbeddedAndFixtures": combine("tests", "embeddedTests", "fixtures"),
        "distributionWithTests": combine("distribution", "distributionTests"),
        "toolingAndWorkflows": combine("scripts", "migrationTools", "distribution", "distributionTests", "workflows"),
    }
    if total(by_group.values()) != sums["tracked"]:
        raise ValueError("File groups do not reconcile with the Git tree")
    return {
        "commit": commit,
        "totals": sums,
        "groups": by_group,
        "embeddedTestFiles": len(mixed),
        "dependencies": dependencies(manifests),
        "paths": ledger,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("revision", help="Native Rust commit, tag or local branch to measure")
    parser.add_argument("--repo", type=Path, default=Path.cwd(), help="Local repository path")
    args = parser.parse_args()
    native = git(args.repo, "rev-parse", "--verify", "--end-of-options", args.revision + "^{commit}").decode().strip()
    cache = {}
    stages = {
        key: inventory(args.repo, revision, cache)
        for key, revision in (
            ("typescript", TYPESCRIPT),
            ("compatibleRust", COMPATIBLE_RUST),
            ("nativeRust", native),
        )
    }
    print(json.dumps({"method": METHOD, "groups": GROUPS, "stages": stages}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
