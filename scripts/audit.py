#!/usr/bin/env python3
"""Check every locked crate, including target-specific, build and test dependencies.

Requires Python 3.11+, Cargo, rustc and (except --licenses-only) cargo-audit.
The package builder calls --notices to attach the license texts from this build.
"""
import argparse
from collections import defaultdict
from hashlib import sha256
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT / "THIRD_PARTY.md"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
# Reviewed expressions, with the license selected for distribution. Avoid a
# substring check: both sides of AND and every new expression require review.
POLICY = {
    "MIT": "MIT",
    "MIT/Apache-2.0": "MIT",
    "MIT OR Apache-2.0": "MIT",
    "Apache-2.0 OR MIT": "MIT",
    "Apache-2.0 OR ISC OR MIT": "MIT",
    "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT": "MIT",
    "0BSD OR MIT OR Apache-2.0": "MIT",
    "MIT OR Apache-2.0 OR LGPL-2.1-or-later": "MIT",
    "MIT OR Apache-2.0 OR Zlib": "MIT",
    "MIT OR Zlib OR Apache-2.0": "MIT",
    "Zlib OR Apache-2.0 OR MIT": "MIT",
    "Unlicense OR MIT": "MIT",
    "Apache-2.0": "Apache-2.0",
    "Apache-2.0 OR BSL-1.0": "Apache-2.0",
    "Apache-2.0 AND ISC": "Apache-2.0 AND ISC",
    "(MIT OR Apache-2.0) AND Unicode-3.0": "MIT AND Unicode-3.0",
    "Unicode-3.0": "Unicode-3.0",
    "Zlib": "Zlib",
    "ISC": "ISC",
    "BSD-3-Clause": "BSD-3-Clause",
    "CDLA-Permissive-2.0": "CDLA-Permissive-2.0",
}


def run(*cmd):
    return subprocess.check_output(cmd, cwd=ROOT, encoding="utf-8")


def packages():
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text("utf-8"))
    source = [p for p in lock["package"] if "source" in p]
    for package in source:
        if package["source"] != REGISTRY or not re.fullmatch("[a-f0-9]{64}", package.get("checksum", "")):
            raise SystemExit(f"Unreviewed dependency source or checksum for {package['name']}")
    # Do not pass --filter-platform. A package for another CPU still needs review.
    metadata = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1"))
    result = {}
    for package in metadata["packages"]:
        if package["id"] == metadata["resolve"]["root"]:
            continue
        if package["source"] != REGISTRY or package["license"] not in POLICY:
            raise SystemExit(f"Review source and license for {package['name']} ({package['license']})")
        result[package["name"], package["version"]] = package
    if set(result) != {(p["name"], p["version"]) for p in source}:
        raise SystemExit("Cargo metadata and lockfile package sets differ")
    return result


def crate_files(key, package, all_packages):
    folder = Path(package["manifest_path"]).parent
    files = [
        p for p in folder.rglob("*") if p.is_file()
        and p.name.lower().startswith(("license", "notice", "copyright", "copying", "unlicense"))
    ]
    if key[0] == "r-efi":
        # This package carries its MIT license and copyright holders in AUTHORS.
        files.append(folder / "AUTHORS")
    if key == ("defmt-parser", "1.0.0"):
        # parser/README.md links to the workspace MIT file which the parser
        # tarball omits. Verify the copy shipped with its sibling package.
        # https://github.com/knurling-rs/defmt/blob/4a8cdb44891ed57b8ff5a023b6bec7137c48708f/LICENSE-MIT
        sibling = all_packages["defmt", "1.1.1"]
        data = Path(sibling["manifest_path"]).with_name("LICENSE-MIT").read_bytes()
        if sha256(data).hexdigest() != "2710a622a896bba67356913d4d0492cab5465f61b2ecce6d880aeb483834fb50":
            raise SystemExit("Review upstream defmt-parser MIT notice")
        yield "LICENSE-MIT", data.decode("utf-8")
    for path in sorted(files, key=lambda p: p.relative_to(folder).as_posix()):
        if not path.resolve().is_relative_to(folder.resolve()):
            raise SystemExit(f"Invalid license path {path}")
        yield path.relative_to(folder).as_posix(), path.read_text("utf-8")


