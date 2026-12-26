---
name: mcms-cli
description: Safely automate microCMS (Japanese headless CMS) operations in AI/CI workflows. Use when you need API creation, schema-first content CRUD, bulk/import with dry-run validation, status/created-by changes, and machine-readable branching via `microcms ... --json`.
metadata:
  generatedBy: src/bin/generate-skill.rs
  sources:
    - README.md
    - assets/commands.json
    - assets/tasks.json
    - assets/policies.json
    - skills/mcms-cli/references/setup-and-auth.md
    - skills/mcms-cli/references/safe-workflows.md
    - skills/mcms-cli/references/bulk-and-import.md
    - skills/mcms-cli/references/docs-and-search.md
---

<!-- Generated file. Edit the referenced sources and re-run `cargo run --locked --bin generate-skill`. -->

# mcms-cli Skill

Always run microCMS write operations with `--json` and `--dry-run` first.

## Quick start

```bash
microcms search "api schema" --scope all --json                          # discover commands/docs first
microcms docs get --category management-api --file "APIスキーマ取得API（フィールド定義やカスタムフィールド）.md" --json
microcms auth status --json
microcms config doctor --json
microcms schema pull --out microcms-schema.json --json                    # microCMS proprietary format
microcms schema pull --format api-export --endpoints blogs --out blogs-api-schema.json --json
microcms schema pull --format json-schema --out schema.json --json        # JSON Schema (draft-07)
microcms schema pull --format json-schema --include-extensions --out schema.json --json
microcms api schema export blogs --out blogs-api-schema.json --json       # discoverable alias for single-endpoint export
microcms api create --file api-schema.json --dry-run --json
microcms api create --file api-schema.json --json
microcms validate blogs --file payload.json --json
microcms content doctor --json                                                   # read-only health checks over existing contents
microcms media unused --json                                                     # media not referenced by published contents: candidates only (read-only)
microcms content snapshot --out snapshot.json --json                             # save contents+schemas for offline analysis (read-only)
microcms content references categories <contentId> --json                        # who references this content (read-only)
microcms content references categories <contentId> --snapshot snapshot.json --json  # same, offline from a snapshot
microcms content merge-plan categories --from <id> --to <id> --json              # simulate a merge, writes nothing
microcms content merge-plan categories --from <id> --to <id> --snapshot snapshot.json --json  # same, offline
microcms content graph --json                                                   # real-data reference graph: nodes, edges, aggregates (read-only)
microcms content graph --snapshot snapshot.json --json                          # same, offline from a snapshot
microcms content snapshot diff before.json after.json --json                   # what changed between two snapshots (offline, read-only)
microcms content create blogs --file payload.json --dry-run --json
microcms content create blogs --file payload.json --json
```

## Non-negotiable rules

1. Always add `--json` for machine decisions.
2. Always run write commands with `--dry-run` before real execution.
3. Always validate before create/update/import/bulk; `api create` validates its API creation payload file before the write.
4. Prefer `--strict-warnings` for `content import` and `content bulk`.
5. Decide success by both `.ok` and process exit code.
6. Keep `meta.requestId` in logs for incident analysis.
7. If a write times out or its outcome is unknown, do not re-run it blindly: first verify the current state (list to check whether a create landed, read back after update/delete/status changes), then retry only what is still missing.
8. Before deleting or unpublishing, check who references the target (`content references` / `media unused`); after a write, read back and confirm the goal was reached, not just that the command succeeded.

## Exit code policy

| Code | Meaning | Agent action |
|------|---------|--------------|
| `0` | Success | Proceed to the next step |
| `2` | Invalid input | Fix payload/options and retry |
| `3` | Auth error | Re-check auth resolution |
| `4` | Permission error | Verify API key scope and endpoint permissions |
| `5` | Network/timeout | Outcome may be unknown: for writes, verify state before retrying (list to check existence after create, read back after update/delete); retry reads with adjusted timeout/retry options |
| `6` | Conflict | Re-read content state and resolve the conflict; retry only when repeating the write is safe |
| `1` | Unknown error | Inspect error details and partial results (bulk/import may have partly succeeded). For writes, verify remote state before retrying; use --verbose only when safe to repeat |

