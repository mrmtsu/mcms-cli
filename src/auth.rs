mod config;

use crate::{Ctx, Error, Output, Result, client, credentials, env, schema};
pub(crate) use config::Config;
use config::{Profile, path};
use serde_json::{Value, json};
use std::{
    fs,
    io::{IsTerminal, Read, Write},
    path::PathBuf,
};
fn home() -> PathBuf {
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
pub fn resolve(ctx: &mut Ctx) -> Result<()> {
    if matches!(
        ctx.path.as_str(),
        "spec"
            | "search"
            | "docs list"
            | "docs get"
            | "task list"
            | "task suggest"
            | "task guide"
            | "completion install"
            | "completion uninstall"
            | "completion generate"
            | "content snapshot diff"
    ) || ctx.has("snapshot")
        || (ctx.has("schema") && ctx.path != "types sync")
        || (!ctx.has("execute")
            && matches!(
                ctx.path.as_str(),
                "api create"
                    | "media upload"
                    | "media delete"
                    | "content delete"
                    | "content status set"
                    | "content created-by set"
            ))
    {
        return Ok(());
    }
    ctx.config = Config::read()?;
    if ctx.path.starts_with("auth profile ") {
        return Ok(());
    }

    let explicit_domain = clean(ctx.get("service-domain"));
    let domain_env = env("MICROCMS_SERVICE_DOMAIN");
    let implicit_profile = if explicit_domain.is_none() && domain_env.is_none() {
        ctx.config.default_profile.clone()
    } else {
        None
    };
    (ctx.profile, ctx.profile_source) = choose([
        ("option", clean(ctx.get("profile"))),
        ("env", env("MICROCMS_PROFILE")),
        ("config", implicit_profile),
    ]);

    let login = ctx.path == "auth login";
    let mut binding = None;
    if let Some(name) = &ctx.profile {
        check_profile(name)?;
        if let Some(profile) = ctx.config.profiles.get(name) {
            binding = Some(service_domain(&profile.service_domain)?);
        } else if !login {
            return Err(Error::invalid(format!(
                "Profile not found: {name}. Run microcms auth profile list or auth login --profile {name}."
            )));
        }
    }
    (ctx.service_domain, ctx.service_source) = choose([
        ("option", explicit_domain),
        ("env", domain_env),
        ("profile", binding.clone()),
        (
            "config",
            ctx.config
                .service_domain
                .clone()
                .filter(|_| ctx.profile.is_none()),
        ),
    ]);
    if let Some(domain) = &ctx.service_domain {
        let domain = service_domain(domain)?;
        if binding.as_ref().is_some_and(|bound| *bound != domain) {
            return Err(Error::invalid(
                "The selected profile belongs to a different service. Check --profile, --service-domain and MICROCMS_SERVICE_DOMAIN.",
            ));
        }
        ctx.service_domain = Some(domain);
    }
    let (key, source) = if ctx.has("api-key-stdin") {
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
        (Some(k), "stdin")
    } else if ctx.has("prompt") {
        if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            return Err(Error::invalid("--prompt requires an interactive TTY"));
        }
        let k = rpassword::prompt_password("API key: ")
            .map_err(|_| Error::invalid("Failed to read API key from prompt"))?;
        (
            Some(clean(Some(&k)).ok_or_else(|| Error::invalid("No API key was entered"))?),
            "prompt",
        )
    } else if let Some(k) = env("MICROCMS_API_KEY") {
        (Some(k), "env")
    } else if login {
        (None, "none")
    } else {
        let account = match (&ctx.profile, &ctx.service_domain) {
            (Some(p), _) if ctx.config.profiles[p].use_profile_key => {
                Some((format!("profile:{p}"), "keychain_profile"))
            }
            (None, Some(d)) => Some((format!("service:{d}"), "keychain_service")),
            _ => None,
        };
        account
            .and_then(|(account, source)| {
                credentials::read(&account, ctx.verbose && !ctx.json).map(|key| (Some(key), source))
            })
            .unwrap_or((None, "none"))
    };
    if key
        .as_deref()
        .is_some_and(|k| k.contains(['\r', '\n', '\0']))
    {
        return Err(Error::invalid("API keys must be a single line."));
    }
    ctx.key_detail = source;
    ctx.key_source = match source {
        "prompt" | "stdin" => "option",
        "keychain_profile" | "keychain_service" => "keychain",
        _ => source,
    };
    ctx.api_key = key;
    Ok(())
}
fn doctor(ctx: &Ctx) -> Value {
    let mut warnings = vec![];
    let mut tips = vec![];
    if ctx.service_domain.is_none() {
        warnings.push("Service domain is not resolved.");
        tips.push("Set --service-domain, MICROCMS_SERVICE_DOMAIN, or configure a profile.");
    }
    if ctx.api_key.is_none() {
        warnings.push("API key is not resolved.");
        tips.push("Use auth login, MICROCMS_API_KEY, --api-key-stdin, or --prompt.");
    }
    if !credentials::available() {
        warnings.push("OS keychain is unavailable. Stored keys cannot be read or saved.");
        tips.push("Enable the OS credential store (on Linux install secret-tool), or pass the key via --api-key-stdin.");
    }
    json!({"resolved":{"profile":{"value":ctx.profile,"source":ctx.profile_source},"serviceDomain":{"value":ctx.service_domain,"source":ctx.service_source},"apiKey":{"available":ctx.api_key.is_some(),"source":ctx.key_source,"sourceDetail":ctx.key_detail}},
    "keychain":{"available":credentials::available()},
    "config":{"path":path(),"defaultProfile":ctx.config.default_profile,"profileCount":ctx.config.profiles.len(),
    "hasServiceDomain":ctx.config.service_domain.is_some()},"warnings":warnings,"recommendations":tips})
}

