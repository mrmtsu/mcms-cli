//! Which service a command talks to and with which API key.
mod config;

use crate::{
    Error, Output, Result,
    args::{
        Arguments, ConnectionOptions, Matches, OutputOptions, TransportOptions, flag, required,
    },
    credentials, env,
};
use clap::Arg;
pub(crate) use config::Config;
use config::{Profile, path};
use serde_json::json;
use std::{
    io::{IsTerminal, Read},
    path::PathBuf,
};

/// Where the API key was read from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeySource {
    None,
    Stdin,
    Prompt,
    Env,
    KeychainProfile,
    KeychainService,
}

impl KeySource {
    /// The source as reported in `apiKeySource`.
    pub fn category(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Stdin | Self::Prompt => "option",
            Self::Env => "env",
            Self::KeychainProfile | Self::KeychainService => "keychain",
        }
    }

    /// The source as reported in `apiKeySourceDetail`.
    pub fn detail(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Stdin => "stdin",
            Self::Prompt => "prompt",
            Self::Env => "env",
            Self::KeychainProfile => "keychain_profile",
            Self::KeychainService => "keychain_service",
        }
    }

    /// Whether the key was saved by `auth login`. A saved key belongs to a
    /// real service and is never sent to a local test server.
    pub fn is_saved(self) -> bool {
        match self {
            Self::KeychainProfile | Self::KeychainService => true,
            Self::None | Self::Stdin | Self::Prompt | Self::Env => false,
        }
    }
}

/// The resolved service and credentials, with the limits for each request.
pub(crate) struct Session {
    pub profile: Option<String>,
    pub profile_source: &'static str,
    pub service_domain: Option<String>,
    pub service_source: &'static str,
    pub api_key: Option<String>,
    pub key_source: KeySource,
    pub transport: TransportOptions,
    /// Whether retry and credential-store notes may go to standard error.
    pub diagnostics: bool,
}

pub(crate) struct Resolved {
    pub session: Session,
    pub config: Config,
}

/// What a command needs the API key for.
pub(crate) enum KeyUse {
    /// Nothing: the command sends no request, so no key is read.
    None,
    /// Requests to microCMS.
    Request,
    /// Saving a new key. A key that is already saved does not count.
    Login { prompt: bool },
}

pub(crate) fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}
fn clean(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn choose<const N: usize>(
    choices: [(&'static str, Option<String>); N],
) -> (Option<String>, &'static str) {
    choices
        .into_iter()
        .find(|(_, s)| s.is_some())
        .map_or((None, "none"), |(source, v)| (v, source))
}
fn valid_name(name: &str, max_len: usize, extra: &[u8]) -> bool {
    name.len() <= max_len
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || extra.contains(&b))
}

fn check_profile(name: &str) -> Result<()> {
    if !valid_name(name, 64, b"-._") {
        return Err(Error::invalid(
            "Invalid profile name format. Use letters, numbers, dot, underscore, hyphen (1-64 chars).",
        ).details(json!({"provided":name})));
    }
    Ok(())
}

fn service_domain(value: &str) -> Result<String> {
    let name = value.to_lowercase();
    if !valid_name(&name, 63, b"-") {
        return Err(Error::invalid(
            "Invalid service domain format. Expected lowercase letters, numbers, hyphens, max 63 chars, no leading/trailing hyphen.",
        ).details(json!({"provided":value})));
    }
    Ok(name)
}
/// The saved configuration, for commands that only edit profiles.
pub(crate) fn profiles() -> Result<Config> {
    Config::read()
}

/// Combines options, environment and saved configuration. Options win over
/// the environment, which wins over the configuration.
pub(crate) fn resolve(
    options: &ConnectionOptions,
    transport: TransportOptions,
    output: &OutputOptions,
    key: KeyUse,
) -> Result<Resolved> {
    let config = Config::read()?;
    let explicit_domain = clean(options.service_domain.as_deref());
    let domain_env = env("MICROCMS_SERVICE_DOMAIN");
    let implicit_profile = if explicit_domain.is_none() && domain_env.is_none() {
        config.default_profile.clone()
    } else {
        None
    };
    let (profile, profile_source) = choose([
        ("option", clean(options.profile.as_deref())),
        ("env", env("MICROCMS_PROFILE")),
        ("config", implicit_profile),
    ]);

    let mut binding = None;
    if let Some(name) = &profile {
        check_profile(name)?;
        if let Some(profile) = config.profiles.get(name) {
            binding = Some(service_domain(&profile.service_domain)?);
        } else {
            match key {
                // Login creates the profile.
                KeyUse::Login { .. } => {}
                KeyUse::None | KeyUse::Request => {
                    return Err(Error::invalid(format!(
                        "Profile not found: {name}. Run microcms auth profile list or auth login --profile {name}."
                    )));
                }
            }
        }
    }
    let (mut domain, service_source) = choose([
        ("option", explicit_domain),
        ("env", domain_env),
        ("profile", binding.clone()),
        (
            "config",
            config.service_domain.clone().filter(|_| profile.is_none()),
        ),
    ]);
    if let Some(name) = &domain {
        let name = service_domain(name)?;
        if binding.as_ref().is_some_and(|bound| *bound != name) {
            return Err(Error::invalid(
                "The selected profile belongs to a different service. Check --profile, --service-domain and MICROCMS_SERVICE_DOMAIN.",
            ));
        }
        domain = Some(name);
    }
    let diagnostics = output.diagnostics();
    let (api_key, key_source) = match key {
        KeyUse::None => (None, KeySource::None),
        KeyUse::Request | KeyUse::Login { .. } if options.api_key_stdin => {
            if std::io::stdin().is_terminal() {
                return Err(Error::invalid(
                    "--api-key-stdin requires piped stdin input (TTY is not supported)",
                ));
            }
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf)?;
            let k = clean(Some(&buf)).ok_or_else(|| {
                Error::invalid("--api-key-stdin was specified but stdin did not contain an API key")
            })?;
            (Some(k), KeySource::Stdin)
        }
        KeyUse::Login { prompt: true } => {
            if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                return Err(Error::invalid("--prompt requires an interactive TTY"));
            }
            let k = rpassword::prompt_password("API key: ")
                .map_err(|_| Error::invalid("Failed to read API key from prompt"))?;
            (
                Some(clean(Some(&k)).ok_or_else(|| Error::invalid("No API key was entered"))?),
                KeySource::Prompt,
            )
        }
        KeyUse::Request | KeyUse::Login { prompt: false } => {
            if let Some(k) = env("MICROCMS_API_KEY") {
                (Some(k), KeySource::Env)
            } else {
                match key {
                    KeyUse::Request => saved_key(&config, &profile, &domain, diagnostics),
                    KeyUse::None | KeyUse::Login { .. } => (None, KeySource::None),
                }
            }
        }
    };
    if api_key
        .as_deref()
        .is_some_and(|k| k.contains(['\r', '\n', '\0']))
    {
        return Err(Error::invalid("API keys must be a single line."));
    }
    Ok(Resolved {
        session: Session {
            profile,
            profile_source,
            service_domain: domain,
            service_source,
            api_key,
            key_source,
            transport,
            diagnostics,
        },
        config,
    })
}

