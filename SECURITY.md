# Security policy

## Report a vulnerability

Use [private vulnerability reporting](https://github.com/mrmtsu/mcms-cli/security/advisories/new)
or the maintainer's GitHub profile contact if that channel is unavailable.
Include the version or commit, affected OS, impact, a minimal reproduction
with synthetic data, and any mitigation. Keep credentials and private content
out of reports. Do not open a public issue for an unpatched vulnerability.

## Protect credentials and writes

- Prefer `--api-key-stdin` or `auth login --prompt`. Shell history and process
  listings may expose literal arguments. Check `apiKeyStored` after login.
  Store only domain and profile metadata in the config file. Rotate exposed keys.
- Treat `MCMS_CLI_SECURITY_COMMAND` and `MICROCMS_DOC_MCP_COMMAND` as executable
  inputs. Only use trusted programs. Keep both out of untrusted project settings.
  The CLI removes `MICROCMS_API_KEY` from the credential helper's environment,
  but that helper still receives keys through stdin when saving credentials.
  A custom documentation provider runs with the user's filesystem access.
- API clients restrict origins, reject redirects and disable transport retries.
  Dry-runs may read metadata. If a write has an unknown or partial result,
  inspect recovery fields and read back state before repeating any operation.
  Treat exported files, verbose diagnostics and draft URLs as sensitive.
- Use a temporary configuration root, fake keys and a disposable credential
  helper in tests. A temporary HOME alone does not isolate the system credential
  store. Set `MCMS_CLI_SECURITY_COMMAND` to a fake helper or an absent absolute
  path before invoking either CLI. The [TypeScript comparison](migration/baseline.sh)
  disables npm install scripts and keytar before running any archived tests.
- `MICROCMS_CONTENT_MOCK_FILE` only simulates supported API operations.
  Additional API requests require an explicit base URL on `127.0.0.1` or
  `localhost`. The mock file does not isolate credentials, external commands
  or documentation downloads. Prefer the embedded index and a verified local
  cache with `--source local` for offline documentation tests.

## Respond to an advisory

1. Assess the affected versions and targets using [Rust security announcements](https://www.rust-lang.org/policies/security),
   [RustSec](https://rustsec.org/), the release manifest and Cargo.lock.
   Include the compiler, standard library, build scripts, TLS stack, embedded
   roots, platform credential code and packaging tools. Cargo.lock coverage
   excludes rustc, the standard library and host libraries.
2. For compiler or standard library fixes, install a patched toolchain with
   `rustup update stable` and record `rustc -vV`. For a crate fix use
   `cargo update -p NAME --precise VERSION` and inspect the lockfile,
   `cargo tree -i NAME`, features, upstream changes and licenses. Commit the
   reviewed lockfile. Treat new sources and license expressions as review items.
3. Install the audit prerequisites and run the checks below. Review changes to
   third-party texts before regenerating the index with
   `python3 scripts/audit.py --update`. The regular check rejects a stale
   inventory, missing notices and RustSec warnings. Check the advisory database
   update succeeded. Investigate advisories even on optional build targets.
4. For an affected embedded component, bump Cargo.toml, Cargo.lock, package.json
   and all platform pins together. Rebuild every affected executable and ship a
   fresh version of the archives and matching npm packages. An installed binary
   retains its compiled dependencies until replaced. Document affected versions
   and remediation in both changelogs and the advisory.
5. A Node-only runtime patch requires no standalone CLI rebuild or republish.
   Keep Node and npm patched on npm client machines and in the optional jobs.
   Review changes to the launcher, workflow actions and CI image separately.
   Apply OS library and credential store updates through the OS vendor.

```sh
rustup component add rust-docs rustfmt clippy
cargo install cargo-audit --locked --version 0.23.0
cargo fetch --locked
python3 scripts/audit.py
sh scripts/check.sh
python3 scripts/archive.py --rebuild
```

## Refresh the documentation index

The [upstream package](https://github.com/microcmsio/microcms-document-mcp-server)
has a project license. Separate permission to redistribute article text has
not been established. Distribute the filename index only. Review the npm
version, tarball URL, published integrity, upstream reader and current terms
before updating the pinned SHA-512, version and URL in
[scripts/docs-index.py](scripts/docs-index.py). Download the exact tarball as
data. Run `python3 scripts/docs-index.py FILE.tgz`, inspect the metadata and
rebuild, then run `python3 migration/check_docs.py FILE.tgz target/release/microcms`.
Test damaged and missing caches. Never execute package code during indexing.

## Release controls

Build from a clean checkout. The archive script rejects changed tracked files
and untracked inputs such as `build.rs` and files under `src/` and `assets/`.
The five native jobs use [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners).
For each target, a separate npm job verifies the archive and exercises the
local packages through an offline installation and npx.
Dispatch `release.yml` with publishing off. Check the target, source commit,
toolchain, archive and executable digests, notices and second-build comparison
in every manifest. Investigate any `rebuild.identical: false` before approval.
Compare unmodified executables before release signing. Platform-generated
metadata, including macOS ad hoc signatures, can affect byte identity.

Protect release tags and the `releases` environment before authorizing a publish.
Review changes to workflows and pinned actions. Only the separate tag-gated
publish job can write releases and [GitHub attestations](https://github.com/actions/attest).
It checks the exact checksum line including the archive name, compares the
embedded `SOURCE` with the workflow commit and hashes the archived executable
against its manifest. It attests all five archives and their sidecars and
verifies the source revision before upload. Verify downloads against a trusted revision
using `gh attestation verify FILE --repo mrmtsu/mcms-cli --source-digest COMMIT`
and the [archive verification steps](migration/guide.md). A checksum alone
cannot authenticate the publisher. Platform code signing, notarization and
GitHub attestations are distinct. The local build has no publisher attestation.

Follow the [npm Trusted Publishing setup](migration/npm.md) for the separate
`npm` environment. Keep registry tokens out of the workflows. Check provenance
and executable hashes again after publication.
