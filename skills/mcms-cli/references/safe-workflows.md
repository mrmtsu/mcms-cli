# Safe workflows

## Preflight

1. Check `microcms auth status --json` and `microcms config doctor --json`.
2. Confirm the service, endpoint, IDs, credential source and permission to write.
3. Save a backup and read the schema. Use `validate` on full records. For partial updates, check the supplied fields with `content update --dry-run` and inspect the validation warnings.
4. Preview with `--dry-run`. Require exit code 0 and `.ok == true` at every step.
5. Review the normalized payload, risk and confirmation fields. Only for an
   authorized operation, replace `--dry-run` with `--execute` in the reviewed command.
6. Read back the result. Verify the intended change before continuing.

## Prepare and preview

These examples are alternatives. Replace `blogs` and `post-1` with the checked
target. Protect exported content and never commit it.

```bash
microcms content export blogs --out backup.json --json
microcms schema pull --out schema.json --json
microcms validate blogs --file payload.json --json
microcms content create blogs --file payload.json --dry-run --json
microcms api info blogs --json
microcms content update blogs post-1 --file changes.json --dry-run --json
```

Before deletion or unpublishing, check references. Before deleting media, inspect
`media unused`. Incomplete scans, drafts and external references require review.

```bash
microcms content references blogs post-1 --json
microcms content delete blogs post-1 --dry-run --json
microcms media unused --json
```

## Managed JSON files

`content pull` saves each record as `<dir>/<endpoint>/records/<id>.json`, with
the manifest `<dir>/<endpoint>/_manifest.json` and the schema
`<dir>/schema/<endpoint>.json`. Edit a file to update its record. Add a file
under `records/` to create one: until the push its name without `.json` stands
for the ID, then the service assigns the ID and the push renames the file.
Move a file from `records/` to `deletions/` to delete the remote record.

```bash
microcms content pull blogs --out workdir --json
microcms content sync-status blogs --dir workdir --json
microcms content push blogs --dir workdir --only-changed --dry-run --json
microcms content push blogs --dir workdir --id post-1 --dry-run --json
```

Keep `--only-changed`: without it a push updates every record that has a
file. `--id` and `--ids` take exact content IDs, never file names. Without an
endpoint, an ID selects the record of that ID in every endpoint folder. An ID
without a managed file is an error. A pull checks every selected endpoint
before it writes and does not replace an edited file. If it stops while
saving, the error has `safeToRepeat: true`: remove the cause that the message
names and run the same pull again.

## Recovery

Treat `error.outcome` of `partial` or `unknown`, or `error.safeToRepeat == false`,
as a stop signal. Follow `error.nextAction`. Check existence with `content list`
after a create, and use `content get` or `content meta get` after a change.
After a managed JSON failure, inspect `error.details.execution.results[].error.details.landedOperation` before
repairing local state. A CLI rollback does not undo a remote operation.
When a push with `--ids` stopped part-way, leave out the IDs that succeeded:
a created record has a new file name and a deleted one has no file, so its
old ID is rejected. If the file of a created record already has its new name
but the manifest was not saved, pull that endpoint before the next push: the
pull adds the missing entry, and a push without it would create the record
a second time.
