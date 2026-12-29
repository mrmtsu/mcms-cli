//! Pull and push the same managed-json layout. Planning gathers every endpoint
//! before execution. --force may override stale timestamps only.
use super::layout::{self, Layout, Local, Manifest};
use super::{Requests, list_all, nonempty, read, read::Scope};
use crate::{
    Error, Output, Result, Written,
    args::{
        Arguments, Matches, Operation, OutputOptions, WriteMode, WriteOperation, directory,
        endpoint, endpoints, flag, ids, option,
    },
    client::{Reader, Writer},
    error::{Kind, Recovery},
    now, schema,
    values::{ContentId, Endpoint},
};
use clap::Arg;
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::{collections::HashSet, fs};

/// `--id` or `--ids` as given. clap rejects the pair.
pub(crate) struct Records {
    id: Option<ContentId>,
    ids: Option<Vec<ContentId>>,
}

impl Records {
    fn define() -> [Arg; 2] {
        [
            option("id", "ID", "Select one content ID").conflicts_with("ids"),
            ids(),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            id: m.content_id("id")?,
            ids: m.content_ids()?,
        })
    }

    /// The selected IDs. An empty result selects every record.
    fn selectors(&self) -> Result<Vec<ContentId>> {
        match (&self.id, &self.ids) {
            (Some(id), _) => Ok(vec![id.clone()]),
            (None, Some(ids)) if ids.is_empty() => Err(Error::invalid("--ids must not be empty.")),
            (None, Some(ids)) => Ok(ids.clone()),
            (None, None) => Ok(Vec::new()),
        }
    }
}

/// The managed files that `verify`, `sync-status` and `push` work on.
pub(crate) struct Selection {
    endpoint: Option<Endpoint>,
    /// The names in `--endpoints`. clap rejects it next to `[endpoint]`.
    endpoints: Option<Vec<Endpoint>>,
    dir: String,
    records: Records,
}

impl Selection {
    fn define() -> Vec<Arg> {
        let mut arguments = vec![
            endpoint().required(false).conflicts_with("endpoints"),
            endpoints(),
            directory("dir"),
        ];
        arguments.extend(Records::define());
        arguments
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.optional_endpoint(),
            endpoints: m.endpoints(),
            dir: m.required("dir"),
            records: Records::parse(m)?,
        })
    }

    /// The endpoints to work on: the ones named, or else every endpoint that
    /// has a directory under `dir`.
    fn endpoints(&self) -> Result<Vec<Endpoint>> {
        if let Some(endpoint) = &self.endpoint {
            return Ok(vec![endpoint.clone()]);
        }
        if let Some(names) = &self.endpoints {
            if names.is_empty() {
                return Err(Error::invalid("--endpoints must not be empty."));
            }
            return Ok(names.clone());
        }
        let dir = &self.dir;
        let mut names = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries {
                let entry = entry?;
                if entry.file_type()?.is_dir() && entry.file_name() != "schema" {
                    names.push(entry.file_name().to_string_lossy().into_owned());
                }
            }
        }
        if names.is_empty() {
            return Err(Error::invalid(format!(
                "No managed endpoints were found in: {dir}"
            )));
        }
        names.sort();
        Ok(names.iter().map(|name| Endpoint::existing(name)).collect())
    }
}

fn missing_manifest(name: &str) -> Error {
    Error::invalid(format!(
        "Missing managed manifest for {name}. Pull into a new directory before planning changes."
    ))
}

fn fetch_schema(reader: &Reader, endpoint: &Endpoint, req: &mut Requests) -> Result<Value> {
    let info = req.track(reader.get_api_info(endpoint)?);
    if read::object_api(&info) {
        return Err(Error::invalid(format!(
            "managed-json workflow v2 supports list APIs only: {endpoint}"
        )));
    }
    Ok(info)
}

fn record(value: Value, endpoint: &str, id: &str) -> Result<Value> {
    if !value.is_object() {
        return Err(Error::api(format!(
            "Managed content requires a JSON object response: {endpoint}/{id}"
        )));
    }
    Ok(value)
}

