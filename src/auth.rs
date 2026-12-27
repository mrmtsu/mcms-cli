use crate::{Ctx, Error, Output, Result, client, credentials, env, integer, schema};
use serde_json::{Value, json};
use std::{
    fs,
    io::{IsTerminal, Read, Write},
    path::PathBuf,
};
fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}
fn path() -> PathBuf {
    std::env::var_os("MICROCMS_CLI_CONFIG_HOME")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"))
        .join("mcms-cli/config.json")
}
fn read() -> Result<Value> {
    let path = path();
    let data = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(_) => {
            return Err(
                Error::invalid(format!("Could not read config file: {}", path.display()))
                    .details(json!({"path":path})),
            );
        }
    };
    let raw: Value = serde_json::from_slice(&data).map_err(|_| {
        Error::invalid(format!("Config file is invalid JSON: {}", path.display()))
            .details(json!({"path":path}))
    })?;
    let mut conf = json!({});
    for field in ["serviceDomain", "defaultProfile"] {
        if raw[field].is_string() {
            conf[field] = raw[field].clone()
        }
    }
    if let Some(profiles) = raw["profiles"].as_object() {
        for (name, p) in profiles {
            if let Some(s) = p["serviceDomain"].as_str().filter(|s| !s.is_empty()) {
                conf["profiles"][name] = json!({"serviceDomain":s})
            }
        }
    }
    Ok(conf)
}
fn save(mut config: Value) -> Result<()> {
    let p = path();
    // The legacy reader reserved all three keys when reading an existing
    // file, even when some were undefined. A brand-new config instead used
    // the command's insertion order.
    if p.exists() {
        let mut ordered = json!({});
        for key in ["serviceDomain", "defaultProfile", "profiles"] {
            if let Some(value) = config.get_mut(key) {
                ordered[key] = value.take();
            }
        }
        config = ordered;
    }
    let mut dirs = fs::DirBuilder::new();
    let mut opts = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        dirs.mode(0o700);
        opts.mode(0o600);
    }
    dirs.recursive(true).create(p.parent().unwrap())?;
    let tmp = p.with_extension(format!("tmp.{}", std::process::id()));
    let mut out = opts.write(true).create_new(true).open(&tmp)?;
    let result = (|| -> Result<()> {
        out.write_all(&serde_json::to_vec_pretty(&config)?)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, &p)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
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
    let cfg = read()?;
    (ctx.profile, ctx.profile_source) = choose([
        ("option", clean(ctx.get("profile"))),
        ("env", env("MICROCMS_PROFILE")),
        ("config", clean(cfg["defaultProfile"].as_str())),
    ]);
    let mut from_profile = None;
    if let Some(profile) = &ctx.profile {
        check_profile(profile)?;
        from_profile = clean(cfg["profiles"][profile]["serviceDomain"].as_str());
    }
    (ctx.service_domain, ctx.service_source) = choose([
        ("option", clean(ctx.get("service-domain"))),
        ("env", env("MICROCMS_SERVICE_DOMAIN")),
        ("profile", from_profile),
        ("config", clean(cfg["serviceDomain"].as_str())),
    ]);
    if let Some(domain) = &ctx.service_domain {
        ctx.service_domain = Some(service_domain(domain)?)
    }
    ctx.config = cfg;
    let key = clean(ctx.get("api-key"));
    let piped = ctx.has("api-key-stdin");
    if ctx.has("prompt") && (key.is_some() || piped) {
        return Err(Error::invalid(
            "Use --prompt alone. It conflicts with --api-key and --api-key-stdin.",
        ));
    }
    if key.is_some() && piped {
        return Err(Error::invalid(
            "Use either --api-key or --api-key-stdin, not both",
        ));
    }
    let (key, source) = if key.is_some() {
        (key, "option")
    } else if piped {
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
    } else if let Some(p) = &ctx.profile
        && let Some(k) = credentials::read(&format!("profile:{p}"), ctx.verbose)
    {
        (Some(k), "keychain_profile")
    } else if let Some(d) = &ctx.service_domain
        && let Some(k) = credentials::read(&format!("service:{d}"), ctx.verbose)
    {
        (Some(k), "keychain_service")
    } else {
        (None, "none")
    };
    ctx.key_detail = source;
    ctx.key_source = match source {
        "prompt" | "stdin" => "option",
        "keychain_profile" | "keychain_service" => "keychain",
        _ => source,
    };
    ctx.api_key = key;
    let numeric = |k: &str, min, max| -> Result<u64> {
        integer(k, ctx.get(k), Some(min), Some(max))?.ok_or_else(|| {
            Error::invalid(format!(
                "Invalid {k}: . Expected integer in range {min}-{max}."
            ))
        })
    };
    (ctx.timeout, ctx.retry, ctx.max_delay) = (
        numeric("timeout", 1, 120000)?,
        numeric("retry", 0, 10)?,
        numeric("retry-max-delay", 100, 120000)?,
    );
    if ctx.has("plain") && ctx.has("table") {
        return Err(Error::invalid("Use either --plain or --table, not both"));
    }
    if ctx.has("json") && (ctx.has("plain") || ctx.has("table")) {
        return Err(Error::invalid(
            "--json cannot be combined with --plain or --table",
        ));
    }
    if let Some(fields) = ctx.get("select").filter(|f| !f.is_empty()) {
        ctx.select = fields
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect::<indexmap::IndexSet<_>>()
            .into_iter()
            .collect();
        if ctx.select.is_empty() {
            return Err(Error::invalid("--select requires at least one field name"));
        }
        if ctx.select.iter().any(|s| {
            !s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        }) {
            return Err(Error::invalid(
                "--select supports letters, numbers, dot, underscore, hyphen",
            ));
        }
    }
    // Fallback errors follow raw argv. Parsed options distinguish a literal
    // "--json" field name from the actual output flag.
    ctx.json = ctx.has("json");
    ctx.verbose = ctx.has("verbose");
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
    if ctx.key_detail == "option" {
        warnings
            .push("API key was passed via --api-key and may leak via shell history/process list.");
        tips.push("Prefer --api-key-stdin or auth login --prompt.");
    }
    if !credentials::available() {
        warnings.push("OS keychain is unavailable. Stored keys cannot be read or saved.");
        tips.push("Enable the OS credential store (on Linux install secret-tool), or pass the key via --api-key-stdin.");
    }
    json!({"resolved":{"profile":{"value":ctx.profile,"source":ctx.profile_source},"serviceDomain":{"value":ctx.service_domain,"source":ctx.service_source},"apiKey":{"available":ctx.api_key.is_some(),"source":ctx.key_source,"sourceDetail":ctx.key_detail}},
    "keychain":{"available":credentials::available()},"config":{"path":path(),"defaultProfile":ctx.config["defaultProfile"],"profileCount":ctx.config["profiles"].as_object().map_or(0,|p|p.len()),"hasLegacyServiceDomain":ctx.config["serviceDomain"].as_str().is_some_and(|s|!s.is_empty())},"warnings":warnings,"recommendations":tips})
}
pub fn run(ctx: &Ctx) -> Result<Output> {
    let mut cfg = ctx.config.clone();
    let available = credentials::available();
    let data = match ctx.path.as_str() {
        "auth status" => {
            json!({"profile":ctx.profile,"serviceDomain":ctx.service_domain,"apiKeyAvailable":ctx.api_key.is_some(),"apiKeySource":ctx.key_source,"apiKeySourceDetail":ctx.key_detail,"keychainAvailable":available})
        }
        "config doctor" => doctor(ctx),
        "auth login" => {
            let domain = ctx
                .service_domain
                .as_deref()
                .ok_or_else(|| Error::invalid("service domain is required for auth login"))?;
            let key = ctx
                .api_key
                .as_deref()
                .ok_or_else(|| Error::invalid("API key is required for auth login"))?;
            let profile = clean(ctx.get("profile"));
            let account = if let Some(p) = &profile {
                cfg["profiles"][p] = json!({"serviceDomain":domain});
                format!("profile:{p}")
            } else {
                cfg["serviceDomain"] = json!(domain);
                format!("service:{domain}")
            };
            save(cfg)?;
            let stored = credentials::save(&account, key);
            let reason = (!stored).then_some(if available {
                "keychain_write_failed"
            } else {
                "keychain_unavailable"
            });
            json!({"profile":profile,"serviceDomain":domain,"apiKeyStored":stored,"keychainAvailable":available,"fallbackToEnv":!stored,"reason":reason})
        }
        "auth profile list" => {
            let profiles:Vec<_>=cfg["profiles"].as_object().into_iter().flatten().map(|(n,d)|json!({"name":n,"serviceDomain":d["serviceDomain"],"isDefault":cfg["defaultProfile"]==*n})).collect();
            json!({"defaultProfile":cfg["defaultProfile"],"profiles":profiles})
        }
        "auth profile add" | "auth profile remove" | "auth profile use" => {
            let n = ctx.args[0].trim();
            if n.is_empty() {
                return Err(Error::invalid("Profile name is required"));
            }
            check_profile(n).map_err(|e| Error::invalid(e.message))?;
            let data = if ctx.path.ends_with("add") {
                let domain = ctx
                    .get("service-domain")
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Error::invalid("service domain is required"))?;
                let domain = service_domain(domain.trim())?;
                cfg["profiles"][n] = json!({"serviceDomain":domain});
                if ctx.has("set-default") {
                    cfg["defaultProfile"] = json!(n)
                }
                json!({"profile":n,"serviceDomain":domain,"defaultProfile":cfg["defaultProfile"]})
            } else if cfg["profiles"].get(n).is_none() {
                return Err(Error::invalid(format!("Profile not found: {n}")));
            } else if ctx.path.ends_with("use") {
                cfg["defaultProfile"] = json!(n);
                json!({"defaultProfile":n})
            } else {
                let profiles = cfg["profiles"].as_object_mut().unwrap();
                profiles.shift_remove(n);
                if profiles.is_empty() {
                    cfg.as_object_mut().unwrap().shift_remove("profiles");
                }
                if cfg["defaultProfile"] == n {
                    cfg.as_object_mut().unwrap().shift_remove("defaultProfile");
                }
                json!({"removed":n})
            };
            save(cfg)?;
            data
        }
        _ => completion(ctx)?,
    };
    Ok(Output::new(data))
}
fn completion(ctx: &Ctx) -> Result<Value> {
    if ctx.path == "completion endpoints" {
        return match client::list_apis(ctx) {
            Ok(out) => Ok(json!(
                schema::api_endpoints(&out.data)
                    .iter()
                    .map(|s| format!("{s}\n"))
                    .collect::<String>()
            )),
            Err(e)
                if matches!(
                    e.code,
                    "AUTH_FAILED" | "FORBIDDEN" | "NETWORK_ERROR" | "INVALID_INPUT"
                ) =>
            {
                Ok(json!(""))
            }
            Err(e) => Err(e),
        };
    }
    let shells = [
        (
            "bash",
            ".local/share/bash-completion/completions/microcms",
            include_str!("../assets/completion/bash"),
            "source ~/.bashrc",
        ),
        (
            "zsh",
            ".zfunc/_microcms",
            include_str!("../assets/completion/zsh"),
            "autoload -U compinit && compinit",
        ),
        (
            "fish",
            ".config/fish/completions/microcms.fish",
            include_str!("../assets/completion/fish"),
            "source ~/.config/fish/config.fish",
        ),
    ];
    let install = ctx.path == "completion install";
    let mut removed = vec![];
    let arg = ctx
        .args
        .first()
        .cloned()
        .or_else(|| {
            env("SHELL").and_then(|s| {
                shells
                    .iter()
                    .find(|x| s.ends_with(&format!("/{}", x.0)))
                    .map(|x| x.0.into())
            })
        })
        .unwrap_or_default();
    if install && arg.is_empty() {
        return Err(Error::invalid("Shell is required: bash|zsh|fish"));
    }
    for (shell, file, script, hint) in shells {
        if install && !shell.eq_ignore_ascii_case(arg.trim()) {
            continue;
        }
        let file = home().join(file);
        let action = if install { "write" } else { "uninstall" };
        match fs::symlink_metadata(&file) {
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
            }
            Err(e) => return Err(e.into()),
            _ => {}
        }
        if install {
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(&file, script)?;
            return Ok(
                json!({"installed":true,"shell":shell,"path":file,"reloadHint":format!("Open a new shell session, or run: {hint}")}),
            );
        }
        fs::remove_file(&file)?;
        removed.push(file);
    }
    if install {
        return Err(Error::invalid(format!(
            "Unsupported shell: {arg}. Choose bash, zsh, or fish."
        )));
    }
    Ok(json!({"uninstalled":true,"removed":removed}))
}
