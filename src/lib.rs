//! Shared runtime for the standalone CLI and the skill generator.
//! Errors preserve two independent detail sets and structured recovery for partial writes.
mod analysis;
mod args;
mod auth;
mod client;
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

pub use discovery::skill;
use error::{Error, Exit};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::LazyLock};
type Result<T> = std::result::Result<T, Error>;

static POLICIES: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/policies.json"))
        .expect("invalid operation policies")
});

#[derive(Default)]
struct Ctx {
    pub path: String,
    pub args: Vec<String>,
    pub options: HashMap<String, String>,
    pub json: bool,
    pub verbose: bool,
    pub profile: Option<String>,
    pub service_domain: Option<String>,
    pub api_key: Option<String>,
    pub profile_source: &'static str,
    pub service_source: &'static str,
    pub key_source: &'static str,
    pub key_detail: &'static str,
    pub timeout: u64,
    pub retry: u64,
    pub max_delay: u64,
    pub select: Vec<String>,
    pub config: auth::Config,
}
impl Ctx {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.options.get(key).map(String::as_str)
    }
    pub fn has(&self, key: &str) -> bool {
        self.options.contains_key(key)
    }
}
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

fn confirm(operation: &str, mut data: Value) -> Value {
    let p = &POLICIES[operation];
    data["requiresExecute"] = json!(!p.is_null());
    data["requiresConfirmation"] = json!(p["requiresConfirmation"].as_bool().unwrap_or(false));
    data["riskLevel"] = json!(p["riskLevel"].as_str().unwrap_or("low"));
    data["confirmationReason"] = p["reason"].clone();
    data
}

fn integer(
    name: &str,
    value: Option<&str>,
    min: Option<u64>,
    max: Option<u64>,
) -> Result<Option<u64>> {
    let Some(s) = value.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s.trim().bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = s.trim().parse::<u64>()
        && min.is_none_or(|m| n >= m)
        && max.is_none_or(|m| n <= m)
    {
        return Ok(Some(n));
    }
    let range = match (min, max) {
        (Some(l), Some(h)) => format!(" in range {l}-{h}"),
        (Some(l), _) => format!(" >= {l}"),
        (_, Some(h)) => format!(" <= {h}"),
        _ => String::new(),
    };
    Err(Error::invalid(format!(
        "Invalid {name}: {s}. Expected integer{range}."
    )))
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
fn dispatch(ctx: &mut Ctx) -> Result<Output> {
    match ctx.path.as_str() {
        "content doctor"
        | "content snapshot"
        | "content snapshot diff"
        | "content references"
        | "content merge-plan"
        | "content graph"
        | "media unused" => analysis::run(ctx),
        "spec" | "search" | "docs list" | "docs get" | "task list" | "task suggest"
        | "task guide" => discovery::run(ctx),
        "media list" | "media upload" | "media delete" | "member get" => client::run(ctx),
        path if path.starts_with("content ") => content::run(ctx),
        path if path.starts_with("auth ")
            || path.starts_with("config ")
            || path.starts_with("completion ") =>
        {
            auth::run(ctx)
        }
        _ => schema::run(ctx),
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
            &Ctx {
                json,
                ..Default::default()
            },
            Error::invalid("Arguments must be valid UTF-8."),
        ),
    };
    exit.code().into()
}

fn run(argv: Vec<String>) -> Exit {
    let mut ctx = Ctx::default();
    match args::parse(&mut ctx, &argv) {
        Ok(Some(status)) => return status,
        Err(err) => return output::failure(&ctx, err),
        Ok(None) => {}
    }
    match auth::resolve(&mut ctx).and_then(|_| dispatch(&mut ctx)) {
        Ok(mut out) => {
            if out.data["dryRun"] == true
                && POLICIES.get(ctx.path.replace(' ', ".")).is_some()
                && !ctx.has("execute")
            {
                out.data["serviceDomain"] = json!(ctx.service_domain);
                out.data["profile"] = json!(ctx.profile);
            }
            output::success(&ctx, &out)
        }
        Err(err) => output::failure(&ctx, err),
    }
}
