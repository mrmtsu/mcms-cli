//! A single transport for both APIs. Retries are explicit and reads only.
//! In particular a dropped POST response is never evidence that it is safe to replay.
use crate::{
    Error, Output, Result, Written,
    args::{
        Arguments, Execute, Matches, Number, PAGE_SIZE, TransportOptions, WriteMode,
        WriteOperation, flag, option, page_size, required,
    },
    auth::{ApiKey, Target},
    env,
    error::{Access, merge},
    mock,
    values::{ContentId, Endpoint, PublishStatus, is_dot_segment},
};
use clap::{Arg, ValueHint};
use reqwest::{
    Method, Url,
    blocking::{
        Client,
        multipart::{Form, Part},
    },
    header::HeaderValue,
};
use serde_json::{Value, json};
use std::{path::Path, sync::OnceLock, time::Duration};

const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

#[derive(Clone, Copy)]
enum Api {
    Content,
    Management,
    Media,
}
use Api::*;

/// What a request sends after its headers.
#[derive(Clone, Copy)]
enum Body<'a> {
    None,
    Json(&'a Value),
    /// The path of a local file, sent as a multipart form.
    File(&'a str),
}

/// A request before it is sent.
struct Call<'a> {
    api: Api,
    method: Method,
    parts: &'a [&'a str],
    query: &'a Value,
    body: Body<'a>,
    /// How the file-backed store answers this request, if it simulates it.
    simulated: Option<mock::Op<'a>>,
}

/// A request that passed every local check and can be sent, more than once
/// if it is a read.
struct Exchange<'a> {
    key: &'a str,
    header: HeaderValue,
    url: Url,
    method: Method,
    body: Body<'a>,
    timeout: u64,
}

enum Prepared<'a> {
    /// The file-backed store answered.
    Simulated(Output),
    Ready(Exchange<'a>),
}

/// The result of sending a request once.
enum Attempt {
    Done(Output),
    Failed {
        error: Error,
        /// The wait that the server asked for, in milliseconds.
        retry_after: Option<u64>,
    },
}