def inventory(all_packages):
    lines = [
        "# Third-party notices",
        "",
        "The native release and each platform-specific npm package include "
        "`THIRD_PARTY.txt` with the license texts and Rust standard library notices.",
        "This inventory covers every external crate in `Cargo.lock`, including build tools, "
        "tests, and conditional dependencies for other targets.",
        "The selected terms apply to mcms-cli distributions. Some upstream files also "
        "describe other licensing options.",
        "",
        "## Other sources",
        "",
        "- The draft-07 converter follows "
        "[@mrmtsu/microcms-schema-adapter 0.1.0](https://github.com/mrmtsu/microcms-schema-adapter) "
        "(MIT, copyright 2026 mrmtsu).",
        "- The documentation index records filenames from "
        "[microcms-document-mcp-server 0.2.5](https://www.npmjs.com/package/microcms-document-mcp-server/v/0.2.5). "
        "The hash and download URL are in `assets/documents.json`. Article text is retrieved separately. "
        "The CLI license does not cover the [microCMS documentation](https://document.microcms.io/).",
        "",
        "## Review and regeneration",
        "",
        "After reviewing dependency changes, run `python3 scripts/audit.py --update` and check the diff. "
        "Generate release notices with `python3 scripts/audit.py --licenses-only --notices THIRD_PARTY.txt` "
        "using the build toolchain. Both commands require Python 3.11 or later.",
        "Run `python3 scripts/audit.py` in CI with "
        "[cargo-audit](https://rustsec.org/) installed. Unrecognized licenses, missing texts, "
        "a stale inventory, vulnerabilities, and advisory warnings fail the check.",
        "",
        f"## Locked crates ({len(all_packages)})",
        "",
        "| Crate | Version | Declared license | Selected terms |",
        "| --- | --- | --- | --- |",
    ]
    texts = defaultdict(list)
    for key, package in sorted(all_packages.items()):
        name, version = key
        declaration = package["license"]
        lines.append(f"| [{name}](https://crates.io/crates/{name}/{version}) | {version} "
                     f"| {declaration} | {POLICY[declaration]} |")
        files = list(crate_files(key, package, all_packages))
        if not any(len(data.strip()) > 300 for _, data in files):
            raise SystemExit(f"No license text for {name} {version}")
        for path, data in files:
            texts[data.rstrip()].append(f"{name} {version} / {path}")
    return "\n".join(lines) + "\n", texts


class RustNotices(HTMLParser):
    """Extract the bundled standard library notices as plain text."""
    def __init__(self):
        super().__init__()
        self.text = []

    def handle_data(self, data):
        self.text.append(data)


def notices(texts):
    docs = Path(run("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
    rust = RustNotices()
    rust.feed((docs / "COPYRIGHT-library.html").read_text("utf-8"))
    rust.close()
    # The converter's MIT text matches this repository's except for the holder.
    # Compare it to the upstream file so a project license change fails closed.
    upstream = (ROOT / "LICENSE").read_text("utf-8").replace("2026 Yusuke", "2026 mrmtsu", 1)
    if sha256(upstream.encode("utf-8")).hexdigest() != "393d914d94e137192740976a4aa75144b889dabe1e8762dbfe9eb1f1fdacf748":
        raise SystemExit("Review the upstream microcms-schema-adapter MIT license")
    standard_license = (docs / "licenses/MIT.txt").read_text("utf-8").replace(
        "<year> <copyright holders>", "The Rust Project Developers (see https://thanks.rust-lang.org)"
    )
    parts = [
        "mcms-cli third-party license texts",
        "See THIRD_PARTY.md for package versions, source links and the selected terms.",
        "@mrmtsu/microcms-schema-adapter 0.1.0\n" + upstream,
        run("rustc", "--version").strip(),
        standard_license,
        re.sub(r"\n[ \t\n]*\n", "\n\n", "".join(rust.text)).strip(),
    ]
    for text, names in texts.items():
        parts.extend(["=" * 72, "\n".join(names), text])
    return "\n\n".join(parts) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--licenses-only", action="store_true", help="Skip the networked RustSec check")
    parser.add_argument("--update", action="store_true", help="Regenerate THIRD_PARTY.md for review")
    parser.add_argument("--notices", type=Path, help="Write plain-text notices for distribution")
    parser.add_argument("--db", type=Path, help="Directory for the RustSec advisory database")
    options = parser.parse_args()
    all_packages = packages()
    index, texts = inventory(all_packages)
    if options.update:
        INDEX.write_text(index, encoding="utf-8", newline="\n")
    elif not INDEX.exists() or INDEX.read_text("utf-8") != index:
        raise SystemExit("Review dependency changes and regenerate THIRD_PARTY.md with --update")
    print(f"License check passed for {len(all_packages)} external packages", flush=True)
    if options.notices:
        options.notices.parent.mkdir(parents=True, exist_ok=True)
        options.notices.write_text(notices(texts), encoding="utf-8", newline="\n")
    if not options.licenses_only:
        cmd = ["cargo", "audit", "--file", "Cargo.lock", "--deny", "warnings"]
        if options.db:
            cmd.extend(["--db", str(options.db.resolve())])
        subprocess.run(cmd, cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
