//! A disposable read-only service for schema and content analysis tests.
use crate::common::isolated;
use serde_json::Value;
use std::{fs, path::PathBuf};
use tempfile::TempDir;

pub struct Store {
    home: TempDir,
    fixture: String,
    pub offline: bool,
}

impl Store {
    pub fn new(fixture: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("store.json"), fixture).unwrap();
        Self {
            home,
            fixture: fixture.into(),
            offline: false,
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    pub fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.path(name)).unwrap()).unwrap()
    }

    pub fn run(&self, args: &[&str]) -> Value {
        self.check(args, 0, true)
    }

    pub fn difference(&self, args: &[&str]) -> Value {
        self.check(args, 1, true)
    }

    pub fn invalid(&self, args: &[&str]) -> Value {
        let error = self.check(args, 2, false);
        assert_eq!(error["code"], "INVALID_INPUT", "{args:?}: {error}");
        error
    }

    pub fn check(&self, args: &[&str], code: i32, success: bool) -> Value {
        let mut command = isolated(env!("CARGO_BIN_EXE_microcms"), self.home.path());
        if !self.offline {
            command
                .env("MICROCMS_CONTENT_MOCK_FILE", self.path("store.json"))
                .env("MICROCMS_SERVICE_DOMAIN", "mock")
                .env("MICROCMS_API_KEY", "mock-only");
        }
        let output = command.args(args).arg("--json").output().unwrap();
        let (body, other) = if success {
            (&output.stdout, &output.stderr)
        } else {
            (&output.stderr, &output.stdout)
        };
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        assert!(other.is_empty(), "{args:?}: {output:?}");
        assert_eq!(
            fs::read_to_string(self.path("store.json")).unwrap(),
            self.fixture,
            "{args:?}"
        );
        let mut response: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(response["ok"], success, "{args:?}: {response}");
        assert_eq!(response["meta"]["schemaVersion"], 1);
        assert!(!response.to_string().contains("mock-only"));
        response[if success { "data" } else { "error" }].take()
    }
}
