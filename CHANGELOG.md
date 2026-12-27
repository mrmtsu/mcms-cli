# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Error JSON now carries structured recovery info next to the existing `code`/`message`/`retryable` fields: `outcome` (`not-started` / `failed` / `partial` / `unknown`), `safeToRepeat` (re-running the same command cannot duplicate a change that may already have landed), and `nextAction` (`code` + `message`, e.g. `verify-state`, `fix-credentials`, `retry`). A write timeout or server error is `unknown` and unsafe to repeat, while reads, rate limiting, and auth/permission/input rejections state that nothing was applied. Bulk runs with failures carry an aggregate `recovery`, and an import that stops partway reports `outcome: "partial"` with `details.importProgress`. Existing fields and exit codes are unchanged. The generated Agent Skill documents the new fields, and the import task guide now points at the actual `created`/`updated`/`results` output instead of `failed`/`skipped`. Recovery is judged by the side effects of the whole command: if a managed-json create/update/delete lands but the read-back or local sync then fails, the result is `partial` with the landed operation in `details.landedOperation`, and a bulk run rejected entirely with conflicts aggregates to `failed` / `resolve-conflict` rather than `unknown`.

### Changed

- Shortened the README (English and Japanese) and added a read-only "try it first" entry point: install, set up a profile, run `content doctor` and `media unused`, then hand the JSON to an AI. Details moved to the documentation site and `--help` / `spec --json`.
- Added `media unused` to the generated Agent Skill entry points.
- Agent Skill exit-code guidance for network/timeout (5) now states the outcome may be unknown: verify state before retrying a write (list to check existence after create, read back after update/delete) instead of retrying blindly, which could duplicate a create that actually landed. Unknown error (1) guidance now points at error details and partial results (bulk/import may have partly succeeded) and verifying remote state before retrying a write, and conflict (6) guidance limits retrying to when repeating the write is safe. Task guides for write operations now include checking references before delete/unpublish/media-delete (`content references` / `media unused`) and reading back after the write to confirm the goal was reached: import/bulk guides check `results`/`failed`/`skipped` and read back each target before the optional `content doctor` health check, and the delete guide verifies existence (`content meta get`) separately from reference impact (`content references`).

### Rust release candidate

- The unpublished `0.13.0-rc.1` candidate ports all 57 commands to Rust. It retains `microcms`, the JSON envelope version, profiles, managed JSON and snapshot formats. Routine builds, tests, Agent Skill generation and direct execution no longer require Node.js.
- Platform archives include the executable, licenses, notices and source commit. The npm launcher selects the same executable from optional dependencies and requires Node.js. See the [migration and rollback guide](./migration/guide.md) and [npm distribution notes](./migration/npm.md).
- The documentation index is embedded. Reading article bodies requires an initial online fetch or a preloaded cache. `--source local` reads only cached articles and reports a missing cache when offline.
- Schema HTML diagrams use a Rust layout implementation. Node positions and edge paths can differ from previous releases.

### Security

- The standalone CLI drops the previous Node.js version checks and npm runtime dependencies. Install a rebuilt executable to pick up Rust and dependency fixes. Keep Node.js patched when using the npm launcher.
- API requests do not follow redirects. Writes with an unconfirmed outcome are never automatically retried. The CLI verifies documentation archives with SHA-512 and reads their contents without executing packaged code.
- Credential helpers no longer inherit `MICROCMS_API_KEY`. The CLI redacts the key from API error field names, error strings and request IDs. With `MICROCMS_CONTENT_MOCK_FILE` set, operations outside the mock can only use a local API.
- Managed sync rejects empty selectors and stops a full pull before a missing remote record can become a new local create. Snapshot comparisons reject duplicate record IDs within an endpoint.
- Managed JSON now rejects inconsistent manifest entries and symbolic links to record files before a push. Restore the manifest before retrying. Deleting it can turn updates into creates.

## [0.12.0] - 2026-12-16

### Added

