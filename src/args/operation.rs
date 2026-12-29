//! Every command of the CLI, in the order shown by help.
//!
//! The table below is the only list of commands. From each row it creates a
//! variant of [`Operation`] (the name) and of [`Command`] (the name with its
//! parsed arguments). Everything else that differs between commands is an
//! exhaustive `match` on one of the two, so a new row does not build until
//! each of them has an answer for it.
use super::define::{Arguments, Matches, NoArguments};
use crate::{
    Result, analysis, auth, completion, content, discovery, documents, media, member, schema,
};
use clap::Arg;
use serde_json::{Value, json};

macro_rules! operations {
    ($($variant:ident => $path:literal, $about:literal, $arguments:ty;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Operation {
            $($variant,)*
        }

        /// A command line after parsing: which command, with which arguments.
        pub(crate) enum Command {
            $($variant($arguments),)*
        }

        impl Operation {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The words that select the command, e.g. `content status set`.
            pub fn path(self) -> &'static str {
                match self {
                    $(Self::$variant => $path,)*
                }
            }

            pub fn about(self) -> &'static str {
                match self {
                    $(Self::$variant => $about,)*
                }
            }

            pub(super) fn definition(self) -> Definition {
                match self {
                    $(Self::$variant => Definition {
                        arguments: <$arguments>::define(),
                        example: <$arguments>::EXAMPLE,
                        required_global: <$arguments>::REQUIRED_GLOBAL,
                    },)*
                }
            }

            pub(super) fn parse(self, m: &Matches) -> Result<Command> {
                let command = match self {
                    $(Self::$variant => Command::$variant(<$arguments>::parse(m)?),)*
                };
                m.assert_all_read();
                Ok(command)
            }
        }
    };
}

pub(super) struct Definition {
    pub arguments: Vec<Arg>,
    pub example: Option<&'static str>,
    pub required_global: Option<&'static str>,
}

