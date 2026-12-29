//! All invocations override the credential command, even on Windows.
//! The POSIX fixture implements the macOS security command wire format.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

mod common;

#[cfg(unix)]
#[test]
fn invalid_utf8_in_a_secret_never_reaches_a_panic_message() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let result = common::isolated(env!("CARGO_BIN_EXE_microcms"), home.path())
        .args(["auth", "login", "--api-key"])
        .arg(std::ffi::OsStr::from_bytes(b"synthetic-secret-\xff"))
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&result.stderr).contains("synthetic-secret"));
    let body: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
    assert_eq!(body["ok"], false);
    assert_eq!(body["error"]["code"], "INVALID_INPUT");
    assert_eq!(home.path().read_dir().unwrap().count(), 0);
}

const DUMMY: &str = r#"dummy-"quoted"\key"#;

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn path(&self) -> &Path {
        self.0.path()
    }
    fn config(&self) -> PathBuf {
        self.path().join("mcms-cli/config.json")
    }
    fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = common::isolated(env!("CARGO_BIN_EXE_microcms"), self.path());
        cmd.args(args)
            .arg("--json")
            .env("XDG_CONFIG_HOME", self.path().join("unused"));
        #[cfg(unix)]
        cmd.env(
            "MCMS_CLI_SECURITY_COMMAND",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-security"),
        )
        .env("FAKE_STORE", self.path())
        .env("FAKE_KEY", DUMMY)
        .env(
            "FAKE_QUOTED",
            DUMMY.replace('\\', "\\\\").replace('"', "\\\""),
        );
        cmd
    }
    fn ok(&self, args: &[&str]) -> Value {
        invoke(&mut self.cli(args), "", 0)
    }
}

fn invoke(cmd: &mut Command, input: &str, code: i32) -> Value {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    for channel in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(channel).contains("dummy-"));
    }
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (raw, other) = if code == 0 {
        (output.stdout, output.stderr)
    } else {
        (output.stderr, output.stdout)
    };
    assert!(other.is_empty());
    let envelope: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(envelope["ok"], code == 0);
    envelope[if code == 0 { "data" } else { "error" }].clone()
}

#[test]
#[cfg(unix)]
fn credential_helper_receives_the_key_via_stdin_only() {
    let home = Home::new();
    let result = invoke(
        home.cli(&["auth", "login", "--service-domain", "mock"])
            .env("MICROCMS_API_KEY", DUMMY),
        "",
        0,
    );
    assert_eq!(result["apiKeyStored"], true);
    assert!(home.path().join("service:mock").is_file());
}

#[test]
fn profile_precedence_extension_fields_and_permissions() {
    let home = Home::new();
    let add = home.ok(&[
        "auth",
        "profile",
        "add",
        "work",
        "--service-domain",
        "MOCK",
        "--set-default",
    ]);
    assert_eq!(
        add,
        json!({"profile":"work","serviceDomain":"mock","defaultProfile":"work"})
    );
    let path = home.config();
    assert!(!home.path().join("unused").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    }
    let old = json!({"serviceDomain":"fallback","defaultProfile":"work",
        "profiles":{"work":{"serviceDomain":"mock"},"other":{"serviceDomain":"second"}},
        "extension":{"keep":42}});
    fs::write(&path, old.to_string()).unwrap();
    let status = home.ok(&["auth", "status"]);
    assert_eq!(status["profile"], "work");
    assert_eq!(status["serviceDomain"], "mock");
    let status = invoke(
        home.cli(&["auth", "status"])
            .env("MICROCMS_PROFILE", "other"),
        "",
        0,
    );
    assert_eq!(status["serviceDomain"], "second");
    let status = invoke(
        home.cli(&["--profile", "other", "auth", "status", "--api-key-stdin"])
            .env("MICROCMS_PROFILE", "work")
            .env("MICROCMS_SERVICE_DOMAIN", "second")
            .env("MICROCMS_API_KEY", "dummy-env"),
        DUMMY,
        0,
    );
    assert_eq!(status["profile"], "other");
    assert_eq!(status["serviceDomain"], "second");
    assert_eq!(status["apiKeySourceDetail"], "stdin");
    assert_eq!(fs::read_to_string(&path).unwrap(), old.to_string());
    home.ok(&["auth", "profile", "use", "other"]);
    let new: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(new["extension"], old["extension"]);
    assert_eq!(new["defaultProfile"], "other");
    assert_eq!(new["profiles"]["work"]["serviceDomain"], "mock");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    home.ok(&["auth", "profile", "remove", "other"]);
    let list = home.ok(&["auth", "profile", "list"]);
    assert_eq!(
        list,
        json!({"defaultProfile":null,"profiles":[{"name":"work","serviceDomain":"mock","isDefault":false}]})
    );
    assert_eq!(home.ok(&["auth", "status"])["serviceDomain"], "fallback");
}

