//! Failures, their exit status and the advice printed with them.
//!
//! Every failure has a [`Kind`]. The text of `error.code`, the exit status and
//! the default advice are exhaustive matches on it, so a new kind does not
//! build until all three are decided. Fields are private: an error is made by
//! one of the constructors below, each of which is a combination the CLI
//! really reports.
use serde_json::{Value, json};
use std::fmt;

/// What went wrong. `Display` is the only place its `error.code` text exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    InvalidInput,
    AuthFailed,
    Forbidden,
    NotFound,
    Conflict,
    Network,
    Api,
    Io,
    Json,
    BulkFailed,
    PushFailed,
    Unknown,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidInput => "INVALID_INPUT",
            Self::AuthFailed => "AUTH_FAILED",
            Self::Forbidden => "FORBIDDEN",
            Self::NotFound => "NOT_FOUND",
            Self::Conflict => "CONFLICT",
            Self::Network => "NETWORK_ERROR",
            Self::Api => "API_ERROR",
            Self::Io => "IO_ERROR",
            Self::Json => "JSON_ERROR",
            Self::BulkFailed => "BULK_FAILED",
            Self::PushFailed => "PUSH_FAILED",
            Self::Unknown => "UNKNOWN_ERROR",
        })
    }
}

impl Kind {
    /// The exit status unless a constructor states another one.
    fn exit(self) -> Exit {
        match self {
            Self::InvalidInput | Self::NotFound => Exit::InvalidInput,
            Self::AuthFailed => Exit::Auth,
            Self::Forbidden => Exit::Permission,
            Self::Conflict => Exit::Conflict,
            Self::Network => Exit::Network,
            Self::Api
            | Self::Io
            | Self::Json
            | Self::BulkFailed
            | Self::PushFailed
            | Self::Unknown => Exit::Failure,
        }
    }
}

/// The process exit status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Success,
    Failure,
    InvalidInput,
    Auth,
    Permission,
    Network,
    Conflict,
}

impl Exit {
    pub const ALL: [Self; 7] = [
        Self::Success,
        Self::Failure,
        Self::InvalidInput,
        Self::Auth,
        Self::Permission,
        Self::Network,
        Self::Conflict,
    ];

    pub fn code(self) -> u8 {
        match self {
            Self::Success => 0,
            Self::Failure => 1,
            Self::InvalidInput => 2,
            Self::Auth => 3,
            Self::Permission => 4,
            Self::Network => 5,
            Self::Conflict => 6,
        }
    }

    /// The name listed under `exitCodes` in `microcms spec`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Success => "SUCCESS",
            Self::Failure => "UNKNOWN",
            Self::InvalidInput => "INVALID_INPUT",
            Self::Auth => "AUTH",
            Self::Permission => "PERMISSION",
            Self::Network => "NETWORK",
            Self::Conflict => "CONFLICT",
        }
    }
}

/// Whether a failed request could have changed remote data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

/// What is known about remote data after a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing was sent.
    NotStarted,
    /// The request was sent and nothing changed.
    Failed,
    /// Some changes landed and others did not.
    Partial,
    /// A change may or may not have landed.
    Unknown,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::NotStarted => "not-started",
            Self::Failed => "failed",
            Self::Partial => "partial",
            Self::Unknown => "unknown",
        }
    }
}

/// The one thing to do before running the command again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextAction {
    FixInput,
    FixCredentials,
    FixPermissions,
    ResolveConflict,
    Retry,
    VerifyState,
    InspectDetails,
}

impl NextAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::FixInput => "fix-input",
            Self::FixCredentials => "fix-credentials",
            Self::FixPermissions => "fix-permissions",
            Self::ResolveConflict => "resolve-conflict",
            Self::Retry => "retry",
            Self::VerifyState => "verify-state",
            Self::InspectDetails => "inspect-details",
        }
    }
}

/// The `outcome`, `safeToRepeat` and `nextAction` fields of a failure.
///
/// Only the constructors below create one, so a partial or unknown outcome is
/// never reported as safe to repeat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    outcome: Outcome,
    safe_to_repeat: bool,
    next: NextAction,
    message: String,
}

impl Recovery {
    fn not_started(next: NextAction, message: &str) -> Self {
        Self::new(Outcome::NotStarted, true, next, message)
    }

    /// No remote data changed and the same command can be run again.
    fn failed(next: NextAction, message: &str) -> Self {
        Self::new(Outcome::Failed, true, next, message)
    }

    /// Nothing changed, but the same command must not be repeated as is.
    fn blocked(next: NextAction, message: &str) -> Self {
        Self::new(Outcome::Failed, false, next, message)
    }

    fn unknown(next: NextAction, message: &str) -> Self {
        Self::new(Outcome::Unknown, false, next, message)
    }

