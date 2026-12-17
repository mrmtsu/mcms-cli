# mcms-cli

English | [日本語](./README.ja.md)

> Unofficial project. This CLI is not affiliated with, endorsed by, or maintained by microCMS.

AI/CI friendly CLI for microCMS with stable `--json` output and deterministic exit codes.

## Naming

- GitHub repository name: `mcms-cli`
- npm package name: `@mrmtsu/mcms-cli`
- command you run: `microcms`
- local storage identifier (config dir / keychain service): `mcms-cli`

`microcms` as the command name is intentional for readability.  
This project is unofficial, and that is explicitly stated in this README.

## Install

Use Node.js 22.24.0 or newer 22.x, 24.24.0 or newer 24.x, or 26.15.0 or newer 26.x. Update Node.js itself to receive its security fixes; updating this CLI does not update the runtime.

```bash
npm i -g @mrmtsu/mcms-cli
# or
npx @mrmtsu/mcms-cli --help
```

## Try it first (read-only)

mcms-cli returns the state of your content operations as JSON; the screen is up to you or your AI to build. Start with two read-only checks that write nothing. You need a supported Node.js version (see Install) and a shell such as bash or zsh.

1. Install (one of the two)

```bash
npm i -g @mrmtsu/mcms-cli
```

```bash
# or with mise
mise use -g npm:@mrmtsu/mcms-cli
```

```bash
microcms --version   # success looks like a version number, e.g. 0.12.0
```

2. Set up a profile

`<service-domain>` is the `<service-domain>` part of your service URL, `https://<service-domain>.microcms.io`. `my-service` is any profile name you like. Issue an API key in the microCMS admin console, preferably without write permissions. The two checks below need content reads (GET) plus Management API access to list APIs, read schemas, and list media.

```bash
microcms auth profile add my-service --service-domain <service-domain> --set-default --json
# profile add only saves the service domain; login saves the API key (hidden input).
microcms auth login --profile my-service --prompt --json
microcms auth status --json
```

Check that `auth status` reports `"apiKeyAvailable": true`. If it is `false` (on systems without a keychain, login cannot store the key), pass the key through an environment variable instead. The command below reads it without echo, so it does not land in your shell history.

```bash
read -s MICROCMS_API_KEY && export MICROCMS_API_KEY
microcms auth status --json   # confirm apiKeyAvailable: true
```

3. Run the read-only checks

```bash
# Health checks: empty required fields, broken references, unreferenced contents, and more
microcms content doctor --profile my-service --json > doctor.json
# Media candidates not referenced by any published content
microcms media unused --profile my-service --json > media-unused.json
```

Neither command writes to your service. Afterwards, confirm both files are non-empty and contain `"ok": true` near the top. On failure the error is printed to stderr and the file stays empty; do not hand an empty file to an AI in the next step.

Read the two results differently. For `content doctor`, `summary` (counts of errors / warnings / infos) and each endpoint's `checked` / `totalCount` show what was verified. For `media unused`, check `scope` (what was scanned, and `complete`), `warnings`, and `summary.unknown` (how much could not be checked). Anything that could not be checked is reported as unknown, not zero. Note that `media unused` scans published contents only, so media referenced only by drafts or from outside microCMS still appear as candidates; the warning saying so is expected and always present.

4. Hand the JSON to an AI and ask for an operations screen

The JSON contains information about your contents and media. Before sharing it with an AI or your team, check that the scope is safe to share. Then start your AI in the directory holding the two files and ask, for example:

```text
Read doctor.json and media-unused.json in the current directory, and build
a screen for reviewing the findings and the unreferenced media candidates
as a single HTML file.
- If either file is empty or ok is false, do not build anything; report that instead.
- Show warnings and unknown entries as "could not be checked", never as zero.
- Selections in the screen are for review only. Do not delete or change anything.
```

## Agent Skill

This repository includes a generated Agent Skill at `skills/mcms-cli/SKILL.md`.
The packaged skill follows the open Agent Skills format, is derived from repository sources, and is shipped with the npm package.

