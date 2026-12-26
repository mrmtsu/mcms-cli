# Documentation, search and UI verification

Use `microcms` for command discovery. The CLI is an unofficial tool.
For product behavior, verify the current [microCMS documentation](https://document.microcms.io/).
Distinguish CLI observations from the service's documented behavior.

## Offline discovery

These commands use the embedded index and require no API key.

```bash
microcms docs list --source local --json
microcms search "api schema" --scope all --source local --json
microcms spec --json
microcms task suggest "schema export" --json
microcms task guide api-schema-export --json
```

The index contains titles and filenames. For article bodies the CLI verifies a
pinned `microcms-document-mcp-server` archive by SHA-512. It never executes code
from the archive. To populate the cache online, leave `MICROCMS_DOC_MCP_COMMAND`
unset and use the default source. To require offline access, use `--source local`.

```bash
microcms docs get --category content-api --file "コンテンツ一覧取得API.md" --json
microcms docs get --source local --category content-api --file "コンテンツ一覧取得API.md" --json
```

An uncached article is unavailable offline. Check stderr for the expected
cache path. The compatibility label `sourceResolved: "mcp"` can refer to the
pinned data. Only an explicitly configured external provider starts a separate
process. Keep it disabled unless the user requested it.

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
