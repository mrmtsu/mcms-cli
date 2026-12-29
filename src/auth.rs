//! Which service a command talks to and with which API key.
mod config;

use crate::{
    Error, Output, Result,
    args::{
        Arguments, ConnectionOptions, Matches, OutputOptions, TransportOptions, flag, required,
    },
    client::Reader,
    credentials, env,
};
use clap::Arg;
pub(crate) use config::Config;
use config::{Profile, path};
use serde::Serialize;
use serde_json::json;
use std::{
    fmt,
    io::{IsTerminal, Read},
    path::PathBuf,
};

/// The name of a microCMS service, the first label of its host name. It
/// decides which service receives a request, so it exists only in checked,
/// lowercase form.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct ServiceDomain(String);

impl ServiceDomain {
    fn parse(value: &str) -> Result<Self> {
        let name = value.to_lowercase();
        if !valid_name(&name, 63, b"-") {
            return Err(Error::invalid(
                "Invalid service domain format. Expected lowercase letters, numbers, hyphens, max 63 chars, no leading/trailing hyphen.",
            ).details(json!({"provided":value})));
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServiceDomain {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where the API key was read from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeySource {
    Stdin,
    Prompt,
    Env,
    KeychainProfile,
    KeychainService,
}

impl KeySource {
    /// The source as reported in `apiKeySource`.
    fn category(self) -> &'static str {
        match self {
            Self::Stdin | Self::Prompt => "option",
            Self::Env => "env",
            Self::KeychainProfile | Self::KeychainService => "keychain",
        }
    }

    /// The source as reported in `apiKeySourceDetail`.
    fn detail(self) -> &'static str {
        match self {
            Self::Stdin => "stdin",
            Self::Prompt => "prompt",
            Self::Env => "env",
            Self::KeychainProfile => "keychain_profile",
            Self::KeychainService => "keychain_service",
        }
    }
}

/// An API key. It cannot be printed, serialized or copied. `expose` is the
/// only way to its text, for the request header and the credential store.
pub(crate) struct ApiKey {
    secret: String,
    source: KeySource,
}

impl ApiKey {
    pub fn expose(&self) -> &str {
        &self.secret
    }

    /// Whether the key was saved by `auth login`. A saved key belongs to a
    /// real service and is never sent to a local test server.
    pub fn is_saved(&self) -> bool {
        match self.source {
            KeySource::KeychainProfile | KeySource::KeychainService => true,
            KeySource::Stdin | KeySource::Prompt | KeySource::Env => false,
        }
    }
}

/// The key's source as reported in `apiKeySource` and `apiKeySourceDetail`.
fn key_source(key: Option<&ApiKey>) -> (&'static str, &'static str) {
    key.map_or(("none", "none"), |key| {
        (key.source.category(), key.source.detail())
    })
}

/// The profile and service that a command works on, and where each was
/// named. It holds no key, so a command that receives only a `Target`
/// cannot send a request.
pub(crate) struct Target {
    pub profile: Option<String>,
    profile_source: &'static str,
    pub service_domain: Option<ServiceDomain>,
    service_source: &'static str,
}

/// A connection together with the saved configuration it was resolved from.
pub(crate) struct Resolved {
    pub reader: Reader,
    pub config: Config,
}

/// What a command needs the API key for.
#[derive(Clone, Copy)]
pub(crate) enum KeyUse {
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

/// The saved configuration, for commands that only edit profiles.
pub(crate) fn profiles() -> Result<Config> {
    Config::read()
}

/// Chooses the profile and service. Options win over the environment, which
/// wins over the saved configuration. `login` may name a profile that does
/// not exist yet.
fn select(options: &ConnectionOptions, login: bool) -> Result<(Target, Config)> {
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
            binding = Some(ServiceDomain::parse(&profile.service_domain)?);
        } else if !login {
            return Err(Error::invalid(format!(
                "Profile not found: {name}. Run microcms auth profile list or auth login --profile {name}."
            )));
        }
    }
    let (domain, service_source) = choose([
        ("option", explicit_domain),
        ("env", domain_env),
        ("profile", binding.as_ref().map(ServiceDomain::to_string)),
        (
            "config",
            config.service_domain.clone().filter(|_| profile.is_none()),
        ),
    ]);
    let service_domain = match domain {
        Some(name) => {
            let name = ServiceDomain::parse(&name)?;
            if binding.as_ref().is_some_and(|bound| *bound != name) {
                return Err(Error::invalid(
                    "The selected profile belongs to a different service. Check --profile, --service-domain and MICROCMS_SERVICE_DOMAIN.",
                ));
            }
            Some(name)
        }
        None => None,
    };
    let target = Target {
        profile,
        profile_source,
        service_domain,
        service_source,
    };
    Ok((target, config))
}

/// The profile and service for a preview that sends no request. No key is
/// read, neither from standard input nor from the credential store.
pub(crate) fn target(options: &ConnectionOptions) -> Result<Target> {
    select(options, false).map(|(target, _)| target)
}

/// The profile, service and API key for a command that sends requests or
/// saves a key.
pub(crate) fn resolve(
    options: &ConnectionOptions,
    transport: TransportOptions,
    output: &OutputOptions,
    key: KeyUse,
) -> Result<Resolved> {
    let login = match key {
        KeyUse::Request => false,
        KeyUse::Login { .. } => true,
    };
    let (target, config) = select(options, login)?;
    let diagnostics = output.diagnostics();
    let key = if options.api_key_stdin {
        if std::io::stdin().is_terminal() {
            return Err(Error::invalid(
                "--api-key-stdin requires piped stdin input (TTY is not supported)",
            ));
        }
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        let secret = clean(Some(&buf)).ok_or_else(|| {
            Error::invalid("--api-key-stdin was specified but stdin did not contain an API key")
        })?;
        Some(ApiKey {
            secret,
            source: KeySource::Stdin,
        })
    } else if let KeyUse::Login { prompt: true } = key {
        if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            return Err(Error::invalid("--prompt requires an interactive TTY"));
        }
        let typed = rpassword::prompt_password("API key: ")
            .map_err(|_| Error::invalid("Failed to read API key from prompt"))?;
        let secret = clean(Some(&typed)).ok_or_else(|| Error::invalid("No API key was entered"))?;
        Some(ApiKey {
            secret,
            source: KeySource::Prompt,
        })
    } else if let Some(secret) = env("MICROCMS_API_KEY") {
        Some(ApiKey {
            secret,
            source: KeySource::Env,
        })
    } else {
        match key {
            KeyUse::Request => saved_key(&config, &target, diagnostics),
            KeyUse::Login { .. } => None,
        }
    };
    if key
        .as_ref()
        .is_some_and(|key| key.secret.contains(['\r', '\n', '\0']))
    {
        return Err(Error::invalid("API keys must be a single line."));
    }
    Ok(Resolved {
        reader: Reader::new(target, key, transport, diagnostics),
        config,
    })
}

