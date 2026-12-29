//! Pull and push the same managed-json layout. Planning gathers every endpoint
//! before execution. --force may override stale timestamps only.
use super::layout::{self, Layout, Local, ManagedName, Manifest};
use super::{Requests, content_id, content_ids, list_all, nonempty, read};
use crate::{
    Ctx, Error, Output, Result, client,
    error::{Kind, Recovery},
    now, schema,
    values::{ContentId, Endpoint},
};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::{collections::HashSet, fs};

fn selectors(ctx: &Ctx) -> Result<Vec<ContentId>> {
    if let Some(id) = ctx.get("id") {
        if ctx.has("ids") {
            return Err(Error::invalid("Do not pass --id together with --ids."));
        }
        return Ok(vec![content_id("--id <ID>", id)?]);
    }
    let Some(value) = ctx.get("ids") else {
        return Ok(Vec::new());
    };
    let ids = content_ids("--ids <LIST>", value)?;
    if ids.is_empty() {
        return Err(Error::invalid("--ids must not be empty."));
    }
    Ok(ids)
}

fn endpoints(ctx: &Ctx, endpoint: Option<&Endpoint>, dir: &str) -> Result<Vec<Endpoint>> {
    if let Some(endpoint) = endpoint {
        if ctx.has("endpoints") {
            return Err(Error::invalid(
                "Do not pass [endpoint] together with --endpoints.",
            ));
        }
        return Ok(vec![endpoint.clone()]);
    }
    if let Some(value) = ctx.get("endpoints") {
        let names = Endpoint::list(value);
        if names.is_empty() {
            return Err(Error::invalid("--endpoints must not be empty."));
        }
        return Ok(names);
    }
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
    names
        .iter()
        .map(|name| Endpoint::parse(name).ok_or_else(|| missing_manifest(name)))
        .collect()
}

fn missing_manifest(name: &str) -> Error {
    Error::invalid(format!(
        "Missing managed manifest for {name}. Pull into a new directory before planning changes."
    ))
}

fn fetch_schema(ctx: &Ctx, endpoint: &Endpoint, req: &mut Requests) -> Result<Value> {
    let info = req.track(client::get_api_info(ctx, endpoint)?);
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
    ctx: &Ctx,
    endpoint: &Endpoint,
    id: &ContentId,
    req: &mut Requests,
) -> Result<Value> {
    let value = req.track(client::get_content(ctx, endpoint, id, &json!({}))?);
    if value["id"].as_str() != Some(id.as_str()) {
        return Err(Error::api(format!(
            "Response id does not match {endpoint}/{id}. Local files were left unchanged."
        )));
    }
    Ok(value)
}

