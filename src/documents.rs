//! The index is embedded. Article text is read only from a verified user cache.
//! Never execute any code from the downloaded tarball, or send tenant headers.
use crate::{Error, Result, env};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{LazyLock, mpsc},
    time::Duration,
};
static INDEX: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../assets/documents.json")).unwrap());
pub struct Provider {
    pub source: &'static str,
    pub warnings: Vec<String>,
    rpc: Option<Rpc>,
}
impl Provider {
    pub fn new(source: &str) -> Result<Self> {
        let mut p = Self {
            source: if source == "local" { "local" } else { "mcp" },
            warnings: vec![],
            rpc: None,
        };
        if source != "local"
            && let Some(command) = env("MICROCMS_DOC_MCP_COMMAND")
        {
            match Rpc::open(&command) {
                Ok(rpc) => p.rpc = Some(rpc),
                Err(err) if source == "auto" => {
                    p.source = "local";
                    p.warnings.push(format!(
                        "MCP source is unavailable, fell back to local source: {err}"
                    ))
                }
                Err(err) => return Err(err),
            }
        }
        Ok(p)
    }
    pub fn list(&mut self, category: Option<&str>, limit: usize) -> Result<Vec<(String, String)>> {
        let mut docs = vec![];
        if let Some(rpc) = &mut self.rpc {
            let args = category.map_or(json!({}), |c| json!({"category":c}));
            let raw = rpc.call("list_documents", args)?;
            let result: Value = serde_json::from_str(&raw)
                .map_err(|_| Error::invalid("MCP list_documents returned non-JSON payload"))?;
            if !result.is_object() {
                return Err(Error::invalid(
                    "MCP list_documents returned invalid payload",
                ));
            }
            for row in result["categories"].as_array().into_iter().flatten() {
                if let Some(cat) = row["category"].as_str().filter(|cat| !cat.is_empty()) {
                    add(&mut docs, cat, &row["files"])
                }
            }
        } else if self.warnings.is_empty() {
            for (cat, files) in INDEX["categories"].as_object().unwrap() {
                if category.is_none_or(|filter| filter == cat) {
                    add(&mut docs, cat, files)
                }
            }
        }
        docs.truncate(limit);
        Ok(docs)
    }
    pub fn get(&mut self, category: &str, file: &str) -> Result<String> {
        let raw = if let Some(rpc) = &mut self.rpc {
            rpc.call(
                "search_document",
                json!({"category":category,"filename":file}),
            )?
        } else {
            article(category, file, self.source == "local")?
        };
        let raw = raw.replace("\r\n", "\n");
        let raw = raw.trim();
        if raw.starts_with("カテゴリー:")
            && let Some(i) = raw.find("\n---\n")
        {
            return Ok(raw[i + 1..].trim().into());
        }
        Ok(raw.into())
    }
}
fn add(docs: &mut Vec<(String, String)>, cat: &str, files: &Value) {
    docs.extend(
        files
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| (cat.into(), s.into())),
    )
}
fn verified(data: &[u8]) -> bool {
    INDEX["sha512"] == format!("{:x}", Sha512::digest(data))
}
fn package(offline: bool) -> Result<Vec<u8>> {
    let root = std::env::var_os("MICROCMS_CLI_CONFIG_HOME")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".cache"))
        .join("mcms-cli");
    let path = root.join(format!(
        "documents-{}.tgz",
        INDEX["version"].as_str().unwrap()
    ));
    if let Ok(file) = std::fs::File::open(&path) {
        let mut v = vec![];
        file.take(2_000_000).read_to_end(&mut v)?;
        if verified(&v) {
            return Ok(v);
        }
        return Err(Error::invalid(format!(
            "Document cache SHA-512 mismatch: {}",
            path.display()
        )));
    }
    let err = || {
        Error::invalid(format!(
            "Verified documentation unavailable. Cache {} at {} for offline use.",
            INDEX["url"].as_str().unwrap(),
            path.display()
        ))
    };
    if offline {
        return Err(err());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| err())?;
    let res = client
        .get(INDEX["url"].as_str().unwrap())
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|_| err())?;
    let mut v = vec![];
    res.take(2_000_000).read_to_end(&mut v)?;
    if !verified(&v) {
        return Err(Error::invalid("Document download SHA-512 mismatch"));
    }
    std::fs::create_dir_all(root)?;
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)?;
    f.write_all(&v)?;
    drop(f);
    std::fs::rename(tmp, path)?;
    Ok(v)
}
fn article(category: &str, file: &str, offline: bool) -> Result<String> {
    let Some(name) = INDEX["categories"][category]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(
            INDEX["nested"][category]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        )
        .find(|f| f.trim() == file)
    else {
        return Err(Error::invalid(format!(
            "MCP tool call failed (search_document): ファイル \"{file}\" が見つかりません"
        )));
    };
    let bytes = package(offline)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes.as_slice()));
    let base = format!("package/docs/{category}/");
    let intro = match category {
        "content-api" => "コンテンツAPIとは",
        "management-api" => "マネジメントAPIとは",
        _ => "",
    };
    let mut body = String::new();
    let mut prefix = String::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_string_lossy().into_owned();
        if path == format!("{base}{name}") {
            entry.read_to_string(&mut body)?;
        }
        if !intro.is_empty() && path == format!("{base}{intro}.md") {
            let s = if path == format!("{base}{name}") {
                body.clone()
            } else {
                let mut content = String::new();
                entry.read_to_string(&mut content)?;
                content
            };
            prefix = format!("【{intro}】\n{s}\n\n---\n");
        }
    }
    if body.is_empty() {
        return Err(Error::invalid("Document missing from verified package"));
    }
    Ok(format!(
        "{prefix}カテゴリー: {category}\nファイル: {file}\n\n{body}"
    ))
}