```bash
npx skills add mrmtsu/mcms-cli --skill mcms-cli
```

For contributors:

```bash
npm run skill:generate
npm run skill:check
```

## FAQ

### Is this the official microCMS CLI?

No. This is an unofficial community project and is not affiliated with microCMS.

### How do I install it quickly?

Use `npm i -g @mrmtsu/mcms-cli` and run `microcms --help`.

### Why are there different names (`mcms-cli`, `@mrmtsu/mcms-cli`, `microcms`)?

`mcms-cli` is the repository/storage identifier, `@mrmtsu/mcms-cli` is the npm package, and `microcms` is the command for readability.

## Auth

This MVP uses API keys (not OAuth).

```bash
# Recommended for CI/non-interactive:
export MICROCMS_SERVICE_DOMAIN=<service-domain>
export MICROCMS_API_KEY=<api-key>

# Optional: use a named profile
microcms auth profile add <profile-name> --service-domain <service-domain> --set-default
microcms auth profile list --json
# Note: profile add only saves the service domain. Save API key separately via login.
printf '%s' '<api-key>' | microcms auth login --profile <profile-name> --api-key-stdin

# Or store key in keychain:
printf '%s' '<api-key>' | microcms auth login --service-domain <service-domain> --api-key-stdin
# Interactive TTY prompt (hidden input):
microcms auth login --service-domain <service-domain> --prompt
microcms auth status --json
```

Resolution order for API key:
1. `--api-key` / `--api-key-stdin`
2. `MICROCMS_API_KEY`
3. OS keychain for selected profile (if available)
4. OS keychain entry for resolved service domain

Resolution order for service domain:
1. `--service-domain`
2. `MICROCMS_SERVICE_DOMAIN`
3. selected profile in config (`--profile`, `MICROCMS_PROFILE`, default profile)
4. config file value (`$XDG_CONFIG_HOME/mcms-cli/config.json`)

## Commands

### Core API operations

```bash
microcms api list --json
microcms api info <endpoint> --json
microcms api schema inspect <endpoint> --json
microcms api schema export <endpoint> --out <endpoint>-api-schema.json --json
microcms api create --file api-schema.json --dry-run --json
microcms api create --file api-schema.json --json
microcms member get <memberId> --json

microcms content list <endpoint> --json
microcms content list <endpoint> --all --json
microcms content get <endpoint> <id> --json
microcms content pull <endpoint> --all --out managed-content --format managed-json --json
microcms content verify <endpoint> --dir managed-content --only-changed --json
microcms content push <endpoint> --dir managed-content --json
microcms content push <endpoint> --dir managed-content --execute --json
microcms content sync-status <endpoint> --dir managed-content --json
microcms content meta list <endpoint> --json
microcms content meta get <endpoint> <id> --json
microcms content status set <endpoint> <id> --status PUBLISH --json
microcms content created-by set <endpoint> <id> --member <memberId> --json
microcms content create <endpoint> --file payload.json --json
microcms content create <endpoint> --file payload.json --dry-run --json
microcms content update <endpoint> <id> --file payload.json --json
microcms content delete <endpoint> <id> --json
microcms content diff <endpoint> <id> --draft-key <draftKey> --json
microcms content export <endpoint> --out backup/notes.json --json
microcms content export <endpoint> --out backup/notes.csv --format csv --json
microcms content export --all --out backup/ --json
microcms content import <endpoint> --file backup/notes.json --json
microcms content import <endpoint> --file backup/notes.json --dry-run --json
microcms content import <endpoint> --file backup/notes.json --dry-run --strict-warnings --json
microcms content import <endpoint> --file backup/notes.json --upsert --interval 200 --json
microcms content bulk --file operations.json --json
microcms content bulk --file operations.json --dry-run --json
microcms content bulk --file operations.json --dry-run --validate-payload --json
microcms content bulk --file operations.json --dry-run --strict-warnings --json
microcms content bulk --file operations.json --stop-on-error --json
microcms content bulk --file operations.json --continue-on-error --json

microcms media list --json
microcms media list --limit 20 --image-only --file-name logo --json
microcms media list --token <token> --json
microcms media upload <path> --json
microcms media upload <path> --dry-run --json
microcms media delete --url <media-url> --json
microcms media unused --json
microcms validate <endpoint> --file payload.json --json
microcms content doctor --json
microcms content doctor <endpoint> --rules doctor-rules.json --json
microcms content references categories <contentId> --json
microcms content merge-plan categories --from <id> --to <id> --json
microcms content snapshot --out snapshot.json --json
microcms content references categories <contentId> --snapshot snapshot.json --json
microcms content merge-plan categories --from <id> --to <id> --snapshot snapshot.json --json
microcms content graph --json
microcms content graph --snapshot snapshot.json --json
microcms content snapshot diff before.json after.json --json
```