/// A profile created by `auth login --profile` has its own key. Without a
/// profile the key belongs to the service.
fn saved_key(
    config: &Config,
    profile: &Option<String>,
    domain: &Option<String>,
    diagnostics: bool,
) -> (Option<String>, KeySource) {
    let account = match (profile, domain) {
        (Some(p), _) if config.profiles[p].use_profile_key => {
            Some((format!("profile:{p}"), KeySource::KeychainProfile))
        }
        (None, Some(d)) => Some((format!("service:{d}"), KeySource::KeychainService)),
        _ => None,
    };
    account
        .and_then(|(account, source)| {
            credentials::read(&account, diagnostics).map(|key| (Some(key), source))
        })
        .unwrap_or((None, KeySource::None))
}

pub(crate) fn doctor(resolved: &Resolved) -> Output {
    let Resolved { session, config } = resolved;
    let mut warnings = vec![];
    let mut tips = vec![];
    if session.service_domain.is_none() {
        warnings.push("Service domain is not resolved.");
        tips.push("Set --service-domain, MICROCMS_SERVICE_DOMAIN, or configure a profile.");
    }
    if session.api_key.is_none() {
        warnings.push("API key is not resolved.");
        tips.push("Use auth login, MICROCMS_API_KEY, --api-key-stdin, or --prompt.");
    }
    if !credentials::available() {
        warnings.push("OS keychain is unavailable. Stored keys cannot be read or saved.");
        tips.push("Enable the OS credential store (on Linux install secret-tool), or pass the key via --api-key-stdin.");
    }
    Output::new(
        json!({"resolved":{"profile":{"value":session.profile,"source":session.profile_source},"serviceDomain":{"value":session.service_domain,"source":session.service_source},"apiKey":{"available":session.api_key.is_some(),"source":session.key_source.category(),"sourceDetail":session.key_source.detail()}},
    "keychain":{"available":credentials::available()},
    "config":{"path":path(),"defaultProfile":config.default_profile,"profileCount":config.profiles.len(),
    "hasServiceDomain":config.service_domain.is_some()},"warnings":warnings,"recommendations":tips}),
    )
}

pub(crate) fn status(session: &Session) -> Output {
    Output::new(
        json!({"profile":session.profile,"serviceDomain":session.service_domain,
            "apiKeyAvailable":session.api_key.is_some(),"apiKeySource":session.key_source.category(),
            "apiKeySourceDetail":session.key_source.detail(),"keychainAvailable":credentials::available()}),
    )
}

pub(crate) struct Login {
    pub prompt: bool,
}

