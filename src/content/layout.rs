//! Managed workspaces hash the logical JSON payload. v2 sorts object keys
//! recursively by Rust string order and keeps integer precision.

use super::{SYSTEM_FIELDS, nonempty, object_file};
use crate::{
    Error, Result, read_json, schema,
    values::{ContentId, Endpoint, is_dot_segment},
};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

pub(super) fn hash(value: &Value) -> String {
    let mut ordered = value.clone();
    ordered.sort_all_objects();
    let bytes = serde_json::to_vec(&ordered).expect("JSON values serialize to bytes");
    crate::sha256_hex(bytes)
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
    pub endpoint: Endpoint,
    pub schema: PathBuf,
    pub manifest: PathBuf,
    records: PathBuf,
    deletions: PathBuf,
}

/// A name that is safe to use as one path component. Endpoint names and content
/// IDs come from the service and from file names, and an ID such as `a/b` is
/// valid for the API. Managed paths are built from this type only.
struct ManagedName<'a>(&'a str);

impl<'a> ManagedName<'a> {
    fn parse(name: &'a str) -> Result<Self> {
        if name.is_empty() || is_dot_segment(name) || name.contains(['/', '\\', ':', '\0']) {
            return Err(Error::invalid(format!(
                "Unsafe managed path component: {name}"
            )));
        }
        Ok(Self(name))
    }

    fn json(&self) -> String {
        format!("{}.json", self.0)
    }
}

/// Reads a content ID that came from a manifest, a file name or the service,
/// before anything is written. It has to work both in a request and as a file
/// name. `padded` is the error for an ID with whitespace around it.
pub(super) fn managed_id(text: &str, padded: impl FnOnce() -> Error) -> Result<ContentId> {
    ManagedName::parse(text)?;
    ContentId::parse(text).ok_or_else(padded)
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
    pub id: ContentId,
    pub file: String,
    pub payload: Option<Value>,
}
impl Local {
    /// Whether `ids` selects this file. No ID selects every file. An ID
    /// selects the file of exactly that content ID, so `a.json` is the record
    /// `a.json` and never the file name of the record `a`.
    pub fn selected(&self, ids: &[ContentId]) -> bool {
        ids.is_empty() || ids.contains(&self.id)
    }
}

pub(super) struct Manifest {
    pub records: IndexMap<String, Value>,
    headers: Value,
}

impl Manifest {
    pub fn new(endpoint: &Endpoint, service: &str) -> Self {
        Self {
            records: IndexMap::new(),
            headers: json!({"formatVersion":"managed-json/v2","serviceDomain":service,"endpoint":endpoint,"pulledAt":null,"schemaPath":format!("schema/{endpoint}.json")}),
        }
    }

    fn load(paths: &Layout, service: &str) -> Result<Self> {
        let mut manifest = Self::new(&paths.endpoint, service);
        let raw = read_json(&paths.manifest.to_string_lossy())?;
        if !raw.is_object() {
            return Err(Error::invalid("Managed manifest must be a JSON object"));
        }
        // Missing files are allowed for a new workspace. Silently dropping a
        // damaged entry in an existing file would turn an update into a create.
        let invalid = |reason: &str| {
            Error::invalid(format!(
                "Invalid managed manifest {}: {reason}",
                paths.manifest.display()
            ))
        };
        let records = raw["records"]
            .as_array()
            .ok_or_else(|| invalid("records must be an array"))?;
        if raw["formatVersion"] != manifest.headers["formatVersion"] {
            return Err(invalid(
                "expected managed-json/v2. Pull into a new directory and review local changes before copying any records.",
            ));
        }
        if raw["serviceDomain"] != service {
            return Err(invalid(
                "service domain mismatch. Check the selected profile and pull to a separate directory.",
            ));
        }
        if raw["endpoint"] != manifest.headers["endpoint"] {
            return Err(invalid("unexpected endpoint"));
        }
        if raw
            .get("totalCount")
            .is_some_and(|n| n.as_u64() != Some(records.len() as u64))
        {
            return Err(invalid("totalCount does not match records"));
        }
        for key in ["pulledAt", "schemaPath"] {
            if raw[key].is_string() {
                manifest.headers[key] = raw[key].clone();
            }
        }
        for entry in records {
            let id = nonempty(&entry["id"]).ok_or_else(|| invalid("missing record id"))?;
            managed_id(id, || invalid("a record id has whitespace around it"))?;
            if manifest.records.contains_key(id) {
                return Err(invalid(&format!("duplicate record id: {id}")));
            }
            let file = format!("records/{id}.json");
            if entry["file"] != file {
                return Err(invalid(&format!("unexpected file for record: {id}")));
            }
            if !entry["sha256"].as_str().is_some_and(|digest| {
                digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
            }) {
                return Err(invalid(&format!("invalid sha256 for record: {id}")));
            }
            manifest.records.insert(
                id.into(),
                json!({"id":id,
                "file":file,
                "sha256":entry["sha256"].as_str().unwrap_or_default(),
                "remoteUpdatedAt":entry["remoteUpdatedAt"].as_str(),
                "remotePublishedAt":entry["remotePublishedAt"].as_str()}),
            );
        }
        Ok(manifest)
    }

