"""Verify native jobs as one release and prepare checksums and a Homebrew tap."""

import argparse
import json
from pathlib import Path
import re

from archive import ROOT, TARGETS, VERSION, command, digest, filename, program, unpack


def verify(path, target, source, require_rebuild):
    data = path.read_bytes()
    checksum = digest(data)
    if Path(str(path) + ".sha256").read_bytes() != f"{checksum}  {path.name}\n".encode():
        raise SystemExit(f"Archive checksum failed: {path.name}")
    files = unpack(path, target, source)
    binary = files[program(target)]
    manifest = json.loads(Path(str(path) + ".json").read_bytes())
    expected = {
        "version": VERSION, "target": target, "sourceSha": source,
        "sha256": checksum, "executableSha256": digest(binary),
        "cargoLockSha256": digest((ROOT / "Cargo.lock").read_bytes()),
        "archiveBytes": len(data), "binaryBytes": len(binary),
        "unpackedBytes": sum(map(len, files.values())),
    }
    for key, value in expected.items():
        if manifest.get(key) != value:
            raise SystemExit(f"Invalid {key} in {path.name}.json")
    rebuild = manifest.get("rebuild")
    if require_rebuild or rebuild is not None:
        if not rebuild or rebuild.get("identical") is not True or rebuild.get("sha256") != digest(binary):
            raise SystemExit(f"Missing or non-identical rebuild: {path.name}")
    return checksum


def formula(checksums):
    # There is no separate source build, bottle server or tap credential in this project.
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]+)?", VERSION):
        raise SystemExit("Review release version before generating a formula")
    repo = "https://github.com/mrmtsu/mcms-cli"
    # Homebrew reads the version from the URL and its strict audit rejects a repeated one.
    lines = [
        "class McmsCli < Formula",
        '  desc "Unofficial command-line client for microCMS"',
        f'  homepage "{repo}"',
        '  license "MIT"',
    ]
    for os, platform in (("macos", "apple-darwin"), ("linux", "unknown-linux-musl")):
        lines.extend(["", f"  on_{os} do"])
        for arch, cpu in (("arm", "aarch64"), ("intel", "x86_64")):
            target = f"{cpu}-{platform}"
            lines.extend([
                f"    on_{arch} do",
                f'      url "{repo}/releases/download/v{VERSION}/{filename(target)}"',
                f'      sha256 "{checksums[target]}"',
                "    end",
            ])
        lines.append("  end")
    lines.extend([
        "",
        "  def install",
        '    bin.install "microcms"',
        '    pkgshare.install "skills", "LICENSE", "THIRD_PARTY.md", "THIRD_PARTY.txt", "SOURCE"',
        '    pkgshare.install "distribution" if OS.linux?',
        "  end",
        "",
        "  test do",
        '    assert_match version.to_s, shell_output("#{bin}/microcms --version")',
        "  end",
        "end",
    ])
    return "\n".join(lines) + "\n"


def assemble(artifacts, out, source, require_rebuild):
    expected = {filename(t) + ext for t in TARGETS for ext in ("", ".sha256", ".json")}
    paths = sorted(artifacts.iterdir())
    if {p.name for p in paths} != expected or any(p.is_symlink() or not p.is_file() for p in paths):
        raise SystemExit("Unexpected release files")
    checksums = {t: verify(artifacts / filename(t), t, source, require_rebuild) for t in TARGETS}
    sums = "".join(f"{digest(p.read_bytes())}  {p.name}\n" for p in paths)
    (out / "Formula").mkdir(parents=True, exist_ok=True)
    (out / "Formula/mcms-cli.rb").write_text(formula(checksums), encoding="utf-8", newline="\n")
    (out / "SHA256SUMS").write_bytes(sums.encode())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", type=Path, default=ROOT / "artifacts")
    parser.add_argument("--out", type=Path, default=ROOT / "target/release-index")
    parser.add_argument("--require-rebuild", action="store_true")
    args = parser.parse_args()
    assemble(args.artifacts, args.out, command("git", "rev-parse", "HEAD"), args.require_rebuild)
    print(VERSION)
