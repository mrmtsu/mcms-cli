use std::{ffi::OsStr, path::Path, process::Command};

/// Even help, error, and missing-key tests must stay inside the fixture.
/// The explicit credential override takes precedence over every OS backend.
pub fn isolated(program: impl AsRef<OsStr>, home: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_clear()
        .current_dir(home)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("MICROCMS_CLI_CONFIG_HOME", home)
        .env("MCMS_CLI_SECURITY_COMMAND", home.join("missing-security"))
        .env("MICROCMS_MANAGEMENT_API_BASE_URL", "http://127.0.0.1:1")
        .env("MICROCMS_CONTENT_API_BASE_URL", "http://127.0.0.1:1");
    #[cfg(windows)]
    cmd.env("SystemRoot", std::env::var_os("SystemRoot").unwrap());
    cmd
}