    fn partial(message: impl Into<String>) -> Self {
        Self::new(Outcome::Partial, false, NextAction::VerifyState, message)
    }

    fn new(
        outcome: Outcome,
        safe_to_repeat: bool,
        next: NextAction,
        message: impl Into<String>,
    ) -> Self {
        Self {
            outcome,
            safe_to_repeat,
            next,
            message: message.into(),
        }
    }

    /// The advice for a failure of `kind`. `status` is the HTTP status when a
    /// response arrived.
    fn of(kind: Kind, status: Option<u16>, access: Access) -> Self {
        use NextAction::*;
        let read = access == Access::Read;
        match kind {
            Kind::InvalidInput => Self::not_started(
                FixInput,
                "Fix the input or options before re-running; repeating unchanged will fail the same way.",
            ),
            Kind::AuthFailed => {
                let message =
                    "Check the API key and auth resolution, then re-run. No change was applied.";
                if status.is_none() {
                    Self::not_started(FixCredentials, message)
                } else {
                    Self::failed(FixCredentials, message)
                }
            }
            Kind::Forbidden => Self::failed(
                FixPermissions,
                "Verify the API key scope and endpoint permissions, then re-run. No change was applied.",
            ),
            Kind::NotFound => Self::failed(
                FixInput,
                "Check the endpoint and content id. The target was not found, so nothing changed.",
            ),
            Kind::Conflict => Self::blocked(
                ResolveConflict,
                "Re-read the current state and resolve the conflict; retry only when repeating the write is safe.",
            ),
            Kind::Network if matches!(status, Some(425 | 429)) => {
                Self::failed(Retry, "The request was not applied. Wait, then retry.")
            }
            Kind::Network if read => Self::failed(Retry, "The read did not complete. Retry it."),
            Kind::Api if status.is_some_and(|s| (400..500).contains(&s)) => Self::failed(
                FixInput,
                "The server rejected the request; inspect the error details and fix the request before re-running.",
            ),
            Kind::Api if read => {
                Self::failed(Retry, "The read failed on the server side. Retry it.")
            }
            Kind::Network | Kind::Api => Self::unknown(
                VerifyState,
                "The outcome is unknown: the change may already have landed. Verify the current state before repeating the write.",
            ),
            Kind::Io | Kind::Json | Kind::BulkFailed | Kind::PushFailed | Kind::Unknown => {
                Self::unknown(
                    InspectDetails,
                    "Inspect the error details and any partial results. For writes, verify the remote state before retrying.",
                )
            }
        }
    }

    /// One verdict for a batch in which `succeeded` operations landed and each
    /// entry of `failures` is the recovery of one failed operation.
    ///
    /// A batch can be unsafe to repeat even if no write landed (for example,
    /// after a conflict).
    pub fn batch(succeeded: usize, failures: &[Recovery]) -> Self {
        use NextAction::*;
        let any = |outcome| failures.iter().any(|f| f.outcome == outcome);
        if succeeded > 0 || any(Outcome::Partial) {
            return Self::partial(
                "Some operations landed and others did not. Inspect results, verify the current state, and run only the missing operations; repeating the whole batch may duplicate changes.",
            );
        }
        if any(Outcome::Unknown) {
            return Self::unknown(
                VerifyState,
                "No operation is confirmed to have landed, but at least one outcome is unknown. Verify the current state before repeating the batch.",
            );
        }
        if failures.iter().any(|f| !f.safe_to_repeat) {
            if failures.iter().any(|f| f.next == ResolveConflict) {
                return Self::blocked(
                    ResolveConflict,
                    "No operation landed, but at least one was rejected with a conflict. Re-read the current state and resolve the conflict before re-running the batch.",
                );
            }
            return Self::blocked(
                InspectDetails,
                "No operation landed, but repeating the batch unchanged is not safe. Inspect the per-operation errors before re-running.",
            );
        }
        let message = "No operation landed. Fix the cause shown in the per-operation errors, then re-run the batch.";
        if failures.iter().all(|f| f.outcome == Outcome::NotStarted) {
            Self::not_started(InspectDetails, message)
        } else {
            Self::failed(InspectDetails, message)
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "outcome": self.outcome.as_str(),
            "safeToRepeat": self.safe_to_repeat,
            "nextAction": {"code": self.next.as_str(), "message": self.message},
        })
    }
}

#[derive(Clone, Debug)]
pub struct Error {
    kind: Kind,
    message: String,
    exit: Exit,
    retryable: bool,
    recovery: Recovery,
    /// Shown with `--verbose`, and always for an API error.
    details: Option<Box<Value>>,
    /// Shown always, merged over `details`.
    always_details: Option<Box<Value>>,
    hide_api_details: bool,
}