operations! {
    AuthLogin => "auth login", "Save an API key in the system credential store", auth::Login;
    AuthStatus => "auth status", "Show the active profile and credential sources", NoArguments;
    AuthProfileList => "auth profile list", "List configured profiles", NoArguments;
    AuthProfileAdd => "auth profile add", "Create a profile with --service-domain", auth::ProfileAdd;
    AuthProfileUse => "auth profile use", "Set the default profile", auth::ProfileName;
    AuthProfileRemove => "auth profile remove", "Remove a profile from the configuration", auth::ProfileName;
    ApiList => "api list", "List APIs", NoArguments;
    ApiInfo => "api info", "Inspect one API", schema::Api;
    ApiSchemaInspect => "api schema inspect", "Inspect one API and its schema", schema::Api;
    ApiSchemaExport => "api schema export", "Export a single schema for API import", schema::Export;
    ApiCreate => "api create", "Create an API from a schema file", schema::Create;
    ContentList => "content list", "List content", content::List;
    ContentGet => "content get", "Get content by ID", content::Get;
    ContentDiff => "content diff", "Compare published and draft content", content::Diff;
    ContentCreate => "content create", "Create content from JSON", content::Create;
    ContentUpdate => "content update", "Update content by ID", content::Update;
    ContentDelete => "content delete", "Delete content by ID", content::Delete;
    ContentExport => "content export", "Export JSON or CSV", content::Export;
    ContentImport => "content import", "Import content from JSON", content::Import;
    ContentBulk => "content bulk", "Run a batch of content operations", content::Bulk;
    ContentMetaList => "content meta list", "List content metadata", content::MetaList;
    ContentMetaGet => "content meta get", "Get metadata by content ID", content::MetaGet;
    ContentStatusSet => "content status set", "Change the publishing status", content::StatusSet;
    ContentCreatedBySet => "content created-by set", "Set the creator of a content record", content::CreatedBySet;
    ContentPull => "content pull", "Download content into managed JSON files", content::Pull;
    ContentVerify => "content verify", "Validate managed JSON files", content::Verify;
    ContentSyncStatus => "content sync-status", "Compare local files and remote content", content::SyncStatus;
    ContentPush => "content push", "Verify and apply managed JSON changes", content::Push;
    ContentDoctor => "content doctor", "Check content against schemas and optional rules", analysis::Doctor;
    ContentSnapshot => "content snapshot", "Save published records and schemas for offline analysis", analysis::Snapshot;
    ContentSnapshotDiff => "content snapshot diff", "Compare two saved snapshots offline", analysis::SnapshotDiff;
    ContentReferences => "content references", "Find records and fields that reference a content ID", analysis::References;
    ContentMergePlan => "content merge-plan", "Preview reference changes if two content records were merged", analysis::MergePlan;
    ContentGraph => "content graph", "Explore references between content records", analysis::Graph;
    MediaList => "media list", "List media files", media::List;
    MediaUnused => "media unused", "Find media unused by the scanned content", analysis::MediaUnused;
    MediaUpload => "media upload", "Upload a file", media::Upload;
    MediaDelete => "media delete", "Delete a media file by URL", media::Delete;
    MemberGet => "member get", "Get a member by ID", member::Get;
    SchemaPull => "schema pull", "Fetch and save one or more API schemas", schema::Pull;
    SchemaDiff => "schema diff", "Compare a baseline bundle with current or saved schemas", schema::Diff;
    SchemaRelations => "schema relations", "List incoming and outgoing API references", schema::Relations;
    SchemaDiagram => "schema diagram", "Draw API references as Mermaid or HTML", schema::Diagram;
    TypesGenerate => "types generate", "Generate declarations from schemas", schema::TypesGenerate;
    TypesSync => "types sync", "Fetch schemas and generate declarations", schema::TypesSync;
    Validate => "validate", "Check a payload against an endpoint schema before writing", schema::Validate;
    ConfigDoctor => "config doctor", "Check authentication and configuration sources", NoArguments;
    DocsList => "docs list", "List documentation titles and IDs", documents::List;
    DocsGet => "docs get", "Read documentation as Markdown", documents::Get;
    Search => "search", "Search CLI commands and official documentation titles", discovery::Search;
    TaskList => "task list", "List built-in workflows", NoArguments;
    TaskSuggest => "task suggest", "Suggest workflows based on intent", discovery::Suggest;
    TaskGuide => "task guide", "Get a step-by-step workflow", discovery::Guide;
    Spec => "spec", "Describe commands, options and exit codes for automation", discovery::Spec;
    CompletionGenerate => "completion generate", "Print a shell completion script", completion::Generate;
    CompletionInstall => "completion install", "Install completions in your home directory", completion::Install;
    CompletionUninstall => "completion uninstall", "Remove installed microcms completion scripts", NoArguments;
    CompletionEndpoints => "completion endpoints", "Fetch endpoint names for custom completions", NoArguments;
}

/// Descriptions of the words that only group commands, such as `content`.
pub(super) const GROUPS: &[(&str, &str)] = &[
    ("auth", "Manage credentials and profiles"),
    ("auth profile", "Manage local profiles"),
    ("api", "Inspect or create APIs"),
    ("api schema", "Inspect or export an API schema"),
    ("content", "Read, edit, synchronize and analyze content"),
    ("content meta", "Inspect content metadata"),
    ("content status", "Manage publishing status"),
    ("content created-by", "Manage content authorship"),
    ("media", "Inspect, upload and remove media"),
    ("member", "Inspect service members"),
    ("schema", "Export and compare schemas"),
    (
        "types",
        "Generate TypeScript declarations for microCMS content",
    ),
    ("config", "Inspect configuration"),
    ("docs", "Browse official microCMS documentation"),
    ("task", "Discover guided workflows"),
    ("completion", "Generate or install shell completions"),
];

/// How a successful result is printed when `--json` is not given.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Indented JSON, or the text itself for a text result.
    Value,
    /// One array item per line.
    Lines,
    /// A table when standard output is a terminal, otherwise as `Value`.
    Table,
}

impl Operation {
    /// The name used in JSON output, e.g. `content.status.set`.
    pub fn name(self) -> String {
        self.path().replace(' ', ".")
    }

