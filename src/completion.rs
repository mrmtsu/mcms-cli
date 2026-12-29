//! Shell completion scripts: print, install into the home directory, remove.
use crate::{
    Error, Output, Result,
    args::{Arguments, Choice, Matches, choices, required},
    auth::{Session, home},
    client, schema,
};
use clap::{Arg, value_parser};
use clap_complete::Shell;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write};

pub(crate) struct Generate {
    pub shell: Shell,
}

impl Arguments for Generate {
    const EXAMPLE: Option<&'static str> = Some("microcms completion generate zsh");

    fn define() -> Vec<Arg> {
        vec![required("shell", "Target shell").value_parser(value_parser!(Shell))]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            shell: m.typed("shell").expect("required argument"),
        })
    }
}

pub(crate) fn generate(args: &Generate) -> Output {
    Output::new(json!(crate::args::completion(args.shell)))
}

/// The shells that `completion install` knows a location for.
impl Choice for Shell {
    const CHOICES: &'static [(&'static str, Self)] = &[
        ("bash", Shell::Bash),
        ("zsh", Shell::Zsh),
        ("fish", Shell::Fish),
    ];
}

pub(crate) struct Install {
    pub shell: Option<Shell>,
}

impl Arguments for Install {
    fn define() -> Vec<Arg> {
        vec![
            required("shell", "Target shell, detected from SHELL by default")
                .required(false)
                .value_parser(choices::<Shell>()),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            shell: m.choice("shell"),
        })
    }
}

pub(crate) fn install(args: &Install) -> Result<Output> {
    update(Action::Install(args.shell.or_else(Shell::from_env))).map(Output::new)
}

pub(crate) fn uninstall() -> Result<Output> {
    update(Action::Uninstall).map(Output::new)
}

pub(crate) fn endpoints(session: &Session) -> Result<Output> {
    let endpoints = schema::api_endpoints(&client::list_apis(session)?.data);
    Ok(Output::new(json!(endpoints)))
}

enum Action {
    /// Write the script for this shell. `None` if the shell is not known.
    Install(Option<Shell>),
    /// Remove the scripts of all shells.
    Uninstall,
}

/// Files that were not written by this program are left alone.
fn update(action: Action) -> Result<Value> {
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
    let (install, selected) = match action {
        Action::Install(shell) => (true, shell),
        Action::Uninstall => (false, None),
    };
    let mut removed = vec![];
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
