//! Config stores only service bindings. Preserve fields we do not own on updates.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Config {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_profile: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) profiles: BTreeMap<String, Profile>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Profile {
    pub service_domain: String,
    // Existing profiles use their own OS account. A newly created profile
    // cannot inherit a key left behind after removing a profile of the same name.
    #[serde(default = "existing_binding")]
    pub use_profile_key: bool,
    #[serde(flatten)]
    extra: Map<String, Value>,
}
fn existing_binding() -> bool {
    true
}

impl Profile {
    pub fn new(service_domain: String) -> Self {
        Self {
            service_domain,
            use_profile_key: false,
            extra: Map::new(),
        }
    }
}

pub(super) fn path() -> PathBuf {
    std::env::var_os("MICROCMS_CLI_CONFIG_HOME")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| super::home().join(".config"))
        .join("mcms-cli/config.json")
}

impl Config {
    pub fn read() -> Result<Self> {
        let path = path();
        let data = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => {
                return Err(Error::invalid(format!(
                    "Could not read {}: {e}",
                    path.display()
                )));
            }
        };
        serde_json::from_slice(&data).map_err(|e| {
            Error::invalid(format!(
                "Config contains invalid JSON or an invalid profile at {} (line {}, column {}).",
                path.display(),
                e.line(),
                e.column()
            ))
        })
    }

    pub fn save(&self) -> Result<()> {
        crate::files::write(&path(), serde_json::to_vec_pretty(self)?)
    }
}