fn fetch_record(
    reader: &Reader,
    endpoint: &Endpoint,
    id: &ContentId,
    req: &mut Requests,
) -> Result<Value> {
    let value = req.track(reader.get_content(endpoint, id, &json!({}))?);
    if value["id"].as_str() != Some(id.as_str()) {
        return Err(Error::api(format!(
            "Response id does not match {endpoint}/{id}. Local files were left unchanged."
        )));
    }
    Ok(value)
}

fn remote(
    reader: &Reader,
    endpoint: &Endpoint,
    id: &ContentId,
    req: &mut Requests,
) -> Result<Option<Value>> {
    match fetch_record(reader, endpoint, id, req) {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == Kind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) struct Pull {
    scope: Scope,
    out: String,
    records: Records,
}

impl Arguments for Pull {
    fn define() -> Vec<Arg> {
        let [one, many] = Records::define();
        vec![
            endpoint().required(false).required_unless_present("all"),
            directory("out"),
            flag(
                "all",
                "Pull all records or all list APIs if no endpoint is given",
            )
            .conflicts_with_all(["id", "ids"]),
            one,
            many,
            option("format", "FORMAT", "File format")
                .value_parser(["managed-json"])
                .default_value("managed-json"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        // There is one file format. The option lets a script state it.
        m.text("format");
        let scope = match (m.optional_endpoint(), m.flag("all")) {
            (Some(endpoint), _) => Scope::One(endpoint),
            (None, true) => Scope::All,
            (None, false) => unreachable!("clap requires an endpoint or --all"),
        };
        Ok(Self {
            scope,
            out: m.required("out").trim().to_owned(),
            records: Records::parse(m)?,
        })
    }
}

/// One endpoint of a pull: the records that the service sent, ready to save.
///
/// The records are held as they are saved. The answers of the service are
/// dropped once they are normalized, so a pull of many endpoints holds one
/// copy of each record.
struct Pulled {
    paths: Layout,
    schema: Value,
    /// The manifest as the last pull left it.
    previous: Manifest,
    /// The pulled records, in the order of the service.
    records: IndexMap<ContentId, Value>,
    /// The manifest entries of the pulled records.
    entries: Manifest,
    /// Whether every record of the endpoint was pulled, not selected IDs.
    full: bool,
    time: String,
}

impl Pulled {
    /// Fetches the records of one endpoint and checks them against the local
    /// files. Nothing is written.
    fn fetch(
        reader: &Reader,
        out: &str,
        name: &Endpoint,
        ids: &[ContentId],
        verbose: bool,
        requests: &mut Requests,
    ) -> Result<Self> {
        let full = ids.is_empty();
        let service = reader.service_domain().unwrap_or_default();
        let paths = Layout::new(out, name)?;
        let schema = fetch_schema(reader, name, requests)?;
        let (previous, locals) = paths.load(service)?;
        let time = now();
        let answers: Vec<Value> = if full {
            let mut page = requests.track(list_all(reader, name, &json!({}), verbose)?);
            let Value::Array(items) = page["contents"].take() else {
                unreachable!()
            };
            items
                .into_iter()
                .enumerate()
                .map(|(index, v)| record(v, name, &format!("list-index-{index}")))
                .collect::<Result<_>>()?
        } else {
            ids.iter()
                .map(|id| fetch_record(reader, name, id, requests))
                .collect::<Result<_>>()?
        };
        let mut entries = Manifest::new(name, service);
        let mut records: IndexMap<ContentId, Value> = IndexMap::with_capacity(answers.len());
        for item in answers {
            let id = nonempty(&item["id"]).ok_or_else(|| {
                Error::api(format!(
                    "Content response did not include id for endpoint: {name}"
                ))
            })?;
            let id = layout::managed_id(id, || {
                Error::invalid(format!(
                    "Cannot pull a content ID with whitespace around it: {name}/{id:?}"
                ))
            })?;
            if records.contains_key(&id) {
                return Err(Error::api(format!("Duplicate content id: {name}/{id}")));
            }
            let normalized = layout::payload(&schema, &item);
            entries.upsert(&id, &normalized, &item);
            records.insert(id, normalized);
        }
        let pulled = Self {
            paths,
            schema,
            previous,
            records,
            entries,
            full,
            time,
        };
        pulled.check(&locals)?;
        Ok(pulled)
    }

    /// Stops if saving the pulled records would lose local work.
    fn check(&self, locals: &[Local]) -> Result<()> {
        let name = &self.paths.endpoint;
        if self.full {
            // Removing a manifest entry while leaving its record on disk
            // would make the next push recreate the missing remote record.
            for local in locals {
                let id = local.id.as_str();
                if self.previous.records.contains_key(id) && !self.records.contains_key(id) {
                    return Err(Error::invalid(format!(
                        "Previously managed record missing from full pull: {name}/{id}. Check content sync-status or pull into a new directory."
                    )));
                }
            }
        }
        for local in locals {
            let id = local.id.as_str();
            let Some(pulled) = self.entries.records.get(id) else {
                continue;
            };
            // A file may be replaced if it is as the last pull left it, or if
            // it already holds what this pull writes. A pull that stopped
            // while saving leaves the second kind. So does a push that
            // stopped after it renamed the file of a created record: that
            // file has no manifest entry yet, and this pull adds it. A
            // tombstone and any other file are local work.
            let hash = local.payload.as_ref().map(layout::hash);
            let same =
                |entry: &Value| hash.is_some() && entry["sha256"].as_str() == hash.as_deref();
            if !(self.previous.records.get(id).is_some_and(same) || same(pulled)) {
                return Err(Error::invalid(format!(
                    "Pull would overwrite local changes to {name}/{id}. Review them or pull into a new directory."
                )));
            }
        }
        Ok(())
    }

    /// Reads the local files again and repeats the checks. Fetching the other
    /// endpoints takes time, and a file edited in the meantime must not be
    /// replaced.
    fn recheck(&self, service: &str) -> Result<()> {
        let (current, locals) = self.paths.load(service)?;
        if current.records != self.previous.records {
            return Err(Error::invalid(format!(
                "The managed manifest of {} changed while the pull was running. Run the pull again.",
                self.paths.endpoint
            ))
            .changed_underneath());
        }
        self.check(&locals)
    }

    /// Writes the files. Saving many files is not atomic, so the order is
    /// chosen such that a save that stops part-way leaves nothing for a push
    /// to apply by mistake:
    ///
    /// 1. The files of records that the last manifest lists. Until the new
    ///    manifest follows, a replaced file differs from its entry and the
    ///    remote copy is newer than the entry says, so a push reports a
    ///    conflict.
    /// 2. The manifest.
    /// 3. The files of records that are new to the manifest. A file without
    ///    an entry would look like a record to create, so the entry comes
    ///    first. An entry without a file is ignored.
    ///
    /// Running the same pull again finishes the work. Returns the number of
    /// records.
    fn save(self) -> Result<usize> {
        let count = self.records.len();
        self.paths.save_schema(&self.schema)?;
        let mut manifest = self.entries;
        let mut added = vec![];
        for (id, data) in self.records {
            if self.previous.records.contains_key(id.as_str()) {
                self.paths.save_record(&id, &data, None)?;
            } else {
                added.push((id, data));
            }
        }
        if !self.full {
            // A pull of selected IDs keeps the entries of all other records.
            for (id, entry) in self.previous.records {
                manifest.records.entry(id).or_insert(entry);
            }
        }
        manifest.save(&self.paths, &self.time)?;
        for (id, data) in added {
            self.paths.save_record(&id, &data, None)?;
        }
        Ok(count)
    }
}

pub(crate) fn pull(reader: &Reader, output: &OutputOptions, args: &Pull) -> Result<Output> {
    let out = &args.out;
    let service = reader.service_domain().unwrap_or_default();
    let mut requests = Requests::default();
    let ids = args.records.selectors()?;
    let targets = match &args.scope {
        Scope::One(endpoint) => vec![endpoint.clone()],
        Scope::All => {
            let endpoints = read::all_endpoints(reader, &mut requests)?;
            read::list_apis_of(reader, &mut requests, endpoints)?.0
        }
    };
    if targets.is_empty() {
        return Err(Error::invalid("Endpoint is required unless --all is set."));
    }
    // Every endpoint is fetched and checked before the first file is written.
    // A problem with a later endpoint must not leave the directory with some
    // endpoints updated and others not.
    let pulled = targets
        .iter()
        .map(|name| Pulled::fetch(reader, out, name, &ids, output.verbose, &mut requests))
        .collect::<Result<Vec<_>>>()?;
    for endpoint in &pulled {
        endpoint.recheck(service)?;
    }
    let mut results = vec![];
    for (index, endpoint) in pulled.into_iter().enumerate() {
        let name = &targets[index];
        let (manifest, schema) = (
            endpoint.paths.manifest.clone(),
            endpoint.paths.schema.clone(),
        );
        // From here on files change. An error says how far the save came.
        let count = endpoint.save().map_err(|e| {
            e.reword(|cause| format!("Pull stopped while saving {name}: {cause}"))
                .local_save_stopped()
                .always(json!({"savedEndpoints":targets[..index],"stoppedAt":name,"unsavedEndpoints":targets[index + 1..]}))
        })?;
        results.push(json!({"endpoint":name,"count":count,"manifestPath":manifest,"schemaPath":schema,"fullSync":ids.is_empty()}));
    }
    Ok(requests.done(json!({"operation":"content.pull","format":"managed-json","out":out,"endpointCount":results.len(),"endpoints":results})))
}

fn stale(entry: &Value, remote: &Value) -> bool {
    entry["remoteUpdatedAt"].as_str() != nonempty(&remote["updatedAt"])
}

fn status_of(
    reader: &Reader,
    paths: &Layout,
    manifest: &Manifest,
    records: Vec<Local>,
    req: &mut Requests,
) -> Result<Value> {
    let endpoint = &paths.endpoint;
    let mut counts = json!({"in_sync":0,"stale_remote":0,"local_only":0,"pending_delete":0,"remote_missing":0,"manifest_missing":0});
    let mut items = vec![];
    for local in records {
        let status = if local.payload.is_none() {
            "pending_delete"
        } else {
            match (
                manifest.records.get(local.id.as_str()),
                remote(reader, endpoint, &local.id, req)?,
            ) {
                (Some(entry), Some(value)) if stale(entry, &value) => "stale_remote",
                (Some(_), Some(_)) => "in_sync",
                (Some(_), None) => "remote_missing",
                (None, Some(_)) => "manifest_missing",
                (None, None) => "local_only",
            }
        };
        counts[status] = json!(counts[status].as_u64().unwrap() + 1);
        items.push(json!({"id":local.id,"file":local.file,"status":status}));
    }
    Ok(json!({"endpoint":endpoint,"counts":counts,"records":items}))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Create,
    Update,
    Delete,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
    fn recovery_message(self) -> &'static str {
        match self {
            Self::Create => {
                "Content was created, but subsequent verification or local synchronization failed. Verify the created content (see details.landedOperation) and reconcile the local files before re-running; repeating may duplicate the content."
            }
            Self::Update => {
                "Content was updated, but subsequent verification or local synchronization failed. Verify the updated content (see details.landedOperation) and reconcile the local files before re-running."
            }
            Self::Delete => {
                "Content was deleted, but local synchronization failed. Verify the deletion (see details.landedOperation) and reconcile the local files before re-running."
            }
        }
    }
}

struct Item {
    action: Action,
    local: Local,
    valid: bool,
    conflict: bool,
    errors: Vec<Value>,
    warnings: Value,
}

impl Item {
    fn ok(&self) -> bool {
        self.valid && self.errors.is_empty()
    }
    fn render(&self) -> Value {
        json!({"id":self.local.id,"file":self.local.file,"action":self.action.name(),"valid":self.valid,"dryRunOk":self.ok(),"conflict":self.conflict,"errors":self.errors,"warnings":self.warnings})
    }
}

struct Plan {
    paths: Layout,
    manifest: Manifest,
    schema: Value,
    items: Vec<Item>,
}

impl Plan {
    fn verify(
        &mut self,
        reader: &Reader,
        only_changed: bool,
        records: Vec<Local>,
        requests: &mut Requests,
    ) -> Result<()> {
        let mut present = HashSet::new();
        for local in records {
            let id = &local.id;
            let entry = self.manifest.records.get(id.as_str());
            let (action, mut valid, mut errors, warnings) = if let Some(payload) = &local.payload {
                // Local records precede tombstones. Even unchanged records count
                // for duplicate-file checks when --only-changed is active.
                present.insert(id.clone());
                if only_changed
                    && entry.is_some_and(|e| e["sha256"].as_str() == Some(&layout::hash(payload)))
                {
                    continue;
                }
                let mut validation = schema::validate_payload(payload, &self.schema);
                let errors = validation["errors"]
                    .as_array_mut()
                    .map(std::mem::take)
                    .unwrap_or_default();
                (
                    if entry.is_some() {
                        Action::Update
                    } else {
                        Action::Create
                    },
                    validation["valid"] == true,
                    errors,
                    validation["warnings"].take(),
                )
            } else {
                let mut errors = vec![];
                if present.contains(id) {
                    errors.push(json!(format!(
                        "Delete tombstone conflicts with existing record file: {id}"
                    )))
                }
                if entry.is_none() {
                    errors.push(json!(format!(
                        "Delete tombstone requires manifest entry: {id}"
                    )))
                }
                (Action::Delete, errors.is_empty(), errors, json!([]))
            };
            let mut conflict = false;
            if let Some(entry) = entry {
                match remote(reader, &self.paths.endpoint, id, requests)? {
                    Some(value) => conflict = stale(entry, &value),
                    None => {
                        errors.push(json!(format!("Remote content not found: {id}")));
                        match action {
                            Action::Delete => valid = false,
                            Action::Create | Action::Update => {}
                        }
                    }
                }
            }
            self.items.push(Item {
                action,
                local,
                valid,
                conflict,
                errors,
                warnings,
            });
        }
        self.items.sort_by(|a, b| {
            a.action
                .name()
                .cmp(b.action.name())
                .then_with(|| a.local.file.cmp(&b.local.file))
        });
        Ok(())
    }

    fn summary(&self, force: bool) -> Value {
        let count = |action| {
            self.items
                .iter()
                .filter(|item| item.action == action)
                .count()
        };
        let counts = json!({"create":count(Action::Create),"update":count(Action::Update),"delete":count(Action::Delete),
            "conflicts":self.items.iter().filter(|i|i.conflict).count(),
            "failed":self.items.iter().filter(|i|!i.ok()||i.conflict && !force).count()});
        json!({"endpoint":self.paths.endpoint,"counts":counts,"records":self.items.iter().map(Item::render).collect::<Vec<_>>()})
    }
}

// The write has been acknowledged before entering this function. An error
// here means the remote change landed, even if a later GET failed.
fn reconcile(
    reader: &Reader,
    plan: &mut Plan,
    item: &Item,
    id: Option<&str>,
    requests: &mut Requests,
) -> Result<Value> {
    let endpoint = &plan.paths.endpoint;
    let id = id.ok_or_else(|| {
        Error::api(format!(
            "Create response did not include an id for endpoint: {endpoint}"
        ))
    })?;
    let id = &ContentId::parse(id).ok_or_else(|| {
        Error::api(format!(
            "Create response included an id with whitespace around it for endpoint: {endpoint}"
        ))
    })?;
    match item.action {
        Action::Delete => {
            plan.manifest.records.shift_remove(id.as_str());
            plan.manifest.save(&plan.paths, &now())?;
            plan.paths.clear_tombstone(id)?;
        }
        Action::Create | Action::Update => {
            let fresh = fetch_record(reader, endpoint, id, requests)?;
            let normalized = layout::payload(&plan.schema, &fresh);
            plan.paths
                .save_record(id, &normalized, Some(&item.local.id))?;
            plan.manifest.upsert(id, &normalized, &fresh);
            plan.manifest.save(&plan.paths, &now())?;
        }
    }
    Ok(
        json!({"endpoint":endpoint,"action":item.action.name(),"id":id,"source":item.local.file,"status":"succeeded"}),
    )
}

fn execute_item(
    reader: &Reader,
    writer: &Writer,
    plan: &mut Plan,
    item: &Item,
    requests: &mut Requests,
) -> Result<Value> {
    let endpoint = &plan.paths.endpoint;
    let local_id = &item.local.id;
    let payload = || {
        let raw = item.local.payload.as_ref().expect("verified local record");
        schema::normalize_payload(raw, &plan.schema)
    };
    let response = match item.action {
        Action::Create => writer.create_content(endpoint, &payload())?,
        Action::Update => writer.update_content(endpoint, local_id, &payload())?,
        Action::Delete => writer.delete_content(endpoint, local_id)?,
    };
    let data = requests.track(response);
    let id = match item.action {
        Action::Create => nonempty(&data["id"]),
        Action::Update | Action::Delete => Some(local_id.as_str()),
    };
    reconcile(reader, plan, item, id, requests).map_err(|e| {
        e.partial(item.action.recovery_message()).always(json!({"landedOperation":{"action":item.action.name(),"endpoint":plan.paths.endpoint,"id":id}}))
    })
}

/// Applies the plans in order and stops at the first failed operation. The
/// report lists what was attempted. The error, if any, is the one to return
/// for the whole push.
fn execute_plans(
    reader: &Reader,
    writer: &Writer,
    verbose: bool,
    plans: &mut [Plan],
    requests: &mut Requests,
) -> (Value, Option<Error>) {
    let mut results = vec![];
    for action in [Action::Create, Action::Update, Action::Delete] {
        for plan in plans.iter_mut() {
            let items = std::mem::take(&mut plan.items);
            for item in items.iter().filter(|i| i.action == action) {
                match execute_item(reader, writer, plan, item, requests) {
                    Ok(result) => results.push(result),
                    Err(e) => {
                        let succeeded = results.len();
                        let e = e.hide_api_details();
                        results.push(json!({"endpoint":plan.paths.endpoint,"action":item.action.name(),
                            "id":item.local.id,"file":item.local.file,"status":"failed","error":e.to_json(verbose)}));
                        let verdict =
                            Recovery::batch(succeeded, std::slice::from_ref(e.recovery()));
                        return (
                            json!({"attempted":results.len(),"succeeded":succeeded,"failed":1,"recovery":verdict.to_json(),"results":results}),
                            Some(Error::push_failed(
                                "Push stopped. Review the execution results before resuming.",
                                &e,
                                verdict,
                            )),
                        );
                    }
                }
            }
            plan.items = items;
        }
    }
    (
        json!({"attempted":results.len(),"succeeded":results.len(),"failed":0,"results":results}),
        None,
    )
}

/// Visits each selected endpoint with its manifest, schema and selected
/// local files, in order. A problem with a later endpoint is found only
/// after the earlier ones were visited.
///
/// An ID of `--id` or `--ids` that selects no file in any of the endpoints is
/// an error. A mistyped ID would otherwise look like a run with nothing to do.
fn each_endpoint(
    reader: &Reader,
    selection: &Selection,
    req: &mut Requests,
    mut visit: impl FnMut(Plan, Vec<Local>, &mut Requests) -> Result<()>,
) -> Result<()> {
    let names = selection.endpoints()?;
    let ids = selection.records.selectors()?;
    let mut unmatched: Vec<&ContentId> = ids.iter().collect();
    for name in names {
        let paths = Layout::new(&selection.dir, &name)?;
        if !paths.manifest.is_file() {
            return Err(missing_manifest(&name));
        }
        let schema = fetch_schema(reader, &name, req)?;
        let (manifest, mut locals) = paths.load(reader.service_domain().unwrap_or_default())?;
        locals.retain(|l| l.selected(&ids));
        unmatched.retain(|id| locals.iter().all(|l| &l.id != *id));
        let plan = Plan {
            paths,
            manifest,
            schema,
            items: vec![],
        };
        visit(plan, locals, req)?;
    }
    if !unmatched.is_empty() {
        return Err(Error::invalid(format!(
            "No managed file has the content ID: {}. --id and --ids take exact content IDs, not file names.",
            unmatched
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
        .always(json!({"unmatchedIds":unmatched})));
    }
    Ok(())
}

fn report(operation: Operation, selection: &Selection, endpoints: usize) -> Value {
    json!({"operation":operation.name(),"dir":selection.dir,"endpointCount":endpoints})
}

pub(crate) struct SyncStatus {
    selection: Selection,
}

impl Arguments for SyncStatus {
    fn define() -> Vec<Arg> {
        Selection::define()
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            selection: Selection::parse(m)?,
        })
    }
}

pub(crate) fn sync_status(reader: &Reader, args: &SyncStatus) -> Result<Output> {
    let mut req = Requests::default();
    let mut summaries = vec![];
    each_endpoint(reader, &args.selection, &mut req, |plan, locals, req| {
        summaries.push(status_of(reader, &plan.paths, &plan.manifest, locals, req)?);
        Ok(())
    })?;
    let mut data = report(
        Operation::ContentSyncStatus,
        &args.selection,
        summaries.len(),
    );
    data["endpoints"] = Value::Array(summaries);
    Ok(req.done(data))
}

/// The planned changes for the selected files, and what is wrong with them.
struct Checked {
    plans: Vec<Plan>,
    /// The report so far. The caller completes it.
    data: Value,
    /// Why the plans must not be applied, if they must not.
    failure: Option<Error>,
}

/// Plans the changes that the selected files ask for. `force` accepts a
/// record whose remote copy changed after the last pull.
fn check(
    reader: &Reader,
    operation: Operation,
    selection: &Selection,
    only_changed: bool,
    force: bool,
    req: &mut Requests,
) -> Result<Checked> {
    let mut summaries = vec![];
    let mut plans = vec![];
    each_endpoint(reader, selection, req, |mut plan, locals, req| {
        plan.verify(reader, only_changed, locals, req)?;
        summaries.push(plan.summary(force));
        plans.push(plan);
        Ok(())
    })?;
    let mut data = report(operation, selection, summaries.len());
    let items = plans.iter().flat_map(|p| &p.items);
    let invalid = items.clone().any(|item| !item.ok());
    let conflict = items.clone().any(|item| item.conflict);
    let failure = if invalid {
        Some(Error::invalid(
            "Managed files failed validation. Review the per-record errors.",
        ))
    } else if conflict && !force {
        Some(Error::conflict(
            "Managed files conflict with remote changes.",
        ))
    } else {
        None
    };
    data["totalRecords"] = json!(items.count());
    data["hasConflicts"] = json!(conflict);
    data["endpoints"] = Value::Array(summaries);
    Ok(Checked {
        plans,
        data,
        failure,
    })
}

pub(crate) struct Verify {
    selection: Selection,
    only_changed: bool,
}

fn only_changed() -> Arg {
    flag("only-changed", "Include only changed files")
}

impl Arguments for Verify {
    fn define() -> Vec<Arg> {
        let mut arguments = Selection::define();
        arguments.push(only_changed());
        arguments
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            selection: Selection::parse(m)?,
            only_changed: m.flag("only-changed"),
        })
    }
}

