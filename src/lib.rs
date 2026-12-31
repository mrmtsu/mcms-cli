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
mod media;
mod member;
mod mock;
mod output;
mod schema;
mod values;

use args::{Command, Invocation, NoArguments, OutputOptions, Parse, WriteMode};
use auth::{KeyUse, Target};
use client::PreviewOrWrite;
pub use discovery::skill;
use error::{Error, Exit};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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
    fn finish(self, target: &Target) -> Output {
        match self {
            Self::Done(output) => output,
            Self::Preview(mut output) => {
                output.data["serviceDomain"] = json!(target.service_domain);
                output.data["profile"] = json!(target.profile);
                output
            }
        }
    }
}

fn now() -> String {
    format!("{:.3}", jiff::Timestamp::now())
}
/// The lowercase SHA-256 used in managed manifests and completion markers.
fn sha256_hex(data: impl AsRef<[u8]>) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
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
/// Runs one command. Each arm opens exactly what its command needs before
/// the command starts: nothing, the saved profiles, a connection that reads,
/// or the choice between a preview and a write. A command that works offline
/// therefore never reads the configuration or a stored key.
fn dispatch(invocation: Invocation, output: &OutputOptions) -> Result<Output> {
    let Invocation {
        command,
        connection,
        transport,
        ..
    } = invocation;
    let resolve = |key: KeyUse| auth::resolve(&connection, transport, output, key);
    let online = || resolve(KeyUse::Request).map(|resolved| resolved.reader);
    // A preview that sends no request must not read a stored key.
    let preview_or_write = |mode: WriteMode| match mode {
        WriteMode::Preview => auth::target(&connection).map(PreviewOrWrite::Preview),
        WriteMode::Execute(proof) => online().map(|reader| PreviewOrWrite::Write(reader, proof)),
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
        Command::ApiList(NoArguments) => online()?.list_apis(),
        Command::ApiInfo(args) | Command::ApiSchemaInspect(args) => {
            online()?.get_api_info(&args.endpoint)
        }
        Command::ApiSchemaExport(args) => schema::export_api(&online()?, &args),
        Command::ApiCreate(args) => {
            let remote = preview_or_write(args.mode)?;
            Ok(schema::create(&remote, &args)?.finish(remote.target()))
        }
        Command::ApiUpdate(args) => {
            let reader = online()?;
            Ok(schema::update(&reader, &args)?.finish(reader.target()))
        }
        Command::ContentList(args) => content::list(&online()?, output, &args),
        Command::ContentGet(args) => content::get(&online()?, &args),
        Command::ContentDiff(args) => content::diff(&online()?, output, &args),
        Command::ContentCreate(args) => {
            let reader = online()?;
            Ok(content::create(&reader, &args)?.finish(reader.target()))
        }
        Command::ContentUpdate(args) => {
            let reader = online()?;
            Ok(content::update(&reader, &args)?.finish(reader.target()))
        }
        Command::ContentDelete(args) => {
            let remote = preview_or_write(args.mode)?;
            Ok(content::delete(&remote, &args)?.finish(remote.target()))
        }
        Command::ContentExport(args) => content::export(&online()?, output, &args),
        Command::ContentImport(args) => {
            let reader = online()?;
            Ok(content::import(&reader, output, &args)?.finish(reader.target()))
        }
        Command::ContentBulk(args) => {
            let reader = online()?;
            Ok(content::bulk(&reader, output, &args)?.finish(reader.target()))
        }
        Command::ContentMetaList(args) => content::meta_list(&online()?, &args),
        Command::ContentMetaGet(args) => online()?.get_content_meta(&args.endpoint, &args.id),
        Command::ContentStatusSet(args) => {
            let remote = preview_or_write(args.mode)?;
            Ok(content::set_status(&remote, &args)?.finish(remote.target()))
        }
        Command::ContentCreatedBySet(args) => {
            let remote = preview_or_write(args.mode)?;
            Ok(content::set_created_by(&remote, &args)?.finish(remote.target()))
        }
        Command::ContentPull(args) => content::pull(&online()?, output, &args),
        Command::ContentVerify(args) => content::verify(&online()?, &args),
        Command::ContentSyncStatus(args) => content::sync_status(&online()?, &args),
        Command::ContentPush(args) => {
            let reader = online()?;
            Ok(content::push(&reader, output, &args)?.finish(reader.target()))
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
        Command::MediaList(args) => media::list(&online()?, &args),
        Command::MediaUnused(args) => analysis::media_unused(&online()?, &args),
        Command::MediaUpload(args) => {
            let remote = preview_or_write(args.mode)?;
            Ok(media::upload(&remote, &args)?.finish(remote.target()))
        }
        Command::MediaDelete(args) => {
            let remote = preview_or_write(args.mode)?;
            Ok(media::delete(&remote, &args)?.finish(remote.target()))
        }
        Command::MemberGet(args) => member::get(&online()?, &args),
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
        Command::Spec(args) => discovery::spec(&args),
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
