use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    pub exit_code: i32,
    pub retryable: bool,
    pub details: Option<Box<Value>>,
    always_details: Option<Box<Value>>,
    hide_api_details: bool,
    pub recovery: Box<Value>,
}
impl Error {
    pub fn new(code: &'static str, message: impl Into<String>, exit_code: i32) -> Self {
        Self {
            code,
            message: message.into(),
            exit_code,
            retryable: false,
            details: None,
            always_details: None,
            hide_api_details: false,
            recovery: Box::new(derive(code, None, false)),
        }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("INVALID_INPUT", message, 2)
    }
    pub fn details(mut self, value: Value) -> Self {
        self.details = Some(Box::new(value));
        self
    }
    pub fn always(mut self, value: Value) -> Self {
        self.always_details = Some(Box::new(value));
        self
    }
    pub fn http(status: u16, message: impl Into<String>, details: Value, read: bool) -> Self {
        let (code, exit) = match status {
            401 => ("AUTH_FAILED", 3),
            403 => ("FORBIDDEN", 4),
            404 => ("NOT_FOUND", 2),
            409 => ("CONFLICT", 6),
            408 | 425 | 429 => ("NETWORK_ERROR", 5),
            500.. => ("API_ERROR", 5),
            _ => ("API_ERROR", 1),
        };
        let mut err = Self::new(code, message, exit).details(details);
        err.retryable = exit == 5;
        *err.recovery = derive(code, Some(status), read);
        err
    }
    pub fn network(msg: impl Into<String>, read: bool) -> Self {
        let mut err = Self::new("NETWORK_ERROR", msg, 5);
        err.retryable = true;
        *err.recovery = derive(err.code, None, read);
        err
    }
    /// Nested operations expose recovery metadata, but only show the
    /// individual API responses when the caller asks for verbose output.
    pub(crate) fn hide_api_details(&mut self) {
        self.hide_api_details = true;
    }

    pub fn to_json(&self, verbose: bool) -> Value {
        let mut v = json!({"code":self.code,"message":self.message,"retryable":self.retryable});
        merge(&mut v, &self.recovery);
        let visible = verbose || (self.code == "API_ERROR" && !self.hide_api_details);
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
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::new("IO_ERROR", e.to_string(), 1)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::new("JSON_ERROR", e.to_string(), 1)
    }
}

pub(crate) fn merge(target: &mut Value, source: &Value) {
    if let (Some(t), Some(s)) = (target.as_object_mut(), source.as_object()) {
        t.extend(s.clone())
    }
}
fn derive(code: &str, status: Option<u16>, read: bool) -> Value {
    let (outcome, safe, next, message) = match code {
        "INVALID_INPUT" => (
            "not-started",
            true,
            "fix-input",
            "Fix the input or options before re-running; repeating unchanged will fail the same way.",
        ),
        "AUTH_FAILED" => (
            if status.is_none() {
                "not-started"
            } else {
                "failed"
            },
            true,
            "fix-credentials",
            "Check the API key and auth resolution, then re-run. No change was applied.",
        ),
        "FORBIDDEN" => (
            "failed",
            true,
            "fix-permissions",
            "Verify the API key scope and endpoint permissions, then re-run. No change was applied.",
        ),
        "NOT_FOUND" => (
            "failed",
            true,
            "fix-input",
            "Check the endpoint and content id. The target was not found, so nothing changed.",
        ),
        "CONFLICT" => (
            "failed",
            false,
            "resolve-conflict",
            "Re-read the current state and resolve the conflict; retry only when repeating the write is safe.",
        ),
        "NETWORK_ERROR" if matches!(status, Some(425 | 429)) => (
            "failed",
            true,
            "retry",
            "The request was not applied. Wait, then retry.",
        ),
        "NETWORK_ERROR" if read => (
            "failed",
            true,
            "retry",
            "The read did not complete. Retry it.",
        ),
        "API_ERROR" if status.is_some_and(|s| (400..500).contains(&s)) => (
            "failed",
            true,
            "fix-input",
            "The server rejected the request; inspect the error details and fix the request before re-running.",
        ),
        "API_ERROR" if read => (
            "failed",
            true,
            "retry",
            "The read failed on the server side. Retry it.",
        ),
        "NETWORK_ERROR" | "API_ERROR" => (
            "unknown",
            false,
            "verify-state",
            "The outcome is unknown: the change may already have landed. Verify the current state before repeating the write.",
        ),
        _ => (
            "unknown",
            false,
            "inspect-details",
            "Inspect the error details and any partial results. For writes, verify the remote state before retrying.",
        ),
    };
    json!({"outcome":outcome,"safeToRepeat":safe,"nextAction":{"code":next,"message":message}})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_contract_is_sensitive_to_method_and_status() {
        for (status, read, exit, outcome, safe, action) in [
            (400, false, 1, "failed", true, "fix-input"),
            (401, false, 3, "failed", true, "fix-credentials"),
            (403, false, 4, "failed", true, "fix-permissions"),
            (404, false, 2, "failed", true, "fix-input"),
            (409, false, 6, "failed", false, "resolve-conflict"),
            (425, false, 5, "failed", true, "retry"),
            (429, false, 5, "failed", true, "retry"),
            (500, true, 5, "failed", true, "retry"),
            (500, false, 5, "unknown", false, "verify-state"),
            (307, false, 1, "unknown", false, "verify-state"),
        ] {
            let err = Error::http(status, "fixture", json!({"status":status}), read);
            assert_eq!(err.exit_code, exit);
            let v = err.to_json(false);
            assert_eq!(v["outcome"], outcome);
            assert_eq!(v["safeToRepeat"], safe);
            assert_eq!(v["nextAction"]["code"], action);
            assert_eq!(v.get("details").is_some(), err.code == "API_ERROR");
            assert_eq!(err.to_json(true)["details"]["status"], status);
        }
    }
}