/// A profile created by `auth login --profile` has its own key. Without a
/// profile the key belongs to the service.
fn saved_key(config: &Config, target: &Target, diagnostics: bool) -> Option<ApiKey> {
    let (account, source) = match (&target.profile, &target.service_domain) {
        (Some(p), _) if config.profiles[p].use_profile_key => {
            (format!("profile:{p}"), KeySource::KeychainProfile)
        }
        (None, Some(d)) => (format!("service:{d}"), KeySource::KeychainService),
        _ => return None,
    };
    let secret = credentials::read(&account, diagnostics)?;
    Some(ApiKey { secret, source })
}

pub(crate) fn doctor(resolved: &Resolved) -> Output {
    let Resolved { reader, config } = resolved;
    let target = reader.target();
    let (source, detail) = key_source(reader.key());
    let mut warnings = vec![];
    let mut tips = vec![];
    if target.service_domain.is_none() {
        warnings.push("Service domain is not resolved.");
        tips.push("Set --service-domain, MICROCMS_SERVICE_DOMAIN, or configure a profile.");
    }
    if reader.key().is_none() {
        warnings.push("API key is not resolved.");
        tips.push("Use auth login, MICROCMS_API_KEY, --api-key-stdin, or --prompt.");
    }
    if !credentials::available() {
        warnings.push("OS keychain is unavailable. Stored keys cannot be read or saved.");
        tips.push("Enable the OS credential store (on Linux install secret-tool), or pass the key via --api-key-stdin.");
    }
    Output::new(
        json!({"resolved":{"profile":{"value":target.profile,"source":target.profile_source},"serviceDomain":{"value":target.service_domain,"source":target.service_source},"apiKey":{"available":reader.key().is_some(),"source":source,"sourceDetail":detail}},
    "keychain":{"available":credentials::available()},
    "config":{"path":path(),"defaultProfile":config.default_profile,"profileCount":config.profiles.len(),
    "hasServiceDomain":config.service_domain.is_some()},"warnings":warnings,"recommendations":tips}),
    )
}

pub(crate) fn status(reader: &Reader) -> Output {
    let target = reader.target();
    let (source, detail) = key_source(reader.key());
    Output::new(
        json!({"profile":target.profile,"serviceDomain":target.service_domain,
            "apiKeyAvailable":reader.key().is_some(),"apiKeySource":source,
            "apiKeySourceDetail":detail,"keychainAvailable":credentials::available()}),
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
        reader,
        config: mut cfg,
    } = resolved;
    let target = reader.target();
    let domain = target
        .service_domain
        .as_ref()
        .ok_or_else(|| Error::invalid("Specify a service with --service-domain."))?;
    let key = reader.key().ok_or_else(|| {
        Error::invalid("Provide a new API key via --prompt, --api-key-stdin or MICROCMS_API_KEY.")
    })?;
    let account = if let Some(p) = &target.profile {
        cfg.profiles
            .entry(p.clone())
            .or_insert_with(|| Profile::new(domain.to_string()))
            .use_profile_key = true;
        format!("profile:{p}")
    } else {
        cfg.service_domain = Some(domain.to_string());
        format!("service:{domain}")
    };
    if path().is_symlink() || path().parent().is_some_and(|p| p.is_symlink()) {
        return Err(Error::invalid(
            "Refusing login through a symbolic link in the config path.",
        ));
    }
    if !credentials::save(&account, key.expose()) {
        return Err(Error::credentials(
            "Could not save the API key. Check the OS credential store or supply MICROCMS_API_KEY for this session.",
        ));
    }
    cfg.save().map_err(|_| Error::io("The key was stored but the configuration could not be saved. Check config permissions, then run auth status."))?;
    Ok(Output::new(
        json!({"profile":target.profile,"serviceDomain":domain,"apiKeyStored":true}),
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
    let domain = ServiceDomain::parse(args.service_domain.trim())?;
    cfg.profiles
        .insert(n.to_owned(), Profile::new(domain.to_string()));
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
