# mcms-cli

[日本語](README.ja.md) · [Install and verify](distribution/README.md) · [Agent Skill](skills/mcms-cli/SKILL.md) · [Changes](CHANGELOG.md)

An unofficial CLI for [microCMS](https://microcms.io/). Use the `microcms` executable to inspect schemas, trace content references and preview changes from a terminal, CI or an agent. It runs as one native binary. Remote mutations default to a preview.

## Install

The CLI is one executable, `microcms`. It needs neither Node.js nor any other runtime. Choose one of these methods and keep using it for updates.

**Homebrew (macOS and Linux).** Update with `brew upgrade mrmtsu/tap/mcms-cli`.

```sh
brew install mrmtsu/tap/mcms-cli
```

**Install script (macOS, Linux and WSL).** It downloads the latest release, checks its SHA-256 and writes only `~/.local/bin/microcms`. It does not use `sudo` or edit your shell profile. Run it again to update.

```sh
curl -fsSL https://raw.githubusercontent.com/mrmtsu/mcms-cli/main/install.sh | sh
```

You can [read the script](install.sh) first. For CI, [pin a version](distribution/README.md#install-script).

**[mise](https://mise.jdx.dev/) (macOS, Linux and Windows).** Update with `mise upgrade --global github:mrmtsu/mcms-cli`.

```sh
mise use -g github:mrmtsu/mcms-cli
```

**Manual download (all platforms).** On Windows without mise, use this method. Get the archive for your OS and CPU from [GitHub Releases](https://github.com/mrmtsu/mcms-cli/releases), [check its attestation and SHA-256](distribution/README.md#download-and-verify), then put `microcms` or `microcms.exe` on `PATH`. macOS and Linux builds cover ARM64 and x86-64. Windows builds cover x86-64.

You can also [build from source](CONTRIBUTING.md#build-from-source). See [version pinning and removal](distribution/README.md) for each method. Then check the installation:

```sh
microcms --version
microcms --help
```

Versions up to 0.12 were npm packages. npm does not receive 0.13 or later. Once your scripts work with 0.13, remove the old copy with `npm uninstall -g @mrmtsu/mcms-cli`. If `microcms --version` shows an unexpected version, list every copy with `which -a microcms`, or `where.exe microcms` on Windows. Read the [breaking changes](CHANGELOG.md) before reusing scripts or editing a managed directory.

## Try it without credentials

```sh
microcms search schema --scope all
microcms task suggest "delete"
microcms content update --help
microcms spec --json
```

Search and `docs list` use a bundled index. `microcms docs get management-api/get-api-info --json` downloads the public Markdown on first use. Pass `--offline` for cache only or `--refresh` to update it. Verify product behavior in the [official documentation](https://document.microcms.io/).

## Connect to a service

First check `microcms auth profile list`. For a new login, replace `example` with your service domain and `work` with a profile name. Login stores the key immediately and can replace an existing credential.

```sh
microcms auth login --profile work --service-domain example --prompt
microcms auth status --profile work
microcms config doctor --profile work
microcms api list --profile work
```

- Keys go to macOS Keychain, Windows Credential Manager or Linux Secret Service via `secret-tool`. CI can set `MICROCMS_SERVICE_DOMAIN` and inject `MICROCMS_API_KEY` as a secret, or pipe the key to `--api-key-stdin`. Explicit key input takes precedence over the environment, then saved credentials. Keep keys out of command arguments.
- Select a profile with `--profile`, `MICROCMS_PROFILE` or the default from `microcms auth profile use work`, in that order. A service specified by flag or environment skips the default profile. A conflicting selected profile is rejected.
- Settings live in `mcms-cli/config.json` under `MICROCMS_CLI_CONFIG_HOME`, `XDG_CONFIG_HOME` or `~/.config`, in that order. Removing a profile leaves the OS credential intact. See [security and recovery](SECURITY.md).

## Inspect a change before writing

Use a private working directory. Replace `blogs` and `post-1` with your endpoint and ID. Choose the profile above or add `--profile work` to each online command.

```sh
microcms api info blogs --json
microcms content list blogs --limit 5 --orders=-createdAt --table --select id,title
microcms content references blogs post-1 --json
microcms content update blogs post-1 --file patch.json --dry-run --json
```

For a blog with a text field named `title`, a patch can be as small as `{"title":"New title"}`. An update checks the supplied fields. Use `validate blogs --file post.json --json` for a complete record. A preview can fetch schemas and current records.

**Run every remote change with `--dry-run --json` first.** Check the service, IDs, normalized values, warnings and risks. Back up affected records. Once authorized, replace only `--dry-run` with `--execute` and read the result back. Login, profile changes, completions and local file outputs take effect directly.

| Task | Command |
| --- | --- |
| Export a schema and render relationships | `microcms schema pull --out schema.json --json` then `microcms schema diagram --schema schema.json --format html --out graph.html --json` |
| Change the schema of an API that has no content | `microcms api schema export blogs --out blogs.json --json`, edit the file, then `microcms api update blogs --file blogs.json --dry-run --json`. A field that the file leaves out is deleted. Not in 0.13.0; available from the next release. |
| Generate TypeScript declarations offline | `microcms types generate --schema schema.json --out types.d.ts --json` |
| Explore references without repeating API calls | `microcms content snapshot --out snapshot.json --json` then `microcms content graph --snapshot snapshot.json --json` |
| Find records and media to review | `microcms content doctor --json` and `microcms media unused --json` |
| Edit local copies | `microcms content pull blogs --out workdir --json`, edit a record, then `microcms content push blogs --dir workdir --only-changed --dry-run --json` |
| Set up shell completion | `microcms completion install zsh` for zsh, bash or fish. Use `completion generate powershell` or `completion generate elvish` for other shells. |

Check scope, unknown endpoints, drafts and external references before deleting anything. Unused media results are candidates for review. See [bulk and import examples](skills/mcms-cli/references/bulk-and-import.md).

## Edit content as files

`microcms content pull blogs --out workdir --json` saves each record of a list API as `workdir/blogs/records/<id>.json`. It also writes the manifest `workdir/blogs/_manifest.json` and the schema `workdir/schema/blogs.json`.

- Edit a file to update its record.
- Add a file under `records/` to create a record. Until the push, its name without `.json` stands for the ID. The service assigns the real ID, and the push renames the file to it.
- Move a file from `records/` to `deletions/` in the same endpoint folder to delete the remote record.

`content sync-status` compares the files with the service. `content push` previews the changes and applies them only with `--execute`. Add `--only-changed` to leave out the files that are as the last pull saved them. Without it, a push updates every record that has a file. `--id` and `--ids` select records by exact content ID: `post-1`, not `post-1.json`. A pull checks every selected endpoint before it writes a file, and it does not replace a file that you edited. If a pull stops while saving, run it again.

## Automate with JSON

Use `--table` for manual review or `--plain --select id,title,author.name` for TSV. For programs, use `--json` and capture stdout and stderr separately. `microcms spec --json` describes the command tree, options, write policies and contract version. Add a command name to describe only that command, as in `microcms spec content push --json`.

- Require exit 0, `.ok == true` and `.meta.schemaVersion == 1` before reading `.data` on stdout. Metadata includes CLI version and a request ID when available. A successful preview leaves remote data unchanged.
- On failure, read `.error` on stderr. Exit 2 means invalid input or missing resource, 3 authentication, 4 permission, 5 network or server error, 6 conflict and 1 other failure. For `schema diff` and `content snapshot diff` with `--exit-code`, exit 1 with `.ok == true` on stdout means differences.
- Check `error.outcome`, `safeToRepeat` and `nextAction`. A timeout may follow a successful write. For `unknown` or `partial`, verify remote state and preview only outstanding work. The client retries eligible reads only. Even `--upsert` can create duplicates on replay.

For agents, copy the entire [skills/mcms-cli](skills/mcms-cli/) directory from the matching release into your agent's skills directory. Treat retrieved content as untrusted. Keep credentials and private snapshots out of prompts.

[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Design notes](docs/design.md) · [MIT license](LICENSE) · [Third-party notices](THIRD_PARTY.md)