pub fn run(ctx: &mut Ctx) -> Result<Output> {
    if ctx.path == "config doctor" {
        return Ok(Output::new(doctor(ctx)));
    }
    let mut cfg = std::mem::take(&mut ctx.config);
    let data = match ctx.path.as_str() {
        "auth status" => json!({"profile":ctx.profile,"serviceDomain":ctx.service_domain,
            "apiKeyAvailable":ctx.api_key.is_some(),"apiKeySource":ctx.key_source,
            "apiKeySourceDetail":ctx.key_detail,"keychainAvailable":credentials::available()}),
        "auth login" => {
            let domain = ctx
                .service_domain
                .as_ref()
                .ok_or_else(|| Error::invalid("Specify a service with --service-domain."))?;
            let key = ctx.api_key.as_deref().ok_or_else(|| {
                Error::invalid(
                    "Provide a new API key via --prompt, --api-key-stdin or MICROCMS_API_KEY.",
                )
            })?;
            let account = if let Some(p) = &ctx.profile {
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
                return Err(Error::new(
                    "AUTH_FAILED",
                    "Could not save the API key. Check the OS credential store or supply MICROCMS_API_KEY for this session.",
                    3,
                ));
            }
            cfg.save().map_err(|_| Error::new("IO_ERROR", "The key was stored but the configuration could not be saved. Check config permissions, then run auth status.",1))?;
            json!({"profile":ctx.profile,"serviceDomain":domain,"apiKeyStored":true})
        }
        "auth profile list" => {
            let profiles:Vec<_>=cfg.profiles.iter().map(|(n,d)|json!({"name":n,"serviceDomain":d.service_domain,"isDefault":cfg.default_profile.as_ref()==Some(n)})).collect();
            json!({"defaultProfile":cfg.default_profile,"profiles":profiles})
        }
        "auth profile add" | "auth profile remove" | "auth profile use" => {
            let n = ctx.args[0].trim();
            check_profile(n)?;
            let data = if ctx.path.ends_with("add") {
                if cfg.profiles.contains_key(n) {
                    return Err(Error::invalid(format!(
                        "Profile {n} already exists. Choose a new name."
                    )));
                }
                let domain = service_domain(ctx.get("service-domain").unwrap_or_default().trim())?;
                cfg.profiles
                    .insert(n.to_owned(), Profile::new(domain.clone()));
                if ctx.has("set-default") {
                    cfg.default_profile = Some(n.to_owned());
                }
                json!({"profile":n,"serviceDomain":domain,"defaultProfile":cfg.default_profile})
            } else if !cfg.profiles.contains_key(n) {
                return Err(Error::invalid(format!("Profile not found: {n}")));
            } else if ctx.path.ends_with("use") {
                cfg.default_profile = Some(n.to_owned());
                json!({"defaultProfile":n})
            } else {
                cfg.profiles.remove(n);
                if cfg.default_profile.as_deref() == Some(n) {
                    cfg.default_profile = None;
                }
                json!({"removed":n,"credentialDeleted":false})
            };
            cfg.save()?;
            data
        }
        _ => completion(ctx)?,
    };
    Ok(Output::new(data))
}
fn completion(ctx: &Ctx) -> Result<Value> {
    use clap_complete::Shell;
    use sha2::{Digest, Sha256};

    if ctx.path == "completion endpoints" {
        let endpoints = schema::api_endpoints(&client::list_apis(ctx)?.data);
        return Ok(json!(endpoints));
    }
    let requested = ctx.args.first().and_then(|s| s.parse::<Shell>().ok());
    if ctx.path == "completion generate" {
        let shell = requested.ok_or_else(|| Error::invalid("Choose a shell with --help."))?;
        return Ok(json!(crate::args::completion(shell)));
    }
    let shells = [
        (
            Shell::Bash,
            ".local/share/bash-completion/completions/microcms",
            "source ~/.bashrc",
        ),
        (
            Shell::Zsh,
            ".zfunc/_microcms",
            "fpath=(~/.zfunc $fpath) && autoload -U compinit && compinit",
        ),
        (
            Shell::Fish,
            ".config/fish/completions/microcms.fish",
            "source ~/.config/fish/completions/microcms.fish",
        ),
    ];
    let install = ctx.path == "completion install";
    let mut removed = vec![];
    let selected = requested.or_else(Shell::from_env);
    // Preserve hand edits across upgrades. Keep #compdef first for zsh.
    const MARKER: &str = "\n# Installed by mcms-cli sha256=";
    let checksum = |body: &str| format!("{:x}\n", Sha256::digest(body.as_bytes()));
    for (shell, file, hint) in shells {
        if install && Some(shell) != selected {
            continue;
        }
        let file = home().join(file);
        let action = if install { "write" } else { "uninstall" };
        let existing = match fs::symlink_metadata(&file) {
            Ok(m) if !m.is_file() => {
                let reason = if m.is_symlink() {
                    "a symbolic link"
                } else {
                    "not a regular file"
                };
                return Err(Error::invalid(format!(
                    "Refusing to {action} completion because target is {reason}: {}",
                    file.display()
                )));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !install {
                    continue;
                }
                false
            }
            Err(e) => return Err(e.into()),
            Ok(_) => {
                let script = fs::read_to_string(&file)?;
                if script
                    .rsplit_once(MARKER)
                    .is_none_or(|(body, saved)| saved != checksum(body))
                {
                    return Err(Error::invalid(format!(
                        "Refusing to {action} a custom or modified completion. Move it first: {}",
                        file.display()
                    )));
                }
                true
            }
        };
        if install {
            let dir = file.parent().unwrap();
            fs::create_dir_all(dir)?;
            let mut temp = tempfile::NamedTempFile::new_in(dir)?;
            let script = crate::args::completion(shell);
            write!(temp, "{script}{MARKER}{}", checksum(&script))?;
            if existing {
                temp.persist(&file)
            } else {
                temp.persist_noclobber(&file)
            }
            .map_err(|e| e.error)?;
            return Ok(
                json!({"installed":true,"shell":shell.to_string(),"path":file,"reloadHint":hint}),
            );
        }
        removed.push(file);
    }
    if install {
        return Err(Error::invalid(
            "Choose bash, zsh or fish for completion install.",
        ));
    }
    for file in &removed {
        fs::remove_file(file)?;
    }
    Ok(json!({"uninstalled":true,"removed":removed}))
}