## Error recovery fields

Every error JSON carries `outcome`, `safeToRepeat`, and `nextAction` next to `code`/`message`/`retryable`, so branching does not depend on prose:

- `outcome`: `not-started` (rejected before any change could happen), `failed` (the server definitively rejected it; nothing landed), `partial` (some operations landed, others did not), or `unknown` (the change may or may not have landed, e.g. a write timeout).
- `safeToRepeat`: re-running the same command cannot duplicate or compound a change that may already have landed. It does not promise success; an auth error is safe to repeat but will fail again until credentials are fixed.
- `nextAction.code`: `fix-input`, `fix-credentials`, `fix-permissions`, `fix-environment`, `resolve-conflict`, `retry`, `verify-state`, or `inspect-details`, with a human-readable `nextAction.message`.
- `retryable` only says the failure looks transient. When `safeToRepeat` is `false`, verify the current state first (list/read back) even if `retryable` is `true`. Bulk/import partial failures also carry an aggregate `recovery` (bulk) or `details.importProgress` (import) showing how far execution got.

## JSON gate template

```bash
run_mcms() {
  local out
  out=$(microcms "$@" --json 2>&1) || {
    printf '%s\n' "$out" >&2
    return 1
  }
  printf '%s\n' "$out" | jq -e '.ok == true' >/dev/null || {
    printf '%s\n' "$out" | jq .
    return 1
  }
  printf '%s\n' "$out"
}
```

## Read references on demand

- Setup and auth: [references/setup-and-auth.md](references/setup-and-auth.md)
- Safe CRUD workflow and anti-patterns: [references/safe-workflows.md](references/safe-workflows.md)
- Bulk/import contracts and recovery: [references/bulk-and-import.md](references/bulk-and-import.md)
- Docs/search/spec and agent-browser loop: [references/docs-and-search.md](references/docs-and-search.md)

Always prefer the CLI docs/search/task/spec surface before reaching for any external tool.

## Built-in safe task workflows

These sections are derived from the built-in `microcms task guide` data.

### `docs-read-spec` - Read Official Docs via CLI

Use CLI-first docs/search commands to inspect official microCMS documentation without leaving mcms-cli.

Risk: `low`
Requires confirmation: `no`

1. `microcms search "<query>" --scope all --json`
   Risk: `low`, confirmation: `no`
2. `microcms docs get --category <category> --file "<filename>" --json`
   Risk: `low`, confirmation: `no`
   Note: CLI remains the official entrypoint even when the underlying source resolves to the bundled docs runtime.
3. `microcms spec --json`
   Risk: `low`, confirmation: `no`

### `api-schema-inspect` - Inspect API Schema Safely

Read official docs and inspect a single endpoint schema without exporting files yet.

Risk: `low`
Requires confirmation: `no`

1. `microcms search "api schema" --scope all --json`
   Risk: `low`, confirmation: `no`
2. `microcms docs get --category management-api --file "APIスキーマ取得API（フィールド定義やカスタムフィールド）.md" --json`
   Risk: `low`, confirmation: `no`
3. `microcms api schema inspect <endpoint> --json`
   Risk: `low`, confirmation: `no`

### `api-schema-export` - Export Reusable API Schema

Export a single endpoint schema in API import-compatible shape while keeping schema pull canonical.

Risk: `low`
Requires confirmation: `no`

1. `microcms docs get --category manual --file " APIスキーマのエクスポート／インポート.md" --json`
   Risk: `low`, confirmation: `no`
2. `microcms api schema inspect <endpoint> --json`
   Risk: `low`, confirmation: `no`
