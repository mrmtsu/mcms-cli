English | [日本語](./README.ja.md)

# mcms-cli

[![npm](https://img.shields.io/npm/v/@mrmtsu/mcms-cli)](https://www.npmjs.com/package/@mrmtsu/mcms-cli)
[![CI](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/npm/l/@mrmtsu/mcms-cli)](./LICENSE)

> Unofficial project. This CLI is not affiliated with, endorsed by, or maintained by microCMS.

mcms-cli lets you inspect microCMS content, trace references, and preview the effects of edits. Run `microcms` in your terminal or use `--json` for agents and CI.

**The Rust candidate `0.13.0-rc.1` is unpublished.** The standalone executable runs without Node.js. The npm badge and registry still refer to the previous release.

- The [migration guide](./migration/guide.md) covers archive verification, existing profiles, completion and rollback.
- The [npm and npx route](./migration/npm.md) uses Node.js for installation and startup. Keep optional dependencies enabled to receive the platform executable.

## Try it first (read-only)

1. Build this branch

Use Rust 1.88 or later and Cargo. From the repository root in bash or zsh, prepend the local build to PATH for this shell only.

```bash
cargo build --release --locked --bin microcms
export PATH="$PWD/target/release:$PATH"
microcms --version
microcms spec --json
```

`spec` works offline without credentials. Check that `ok` is `true` and `data.version` is `0.13.0-rc.1`.

2. Check your profile

Existing profiles work without conversion. Run `microcms auth status --json` first and check `data.profile`, `data.serviceDomain` and `data.apiKeyAvailable`. Only for a new profile, replace `example` below with your service domain. See the [microCMS API key documentation](https://document.microcms.io/content-api/x-microcms-api-key) for read permissions.

```bash
microcms auth profile add my-service --service-domain example --json
microcms auth login --profile my-service --prompt --json
microcms auth status --profile my-service --json
```

`auth login` can replace a key in the OS credential store. If `data.apiKeyStored` is `false`, pipe the key to each command with `--api-key-stdin` or supply `MICROCMS_API_KEY` through your secret manager. In the following commands use the profile you just checked in place of `my-service`.

3. Run the read-only checks

```bash
microcms content doctor --profile my-service --json > doctor.json        # health checks
microcms media unused --profile my-service --json > media-unused.json   # unreferenced media candidates
```

These commands only read the service. Require a zero exit code and `.ok == true` for each. On failure, read the error from stderr and stop.

- For `content doctor`, inspect `data.summary` and each endpoint's `checked` and `totalCount`.
- For `media unused`, inspect `data.scope.complete`, `data.warnings` and `data.summary.unknown`. Keep unknowns separate. Only published contents are scanned. Drafts or external links may still use a candidate, so review it before deciding whether to delete it.

4. Hand the JSON to an AI and ask for an operations screen

The JSON contains information about your contents and media. Before sharing it with an AI or your team, check that the scope is safe to share. Then start your AI in the directory holding the two files and ask, for example:

```text
Read doctor.json and media-unused.json in the current directory, and build
a screen for reviewing the findings and the unreferenced media candidates
as a single HTML file.
- If either file is empty or ok is false, do not build anything; report that instead.
- Read and show the warnings. Show unknown entries separately as "could not be checked", never as zero.
- Selections in the screen are for review only. Do not delete or change anything.
```

## What it can do

- **Health checks**: read-only detection of empty required fields, broken references, unreferenced contents, and more (`content doctor`) → [Safe content operations](https://microcms-blume-lab.vercel.app/en/content-operations)
- **Trace references**: reverse-lookup the impact before deleting, or get the whole service's reference graph (`content references` / `content graph` / `schema diagram`) → [Command reference](https://microcms-blume-lab.vercel.app/en/command-reference)
- **Simulate before changing**: see how many contents a tag merge would affect, without writing (`content merge-plan`); writes start with validation and `--dry-run` → [Safe content operations](https://microcms-blume-lab.vercel.app/en/content-operations)
- **Compare over time**: save a point-in-time state and diff it later (`content snapshot` / `content snapshot diff`) → [Command reference](https://microcms-blume-lab.vercel.app/en/command-reference)
- **Find unreferenced media**: list candidates not referenced by published contents (`media unused`; for review only — do not use it directly as a deletion decision) → [Command reference](https://microcms-blume-lab.vercel.app/en/command-reference)
- **Manage schemas and types**: save, diff, and diagram schemas; generate TypeScript types and JSON Schema (`schema` / `types`) → [Managing schemas and types](https://microcms-blume-lab.vercel.app/en/schema-and-types)
- **Look up docs and specs**: searchable without an API key (`docs` / `search` / `spec` / `task`) → [Using mcms-cli from AI and CI](https://microcms-blume-lab.vercel.app/en/ai-and-ci)

## Commands

| Group | What it covers |
|---|---|
| `content` | Read, create, update, delete, export/import, bulk, managed-json (pull/verify/push), doctor, references, merge-plan, graph, snapshot |
| `media` | List, upload, delete, unreferenced candidates (unused) |
| `api` / `member` | List, inspect, and create APIs; get members (Management API) |
| `schema` / `types` | Save, diff, and diagram schemas; generate TypeScript types |
| `validate` | Payload precheck |
| `auth` / `config` / `completion` | Auth profiles, config diagnostics, shell completion |
| `docs` / `search` / `spec` / `task` | Official documentation and CLI spec lookup, task runbooks (no API key required) |

Run `microcms <command> --help` for every option. The machine-readable spec is `microcms spec --json`.

## Documentation cache

`microcms docs list --source local --json` and `microcms search schema --source local --json` use an embedded index. The first default `docs get` downloads a pinned documentation archive from the npm registry and checks SHA-512 before caching it. To read article bodies offline on a fresh machine, [prepare the cache](./migration/guide.md#documentation-cache) first.

## Agent Skill / CI

Copy [skills/mcms-cli](./skills/mcms-cli), including its references, into the agent's skill directory. The npm package includes the Skill. The standalone CLI runs independently of it.

With `--json`, successes emit `ok`, `data` and `meta` on stdout. Failures emit `ok`, `error` and `meta` on stderr. Exit codes are `0` success, `1` other error, `2` invalid input, `3` authentication, `4` permission, `5` network or timeout, and `6` conflict. A diff with `--exit-code` returns `1` with `ok: true` when it finds changes.

Check the exit code even when `ok` is `true`. Some argument errors can produce no JSON, and bulk operations can report individual failures in `data.results`.

Preview writes with `--dry-run`. For managed JSON, run [`content push` without `--execute`](./migration/guide.md#writes-and-rollback) to preview the plan. Check the destination and payload. If `error.outcome` is `unknown` or `partial`, or `error.safeToRepeat` is `false`, stop. Follow `error.nextAction` and verify the actual state before attempting another write.

## Auth pitfalls

- API keys only (no OAuth). `auth profile add` saves only the service domain; store the API key separately with `auth login` in the OS keychain.
- On systems without a keychain, `auth login` may be unable to store the key. Check `apiKeyAvailable` in `auth status`; if it is `false`, pass the key via the `MICROCMS_API_KEY` environment variable (see "Try it first").
- For CI and other non-interactive runs, `MICROCMS_SERVICE_DOMAIN` and `MICROCMS_API_KEY` environment variables are recommended. `--api-key` is discouraged because it can leak via shell history or the process list.
- Check the active destination and credential source with `microcms auth status --json` and `microcms config doctor --json`. Details: [Installation and authentication](https://microcms-blume-lab.vercel.app/en/installation).

## Documentation

- [Overview](https://microcms-blume-lab.vercel.app/en) / [Installation and authentication](https://microcms-blume-lab.vercel.app/en/installation) / [Safe content operations](https://microcms-blume-lab.vercel.app/en/content-operations)
- [Managing schemas and types](https://microcms-blume-lab.vercel.app/en/schema-and-types) / [Using mcms-cli from AI and CI](https://microcms-blume-lab.vercel.app/en/ai-and-ci)
- [Command reference](https://microcms-blume-lab.vercel.app/en/command-reference) / [FAQ and troubleshooting](https://microcms-blume-lab.vercel.app/en/faq)

## FAQ and disclaimer

- Naming: `mcms-cli` is the repository name and local identifier, `@mrmtsu/mcms-cli` is the npm package, and the command you run is `microcms`.
- If type generation is your main goal, also compare [wato787/microcms-cli](https://github.com/wato787/microcms-cli), which excels at complex relations and repeaters.
- This software is provided "as is" under the MIT License, without warranty of any kind. Verify it in your own environment and take backups before production use. You are responsible for your API keys and for operations run with this CLI.

## Development

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked --bin generate-skill -- --check
cargo build --release --locked --bin microcms
```

- [Contributing](./CONTRIBUTING.md) / [Security](./SECURITY.md) / [Changelog](./CHANGELOG.md) / [License](./LICENSE)
