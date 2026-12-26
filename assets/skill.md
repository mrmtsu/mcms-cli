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

{{WORKFLOWS}}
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

