//! Shared runtime for the standalone CLI and the skill generator.
//! Errors preserve two independent detail sets and structured recovery for partial writes.
mod analysis;
mod args;
mod auth;
mod client;
mod completion;
mod content;
mod credentials;
mod discovery;
mod documents;
mod error;
mod files;
mod mock;
mod output;
mod schema;
mod values;

use args::{Command, Invocation, NoArguments, OutputOptions, Parse, WriteMode};
use auth::{KeyUse, Session};
pub use discovery::skill;
use error::{Error, Exit};
use serde_json::{Value, json};
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
struct Output {
    pub data: Value,
    pub request_id: Option<String>,
    pub exit: Exit,
}
impl Output {
    pub fn new(data: Value) -> Self {
        Self::with_id(data, None)
    }
    pub fn with_id(data: Value, request_id: Option<String>) -> Self {
        Self {
            data,
            request_id,
            exit: Exit::Success,
        }
    }
    /// Reports success on stdout but exits with a failure status, as
    /// `--exit-code` asks when a comparison finds differences.
    pub fn fail_if(mut self, condition: bool) -> Self {
        if condition {
            self.exit = Exit::Failure;
        }
        self
    }
}

/// The result of a command that changes remote data.
enum Written {
    /// Nothing was changed. The preview also names the target it would change.
    Preview(Output),
    Done(Output),
}

impl Written {
    fn finish(self, session: &Session) -> Output {
        match self {
            Self::Done(output) => output,
            Self::Preview(mut output) => {
                output.data["serviceDomain"] = json!(session.service_domain);
                output.data["profile"] = json!(session.profile);
                output
            }
        }
    }
}

