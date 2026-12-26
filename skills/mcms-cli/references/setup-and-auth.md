# Setup and authentication

Use the verified `microcms` executable for the host OS and CPU. The direct
executable runs independently of Node.js. The optional npm launcher requires
Node and the matching platform package. If it is missing, reinstall with
`--include=optional` or select the direct executable. Confirm the selected
version with `microcms --version` and `microcms spec --json`.

## Check an existing profile first

```bash
microcms auth profile list --json
microcms auth status --profile work --json
microcms config doctor --profile work --json
```

Use the chosen profile name in place of `work`. Check each exit status and
`.ok == true`. Confirm `data.serviceDomain`, `data.apiKeyAvailable` and
`data.apiKeySourceDetail` in the status result. An explicit service domain or
`MICROCMS_SERVICE_DOMAIN` can override the domain saved for the profile.
An environment key overrides the stored key.

## New credentials

For CI, inject `MICROCMS_SERVICE_DOMAIN` and `MICROCMS_API_KEY` through the
runner's secret manager. For interactive setup, replace `example` with the
desired domain and run the following only when local profile changes are intended.

```bash
microcms auth profile add work --service-domain example --json
microcms auth login --profile work --prompt --json
microcms auth status --profile work --json
```

The configuration contains domain and profile names. Credentials belong to
service `mcms-cli` and account `profile:work` or `service:example`. macOS uses
`security`, Linux uses `secret-tool` with an unlocked Secret Service, and
Windows uses Credential Manager. If `apiKeyStored` is false, use
`--api-key-stdin` with a secret provider. Never put an API key into command
arguments, logs, source files or chat.

For exit code 3, verify the selected credentials and domain. For exit code 4,
review endpoint permissions with the service owner.
