# Setup and authentication

Use the binary and skill from the same [GitHub release](https://github.com/mrmtsu/mcms-cli/releases).
Check `microcms --version` and `microcms spec --json` before using a new installation.
Look up an existing profile before considering local changes.

```sh
microcms auth profile list --json
microcms auth status --profile work --json
microcms config doctor --profile work --json
```

Verify exit status, `.ok == true`, the service and key source. A service that
conflicts with an explicitly selected profile is rejected. An explicit service
bypasses the configured default profile. Unknown profiles cannot borrow service keys.

Only for an authorized local login, the user can run
`microcms auth login --profile work --service-domain example --prompt --json`.
The OS store uses service `mcms-cli` with account `profile:work` or `service:example`.
Linux needs Secret Service and `secret-tool` for storage. In CI supply
`MICROCMS_SERVICE_DOMAIN` and `MICROCMS_API_KEY` via protected environment
variables or pipe the key to `--api-key-stdin`. Do not put keys into argv,
logs, source files or chat. Profile removal leaves the OS credential intact.
