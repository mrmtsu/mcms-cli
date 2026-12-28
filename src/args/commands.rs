//! The command tree drives parsing, help, shell completion and `microcms spec`.
use clap::{Arg, ArgAction, Command, ValueHint, builder::NonEmptyStringValueParser, value_parser};
use clap_complete::Shell;

fn command(name: &'static str, summary: &'static str) -> Command {
    Command::new(name).about(summary)
}

fn group(name: &'static str, summary: &'static str) -> Command {
    command(name, summary)
        .subcommand_required(true)
        .arg_required_else_help(true)
}

/// All remote mutations share the same explicit opt-in.
fn write(name: &'static str, summary: &'static str) -> Command {
    command(name, summary).args([
        flag("dry-run", "Preview without writing to microCMS (default)").conflicts_with("execute"),
        flag(
            "execute",
            "Apply the change to microCMS after reviewing the preview",
        ),
    ])
}

fn flag(id: &'static str, help: &'static str) -> Arg {
    Arg::new(id).long(id).action(ArgAction::SetTrue).help(help)
}

fn required(id: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .value_parser(NonEmptyStringValueParser::new())
        .required(true)
        .help(help)
}

fn option(id: &'static str, value: &'static str, help: &'static str) -> Arg {
    required(id, help)
        .long(id)
        .value_name(value)
        .required(false)
}

fn number(id: &'static str, min: u64, max: u64, help: &'static str) -> Arg {
    option(id, "N", help).value_parser(value_parser!(u64).range(min..=max))
}

fn file(id: &'static str, help: &'static str) -> Arg {
    option(id, "FILE", help).value_hint(ValueHint::FilePath)
}

fn input() -> Arg {
    file("file", "Read the JSON input from this file").required(true)
}

fn output() -> Arg {
    file("out", "Write the result to this file")
}

fn directory(id: &'static str) -> Arg {
    option(id, "DIR", "Managed content directory")
        .value_hint(ValueHint::DirPath)
        .required(true)
}

fn endpoint() -> Arg {
    required("endpoint", "API endpoint")
}

fn endpoints() -> Arg {
    option(
        "endpoints",
        "LIST",
        "Limit the scope to comma-separated endpoints",
    )
}

fn id() -> Arg {
    required("id", "Content ID")
}

fn ids() -> Arg {
    option("ids", "LIST", "Comma-separated content IDs")
}

fn draft_key() -> Arg {
    option("draft-key", "KEY", "Draft preview key")
}

fn orders() -> Arg {
    // A leading minus indicates descending order. Avoid consuming a missing
    // value's next option (especially --json) as a sort expression.
    option(
        "orders",
        "FIELDS",
        "Comma-separated sort fields, e.g. --orders=-createdAt",
    )
    .allow_hyphen_values(true)
    .value_parser(|s: &str| {
        if s.is_empty() || s.starts_with("--") {
            Err("Expected one or more sort fields")
        } else {
            Ok(s.to_owned())
        }
    })
}

fn page_size() -> Arg {
    number("limit", 1, 100, "Results per page (1-100)")
}

fn offset() -> Arg {
    number("offset", 0, 100_000, "Number of records to skip (0-100000)")
}

fn strict() -> Arg {
    flag("strict-warnings", "Treat validation warnings as errors")
}

fn interval() -> Arg {
    number(
        "interval",
        0,
        60_000,
        "Delay between writes in milliseconds (0-60000)",
    )
}

fn schema_file() -> Arg {
    file(
        "schema",
        "Use a saved schema bundle instead of fetching schemas",
    )
}

fn snapshot_file() -> Arg {
    file("snapshot", "Read a saved snapshot offline")
}

fn exit_code() -> Arg {
    flag("exit-code", "Exit with status 1 if differences are found")
}

fn category() -> Arg {
    option("category", "CATEGORY", "Filter by documentation category")
        .value_parser(crate::documents::CATEGORIES)
}

