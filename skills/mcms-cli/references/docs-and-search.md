# Documentation, search and UI verification

Use `microcms` for command discovery. The CLI is an unofficial tool.
For product behavior, verify the current [microCMS documentation](https://document.microcms.io/).
Distinguish CLI observations from the service's documented behavior.

## Offline discovery

These commands use the embedded index and require no API key.

```bash
microcms docs list --json
microcms search "api schema" --scope all --json
microcms spec --json
microcms spec content push --json
microcms task suggest "schema export" --json
microcms task guide api-schema-export --json
```

The bundled index contains titles and stable document IDs. Use an ID from
`docs list` or the `ref` field of a document search result. The first fetch uses
the official public site. Use `--offline` for an existing cache or `--refresh`
to request a fresh copy. Never forward API keys or private content.

```sh
microcms docs get content-api/get-list-contents --json
microcms docs get content-api/get-list-contents --offline --json
```

## Preflight and verification

Confirm the profile, endpoint and content ID before acting. Replace the example
endpoint and ID with verified values. Check exit status and `.ok == true` after
each step.

```bash
microcms auth status --json
microcms config doctor --json
microcms api schema export blogs --out blogs-api-schema.json --json
microcms validate blogs --file payload.json --json
microcms content status set blogs post-1 --status PUBLISH --dry-run --json
```

Review the preview before an authorized write. Read back the affected item.
When UI verification is requested, reload the admin page and confirm that the
displayed service, endpoint, content ID and status match the intended change.
