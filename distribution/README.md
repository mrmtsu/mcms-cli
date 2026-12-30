# Native distribution

[日本語](README.ja.md) · [Project README](../README.md)

The primary distribution channel is [GitHub Releases](https://github.com/mrmtsu/mcms-cli/releases).
Native archives are available from 0.13.0. Only `microcms` (`microcms.exe` on Windows)
is required at runtime.

| Method | Systems | Checks | Update | Agent Skill |
| --- | --- | --- | --- | --- |
| [Homebrew](#homebrew) | macOS, Linux | SHA-256 | `brew upgrade` | In `share/mcms-cli` |
| [Install script](#install-script) | macOS, Linux, WSL | SHA-256 | Run it again | Not installed |
| [mise](#mise) | macOS, Linux, Windows | Done by mise | `mise upgrade` | Next to the executable |
| [Manual](#download-and-verify) | All | Attestation and SHA-256 | Repeat the steps | In the archive |

## Install script

[install.sh](../install.sh) needs `curl`, `tar` and either `sha256sum` or `shasum`.

```sh
curl -fsSL https://raw.githubusercontent.com/mrmtsu/mcms-cli/main/install.sh | sh
```

Pass options after `sh -s --`. In CI, pin the version and name a directory on `PATH`:

```sh
curl -fsSL https://raw.githubusercontent.com/mrmtsu/mcms-cli/main/install.sh |
  sh -s -- --version 0.13.0 --bin-dir "$HOME/.local/bin"
```

The script reads the release's `SHA256SUMS`, downloads one archive and compares its
SHA-256. It runs the extracted `microcms --version` before replacing the previous file,
so a failed run leaves that file unchanged. It stops if the destination is a symbolic
link, because another tool may manage it. It reports when `PATH` does not lead to the
new file. To update, run it again. To uninstall, delete `~/.local/bin/microcms`.

The archive and its checksum come from the same release, so the script detects a damaged
download but not a compromised repository. To check the origin as well, use the
attestation steps below. The script does not install the Skill or the license files.
Both are in the archive.

## Download and verify

An archive is named `mcms-cli-<version>-<target>.<extension>`. The tag adds a leading
`v`. Each archive has a matching `.sha256` and `.json` file. The latter records the source
commit, compiler, lockfile hash, executable hash, sizes and rebuild result.

| System | CPU | Target | Extension |
| --- | --- | --- | --- |
| macOS | Apple Silicon | `aarch64-apple-darwin` | `tar.gz` |
| macOS | Intel | `x86_64-apple-darwin` | `tar.gz` |
| Linux | ARM64 | `aarch64-unknown-linux-musl` | `tar.gz` |
| Linux | x86-64 | `x86_64-unknown-linux-musl` | `tar.gz` |
| Windows | x86-64 | `x86_64-pc-windows-msvc` | `zip` |

Choose the target with `uname -sm` on macOS/Linux. In an empty directory, set the
target below and run this example for the latest stable release with an authenticated
[GitHub CLI](https://cli.github.com/manual/gh_attestation_verify). For a prerelease
or a pinned version, set `tag` to the exact tag instead of looking up the latest.
Stop if verification fails. A matching checksum detects corruption. The attestation
also binds the bytes to the repository, release workflow and tag.

```sh
set -eu
target=aarch64-apple-darwin
repo=mrmtsu/mcms-cli
tag=$(gh release view --repo "$repo" --json tagName --jq .tagName)
file="mcms-cli-${tag#v}-$target.tar.gz"
gh release download "$tag" --repo "$repo" -p "$file" -p "$file.sha256"
gh attestation verify "$file" --repo "$repo" --source-ref "refs/tags/$tag" \
  --signer-workflow "$repo/.github/workflows/release.yml"
shasum -a 256 "$file" | cmp - "$file.sha256"
tar -xzf "$file"
mkdir -p "$HOME/.local/bin"
install -m 755 microcms "$HOME/.local/bin/microcms"
"$HOME/.local/bin/microcms" --version
```

On Linux, `sha256sum` can replace `shasum -a 256`. Put `~/.local/bin` on `PATH`.
Repeat in a fresh directory to update. Only overwrite an executable you installed
there. To uninstall that copy, remove `~/.local/bin/microcms`.

On Windows, download the ZIP and its `.sha256` from the same tag. In PowerShell
from the download directory, replace the example version and check both before
extracting.

```powershell
& {
  $ErrorActionPreference = "Stop"
  $version = "0.13.0"
  $file = "mcms-cli-$version-x86_64-pc-windows-msvc.zip"
  gh attestation verify $file --repo mrmtsu/mcms-cli --source-ref "refs/tags/v$version" --signer-workflow mrmtsu/mcms-cli/.github/workflows/release.yml
  if ($LASTEXITCODE -ne 0) { throw "Attestation verification failed" }
  $sha = (Get-FileHash -Algorithm SHA256 $file).Hash
  if ((Get-Content -Raw "$file.sha256").Trim() -ne "$sha  $file") { throw "Checksum mismatch" }
  $out = New-Item -Path ("verified-" + [guid]::NewGuid()) -ItemType Directory
  Expand-Archive -LiteralPath $file -DestinationPath $out.FullName -ErrorAction Stop
  & (Join-Path $out.FullName "microcms.exe") --version
  if ($LASTEXITCODE -ne 0) { throw "Executable check failed" }
  $out.FullName
}
```

Copy the verified executable into a directory on your user `PATH`. Replace that file
to update, or remove it to uninstall. On all platforms the archive includes
`SOURCE`, licenses and the optional `skills/mcms-cli/` directory. Keep its references
with `SKILL.md`. Removing the executable leaves profiles and credentials intact.

## mise

With [mise activated](https://mise.jdx.dev/dev-tools/backends/github.html), use
the repository name as the tool name. An unpinned installation needs a stable
release with matching assets.

```sh
mise use -g github:mrmtsu/mcms-cli
mise which microcms
microcms --version
mise upgrade --global github:mrmtsu/mcms-cli
mise unuse -g github:mrmtsu/mcms-cli
```

The last two commands update and remove the global selection. To pin a version,
use `mise use -g github:mrmtsu/mcms-cli@<version>` with the actual version, without
`v`. Change that selection to update a pin. Project settings can take precedence
over global settings. The Skill is next to the installed binary under `skills/mcms-cli/`.

## Homebrew

```sh
brew install mrmtsu/tap/mcms-cli
brew upgrade mrmtsu/tap/mcms-cli
brew uninstall mrmtsu/tap/mcms-cli
```

Use the full name. Homebrew 6 and later then [trusts only this formula](https://docs.brew.sh/Tap-Trust),
not the whole [tap](https://github.com/mrmtsu/homebrew-tap). The tap offers only the
latest stable version. The formula installs the same prebuilt release and places the Skill in `$(brew --prefix mcms-cli)/share/mcms-cli/skills/mcms-cli/`.
No tap credentials are required in this repository.

## Maintainer checks

- Run `python3 -B scripts/test_archive.py` with Python 3.11+ to test both formats,
  validation failures, the release index, the four Homebrew URLs and `install.sh`
  offline. The installer cases are in `scripts/test_install.py` and use a loopback server.
  `python3 -B scripts/test_mise.py` optionally exercises the installed mise on macOS
  or Linux against a loopback fixture in a temporary home. This checks install,
  upgrade, removal and the URLs and checksums selected by `mise lock` for seven
  platforms, including both glibc and musl Linux. Tested with mise 2026.11.4.
- Start with a clean commit, `cargo fetch --locked` and `rustup component add rust-docs`.
  On Ubuntu install `musl-tools` and `binutils`, then
  `rustup target add "$(uname -m)-unknown-linux-musl"`. Run
  `python3 scripts/archive.py --rebuild` on each native runner. Inspect
  `artifacts/`. The packager uses two independent build directories, normalized
  paths, fixed archive metadata and a smoke test with an empty `PATH` and isolated
  credentials. Reproducibility here is checked within one runner and toolchain.
  Different system linkers, SDKs or compiler versions may produce different bytes.
- Use **Native archives** with **publish** left off for a full rehearsal.
  The read-only workflow checks all five archives, their exact members, source
  commit, sidecars, lockfile, executable digests and identical rebuilds. To
  repeat assembly locally, put the five sets of three files in an empty directory
  and run `python3 -B scripts/release.py --artifacts DIR --require-rebuild`.
- For public distribution, use the same workflow on an existing tag matching
  `v<package.version>`, enable **publish**, and use the protected `releases`
  environment. Only this job has write access. It checks the tag and the hash of
  the verified index again, attests and verifies every file, then creates the
  release with `SHA256SUMS`. Tags containing a hyphen produce prereleases.
- For a stable release, download the `release-index` artifact from that run.
  Compare its `SHA256SUMS` with the attested release index, review all four URLs
  and SHA-256 values in `Formula/mcms-cli.rb`, then submit that file to the tap.
  In the tap test with `brew audit --strict mrmtsu/tap/mcms-cli`, installation
  and `brew test mrmtsu/tap/mcms-cli`. Install first: the audit refuses an untrusted
  formula. The workflow never creates or writes to a tap.
- After publishing, run `install.sh` once and check that it reports the new version.

## Design notes

The [ripgrep](https://github.com/BurntSushi/ripgrep/blob/master/.github/workflows/release.yml)
and [fd](https://github.com/sharkdp/fd/blob/master/.github/workflows/CICD.yml)
release jobs illustrate target-specific archives. The repository prefix and target
triple give the [mise matcher](https://github.com/jdx/mise/blob/main/src/backend/asset_matcher.rs)
the OS and CPU while preserving the command name. Five native builds and a single
[formula](https://docs.brew.sh/Formula-Cookbook) keep the release process small.
An additional [distribution framework](https://github.com/axodotdev/cargo-dist/blob/main/book/src/installers/homebrew.md)
would duplicate release work here.

Earlier versions of this page also ruled out a shell installer. The install script was
added because people without mise had no one-line method. It holds no version or
checksum, so a release needs no change to it. [just](https://github.com/casey/just#pre-built-binaries),
[zoxide](https://github.com/ajeetdsouza/zoxide#installation) and
[uv](https://docs.astral.sh/uv/getting-started/installation/) offer a script next to
package managers. Release downloads avoid the GitHub API, whose rate limit just's
README warns about. These channels are left out for now:

- Scoop and winget need a new manifest for each version, and
  [winget](https://learn.microsoft.com/windows/package-manager/package/repository) reviews each one.
- A PowerShell installer would be a second script that also has to handle `PATH`.
- `homebrew/core` expects [225 stars, 90 forks or 90 watchers](https://docs.brew.sh/Package-Acceptance-Policy)
  from a project submitted by its owner.
- `cargo binstall` starts from crates.io, where this package is not published.

A static Linux executable serves both glibc and musl systems. The packager rejects
ELF `INTERP` and `NEEDED` entries. On commit `3a8d4ce` with Rust 1.88.0 on Debian
Bookworm ARM64, `cargo build --locked --offline --release --bin microcms --target <target>`
produced 8,525,496 bytes for musl and 8,853,800 bytes for GNU. This is a comparison
on the same historical source. The [musl 1.2.5 notices](musl-COPYRIGHT) come from
[the upstream source archive](https://musl.libc.org/releases/musl-1.2.5.tar.gz).
Review them when the toolchain changes. Linked library fixes require a new build.