- Added `content snapshot diff <before.json> <after.json>` to compare two saved snapshots offline and report what changed as JSON (read-only): contents added or removed per endpoint with display names, display name changes, reference places added, removed or moved by repeater reordering (`movedReferences`, with before/after field paths; relationList reordering alone is not a change, and a move still counts toward `hasDiff`), relation fields added or removed, and per-endpoint and total aggregates. Only endpoints scanned in both snapshots are compared; endpoints outside one scope or unreadable in one snapshot are listed as not compared with the state on each side, never as added or removed contents, and snapshots from different services are rejected. Reduced snapshots cannot detect body or other field edits and say so in `warnings`; two `--full` snapshots also report changed top-level field names per content, never values. `--exit-code` returns exit code 1 when differences are found, like `schema diff --exit-code`.
- `content merge-plan` gained `--only-changed`, which returns only the contents that would change in `contents` while `summary` still covers the whole plan; the new `filter` block (`{onlyChanged, returnedContents}`) states the narrowing. Its JSON also gained an `entities` dictionary nested by endpoint (`entities[endpoint][contentId]`, each with `displayName` and `displayNameStatus`) labelling every id in the returned before/after lists, including referenced contents that are neither the merge source nor the target, resolved from already-fetched data and the reference index with at most one batched live lookup by ids (chunked at the list limit) and never fetching offline; unresolvable ids stay `unknown`. Existing fields are unchanged. The Agent Skill and README now show taking merge candidates from `content graph` nodes and simulating the chosen pair with `content merge-plan`, both offline from one snapshot.
- Added `content graph` to list the real-data reference graph of the whole service as JSON (read-only): scanned contents as nodes (endpoint, contentId, displayName, incoming/outgoing edge counts, distinct referencing contents), concrete reference places as edges (field path with repeater indexes, list position, single/multiple, target display name and status), per-endpoint aggregates, and a summary with referenced/unreferenced node counts. The default scope is every API and every published content with no record cap, so unchecked contents are never presented as unreferenced; `--endpoints` narrows the scope explicitly and `scope` states the endpoints, scanned endpoints, record count, published-only, and `complete`. Unreadable endpoints keep null counts and are reported as unknown, not zero, and counts cover the scanned endpoints only. Edge targets absent from a scanned endpoint's published contents are `not-found` (`summary.missingTargets`); targets in unscanned endpoints have no node (`summary.unscannedTargets`) and an `unknown` name unless the expanded relation value carried it. `--snapshot <file>` reproduces the same graph offline, sharing the reference index with `content references` and `content merge-plan`.
- `content references` and `content merge-plan` now include display names in their JSON: `target.displayName` (merge-plan: `fromDisplayName` / `toDisplayName`) and a `displayName` on each referencing content, so candidates never have to be judged by ID alone. Names come from a title-like text field (`title` / `name` / `label` / `headline` only, never another text field, so a body-only schema stores no body in a default snapshot), the same field `content snapshot` stores, so live and `--snapshot` results agree. A missing name is always `null` with a `displayNameStatus` of `none` (checked, no usable label value), `not-found` (checked, not among the published contents), or `unknown` (could not be checked); referencing contents were scanned, so their `null` always means `none`. Target names reuse already-fetched contents and expanded relation values when possible, with at most one extra live lookup by ids (plus the target schema when `--endpoints` kept it out of scope); a failed lookup is `unknown` with a warning, never a failed analysis. Existing fields are unchanged.
- The generated Agent Skill now includes guidance on visualizing investigation results: pick the presentation (reference diagram, reverse-lookup list, before/after comparison, interactive selection UI recomputed from a snapshot, standalone HTML, CI report) from the user's purpose, never present unchecked data as zero, keep selection separate from execution approval, and resolve display names instead of making the user judge by ID.
- Added `content snapshot --out <file>` to save the schemas and published contents of every API (or `--endpoints`) as one `content-snapshot/v1` JSON file, and `--snapshot <file>` on `content references` and `content merge-plan` to re-run the same analysis offline without fetching the service again. The snapshot records the service domain, capture time, and scope (endpoints, per-endpoint record counts, and unreadable endpoints with their reason), so unknown stays distinct from zero. Records are reduced by default to id, one display label field, and reference values reduced to ids, so bodies do not linger in the file; `--full` stores records as fetched. The file is written with owner-only permissions. Offline results keep the live JSON shape and state their origin in `source` (`{kind: "live"}` or `{kind: "snapshot", path, pulledAt, full}`), with `checkedAt` set to the snapshot capture time. Both analyses now share one reference index built from live contents or from the snapshot.
- Added `content references <endpoint> <contentId>` to list the contents that reference one content, with concrete field paths (including custom and repeater fields, for example `blocks[0].author`) and list positions. Referencing contents and reference places are counted separately, the scanned scope is stated, and endpoints whose schema or contents cannot be read are reported as unknown instead of zero. `--endpoints` limits the scan; by default every API is checked.
- Added `content merge-plan <endpoint> --from <id> --to <id>` to simulate merging one content into another, for example two categories, without writing anything. Each referencing content shows before/after reference ids with duplicates removed keeping first position; the summary counts changed contents, duplicates removed, contents still referencing the source, and how many contents reference the target before and after. `--exclude` leaves named contents unchanged in the simulation, written as `endpoint:contentId` (a bare content id matches every endpoint, with a warning when it matches several). Repeater items and custom field values are matched to their custom field definition, so two definitions in one repeater that share a field id but point at different endpoints are not confused.