pub(super) fn cli() -> Command {
    let globals = [
        flag("json", "Emit a JSON envelope for success or failure")
            .conflicts_with_all(["plain", "table", "select"]),
        flag("plain", "Print tab-separated values (TSV)").conflicts_with("table"),
        flag("table", "Print a table"),
        option(
            "select",
            "FIELDS",
            "Select fields for --plain or --table, e.g. id,title,author.name",
        ),
        option("profile", "NAME", "Use this configuration profile"),
        option(
            "service-domain",
            "DOMAIN",
            "Use this microCMS service domain",
        ),
        flag("api-key-stdin", "Read the API key from standard input"),
        number(
            "timeout",
            1,
            120_000,
            "Request timeout in milliseconds (1-120000)",
        )
        .default_value("10000"),
        number("retry", 0, 10, "Maximum retries for read requests (0-10)").default_value("2"),
        number(
            "retry-max-delay",
            100,
            120_000,
            "Maximum retry delay in milliseconds (100-120000)",
        )
        .default_value("3000"),
        flag("verbose", "Include diagnostic details"),
    ];
    group("microcms", "Unofficial microCMS CLI")
        .version(env!("CARGO_PKG_VERSION"))
        .args(globals.map(|arg| arg.global(true).help_heading("Global options")))
        .subcommands([
            auth(), api(), content(), media(),
            group("member", "Inspect service members")
                .subcommand(command("get", "Get a member by ID").arg(required("member", "Member ID"))),
            schema(), types(),
            command("validate", "Check a payload against an endpoint schema before writing")
                .args([endpoint(), input(), strict()]),
            group("config", "Inspect configuration")
                .subcommand(command("doctor", "Check authentication and configuration sources")),
            docs(),
            command("search", "Search CLI commands and official documentation titles")
                .args([
                    required("query", "Search text"),
                    option("scope", "SCOPE", "Where to search").value_parser(["all", "spec", "docs"]).default_value("all"),
                    category(),
                    number("limit", 1, 50, "Maximum results (1-50)").default_value("10"),
                ])
                .after_help("Example\n  microcms search schema --json"),
            tasks(),
            command("spec", "Describe commands, options and exit codes for automation")
                .after_help("Example\n  microcms spec --json"),
            completion(),
        ])
        .after_help("Remote changes are previews by default. Review --dry-run before using --execute.\n\nExamples\n  microcms auth status\n  microcms content list posts --limit 5 --json\n  microcms content create posts --file post.json --dry-run --json")
}

// Global options are propagated after clap checks local requirements.
pub(super) fn required_global(path: &str) -> Option<&'static str> {
    (path == "auth profile add").then_some("service-domain")
}

fn auth() -> Command {
    let name = || required("name", "Profile name");
    group("auth", "Manage credentials and profiles").subcommands([
        command("login", "Save an API key in the system credential store")
            .arg(
                flag("prompt", "Read the API key interactively without echo")
                    .conflicts_with("api-key-stdin"),
            )
            .after_help("Example\n  microcms auth login --service-domain example --prompt"),
        command("status", "Show the active profile and credential sources"),
        group("profile", "Manage local profiles").subcommands([
            command("list", "List configured profiles"),
            command("add", "Create a profile with --service-domain")
                .args([name(), flag("set-default", "Use this profile by default")])
                .after_help(
                    "Example\n  microcms auth profile add staging --service-domain example",
                ),
            command("use", "Set the default profile").arg(name()),
            command("remove", "Remove a profile from the configuration").arg(name()),
        ]),
    ])
}

fn completion() -> Command {
    group("completion", "Generate or install shell completions").subcommands([
        command("generate", "Print a shell completion script")
            .arg(required("shell", "Target shell").value_parser(value_parser!(Shell)))
            .after_help("Example\n  microcms completion generate zsh"),
        command("install", "Install completions in your home directory").arg(
            required("shell", "Target shell, detected from SHELL by default")
                .required(false)
                .value_parser(["bash", "zsh", "fish"]),
        ),
        command("uninstall", "Remove installed microcms completion scripts"),
        command("endpoints", "Fetch endpoint names for custom completions"),
    ])
}

fn api() -> Command {
    group("api", "Inspect or create APIs").subcommands([
        command("list", "List APIs"),
        command("info", "Inspect one API").arg(endpoint()),
        group("schema", "Inspect or export an API schema").subcommands([
            command("inspect", "Inspect one API and its schema").arg(endpoint()),
            command("export", "Export a single schema for API import").args([endpoint(), output()]),
        ]),
        write("create", "Create an API from a schema file")
            .args([
                input(),
                option("name", "NAME", "Override the API name"),
                option("endpoint", "ENDPOINT", "Override the API endpoint"),
                option("type", "TYPE", "Override the API type").value_parser(["list", "object"]),
                flag(
                    "allow-additional-charge",
                    "Allow creation even if it incurs additional charges",
                ),
            ])
            .after_help("Example\n  microcms api create --file schema.json --dry-run --json"),
    ])
}