fn check_mock_origin(url: &Url) -> Result<()> {
    if matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
        return Ok(());
    }
    Err(Error::invalid(
        "Operation unavailable in MICROCMS_CONTENT_MOCK_FILE. Only a loopback API can handle additional requests.",
    ))
}
fn http() -> Result<&'static Client> {
    static CLIENT: OnceLock<std::result::Result<Client, reqwest::Error>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .no_proxy()
                .build()
        })
        .as_ref()
        .map_err(|_| Error::internal("Could not initialize HTTP client"))
}
fn retry_after(value: &str) -> Option<u64> {
    if let Ok(n) = value.parse::<u64>() {
        return Some(n.saturating_mul(1000));
    }
    let time = jiff::fmt::rfc2822::DateTimeParser::new()
        .parse_timestamp(value)
        .ok()?
        .as_millisecond();
    Some((time - jiff::Timestamp::now().as_millisecond()).max(0) as u64)
}
/// How long to wait after failed attempt number `attempt`, in milliseconds.
/// A wait that the server asked for replaces the doubling schedule. Neither
/// exceeds `max`.
fn retry_delay(attempt: u64, retry_after: Option<u64>, jitter: u64, max: u64) -> u64 {
    retry_after
        .unwrap_or((250 << (attempt - 1)) + jitter)
        .min(max)
}
fn upload(path: &str) -> Result<Form> {
    let data = std::fs::read(path).map_err(|_| {
        Error::invalid(format!("Could not read file: {path}")).details(json!({"path":path}))
    })?;
    let path = Path::new(path);
    let mime = match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    };
    let file = Part::bytes(data)
        .file_name(
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        )
        .mime_str(mime)
        .expect("known mime type");
    Ok(Form::new().part("file", file))
}
fn redact(v: &mut Value, key: &str) {
    match v {
        Value::String(s) if s.contains(key) => *s = s.replace(key, "[redacted]"),
        Value::Object(o) => {
            // Field names are also controlled by the responding service.
            for (name, mut value) in std::mem::take(o) {
                redact(&mut value, key);
                o.insert(name.replace(key, "[redacted]"), value);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| redact(v, key)),
        _ => {}
    }
}
/// What an error reports about retries: how often the request was sent and
/// whether it may be sent again automatically.
fn retry_report(attempt: u64, attempts: u64, access: Access) -> Value {
    let (allowed, reason) = match access {
        Access::Read => (true, "safe_method"),
        Access::Write => (false, "unsafe_method"),
    };
    json!({"attempts":attempt,"retriesUsed":attempt-1,"maxAttempts":attempts,"policy":{"allowed":allowed,"reason":reason}})
}

impl Exchange<'_> {
    fn network(&self, e: reqwest::Error, access: Access) -> Error {
        if e.is_timeout() {
            Error::network(
                format!("Request timed out after {}ms", self.timeout),
                access,
            )
        } else {
            Error::network(
                "Could not complete the API request. Check connectivity and the service domain.",
                access,
            )
        }
    }

    /// Sends the request once. `Err` is a problem that sending again cannot
    /// fix and that says nothing about retries.
    fn send(&self, access: Access) -> Result<Attempt> {
        let key = self.key;
        let mut req = http()?
            .request(self.method.clone(), self.url.clone())
            .header("X-MICROCMS-API-KEY", self.header.clone())
            .timeout(Duration::from_millis(self.timeout));
        req = match self.body {
            Body::File(path) => req.multipart(upload(path)?),
            Body::Json(data) => req
                .header("Content-Type", "application/json")
                .body(data.to_string()),
            Body::None => req.header("Content-Type", "application/json"),
        };
        let mut retry_after_ms = None;
        let error = match req.send().map(|res| {
            let status = res.status().as_u16();
            let header = |k: &str| {
                res.headers()
                    .get(k)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            let id = header("x-request-id").map(|id| id.replace(key, "[redacted]"));
            retry_after_ms = header("retry-after").as_deref().and_then(retry_after);
            (status, id, res.bytes())
        }) {
            Ok((_, _, Err(e))) => self.network(e, access),
            Ok((status, id, Ok(bytes))) => {
                if (200..300).contains(&status) {
                    if status == 204 && access == Access::Write {
                        return Ok(Attempt::Done(Output::with_id(json!({}), id)));
                    }
                    let data: Value = serde_json::from_slice(&bytes)
                        .ok()
                        .filter(|value: &Value| value.is_object() || value.is_array())
                        .ok_or_else(|| {
                            Error::http(
                                status,
                                "Expected a JSON object or array from microCMS.",
                                json!({"status":status,"requestId":id}),
                                access,
                            )
                        })?;
                    return Ok(Attempt::Done(Output::with_id(data, id)));
                }
                let mut data = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
                if !data.is_object() {
                    data = json!({"body":data})
                }
                redact(&mut data, key);
                data["status"] = json!(status);
                data["requestId"] = json!(id);
                if let Some(ms) = retry_after_ms {
                    data["retryAfterMs"] = json!(ms)
                }
                Error::http(
                    status,
                    format!("microCMS API request failed with status {status}"),
                    data,
                    access,
                )
            }
            Err(e) => self.network(e, access),
        };
        Ok(Attempt::Failed {
            error,
            retry_after: retry_after_ms,
        })
    }
}

/// A connection that can read from microCMS: the target, the API key and
/// the limits for each request. Its requests are all GET, and it holds the
/// only retry loop.
pub(crate) struct Reader {
    target: Target,
    key: Option<ApiKey>,
    transport: TransportOptions,
    /// Whether retry notes may go to standard error.
    diagnostics: bool,
}

impl Reader {
    pub fn new(
        target: Target,
        key: Option<ApiKey>,
        transport: TransportOptions,
        diagnostics: bool,
    ) -> Self {
        Self {
            target,
            key,
            transport,
            diagnostics,
        }
    }

    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn key(&self) -> Option<&ApiKey> {
        self.key.as_ref()
    }

    /// The name of the service, for reports and for files that record it.
    pub fn service_domain(&self) -> Option<&str> {
        let domain = self.target.service_domain.as_ref();
        domain.map(|domain| domain.as_str())
    }

    /// A connection that can also change remote data. It takes the proof
    /// that the command line said `--execute`.
    pub fn writer(&self, _: Execute) -> Writer<'_> {
        Writer { reader: self }
    }

    fn url(&self, api: Api, parts: &[&str], query: &Value) -> Result<Url> {
        let (name, suffix) = match api {
            Content => ("MICROCMS_CONTENT_API_BASE_URL", "microcms.io"),
            Management | Media => ("MICROCMS_MANAGEMENT_API_BASE_URL", "microcms-management.io"),
        };
        let domain = self.service_domain().unwrap_or_default();
        let default = format!("https://{domain}.{suffix}");
        let mut url = Url::parse(&env(name).unwrap_or(default))
            .map_err(|_| Error::invalid(format!("{name} must be a valid URL")))?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Error::invalid(format!(
                "{name} must not include username/password"
            )));
        }
        let host = url.host_str().unwrap_or_default();
        if !matches!(host, "localhost" | "127.0.0.1") || url.scheme() != "http" {
            if url.scheme() != "https" {
                return Err(Error::invalid(format!(
                    "{name} must use https for non-localhost origins"
                )));
            }
            if !matches!(host, "localhost" | "127.0.0.1")
                && (host != format!("{domain}.{suffix}") || url.port().is_some())
            {
                return Err(
                    Error::invalid(format!("{name} points to a non-allowed host"))
                        .details(json!({"hostname":host})),
                );
            }
        }
        if self.key.as_ref().is_some_and(ApiKey::is_saved)
            && matches!(host, "localhost" | "127.0.0.1")
        {
            return Err(Error::invalid(
                "Cannot forward a saved credential to a local server. Use a synthetic key for local testing.",
            ));
        }
        url.set_fragment(None);
        url.set_query(None);
        let version = match api {
            Media => "v2",
            Content | Management => "v1",
        };
        if parts.iter().any(|p| is_dot_segment(p)) {
            return Err(Error::invalid("Invalid API path segment"));
        }
        let path = parts
            .iter()
            .map(|p| percent_encoding::utf8_percent_encode(p, ESCAPE).to_string())
            .collect::<Vec<_>>()
            .join("/");
        url.set_path(&format!("/api/{version}/{path}"));
        if let Some(query) = query.as_object() {
            for (key, value) in query.iter().filter(|(_, v)| !v.is_null()) {
                let text = value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string());
                url.query_pairs_mut().append_pair(key, &text);
            }
        }
        Ok(url)
    }

    /// The API key, or why no request can be sent.
    fn credentials(&self) -> Result<&str> {
        if self.target.service_domain.is_none() {
            return Err(Error::invalid(
                "Service domain is required. Pass --service-domain or set MICROCMS_SERVICE_DOMAIN.",
            ));
        }
        self.key.as_ref().map(ApiKey::expose).ok_or_else(|| {
            Error::credentials(
                "API key is required. Pass --api-key-stdin, set MICROCMS_API_KEY, or run auth login.",
            )
        })
    }

    /// The checks that every request passes before it is sent, in this
    /// order: credentials, the file-backed store, the URL, the key header.
    fn prepare<'a>(&'a self, call: Call<'a>) -> Result<Prepared<'a>> {
        let key = self.credentials()?;
        let store = env("MICROCMS_CONTENT_MOCK_FILE");
        if let (Some(path), Some(op)) = (store.as_deref(), call.simulated) {
            let body = match call.body {
                Body::Json(data) => data,
                Body::None | Body::File(_) => &Value::Null,
            };
            return mock::run(path, op, call.query, body, self.diagnostics)
                .map(Prepared::Simulated);
        }
        let url = self.url(call.api, call.parts, call.query)?;
        if store.is_some() {
            check_mock_origin(&url)?;
        }
        let mut header = HeaderValue::from_str(key)
            .map_err(|_| Error::invalid("Invalid characters in API key"))?;
        header.set_sensitive(true);
        Ok(Prepared::Ready(Exchange {
            key,
            header,
            url,
            method: call.method,
            body: call.body,
            timeout: self.transport.timeout,
        }))
    }

    /// Sends a read, again after a failure that a retry can fix, up to the
    /// limit of `--retry`.
    fn get(
        &self,
        api: Api,
        parts: &[&str],
        query: &Value,
        simulated: Option<mock::Op>,
    ) -> Result<Output> {
        let call = Call {
            api,
            method: Method::GET,
            parts,
            query,
            body: Body::None,
            simulated,
        };
        let exchange = match self.prepare(call)? {
            Prepared::Simulated(output) => return Ok(output),
            Prepared::Ready(exchange) => exchange,
        };
        let attempts = self.transport.retry + 1;
        let mut attempt = 1;
        loop {
            let (error, retry_after) = match exchange.send(Access::Read)? {
                Attempt::Done(output) => return Ok(output),
                Attempt::Failed { error, retry_after } => (error, retry_after),
            };
            if !error.retryable() || attempt == attempts {
                return Err(error.detail("retry", retry_report(attempt, attempts, Access::Read)));
            }
            let jitter = jiff::Timestamp::now().subsec_nanosecond() as u64 % 100;
            let delay = retry_delay(attempt, retry_after, jitter, self.transport.max_delay);
            if self.diagnostics {
                eprintln!(
                    "[retry] {} on attempt {attempt}/{attempts}, retrying attempt {} in {delay}ms",
                    error.kind(),
                    attempt + 1
                )
            }
            std::thread::sleep(Duration::from_millis(delay));
            attempt += 1;
        }
    }

    pub fn list_content(&self, ep: &Endpoint, q: &Value) -> Result<Output> {
        self.get(Content, &[ep.as_str()], q, Some(mock::Op::List(ep)))
    }

    pub fn get_content(&self, ep: &Endpoint, id: &ContentId, q: &Value) -> Result<Output> {
        let parts = [ep.as_str(), id.as_str()];
        self.get(Content, &parts, q, Some(mock::Op::Get(ep, id)))
    }

    pub fn list_content_meta(&self, ep: &Endpoint, q: &Value) -> Result<Output> {
        self.get(Management, &["contents", ep.as_str()], q, None)
    }

    pub fn get_content_meta(&self, ep: &Endpoint, id: &ContentId) -> Result<Output> {
        let parts = ["contents", ep.as_str(), id.as_str()];
        self.get(Management, &parts, &Value::Null, None)
    }

    pub fn list_apis(&self) -> Result<Output> {
        self.get(Management, &["apis"], &Value::Null, Some(mock::Op::Apis))
    }

    pub fn get_api_info(&self, ep: &Endpoint) -> Result<Output> {
        let parts = ["apis", ep.as_str()];
        self.get(Management, &parts, &Value::Null, Some(mock::Op::Info(ep)))
    }

    pub fn list_media(&self, q: &Value) -> Result<Output> {
        self.get(Media, &["media"], q, None)
    }

    fn get_member(&self, member: &str) -> Result<Output> {
        self.get(Management, &["members", member], &Value::Null, None)
    }
}

