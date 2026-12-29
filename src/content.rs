//! Content commands. Reads needed for validation never authorize writes.
mod batch;
mod layout;
mod managed;
mod read;

use crate::{
    Error, Output, Result, Written,
    args::{
        Arguments, Matches, WriteMode, WriteOperation, choice, draft_key, endpoint, id, input,
        option,
    },
    auth::Session,
    client, read_json, schema,
    values::{ContentId, Endpoint, PublishStatus},
};
pub(crate) use batch::{Bulk, Import, bulk, import};
use clap::Arg;
pub(crate) use managed::{Pull, Push, SyncStatus, Verify, pull, push, sync_status, verify};
pub(crate) use read::{Diff, Export, List, MetaList, diff, export, list, list_all, meta_list};
use serde_json::{Value, json};

const SYSTEM_FIELDS: [&str; 5] = ["id", "createdAt", "updatedAt", "publishedAt", "revisedAt"];

fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.trim().is_empty())
}

fn object_file(file: &str) -> Result<Value> {
    let data = read_json(file)?;
    if !data.is_object() {
        return Err(Error::invalid("Payload must be a JSON object"));
    }
    Ok(data)
}

// Calls updating more than one object report the most recent non-null request id.
#[derive(Default)]
struct Requests(Option<String>);
impl Requests {
    fn track(&mut self, output: Output) -> Value {
        if output.request_id.is_some() {
            self.0 = output.request_id;
        }
        output.data
    }
    fn done(self, data: Value) -> Output {
        Output::with_id(data, self.0)
    }
}

pub(crate) struct Get {
    pub endpoint: Endpoint,
    pub id: ContentId,
    pub draft_key: Option<String>,
}

impl Arguments for Get {
    fn define() -> Vec<Arg> {
        vec![endpoint(), id(), draft_key()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
            id: m.id()?,
            draft_key: m.text("draft-key"),
        })
    }
}

pub(crate) fn get(session: &Session, args: &Get) -> Result<Output> {
    let query = read::draft_query(args.draft_key.as_deref());
    client::get_content(session, &args.endpoint, &args.id, &query)
}

pub(crate) struct MetaGet {
    pub endpoint: Endpoint,
    pub id: ContentId,
}

impl Arguments for MetaGet {
    fn define() -> Vec<Arg> {
        vec![endpoint(), id()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            endpoint: m.endpoint(),
            id: m.id()?,
        })
    }
}

pub(crate) struct Create {
    pub mode: WriteMode,
    pub endpoint: Endpoint,
    pub file: String,
}

impl Arguments for Create {
    const EXAMPLE: Option<&'static str> =
        Some("microcms content create posts --file post.json --dry-run --json");

    fn define() -> Vec<Arg> {
        vec![endpoint(), input()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            endpoint: m.endpoint(),
            file: m.required("file"),
        })
    }
}

pub(crate) fn create(session: &Session, args: &Create) -> Result<Written> {
    write_record(session, args.mode, &args.endpoint, None, &args.file)
}

pub(crate) struct Update {
    pub mode: WriteMode,
    pub endpoint: Endpoint,
    pub id: ContentId,
    pub file: String,
}

impl Arguments for Update {
    fn define() -> Vec<Arg> {
        vec![endpoint(), id(), input()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            endpoint: m.endpoint(),
            id: m.id()?,
            file: m.required("file"),
        })
    }
}

pub(crate) fn update(session: &Session, args: &Update) -> Result<Written> {
    let id = Some(&args.id);
    write_record(session, args.mode, &args.endpoint, id, &args.file)
}