pub(crate) fn verify(reader: &Reader, args: &Verify) -> Result<Output> {
    let mut req = Requests::default();
    let Checked {
        mut data, failure, ..
    } = check(
        reader,
        Operation::ContentVerify,
        &args.selection,
        args.only_changed,
        false,
        &mut req,
    )?;
    data["hasFailures"] = json!(failure.is_some());
    match failure {
        None => Ok(req.done(data)),
        Some(error) => Err(error.always(data)),
    }
}

pub(crate) struct Push {
    pub mode: WriteMode,
    selection: Selection,
    only_changed: bool,
    force: bool,
}

impl Arguments for Push {
    const EXAMPLE: Option<&'static str> =
        Some("microcms content push posts --dir content --only-changed --dry-run --json");

    fn define() -> Vec<Arg> {
        let mut arguments = Selection::define();
        arguments.push(only_changed());
        arguments.push(flag(
            "force",
            "Allow stale timestamps after reviewing conflicts",
        ));
        arguments
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            selection: Selection::parse(m)?,
            only_changed: m.flag("only-changed"),
            force: m.flag("force"),
        })
    }
}

pub(crate) fn push(reader: &Reader, output: &OutputOptions, args: &Push) -> Result<Written> {
    let operation = WriteOperation::ContentPush;
    let writer = match args.mode {
        WriteMode::Preview => None,
        WriteMode::Execute(proof) => Some(reader.writer(proof)),
    };
    let execute = writer.is_some();
    let mut req = Requests::default();
    let Checked {
        mut plans,
        mut data,
        mut failure,
    } = check(
        reader,
        Operation::ContentPush,
        &args.selection,
        args.only_changed,
        args.force,
        &mut req,
    )?;
    data["execute"] = json!(execute);
    data["dryRun"] = json!(!execute);
    data = operation.describe(data);
    data["force"] = json!(args.force);
    data["blocked"] = json!(failure.is_some());
    if let Some(writer) = &writer {
        if failure.is_some() {
            data["execution"] = json!({"attempted":0,"succeeded":0,"failed":0,"results":[]});
        } else {
            let (result, stopped) =
                execute_plans(reader, writer, output.verbose, &mut plans, &mut req);
            data["execution"] = result;
            failure = stopped;
        }
    }
    data["hasFailures"] = json!(failure.is_some());
    match failure {
        None if execute => Ok(Written::Done(req.done(data))),
        None => Ok(Written::Preview(req.done(data))),
        Some(error) => Err(error.always(data)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Command, parse_words};

    /// The records that `content verify` selects for a command line.
    fn selectors(options: &[&str]) -> Result<Vec<ContentId>> {
        let line = ["content", "verify", "--dir", "content"];
        let argv: Vec<_> = line.iter().chain(options).map(|s| s.to_string()).collect();
        let Command::ContentVerify(verify) = parse_words(&argv)?.1 else {
            panic!("expected content verify")
        };
        verify.selection.records.selectors()
    }

    #[test]
    fn selectors_are_deduplicated_and_match_exact_ids_only() {
        let ids = selectors(&["--ids", "n,,n,item.json"]).unwrap();
        assert_eq!(
            ids.iter().map(ContentId::as_str).collect::<Vec<_>>(),
            ["n", "item.json"]
        );
        let local = |id: &str| Local {
            id: ContentId::parse(id).unwrap(),
            file: format!("records/{id}.json"),
            payload: None,
        };
        // `item.json` names the record with that ID, not the file of `item`.
        assert!(local("n").selected(&ids));
        assert!(local("item.json").selected(&ids));
        for other in ["item", "N", "n.json", "item.json.json"] {
            assert!(!local(other).selected(&ids), "{other}");
        }
        assert!(local("item").selected(&[]));
        for padded in [" n", "n, item.json", "n ,m"] {
            assert!(selectors(&["--ids", padded]).is_err(), "{padded:?}");
        }
        let empty = selectors(&["--ids", " , "]).unwrap_err();
        assert!(empty.message().contains("--ids"));
        assert!(selectors(&["--ids", " , ", "--id", "n"]).is_err());
    }
}