/// A connection that can change remote data. It exists only after
/// `--execute`, and it sends each request exactly once: when the answer to
/// a write is lost, whether the change happened is unknown.
pub(crate) struct Writer<'a> {
    reader: &'a Reader,
}

impl Writer<'_> {
    fn mutate(
        &self,
        api: Api,
        method: Method,
        parts: &[&str],
        query: &Value,
        body: Body,
        simulated: Option<mock::Op>,
    ) -> Result<Output> {
        let reader = self.reader;
        let call = Call {
            api,
            method: method.clone(),
            parts,
            query,
            body,
            simulated,
        };
        let exchange = match reader.prepare(call)? {
            Prepared::Simulated(output) => return Ok(output),
            Prepared::Ready(exchange) => exchange,
        };
        match exchange.send(Access::Write)? {
            Attempt::Done(output) => Ok(output),
            Attempt::Failed { error, .. } => {
                if reader.diagnostics && error.retryable() && reader.transport.retry > 0 {
                    eprintln!(
                        "[retry] skipped for {method}. Verify the remote state before repeating a write."
                    )
                }
                Err(error.detail("retry", retry_report(1, 1, Access::Write)))
            }
        }
    }

    pub fn patch_content_status(
        &self,
        ep: &Endpoint,
        id: &ContentId,
        status: PublishStatus,
    ) -> Result<Output> {
        self.mutate(
            Management,
            Method::PATCH,
            &["contents", ep.as_str(), id.as_str(), "status"],
            &Value::Null,
            Body::Json(&json!({"status":[status]})),
            Some(mock::Op::Status(ep, id)),
        )
    }

    pub fn patch_content_created_by(
        &self,
        ep: &Endpoint,
        id: &ContentId,
        member: &str,
    ) -> Result<Output> {
        self.mutate(
            Management,
            Method::PATCH,
            &["contents", ep.as_str(), id.as_str(), "createdBy"],
            &Value::Null,
            Body::Json(&json!({"createdBy":member})),
            None,
        )
    }

    pub fn create_content(&self, ep: &Endpoint, data: &Value) -> Result<Output> {
        self.mutate(
            Content,
            Method::POST,
            &[ep.as_str()],
            &Value::Null,
            Body::Json(data),
            Some(mock::Op::Create(ep)),
        )
    }

    pub fn update_content(&self, ep: &Endpoint, id: &ContentId, data: &Value) -> Result<Output> {
        self.mutate(
            Content,
            Method::PATCH,
            &[ep.as_str(), id.as_str()],
            &Value::Null,
            Body::Json(data),
            Some(mock::Op::Update(ep, id)),
        )
    }

    pub fn delete_content(&self, ep: &Endpoint, id: &ContentId) -> Result<Output> {
        let mut out = self.mutate(
            Content,
            Method::DELETE,
            &[ep.as_str(), id.as_str()],
            &Value::Null,
            Body::None,
            Some(mock::Op::Delete(ep, id)),
        )?;
        let mut data = json!({"id":id,"deleted":true});
        merge(&mut data, &out.data);
        out.data = data;
        Ok(out)
    }

    pub fn create_api(&self, data: &Value, charge: bool) -> Result<Output> {
        self.mutate(
            Management,
            Method::POST,
            &["apis"],
            &json!({"allowAdditionalCharge":charge.then_some(true)}),
            Body::Json(data),
            None,
        )
    }

    fn upload_media(&self, path: &str) -> Result<Output> {
        self.mutate(
            Management,
            Method::POST,
            &["media"],
            &Value::Null,
            Body::File(path),
            None,
        )
    }

    fn delete_media(&self, url: &str) -> Result<Output> {
        self.mutate(
            Media,
            Method::DELETE,
            &["media"],
            &json!({"url":url}),
            Body::None,
            None,
        )
    }
}