- `media unused` lists media not referenced by any published content as candidates (read-only). The scanned scope is in `scope`; endpoints that could not be checked stay unknown in `warnings` and `summary.unknown`. Media referenced only by drafts or from outside microCMS still appear as candidates, so use the result to review candidates, not as a deletion decision by itself.
- `content export --all` exports list APIs. Object APIs are skipped.
- `content pull` / `content verify` / `content push` / `content sync-status` are the managed-json first cut for file-based content workflows.
- managed-json v1 supports list APIs only. Object APIs, media sync, hooks/revalidate, and auto-merge are out of scope.
- `content push` is verify-first by default and only performs remote writes when `--execute` is set.
- `content doctor` runs read-only health checks over existing contents: required fields left empty, select values outside the schema options, broken relations, duplicate values in unique fields, and unreferenced contents. Checks are derived from each API schema; service-specific rules (extra required fields, unique keys, stale status detection) can be supplied with a `--rules` JSON file. For an endpoint whose contents are not expected to be referenced, set `"orphan": false` for that endpoint in the rules file to skip the unreferenced check there.
- `content references <endpoint> <contentId>` lists the published contents that reference one content, with concrete field paths (custom and repeater fields included) and list positions. Referencing contents and reference places are counted separately; endpoints that cannot be read are reported as unknown, not zero. `content merge-plan <endpoint> --from <id> --to <id>` simulates merging one content into another (for example two categories) without writing: before/after reference ids per content, duplicates removed, and `--exclude endpoint:contentId` for contents to leave unchanged (a bare content id matches every endpoint). `--only-changed` returns only the contents that would change in `contents`, while `summary` still covers the whole plan; the `filter` block (`{onlyChanged, returnedContents}`) states the narrowing so a short list is never read as the whole result. Both commands include display names so nobody has to judge by ID alone: `target.displayName` (merge-plan: `fromDisplayName` / `toDisplayName`) and a `displayName` on each referencing content, chosen from a title-like text field (`title` / `name` / `label` / `headline` only, with no fallback to other text fields, so a body field is never adopted as a name — the same field a snapshot stores). A missing name is always `null`, never omitted, and `displayNameStatus` says why: `resolved`, `none` (checked, no usable label value), `not-found` (checked, not among the published contents), or `unknown` (could not be checked, for example the endpoint is outside a snapshot's scope). Referencing contents were scanned, so their `null` always means `none`. Target names come from already-fetched contents or expanded relation values when possible; live runs otherwise make one batched lookup by ids (plus the target schema when `--endpoints` kept it out of the scan scope), and a failed lookup is reported as `unknown` with a warning instead of failing the analysis. Merge-plan additionally returns an `entities` dictionary nested by endpoint (`entities[endpoint][contentId]`, each with `displayName` and `displayNameStatus`) covering every id in the returned before/after lists — including referenced contents that are neither the merge source nor the target — so labels never need a second lookup; offline runs resolve from the snapshot only and leave out-of-scope ids `unknown`. To offer merge candidates, take them from `content graph` nodes filtered to the endpoint (ranked by `referencingContents` / `incomingEdges`), then simulate the chosen pair with `content merge-plan`; both steps work offline from one snapshot.
- `content snapshot --out <file>` saves the schemas and published contents of every API (or `--endpoints`) to one JSON file (`content-snapshot/v1`, following the `schema pull` bundle shape), so `content references`, `content merge-plan`, and `content graph` can be re-run offline with `--snapshot <file>` instead of fetching the service for every selection. The file records the service domain, capture time, and scope: endpoints in scope, per-endpoint record counts, and endpoints that could not be read with their reason, so unknown stays distinct from zero. By default each record is reduced to its id, one display label field, and its reference field values reduced to ids, so bodies do not linger in the file; `--full` stores records as fetched, including bodies. The file is written with owner-only permissions (`0600`); still treat it as content data and do not commit it. Offline results keep the live JSON shape, with `source: {kind: "snapshot", path, pulledAt, full}` and `checkedAt` set to the capture time, so the state being analyzed is explicit. `--endpoints` can narrow an offline run to part of the snapshot scope.
- `content graph` lists the real-data reference graph of the whole service as JSON: scanned contents as `nodes` (endpoint, contentId, displayName, incoming/outgoing edge counts, distinct referencing contents), concrete reference places as `edges` (referencing endpoint/contentId/displayName, field path with repeater indexes, list position, single/multiple, referenced endpoint/contentId/displayName with `toDisplayNameStatus`), per-endpoint aggregates in `endpointSummary`, and a `summary` (nodes, edges, referenced/unreferenced nodes, missing and unscanned targets, unknown endpoints) so no recounting is needed. The default scope is every API and every published content with no record cap — a graph that silently stopped partway would present unchecked contents as unreferenced — and `--endpoints` narrows the scope explicitly; `scope` always states the endpoints, scanned endpoints, record count, published-only, and `complete`. Counts cover the scanned endpoints only: unreadable endpoints keep `null` counts in `endpointSummary` and are listed in `unknownEndpoints` (unknown, not zero), and a node counted as unreferenced is unreferenced by the scanned contents. An edge target in a scanned endpoint but absent from its published contents is `not-found` (a broken, draft-only, or unpublished reference, counted in `summary.missingTargets`); a target in an unscanned endpoint (unreadable or outside the scope) has no node, is counted in `summary.unscannedTargets`, and its name is `unknown` unless the expanded relation value carried it. Nodes and edges are sorted deterministically, and `--snapshot <file>` reproduces the same graph offline.
- `content snapshot diff <before.json> <after.json>` compares two saved snapshots offline and reports what changed: contents added or removed per endpoint with display names, display name changes, reference places added, removed or moved by repeater reordering (`movedReferences`), relation fields added or removed, and per-endpoint and total aggregates in `summary` / `endpointSummary`, so no recounting is needed. Only endpoints scanned in both snapshots are compared; an endpoint outside one snapshot's scope or unreadable in one of them is listed in `notComparedEndpoints` with its state on each side, never counted as added or removed contents. Snapshots from different services are rejected. A reduced snapshot stores no bodies, so body and other field edits are not detected and the output says so in `warnings`; when both snapshots are `--full`, `changedContents` also lists the changed top-level field names per content (never the values). Reordering a relationList alone is not a reference change. A reference whose target set is unchanged but whose position changed because repeater items were reordered is reported in `movedReferences`, not as added and removed (the order change itself still counts as a difference). The command succeeds whether or not differences exist; `--exit-code` returns exit code 1 when `hasDiff` is true, like `schema diff --exit-code`, which makes it usable as a CI gate on a scheduled snapshot.
- delete is explicit-only in managed-json workflows. Removing a record file does not delete remote content; use `deletions/<id>.json` tombstones.
- `content create/update --dry-run` validates against the API schema when it can be fetched and includes both the original `payload` and the write-time `normalizedPayload`.
- `content bulk --dry-run` checks operation-file structure without API calls.
- Add `--validate-payload` (or `--strict-warnings`) when you want schema-based payload checks.
- Single select fields are accepted as either `"value"` or `["value"]` in CLI payloads. `managed-json` stores single select as a string, and write execution normalizes it to the array shape expected by the API.

### Docs and Agent references (no API key / service domain required)

```bash
microcms search "api schema" --scope all --json
microcms docs get --category management-api --file "APIスキーマ取得API（フィールド定義やカスタムフィールド）.md" --json
microcms docs list --source auto --json
microcms docs get --category content-api --file "コンテンツ一覧取得API.md" --json
microcms search "content list" --scope all --json
microcms spec --json
microcms task list --json
microcms task suggest "schema export" --json
microcms task guide api-schema-export --json
microcms task suggest "delete content" --json
microcms task guide content-delete --json
```

- Use `docs`, `search`, `task`, and `spec` as the official CLI surface for agent guidance. External MCP usage should not be necessary for normal discovery.
- `docs get`: fetch official microCMS documentation markdown content through the CLI surface.
- `search`: search command/spec references and docs metadata (titles/filenames), and return recommended follow-up commands.
- `task suggest` / `task guide`: task-oriented runbook helpers for agent/CI workflows.

### Schema / Type helpers

```bash
microcms schema pull --out microcms-schema.json --json
microcms schema pull --format api-export --endpoints blogs --out blogs-api-schema.json --json
microcms schema pull --format json-schema --out schema.json --json
microcms schema pull --format json-schema --include-extensions --out schema.json --json
microcms schema pull --format json-schema --endpoints blogs --out blogs-schema.json --json
microcms schema diff --baseline microcms-schema.json --json
microcms schema diff --baseline microcms-schema.json --exit-code --json
microcms schema relations
microcms schema relations categories --incoming --json
microcms schema relations blogs --outgoing --schema microcms-schema.json --json
microcms schema diagram
microcms schema diagram --schema microcms-schema.json --format html --out schema.html --json
microcms schema diff --relations-only --baseline microcms-schema.json --exit-code --json
microcms types generate --schema microcms-schema.json --out microcms-types.d.ts --json
microcms types sync --out microcms-types.d.ts --json
microcms types sync --out microcms-types.d.ts --schema-out microcms-schema.json --json
```

`schema pull` is the canonical schema export entrypoint. Use `api schema export` as the discoverability alias when you want a single endpoint in API import-compatible shape.

Before changing categories, run `schema relations categories --incoming`. Each line points from a referencing field to its target, e.g. `blogs.category → categories`. Use `--outgoing` for targets only, or omit both flags for both directions. This checks schema definitions, not individual content usage.

- `schema relations` defaults to text and `schema diagram` to a Mermaid `flowchart LR`. Both accept `--format text|mermaid|html`.
- Each API appears once in the standalone HTML graph. For example, select Authors in Articles → Authors → Companies to see the article fields referencing authors and the author fields referencing companies. Follow a reference in the panel to inspect the adjacent API. Zoom and drag to explore larger graphs, or switch to List for unabridged paths. The HTML uses the first supported language in the browser’s preference list (Japanese or English), defaulting to English. Use 日本語 / EN to switch without losing the current search or selected API.
- With `--json`, each entry in `data.relations` has `from`, `fieldPath`, `to`, `multiple` and `required`. Paths include custom fields (`seo.related`) and repeaters (`blocks[].author`). The flags describe the leaf reference field.
- By default the CLI reads all schemas via the Management API before focusing on an endpoint. Use `--schema` with a default-format `schema pull` bundle for offline use. `--endpoints blogs,tags` restricts source schemas, so incoming references from other APIs are unknown. Check `data.scope.sources` for included sources and `data.externalEndpoints` for targets outside that scope.
- `schema diff --relations-only` reports added and removed references. A change of path, target, multiplicity or required flag appears as a removal and an addition. Use `--schema current.json` to compare two files and `--exit-code` to exit with code 1 when differences exist.

`api create` reads an API creation payload for the microCMS Management API from a JSON file. Use `--name`, `--endpoint`, or `--type` to fill in or override the basic settings when the file only contains schema fields. Always run `--dry-run --json` before creation, and add `--allow-additional-charge` only when plan-limit overage and its additional charge are intended.

For select fields in `apiFields` or `customFields[].fields`, each `selectItems[].id` must be exactly 10 characters. `api create --dry-run` reports an invalid ID before sending the request.

`--format json-schema` uses [`@mrmtsu/microcms-schema-adapter`](https://github.com/mrmtsu/microcms-schema-adapter) to convert microCMS schemas to JSON Schema (draft-07).

If type generation is your primary goal, we recommend using [wato787/microcms-cli](https://github.com/wato787/microcms-cli).
It provides strong coverage for complex schemas, including relation resolution, discriminated unions for repeaters, and recursive custom field typing.

### Config and completion

```bash
microcms config doctor --json
microcms completion install zsh --json
microcms completion uninstall --json
npm run hooks:install
npm run preflight:pr
```

### Auth profile management

```bash
microcms auth profile list --json
microcms auth profile add <name> --service-domain <service> [--set-default] --json
microcms auth profile use <name> --json
microcms auth profile remove <name> --json
```

`validate` is schema-aware when API metadata is available (required/unknown/type/enum-like checks).

Global options:

- `--json`
- `--plain`
- `--table`
- `--select <fields>`
- `--profile <name>`
- `--service-domain <serviceDomain>`
- `--api-key <apiKey>` (less secure)
- `--api-key-stdin`
- `--timeout <ms>`
- `--retry <count>`
- `--retry-max-delay <ms>`
- `--verbose`
- `--no-color`

Completion scripts use dynamic endpoint suggestions via `microcms completion endpoints` (internal helper).
`--retry` is applied to retry-safe requests (GET) by default.

## JSON contract (v0)

Success:

```json
{
  "ok": true,
  "data": {},
  "meta": {
    "requestId": null,
    "version": "0.x"
  }
}
```

Error:

```json
{
  "ok": false,
  "error": {
    "code": "AUTH_FAILED",
    "message": "...",
    "retryable": false
  },
  "meta": {
    "requestId": null,
    "version": "0.x"
  }
}
```

`error.details` is included when `--verbose` is enabled.
For payload validation failures (`validate`, `content import`/`content bulk` with payload checks),
`error.details` is always included to make CI diagnostics easier.
For microCMS API failures in JSON mode, `error.details` includes the API response body when available.

## Exit codes

- `0`: success
- `2`: invalid input
- `3`: auth error
- `4`: permission error
- `5`: network/timeout
- `6`: conflict
- `1`: unknown error

## Development

```bash
npm install
npm run skill:check
npm run lint
npm run format:check
npm run typecheck
npm run test
npm run build
```

## Notes

- `api list/info/create` and `media list/upload` use microCMS Management API.
- Default management API base URL is `https://<serviceDomain>.microcms-management.io`.
- You can override with `MICROCMS_MANAGEMENT_API_BASE_URL`.
- Content API base URL is `https://<serviceDomain>.microcms.io`.
- You can override content API base URL with `MICROCMS_CONTENT_API_BASE_URL` (primarily for tests).
- For contract tests without network, use `MICROCMS_CONTENT_MOCK_FILE` to run content CRUD against a local JSON fixture store.
- `MICROCMS_*_BASE_URL` overrides only allow localhost or microcms domains.
- Documentation commands use bundled `microcms-document-mcp-server` by default (no extra user setup required).
- `docs`, `search`, and `spec` do not require `MICROCMS_API_KEY` / `MICROCMS_SERVICE_DOMAIN`.
- Treat `docs`, `search`, `task`, and `spec` as the only discovery surface you need from the CLI. They intentionally hide the underlying bundled docs runtime.
- `search` is for command/spec references and docs metadata (titles/filenames). Use `docs get` to read official documentation markdown content.
- You can override the MCP executable path with `MICROCMS_DOC_MCP_COMMAND` when needed.

## Disclaimer

- This is an unofficial community project and is not affiliated with microCMS.
- The software is provided "as is" under the MIT License, without warranty.
- Validate behavior in your environment and take backups before production use.
- You are responsible for API key management and all operations executed with this CLI.

## OSS Docs

- [Contributing](./CONTRIBUTING.md)
- [Security](./SECURITY.md)
- [Changelog](./CHANGELOG.md)
