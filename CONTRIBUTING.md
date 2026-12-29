# Contributing to mcms-cli

The Rust package is `mcms-cli`. Its executable is `microcms`. You can build it,
run the tests and change commands with the Rust toolchain alone, without a
microCMS account. The [design notes](docs/design.md) explain why the code is
arranged the way it is. Report vulnerabilities through the [private reporting channel](SECURITY.md#report-a-vulnerability).

## Build from source

Install Git, Rust 1.88 or later, Cargo and a native C compiler and linker.
Use the MSVC toolchain on Windows. From the repository root, build the CLI and
inspect its command list offline.

```sh
cargo fetch --locked
cargo build --release --locked --bin microcms
cargo run --release --locked --bin microcms -- spec --json
```

With Cargo's default output directory, the executable is `target/release/microcms`
or `target/release/microcms.exe`. The `spec` command skips credential lookup.
Check for exit status 0, `.ok == true` and `.data.jsonContractVersion == 1`.
For distributable builds use the [native packaging instructions](distribution/README.md#maintainer-checks).

## Run the checks

Install the formatter and linter with `rustup component add rustfmt clippy`.
Run `sh scripts/check.sh` from the repository root, using Git Bash on Windows.
You can also run the same checks individually.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo run --locked --quiet --bin generate-skill -- --check
cargo build --release --locked --bin microcms
```

Use `sh scripts/check.sh --skip-build` to skip the final release build while
iterating. On macOS and Linux, `sh scripts/no-node.sh` runs the checks with
Cargo offline and a restricted tool path after `cargo fetch --locked`.
The optional [pre-push hook](.githooks/pre-push) runs the full check script.
Enable it with `git config --local core.hooksPath .githooks` only if this
clone has no other hooks you need.

## Add or change a command

1. To add a command, add a row to the [table of commands](src/args/operation.rs)
   and write its arguments as a struct that implements `Arguments`, next to
   the handler. `define` lists the clap arguments and `parse` reads them into
   typed fields. Help, shell completion and the [machine-readable spec](src/args/spec.rs)
   are built from the table. The build then fails at each `match` that needs
   an answer for the new command, including [dispatch](src/lib.rs). To change
   a command, edit its struct and its handler. Its row changes only with its
   path or summary.
2. If the command changes remote data, add a variant to `WriteOperation` in
   the same file. Return it from `Operation::write`, name the command in
   `WriteOperation::command` and fill in `risk` and `confirmation`. Repeat
   those two values in [write-policies.json](tests/fixtures/contracts/write-policies.json),
   which a test compares with the code. The command then gets `--dry-run` and
   `--execute`: it previews by default and sends the change only with
   `--execute`. Say in `writes_local_files` whether a command changes files on
   the computer.
3. Test the exit status and both output streams. With `--json`, successes write
   `ok`, `data` and `meta` to stdout. Failures write `ok`, `error` and `meta` to
   stderr. A diff with `--exit-code` can report changes with status 1 and
   `ok: true`. Keep [error recovery](src/error.rs) consistent with the operation.
4. Review the [task guides](assets/tasks.json) and the Agent Skill, the
   instructions that ship with each release for AI agents that use the CLI.
   The Skill is generated from a [template](assets/skill.md) and has
   [reference files](skills/mcms-cli/references/). Regenerate
   [SKILL.md](skills/mcms-cli/SKILL.md) and review the diff.

```sh
cargo run --locked --bin generate-skill
cargo run --locked --bin generate-skill -- --check
```

## Test without a real service or keychain

Place unit tests next to the code. For process tests, create a fresh
`tempfile::tempdir()` and use [`common::isolated`](tests/common/mod.rs) with
`env!("CARGO_BIN_EXE_microcms")` and the temporary directory. This clears
inherited variables, redirects the working directory, home and configuration,
overrides the OS credential helper and points both APIs at loopback. A temporary
home alone still allows access to system credentials.

- Use [auth tests](tests/auth.rs) for fake credential storage and redaction.
  Use only synthetic keys, domains and records.
- Follow the [HTTP tests](tests/http.rs) for local servers on ephemeral ports.
  Verify that previews send zero mutations. Cover rejected writes, partial
  success and a dropped response after the server receives the request.
- Use [discovery tests](tests/discovery.rs) for help, spec and cached documents.
  Use `docs get --offline` with a fixture cache to avoid external requests.
- The [golden tests](tests/golden.rs) compare help, the spec, completion scripts,
  errors and previews with [recorded transcripts](tests/golden/). When a change
  is meant to alter that output, run `UPDATE_GOLDEN=1 cargo test --locked --test golden`
  and review the transcript diff like code.
- The [contract tests](tests/contracts.rs) compare the recovery advice of
  errors and the risk level of each remote change with the tables in
  [tests/fixtures/contracts](tests/fixtures/contracts/). Edit a table only when
  the behavior it describes is meant to change.

To refresh the bundled title index, save the [official table of contents](https://document.microcms.io/llms.txt)
to a temporary file. Run `cargo run --locked --example docs-index -- PATH_TO_FILE`
and inspect the [index diff](assets/documents.json) for removed pages, changed
IDs and new categories. Keep article bodies out of the repository.

## Submit a pull request

Run the checks above. For dependency changes, follow the
[dependency review steps](SECURITY.md#review-dependency-changes).
Update the English and Japanese READMEs and changelogs for user-facing changes.
Use the [PR template](.github/PULL_REQUEST_TEMPLATE.md) to describe the change,
its trade-offs, what you tested and any remaining risks. For visual changes,
attach before and after screenshots at matching sizes and states. Include
desktop and mobile when both are affected. Keep screenshots out of Git.

[Native CI](.github/workflows/ci.yml) tests on macOS and Linux for both ARM64
and x86-64, plus Windows x86-64. It builds and runs each packaged executable,
checks the combined release files and Homebrew formula syntax, and audits
dependencies. [Dependency review](.github/workflows/dependency-review.yml)
also runs on pull requests. Release rehearsal and publication are separate
manual operations described in the [distribution guide](distribution/README.md).