/// What a command receives when its preview sends no request at all. A
/// preview gets only the target, so no API key is read for it. With
/// `--execute` the command gets a connection and the proof to write with.
pub(crate) enum PreviewOrWrite {
    Preview(Target),
    Write(Reader, Execute),
}

impl PreviewOrWrite {
    pub fn target(&self) -> &Target {
        match self {
            Self::Preview(target) => target,
            Self::Write(reader, _) => reader.target(),
        }
    }

    /// The connection to write with, unless this is a preview.
    pub fn writer(&self) -> Option<Writer<'_>> {
        match self {
            Self::Preview(_) => None,
            Self::Write(reader, proof) => Some(reader.writer(*proof)),
        }
    }
}

pub(crate) struct MemberGet {
    pub member: String,
}

impl Arguments for MemberGet {
    fn define() -> Vec<Arg> {
        vec![required("member", "Member ID")]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            member: m.required("member"),
        })
    }
}

pub(crate) fn member_get(reader: &Reader, args: &MemberGet) -> Result<Output> {
    reader.get_member(&args.member)
}

pub(crate) struct MediaList {
    pub limit: Number,
    pub image_only: bool,
    pub file_name: Option<String>,
    pub token: Option<String>,
}

impl Arguments for MediaList {
    fn define() -> Vec<Arg> {
        vec![
            page_size(),
            flag("image-only", "Return images only"),
            option("file-name", "NAME", "Filter by file name"),
            option("token", "TOKEN", "Next page token"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            limit: m.number(PAGE_SIZE),
            image_only: m.flag("image-only"),
            file_name: m.text("file-name"),
            token: m.text("token"),
        })
    }
}

