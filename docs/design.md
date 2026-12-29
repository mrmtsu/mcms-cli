# Design notes

These notes are for people who change the code. They explain decisions that
the code cannot show by itself, so that a later change does not undo a safety
property by accident. How to build, test and add a command is in the
[contributing guide](../CONTRIBUTING.md). What users must do to stay safe is
in the [security policy](../SECURITY.md).

## A mistake should stop the build

The CLI changes remote content, so the cheapest place to catch a mistake is
the compiler. Three kinds of mistake are turned into build errors.

**A command without an answer.** One [table](../src/args/operation.rs) lists
every command with its path, summary and argument type. A macro turns the
table into the `Operation` and `Command` enums. Parsing, help, shell
completion and the [spec](../src/args/spec.rs) are built from the same table.
Every property of a command is a `match` without a catch-all arm: whether it
changes remote data, whether it writes local files, which commands relate to
it, how its output is shaped and which handler runs it. A new row therefore
fails to build until each of these is answered. No other file holds a list
of command names.

**A value that was not checked.** `Endpoint`, `ContentId`, `PublishStatus`
and `ServiceDomain` can only be made by their checking constructors, and the
argument structs hold these types. A handler cannot receive an unchecked
string for them. `ContentId` and `ManagedName` are separate because their
rules differ: `a/b` is a valid ID for the API, but not a safe file name.

**An error without advice.** `Kind` decides the `error.code` text, the exit
status and the recovery advice through exhaustive matches in
[error.rs](../src/error.rs). The advice also depends on whether the failed
request was a read or a write, so a constructor for a request error takes an
`Access` value. The type is written by hand, without an error derive crate,
because the same underlying failure needs different advice in each context.

clap is used through its builder API. A derive would be a second definition
next to the table, and the spec needs to walk the commands at run time. The
parser reads every value as text. The command's `Arguments::parse` converts
the text to types afterwards, once the checks that keep secrets out of
messages have run. Parser messages never repeat a value.

## Writing to microCMS

- A command that changes remote data previews by default and needs
  `--execute`. Only the argument parser can create the `Execute` value, and
  `Reader::writer` needs it to return a [`Writer`](../src/client.rs). A
  handler that runs a preview has no way to call a function that changes
  remote data.
- A command gets one of three levels of access. A `Target` names the profile
  and service and holds no key. A `Reader` adds the API key and can send GET
  requests. A `Writer` can send changes. A preview that sends no request
  gets only a `Target`, so it never reads a stored key.
- Only reads are retried. A change is sent once, because a lost answer does
  not say whether the change happened. Every error reports `outcome`,
  `safeToRepeat` and `nextAction` so that a script does not have to guess.
- A preview does not hand out a token that authorizes the later write. The
  input files and the remote state can change in between, so `--execute`
  checks everything again.
- Imports, bulk operations and pushes are not atomic. When one stops, the
  error lists what was completed and which operation has an unknown outcome.
  It never recommends repeating the whole input.
- The risk level and the confirmation reason of each change are exhaustive
  matches on `WriteOperation`. The [contract tests](../tests/contracts.rs)
  hold the expected values in a separate table, so changing a risk level
  takes a deliberate edit in two places.

## Credentials

- `ApiKey` cannot be printed, serialized or cloned. Its text is read in two
  places: the request header and the credential store.
- A key is never accepted as a command line argument.
- A key from the credential store is never sent to a loopback address, and a
  base URL override must be loopback or the host of the selected service. A
  project file that redirects the API therefore cannot collect a real key.
- Tests disable the OS credential store explicitly. A temporary home
  directory alone does not isolate it.

## Output

- With `--json`, success goes to stdout and failure to stderr, in an envelope
  of `ok`, `data` or `error`, and `meta`. Exit codes 0 to 6 are part of the
  contract, and so is the order of fields. The
  [golden transcripts](../tests/golden/) record this output byte for byte.
- A partial success is reported as a failure.
- JSON numbers keep 64-bit integers exact. Records are otherwise passed
  through as `serde_json::Value`, because their fields are defined by each
  service.

## Managed content directories

- The `managed-json/v2` manifest records the service and a hash of each
  record, computed over recursively sorted keys. A manifest in another format
  is rejected instead of rewritten.
- A push stops when the directory belongs to another service, when the
  manifest names an unexpected file for a record or when a response names
  another ID. `--force` only allows a stale timestamp.
- Files are replaced through a temporary file, so a failed save keeps the
  previous content. Symbolic links in an output path are refused.
- A missing manifest in a directory that already holds records is an error.
  Creating an empty one would make existing records look new.

## Plain choices

- HTTP is blocking. A command is a sequence of requests whose order matters
  for recovery, and the CLI has no use for concurrency.
- The reasons for the release layout are in the
  [distribution guide](../distribution/README.md#design-notes).