    pub fn upsert(&mut self, id: &ContentId, data: &Value, remote: &Value) {
        self.records.insert(id.to_string(),json!({"id":id,"file":format!("records/{id}.json"),"sha256":hash(data),
            "remoteUpdatedAt":nonempty(&remote["updatedAt"]),"remotePublishedAt":nonempty(&remote["publishedAt"])}));
    }

    pub fn save(&self, paths: &Layout, time: &str) -> Result<()> {
        let mut header = self.headers.clone();
        let mut entries: Vec<_> = self.records.iter().collect();
        entries.sort_by_key(|(id, _)| *id);
        header["pulledAt"] = json!(time);
        header["totalCount"] = json!(entries.len());
        header["records"] = Value::Array(
            entries
                .into_iter()
                .map(|(_, entry)| entry.clone())
                .collect(),
        );
        paths.prepare()?;
        crate::files::write_json(&paths.manifest, &header)
    }
}

impl Layout {
    pub fn new(root: &str, endpoint: &Endpoint) -> Result<Self> {
        let name = ManagedName::parse(endpoint)?;
        let root = Path::new(root);
        ensure_not_symlink(root)?;
        let dir = root.join(name.0);
        let schema_dir = root.join("schema");
        let layout = Self {
            endpoint: endpoint.clone(),
            schema: schema_dir.join(name.json()),
            manifest: dir.join("_manifest.json"),
            records: dir.join("records"),
            deletions: dir.join("deletions"),
        };
        for path in [
            &dir,
            &schema_dir,
            &layout.schema,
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
        crate::files::write_json(&self.schema, data)
    }

    pub fn save_record(
        &self,
        id: &ContentId,
        data: &Value,
        source: Option<&ContentId>,
    ) -> Result<()> {
        let name = ManagedName::parse(id)?;
        self.prepare()?;
        let path = self.records.join(name.json());
        if let Some(old) = source.filter(|s| *s != id) {
            let old = ManagedName::parse(old)?;
            ensure_not_symlink(&path)?;
            if path.try_exists()? {
                return Err(Error::invalid(format!(
                    "Created id would overwrite a different local record: {id}"
                )));
            }
            fs::rename(self.records.join(old.json()), &path)?;
        }
        crate::files::write_json(&path, data)
    }

    pub fn clear_tombstone(&self, id: &ContentId) -> Result<()> {
        let name = ManagedName::parse(id)?;
        match fs::remove_file(self.deletions.join(name.json())) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    pub fn load(&self, service: &str) -> Result<(Manifest, Vec<Local>)> {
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
                if filename.ends_with(".json") {
                    ensure_not_symlink(&entry.path())?;
                    if entry.file_type()?.is_file() {
                        files.push(filename)
                    }
                }
            }
            files.sort();
            for filename in files {
                let id = filename.strip_suffix(".json").unwrap();
                let id = managed_id(id, || {
                    Error::invalid(format!(
                        "Managed file name has whitespace around the content ID: {name}/{filename}"
                    ))
                })?;
                let payload = if name == "records" {
                    Some(object_file(&dir.join(&filename).to_string_lossy())?)
                } else {
                    None
                };
                records.push(Local {
                    id,
                    file: format!("{name}/{filename}"),
                    payload,
                });
            }
        }
        // Only an empty workspace can start a manifest. Even a pull for one
        // unrelated ID would otherwise turn orphaned files into future creates.
        let manifest = if self.manifest.try_exists()? {
            Manifest::load(self, service)?
        } else if records.is_empty() {
            Manifest::new(&self.endpoint, service)
        } else {
            return Err(Error::invalid(format!(
                "Missing managed manifest for {}. Keep your local edits and pull into a new directory.",
                self.endpoint
            )));
        };
        Ok((manifest, records))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(name: &str) -> Endpoint {
        Endpoint::parse(name).unwrap()
    }

    fn id(text: &str) -> ContentId {
        ContentId::parse(text).unwrap()
    }

    #[test]
    fn hashes_keep_the_form_saved_in_existing_manifests() {
        assert_eq!(
            hash(&json!({"b":"あ","a":1})),
            "f4f0c4f13651c770a31ee7383d35715909e02633857a4e5c6fa300efd210ae9f"
        );
    }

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
    fn hash_ignores_key_order_but_preserves_arrays_and_exact_integers() {
        for n in [0_u64, 1 << 53, u64::MAX - 1] {
            let value = json!({"x":[{"a":n,"2":true},null],"記事":"あ"});
            assert_eq!(
                hash(&value),
                hash(&json!({"記事":"あ","x":[{"2":true,"a":n},null]}))
            );
            assert_ne!(
                hash(&value),
                hash(&json!({"記事":"あ","x":[{"2":true,"a":n+1},null]}))
            );
            assert_ne!(
                hash(&value),
                hash(&json!({"記事":"あ","x":[null,{"a":n,"2":true}]}))
            );
        }
    }

    #[test]
    fn layout_roundtrip_and_manifest_updates() {
        let root = tempfile::tempdir().unwrap();
        let notes = endpoint("notes");
        let paths = Layout::new(root.path().to_str().unwrap(), &notes).unwrap();
        let mut manifest = Manifest::new(&notes, "mock");
        let data = json!({"title":"note-1"});
        manifest.upsert(
            &id("1"),
            &data,
            &json!({"updatedAt":"2026-03-10T00:00:00.000Z"}),
        );
        paths.save_record(&id("1"), &data, None).unwrap();
        paths
            .save_record(&id("draft-local"), &json!({"title":"draft-local"}), None)
            .unwrap();
        fs::write(paths.deletions.join("2.json"), b"{}").unwrap();
        manifest.save(&paths, "2026-03-12T00:00:00.000Z").unwrap();
        let (mut loaded, records) = paths.load("mock").unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(loaded.records.len(), 1);
        assert_eq!(
            loaded.records[records[0].id.as_str()]["remoteUpdatedAt"],
            "2026-03-10T00:00:00.000Z"
        );
        assert!(!loaded.records.contains_key(records[1].id.as_str()));
        assert_eq!(records[2].file, "deletions/2.json");
        assert!(records[2].payload.is_none());
        loaded.upsert(&id("1"), &json!({"title":"after"}), &json!({}));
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
            assert!(Layout::new(dir, &endpoint(bad)).is_err());
        }
        let notes = endpoint("notes");
        let paths = Layout::new(dir, &notes).unwrap();
        assert!(
            paths
                .save_record(&id("../escaped"), &json!({}), None)
                .is_err()
        );
        paths
            .save_record(&id("local"), &json!({"title":"a"}), None)
            .unwrap();
        paths
            .save_record(&id("other"), &json!({"title":"b"}), None)
            .unwrap();
        assert!(
            paths
                .save_record(&id("other"), &json!({}), Some(&id("local")))
                .is_err()
        );
        assert!(paths.load("mock").is_err());
        Manifest::new(&notes, "mock").save(&paths, "now").unwrap();
        let records = paths.load("mock").unwrap().1;
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].payload, Some(json!({"title":"a"})));
        assert_eq!(records[1].payload, Some(json!({"title":"b"})));
        fs::remove_file(&paths.manifest).unwrap();
        fs::create_dir(&paths.manifest).unwrap();
        assert!(paths.load("mock").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.path().join("notes"), root.path().join("alias"))
                .unwrap();
            assert!(Layout::new(dir, &endpoint("alias")).is_err());
        }
    }
}