3. `microcms api schema export <endpoint> --out <endpoint>-api-schema.json --json`
   Risk: `low`, confirmation: `no`
   Note: Canonical equivalent: `microcms schema pull --format api-export --endpoints <endpoint> --out <endpoint>-api-schema.json --json`.

### `api-schema-import-compat` - Prepare API Import-Compatible Schema JSON

Produce the JSON shape accepted by the UI import flow, while documenting import limitations.

Risk: `low`
Requires confirmation: `no`

1. `microcms docs get --category manual --file " APIスキーマのエクスポート／インポート.md" --json`
   Risk: `low`, confirmation: `no`
   Note: Relation targets are not fully restored by import and still require follow-up in the UI.
2. `microcms schema pull --format api-export --endpoints <endpoint> --out <endpoint>-api-schema.json --json`
   Risk: `low`, confirmation: `no`
3. `microcms api schema inspect <endpoint> --json`
   Risk: `low`, confirmation: `no`

### `api-create` - Create an API Safely

Validate an API creation payload and create a new API with dry-run first.

Risk: `high`
Requires confirmation: `yes`

1. `microcms api create --file <api-schema.json> --name <name> --endpoint <endpoint> --type <list|object> --dry-run --json`
   Risk: `high`, confirmation: `yes`
   Reason: Creates an API and may incur additional charges when --allow-additional-charge is used.
2. `microcms api create --file <api-schema.json> --name <name> --endpoint <endpoint> --type <list|object> --json`
   Risk: `high`, confirmation: `yes`
   Reason: Creates an API and may incur additional charges when --allow-additional-charge is used.
   Note: Use --name/--endpoint/--type when the file contains schema fields without the basic API settings. Add --allow-additional-charge only when the extra charge is intended.
3. `microcms schema pull --format api-export --endpoints <endpoint> --json`
   Risk: `low`, confirmation: `no`
   Note: If creation timed out, check here first whether the API was created before retrying.

### `content-create` - Create Content Safely

Validate payload and create a new content item with dry-run first.

Risk: `low`
Requires confirmation: `no`

1. `microcms validate <endpoint> --file <payload.json> --json`
   Risk: `low`, confirmation: `no`
2. `microcms content create <endpoint> --file <payload.json> --dry-run --json`
   Risk: `low`, confirmation: `no`
3. `microcms content create <endpoint> --file <payload.json> --json`
   Risk: `low`, confirmation: `no`
4. `microcms content get <endpoint> <createdId> --json`
   Risk: `low`, confirmation: `no`
   Note: If creation timed out, list the endpoint first to check whether the content already exists; do not create it again blindly.

### `content-update` - Update Content Safely

Validate and update an existing item while preserving dry-run safety checks.

Risk: `medium`
Requires confirmation: `no`

1. `microcms validate <endpoint> --file <payload.json> --json`
   Risk: `low`, confirmation: `no`
2. `microcms content update <endpoint> <id> --file <payload.json> --dry-run --json`
   Risk: `medium`, confirmation: `no`
3. `microcms content update <endpoint> <id> --file <payload.json> --json`
   Risk: `medium`, confirmation: `no`
4. `microcms content get <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
   Note: If the update timed out, read back first to see whether it was applied before retrying.

### `content-delete` - Delete Content with Guardrails

Precheck target content, then dry-run and confirm before delete.

Risk: `high`
Requires confirmation: `yes`

1. `microcms content get <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
2. `microcms content references <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
   Note: If other contents reference the target, decide how to handle them first. Unknown (unchecked) is not zero references.
3. `microcms content delete <endpoint> <id> --dry-run --json`
   Risk: `high`, confirmation: `yes`
   Reason: Deletes content and recovery depends on backups or export data.
4. `microcms content delete <endpoint> <id> --json`
   Risk: `high`, confirmation: `yes`
   Reason: Deletes content and recovery depends on backups or export data.
5. `microcms content meta get <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
   Note: A not-found result confirms deletion. Do not treat permission or network errors as proof the content is gone. If deletion timed out, check here before retrying.