impl Error {
    fn new(kind: Kind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            exit: kind.exit(),
            retryable: false,
            recovery: Recovery::of(kind, None, Access::Write),
            details: None,
            always_details: None,
            hide_api_details: false,
        }
    }

    /// The arguments, a file or local state must change before a retry.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(Kind::InvalidInput, message)
    }

    /// No usable API key before any request was sent.
    pub fn credentials(message: impl Into<String>) -> Self {
        Self::new(Kind::AuthFailed, message)
    }

    /// A local file could not be written.
    pub fn io(message: impl Into<String>) -> Self {
        Self::new(Kind::Io, message)
    }

    /// A failure that is a defect of this program, not of its input.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(Kind::Unknown, message)
    }

    /// The API answered with content this command cannot use.
    pub fn api(message: impl Into<String>) -> Self {
        Self::new(Kind::Api, message)
    }

    /// An unusable API answer that is reported with the exit status of
    /// invalid input.
    pub fn api_shape(message: impl Into<String>) -> Self {
        Self {
            exit: Exit::InvalidInput,
            ..Self::api(message)
        }
    }

    /// No part of the API data a command needs could be read.
    pub fn api_unreadable(message: impl Into<String>) -> Self {
        Self {
            exit: Exit::Network,
            ..Self::api(message)
        }
    }

    /// Local files and remote records disagree; nothing was sent.
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(Kind::Conflict, message)
    }

    /// A response with a status that is not a success, or a success whose
    /// body is unusable.
    pub fn http(status: u16, message: impl Into<String>, details: Value, access: Access) -> Self {
        let (kind, exit) = match status {
            401 => (Kind::AuthFailed, Exit::Auth),
            403 => (Kind::Forbidden, Exit::Permission),
            404 => (Kind::NotFound, Exit::InvalidInput),
            409 => (Kind::Conflict, Exit::Conflict),
            408 | 425 | 429 => (Kind::Network, Exit::Network),
            500.. => (Kind::Api, Exit::Network),
            _ => (Kind::Api, Exit::Failure),
        };
        Self {
            exit,
            retryable: exit == Exit::Network,
            recovery: Recovery::of(kind, Some(status), access),
            ..Self::new(kind, message).details(details)
        }
    }

    /// No response arrived.
    pub fn network(message: impl Into<String>, access: Access) -> Self {
        Self {
            retryable: true,
            recovery: Recovery::of(Kind::Network, None, access),
            ..Self::new(Kind::Network, message)
        }
    }

    /// `content bulk` stopped or finished with failed operations.
    pub fn bulk_failed(message: impl Into<String>, recovery: Recovery) -> Self {
        Self {
            recovery,
            ..Self::new(Kind::BulkFailed, message)
        }
    }

    /// `content push` stopped at a failed operation and exits like it.
    pub fn push_failed(message: impl Into<String>, cause: &Error, recovery: Recovery) -> Self {
        Self {
            exit: cause.exit,
            recovery,
            ..Self::new(Kind::PushFailed, message)
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn exit(&self) -> Exit {
        self.exit
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn retryable(&self) -> bool {
        self.retryable
    }

    pub fn recovery(&self) -> &Recovery {
        &self.recovery
    }

    /// The request ID of the failed response, when one arrived.
    pub fn request_id(&self) -> Option<&str> {
        self.details.as_ref().and_then(|d| d["requestId"].as_str())
    }

    pub fn details(mut self, value: Value) -> Self {
        self.details = Some(Box::new(value));
        self
    }

    pub fn always(mut self, value: Value) -> Self {
        self.always_details = Some(Box::new(value));
        self
    }

    /// Adds one field to the details shown with `--verbose`.
    pub fn detail(mut self, name: &str, value: Value) -> Self {
        self.details.get_or_insert_with(|| Box::new(json!({})))[name] = value;
        self
    }

    /// Replaces the message, keeping the kind and recovery.
    pub fn reword(mut self, message: impl FnOnce(&str) -> String) -> Self {
        self.message = message(&self.message);
        self
    }

    /// Shows the details without `--verbose`, for a command whose failures
    /// only the server's explanation can tell apart.
    pub fn show_details(mut self) -> Self {
        self.always_details = self.details.take();
        self
    }

    /// Adds what a change replaced if the change may have landed. By then it
    /// can no longer be read from the service.
    pub fn with_previous(mut self, previous: &Value) -> Self {
        if self.recovery.outcome == Outcome::Unknown {
            self.always_details
                .get_or_insert_with(|| Box::new(json!({})))["previous"] = previous.clone();
        }
        self
    }

    /// A command that only reads remote data stopped while saving its
    /// result. Local files may be partly written.
    pub fn local_save_stopped(mut self) -> Self {
        self.recovery = Recovery::failed(
            NextAction::InspectDetails,
            "Remote data is unchanged, but local files may be partly updated. Fix the cause that the message names, then run the same command again to finish.",
        );
        self
    }

    /// Local files changed under a command that had not written anything
    /// yet. Running the same command again is enough.
    pub fn changed_underneath(mut self) -> Self {
        self.retryable = true;
        self.recovery = Recovery::failed(
            NextAction::Retry,
            "Nothing was written. Run the same command again.",
        );
        self
    }

    /// Earlier operations of the same command already changed remote data.
    pub fn partial(mut self, message: impl Into<String>) -> Self {
        self.recovery = Recovery::partial(message);
        self
    }

    /// Nested operations expose recovery metadata, but only show the
    /// individual API responses when the caller asks for verbose output.
    pub fn hide_api_details(mut self) -> Self {
        self.hide_api_details = true;
        self
    }

    pub fn to_json(&self, verbose: bool) -> Value {
        let mut v =
            json!({"code":self.kind.to_string(),"message":self.message,"retryable":self.retryable});
        merge(&mut v, &self.recovery.to_json());
        let visible = verbose || (self.kind == Kind::Api && !self.hide_api_details);
        if visible && let Some(d) = &self.details {
            v["details"] = (**d).clone()
        }
        if let Some(d) = &self.always_details {
            if let Some(cause) = v.get("details")
                && !cause.is_object()
            {
                v["details"] = json!({"cause":cause})
            }
            if v.get("details").is_none() {
                v["details"] = json!({})
            }
            merge(&mut v["details"], d);
        }
        v
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::io(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::new(Kind::Json, e.to_string())
    }
}

pub(crate) fn merge(target: &mut Value, source: &Value) {
    if let (Some(t), Some(s)) = (target.as_object_mut(), source.as_object()) {
        t.extend(s.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<Value> {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn recovery_contract_is_sensitive_to_method_and_status() {
        for row in rows(include_str!(
            "../tests/fixtures/contracts/http-recovery.json"
        )) {
            let status = row["status"].as_u64().unwrap() as u16;
            let access = if row["read"].as_bool().unwrap() {
                Access::Read
            } else {
                Access::Write
            };
            let err = Error::http(status, "fixture", json!({"status":status}), access);
            assert_eq!(err.exit().code(), row["exitCode"], "{row}");
            assert_eq!(err.kind().to_string(), row["code"], "{row}");
            let v = err.to_json(false);
            assert_eq!(v["outcome"], row["outcome"], "{row}");
            assert_eq!(v["safeToRepeat"], row["safeToRepeat"], "{row}");
            assert_eq!(v["nextAction"]["code"], row["nextAction"], "{row}");
            assert_eq!(v.get("details").is_some(), err.kind() == Kind::Api);
            assert_eq!(err.to_json(true)["details"]["status"], status);
        }
    }

    #[test]
    fn batch_recovery_precedence() {
        let outcome = |name: &str| {
            [
                Outcome::NotStarted,
                Outcome::Failed,
                Outcome::Partial,
                Outcome::Unknown,
            ]
            .into_iter()
            .find(|o| o.as_str() == name)
            .unwrap()
        };
        let next = |name: &str| {
            use NextAction::*;
            [
                FixInput,
                FixCredentials,
                FixPermissions,
                ResolveConflict,
                Retry,
                VerifyState,
                InspectDetails,
            ]
            .into_iter()
            .find(|n| n.as_str() == name)
            .unwrap()
        };
        for row in rows(include_str!(
            "../tests/fixtures/contracts/batch-recovery.json"
        )) {
            let failures: Vec<_> = row["failures"]
                .as_array()
                .unwrap()
                .iter()
                .map(|failure| {
                    Recovery::new(
                        outcome(failure["outcome"].as_str().unwrap()),
                        failure["safeToRepeat"].as_bool().unwrap(),
                        next(failure["nextAction"].as_str().unwrap()),
                        "fixture",
                    )
                })
                .collect();
            let succeeded = row["succeeded"].as_u64().unwrap() as usize;
            let verdict = Recovery::batch(succeeded, &failures).to_json();
            assert_eq!(verdict["outcome"], row["verdict"]["outcome"], "{row}");
            assert_eq!(
                verdict["safeToRepeat"], row["verdict"]["safeToRepeat"],
                "{row}"
            );
            assert_eq!(
                verdict["nextAction"]["code"], row["verdict"]["nextAction"],
                "{row}"
            );
        }
    }

    #[test]
    fn exit_names_and_codes_are_distinct() {
        for (index, exit) in Exit::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(exit.code()), index);
            assert_eq!(
                Exit::ALL.iter().filter(|e| e.name() == exit.name()).count(),
                1
            );
        }
    }
}