#[test]
fn rejects_empty_stdin_prompt_without_tty_and_bad_config() {
    let home = Home::new();
    for (args, message) in [
        (vec!["auth", "login", "--prompt"], "interactive TTY"),
        (
            vec!["auth", "login", "--api-key-stdin"],
            "stdin did not contain",
        ),
        (
            vec!["auth", "login", "--prompt", "--api-key-stdin"],
            "--prompt",
        ),
        (
            vec![
                "auth",
                "status",
                "--api-key",
                "dummy-option",
                "--api-key-stdin",
            ],
            "--api-key-stdin",
        ),
        (
            vec!["auth", "login", "--profile", "bad;profile"],
            "Invalid profile",
        ),
        (
            vec!["auth", "login", "--service-domain", "example.org"],
            "Invalid service domain",
        ),
    ] {
        // Syntax errors can exit before the parent has a chance to write.
        // Only the valid stdin option needs input to test whitespace rejection.
        let input = if args == ["auth", "login", "--api-key-stdin"] {
            " \n"
        } else {
            ""
        };
        let error = invoke(&mut home.cli(&args), input, 2);
        assert!(
            error["message"].as_str().unwrap().contains(message),
            "{error}"
        );
    }
    assert!(!home.config().exists());
    fs::create_dir(home.config().parent().unwrap()).unwrap();
    fs::write(home.config(), "[").unwrap();
    let error = invoke(&mut home.cli(&["auth", "status"]), "", 2);
    assert!(error["message"].as_str().unwrap().contains("invalid JSON"));
}

#[cfg(unix)]
#[test]
fn profile_keys_are_isolated_from_service_keys_and_stale_accounts() {
    let home = Home::new();
    let missing = home.ok(&["auth", "status"]);
    assert_eq!(missing["keychainAvailable"], true);
    assert_eq!(missing["apiKeyAvailable"], false);
    for (profile, account, source) in [
        (false, "service:mock", "keychain_service"),
        (true, "profile:work", "keychain_profile"),
    ] {
        let mut args = vec![
            "auth",
            "login",
            "--service-domain",
            "mock",
            "--api-key-stdin",
        ];
        let mut status = vec!["auth", "status"];
        if profile {
            args.extend(["--profile", "work"]);
            status.extend(["--profile", "work"]);
        }
        let saved = invoke(&mut home.cli(&args), &format!("{DUMMY}\n"), 0);
        assert_eq!(saved["apiKeyStored"], true);
        assert!(home.path().join(account).is_file());
        assert!(
            !fs::read_to_string(home.config())
                .unwrap()
                .contains("dummy-")
        );
        assert_eq!(home.ok(&status)["apiKeySourceDetail"], source);
    }
    let status = invoke(
        home.cli(&["auth", "status", "--profile", "work"])
            .env("MICROCMS_API_KEY", "dummy-env"),
        "",
        0,
    );
    assert_eq!(status["apiKeySourceDetail"], "env");
    let before = fs::read(home.config()).unwrap();
    for args in [
        &["auth", "status", "--profile", "other"][..],
        &[
            "auth",
            "status",
            "--profile",
            "work",
            "--service-domain",
            "second",
        ],
        &[
            "auth",
            "profile",
            "add",
            "work",
            "--service-domain",
            "second",
        ],
        &["auth", "login", "--profile", "work"],
    ] {
        assert_eq!(invoke(&mut home.cli(args), "", 2)["code"], "INVALID_INPUT");
        assert_eq!(fs::read(home.config()).unwrap(), before);
    }
    home.ok(&["auth", "profile", "remove", "work"]);
    assert!(home.path().join("profile:work").is_file());
    home.ok(&[
        "auth",
        "profile",
        "add",
        "work",
        "--service-domain",
        "second",
    ]);
    assert_eq!(
        home.ok(&["auth", "status", "--profile", "work"])["apiKeyAvailable"],
        false
    );
}