6. `microcms content references <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
   Note: Zero referencing contents does not by itself prove the target was deleted; that is what the metadata check above is for.

### `content-import` - Bulk Import Content

Run strict dry-run validation before importing multiple records.

Risk: `high`
Requires confirmation: `yes`

1. `microcms content export <endpoint> --out backup/<endpoint>.json --json`
   Risk: `low`, confirmation: `no`
2. `microcms content import <endpoint> --file <contents.json> --dry-run --strict-warnings --json`
   Risk: `high`, confirmation: `yes`
   Reason: Writes many records and may overwrite existing content when --upsert is used.
3. `microcms content import <endpoint> --file <contents.json> --json`
   Risk: `high`, confirmation: `yes`
   Reason: Writes many records and may overwrite existing content when --upsert is used.
   Note: Add --upsert only when update-by-id behavior is required.
4. `microcms content get <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
   Note: First inspect the created/updated counts and results in the import output, then read back each target id and compare it with the intended record. If the import failed partway, the error carries outcome/safeToRepeat/nextAction and details.importProgress showing how far it got. Identify any record whose outcome is unknown before re-running; re-running may duplicate records without --upsert.
5. `microcms content doctor --json`
   Risk: `low`, confirmation: `no`
   Note: Doctor checks content health only; it cannot tell whether the intended records were imported. Use it as a supplement, not as proof the import landed.

### `content-bulk` - Execute Bulk Operations

Validate operation file and execute create/update/delete/status actions safely.

Risk: `high`
Requires confirmation: `yes`

1. `microcms content bulk --file <operations.json> --dry-run --validate-payload --strict-warnings --json`
   Risk: `high`, confirmation: `yes`
   Reason: Runs multiple write operations and may leave partial state when failures occur.
2. `microcms content bulk --file <operations.json> --stop-on-error --json`
   Risk: `high`, confirmation: `yes`
   Reason: Runs multiple write operations and may leave partial state when failures occur.
3. `microcms content get <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
   Note: First inspect results/failed/skipped in the bulk output, then read back each target id and compare it with the intended change. Identify operations whose outcome is unknown; if execution timed out, check which operations landed before re-running the file.
4. `microcms content doctor --json`
   Risk: `low`, confirmation: `no`
   Note: Doctor checks content health only; it cannot tell whether the intended changes were applied. Use it as a supplement, not as proof the bulk run landed.

### `content-status-set` - Change Content Status

Review metadata and change published/draft status with confirmation.

Risk: `medium`
Requires confirmation: `yes`

1. `microcms content meta get <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
2. `microcms content references <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`
   Note: Unpublishing removes the content from API responses, so referencing contents lose the relation value.
3. `microcms content status set <endpoint> <id> --status <PUBLISH|DRAFT> --dry-run --json`
   Risk: `medium`, confirmation: `yes`
   Reason: Changes published/draft state and can affect public visibility immediately.
4. `microcms content status set <endpoint> <id> --status <PUBLISH|DRAFT> --json`
   Risk: `medium`, confirmation: `yes`
   Reason: Changes published/draft state and can affect public visibility immediately.
5. `microcms content meta get <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`

### `content-created-by-set` - Change Content Creator

Safely update createdBy metadata in Management API.

Risk: `medium`
Requires confirmation: `yes`

1. `microcms content created-by set <endpoint> <id> --member <memberId> --dry-run --json`
   Risk: `medium`, confirmation: `yes`
   Reason: Changes creator metadata and affects audit trails.
2. `microcms content created-by set <endpoint> <id> --member <memberId> --json`
   Risk: `medium`, confirmation: `yes`
   Reason: Changes creator metadata and affects audit trails.