## [0.11.0] - 2026-12-15

### Fixed

- `schema relations` and `schema diagram` now follow repeater fields. Real schemas identify a repeater's custom field definitions with the `customFieldIds` array (older exports use `customFieldCreatedAtList`), but only the single-definition `customFieldId` form was followed, so relations inside repeaters were missing from the output.


### Added

- Added `schema relations` for incoming and outgoing references, `schema diagram` for Mermaid and searchable standalone HTML in Japanese and English, and `schema diff --relations-only` for reference changes. All three support saved schema bundles.
- Added `media unused` to list media that no scanned content references. It pages through the Management API media list, scans published contents across all APIs (or `--endpoints`), and collects media URLs from image fields, rich-text HTML, and custom fields alike, keeping where each reference was found. Results distinguish referenced, unreferenced candidates, and unknown when part of the scan fails, and warn that media referenced only by drafts or from outside microCMS still appear as candidates.
- `content doctor` rules files can now disable the unreferenced-contents check per endpoint with `"orphan": false`, for endpoints whose contents are not expected to be referenced.
- Added `media unused` to list media that no scanned content references. It pages through the Management API media list, scans published contents across all APIs (or `--endpoints`), and collects media URLs from image fields, rich-text HTML, and custom fields alike. The payload states the scanned scope and warns that media referenced only by drafts or from outside microCMS still appear as unused.


### Fixed

