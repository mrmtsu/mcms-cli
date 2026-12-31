# Changelog

[日本語](CHANGELOG.ja.md) · [0.12.0 and earlier](https://github.com/mrmtsu/mcms-cli/blob/e731cb05217e9088a27fa0724c2b1ec0b4bb80d2/CHANGELOG.md#0120---2026-12-16)

## Unreleased

- `api update` changes the fields, name or endpoint of an existing API through the update request that microCMS added to its Management API on 2026-12-23. microCMS accepts it only for an API without any content, including drafts, and cannot change the type. The file replaces the whole definition, so a field that it leaves out is deleted. The preview lists what would be added, removed and changed. The command stops if the file leaves out `customFields` while the API has some, or if it names another endpoint. The API key needs the permission to edit APIs, plus the permission to read API information for the comparison. See `task guide api-update`.

## 0.13.0

Version 0.13 replaces the npm package with a native executable and is a breaking change. Keep your previous installation and working files until you have checked your scripts. See [setup](README.md) and [distribution](distribution/README.md).

### Before upgrading

- Check which `microcms` your shell uses. Binaries and the matching Agent Skill ship through GitHub Releases. The CLI is no longer published to npm. Packages published before 0.13 are unchanged. If you stay on 0.12, install its Skill with `npx skills add mrmtsu/mcms-cli#v0.12.0 --skill mcms-cli`. The Skill on `main` describes 0.13, and most 0.12 commands reject its `--execute` flag.
- Review `auth profile list` and `auth status`. There is no automatic credential migration. `--api-key` is rejected. Use stdin, a protected environment variable or `auth login --prompt`. Service/profile mismatches fail early. Removing a profile keeps its saved key. Creating a new profile with the same name does not reactivate it.
- Run `--dry-run --json` first for **every** remote mutation. A bare mutation now previews the change. Set `--execute` only for an authorized write. The two flags conflict. Preview can perform reads. Local operations such as login, file exports and profile edits take effect directly.
- For an existing managed workspace, keep the original directory, pull to a new empty directory, review and transfer your edits, then preview `content push --only-changed`. The service-bound `managed-json/v2` manifest hashes recursively sorted JSON and rejects v1. Do not copy old manifests. A pull protects locally edited records. `--force` only permits stale timestamps.
- Recheck automation with `spec --json`. The command schema, option parsing, validation diagnostics, formatting, numeric representation and result details changed. The envelope version is 1. Preserve 64-bit integer precision in your consumer. A failed bulk run now returns `ok: false` on stderr, with individual results under `error.details.results`.

### Operations and recovery

- Shell completion scripts are static: they do not look up endpoint names. Run `completion endpoints` when you need the names. Use `completion generate` to inspect a script before installation. Back up custom completions before replacing them.
- `spec` followed by a command name describes only that command, as in `spec content push --json` or `spec content.push --json`. A name that matches no command fails with the closest names under `error.details.candidates`.
- The official documentation title index is bundled. Use `docs get --offline` for cached pages and `--refresh` to fetch again. The legacy source selector and external documentation helper have been removed.
- Content IDs with whitespace before or after them are rejected as invalid input in arguments, input files and managed file names. Separate `--ids` and `--exclude` values with commas only. If the service returns such an ID, `content pull` stops before it writes any file.
- `content pull` fetches and checks every selected endpoint before it writes a file. A failed request, an ID that cannot be saved or a local edit in any endpoint leaves the whole directory unchanged. If saving itself stops part-way, for example on a full disk, the error says so with `safeToRepeat: true`. Remove the cause and run the same pull again: a file that already holds the pulled content is not treated as a local edit. The pulled records stay in memory until all checks have passed, so pull a very large service one endpoint at a time.
- `--id` and `--ids` of `content verify`, `content sync-status` and `content push` select records by exact content ID. A file name such as `post-1.json` no longer selects the record `post-1`. An ID without a managed file is an error, listed under `error.details.unmatchedIds`. After a push that stopped part-way, name only the remaining IDs.
- Updates validate supplied fields. Import rejects invalid explicit IDs. `--upsert` may create with a new ID if an update returns 404. Replaying the same file can create duplicates.
- Inspect `outcome`, `safeToRepeat` and `nextAction` after errors. Reconcile timeouts and partial results using `error.details.importProgress`, `results` or `execution.results` before previewing remaining operations.
- After a rate limit error (429), a read waits as long as microCMS asks, up to 10 seconds. The previous limit of 3 seconds could use up every retry before the service was ready. Change the limit with `--retry-max-delay`.
- The layout of schema diagrams changed. Node and edge positions may differ from earlier output. Reference analysis, snapshots and TypeScript declaration generation remain available.