#[test]
fn keychain_failures_are_errors_and_never_change_config() {
    let home = Home::new();
    let command = [
        "auth",
        "login",
        "--service-domain",
        "mock",
        "--api-key-stdin",
    ];
    let error = invoke(home.cli(&command).env("FAKE_FAILURE", "yes"), DUMMY, 3);
    assert_eq!(error["code"], "AUTH_FAILED");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("MICROCMS_API_KEY")
    );
    assert!(!home.config().exists());
    let doctor = invoke(
        home.cli(&["config", "doctor", "--service-domain", "mock", "--verbose"])
            .env("FAKE_FAILURE", "yes"),
        "",
        0,
    );
    assert!(doctor.to_string().contains("MICROCMS_API_KEY"));
    let multiline = invoke(&mut home.cli(&command), "dummy-value\nsecond-line", 2);
    assert_eq!(multiline["code"], "INVALID_INPUT");
    assert!(!home.config().exists());
}

#[test]
fn invalid_settings_never_block_local_discovery_or_get_overwritten() {
    let home = Home::new();
    fs::create_dir(home.config().parent().unwrap()).unwrap();
    let invalid = br#"{"profiles":{"work":{}}}"#;
    fs::write(home.config(), invalid).unwrap();
    for args in [
        &["spec"][..],
        &["search", "schema"],
        &["docs", "list"],
        &["task", "list"],
    ] {
        home.ok(args);
    }
    invoke(
        &mut home.cli(&["auth", "profile", "add", "new", "--service-domain", "test"]),
        "",
        2,
    );
    assert_eq!(fs::read(home.config()).unwrap(), invalid);
}

#[cfg(unix)]
#[test]
fn login_does_not_replace_symlinks_or_update_the_key_before_refusal() {
    let home = Home::new();
    fs::create_dir(home.config().parent().unwrap()).unwrap();
    let data = home.path().join("original");
    fs::write(&data, r#"{"serviceDomain":"mock"}"#).unwrap();
    std::os::unix::fs::symlink(&data, home.config()).unwrap();
    invoke(
        &mut home.cli(&["auth", "login", "--api-key-stdin"]),
        DUMMY,
        2,
    );
    assert!(home.config().is_symlink());
    assert!(!home.path().join("service:mock").exists());
}

#[test]
fn blank_selectors_cannot_silently_choose_another_destination() {
    let home = Home::new();
    for option in ["--profile", "--service-domain"] {
        let error = invoke(
            home.cli(&["content", "delete", "notes", "a", "--dry-run", option, "  "])
                .env("MICROCMS_SERVICE_DOMAIN", "unexpected"),
            "",
            2,
        );
        assert_eq!(error["code"], "INVALID_INPUT");
    }
    home.ok(&["auth", "profile", "add", "work", "--service-domain", "mock"]);
    let preview = home.ok(&[
        "content",
        "delete",
        "notes",
        "a",
        "--profile",
        "work",
        "--dry-run",
    ]);
    assert_eq!(preview["profile"], "work");
    assert_eq!(preview["serviceDomain"], "mock");
}