struct Rpc {
    child: Child,
    read: mpsc::Receiver<Value>,
    seq: u64,
}
impl Drop for Rpc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
const MAX_FRAME: u64 = 16_777_216;

fn frame_line(input: &mut impl BufRead) -> Option<String> {
    let mut line = String::new();
    let size = input
        .by_ref()
        .take(MAX_FRAME + 1)
        .read_line(&mut line)
        .ok()?;
    (size != 0 && size as u64 <= MAX_FRAME).then_some(line)
}

fn frame(input: &mut impl BufRead) -> Option<Value> {
    let mut line = frame_line(input)?;
    while line.trim().is_empty() {
        line = frame_line(input)?;
    }
    if line.to_lowercase().starts_with("content-length:") {
        let size: usize = line.split_once(':')?.1.trim().parse().ok()?;
        if size as u64 > MAX_FRAME {
            return None;
        }
        while !frame_line(input)?.trim().is_empty() {}
        let mut data = vec![0; size];
        input.read_exact(&mut data).ok()?;
        serde_json::from_slice(&data).ok()
    } else {
        serde_json::from_str(&line).ok()
    }
}

impl Rpc {
    fn launch_error(command: &str, err: std::io::Error) -> Error {
        let reason = if err.kind() == std::io::ErrorKind::NotFound {
            format!("spawn {command} ENOENT")
        } else {
            err.to_string()
        };
        Error::invalid(format!(
            "MCP tool call failed (fetch_general): Failed to launch MCP server command \"{command}\": {reason}"
        ))
    }

    fn open(command: &str) -> Result<Self> {
        let extension = std::path::Path::new(command)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let mut cmd = if ["js", "mjs", "cjs"]
            .iter()
            .any(|ext| extension.eq_ignore_ascii_case(ext))
        {
            let mut cmd = Command::new("node");
            cmd.arg(command);
            cmd
        } else {
            // Under some process emulators, spawning a missing absolute path
            // can appear to succeed until the first write to the child's pipe.
            let path = std::path::Path::new(command);
            if path.is_absolute() && matches!(path.try_exists(), Ok(false)) {
                return Err(Self::launch_error(
                    command,
                    std::io::ErrorKind::NotFound.into(),
                ));
            }
            Command::new(command)
        };
        cmd.env_clear();
        for k in [
            "PATH",
            "HOME",
            "USERPROFILE",
            "TMPDIR",
            "TMP",
            "TEMP",
            "SYSTEMROOT",
            "COMSPEC",
            "WINDIR",
            "LANG",
            "LC_ALL",
        ] {
            if let Some(val) = std::env::var_os(k) {
                cmd.env(k, val);
            }
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| Self::launch_error(command, err))?;
        let mut input = BufReader::new(child.stdout.take().unwrap());
        let (tx, read) = mpsc::sync_channel(8);
        std::thread::spawn(move || {
            while let Some(v) = frame(&mut input) {
                if tx.send(v).is_err() {
                    break;
                }
            }
        });
        let mut rpc = Self {
            child,
            read,
            seq: 0,
        };
        rpc.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"mcms-cli","version":"0.1.0"}}))?;
        rpc.send(json!({"jsonrpc":"2.0","method":"notifications/initialized","params":{}}))?;
        rpc.call("fetch_general", json!({}))?;
        Ok(rpc)
    }
    fn send(&mut self, v: Value) -> Result<()> {
        writeln!(self.child.stdin.as_mut().unwrap(), "{v}")?;
        Ok(())
    }
    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.seq += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params}))?;
        let start = std::time::Instant::now();
        loop {
            let remaining = Duration::from_secs(5).saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err(Error::invalid(format!("MCP request timed out: {method}")));
            }
            let mut reply = self
                .read
                .recv_timeout(remaining)
                .map_err(|_| Error::invalid(format!("MCP request timed out: {method}")))?;
            if reply["id"] != self.seq {
                continue;
            }
            if let Some(error) = reply.get("error").filter(|err| !err.is_null()) {
                let mut reason = error["message"]
                    .as_str()
                    .unwrap_or("MCP request failed")
                    .to_owned();
                if let Some(data) = error.get("data") {
                    reason.push_str(&format!(" ({})", crate::js_json::compact_json(data)));
                }
                return Err(Error::invalid(reason));
            }
            return Ok(reply["result"].take());
        }
    }
    fn call(&mut self, name: &str, args: Value) -> Result<String> {
        let data = self
            .request("tools/call", json!({"name":name,"arguments":args}))
            .map_err(|e| Error::invalid(format!("MCP tool call failed ({name}): {e}")))?;
        if let Some(s) = data.as_str() {
            return Ok(s.into());
        }
        let text: Vec<_> = data["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["type"] == "text")
            .filter_map(|v| v["text"].as_str())
            .collect();
        if text.is_empty() {
            return Err(Error::invalid(format!(
                "MCP tool call failed ({name}): MCP tool \"{name}\" returned unsupported response payload"
            )));
        }
        Ok(text.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_length_prefixed_and_line_delimited_frames_on_one_pipe() {
        let first = r#"{"id":1,"result":"文書"}"#;
        let wire = format!(
            "\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{first}\r\n  \n{{\"id\":2}}\n",
            first.len()
        );
        let mut input = wire.as_bytes();
        assert_eq!(frame(&mut input).unwrap()["result"], "文書");
        assert_eq!(frame(&mut input).unwrap()["id"], 2);
        assert_eq!(frame(&mut input), None);
        assert_eq!(
            frame(&mut b"Content-Length: 16777217\r\n\r\n".as_slice()),
            None
        );
        assert_eq!(frame(&mut b"Content-Length: 8\r\n\r\n{}".as_slice()), None);
    }
}