    /// The remote change this command makes, if it makes one. Exactly these
    /// commands take `--dry-run` and `--execute`.
    pub fn write(self) -> Option<WriteOperation> {
        use Operation::*;
        match self {
            ApiCreate => Some(WriteOperation::ApiCreate),
            ContentCreate => Some(WriteOperation::ContentCreate),
            ContentUpdate => Some(WriteOperation::ContentUpdate),
            ContentDelete => Some(WriteOperation::ContentDelete),
            ContentImport => Some(WriteOperation::ContentImport),
            ContentBulk => Some(WriteOperation::ContentBulk),
            ContentStatusSet => Some(WriteOperation::ContentStatusSet),
            ContentCreatedBySet => Some(WriteOperation::ContentCreatedBySet),
            ContentPush => Some(WriteOperation::ContentPush),
            MediaUpload => Some(WriteOperation::MediaUpload),
            MediaDelete => Some(WriteOperation::MediaDelete),
            AuthLogin | AuthStatus | AuthProfileList | AuthProfileAdd | AuthProfileUse
            | AuthProfileRemove | ApiList | ApiInfo | ApiSchemaInspect | ApiSchemaExport
            | ContentList | ContentGet | ContentDiff | ContentExport | ContentMetaList
            | ContentMetaGet | ContentPull | ContentVerify | ContentSyncStatus | ContentDoctor
            | ContentSnapshot | ContentSnapshotDiff | ContentReferences | ContentMergePlan
            | ContentGraph | MediaList | MediaUnused | MemberGet | SchemaPull | SchemaDiff
            | SchemaRelations | SchemaDiagram | TypesGenerate | TypesSync | Validate
            | ConfigDoctor | DocsList | DocsGet | Search | TaskList | TaskSuggest | TaskGuide
            | Spec | CompletionGenerate | CompletionInstall | CompletionUninstall
            | CompletionEndpoints => None,
        }
    }

    /// Whether the command can create or change files on this computer.
    pub fn writes_local_files(self) -> bool {
        use Operation::*;
        match self {
            AuthLogin | AuthProfileAdd | AuthProfileUse | AuthProfileRemove | ApiSchemaExport
            | ContentExport | ContentPull | ContentPush | ContentSnapshot | SchemaPull
            | SchemaRelations | SchemaDiagram | TypesGenerate | TypesSync | DocsGet
            | CompletionInstall | CompletionUninstall => true,
            AuthStatus | AuthProfileList | ApiList | ApiInfo | ApiSchemaInspect | ApiCreate
            | ContentList | ContentGet | ContentDiff | ContentCreate | ContentUpdate
            | ContentDelete | ContentImport | ContentBulk | ContentMetaList | ContentMetaGet
            | ContentStatusSet | ContentCreatedBySet | ContentVerify | ContentSyncStatus
            | ContentDoctor | ContentSnapshotDiff | ContentReferences | ContentMergePlan
            | ContentGraph | MediaList | MediaUnused | MediaUpload | MediaDelete | MemberGet
            | SchemaDiff | Validate | ConfigDoctor | DocsList | Search | TaskList | TaskSuggest
            | TaskGuide | Spec | CompletionGenerate | CompletionEndpoints => false,
        }
    }

