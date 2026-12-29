use super::*;
use regex::Regex;
use std::sync::LazyLock;
use url::Url;

static PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https://[^\s"'<>\\]+"#).unwrap());

fn normalize(input: &str) -> Option<String> {
    let url = Url::parse(input).ok()?;
    Some(format!(
        "{}{}",
        url.origin().ascii_serialization(),
        url.path()
    ))
}

fn trim(input: &str) -> &str {
    let mut url = input;
    loop {
        url = url.trim_end_matches(|c| ".,;:!?。、；：！？".contains(c));
        if let Some(prefix) = url.strip_suffix(')').filter(|s| !s.contains('(')) {
            url = prefix;
        } else {
            return url;
        }
    }
}

#[derive(Hash, Eq, PartialEq, Debug)]
struct Place {
    endpoint: String,
    id: String,
    path: String,
}
type References = HashMap<String, IndexSet<Place>>;

fn collect(
    value: &Value,
    ep: &str,
    id: &str,
    path: &str,
    known: &HashSet<String>,
    found: &mut References,
) {
    match value {
        Value::String(s) => {
            let mut record = |url: String| {
                found.entry(url).or_default().insert(Place {
                    endpoint: ep.to_owned(),
                    id: id.to_owned(),
                    path: if path.is_empty() {
                        "(root)".into()
                    } else {
                        path.to_owned()
                    },
                });
            };
            for m in PATTERN.find_iter(s) {
                let candidate = trim(m.as_str());
                if let Ok(url) = Url::parse(candidate)
                    && url
                        .host_str()
                        .is_some_and(|h| h.ends_with(".microcms-assets.io"))
                    && let Some(url) = normalize(candidate)
                {
                    record(url);
                }
            }
            // Punctuation in filenames or adjacent Japanese text can make
            // the URL token ambiguous. Exact known substrings still count.
            if s.contains("://") {
                for url in known {
                    if s.contains(url) {
                        record(url.clone());
                    }
                }
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                collect(item, ep, id, &format!("{path}[{i}]"), known, found);
            }
        }
        Value::Object(obj) => {
            for (key, item) in obj {
                let child = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                collect(item, ep, id, &child, known, found);
            }
        }
        _ => {}
    }
}

fn media_pages(mut fetch: impl FnMut(&Value) -> Result<Value>) -> Result<(Vec<Value>, usize)> {
    let mut query = json!({"limit":100});
    let mut media = vec![];
    loop {
        let data = fetch(&query)?;
        if !data.is_object() {
            return Err(Error::api_shape("Unexpected media list response shape."));
        }
        let prior = media.len();
        media.extend(
            array(&data["media"])
                .iter()
                .filter(|v| v["url"].is_string())
                .cloned(),
        );
        let total = data["totalCount"]
            .as_u64()
            .map_or(media.len() - prior, |n| n as usize);
        let token = text(&data["token"]);
        if token.is_empty() || media.len() == prior || media.len() >= total {
            return Ok((media, total));
        }
        query = json!({"token":token});
    }
}

fn scan_endpoint(
    ep: &str,
    known: &HashSet<String>,
    found: &mut References,
    mut fetch: impl FnMut(usize) -> Result<Value>,
) -> Result<usize> {
    let mut offset = 0;
    loop {
        let data = fetch(offset)?;
        if !data.is_object() {
            return Err(Error::api("unexpected response shape"));
        }
        let Some(contents) = data["contents"].as_array() else {
            collect(
                &data,
                ep,
                data["id"].as_str().unwrap_or(ep),
                "",
                known,
                found,
            );
            return Ok(offset + 1);
        };
        for item in contents {
            collect(item, ep, text(&item["id"]), "", known, found);
        }
        offset += contents.len();
        if contents.is_empty()
            || data["totalCount"]
                .as_u64()
                .is_none_or(|n| offset as u64 >= n)
        {
            return Ok(offset);
        }
    }
}

fn classify(
    mut media: Vec<Value>,
    found: &References,
    complete: bool,
    max: usize,
) -> (Vec<Value>, usize) {
    media.retain(|item| !normalize(text(&item["url"])).is_some_and(|url| found.contains_key(&url)));
    let count = media.len();
    media.truncate(max);
    for item in &mut media {
        item["status"] = json!(if complete { "unreferenced" } else { "unknown" });
    }
    (media, count)
}

const MAX_EXAMPLES: Range = Range {
    id: "max-examples",
    min: 0,
    max: 1000,
};

pub(crate) struct MediaUnused {
    /// The names in `--endpoints`. A name given twice is scanned twice.
    endpoints: Vec<String>,
    max_examples: Number,
}

