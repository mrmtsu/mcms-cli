# Move to the Rust CLI

English · [日本語](./guide.ja.md)

`0.13.0-rc.1` is a local release candidate. It has no published GitHub or npm
release, signature or verified attestation. The examples below work with locally
built artifacts. For installation from source, follow the [README](../README.md).
For npm, see [npm and npx](./npm.md).

## Choose a build

Keep the previous installation on disk until you have verified the candidate.
Use `command -v microcms` or PowerShell's `Get-Command microcms` to record its path.
You can run the new binary by absolute path before changing PATH.

| Platform | Target | Local checks during migration |
| --- | --- | --- |
| macOS Apple silicon | `aarch64-apple-darwin` | Run locally |
| macOS Intel | `x86_64-apple-darwin` | Run under Rosetta on Apple silicon |
| Linux x64 | `x86_64-unknown-linux-gnu` | Run in emulated Debian 12 and Ubuntu 22.04 containers |
| Linux arm64 | `aarch64-unknown-linux-gnu` | Run in Debian 12 and Ubuntu 22.04 containers |
| Windows x64 | `x86_64-pc-windows-msvc` | Cross-checked with cargo check and Clippy |

See [Native CI](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml) for
the native and npm jobs on each platform. Check the run for your commit.

Linux builds target [Ubuntu 22.04 with glibc 2.35](https://packages.ubuntu.com/jammy/libc6). Older libc versions and
musl remain unverified. Each archive contains one executable plus `LICENSE`,
`THIRD_PARTY.md`, `THIRD_PARTY.txt` and the build commit in `SOURCE`. The executable
can use OS libraries and the system credential store. Node.js is unnecessary.

## Verify and run a local archive

Place the archive, its `.sha256` file and its `.json` manifest side by side.
Check `sourceSha` in the manifest against a trusted checkout. SHA-256 detects
changed bytes. After attestations are published, verify the archive and both
sidecars before extraction with
[`gh attestation verify FILE --repo mrmtsu/mcms-cli --source-digest COMMIT`](https://cli.github.com/manual/gh_attestation_verify).
Use the full trusted commit SHA for `COMMIT`.

In bash or zsh, run the following from the archive directory. Set `target` to the
matching row above. On Linux you can use `sha256sum` in place of `shasum -a 256`.
Check the digest and filename together. Stop at the first failure.

```bash
target=aarch64-apple-darwin
archive="microcms-0.13.0-rc.1-$target.tar.gz"
shasum -a 256 "$archive" | cmp - "$archive.sha256" &&
cat "$archive.json" &&
candidate=$(mktemp -d) &&
tar -xzf "$archive" -C "$candidate" &&
cat "$candidate/SOURCE" &&
shasum -a 256 "$candidate/microcms"
```

Compare `SOURCE` with `sourceSha` and the binary's digest with `executableSha256`
in the manifest. Once verified, move the executable to a dedicated directory and
try it in this shell.

```bash
bin="$HOME/.local/opt/mcms-cli/0.13.0-rc.1/bin"
mkdir -p "$bin"
install -m 755 "$candidate/microcms" "$bin/microcms"
export PATH="$bin:$PATH"
microcms --version
microcms spec --json
```

For PowerShell, run the following from the archive directory.

```powershell
$file = 'microcms-0.13.0-rc.1-x86_64-pc-windows-msvc.zip'
$manifest = Get-Content "$file.json" -Raw | ConvertFrom-Json
$expected = (Get-Content "$file.sha256" -Raw).TrimEnd()
$actual = (Get-FileHash $file -Algorithm SHA256).Hash
if ("$actual  $file" -ne $expected -or $actual -ne $manifest.sha256) { throw 'Archive mismatch' }
$bin = Join-Path $env:LOCALAPPDATA 'mcms-cli\0.13.0-rc.1'
Expand-Archive $file -DestinationPath $bin
if ((Get-Content "$bin\SOURCE") -ne $manifest.sourceSha) { throw 'Source mismatch' }
if ((Get-FileHash "$bin\microcms.exe" -Algorithm SHA256).Hash -ne $manifest.executableSha256) { throw 'Binary mismatch' }
$env:Path = "$bin;$env:Path"
microcms --version
microcms spec --json
```

Confirm exit code zero, `ok: true` and `data.version` equal to `0.13.0-rc.1`.
The JSON envelope's `meta.version` stays `0.x`. Change your permanent PATH only
after the checks below. Keep the notices with redistributed binaries.

## Reuse a profile and completion

```bash
microcms auth profile list --json
microcms auth status --json
microcms config doctor --json
```

Check the service domain, profile and credential source. The config root is
`MICROCMS_CLI_CONFIG_HOME`, then `XDG_CONFIG_HOME`, then `~/.config`. The relative
path is `mcms-cli/config.json`. Profile precedence is `--profile`, `MICROCMS_PROFILE`,
then `defaultProfile`. Explicit domain options and environment variables take
precedence over the profile. Keys passed by option, stdin, prompt or environment
take precedence over profile and service credentials.

The OS service name remains `mcms-cli`. Accounts are `profile:<name>` and
`service:<domain>`. macOS uses `/usr/bin/security`. Linux needs `secret-tool` and
an unlocked Secret Service session for stored credentials. Windows uses Credential
Manager. Cross-version tests used isolated adapters. On Linux arm64, a separate test
read and wrote both account formats in a disposable GNOME Keyring with the actual
keytar 7.9.0 binding. Native interoperability with macOS Keychain and Windows
Credential Manager remains unverified. See the [test report](results.md).
If `apiKeyAvailable` is false, check the selected account and OS permissions.
Use `--api-key-stdin` or inject `MICROCMS_API_KEY` from a secret manager.
Keep secrets out of configuration files, command history and logs. Running
`auth login` again can replace the stored key. Changing HOME or the config
directory alone does not isolate the [OS credential store](../SECURITY.md#protect-credentials-and-writes).

Existing completion scripts invoke `microcms`. To refresh, back up custom edits
and run `microcms completion install zsh --json` (or `bash` / `fish`). Follow
`data.reloadHint`. `microcms completion uninstall --json` removes the managed
scripts for all three shells. The Agent Skill lives in `skills/mcms-cli/` in the
checkout and npm package. Copy the whole directory, including `references/`.

## Documentation cache

`spec`, task commands, `docs list --source local` and local search use embedded
data. The pinned index lists 85 titles. One additional nested Markdown file can be retrieved by exact path. Article bodies need a separate cache. When no external command is configured,
run this once online and then verify offline access.

```bash
microcms docs get --category manual --file 'はじめに.md' --json
microcms docs get --source local --category manual --file 'はじめに.md' --json
```

The CLI reads `microcms-document-mcp-server` 0.2.5 as an archive and verifies
the [pinned SHA-512](../assets/documents.json) before reading articles. It runs
no code from that archive. To prepare an offline host, copy the verified
`mcms-cli/documents-0.2.5.tgz` cache under `MICROCMS_CLI_CONFIG_HOME`,
`XDG_CACHE_HOME`, or `~/.cache`, in that precedence order. A missing cache makes
an offline article request fail. A digest mismatch stops the read. Quarantine a
damaged archive and repeat the online request. The `sourceResolved` value `mcp`
is retained for compatibility. An explicit `MICROCMS_DOC_MCP_COMMAND` can launch
an external provider for `--source auto` or `mcp`. Use `--source local` to avoid it.

## Writes and rollback

The CLI reuses managed JSON, snapshots and profiles in place. Preview managed
changes without `--execute`. Substitute your own endpoint and directory.

```bash
microcms content verify notes --dir ./managed --json
microcms content push notes --dir ./managed --json
```

Leave selectors out to cover all records. Empty `--id`, `--ids` and
`--endpoints` values are rejected. If a full pull cannot find a previously
managed record still present locally, it stops before overwriting that
endpoint. Check `content sync-status` and pull to a fresh directory to compare.
Earlier endpoints in a multi-endpoint pull may already have been saved.

Check `data.hasFailures` and the action for every record in `data.endpoints`.
If the CLI rejects a symbolic link or an inconsistent `_manifest.json`, inspect
your files and restore a valid copy. Removing the manifest can turn updates
into creates. Only add `--execute` after reviewing the plan. For other API
writes, use `--dry-run` first.

Check exit status, `.ok`, destination and payload. A server may have accepted
a write even if the connection closed. For unknown or partial results, inspect
`error.nextAction`, `error.details.importProgress`, `error.details.landedOperation`
or the bulk results. For a managed push, check `data.execution.results` and
its per-record errors. Read back affected records before retrying. Switching to
a previous version does not resolve an uncertain write.

To roll back, open a new shell without the temporary PATH change or invoke the
previous executable by its recorded path. To reinstall the published TypeScript
version, use `npm install -g @mrmtsu/mcms-cli@0.12.0` with a compatible, patched
Node release. Confirm the version, `auth status --json` and a read-only check.
Restore the previous Skill and completion scripts if changed. No config conversion
or deletion is necessary.