    /// Commands worth trying next. These are recommendations and do not
    /// follow from the command grammar.
    pub fn related(self) -> &'static [Operation] {
        use Operation::*;
        match self {
            ApiCreate | ApiList => &[ApiInfo, ApiSchemaExport, SchemaPull],
            ApiInfo | ApiSchemaInspect => &[ApiSchemaExport, SchemaPull, ApiCreate],
            ApiSchemaExport => &[SchemaPull, ApiSchemaInspect, ApiCreate],
            ContentSnapshot => &[ContentSnapshotDiff, ContentReferences, ContentGraph],
            ContentSnapshotDiff => &[ContentSnapshot, ContentGraph, SchemaDiff],
            ContentReferences => &[ContentGraph, ContentMergePlan, ContentSnapshot],
            ContentMergePlan | ContentGraph => {
                &[ContentReferences, ContentSnapshot, SchemaRelations]
            }
            ContentPush => &[ContentVerify, ContentSyncStatus, ContentPull],
            MediaUnused => &[MediaList, ContentDoctor],
            SchemaPull => &[ApiSchemaExport, SchemaDiff, SchemaRelations, SchemaDiagram],
            SchemaRelations | SchemaDiagram => &[SchemaPull, ApiSchemaInspect, SchemaDiff],
            DocsGet => &[DocsList, Search, Spec],
            Search => &[DocsGet, Spec, TaskSuggest],
            TaskList | TaskGuide | Spec => &[TaskSuggest, Search, DocsGet],
            TaskSuggest => &[TaskGuide, Search, Spec],
            AuthLogin | AuthStatus | AuthProfileList | AuthProfileAdd | AuthProfileUse
            | AuthProfileRemove | ContentList | ContentGet | ContentDiff | ContentCreate
            | ContentUpdate | ContentDelete | ContentExport | ContentImport | ContentBulk
            | ContentMetaList | ContentMetaGet | ContentStatusSet | ContentCreatedBySet
            | ContentPull | ContentVerify | ContentSyncStatus | ContentDoctor | MediaList
            | MediaUpload | MediaDelete | MemberGet | SchemaDiff | TypesGenerate | TypesSync
            | Validate | ConfigDoctor | DocsList | CompletionGenerate | CompletionInstall
            | CompletionUninstall | CompletionEndpoints => &[],
        }
    }

    pub fn shape(self) -> Shape {
        use Operation::*;
        match self {
            CompletionEndpoints => Shape::Lines,
            ContentList | AuthProfileList | MediaList => Shape::Table,
            AuthLogin | AuthStatus | AuthProfileAdd | AuthProfileUse | AuthProfileRemove
            | ApiList | ApiInfo | ApiSchemaInspect | ApiSchemaExport | ApiCreate | ContentGet
            | ContentDiff | ContentCreate | ContentUpdate | ContentDelete | ContentExport
            | ContentImport | ContentBulk | ContentMetaList | ContentMetaGet | ContentStatusSet
            | ContentCreatedBySet | ContentPull | ContentVerify | ContentSyncStatus
            | ContentPush | ContentDoctor | ContentSnapshot | ContentSnapshotDiff
            | ContentReferences | ContentMergePlan | ContentGraph | MediaUnused | MediaUpload
            | MediaDelete | MemberGet | SchemaPull | SchemaDiff | SchemaRelations
            | SchemaDiagram | TypesGenerate | TypesSync | Validate | ConfigDoctor | DocsList
            | DocsGet | Search | TaskList | TaskSuggest | TaskGuide | Spec | CompletionGenerate
            | CompletionInstall | CompletionUninstall => Shape::Value,
        }
    }
}

/// How much damage a mistaken remote change can do.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// A change to remote data that one command can make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteOperation {
    ApiCreate,
    ContentCreate,
    ContentUpdate,
    ContentDelete,
    ContentImport,
    ContentBulk,
    ContentStatusSet,
    ContentCreatedBySet,
    ContentPush,
    MediaUpload,
    MediaDelete,
}

impl WriteOperation {
    /// The command that makes this change. [`Operation::write`] is the other
    /// direction, and a test checks that the two agree.
    pub fn command(self) -> Operation {
        match self {
            Self::ApiCreate => Operation::ApiCreate,
            Self::ContentCreate => Operation::ContentCreate,
            Self::ContentUpdate => Operation::ContentUpdate,
            Self::ContentDelete => Operation::ContentDelete,
            Self::ContentImport => Operation::ContentImport,
            Self::ContentBulk => Operation::ContentBulk,
            Self::ContentStatusSet => Operation::ContentStatusSet,
            Self::ContentCreatedBySet => Operation::ContentCreatedBySet,
            Self::ContentPush => Operation::ContentPush,
            Self::MediaUpload => Operation::MediaUpload,
            Self::MediaDelete => Operation::MediaDelete,
        }
    }

    /// The name of the command that makes this change, e.g. `content.delete`.
    pub fn name(self) -> String {
        self.command().name()
    }

