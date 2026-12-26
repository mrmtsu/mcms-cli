//! managed-json/v1 on disk. The manifest hashes the logical payload, not the
//! formatted file. Key collation and number formatting must agree with the old CLI.

use super::{SYSTEM_FIELDS, nonempty, object_file};
use crate::{Error, Result, locale_cmp, read_json, schema};
use indexmap::IndexMap;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

fn newline(text: &mut String, depth: usize, pretty: bool) {
    if pretty {
        text.push('\n');
        for _ in 0..depth {
            text.push_str("  ")
        }
    }
}

// JSON.stringify enumerates array-index names ahead of ordinary string keys.
fn index_key(name: &str) -> u32 {
    if name.starts_with('+') || name.len() > 1 && name.starts_with('0') {
        return u32::MAX;
    }
    name.parse().unwrap_or(u32::MAX)
}

fn render(text: &mut String, v: &Value, depth: usize, pretty: bool) {
    match v {
        Value::Object(map) => {
            text.push('{');
            let mut keys: Vec<_> = map.keys().collect();
            if pretty {
                keys.sort_by_key(|k| index_key(k))
            } else {
                keys.sort_by(|l, r| locale_cmp(l, r))
            }
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    text.push(',')
                }
                newline(text, depth + 1, pretty);
                text.push_str(&serde_json::to_string(key).unwrap());
                text.push_str(if pretty { ": " } else { ":" });
                render(text, &map[*key], depth + 1, pretty);
            }
            if !map.is_empty() {
                newline(text, depth, pretty)
            }
            text.push('}');
        }
        Value::Array(values) => {
            text.push('[');
            for (i, value) in values.iter().enumerate() {
                if i > 0 {
                    text.push(',')
                }
                newline(text, depth + 1, pretty);
                render(text, value, depth + 1, pretty);
            }
            if !values.is_empty() {
                newline(text, depth, pretty)
            }
            text.push(']');
        }
        Value::Number(n) => text.push_str(ryu_js::Buffer::new().format(n.as_f64().unwrap())),
        _ => text.push_str(&v.to_string()),
    }
}

