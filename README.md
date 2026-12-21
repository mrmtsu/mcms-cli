English | [日本語](./README.ja.md)

# mcms-cli

[![npm](https://img.shields.io/npm/v/@mrmtsu/mcms-cli)](https://www.npmjs.com/package/@mrmtsu/mcms-cli)
[![CI](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/npm/l/@mrmtsu/mcms-cli)](./LICENSE)

> Unofficial project. This CLI is not affiliated with, endorsed by, or maintained by microCMS.

mcms-cli returns the state of your microCMS content operations as JSON. The screen is up to you or your AI to build — a foundation for "headless content operations".

- **Analysis the official MCP does not offer**: reference reverse-lookup and graphs, merge simulation, snapshot comparison, unreferenced-media detection
- **JSON out**: stable `--json` output and exit codes that AI agents and CI can judge mechanically
- **Start read-only**: the first step is two checks that write nothing
- **Safe writes**: payload validation and `--dry-run` before anything is applied

## Try it first (read-only)

You need Node.js 22.24.0 or newer 22.x, 24.24.0 or newer 24.x, or 26.15.1 or newer 26.x, and a shell such as bash or zsh.

Update Node.js itself to receive its security fixes; updating this CLI does not update the runtime.

1. Install (one of the two)

```bash
npm i -g @mrmtsu/mcms-cli
# or with mise: mise use -g npm:@mrmtsu/mcms-cli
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
microcms content doctor --profile my-service --json > doctor.json        # health checks
microcms media unused --profile my-service --json > media-unused.json   # unreferenced media candidates
```

Neither command writes to your service. Afterwards, confirm both files are non-empty and contain `"ok": true` near the top (on failure the error is printed to stderr and the file stays empty; do not hand an empty file to an AI). Read the two results differently: for `content doctor`, `summary` (errors / warnings / infos) and each endpoint's `checked` / `totalCount`; for `media unused`, `scope` (what was scanned, and `complete`), `warnings`, and `summary.unknown` (how much could not be checked). Anything that could not be checked is reported as unknown, not zero. Note that `media unused` scans published contents only, so media referenced only by drafts or from outside microCMS still appear as candidates; the warning saying so is expected and always present.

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

## Agent Skill / CI

An Agent Skill generated from repository sources is bundled for AI agents (and shipped with the npm package).

```bash
npx skills add mrmtsu/mcms-cli --skill mcms-cli
```

In CI, judge by `.ok` in the `--json` output plus the exit code. Success returns `{"ok": true, "data": {...}, "meta": {...}}`; failure returns `{"ok": false, "error": {"code": ..., "message": ..., "retryable": ...}, "meta": {...}}`. Exit codes: `0` success / `1` unknown error / `2` invalid input / `3` auth error / `4` permission error / `5` network or timeout / `6` conflict. See [Using mcms-cli from AI and CI](https://microcms-blume-lab.vercel.app/en/ai-and-ci) for details.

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
npm install
npm run check:ci   # skill:check, lint, format, typecheck, test, build
```

- [Contributing](./CONTRIBUTING.md) / [Security](./SECURITY.md) / [Changelog](./CHANGELOG.md) / [License](./LICENSE)
