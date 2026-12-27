//! Shared runtime for the standalone CLI and the skill generator.
//! Errors preserve two independent detail sets and structured recovery for partial writes.
#![allow(clippy::result_large_err)]
mod analysis;
mod args;
mod auth;
mod client;
mod content;
mod credentials;
mod discovery;
mod documents;
mod error;
mod js_json;
mod mock;
mod output;
mod schema;

pub use discovery::skill;
pub use error::Error;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::LazyLock};
pub type Result<T> = std::result::Result<T, Error>;

static CATALOG: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/commands.json")).expect("invalid command catalog")
});
static POLICIES: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/policies.json"))
        .expect("invalid operation policies")
});

#[derive(Default)]
pub struct Ctx {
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
    pub config: Value,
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
pub struct Output {
    pub data: Value,
    pub request_id: Option<String>,
    pub exit_code: i32,
}
impl Output {
    pub fn new(data: Value) -> Self {
        Self::with_id(data, None)
    }
    pub fn with_id(data: Value, request_id: Option<String>) -> Self {
        Self {
            data,
            request_id,
            exit_code: 0,
        }
    }
    pub fn exit(mut self, code: i32) -> Self {
        self.exit_code = code;
        self
    }
}

pub fn confirm(operation: &str, mut data: Value) -> Value {
    let p = &POLICIES[operation];
    data["requiresConfirmation"] = json!(p["requiresConfirmation"].as_bool().unwrap_or(false));
    data["riskLevel"] = json!(p["riskLevel"].as_str().unwrap_or("low"));
    data["confirmationReason"] = p["reason"].clone();
    data
}

pub fn integer(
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

thread_local! {
    static CLOCK: std::cell::Cell<fn()->jiff::Timestamp> = const { std::cell::Cell::new(jiff::Timestamp::now) };
}
pub fn now() -> String {
    format!("{:.3}", CLOCK.get()())
}
pub fn locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    static ORDER: LazyLock<icu_collator::CollatorBorrowed<'static>> = LazyLock::new(|| {
        icu_collator::Collator::try_new(icu_locale::locale!("en").into(), Default::default())
            .unwrap()
    });
    ORDER.compare(a, b)
}
pub fn read_json(path: &str) -> Result<Value> {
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
fn dispatch(ctx: &Ctx) -> Result<Output> {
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
/// Run with a deterministic clock for reproducible offline analysis. This
/// dependency is never resolved from an environment variable or CLI flag.
pub fn run_with_clock(argv: Vec<String>, clock: fn() -> jiff::Timestamp) -> i32 {
    let previous = CLOCK.replace(clock);
    let result = run(argv);
    CLOCK.set(previous);
    result
}

/// Reject invalid arguments before parsing credentials. The panic from
/// std::env::args() would include the offending bytes, possibly a key.
pub fn run_os(argv: Vec<std::ffi::OsString>) -> i32 {
    let json = argv.iter().any(|s| s == "--json");
    match argv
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
    }
}

pub fn run(argv: Vec<String>) -> i32 {
    let mut ctx = Ctx {
        json: argv.iter().any(|a| a == "--json"),
        verbose: argv.iter().any(|a| a == "--verbose"),
        ..Default::default()
    };
    match args::parse(&mut ctx, &argv) {
        Ok(Some(status)) => return status,
        Err(err) => return output::failure(&ctx, err),
        Ok(None) => {}
    }
    match auth::resolve(&mut ctx).and_then(|_| dispatch(&ctx)) {
        Ok(out) => {
            output::success(&ctx, &out);
            out.exit_code
        }
        Err(err) => output::failure(&ctx, err),
    }
}