- `schema relations` and `schema diagram` now follow repeater fields. Real schemas identify a repeater's custom field definitions with a `customFieldIds` array (older exports use `customFieldCreatedAtList`), but only the single-definition `customFieldId` form was followed, so references inside repeater fields were missing from the output.
- On macOS, stored API keys are now read and saved through the system `security` command when the optional `keytar` dependency is unavailable. Installs that skip optional native dependencies (for example mise's npm backend) previously left every keychain-stored key unreadable, so commands failed with "API key is required" even after `auth login`. `config doctor` wording was updated to match.

### Security

- Raise the minimum supported Node.js releases to 22.24.0, 24.24.0, and 26.15.0 after the December 9, 2026 security release. Generate startup guidance from the same minimum-version table.

## [0.10.0] - 2026-12-11

### Added

- Added `content doctor` for read-only health checks over existing contents. Checks are derived from each API schema (required fields left empty, select values outside the schema options, broken relations, duplicate values in unique fields, and unreferenced contents). Service-specific rules — extra required fields, unique keys, and stale status detection — can be supplied with a `--rules` JSON file. Findings are reported as data in the JSON payload; a completed run exits successfully.

### Fixed

- `content doctor` no longer fails the whole run when an endpoint schema cannot be fetched (for example, an API key without Management API access). Schema-derived checks are skipped for that endpoint with a warning, and rules checks still run. When endpoint discovery itself fails, the error now explains how to pass endpoints explicitly.
- Validate that select item IDs are exactly 10 characters in `api create --dry-run`, including select fields inside custom fields.

### Security

- Raise the minimum supported Node.js releases to 22.23.5, 24.22.3, and 26.13.1 after the
  November 2026 security release. Update the CI matrix and startup check. Users must update
  Node.js separately from this CLI.

## [0.9.0] - 2026-10-22

### Changed

- Require patched Node.js 22.23.4+, 24.22.1+, or 26.12.1+ within their respective release lines. Node.js 20 is no longer supported; CI now tests all three supported lines.
- Reject unsupported Node.js versions at CLI startup, including in JSON mode. Document that users must update Node.js separately from the CLI.
- Update locked dependencies and oxfmt to resolve npm audit findings.

## [0.8.0] - 2026-09-05

### Added

- Added `api create` for creating APIs through the microCMS Management API, including official creation payloads, basic-setting overrides, additional-charge opt-in, dry-run validation, and JSON output.

### Tests

- Added unit, e2e, and contract coverage for API creation validation, requests, command metadata, and dry-run workflows.

## [0.7.4] - 2026-05-17

This release makes direct content write dry-runs a better predictor of the actual write request.
Previously, `content create/update --dry-run` could return `.ok == true` while execution later failed
because validation, select normalization, and API error details were not aligned across the flow.

### Changed
- `content create/update --dry-run` now performs schema-based payload validation when schema metadata is available.
- Direct write dry-runs now return both the user-provided `payload` and the `normalizedPayload` that execution would send to microCMS.
- Single select validation now accepts single-item array payloads even when schema metadata also describes the field as a string.
- JSON API errors now include the microCMS response body in `error.details` when available, without requiring `--verbose`.
- Updated README / README.ja to document the direct write dry-run contract and JSON API error details.

### Tests
- Added regression coverage for the feedback case where dry-run success could diverge from write execution: direct content dry-run validation, normalized dry-run payload output, single select arrays with string type hints, and JSON API error details.

## [0.7.3] - 2026-03-13

### Changed
- Single select fields now accept both `"value"` and `["value"]` in CLI payload validation, while preserving string storage in managed-json files.
- Write execution for `content create/update/import/bulk/push --execute` now normalizes single select payloads to the array shape expected by the microCMS API when schema information is available.
- Added README / README.ja notes documenting the single select normalization behavior across managed-json, validate, and execute flows.

### Tests
- Added regression coverage for managed-json push execution and direct content updates involving single select fields.

## [0.7.1] - 2026-03-12

### Added
- Added managed-json workflow commands: `content pull`, `content verify`, `content push`, and `content sync-status`.

### Changed
- Added managed-json content normalization/manifest handling for list APIs and documented the first-cut constraints in README / README.ja.
- Added a `prepack` build step so `npm pack` / `npm publish` always include fresh `dist` output.

### Tests
- Added unit/e2e/contract coverage for the managed-json workflow commands and their command spec exposure.

## [0.6.0] - 2026-03-04

### Added
- Added `task` command group with `task list`, `task suggest`, and `task guide` to provide task-oriented workflow discovery and runbook output for agent/CI usage.
- Added operation risk policy metadata (`requiresConfirmation`, `riskLevel`, `confirmationReason`) and surfaced it in write-operation dry-run outputs plus `content import` / `content bulk` summaries.
- Added a full Japanese changelog mirror (`CHANGELOG.ja.md`) and linked the language policy from contributor guidance.

### Changed
- Always include detailed diagnostics (`error.details`, including `issues`) in JSON mode for payload validation failures in `validate`, `content import`, and `content bulk`.
- Added structured `issues` (`field` / `path` / `reason` / `expected` / `actual`) to payload validation results and improved failure messages with concise root-cause summaries.
- Updated shell completion and command spec metadata to expose the new `task` command group.
- Updated README / README.ja command examples to include task workflow helper usage.

### Tests
- Added unit tests for operation risk policies and task workflow ranking/guide generation.
- Added e2e tests for `task` commands and agent workflow scenarios that assert dry-run confirmation metadata contracts.

## [0.5.0] - 2026-03-01

### Added
- Added `schema pull --format json-schema` to export microCMS API schemas as JSON Schema (draft-07).
- Added `schema pull --include-extensions` to include `x-microcms-*` metadata in JSON Schema output.
- Added `@mrmtsu/microcms-schema-adapter` as a dependency so JSON Schema conversion can be used directly from the CLI.
- Added e2e tests for `schema pull` and unit tests for schema adapter integration.
- Added `skills/mcms-cli/references/*` to split setup/safe-operation/bulk-import/docs-search workflows into focused reference documents.

### Changed
- Added input validation for `schema pull --format` so invalid values fail explicitly with `INVALID_INPUT`.
- Updated `spec --json` option definitions for `schema pull` to expose `--format <format>` and `--include-extensions`.
- Simplified `skills/mcms-cli/SKILL.md` and delegated detailed procedures to files under `references/`.

## [0.4.0] - 2026-02-28

### Added
- `content export` command with JSON/CSV output and `--all` mode for endpoint-wide exports.
- `content import` command with `--upsert`, `--interval`, and schema-aware validation support.
- `content diff` command to compare published content and draft content by `--draft-key`.
- `content bulk` command for batch `create` / `update` / `delete` / `status` operations from a JSON operation file.
- `schema diff` command for baseline-vs-remote schema comparison, including `--exit-code` for CI gating.
- `types sync` command to fetch schema and generate TypeScript declarations in one step.
- `content bulk --validate-payload` option to explicitly enable schema-based payload validation during bulk runs.

### Changed
- `content bulk --dry-run` now validates operation-file structure without requiring API access; payload/schema checks run only with `--validate-payload` (or `--strict-warnings`).
- `content bulk` now supports explicit `--stop-on-error` (default behavior), and rejects conflicting `--stop-on-error` + `--continue-on-error`.
- `content export --all` now skips object APIs and reports them in `skipped` metadata, focusing export output on list-style endpoints.
- `content import` and `content bulk` now emit progress lines in non-JSON mode.
- Command spec and completion metadata were updated to include new command/options exposure (`content export/import/diff/bulk`, `schema diff`, `types sync`, `content bulk --validate-payload`).

### Fixed
- Corrected `content import` validation error messaging to differentiate dry-run validation failures from non-dry-run payload validation failures.
- Improved request-id propagation in `content bulk --dry-run` responses when schema validation is executed.

### Tests
- Added/expanded e2e coverage for `content export`, `content import`, `content bulk`, `content diff`, `schema diff`, and `types sync`.
- Added contract/spec assertions for newly introduced commands and options (including `--stop-on-error`, `--validate-payload`, and `types generate --endpoints`).

## [0.3.1] - 2026-02-27

### Added
- `src/core/api-field-utils.ts` to centralize API field extraction, kind normalization, and allowed-value parsing shared by schema/type generation and payload validation.
- New safety checks for `content list --all`: inconsistent `totalCount` detection, merged item safety limit (default `100000`, configurable via `MICROCMS_CONTENT_ALL_MAX_ITEMS`), and max page cap errors.
- New tests for Content API HTTP path unification, `--all` safety behavior, runtime env switching for mock file resolution, and verbose/non-verbose retry logging behavior.

### Changed
- Unified Content API operations (`list/get/create/update/delete`) onto the internal HTTP layer (`requestJson`) and removed the `microcms-js-sdk` runtime path.
- Refactored command action handlers to typed signatures using shared command-context wiring, removing `actionArgs[...] as ...` patterns across command modules.
- Moved environment override values (`MICROCMS_*_BASE_URL`, `MICROCMS_CONTENT_MOCK_FILE`) into `RuntimeContext`-backed runtime resolution to improve testability and consistency.
- Simplified prompt API key input by using keypress event handling from Node's readline support while preserving no-echo TTY behavior.
- Added README guidance recommending `wato787/microcms-cli` when type generation is the primary goal.

### Fixed
- Standardized delete response shaping for content operations so JSON envelope compatibility is preserved while request-id propagation remains available.
- Improved verbose diagnostics for intentionally swallowed errors (version resolution fallback, keychain access failures, mock store read fallback).

## [0.3.0] - 2026-02-23

### Added
- `content meta list` / `content meta get` commands for management metadata retrieval.
- `content status set` command for management status transitions (`PUBLISH` / `DRAFT`).
- `media delete` command for deleting media assets by URL via Management API v2.
- `member get` command for retrieving member details via Management API.
- `content created-by set` command for changing content creator via Management API.

### Changed
- Updated shell completion scripts to include new `content`, `media`, and `member` subcommands.
- Expanded command specs and README command examples (English/Japanese) for the new management operations.

### Tests
- Added new unit tests for `content meta`, `content status`, `content created-by`, `media delete`, and `member get` client calls.
- Expanded e2e/contract/spec tests to cover new command exposure, dry-run behavior, and input validation.

## [0.2.3] - 2026-02-23

### Changed
- Improved package discoverability metadata in `package.json` (description, keywords, homepage/repository/bugs).
- Refined README/README.ja headings and intro blocks for clearer project naming and onboarding.
- Added FAQ sections in both READMEs with direct answers for official/unofficial status, install path, and naming differences.

## [0.2.2] - 2026-02-21

### Added
- `media list` command for listing media assets via the Management API.

### Changed
- Added `oxlint` / `oxfmt` based `lint` and `format:check` workflows for development and CI.
- CI now runs `lint` and `format:check` before `typecheck`, `test`, and `build`.

### Fixed
- Enforced LF normalization via `.gitattributes` to avoid cross-platform formatting check failures.

## [0.2.1] - 2026-02-20

### Fixed
- Fixed docs MCP command override on Windows by running JavaScript MCP commands via `node`.

## [0.2.0] - 2026-02-20

### Added
- `docs list` command for official documentation metadata lookup.
- `docs get` command for official documentation markdown retrieval (MCP source).
- `search` command to query CLI spec/docs references in one place.
- `spec` command for machine-readable CLI capability output.
- Documentation commands now support source selection via `--source auto|mcp|local` with automatic fallback warnings.
- Bundled `microcms-document-mcp-server` so docs/search work without separate setup.
- `docs` / `search` / `spec` can run without API key/service domain configuration.

### Fixed
- Improved MCP transport compatibility for docs/search/spec on servers using newline-delimited JSON messages.

## [0.1.0] - 2026-02-19

### Added
- Initial release of unofficial `mcms-cli` for microCMS.
- Stable `--json` output contract and deterministic exit codes.
- Profile-based auth resolution (`auth profile list|add|use|remove`, global `--profile`).
- Secure auth input options (`--api-key-stdin`, `auth login --prompt`) and keychain storage support.
- `content list --all` pagination merge mode.
- `--dry-run` for write operations.
- Retry/backoff controls (`--retry`, `--retry-max-delay`) with `Retry-After` support.
- Human output modes (`--plain`, `--table`, `--select`).
- Shell completion installer/uninstaller (`completion install|uninstall`) with dynamic endpoint candidates.
- `config doctor` troubleshooting command.
- Schema pull and type generation commands (`schema pull`, `types generate`).
- Stronger schema-aware payload validation.
- OSS community and security docs (`CONTRIBUTING.md`, `SECURITY.md`, issue/PR templates).

### Fixed
- Ensured `--json` error envelopes and exit codes stay stable on invalid env/config input paths.
- `auth login --profile` no longer changes `defaultProfile` implicitly.
- Invalid local config JSON now fails fast instead of being overwritten silently.
- Documentation/install examples aligned with package name (`@mrmtsu/mcms-cli`) and command naming.