/// Creates a record, or updates the record `id`.
fn write_record(
    session: &Session,
    mode: WriteMode,
    endpoint: &Endpoint,
    id: Option<&ContentId>,
    file: &str,
) -> Result<Written> {
    let (operation, action) = match id {
        None => (WriteOperation::ContentCreate, "create"),
        Some(_) => (WriteOperation::ContentUpdate, "update"),
    };
    let payload = object_file(file)?;
    // Schema discovery is best effort for normal writes and single-record previews,
    // so content-only credentials keep working without Management API permissions.
    let mut requests = Requests::default();
    let info = client::get_api_info(session, endpoint)
        .map(|output| requests.track(output))
        .unwrap_or_default();
    let mut validation = schema::validate_fields(&payload, &info, id.is_some());
    if info.is_null() {
        validation["warnings"] =
            json!(["Schema unavailable. Only the JSON object shape was checked."]);
    }
    if validation["valid"] != true {
        let reason = schema::failure_summary(&validation, false);
        validation["endpoint"] = json!(endpoint);
        if let Some(id) = id {
            validation["id"] = json!(id);
        }
        validation["file"] = json!(file);
        return Err(
            Error::invalid(format!("Content {action} validation failed: {reason}"))
                .always(validation),
        );
    }
    let normalized = schema::normalize_payload(&payload, &info);
    if mode == WriteMode::Execute {
        let output = match id {
            None => client::create_content(session, mode, endpoint, &normalized),
            Some(id) => client::update_content(session, mode, endpoint, id, &normalized),
        };
        return output.map(Written::Done);
    }
    let mut data = json!({"dryRun":true,"operation":operation.name(),"endpoint":endpoint});
    if let Some(id) = id {
        data["id"] = json!(id)
    }
    data["payload"] = payload;
    data["normalizedPayload"] = normalized;
    data["validation"] = validation;
    Ok(Written::Preview(requests.done(operation.describe(data))))
}

/// What a change to one record would do, for a preview that sends no request.
fn preview(operation: WriteOperation, endpoint: &Endpoint, id: &ContentId) -> Value {
    json!({"dryRun":true,"operation":operation.name(),"endpoint":endpoint,"id":id})
}

pub(crate) struct Delete {
    pub mode: WriteMode,
    pub endpoint: Endpoint,
    pub id: ContentId,
}

impl Arguments for Delete {
    fn define() -> Vec<Arg> {
        vec![endpoint(), id()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            endpoint: m.endpoint(),
            id: m.id()?,
        })
    }
}

pub(crate) fn delete(session: &Session, args: &Delete) -> Result<Written> {
    let operation = WriteOperation::ContentDelete;
    if args.mode == WriteMode::Execute {
        return client::delete_content(session, args.mode, &args.endpoint, &args.id)
            .map(Written::Done);
    }
    let data = preview(operation, &args.endpoint, &args.id);
    Ok(Written::Preview(Output::new(operation.describe(data))))
}

pub(crate) struct StatusSet {
    pub mode: WriteMode,
    pub endpoint: Endpoint,
    pub id: ContentId,
    pub status: PublishStatus,
}

impl Arguments for StatusSet {
    fn define() -> Vec<Arg> {
        vec![
            endpoint(),
            id(),
            choice::<PublishStatus>("status", "STATUS", "New publishing status")
                .ignore_case(true)
                .required(true),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            endpoint: m.endpoint(),
            id: m.id()?,
            status: m.choice("status").expect("required argument"),
        })
    }
}

pub(crate) fn set_status(session: &Session, args: &StatusSet) -> Result<Written> {
    let operation = WriteOperation::ContentStatusSet;
    if args.mode == WriteMode::Execute {
        return client::patch_content_status(
            session,
            args.mode,
            &args.endpoint,
            &args.id,
            args.status,
        )
        .map(Written::Done);
    }
    let mut data = preview(operation, &args.endpoint, &args.id);
    data["status"] = json!(args.status);
    Ok(Written::Preview(Output::new(operation.describe(data))))
}

pub(crate) struct CreatedBySet {
    pub mode: WriteMode,
    pub endpoint: Endpoint,
    pub id: ContentId,
    pub member: String,
}

impl Arguments for CreatedBySet {
    fn define() -> Vec<Arg> {
        vec![
            endpoint(),
            id(),
            option("member", "ID", "Member ID").required(true),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            mode: m.write_mode(),
            endpoint: m.endpoint(),
            id: m.id()?,
            member: m.required("member").trim().to_owned(),
        })
    }
}

pub(crate) fn set_created_by(session: &Session, args: &CreatedBySet) -> Result<Written> {
    let operation = WriteOperation::ContentCreatedBySet;
    if args.mode == WriteMode::Execute {
        return client::patch_content_created_by(
            session,
            args.mode,
            &args.endpoint,
            &args.id,
            &args.member,
        )
        .map(Written::Done);
    }
    let mut data = preview(operation, &args.endpoint, &args.id);
    data["memberId"] = json!(args.member);
    Ok(Written::Preview(Output::new(operation.describe(data))))
}