fn content() -> Command {
    group("content", "Read, edit, synchronize and analyze content")
        .subcommands([
            command("list", "List content")
                .args([
                    endpoint(),
                    page_size(),
                    offset(),
                    orders(),
                    option("q", "TEXT", "Full-text query"),
                    option("filters", "EXPRESSION", "Filter expression"),
                    option("fields", "FIELDS", "Comma-separated fields to request"),
                    ids(),
                    number("depth", 0, 3, "Reference depth (0-3)"),
                    draft_key(),
                    flag("all", "Fetch all pages"),
                ])
                .after_help(
                    "Example\n  microcms content list posts --orders=-createdAt --limit 10 --json",
                ),
            command("get", "Get content by ID").args([endpoint(), id(), draft_key()]),
            command("diff", "Compare published and draft content").args([
                endpoint(),
                id(),
                draft_key().required(true),
            ]),
            write("create", "Create content from JSON")
                .args([endpoint(), input()])
                .after_help(
                    "Example\n  microcms content create posts --file post.json --dry-run --json",
                ),
            write("update", "Update content by ID").args([endpoint(), id(), input()]),
            write("delete", "Delete content by ID").args([endpoint(), id()]),
            command("export", "Export JSON or CSV").args([
                endpoint()
                    .required(false)
                    .required_unless_present("all")
                    .conflicts_with("all"),
                flag("all", "Export all list APIs"),
                output().required(true).value_hint(ValueHint::AnyPath),
                option("format", "FORMAT", "Export format")
                    .value_parser(["json", "csv"])
                    .default_value("json"),
            ]),
            write("import", "Import content from JSON").args([
                endpoint(),
                input(),
                flag("upsert", "Update by ID or create with a new ID if missing. Replays can duplicate records"),
                interval(),
                strict(),
            ]),
            write("bulk", "Run a batch of content operations").args([
                input(),
                interval(),
                flag(
                    "continue-on-error",
                    "Continue after a failed operation (default is to stop)",
                ),
                flag(
                    "validate-payload",
                    "Validate payloads against their schemas",
                ),
                strict(),
            ]),
            group("meta", "Inspect content metadata").subcommands([
                command("list", "List content metadata").args([endpoint(), page_size(), offset()]),
                command("get", "Get metadata by content ID").args([endpoint(), id()]),
            ]),
            group("status", "Manage publishing status").subcommand(
                write("set", "Change the publishing status").args([
                    endpoint(),
                    id(),
                    option("status", "STATUS", "New publishing status")
                        .value_parser(["DRAFT", "PUBLISH"])
                        .ignore_case(true)
                        .required(true),
                ]),
            ),
            group("created-by", "Manage content authorship").subcommand(
                write("set", "Set the creator of a content record").args([
                    endpoint(),
                    id(),
                    option("member", "ID", "Member ID").required(true),
                ]),
            ),
        ])
        .subcommands(managed())
        .subcommands(analysis())
}

fn managed() -> [Command; 4] {
    let one = || option("id", "ID", "Select one content ID").conflicts_with("ids");
    let selection = || {
        [
            endpoint().required(false).conflicts_with("endpoints"),
            endpoints(),
            directory("dir"),
            one(),
            ids(),
        ]
    };
    let changed = || flag("only-changed", "Include only changed files");
    [
        command("pull", "Download content into managed JSON files")
            .args([
                endpoint().required(false).required_unless_present("all"),
                directory("out"),
                flag("all", "Pull all records or all list APIs if no endpoint is given").conflicts_with_all(["id", "ids"]),
                one(), ids(),
                option("format", "FORMAT", "File format").value_parser(["managed-json"]).default_value("managed-json"),
            ]),
        command("verify", "Validate managed JSON files").args(selection()).arg(changed()),
        command("sync-status", "Compare local files and remote content").args(selection()),
        write("push", "Verify and apply managed JSON changes")
            .args(selection())
            .args([changed(), flag("force", "Allow stale timestamps after reviewing conflicts")])
            .after_help("Example\n  microcms content push posts --dir content --only-changed --dry-run --json"),
    ]
}

