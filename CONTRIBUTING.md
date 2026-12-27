# Contributing to mcms-cli

## Native development

Install Rust 1.88 or newer, Cargo, rustfmt, Clippy and the platform linker. Use a
patched stable compiler for releases. No npm install is needed for development.

```sh
rustup component add rustfmt clippy
cargo fetch --locked
sh scripts/check.sh
```

On Windows run the script in Git Bash, or run its five Cargo commands directly.
Tests bind ephemeral loopback ports. On Linux and macOS, `sh scripts/no-node.sh`
runs the checks offline with only compiler and shell tools on PATH. To opt into
the pre-push hook, run `git config --local core.hooksPath .githooks` once in a
clone where it will not displace existing hooks.

## Change a command

Start a focused branch from main. Keep the JSON types, exit codes and output
channels stable. Use the command registry in [assets/commands.json](assets/commands.json)
for arguments, help and spec. Update the corresponding Rust handler and
the operation policy in [assets/policies.json](assets/policies.json) where applicable.
Review the workflow definitions in [assets/tasks.json](assets/tasks.json) and
the [Skill template](assets/skill.md), then run the generator.

```sh
cargo run --locked --bin generate-skill
cargo run --locked --bin generate-skill -- --check
```

Add unit tests for logic and process tests for the user-visible contract. Use
synthetic values, isolated configuration, fake keychains and loopback HTTP.
Review the preview first for every write. A successful preview must send
zero mutation requests. Exercise denial, partial success and lost responses.
Avoid retrying uncertain writes. Never include real user data or keys in logs,
fixtures, reports or screenshots.

The optional [migration comparison](migration/results.md) is the only test
job that installs the old TypeScript project. Keep that checkout disposable.
Review any proposed change to [recorded cases](tests/fixtures/contract.json)
against the original behavior and [test map](migration/test-map.md). Record
intentional differences in [compatibility.md](migration/compatibility.md).
Do not regenerate expectations from the implementation being tested.

Before submitting, run the checks and update the English and Japanese
changelogs for user-facing changes. Describe the motivation, before and after
examples, security impact, exit codes and verification. Include desktop and
mobile comparisons for a changed diagram view.

## Packaging

Use Python 3.12+ and the rust-docs component for packaging. Run
`python3 scripts/archive.py --rebuild` from a clean commit after the native
checks and review both digests. Follow the [security procedures](SECURITY.md)
and [npm guide](migration/npm.md). A real release requires separate approval.