fn now() -> String {
    format!("{:.3}", jiff::Timestamp::now())
}
fn read_json(path: &str) -> Result<Value> {
    let bytes = std::fs::read(path).map_err(|_| {
        Error::invalid(format!("Could not read file: {path}")).details(json!({"path":path}))
    })?;
    serde_json::from_slice(&bytes).map_err(|_| {
        Error::invalid(format!("Invalid JSON file: {path}")).details(json!({"path":path}))
    })
}
fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}
/// Runs one command. Each arm resolves exactly the configuration and
/// credentials that its command needs before the command starts, so a command
/// that works offline never reads the configuration or a stored key.
fn dispatch(invocation: Invocation, output: &OutputOptions) -> Result<Output> {
    let Invocation {
        command,
        connection,
        transport,
        ..
    } = invocation;
    let resolve = |key: KeyUse| auth::resolve(&connection, transport, output, key);
    let online = || resolve(KeyUse::Request).map(|resolved| resolved.session);
    // A preview that sends no request must not read a stored key.
    let blind = |mode: WriteMode| {
        resolve(match mode {
            WriteMode::Preview => KeyUse::None,
            WriteMode::Execute => KeyUse::Request,
        })
        .map(|resolved| resolved.session)
    };
    match command {
        Command::AuthLogin(args) => auth::login(resolve(KeyUse::Login {
            prompt: args.prompt,
        })?),
        Command::AuthStatus(NoArguments) => Ok(auth::status(&online()?)),
        Command::AuthProfileList(NoArguments) => Ok(auth::profile_list(&auth::profiles()?)),
        Command::AuthProfileAdd(args) => auth::profile_add(auth::profiles()?, &args),
        Command::AuthProfileUse(args) => auth::profile_use(auth::profiles()?, &args),
        Command::AuthProfileRemove(args) => auth::profile_remove(auth::profiles()?, &args),
        Command::ApiList(NoArguments) => client::list_apis(&online()?),
        Command::ApiInfo(args) | Command::ApiSchemaInspect(args) => {
            client::get_api_info(&online()?, &args.endpoint)
        }
        Command::ApiSchemaExport(args) => schema::export_api(&online()?, &args),
        Command::ApiCreate(args) => {
            let session = blind(args.mode)?;
            Ok(schema::create(&session, &args)?.finish(&session))
        }
        Command::ContentList(args) => content::list(&online()?, output, &args),
        Command::ContentGet(args) => content::get(&online()?, &args),
        Command::ContentDiff(args) => content::diff(&online()?, output, &args),
        Command::ContentCreate(args) => {
            let session = online()?;
            Ok(content::create(&session, &args)?.finish(&session))
        }
        Command::ContentUpdate(args) => {
            let session = online()?;
            Ok(content::update(&session, &args)?.finish(&session))
        }
        Command::ContentDelete(args) => {
            let session = blind(args.mode)?;
            Ok(content::delete(&session, &args)?.finish(&session))
        }
        Command::ContentExport(args) => content::export(&online()?, output, &args),
        Command::ContentImport(args) => {
            let session = online()?;
            Ok(content::import(&session, output, &args)?.finish(&session))
        }
        Command::ContentBulk(args) => {
            let session = online()?;
            Ok(content::bulk(&session, output, &args)?.finish(&session))
        }
        Command::ContentMetaList(args) => content::meta_list(&online()?, &args),
        Command::ContentMetaGet(args) => {
            client::get_content_meta(&online()?, &args.endpoint, &args.id)
        }
        Command::ContentStatusSet(args) => {
            let session = blind(args.mode)?;
            Ok(content::set_status(&session, &args)?.finish(&session))
        }
        Command::ContentCreatedBySet(args) => {
            let session = blind(args.mode)?;
            Ok(content::set_created_by(&session, &args)?.finish(&session))
        }
        Command::ContentPull(args) => content::pull(&online()?, output, &args),
        Command::ContentVerify(args) => content::verify(&online()?, &args),
        Command::ContentSyncStatus(args) => content::sync_status(&online()?, &args),
        Command::ContentPush(args) => {
            let session = online()?;
            Ok(content::push(&session, output, &args)?.finish(&session))
        }
        Command::ContentDoctor(args) => analysis::doctor(&online()?, output, &args),
        Command::ContentSnapshot(args) => analysis::snapshot(&online()?, &args),
        Command::ContentSnapshotDiff(args) => analysis::snapshot_diff(&args),
        Command::ContentReferences(args) => {
            let source = analysis::Source::open(args.snapshot.as_deref(), online)?;
            analysis::references(&source, &args)
        }
        Command::ContentMergePlan(args) => {
            let source = analysis::Source::open(args.snapshot.as_deref(), online)?;
            analysis::merge_plan(&source, &args)
        }
        Command::ContentGraph(args) => {
            let source = analysis::Source::open(args.snapshot.as_deref(), online)?;
            analysis::graph(&source, &args)
        }
        Command::MediaList(args) => client::media_list(&online()?, &args),
        Command::MediaUnused(args) => analysis::media_unused(&online()?, &args),
        Command::MediaUpload(args) => {
            let session = blind(args.mode)?;
            Ok(client::media_upload(&session, &args)?.finish(&session))
        }
        Command::MediaDelete(args) => {
            let session = blind(args.mode)?;
            Ok(client::media_delete(&session, &args)?.finish(&session))
        }
        Command::MemberGet(args) => client::member_get(&online()?, &args),
        Command::SchemaPull(args) => schema::pull(&online()?, &args),
        Command::SchemaDiff(args) => {
            let source = schema::Source::open(args.schema.as_deref(), online)?;
            schema::diff(&source, &args)
        }
        Command::SchemaRelations(schema::Relations(args))
        | Command::SchemaDiagram(schema::Diagram(args)) => {
            let source = schema::Source::open(args.schema.as_deref(), online)?;
            schema::view(&source, output, &args)
        }
        Command::TypesGenerate(args) => {
            let source = schema::Source::open(args.schema.as_deref(), online)?;
            schema::types_generate(&source, &args)
        }
        Command::TypesSync(args) => schema::types_sync(&online()?, &args),
        Command::Validate(args) => schema::validate(&online()?, &args),
        Command::ConfigDoctor(NoArguments) => Ok(auth::doctor(&resolve(KeyUse::Request)?)),
        Command::DocsList(args) => documents::list(output, &args),
        Command::DocsGet(args) => documents::get(output, transport, &args),
        Command::Search(args) => discovery::search(&args),
        Command::TaskList(NoArguments) => Ok(discovery::task_list()),
        Command::TaskSuggest(args) => discovery::suggest(&args),
        Command::TaskGuide(args) => discovery::task_guide(output, &args),
        Command::Spec(discovery::Spec) => Ok(Output::new(args::spec())),
        Command::CompletionGenerate(args) => Ok(completion::generate(&args)),
        Command::CompletionInstall(args) => completion::install(&args),
        Command::CompletionUninstall(NoArguments) => completion::uninstall(),
        Command::CompletionEndpoints(NoArguments) => completion::endpoints(&online()?),
    }
}

/// Reject invalid arguments before parsing credentials. The panic from
/// std::env::args() would include the offending bytes, possibly a key.
pub fn run_os(argv: Vec<std::ffi::OsString>) -> std::process::ExitCode {
    let json = argv.iter().any(|s| s == "--json");
    let exit = match argv
        .into_iter()
        .map(|s| s.into_string())
        .collect::<std::result::Result<_, _>>()
    {
        Ok(args) => run(args),
        Err(_) => output::failure(
            &OutputOptions {
                json,
                ..Default::default()
            },
            Error::invalid("Arguments must be valid UTF-8."),
        ),
    };
    exit.code().into()
}

fn run(argv: Vec<String>) -> Exit {
    let mut output = OutputOptions::default();
    let invocation = match args::parse(&mut output, &argv) {
        Ok(Parse::Run(invocation)) => *invocation,
        Ok(Parse::Printed(exit)) => return exit,
        Err(err) => return output::failure(&output, err),
    };
    let shape = invocation.operation.shape();
    match dispatch(invocation, &output) {
        Ok(out) => output::success(&output, shape, &out),
        Err(err) => output::failure(&output, err),
    }
}