pub(crate) fn media_list(reader: &Reader, args: &MediaList) -> Result<Output> {
    reader.list_media(
        &json!({"limit":args.limit.get()?,"imageOnly":args.image_only.then_some(true),"fileName":args.file_name,"token":args.token}),
    )
}

pub(crate) struct MediaUpload {
    pub mode: WriteMode,
    pub path: String,
}

impl Arguments for MediaUpload {
    fn define() -> Vec<Arg> {
        vec![required("path", "Local file").value_hint(ValueHint::FilePath)]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            path: m.required("path"),
        })
    }
}

pub(crate) fn media_upload(access: &PreviewOrWrite, args: &MediaUpload) -> Result<Written> {
    let p = &args.path;
    if let Some(writer) = access.writer() {
        return writer.upload_media(p).map(Written::Done);
    }
    let file = std::fs::metadata(p).map_err(|_| {
        Error::invalid(format!("Could not read file: {p}")).details(json!({"path":p}))
    })?;
    if !file.is_file() {
        return Err(Error::invalid(format!("Path is not a file: {p}")).details(json!({"path":p})));
    }
    let operation = WriteOperation::MediaUpload;
    Ok(Written::Preview(Output::new(operation.describe(
        json!({"dryRun":true,"operation":operation.name(),"path":p,"size":file.len()}),
    ))))
}

