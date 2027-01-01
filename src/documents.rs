use crate::{
    Error, Output, Result,
    args::{
        Arguments, Matches, Number, OutputOptions, Range, TransportOptions, category, flag, number,
        required,
    },
    error::Access,
};
use clap::Arg;
use reqwest::{StatusCode, blocking::Client, header, redirect};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub(super) const CATEGORIES: [&str; 6] = [
    "content-api",
    "image-api",
    "management-api",
    "manual",
    "mcp-server",
    "tutorial",
];
static INDEX: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/documents.json")).expect("invalid document index")
});

#[derive(Clone, Copy)]
pub(super) struct Document {
    pub id: &'static str,
    pub title: &'static str,
}

impl Document {
    fn find(id: &str) -> Result<Self> {
        INDEX
            .get_key_value(id)
            .map(|(id, title)| Self { id, title })
            .ok_or_else(|| {
                Error::invalid("Unknown document ID. Use `microcms docs list` to find a page.")
            })
    }

    pub fn category(self) -> &'static str {
        self.id.split_once('/').unwrap().0
    }

    pub fn url(self) -> String {
        format!("https://document.microcms.io/{}.md", self.id)
    }

    fn fetch(self, timeout: Duration) -> Result<String> {
        let client = Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(redirect::Policy::none())
            .timeout(timeout)
            .build()
            .map_err(|_| {
                Error::network(
                    "Could not initialize the documentation client",
                    Access::Read,
                )
            })?;
        let response = client
            .get(self.url())
            .header(header::ACCEPT, "text/markdown")
            .send()
            .map_err(|_| Error::network("Could not reach document.microcms.io", Access::Read))?;
        let mime = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        validate_response(response.status(), mime)?;
        read_markdown(response)
            .map_err(|message| Error::http(200, message, json!({}), Access::Read))
    }
}

pub(super) fn entries(category: Option<&str>) -> impl Iterator<Item = Document> {
    INDEX
        .iter()
        .map(|(id, title)| Document { id, title })
        .filter(move |doc| category.is_none_or(|name| doc.category() == name))
}

const TITLES: Range = Range {
    id: "limit",
    min: 1,
    max: 1000,
};

pub(crate) struct List {
    category: Option<String>,
    limit: Number,
}

impl Arguments for List {
    fn define() -> Vec<Arg> {
        vec![category(), number(TITLES, "Maximum results (1-1000)")]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            category: m.text("category"),
            limit: m.number(TITLES),
        })
    }
}

pub(crate) fn list(output: &OutputOptions, args: &List) -> Result<Output> {
    let limit = args.limit.get()?.map_or(usize::MAX, |n| n as usize);
    let docs: Vec<_> = entries(args.category.as_deref()).collect();
    if !output.structured() {
        let lines = docs
            .iter()
            .take(limit)
            .map(|doc| format!("{}\t{}", doc.id, doc.title))
            .collect::<Vec<_>>();
        return Ok(Output::new(Value::String(lines.join("\n"))));
    }
    let mut counts = BTreeMap::new();
    for doc in &docs {
        *counts.entry(doc.category()).or_insert(0) += 1;
    }
    let categories: Vec<_> = counts
        .into_iter()
        .map(|(name, count)| json!({"category":name,"count":count}))
        .collect();
    let rows: Vec<_> = docs
        .iter()
        .take(limit)
        .map(|doc| json!({"id":doc.id,"title":doc.title,"category":doc.category(),"url":doc.url()}))
        .collect();
    Ok(Output::new(
        json!({"docs":rows,"categories":categories,"total":docs.len()}),
    ))
}

fn validate_response(status: StatusCode, content_type: &str) -> Result<()> {
    if status != StatusCode::OK {
        let message = format!("Document request returned HTTP {}", status.as_u16());
        return Err(match status.as_u16() {
            401 | 403 | 404 => Error::invalid(format!(
                "{message}. Check whether the page is still public at https://document.microcms.io/."
            )),
            code => Error::http(code, message, json!({"status":code}), Access::Read),
        });
    }
    if !content_type
        .split(';')
        .next()
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/markdown"))
    {
        return Err(Error::http(
            200,
            "Expected Markdown from document.microcms.io",
            json!({}),
            Access::Read,
        ));
    }
    Ok(())
}

fn read_markdown(reader: impl Read) -> std::result::Result<String, &'static str> {
    let mut body = String::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_string(&mut body)
        .map_err(|_| "Could not read the document as UTF-8")?;
    if body.len() as u64 > MAX_BYTES {
        return Err("Document exceeds 2 MiB");
    }
    let body = body.replace("\r\n", "\n");
    if body.trim().is_empty()
        || body
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err("Empty document or invalid control character");
    }
    Ok(body)
}