fn analysis() -> [Command; 5] {
    [
        command("doctor", "Check content against schemas and optional rules")
            .args([
                endpoint().required(false).conflicts_with("endpoints"), endpoints(),
                file("rules", "JSON rules file"),
                number("max-examples", 0, 50, "Maximum examples per issue (0-50)").default_value("5"),
            ]),
        command("snapshot", "Save published records and schemas for offline analysis")
            .args([output().required(true), endpoints(), flag("full", "Include all field values, including body text")])
            .subcommand_negates_reqs(true)
            .subcommand(command("diff", "Compare two saved snapshots offline")
                .args([
                    required("before", "Earlier snapshot file").value_hint(ValueHint::FilePath),
                    required("after", "Later snapshot file").value_hint(ValueHint::FilePath),
                    exit_code(),
                ])
                .after_help("Example\n  microcms content snapshot diff before.json after.json --exit-code --json"))
            .after_help("Example\n  microcms content snapshot --out before.json --json"),
        command("references", "Find records and fields that reference a content ID")
            .args([endpoint(), id(), endpoints(), snapshot_file()]),
        command("merge-plan", "Preview reference changes if two content records were merged")
            .args([
                endpoint(),
                option("from", "ID", "Source content ID").required(true),
                option("to", "ID", "Target content ID").required(true),
                option("exclude", "LIST", "Comma-separated IDs or endpoint:ID pairs"),
                flag("only-changed", "Return only records that would change"),
                endpoints(), snapshot_file(),
            ]),
        command("graph", "Explore references between content records").args([endpoints(), snapshot_file()]),
    ]
}

fn media() -> Command {
    group("media", "Inspect, upload and remove media").subcommands([
        command("list", "List media files").args([
            page_size(),
            flag("image-only", "Return images only"),
            option("file-name", "NAME", "Filter by file name"),
            option("token", "TOKEN", "Next page token"),
        ]),
        command("unused", "Find media unused by the scanned content").args([
            endpoints(),
            number("max-examples", 0, 1000, "Maximum examples (0-1000)").default_value("100"),
        ]),
        write("upload", "Upload a file")
            .arg(required("path", "Local file").value_hint(ValueHint::FilePath)),
        write("delete", "Delete a media file by URL").arg(
            option("url", "URL", "Media URL")
                .required(true)
                .value_hint(ValueHint::Url),
        ),
    ])
}

fn schema() -> Command {
    let relations = |name, summary, format| {
        command(name, summary).args([
            endpoint().required(false),
            flag("incoming", "Show incoming references")
                .requires("endpoint")
                .conflicts_with("outgoing"),
            flag("outgoing", "Show outgoing references").requires("endpoint"),
            schema_file(),
            option("format", "FORMAT", "Output format")
                .value_parser(["text", "mermaid", "html"])
                .default_value(format),
            output(),
            endpoints(),
        ])
    };
    group("schema", "Export and compare schemas").subcommands([
        command("pull", "Fetch and save one or more API schemas").args([
            output().default_value("microcms-schema.json"),
            endpoints(),
            option("format", "FORMAT", "Output format")
                .value_parser(["microcms", "json-schema", "api-export"])
                .default_value("microcms"),
            flag(
                "include-extensions",
                "Include microCMS extensions in JSON Schema",
            ),
        ]),
        command(
            "diff",
            "Compare a baseline bundle with current or saved schemas",
        )
        .args([
            file("baseline", "Baseline schema file").required(true),
            schema_file(),
            flag("relations-only", "Compare only references"),
            exit_code(),
        ]),
        relations(
            "relations",
            "List incoming and outgoing API references",
            "text",
        ),
        relations(
            "diagram",
            "Draw API references as Mermaid or HTML",
            "mermaid",
        ),
    ])
}

fn types() -> Command {
    let declarations = || output().default_value("microcms-types.d.ts");
    group(
        "types",
        "Generate TypeScript declarations for microCMS content",
    )
    .subcommands([
        command("generate", "Generate declarations from schemas").args([
            schema_file(),
            declarations(),
            endpoints(),
        ]),
        command("sync", "Fetch schemas and generate declarations").args([
            declarations(),
            file("schema-out", "Also save the schema bundle"),
            endpoints(),
        ]),
    ])
}

fn docs() -> Command {
    group("docs", "Browse official microCMS documentation").subcommands([
        command("list", "List documentation titles and IDs").args([
            category(),
            number("limit", 1, 1000, "Maximum results (1-1000)"),
        ]),
        command("get", "Read documentation as Markdown")
            .args([
                required("id", "Documentation ID from docs list or search"),
                flag("offline", "Read the local cache only").conflicts_with("refresh"),
                flag("refresh", "Fetch a fresh copy"),
                number(
                    "max-chars",
                    1,
                    1_000_000,
                    "Maximum characters to return (1-1000000)",
                ),
            ])
            .after_help("Example\n  microcms docs get manual/getting-started --json"),
    ])
}

fn tasks() -> Command {
    group("task", "Discover guided workflows").subcommands([
        command("list", "List built-in workflows"),
        command("suggest", "Suggest workflows based on intent").args([
            required("query", "Describe your task").required(false),
            number("limit", 1, 20, "Maximum results (1-20)").default_value("5"),
        ]),
        command("guide", "Get a step-by-step workflow")
            .arg(required("id", "Workflow ID from task list")),
    ])
}