pub(crate) struct MediaDelete {
    pub mode: WriteMode,
    pub url: String,
}

impl Arguments for MediaDelete {
    fn define() -> Vec<Arg> {
        vec![
            option("url", "URL", "Media URL")
                .required(true)
                .value_hint(ValueHint::Url),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            url: m.required("url"),
        })
    }
}

pub(crate) fn media_delete(access: &PreviewOrWrite, args: &MediaDelete) -> Result<Written> {
    let raw = &args.url;
    let url = Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .ok_or_else(|| {
            Error::invalid(format!("Invalid url: {raw}. Expected a valid http(s) URL."))
        })?
        .to_string();
    if let Some(writer) = access.writer() {
        return writer.delete_media(&url).map(Written::Done);
    }
    let operation = WriteOperation::MediaDelete;
    Ok(Written::Preview(Output::new(operation.describe(
        json!({"dryRun":true,"operation":operation.name(),"url":url}),
    ))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_fallback_is_restricted_to_loopback() {
        for (origin, allowed) in [
            ("https://mock.microcms.io", false),
            ("https://mock.microcms-management.io", false),
            ("https://localhost.example.org", false),
            ("http://127.0.0.1:3000", true),
            ("http://localhost", true),
        ] {
            assert_eq!(
                check_mock_origin(&Url::parse(origin).unwrap()).is_ok(),
                allowed
            );
        }
    }

    #[test]
    fn retry_waits_double_and_respect_the_server_and_the_limit() {
        assert_eq!(retry_delay(1, None, 0, 3000), 250);
        assert_eq!(retry_delay(2, None, 99, 3000), 599);
        assert_eq!(retry_delay(5, None, 0, 3000), 3000);
        assert_eq!(retry_delay(1, Some(1200), 99, 3000), 1200);
        assert_eq!(retry_delay(1, Some(60_000), 0, 3000), 3000);
    }

    #[test]
    fn even_short_keys_are_hidden_in_remote_error_text() {
        let mut data = json!({"context":[{"bad-abc":"key=abc"}]});
        redact(&mut data, "abc");
        assert_eq!(
            data,
            json!({"context":[{"bad-[redacted]":"key=[redacted]"}]})
        );
    }
}