fn cache_root() -> Result<PathBuf> {
    ["MICROCMS_CLI_CONFIG_HOME", "XDG_CACHE_HOME"]
        .into_iter()
        .filter_map(env::var_os)
        .find(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|path| path.join(".cache")))
        .ok_or_else(|| Error::invalid("Set XDG_CACHE_HOME to a writable cache directory"))
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    PreferCache,
    Offline,
    Refresh,
}

fn load(
    root: &Path,
    doc: Document,
    mode: Mode,
    fetch: impl FnOnce() -> Result<String>,
) -> Result<(String, &'static str)> {
    let base = root.join("mcms-cli");
    let dir = base.join("documents-v1");
    let path = dir.join(format!("{}.md", doc.id.replace('/', ".")));
    if base.is_symlink() || dir.is_symlink() || path.is_symlink() {
        return Err(Error::invalid("Refusing a symlink in the document cache"));
    }
    if path.try_exists()? {
        if !path.is_file() {
            return Err(Error::invalid(
                "Expected a regular file in the document cache",
            ));
        }
        if mode != Mode::Refresh {
            let body = read_markdown(fs::File::open(path)?)
                .map_err(|msg| Error::invalid(format!("{msg}. Retry with --refresh.")))?;
            return Ok((body, "cache"));
        }
    }
    if mode == Mode::Offline {
        return Err(Error::invalid(format!(
            "No cached document. Run `microcms docs get {}` once while online.",
            doc.id
        )));
    }
    let body = fetch()?;
    fs::create_dir_all(&dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    tmp.write_all(body.as_bytes())?;
    if mode == Mode::Refresh {
        tmp.persist(path).map_err(|e| e.error)?;
    } else if let Err(e) = tmp.persist_noclobber(path)
        && e.error.kind() != ErrorKind::AlreadyExists
    {
        return Err(e.error.into());
    }
    Ok((body, "official"))
}

fn render(doc: Document, mut body: String, source: &str, max: Option<usize>, json: bool) -> Value {
    let length = body.chars().count();
    if let Some(limit) = max
        && let Some((offset, _)) = body.char_indices().nth(limit)
    {
        body.truncate(offset);
    }
    if !json {
        return Value::String(body);
    }
    json!({
        "id":doc.id, "title":doc.title, "category":doc.category(), "url":doc.url(),
        "source":source, "markdown":body, "originalLength":length,
        "truncated":max.is_some_and(|limit| limit < length)
    })
}

const MAX_CHARS: Range = Range {
    id: "max-chars",
    min: 1,
    max: 1_000_000,
};

pub(crate) struct Get {
    id: String,
    mode: Mode,
    max_chars: Number,
}

impl Arguments for Get {
    const EXAMPLE: Option<&'static str> = Some("microcms docs get manual/getting-started --json");

    fn define() -> Vec<Arg> {
        vec![
            required("id", "Documentation ID from docs list or search"),
            flag("offline", "Read the local cache only").conflicts_with("refresh"),
            flag("refresh", "Fetch a fresh copy"),
            number(MAX_CHARS, "Maximum characters to return (1-1000000)"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        let mode = match (m.flag("offline"), m.flag("refresh")) {
            (false, false) => Mode::PreferCache,
            (true, false) => Mode::Offline,
            (false, true) => Mode::Refresh,
            (true, true) => unreachable!("clap rejects the pair"),
        };
        Ok(Self {
            id: m.required("id"),
            mode,
            max_chars: m.number(MAX_CHARS),
        })
    }
}

pub(crate) fn get(
    output: &OutputOptions,
    transport: TransportOptions,
    args: &Get,
) -> Result<Output> {
    let doc = Document::find(&args.id)?;
    let max = args.max_chars.get()?.map(|n| n as usize);
    let (body, source) = load(&cache_root()?, doc, args.mode, || {
        doc.fetch(Duration::from_millis(transport.timeout))
    })?;
    Ok(Output::new(render(
        doc,
        body,
        source,
        max,
        output.structured(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_fetch() -> Result<String> {
        panic!("a cached or offline request must never access the network")
    }

    #[test]
    fn ids_are_safe_for_urls_and_cache_filenames() {
        let mut categories: Vec<_> = entries(None).map(Document::category).collect();
        categories.dedup();
        assert_eq!(categories, CATEGORIES);
        for doc in entries(None) {
            assert!(doc.id.contains('/'));
            assert!(doc.id.split('/').all(|s| !s.is_empty()
                && s.bytes().all(|c| c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || matches!(c, b'_' | b'-'))));
            assert!(!doc.title.trim().is_empty());
            assert!(!doc.title.chars().any(char::is_control));
        }
        for invalid in [
            "manual/../etc",
            "manual/%2F",
            "https://other.example/page.md",
            "manual/getting-started?token=abc",
        ] {
            assert!(Document::find(invalid).is_err());
        }
        let page = Document::find("tutorial/astro/astro-getting-started").unwrap();
        assert_eq!(page.category(), "tutorial");
        assert_eq!(
            page.url(),
            "https://document.microcms.io/tutorial/astro/astro-getting-started.md"
        );
    }

    #[test]
    fn list_counts_all_matching_pages_before_limit() {
        let (output, command) =
            crate::args::parse_line("docs list --category tutorial --limit 1 --json").unwrap();
        let crate::args::Command::DocsList(args) = command else {
            panic!("expected docs list")
        };
        let data = list(&output, &args).unwrap().data;
        assert_eq!(data["docs"].as_array().unwrap().len(), 1);
        assert_eq!(data["docs"][0]["category"], "tutorial");
        assert_eq!(data["categories"].as_array().unwrap().len(), 1);
        assert_eq!(data["categories"][0]["count"], data["total"]);
        assert!(data["total"].as_u64().unwrap() > 1);
    }

    #[test]
    fn rejects_redirects_partial_responses_and_non_markdown() {
        let markdown = "text/markdown; charset=utf-8";
        assert!(validate_response(StatusCode::OK, markdown).is_ok());
        for status in [
            StatusCode::FOUND,
            StatusCode::TEMPORARY_REDIRECT,
            StatusCode::PARTIAL_CONTENT,
        ] {
            assert!(validate_response(status, markdown).is_err());
        }
        for content_type in ["", "text/html", "text/markdown-fake"] {
            assert!(validate_response(StatusCode::OK, content_type).is_err());
        }
        assert!(
            validate_response(StatusCode::TOO_MANY_REQUESTS, markdown)
                .unwrap_err()
                .retryable()
        );
    }

    #[test]
    fn an_unavailable_public_page_never_blames_the_api_key() {
        for status in [
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
        ] {
            let error = validate_response(status, "text/markdown").unwrap_err();
            let report = error.to_json(true).to_string().to_lowercase();
            assert!(report.contains("still public"), "{report}");
            for advice in ["api key", "api_key", "auth", "permission", "credential"] {
                assert!(!report.contains(advice), "{report}");
            }
        }
    }

    #[test]
    fn rejects_oversized_non_utf8_and_unsafe_terminal_data() {
        assert!(read_markdown(std::io::repeat(b'a')).is_err());
        for invalid in [b" \n".as_slice(), b"\xff", b"abc\x1b]0;title", b"abc\rdef"] {
            assert!(read_markdown(invalid).is_err());
        }
        assert_eq!(
            read_markdown(b"# Example\r\n\tHello".as_slice()).unwrap(),
            "# Example\n\tHello"
        );
    }

    #[test]
    fn offline_and_refresh_are_explicit_and_never_cache_truncated_text() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let page = Document::find("manual/getting-started").unwrap();
        assert!(load(root, page, Mode::Offline, no_fetch).is_err());
        assert!(!root.join("mcms-cli").exists());

        let (body, source) = load(root, page, Mode::PreferCache, || Ok("文📖書".into())).unwrap();
        assert_eq!(source, "official");
        let data = render(page, body, source, Some(2), true);
        assert_eq!(data["markdown"], "文📖");
        assert_eq!(data["originalLength"], 3);
        assert_eq!(data["truncated"], true);
        assert_eq!(
            load(root, page, Mode::PreferCache, no_fetch).unwrap().0,
            "文📖書"
        );

        assert!(
            load(root, page, Mode::Refresh, || Err(Error::network(
                "failed",
                Access::Read
            )))
            .is_err()
        );
        assert_eq!(
            load(root, page, Mode::Offline, no_fetch).unwrap(),
            ("文📖書".to_owned(), "cache")
        );
        load(root, page, Mode::Refresh, || Ok("updated".into())).unwrap();
        assert_eq!(
            load(root, page, Mode::Offline, no_fetch).unwrap().0,
            "updated"
        );
    }

    #[test]
    fn does_not_replace_existing_files_on_cache_miss() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let page = Document::find("manual/getting-started").unwrap();
        let dir = root.join("mcms-cli/documents-v1");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("manual.getting-started.md");
        load(root, page, Mode::PreferCache, || {
            fs::write(&path, "concurrent")?;
            Ok("late".into())
        })
        .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "concurrent");
        fs::write(&path, b"\x1b").unwrap();
        assert!(load(root, page, Mode::PreferCache, no_fetch).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinks_even_on_refresh() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let page = Document::find("manual/getting-started").unwrap();
        let dir = root.join("mcms-cli/documents-v1");
        fs::create_dir_all(&dir).unwrap();
        let target = root.join("untouched");
        fs::write(&target, "private").unwrap();
        symlink(&target, dir.join("manual.getting-started.md")).unwrap();
        for mode in [Mode::Offline, Mode::PreferCache, Mode::Refresh] {
            assert!(load(root, page, mode, no_fetch).is_err());
        }
        assert_eq!(fs::read_to_string(target).unwrap(), "private");
    }
}