fn remote(
    ctx: &Ctx,
    endpoint: &Endpoint,
    id: &ContentId,
    req: &mut Requests,
) -> Result<Option<Value>> {
    match fetch_record(ctx, endpoint, id, req) {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == Kind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn pull(ctx: &Ctx, endpoint: Option<&Endpoint>) -> Result<Output> {
    let format = ctx.get("format").unwrap_or("managed-json");
    if !format.trim().eq_ignore_ascii_case("managed-json") {
        return Err(Error::invalid(format!(
            "Invalid format: {format}. Expected managed-json."
        )));
    }
    let out = read::out_path(ctx)?;
    let mut requests = Requests::default();
    let ids = selectors(ctx)?;
    let full = ids.is_empty();
    if !full && ctx.has("all") {
        return Err(Error::invalid(
            "--all cannot be combined with --id or --ids.",
        ));
    }
    if !full && endpoint.is_none() {
        return Err(Error::invalid("--id/--ids require an endpoint."));
    }
    let targets = if let Some(endpoint) = endpoint {
        vec![endpoint.clone()]
    } else if ctx.has("all") {
        read::targets(ctx, &mut requests)?.0
    } else {
        vec![]
    };
    if targets.is_empty() {
        return Err(Error::invalid("Endpoint is required unless --all is set."));
    }
    let mut results = vec![];
    for name in targets {
        let paths = Layout::new(out, &name)?;
        let info = fetch_schema(ctx, &name, &mut requests)?;
        let (existing, locals) = paths.load(ctx.service_domain.as_deref().unwrap_or_default())?;
        let time = now();
        let records: Vec<_> = if full {
            let mut page = requests.track(list_all(ctx, &name, &json!({}))?);
            let Value::Array(items) = page["contents"].take() else {
                unreachable!()
            };
            items
                .into_iter()
                .enumerate()
                .map(|(index, v)| record(v, &name, &format!("list-index-{index}")))
                .collect::<Result<_>>()?
        } else {
            ids.iter()
                .map(|id| fetch_record(ctx, &name, id, &mut requests))
                .collect::<Result<_>>()?
        };
        let count = records.len();
        let mut incoming: IndexMap<ContentId, &Value> = IndexMap::with_capacity(count);
        let mut manifest = Manifest::new(&name, ctx.service_domain.as_deref().unwrap_or_default());
        for item in &records {
            let id = nonempty(&item["id"]).ok_or_else(|| {
                Error::api(format!(
                    "Content response did not include id for endpoint: {name}"
                ))
            })?;
            ManagedName::parse(id)?;
            let id = ContentId::parse(id).ok_or_else(|| {
                Error::api(format!(
                    "Content response included an id with whitespace around it for endpoint: {name}"
                ))
            })?;
            if incoming.contains_key(&id) {
                return Err(Error::api(format!("Duplicate content id: {name}/{id}")));
            }
            incoming.insert(id, item);
        }
        if full {
            // Removing a manifest entry while leaving its record on disk
            // would make the next push recreate the missing remote record.
            for local in &locals {
                let id = local.id.as_str();
                if existing.records.contains_key(id) && !incoming.contains_key(id) {
                    return Err(Error::invalid(format!(
                        "Previously managed record missing from full pull: {name}/{id}. Check content sync-status or pull into a new directory."
                    )));
                }
            }
        }
        for local in &locals {
            if incoming.contains_key(local.id.as_str())
                && !local.payload.as_ref().is_some_and(|payload| {
                    existing
                        .records
                        .get(local.id.as_str())
                        .is_some_and(|entry| entry["sha256"] == layout::hash(payload))
                })
            {
                return Err(Error::invalid(format!(
                    "Pull would overwrite local changes to {name}/{}. Review them or pull into a new directory.",
                    local.id
                )));
            }
        }
        if !full {
            manifest.records = existing.records
        }
        paths.save_schema(&info)?;
        for (id, item) in &incoming {
            let normalized = layout::payload(&info, item);
            paths.save_record(id, &normalized, None)?;
            manifest.upsert(id, &normalized, item);
        }
        manifest.save(&paths, &time)?;
        results.push(json!({"endpoint":name,"count":count,"manifestPath":paths.manifest,"schemaPath":paths.schema,"fullSync":full}));
    }
    Ok(requests.done(json!({"operation":"content.pull","format":"managed-json","out":out,"endpointCount":results.len(),"endpoints":results})))
}

fn stale(entry: &Value, remote: &Value) -> bool {
    entry["remoteUpdatedAt"].as_str() != nonempty(&remote["updatedAt"])
}

fn sync_status(
    ctx: &Ctx,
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
                remote(ctx, endpoint, &local.id, req)?,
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
    fn verify(&mut self, ctx: &Ctx, records: Vec<Local>, requests: &mut Requests) -> Result<()> {
        let mut present = HashSet::new();
        for local in records {
            let id = &local.id;
            let entry = self.manifest.records.get(id.as_str());
            let (action, mut valid, mut errors, warnings) = if let Some(payload) = &local.payload {
                // Local records precede tombstones. Even unchanged records count
                // for duplicate-file checks when --only-changed is active.
                present.insert(id.clone());
                if ctx.has("only-changed")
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
                match remote(ctx, &self.paths.endpoint, id, requests)? {
                    Some(value) => conflict = stale(entry, &value),
                    None => {
                        errors.push(json!(format!("Remote content not found: {id}")));
                        if action == Action::Delete {
                            valid = false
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
    ctx: &Ctx,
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
    if item.action == Action::Delete {
        plan.manifest.records.shift_remove(id.as_str());
        plan.manifest.save(&plan.paths, &now())?;
        plan.paths.clear_tombstone(id)?;
    } else {
        let fresh = fetch_record(ctx, endpoint, id, requests)?;
        let normalized = layout::payload(&plan.schema, &fresh);
        plan.paths
            .save_record(id, &normalized, Some(&item.local.id))?;
        plan.manifest.upsert(id, &normalized, &fresh);
        plan.manifest.save(&plan.paths, &now())?;
    }
    Ok(
        json!({"endpoint":endpoint,"action":item.action.name(),"id":id,"source":item.local.file,"status":"succeeded"}),
    )
}

fn execute_item(ctx: &Ctx, plan: &mut Plan, item: &Item, requests: &mut Requests) -> Result<Value> {
    let endpoint = &plan.paths.endpoint;
    let local_id = &item.local.id;
    let response = match item.action {
        Action::Create | Action::Update => {
            let raw = item.local.payload.as_ref().expect("verified local record");
            let payload = schema::normalize_payload(raw, &plan.schema);
            if item.action == Action::Create {
                client::create_content(ctx, endpoint, &payload)?
            } else {
                client::update_content(ctx, endpoint, local_id, &payload)?
            }
        }
        Action::Delete => client::delete_content(ctx, endpoint, local_id)?,
    };
    let data = requests.track(response);
    let id = if item.action == Action::Create {
        nonempty(&data["id"])
    } else {
        Some(local_id.as_str())
    };
    reconcile(ctx, plan, item, id, requests).map_err(|e| {
        e.partial(item.action.recovery_message()).always(json!({"landedOperation":{"action":item.action.name(),"endpoint":plan.paths.endpoint,"id":id}}))
    })
}

/// Applies the plans in order and stops at the first failed operation. The
/// report lists what was attempted. The error, if any, is the one to return
/// for the whole push.
fn execute(ctx: &Ctx, plans: &mut [Plan], requests: &mut Requests) -> (Value, Option<Error>) {
    let mut results = vec![];
    for action in [Action::Create, Action::Update, Action::Delete] {
        for plan in plans.iter_mut() {
            let items = std::mem::take(&mut plan.items);
            for item in items.iter().filter(|i| i.action == action) {
                match execute_item(ctx, plan, item, requests) {
                    Ok(result) => results.push(result),
                    Err(e) => {
                        let succeeded = results.len();
                        let e = e.hide_api_details();
                        results.push(json!({"endpoint":plan.paths.endpoint,"action":item.action.name(),
                            "id":item.local.id,"file":item.local.file,"status":"failed","error":e.to_json(ctx.verbose)}));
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

pub(super) fn run(ctx: &Ctx, endpoint: Option<&Endpoint>) -> Result<Output> {
    let dir = ctx
        .get("dir")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::invalid("--dir must not be empty."))?;
    let names = endpoints(ctx, endpoint, dir)?;
    let ids = selectors(ctx)?;
    let operation = ctx.path.replace(' ', ".");
    let status = ctx.path == "content sync-status";
    let mut req = Requests::default();
    let mut summaries = vec![];
    let mut plans = vec![];
    for name in names {
        let paths = Layout::new(dir, &name)?;
        if !paths.manifest.is_file() {
            return Err(missing_manifest(&name));
        }
        let schema = fetch_schema(ctx, &name, &mut req)?;
        let (manifest, mut locals) =
            paths.load(ctx.service_domain.as_deref().unwrap_or_default())?;
        locals.retain(|l| l.selected(&ids));
        if status {
            summaries.push(sync_status(ctx, &paths, &manifest, locals, &mut req)?);
        } else {
            let mut plan = Plan {
                paths,
                manifest,
                schema,
                items: vec![],
            };
            plan.verify(ctx, locals, &mut req)?;
            summaries.push(plan.summary(ctx.has("force")));
            plans.push(plan);
        }
    }
    let mut data = json!({"operation":operation,"dir":dir,"endpointCount":summaries.len()});
    if status {
        data["endpoints"] = Value::Array(summaries);
        return Ok(req.done(data));
    }
    let items = plans.iter().flat_map(|p| &p.items);
    let invalid = items.clone().any(|item| !item.ok());
    let conflict = items.clone().any(|item| item.conflict);
    let force = ctx.has("force");
    let mut failure = if invalid {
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
    if ctx.path == "content push" {
        data["execute"] = json!(ctx.has("execute"));
        data["dryRun"] = json!(!ctx.has("execute"));
        data = crate::confirm("content.push", data);
        data["force"] = json!(force);
        data["blocked"] = json!(failure.is_some());
        if ctx.has("execute") {
            if failure.is_some() {
                data["execution"] = json!({"attempted":0,"succeeded":0,"failed":0,"results":[]});
            } else {
                let (result, stopped) = execute(ctx, &mut plans, &mut req);
                data["execution"] = result;
                failure = stopped;
            }
        }
    }
    data["hasFailures"] = json!(failure.is_some());
    match failure {
        None => Ok(req.done(data)),
        Some(error) => Err(error.always(data)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selectors_are_deduplicated_and_match_file_names() {
        let mut ctx = Ctx::default();
        ctx.options.insert("ids".into(), "n,,n,item.json".into());
        let ids = selectors(&ctx).unwrap();
        assert_eq!(
            ids.iter().map(ContentId::as_str).collect::<Vec<_>>(),
            ["n", "item.json"]
        );
        let local = Local {
            id: ContentId::parse("item").unwrap(),
            file: "records/item.json".into(),
            payload: None,
        };
        assert!(local.selected(&ids));
        for padded in [" n", "n, item.json", "n ,m"] {
            ctx.options.insert("ids".into(), padded.into());
            assert!(selectors(&ctx).is_err(), "{padded:?}");
        }
        ctx.options.insert("ids".into(), " , ".into());
        assert!(selectors(&ctx).unwrap_err().message().contains("--ids"));
        ctx.options.insert("id".into(), "n".into());
        assert!(selectors(&ctx).is_err());
    }
}
