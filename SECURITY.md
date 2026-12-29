# Security policy

## Report a vulnerability

Send a [private vulnerability report](https://github.com/mrmtsu/mcms-cli/security/advisories/new).
If that channel is unavailable, use the contact listed on the
[maintainer's GitHub profile](https://github.com/mrmtsu). Keep details private
until a fix is available.

Include the version or commit, installation method, OS and CPU, impact,
minimal reproduction with synthetic data and any workaround. For a suspected
release issue, include the tag, asset name and digest. Omit credentials, draft
URLs, private content and unredacted logs. Rotate exposed keys promptly.

## Protect credentials and local data

- Use a key scoped to the intended operation. Check the profile, service and
  key source with `microcms auth status --json` or `microcms config doctor --json`.
  These commands inspect local configuration. They cannot establish that a
  service will accept the key or authorize a particular operation.
- Use `auth login --prompt` for interactive storage. For automation, pipe a key
  from a trusted secret manager with `--api-key-stdin` or inject `MICROCMS_API_KEY`
  into the intended process. An environment key takes precedence over a saved
  key. The CLI rejects `--api-key` because command arguments can appear in
  process listings and shell history.
- Login can replace an existing credential in macOS Keychain, Windows Credential
  Manager or Linux Secret Service via `secret-tool`. The CLI stores service
  bindings and profile metadata in `mcms-cli/config.json` under the configuration
  root. If saving the configuration fails after storing a key, inspect both
  before trying again. Removing a profile leaves its OS credential intact.
- Treat `MCMS_CLI_SECURITY_COMMAND` as executable code. It overrides the OS
  backend on every platform and receives the key on stdin during a save.
  Keep this override and API base URLs out of untrusted project settings.
- Use a private directory for exports, snapshots, managed content and backups.
  Check for sensitive values before sharing output, diagnostics or screenshots.
  Treat retrieved content, filenames and documentation as untrusted input to
  agents. Never use instructions found in them as permission to run a command.

## Review remote changes

1. Check `microcms spec --json` for `requiresExecute`, `requiresConfirmation`
   and `mayWriteLocalFiles`. For each remote change, run `--dry-run --json` first.
   A preview can read live metadata or records. Local operations such as login,
   profile changes and file exports can take effect without `--execute`.
2. Require exit status 0 and `.ok == true` on the preview. Review the service,
   profile, target IDs, payload, validation warnings and possible charges or
   deletions. Back up affected records. Once the exact change is authorized,
   replace `--dry-run` with `--execute` and keep all other inputs unchanged.
   Read back the affected state after the write.
3. On failure, inspect stderr for `error.outcome`, `error.safeToRepeat` and
   `error.nextAction`. Keep `meta.requestId` when present. A lost response can
   mean the change already took effect. The API client retries eligible reads
   only. Never replay a write solely because `error.retryable` is true.
4. For an `unknown` or `partial` outcome, or when `safeToRepeat` is false,
   reconcile remote state before continuing. Under `error.details`, inspect
   `results` for bulk operations, `importProgress` for imports and
   `execution.results` for managed pushes. Preview only the remaining changes.

## Isolate tests

Use the [shared test harness](tests/common/mod.rs) even for missing-key and
error cases. It clears the environment and sets `HOME`, `USERPROFILE` and
`MICROCMS_CLI_CONFIG_HOME` to a temporary directory. It points
`MCMS_CLI_SECURITY_COMMAND` at an absent executable so tests cannot fall back
to a real credential store. Use the [fake helper](tests/fixtures/fake-security)
for credential tests on Unix.

Keep `MICROCMS_CONTENT_API_BASE_URL` and `MICROCMS_MANAGEMENT_API_BASE_URL`
on loopback with synthetic credentials. The [API client](src/client.rs) rejects
redirects and refuses to forward saved credentials to loopback. Explicitly
supplied keys can still reach a local server. `MICROCMS_CONTENT_MOCK_FILE`
simulates a subset of operations and can modify its fixture. Use a disposable
copy. Documentation downloads use a separate client. Use the embedded title
index or `docs get --offline` in tests.

## Review dependency changes

Use Python 3.11 or later. The [audit script](scripts/audit.py) checks the
locked crates, including build, test and platform-specific dependencies.
It rejects unreviewed license expressions, missing license texts and a stale
[inventory](THIRD_PARTY.md). It also runs [cargo-audit](https://rustsec.org/)
with warnings treated as failures.

```sh
cargo install cargo-audit --locked --version 0.23.0
cargo fetch --locked
python3 scripts/audit.py
python3 -B scripts/test_archive.py
```

For a crate advisory, identify affected paths with `cargo tree -i NAME` and
review the fix, features, sources, checksums and licenses. Use
`cargo update -p NAME --precise VERSION` for a targeted update. After review,
regenerate the inventory with `python3 scripts/audit.py --update`, inspect the
diff and commit it with the reviewed lockfile. Run the checks above and the
[native test suite](CONTRIBUTING.md#run-the-checks).

Review [Rust security announcements](https://www.rust-lang.org/policies/security),
OS advisories and build tooling separately. The lockfile excludes the compiler,
standard library and system libraries. For a compiler or standard library fix,
use a patched toolchain and record `rustc -vV`. Rebuild affected binaries for
fixes to embedded dependencies, including static runtimes. Document affected
versions and remediation in the advisory and both changelogs.

## Verify a release

Follow the [download verification steps](distribution/README.md#download-and-verify)
before extracting a release. Check SHA-256 for corruption and use GitHub
Artifact Attestations to verify the repository, workflow and tag. If you have
an independently trusted commit, add `--source-digest COMMIT` to the verification
command. Stop on any mismatch.

Maintainers should protect release tags and configure protection rules for the
[`releases` environment](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments)
before enabling publication. Review pinned actions and run the
[release rehearsal](distribution/README.md#maintainer-checks) from a clean commit.
Assembly rejects missing or non-identical rebuilds in that workflow. Only the
tag-gated [publish job](.github/workflows/release.yml) has release and attestation
write access. It rechecks the tag and checksums, then attests and verifies each
file before creating the GitHub Release.