impl Arguments for MediaUnused {
    fn define() -> Vec<Arg> {
        vec![
            endpoints(),
            number(MAX_EXAMPLES, "Maximum examples (0-1000)").default_value("100"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        let names = m.text("endpoints").unwrap_or_default();
        let names = names.split(',').map(str::trim);
        Ok(Self {
            endpoints: names
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect(),
            max_examples: m.number(MAX_EXAMPLES),
        })
    }
}

pub(crate) fn media_unused(reader: &Reader, args: &MediaUnused) -> Result<Output> {
    let mut report = Report::default();
    report.warnings.push("Only published contents returned by the Content API were scanned. Media referenced only by drafts or from outside microCMS still appear as unreferenced candidates.".into());
    let (media, total) = media_pages(|query| reader.list_media(query).map(|o| report.take(o)))?;
    let mut endpoints = args.endpoints.clone();
    if endpoints.is_empty() {
        endpoints = schema::api_endpoints(&report.take(reader.list_apis()?))
            .iter()
            .map(Endpoint::to_string)
            .collect();
    }
    let known = media
        .iter()
        .filter_map(|v| normalize(text(&v["url"])))
        .collect();
    let mut found = References::new();
    let mut scanned = vec![];
    let mut failed = vec![];
    let mut records = 0;
    for ep in &endpoints {
        match scan_endpoint(ep, &known, &mut found, |offset| {
            reader
                .list_content(
                    &Endpoint::existing(ep),
                    &json!({"limit":100,"offset":offset}),
                )
                .map(|o| o.data)
        }) {
            Ok(n) => {
                records += n;
                scanned.push(ep.as_str());
            }
            Err(e) => {
                failed.push(ep.as_str());
                report.warnings.push(format!("Could not scan \"{ep}\" ({}); media without a found reference are reported as unknown, not unreferenced.",e.message()));
            }
        }
    }
    if scanned.is_empty() && !endpoints.is_empty() {
        return Err(Error::api_unreadable(format!(
            "Could not scan any endpoint, so media usage cannot be determined. Failed endpoints: {}.",
            failed.join(", ")
        )));
    }
    let max = args.max_examples.get()?.expect("default value") as usize;
    let checked = media.len();
    let complete = failed.is_empty();
    let (candidates, count) = classify(media, &found, complete, max);
    Ok(Output::with_id(
        json!({"operation":"media.unused","serviceDomain":reader.service_domain(),"checkedAt":now(),
        "scope":{"endpoints":scanned,"failedEndpoints":failed,"recordsScanned":records,"publishedOnly":true,"complete":complete},
        "summary":{"mediaTotal":total,"mediaChecked":checked,"referenced":checked-count,"unreferenced":if complete {count}else{0},"unknown":if complete {0}else{count}},
        "unreferencedCandidates":candidates,"candidatesTruncated":count>max,"warnings":report.warnings}),
        report.request_id,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Exit, error::Kind};
    const USED: &str = "https://images.microcms-assets.io/assets/service/photo.png";
    const UNUSED: &str = "https://files.microcms-assets.io/assets/service/file.pdf";

    #[test]
    fn nested_urls_punctuation_dedup_and_classification() {
        let paren = "https://images.microcms-assets.io/assets/service/photo(1).png";
        let mut found = References::new();
        let known = HashSet::from([paren.to_owned()]);
        let record = json!({
            "eyecatch":{"url":format!("{USED}?w=800#x")},
            "body":format!("<img src=\"{USED}\" /> {USED}"),
            "external":"https://example.org/ignored",
            "blocks":[{"image":{"url":USED}},{"caption":format!("({USED})。")},{"text":format!("{paren}。続き")}]
        });
        collect(&record, "posts", "p1", "", &known, &mut found);
        assert!(found.contains_key(paren));
        assert!(!found.contains_key("https://example.org/ignored"));
        assert_eq!(normalize("not a URL"), None);
        let places: Vec<_> = found[USED].iter().map(|p| p.path.as_str()).collect();
        assert_eq!(
            places,
            [
                "eyecatch.url",
                "body",
                "blocks[0].image.url",
                "blocks[1].caption"
            ]
        );
        for (complete, status) in [(false, "unknown"), (true, "unreferenced")] {
            let media = vec![
                json!({"url":USED}),
                json!({"url":paren}),
                json!({"url":UNUSED}),
            ];
            let (candidates, count) = classify(media, &found, complete, 1);
            assert_eq!(count, 1);
            assert_eq!(candidates, vec![json!({"url":UNUSED,"status":status})]);
        }
    }

    #[test]
    fn continuation_stops_at_total_or_empty_page() {
        for total in [1, 2, 3] {
            let mut calls = vec![];
            let (media, size) = media_pages(|query| {
                calls.push(query.clone());
                let items = match calls.len() {
                    1 => json!([{"url":USED}]),
                    2 => json!([{"url":UNUSED}]),
                    _ => json!([]),
                };
                Ok(json!({"media":items,"totalCount":total,"token":"next"}))
            })
            .unwrap();
            assert_eq!(size, total);
            assert_eq!(media.len(), total.min(2));
            assert_eq!(calls.len(), total);
            assert_eq!(calls[0], json!({"limit":100}));
            assert!(calls[1..].iter().all(|q| q == &json!({"token":"next"})));
        }
        let err = media_pages(|_| Ok(Value::Null)).unwrap_err();
        assert_eq!(err.kind(), Kind::Api);
    }

    #[test]
    fn offset_paging_object_api_and_late_failure() {
        let mut found = References::new();
        let known = HashSet::new();
        let mut offsets = vec![];
        let count=scan_endpoint("articles",&known,&mut found,|offset|{
            offsets.push(offset);
            Ok(json!({"contents":[{"id":format!("a{offset}"),"image":{"url":USED}}],"totalCount":2}))
        }).unwrap();
        assert_eq!(count, 2);
        assert_eq!(offsets, [0, 1]);
        assert_eq!(found[USED][1].id, "a1");
        let count = scan_endpoint("home", &known, &mut found, |_| {
            Ok(json!({"hero":{"url":UNUSED}}))
        })
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(found[UNUSED][0].id, "home");
        let err = scan_endpoint("partial", &known, &mut found, |offset| {
            if offset == 0 {
                Ok(json!({"contents":[{"id":"a"}],"totalCount":2}))
            } else {
                Err(Error::api_unreadable("late error"))
            }
        })
        .unwrap_err();
        assert_eq!(err.exit(), Exit::Network);
    }
}