pub(super) fn hash(value: &Value) -> String {
    let mut text = String::new();
    render(&mut text, value, 0, false);
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(super) fn json_file(value: &Value) -> String {
    let mut text = String::new();
    render(&mut text, value, 0, true);
    text.push('\n');
    text
}

pub(super) fn payload(schema: &Value, record: &Value) -> Value {
    let mut data = json!({});
    let mut known = HashSet::new();
    for field in schema::fields(schema) {
        let Some(key) = field["fieldId"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(value) = record.get(key) else {
            continue;
        };
        known.insert(key);
        data[key] = match schema::kind(&field["kind"]).as_str() {
            "relation" if !value["id"].is_null() => value["id"].clone(),
            "media" if !value["url"].is_null() => value["url"].clone(),
            "relationlist" => Value::Array(
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item.as_str().or_else(|| item["id"].as_str()))
                    .map(|id| json!(id))
                    .collect(),
            ),
            "select" if schema::multiple(field) => match value {
                Value::Array(_) => value.clone(),
                Value::Null => json!([]),
                _ => json!([value]),
            },
            "select" => match value {
                Value::Array(a) if a.is_empty() => continue,
                Value::Array(a) => a[0].clone(),
                _ if value.is_null() || value == "" => continue,
                _ => value.clone(),
            },
            _ => value.clone(),
        };
    }
    for (key, value) in record.as_object().into_iter().flatten() {
        if !known.contains(key.as_str()) && !SYSTEM_FIELDS.contains(&key.as_str()) {
            data[key] = value.clone();
        }
    }
    data
}

pub(super) struct Layout {
    pub endpoint: String,
    pub schema: PathBuf,
    pub manifest: PathBuf,
    records: PathBuf,
    deletions: PathBuf,
}

// Service-provided endpoint names and response IDs must be single path components.
fn check_name(name: &str) -> Result<()> {
    if matches!(name, "" | "." | "..") || name.contains(['/', '\\', ':', '\0']) {
        return Err(Error::invalid(format!(
            "Unsafe managed path component: {name}"
        )));
    }
    Ok(())
}

fn ensure_not_symlink(path: &Path) -> Result<()> {
    if path.is_symlink() {
        return Err(Error::invalid(format!(
            "Managed path must not be a symbolic link: {}",
            path.display()
        )));
    }
    Ok(())
}

#[derive(Debug)]
pub(super) struct Local {
    pub id: String,
    pub file: String,
    pub payload: Option<Value>,
}
impl Local {
    pub fn selected(&self, ids: &[String]) -> bool {
        ids.is_empty()
            || ids
                .iter()
                .any(|s| s == &self.id || s.strip_suffix(".json") == Some(&self.id))
    }
}

pub(super) struct Manifest {
    pub records: IndexMap<String, Value>,
    headers: Value,
}

impl Manifest {
    pub fn new(endpoint: &str) -> Self {
        Self {
            records: IndexMap::new(),
            headers: json!({"formatVersion":"managed-json/v1","endpoint":endpoint,"pulledAt":null,"schemaPath":format!("schema/{endpoint}.json")}),
        }
    }

    fn load(paths: &Layout) -> Result<Self> {
        let mut manifest = Self::new(&paths.endpoint);
        if !paths.manifest.try_exists()? {
            return Ok(manifest);
        }
        let raw = read_json(&paths.manifest.to_string_lossy())?;
        if !raw.is_object() {
            return Err(Error::invalid("Managed manifest must be a JSON object"));
        }
        for key in ["formatVersion", "endpoint", "pulledAt", "schemaPath"] {
            if raw[key].is_string() {
                manifest.headers[key] = raw[key].clone()
            }
        }
        for entry in raw["records"].as_array().into_iter().flatten() {
            let Some(id) = entry["id"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            manifest.records.insert(id.into(),json!({"id":id,
                "file":entry["file"].as_str().map(str::to_owned).unwrap_or_else(||format!("records/{id}.json")),
                "sha256":entry["sha256"].as_str().unwrap_or_default(),
                "remoteUpdatedAt":entry["remoteUpdatedAt"].as_str(),
                "remotePublishedAt":entry["remotePublishedAt"].as_str()}));
        }
        Ok(manifest)
    }

    pub fn upsert(&mut self, id: &str, data: &Value, remote: &Value) {
        self.records.insert(id.to_owned(),json!({"id":id,"file":format!("records/{id}.json"),"sha256":hash(data),
            "remoteUpdatedAt":nonempty(&remote["updatedAt"]),"remotePublishedAt":nonempty(&remote["publishedAt"])}));
    }

    pub fn save(&self, paths: &Layout, time: &str) -> Result<()> {
        let mut header = self.headers.clone();
        let mut entries: Vec<_> = self.records.iter().collect();
        entries.sort_by(|(a, _), (b, _)| locale_cmp(a, b));
        header["pulledAt"] = json!(time);
        header["totalCount"] = json!(entries.len());
        header["records"] = Value::Array(
            entries
                .into_iter()
                .map(|(_, entry)| entry.clone())
                .collect(),
        );
        paths.prepare()?;
        write_json(&paths.manifest, &header)
    }
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    ensure_not_symlink(path)?;
    fs::write(path, json_file(value))?;
    Ok(())
}

impl Layout {
    pub fn new(root: &str, endpoint: &str) -> Result<Self> {
        check_name(endpoint)?;
        let root = super::joined_dir(Path::new(root));
        let dir = root.join(endpoint);
        let schema_dir = root.join("schema");
        let layout = Self {
            endpoint: endpoint.to_owned(),
            schema: schema_dir.join(format!("{endpoint}.json")),
            manifest: dir.join("_manifest.json"),
            records: dir.join("records"),
            deletions: dir.join("deletions"),
        };
        for path in [
            &dir,
            &schema_dir,
            &layout.manifest,
            &layout.records,
            &layout.deletions,
        ] {
            ensure_not_symlink(path)?
        }
        Ok(layout)
    }

    fn prepare(&self) -> Result<()> {
        for path in [
            self.schema.parent().unwrap(),
            self.records.as_path(),
            self.deletions.as_path(),
        ] {
            fs::create_dir_all(path)?;
        }
        Ok(())
    }

    pub fn save_schema(&self, data: &Value) -> Result<()> {
        self.prepare()?;
        write_json(&self.schema, data)
    }

    pub fn save_record(&self, id: &str, data: &Value, source: Option<&str>) -> Result<()> {
        check_name(id)?;
        self.prepare()?;
        let path = self.records.join(format!("{id}.json"));
        if let Some(old) = source.filter(|s| *s != id) {
            check_name(old)?;
            ensure_not_symlink(&path)?;
            if path.try_exists()? {
                return Err(Error::invalid(format!(
                    "Created id would overwrite a different local record: {id}"
                )));
            }
            fs::rename(self.records.join(format!("{old}.json")), &path)?;
        }
        write_json(&path, data)
    }

    pub fn clear_tombstone(&self, id: &str) -> Result<()> {
        check_name(id)?;
        match fs::remove_file(self.deletions.join(format!("{id}.json"))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    pub fn load(&self) -> Result<(Manifest, Vec<Local>)> {
        let manifest = Manifest::load(self)?;
        let mut records = vec![];
        for (dir, name) in [(&self.records, "records"), (&self.deletions, "deletions")] {
            let entries = match fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            let mut files = vec![];
            for entry in entries {
                let entry = entry?;
                let filename = entry.file_name().to_string_lossy().into_owned();
                if entry.file_type()?.is_file() && filename.ends_with(".json") {
                    files.push(filename)
                }
            }
            files.sort_by(|a, b| locale_cmp(a, b));
            for filename in files {
                let id = filename.strip_suffix(".json").unwrap();
                check_name(id)?;
                let payload = if name == "records" {
                    Some(object_file(&dir.join(&filename).to_string_lossy())?)
                } else {
                    None
                };
                records.push(Local {
                    id: id.into(),
                    file: format!("{name}/{filename}"),
                    payload,
                });
            }
        }
        Ok((manifest, records))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schema_aware_normalization() {
        let schema = json!({"apiFields":[
          {"fieldId":"title","kind":"text"},{"fieldId":"category","kind":"relation"},
          {"fieldId":"tags","kind":"relationList"},{"fieldId":"cover","kind":"media"},
          {"fieldId":"status","kind":"select"},{"fieldId":"multi","kind":"select","multipleSelect":true}
        ]});
        let record = json!({"id":"article-1","title":"Hello","category":{"id":"tutorial","name":"Tutorial"},
          "tags":[{"id":"tag-1"},"tag-2",null,{}],"cover":{"url":"https://example.com/cover.png","width":1200},
          "status":[],"multi":"featured","createdAt":"2026-03-01T00:00:00.000Z","extraField":"keep-me"});
        assert_eq!(
            payload(&schema, &record),
            json!({"title":"Hello","category":"tutorial","tags":["tag-1","tag-2"],
          "cover":"https://example.com/cover.png","multi":["featured"],"extraField":"keep-me"})
        );
        assert_eq!(
            payload(&schema, &json!({"multi":null,"status":["a","b"]})),
            json!({"status":"a","multi":[]})
        );
    }

    #[test]
    fn legacy_hash_uses_collation_and_js_numbers() {
        // sha256Json from e731cb0 with en-US locale.
        let data = json!({"title":"hello","a":0.000001,"z":1e22,"authorId":"1","author_id":"2","Á":[true,{"id":12,"一覧":[],"日本語":"○","updatedAt":"a"}]});
        assert_eq!(
            hash(&data),
            "f3eebe10e7cf2c2b8e63aaaabf2e2df9e6a15b05539047f544266915aa67ee70"
        );
        assert_eq!(
            json_file(&json!({"z":1.0,"2":1e22,"1":0.000001})),
            "{\n  \"1\": 0.000001,\n  \"2\": 1e+22,\n  \"z\": 1\n}\n"
        );
    }

    #[test]
    fn layout_roundtrip_and_manifest_updates() {
        let root = tempfile::tempdir().unwrap();
        let paths = Layout::new(root.path().to_str().unwrap(), "notes").unwrap();
        let mut manifest = Manifest::new("notes");
        let data = json!({"title":"note-1"});
        manifest.upsert("1", &data, &json!({"updatedAt":"2026-03-10T00:00:00.000Z"}));
        paths.save_record("1", &data, None).unwrap();
        paths
            .save_record("draft-local", &json!({"title":"draft-local"}), None)
            .unwrap();
        fs::write(paths.deletions.join("2.json"), b"{}").unwrap();
        manifest.save(&paths, "2026-03-12T00:00:00.000Z").unwrap();
        let (mut loaded, records) = paths.load().unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(loaded.records.len(), 1);
        assert_eq!(
            loaded.records[&records[0].id]["remoteUpdatedAt"],
            "2026-03-10T00:00:00.000Z"
        );
        assert!(!loaded.records.contains_key(&records[1].id));
        assert_eq!(records[2].file, "deletions/2.json");
        assert!(records[2].payload.is_none());
        loaded.upsert("1", &json!({"title":"after"}), &json!({}));
        assert_eq!(loaded.records.len(), 1);
        assert_ne!(
            loaded.records["1"]["sha256"],
            manifest.records["1"]["sha256"]
        );
        loaded.records.shift_remove("1");
        loaded.save(&paths, "2026-03-12T00:00:00.000Z").unwrap();
        let raw = read_json(&paths.manifest.to_string_lossy()).unwrap();
        assert_eq!(raw["records"], json!([]));
        assert_eq!(raw["totalCount"], 0);
    }

    #[test]
    fn unsafe_paths_cannot_replace_data_or_bypass_manifest_checks() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().to_str().unwrap();
        for bad in ["..", "../escaped", r"win\dir", "C:prefix"] {
            assert!(Layout::new(dir, bad).is_err());
        }
        let paths = Layout::new(dir, "notes").unwrap();
        assert!(paths.save_record("../escaped", &json!({}), None).is_err());
        paths
            .save_record("local", &json!({"title":"a"}), None)
            .unwrap();
        paths
            .save_record("other", &json!({"title":"b"}), None)
            .unwrap();
        assert!(
            paths
                .save_record("other", &json!({}), Some("local"))
                .is_err()
        );
        assert_eq!(paths.load().unwrap().1.len(), 2);
        fs::create_dir(&paths.manifest).unwrap();
        assert!(paths.load().is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.path().join("notes"), root.path().join("alias"))
                .unwrap();
            assert!(Layout::new(dir, "alias").is_err());
        }
    }
}
