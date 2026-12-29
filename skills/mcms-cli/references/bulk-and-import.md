# Bulk and import

## Bulk file contract

Place the operations in a JSON object. The following example uses synthetic IDs.

```json
{
  "operations": [
    { "action": "create", "endpoint": "blogs", "payload": { "title": "A" } },
    { "action": "update", "endpoint": "blogs", "id": "post-1", "payload": { "title": "B" } },
    { "action": "delete", "endpoint": "blogs", "id": "post-2" },
    { "action": "status", "endpoint": "blogs", "id": "post-3", "status": "PUBLISH" }
  ]
}
```

## Preview

Check the destination and each ID. Back up affected endpoints, check references
before deletion, and require exit code 0 and `.ok == true` after each command.
Choose the preview matching the requested operation.

```bash
microcms schema pull --out schema.json --json
microcms content export blogs --out backup.json --json
microcms content references blogs post-2 --json
microcms content bulk --file bulk.json --validate-payload --strict-warnings --dry-run --json
microcms content import blogs --file import.json --upsert --strict-warnings --dry-run --json
```

Use `--upsert` only if updating existing IDs is intended. A missing ID or a
404 on update leads to a create with a new ID. Replaying the file can create
duplicates even with `--upsert`. Compare `sourceId` with the returned `id`. Use
`--continue-on-error` only when partial success is explicitly acceptable.
For an authorized write, replace `--dry-run` with `--execute` in the reviewed command.

## Reconcile partial success

Inspect failed bulk operations under `error.details.results`, `failed`, `skipped` and `recovery`. On an import check `created`, `updated` and `results`. If the
command stopped, inspect `error.details.importProgress`, `error.outcome`,
`error.safeToRepeat` and `error.nextAction`. Stop automation on any failure.

Read back each affected record. Check for a landed create before retrying it.
Prepare a new preview containing only confirmed outstanding operations.
Never replay a whole batch just because the last response was lost.