    /// The inverse of [`WriteOperation::name`].
    pub fn from_name(name: &str) -> Option<Self> {
        Operation::ALL
            .iter()
            .filter(|operation| operation.name() == name)
            .find_map(|operation| operation.write())
    }

    pub fn risk(self) -> Risk {
        match self {
            Self::ContentCreate | Self::MediaUpload => Risk::Low,
            Self::ContentUpdate | Self::ContentStatusSet | Self::ContentCreatedBySet => {
                Risk::Medium
            }
            Self::ApiCreate
            | Self::ContentDelete
            | Self::ContentImport
            | Self::ContentBulk
            | Self::ContentPush
            | Self::MediaDelete => Risk::High,
        }
    }

    /// Why a person should confirm before `--execute`, or `None` if no
    /// confirmation is needed.
    pub fn confirmation(self) -> Option<&'static str> {
        match self {
            Self::ContentCreate | Self::ContentUpdate | Self::MediaUpload => None,
            Self::ApiCreate => Some(
                "Creates an API and may incur additional charges when --allow-additional-charge is used.",
            ),
            Self::ContentDelete => {
                Some("Deletes content and recovery depends on backups or export data.")
            }
            Self::ContentImport => Some(
                "Writes many records and may overwrite existing content when --upsert is used.",
            ),
            Self::ContentBulk => Some(
                "Runs multiple write operations and may leave partial state when failures occur.",
            ),
            Self::ContentStatusSet => {
                Some("Changes published/draft state and can affect public visibility immediately.")
            }
            Self::ContentCreatedBySet => Some("Changes creator metadata and affects audit trails."),
            Self::ContentPush => Some(
                "Applies local changes, including deletions. Inspect conflicts and pending operations first.",
            ),
            Self::MediaDelete => {
                Some("Deletes media assets and referenced files may be hard to recover.")
            }
        }
    }

    /// Adds the fields that tell a caller how risky the change is.
    pub fn describe(self, data: Value) -> Value {
        risk_fields(Some(self), data)
    }
}

/// The risk fields of a workflow step, which may be a read (`None`).
pub(crate) fn risk_fields(operation: Option<WriteOperation>, mut data: Value) -> Value {
    let reason = operation.and_then(WriteOperation::confirmation);
    data["requiresExecute"] = json!(operation.is_some());
    data["requiresConfirmation"] = json!(reason.is_some());
    data["riskLevel"] = json!(operation.map_or(Risk::Low, WriteOperation::risk).as_str());
    data["confirmationReason"] = json!(reason);
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_changes_have_names_and_reads_have_no_risk() {
        let writes: Vec<_> = Operation::ALL.iter().filter_map(|op| op.write()).collect();
        assert_eq!(writes.len(), 11);
        for write in writes {
            assert_eq!(write.command().write(), Some(write));
            let name = write.name();
            assert_eq!(WriteOperation::from_name(&name), Some(write));
            let data = write.describe(json!({}));
            assert_eq!(data["requiresExecute"], true, "{name}");
            assert_eq!(data["riskLevel"], write.risk().as_str(), "{name}");
            assert_eq!(
                data["requiresConfirmation"],
                write.confirmation().is_some(),
                "{name}"
            );
            assert_eq!(data["confirmationReason"], json!(write.confirmation()));
        }
        assert_eq!(WriteOperation::from_name("content.list"), None);
        let data = risk_fields(None, json!({}));
        assert_eq!(data["requiresExecute"], false);
        assert_eq!(data["requiresConfirmation"], false);
        assert_eq!(data["riskLevel"], "low");
        assert_eq!(data.get("confirmationReason"), Some(&Value::Null));
    }

    #[test]
    fn paths_are_unique() {
        for (index, operation) in Operation::ALL.iter().enumerate() {
            assert!(
                Operation::ALL[..index]
                    .iter()
                    .all(|other| other.path() != operation.path()),
                "{}",
                operation.path()
            );
            for related in operation.related() {
                assert_ne!(related, operation);
            }
        }
    }
}