impl Arguments for Login {
    const EXAMPLE: Option<&'static str> =
        Some("microcms auth login --service-domain example --prompt");

    fn define() -> Vec<Arg> {
        vec![
            flag("prompt", "Read the API key interactively without echo")
                .conflicts_with("api-key-stdin"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            prompt: m.flag("prompt"),
        })
    }
}

pub(crate) fn login(resolved: Resolved) -> Result<Output> {
    let Resolved {
        session,
        config: mut cfg,
    } = resolved;
    let domain = session
        .service_domain
        .as_ref()
        .ok_or_else(|| Error::invalid("Specify a service with --service-domain."))?;
    let key = session.api_key.as_deref().ok_or_else(|| {
        Error::invalid("Provide a new API key via --prompt, --api-key-stdin or MICROCMS_API_KEY.")
    })?;
    let account = if let Some(p) = &session.profile {
        cfg.profiles
            .entry(p.clone())
            .or_insert_with(|| Profile::new(domain.clone()))
            .use_profile_key = true;
        format!("profile:{p}")
    } else {
        cfg.service_domain = Some(domain.clone());
        format!("service:{domain}")
    };
    if path().is_symlink() || path().parent().is_some_and(|p| p.is_symlink()) {
        return Err(Error::invalid(
            "Refusing login through a symbolic link in the config path.",
        ));
    }
    if !credentials::save(&account, key) {
        return Err(Error::credentials(
            "Could not save the API key. Check the OS credential store or supply MICROCMS_API_KEY for this session.",
        ));
    }
    cfg.save().map_err(|_| Error::io("The key was stored but the configuration could not be saved. Check config permissions, then run auth status."))?;
    Ok(Output::new(
        json!({"profile":session.profile,"serviceDomain":domain,"apiKeyStored":true}),
    ))
}

pub(crate) fn profile_list(cfg: &Config) -> Output {
    let profiles:Vec<_>=cfg.profiles.iter().map(|(n,d)|json!({"name":n,"serviceDomain":d.service_domain,"isDefault":cfg.default_profile.as_ref()==Some(n)})).collect();
    Output::new(json!({"defaultProfile":cfg.default_profile,"profiles":profiles}))
}

fn profile_name() -> Arg {
    required("name", "Profile name")
}

pub(crate) struct ProfileAdd {
    pub name: String,
    pub set_default: bool,
    pub service_domain: String,
}

impl Arguments for ProfileAdd {
    const EXAMPLE: Option<&'static str> =
        Some("microcms auth profile add staging --service-domain example");
    const REQUIRED_GLOBAL: Option<&'static str> = Some("service-domain");

    fn define() -> Vec<Arg> {
        vec![
            profile_name(),
            flag("set-default", "Use this profile by default"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            name: m.required("name"),
            set_default: m.flag("set-default"),
            service_domain: m.required("service-domain"),
        })
    }
}

pub(crate) fn profile_add(mut cfg: Config, args: &ProfileAdd) -> Result<Output> {
    let n = args.name.trim();
    check_profile(n)?;
    if cfg.profiles.contains_key(n) {
        return Err(Error::invalid(format!(
            "Profile {n} already exists. Choose a new name."
        )));
    }
    let domain = service_domain(args.service_domain.trim())?;
    cfg.profiles
        .insert(n.to_owned(), Profile::new(domain.clone()));
    if args.set_default {
        cfg.default_profile = Some(n.to_owned());
    }
    let data = json!({"profile":n,"serviceDomain":domain,"defaultProfile":cfg.default_profile});
    cfg.save()?;
    Ok(Output::new(data))
}

/// The profile named by `auth profile use` or `auth profile remove`.
pub(crate) struct ProfileName {
    pub name: String,
}

impl Arguments for ProfileName {
    fn define() -> Vec<Arg> {
        vec![profile_name()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            name: m.required("name"),
        })
    }
}

fn existing<'a>(cfg: &Config, args: &'a ProfileName) -> Result<&'a str> {
    let n = args.name.trim();
    check_profile(n)?;
    if !cfg.profiles.contains_key(n) {
        return Err(Error::invalid(format!("Profile not found: {n}")));
    }
    Ok(n)
}

pub(crate) fn profile_use(mut cfg: Config, args: &ProfileName) -> Result<Output> {
    let n = existing(&cfg, args)?;
    cfg.default_profile = Some(n.to_owned());
    cfg.save()?;
    Ok(Output::new(json!({"defaultProfile":n})))
}

pub(crate) fn profile_remove(mut cfg: Config, args: &ProfileName) -> Result<Output> {
    let n = existing(&cfg, args)?;
    cfg.profiles.remove(n);
    if cfg.default_profile.as_deref() == Some(n) {
        cfg.default_profile = None;
    }
    cfg.save()?;
    Ok(Output::new(json!({"removed":n,"credentialDeleted":false})))
}