3. `microcms content meta get <endpoint> <id> --json`
   Risk: `low`, confirmation: `no`

### `media-upload` - Upload Media

Verify local file before uploading media assets.

Risk: `low`
Requires confirmation: `no`

1. `microcms media upload <path> --dry-run --json`
   Risk: `low`, confirmation: `no`
2. `microcms media upload <path> --json`
   Risk: `low`, confirmation: `no`
3. `microcms media list --file-name <keyword> --json`
   Risk: `low`, confirmation: `no`
   Note: If upload timed out, check whether the asset already exists before uploading again.

### `media-delete` - Delete Media

Validate target URL and confirm before deleting media assets.

Risk: `high`
Requires confirmation: `yes`

1. `microcms media list --file-name <keyword> --json`
   Risk: `low`, confirmation: `no`
2. `microcms media unused --json`
   Risk: `low`, confirmation: `no`
   Note: Candidates only: media referenced by drafts or from outside microCMS still appear. Unknown is not zero references.
3. `microcms media delete --url <media-url> --dry-run --json`
   Risk: `high`, confirmation: `yes`
   Reason: Deletes media assets and referenced files may be hard to recover.
4. `microcms media delete --url <media-url> --json`
   Risk: `high`, confirmation: `yes`
   Reason: Deletes media assets and referenced files may be hard to recover.
5. `microcms media list --file-name <keyword> --json`
   Risk: `low`, confirmation: `no`

## Visualizing investigation results

mcms-cli returns structured JSON; presentation is up to you. When a user needs to understand or decide, propose or generate a visualization from the JSON instead of pasting raw output:

- Understand API relationships: a reference diagram (`schema relations` / `schema diagram`).
- See where real contents are used: a reference graph (`content graph`) or reverse-lookup list (`content references`).
- Check the impact of a change: a before/after comparison (`content merge-plan`, `content doctor`).
- Review cleanup candidates: a checklist of findings and unreferenced media candidates (`content doctor`, `media unused`). Candidates are for review only; media referenced only by drafts or from outside microCMS still appear, so never treat the list as a deletion decision.
- Choose among candidates: an interactive UI. Recompute from a snapshot or already-fetched JSON as the selection changes; do not re-fetch on every toggle (`content snapshot`, then `--snapshot`).
- Share with a team: a single self-contained HTML file.
- Check continuously: a CI report.

Choose the rendering technology from the runtime environment and the user's preference; do not depend on one specific UI library. Whatever you render:

- Never present unchecked data as zero. Carry the investigation scope and uncertainty into the view: show what was checked, what was not, and why (`unknownEndpoints`, `scope`, `warnings`).
- Keep selection separate from execution approval. A choice made in a generated UI is not permission to write; execution still goes through `--dry-run` and separate confirmation.
- Show display names, not IDs alone. `content references`, `content merge-plan` and `content graph` include `displayName` for the target and each referencing content, with `displayNameStatus` (`resolved` / `none` / `not-found` / `unknown`) saying why a name is missing; merge-plan also carries an `entities` dictionary nested by endpoint (`entities[endpoint][contentId]`) labelling every id in its before/after lists, so labels never need a second lookup. If other JSON has IDs without display names, resolve names before showing candidates. Do not make the user judge by ID alone.
- To offer merge candidates (for example which categories to consolidate), take them from `content graph` nodes filtered to the endpoint, using each node's `displayName`, `referencingContents` and `incomingEdges` to rank them; then simulate the chosen pair with `content merge-plan --from <id> --to <id>` (add `--only-changed` when only the affected contents matter, and read `filter.returnedContents` against the unfiltered `summary`). Both steps work offline from one snapshot.

## Notes for this repository

- Use `assets/commands.json` as the primary source of truth for command behavior.
- Assume the JSON envelope contract: `ok/data/meta` for success, `ok/error/meta` for failure.
- The packaged skill is derived from repository sources and should be regenerated, not hand-edited.

