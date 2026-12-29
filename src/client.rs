//! A single transport for both APIs. Retries are explicit and reads only.
//! In particular a dropped POST response is never evidence that it is safe to replay.
use crate::{
    Error, Output, Result, Written,
    args::{
        Arguments, Matches, Number, PAGE_SIZE, WriteMode, WriteOperation, flag, option, page_size,
        required,
    },
    auth::Session,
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
fn check_mock_origin(url: &Url) -> Result<()> {
    if matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
        return Ok(());
    }
    Err(Error::invalid(
        "Operation unavailable in MICROCMS_CONTENT_MOCK_FILE. Only a loopback API can handle additional requests.",
    ))
}
fn url(session: &Session, api: Api, parts: &[&str], query: &Value) -> Result<Url> {
    let (name, suffix) = match api {
        Content => ("MICROCMS_CONTENT_API_BASE_URL", "microcms.io"),
        _ => ("MICROCMS_MANAGEMENT_API_BASE_URL", "microcms-management.io"),
    };
    let default = format!(
        "https://{}.{suffix}",
        session.service_domain.as_deref().unwrap_or_default()
    );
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
            && (host
                != format!(
                    "{}.{suffix}",
                    session.service_domain.as_deref().unwrap_or_default()
                )
                || url.port().is_some())
        {
            return Err(
                Error::invalid(format!("{name} points to a non-allowed host"))
                    .details(json!({"hostname":host})),
            );
        }
    }
    if session.key_source.is_saved() && matches!(host, "localhost" | "127.0.0.1") {
        return Err(Error::invalid(
            "Cannot forward a saved credential to a local server. Use a synthetic key for local testing.",
        ));
    }
    url.set_fragment(None);
    url.set_query(None);
    let version = if matches!(api, Media) { "v2" } else { "v1" };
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
fn auth(session: &Session) -> Result<&str> {
    if session.service_domain.is_none() {
        return Err(Error::invalid(
            "Service domain is required. Pass --service-domain or set MICROCMS_SERVICE_DOMAIN.",
        ));
    }
    session.api_key.as_deref().ok_or_else(|| {
        Error::credentials(
            "API key is required. Pass --api-key-stdin, set MICROCMS_API_KEY, or run auth login.",
        )
    })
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
fn network(e: reqwest::Error, session: &Session, access: Access) -> Error {
    if e.is_timeout() {
        Error::network(
            format!("Request timed out after {}ms", session.transport.timeout),
            access,
        )
    } else {
        Error::network(
            "Could not complete the API request. Check connectivity and the service domain.",
            access,
        )
    }
}
/// Sends a request that changes remote data. It is refused unless the
/// command line asked for `--execute`.
fn mutate(
    session: &Session,
    mode: WriteMode,
    api: Api,
    method: Method,
    parts: &[&str],
    query: &Value,
    body: &Value,
) -> Result<Output> {
    match mode {
        WriteMode::Execute => request(session, api, method, parts, query, body),
        WriteMode::Preview => Err(Error::invalid("A remote change requires --execute.")),
    }
}

fn request(
    session: &Session,
    api: Api,
    method: Method,
    parts: &[&str],
    query: &Value,
    body: &Value,
) -> Result<Output> {
    let key = auth(session)?;
    let store = env("MICROCMS_CONTENT_MOCK_FILE");
    if let Some(path) = store.as_deref() {
        let op = match (api, method.as_str(), parts) {
            (Content, "GET", [_]) => "list",
            (Content, "GET", _) => "get",
            (Content, "POST", _) => "create",
            (Content, "PATCH", _) => "update",
            (Content, "DELETE", _) => "delete",
            (Management, "GET", ["apis"]) => "apis",
            (Management, "GET", ["apis", _]) => "info",
            (Management, "PATCH", ["contents", _, _, "status"]) => "status",
            _ => "",
        };
        if !op.is_empty() {
            let path_parts = if matches!(api, Management) {
                &parts[1..]
            } else {
                parts
            };
            return mock::run(path, op, path_parts, query, body, session.diagnostics);
        }
    }
    let url = url(session, api, parts, query)?;
    if store.is_some() {
        check_mock_origin(&url)?;
    }
    let mut header =
        HeaderValue::from_str(key).map_err(|_| Error::invalid("Invalid characters in API key"))?;
    header.set_sensitive(true);
    let read = method == Method::GET;
    let access = if read { Access::Read } else { Access::Write };
    let transport = session.transport;
    let attempts = if read { transport.retry + 1 } else { 1 };
    for attempt in 1..=attempts {
        let mut req = http()?
            .request(method.clone(), url.clone())
            .header("X-MICROCMS-API-KEY", header.clone())
            .timeout(Duration::from_millis(transport.timeout));
        if let Some(path) = body.as_str() {
            req = req.multipart(upload(path)?)
        } else {
            req = req.header("Content-Type", "application/json");
            if !body.is_null() {
                req = req.body(body.to_string())
            }
        }
        let mut retry = None;
        let err = match req.send().map(|res| {
            let status = res.status().as_u16();
            let header = |k: &str| {
                res.headers()
                    .get(k)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            let id = header("x-request-id").map(|id| id.replace(key, "[redacted]"));
            retry = header("retry-after").as_deref().and_then(retry_after);
            (status, id, res.bytes())
        }) {
            Ok((_, _, Err(e))) => network(e, session, access),
            Ok((status, id, Ok(bytes))) => {
                if (200..300).contains(&status) {
                    if status == 204 && !read {
                        return Ok(Output::with_id(json!({}), id));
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
                    return Ok(Output::with_id(data, id));
                }
                let mut data = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
                if !data.is_object() {
                    data = json!({"body":data})
                }
                redact(&mut data, key);
                data["status"] = json!(status);
                data["requestId"] = json!(id);
                if let Some(ms) = retry {
                    data["retryAfterMs"] = json!(ms)
                }
                Error::http(
                    status,
                    format!("microCMS API request failed with status {status}"),
                    data,
                    access,
                )
            }
            Err(e) => network(e, session, access),
        };
        if err.retryable() && attempt < attempts {
            let jitter = jiff::Timestamp::now().subsec_nanosecond() as u64 % 100;
            let delay = retry
                .unwrap_or((250 << (attempt - 1)) + jitter)
                .min(transport.max_delay);
            if session.diagnostics {
                eprintln!(
                    "[retry] {} on attempt {attempt}/{attempts}, retrying attempt {} in {delay}ms",
                    err.kind(),
                    attempt + 1
                )
            }
            std::thread::sleep(Duration::from_millis(delay));
            continue;
        }
        if session.diagnostics && err.retryable() && !read && transport.retry > 0 {
            eprintln!(
                "[retry] skipped for {method}. Verify the remote state before repeating a write."
            )
        }
        return Err(err.detail(
            "retry",
            json!({"attempts":attempt,"retriesUsed":attempt-1,"maxAttempts":attempts,"policy":{"allowed":read,"reason":if read{"safe_method"}else{"unsafe_method"}}}),
        ));
    }
    Err(Error::internal("Retry loop terminated unexpectedly"))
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
fn get(session: &Session, api: Api, parts: &[&str], query: &Value) -> Result<Output> {
    request(session, api, Method::GET, parts, query, &Value::Null)
}
pub fn list_content(session: &Session, ep: &Endpoint, q: &Value) -> Result<Output> {
    get(session, Content, &[ep.as_str()], q)
}
pub fn get_content(session: &Session, ep: &Endpoint, id: &ContentId, q: &Value) -> Result<Output> {
    get(session, Content, &[ep.as_str(), id.as_str()], q)
}
pub fn list_content_meta(session: &Session, ep: &Endpoint, q: &Value) -> Result<Output> {
    get(session, Management, &["contents", ep.as_str()], q)
}
pub fn get_content_meta(session: &Session, ep: &Endpoint, id: &ContentId) -> Result<Output> {
    get(
        session,
        Management,
        &["contents", ep.as_str(), id.as_str()],
        &Value::Null,
    )
}
pub fn patch_content_status(
    session: &Session,
    mode: WriteMode,
    ep: &Endpoint,
    id: &ContentId,
    status: PublishStatus,
) -> Result<Output> {
    mutate(
        session,
        mode,
        Management,
        Method::PATCH,
        &["contents", ep.as_str(), id.as_str(), "status"],
        &Value::Null,
        &json!({"status":[status]}),
    )
}
pub fn patch_content_created_by(
    session: &Session,
    mode: WriteMode,
    ep: &Endpoint,
    id: &ContentId,
    member: &str,
) -> Result<Output> {
    mutate(
        session,
        mode,
        Management,
        Method::PATCH,
        &["contents", ep.as_str(), id.as_str(), "createdBy"],
        &Value::Null,
        &json!({"createdBy":member}),
    )
}
pub fn create_content(
    session: &Session,
    mode: WriteMode,
    ep: &Endpoint,
    data: &Value,
) -> Result<Output> {
    mutate(
        session,
        mode,
        Content,
        Method::POST,
        &[ep.as_str()],
        &Value::Null,
        data,
    )
}
pub fn update_content(
    session: &Session,
    mode: WriteMode,
    ep: &Endpoint,
    id: &ContentId,
    data: &Value,
) -> Result<Output> {
    mutate(
        session,
        mode,
        Content,
        Method::PATCH,
        &[ep.as_str(), id.as_str()],
        &Value::Null,
        data,
    )
}
pub fn delete_content(
    session: &Session,
    mode: WriteMode,
    ep: &Endpoint,
    id: &ContentId,
) -> Result<Output> {
    let mut out = mutate(
        session,
        mode,
        Content,
        Method::DELETE,
        &[ep.as_str(), id.as_str()],
        &Value::Null,
        &Value::Null,
    )?;
    let mut data = json!({"id":id,"deleted":true});
    merge(&mut data, &out.data);
    out.data = data;
    Ok(out)
}
pub fn list_apis(session: &Session) -> Result<Output> {
    get(session, Management, &["apis"], &Value::Null)
}
pub fn get_api_info(session: &Session, ep: &Endpoint) -> Result<Output> {
    get(session, Management, &["apis", ep.as_str()], &Value::Null)
}
pub fn create_api(
    session: &Session,
    mode: WriteMode,
    data: &Value,
    charge: bool,
) -> Result<Output> {
    mutate(
        session,
        mode,
        Management,
        Method::POST,
        &["apis"],
        &json!({"allowAdditionalCharge":charge.then_some(true)}),
        data,
    )
}
pub fn list_media(session: &Session, q: &Value) -> Result<Output> {
    get(session, Media, &["media"], q)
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

pub(crate) fn member_get(session: &Session, args: &MemberGet) -> Result<Output> {
    get(
        session,
        Management,
        &["members", &args.member],
        &Value::Null,
    )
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

pub(crate) fn media_list(session: &Session, args: &MediaList) -> Result<Output> {
    list_media(
        session,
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

pub(crate) fn media_upload(session: &Session, args: &MediaUpload) -> Result<Written> {
    let p = &args.path;
    match args.mode {
        WriteMode::Preview => {
            let file = std::fs::metadata(p).map_err(|_| {
                Error::invalid(format!("Could not read file: {p}")).details(json!({"path":p}))
            })?;
            if !file.is_file() {
                return Err(
                    Error::invalid(format!("Path is not a file: {p}")).details(json!({"path":p}))
                );
            }
            let operation = WriteOperation::MediaUpload;
            Ok(Written::Preview(Output::new(operation.describe(
                json!({"dryRun":true,"operation":operation.name(),"path":p,"size":file.len()}),
            ))))
        }
        WriteMode::Execute => mutate(
            session,
            args.mode,
            Management,
            Method::POST,
            &["media"],
            &Value::Null,
            &json!(p),
        )
        .map(Written::Done),
    }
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

pub(crate) fn media_delete(session: &Session, args: &MediaDelete) -> Result<Written> {
    let raw = &args.url;
    let url = Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .ok_or_else(|| {
            Error::invalid(format!("Invalid url: {raw}. Expected a valid http(s) URL."))
        })?
        .to_string();
    match args.mode {
        WriteMode::Preview => {
            let operation = WriteOperation::MediaDelete;
            Ok(Written::Preview(Output::new(operation.describe(
                json!({"dryRun":true,"operation":operation.name(),"url":url}),
            ))))
        }
        WriteMode::Execute => mutate(
            session,
            args.mode,
            Media,
            Method::DELETE,
            &["media"],
            &json!({"url":url}),
            &Value::Null,
        )
        .map(Written::Done),
    }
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
    fn even_short_keys_are_hidden_in_remote_error_text() {
        let mut data = json!({"context":[{"bad-abc":"key=abc"}]});
        redact(&mut data, "abc");
        assert_eq!(
            data,
            json!({"context":[{"bad-[redacted]":"key=[redacted]"}]})
        );
    }
}
