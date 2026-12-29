//! Compare only endpoints whose contents are present on both sides.
//! Relation fields have their own (schema-only) intersection.
use super::*;
use index::{Content, Edge, Key, Relation};

type Records<'a> = BTreeMap<&'a str, BTreeMap<&'a str, &'a Value>>;

struct Side<'a> {
    data: &'a Dataset,
    records: Records<'a>,
}
impl<'a> Side<'a> {
    fn new(data: &'a Dataset) -> Self {
        let records = data
            .records
            .iter()
            .map(|(ep, list)| {
                let map = list
                    .iter()
                    .map(|item| (record_id(item, ep), item))
                    .collect();
                (ep.as_str(), map)
            })
            .collect();
        Self { data, records }
    }
    fn state(&self, ep: &str) -> String {
        if self.records.contains_key(ep) {
            "scanned".into()
        } else if let Some(u) = self.data.unknown.iter().find(|u| u.endpoint == ep) {
            format!("unknown ({})", u.reason)
        } else {
            "not in scope".into()
        }
    }
    fn name(&self, (ep, id): Key<'_>) -> Name<'a> {
        let Some(records) = self.records.get(ep) else {
            return Name::Unknown;
        };
        let Some(record) = records.get(id) else {
            return Name::NotFound;
        };
        Name::Checked(label_of(record, self.data.model.label(ep)))
    }
    fn contents(&self, compared: &[&'a str]) -> Vec<Content<'a>> {
        let mut contents = vec![];
        for &ep in compared {
            let fields = self.data.model.fields(ep, None);
            for record in self.records[ep].values() {
                contents.push(Content::new(record, ep, &self.data.model, &fields, None));
            }
        }
        contents
    }
    fn relations(&self, other: &Self) -> BTreeMap<(&'a str, &'a str, &'a str), &'a Relation> {
        self.data
            .model
            .relations
            .iter()
            .filter(|r| other.data.model.labels.contains_key(&r.from))
            .map(|r| ((r.from.as_str(), r.field_path.as_str(), r.to.as_str()), r))
            .collect()
    }
    fn origin(&self, path: &str) -> Value {
        json!({"path":path,"version":snapshot::VERSION,"serviceDomain":self.data.domain,"pulledAt":self.data.pulled_at,"scope":self.data.scope(true)})
    }
}

#[derive(Default)]
struct ReferenceChanges {
    added: Vec<Value>,
    removed: Vec<Value>,
    moved: Vec<Value>,
}

fn moved(from: Edge<'_>, to: Edge<'_>) -> Value {
    json!({
        "fromEndpoint":to.from.key.0,"fromContentId":to.from.key.1,"fromDisplayName":to.from.label,
        "fieldPath":to.field.relation.field_path,"beforeFieldPath":from.field.path,"afterFieldPath":to.field.path,
        "beforeIndex":from.index,"afterIndex":to.index,"multiple":to.field.relation.multiple,
        "toEndpoint":to.to.0,"toContentId":to.to.1,"toDisplayName":to.name.value(),"toDisplayNameStatus":to.name.status()
    })
}

// Exact places form a multiset. Ignore the position in a relation list:
// inserting one target shifts the rest, without changing their identities.
fn surplus<'a>(items: &[Edge<'a>], other: &[Edge<'a>]) -> Vec<Edge<'a>> {
    let mut counts = HashMap::with_capacity(other.len());
    for e in other {
        *counts
            .entry((e.from.key, e.field.path.as_str(), e.to))
            .or_insert(0usize) += 1;
    }
    let mut extra = vec![];
    for &e in items {
        let count = counts.get_mut(&(e.from.key, e.field.path.as_str(), e.to));
        if let Some(n) = count.filter(|n| **n > 0) {
            *n -= 1;
        } else {
            extra.push(e);
        }
    }
    extra.sort_by_key(|e| e.key());
    extra
}

fn changes(before: &[Edge<'_>], after: &[Edge<'_>]) -> ReferenceChanges {
    let removed = surplus(before, after);
    let added = surplus(after, before);
    // Pair remaining places by schema path and every custom definition
    // along it. A different block type represents a real removal/addition.
    let mut positions = HashMap::new();
    for (i, e) in added.iter().enumerate().rev() {
        let r = e.field.relation;
        positions
            .entry((e.from.key, r.field_path.as_str(), &r.definition_path, e.to))
            .or_insert_with(Vec::new)
            .push(i);
    }
    let mut paired = vec![false; added.len()];
    let mut result = ReferenceChanges::default();
    let mut moves = vec![];
    for e in removed {
        let r = e.field.relation;
        let key = (e.from.key, r.field_path.as_str(), &r.definition_path, e.to);
        if let Some(i) = positions.get_mut(&key).and_then(Vec::pop) {
            paired[i] = true;
            moves.push((e, added[i]));
        } else {
            result.removed.push(e.json());
        }
    }
    moves.sort_by_key(|(a, b)| {
        (
            b.from.key,
            b.field.relation.field_path.as_str(),
            a.field.path.as_str(),
            b.field.path.as_str(),
            b.to,
        )
    });
    result.moved = moves.into_iter().map(|(a, b)| moved(a, b)).collect();
    result.added = added
        .into_iter()
        .zip(paired)
        .filter(|(_, paired)| !paired)
        .map(|(e, _)| e.json())
        .collect();
    result
}

fn warnings(a: &Dataset, b: &Dataset) -> Result<Vec<String>> {
    let mut warnings = vec![];
    match (&a.domain,&b.domain) {
        (Some(left),Some(right)) if left!=right=>return Err(Error::invalid(format!("Snapshots are from different services: \"{left}\" and \"{right}\". Contents cannot be matched across services."))),
        (None,_)|(_,None)=>warnings.push("One snapshot has no service domain recorded, so both being the same service could not be verified.".into()),
        _=>{}
    }
    if a.published != b.published {
        warnings.push("The snapshots differ in publishedOnly scope; contents may appear or disappear because of the scope, not because they changed.".into());
    }
    if a.full != b.full {
        warnings.push("Only one snapshot is --full, so field value changes are not compared; contents, display names and references still are.".into());
    } else if !a.full {
        warnings.push("Neither snapshot is --full, so body and other field edits are not detected; contents appearing or disappearing, display name changes and reference changes still are. Capture with --full to compare field values.".into());
    }
    if timestamp(&b.pulled_at) < timestamp(&a.pulled_at) {
        warnings.push("The second snapshot was pulled earlier than the first; added and removed are reported in the order given.".into());
    }
    Ok(warnings)
}

fn changed_fields(a: &Value, b: &Value) -> Vec<String> {
    let keys = |v: &Value| {
        v.as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>()
    };
    keys(a)
        .union(&keys(b))
        .filter(|k| {
            k.as_str() != "id"
                && match (a.get(*k), b.get(*k)) {
                    (Some(x), Some(y)) => x != y,
                    _ => true,
                }
        })
        .cloned()
        .collect()
}

fn relation_change(r: &Relation) -> Value {
    json!({"endpoint":r.from,"fieldPath":r.field_path,"toEndpoint":r.to,"multiple":r.multiple,"required":r.required})
}

fn compare(a: &Dataset, b: &Dataset, left: &str, right: &str) -> Result<Value> {
    let mut warnings = warnings(a, b)?;
    let before = Side::new(a);
    let after = Side::new(b);
    let mut compared = vec![];
    let mut skipped = vec![];
    let mut not_compared = vec![];
    for ep in a
        .endpoints
        .iter()
        .chain(&b.endpoints)
        .map(String::as_str)
        .collect::<BTreeSet<_>>()
    {
        if before.records.contains_key(ep) && after.records.contains_key(ep) {
            compared.push(ep);
        } else {
            skipped.push(ep);
            not_compared
                .push(json!({"endpoint":ep,"before":before.state(ep),"after":after.state(ep)}));
        }
    }
    if !skipped.is_empty() {
        warnings.push(format!("Endpoints not compared ({}): they were outside one snapshot's scope or unreadable in one of them, so their contents are neither added nor removed here; they are unknown.",skipped.join(", ")));
    }
    let old = before.contents(&compared);
    let new = after.contents(&compared);
    let old_edges = index::edges(&old, |key| before.name(key));
    let new_edges = index::edges(&new, |key| after.name(key));
    let refs = changes(&old_edges, &new_edges);
    let mut added = vec![];
    let mut removed = vec![];
    let mut renamed = vec![];
    let mut changed = vec![];
    let mut summaries = vec![];
    for &ep in &compared {
        let (start_add, start_remove, start_rename, start_change) =
            (added.len(), removed.len(), renamed.len(), changed.len());
        let (prev, next) = (&before.records[ep], &after.records[ep]);
        for &id in next.keys() {
            if !prev.contains_key(id) {
                added.push(
                    json!({"endpoint":ep,"contentId":id,"displayName":after.name((ep,id)).value()}),
                );
            }
        }
        for (&id, record) in prev {
            let name = before.name((ep, id)).value();
            let Some(other) = next.get(id) else {
                removed.push(json!({"endpoint":ep,"contentId":id,"displayName":name}));
                continue;
            };
            let new_name = after.name((ep, id)).value();
            if name != new_name {
                renamed.push(json!({"endpoint":ep,"contentId":id,"beforeDisplayName":name,"afterDisplayName":new_name}));
            }
            if a.full && b.full {
                let fields = changed_fields(record, other);
                if !fields.is_empty() {
                    changed.push(json!({"endpoint":ep,"contentId":id,"displayName":new_name,"changedFields":fields}));
                }
            }
        }
        let count = |list: &[Value]| list.iter().filter(|v| v["fromEndpoint"] == ep).count();
        summaries.push(json!({"endpoint":ep,"contentsBefore":prev.len(),"contentsAfter":next.len(),
            "addedContents":added.len()-start_add,"removedContents":removed.len()-start_remove,
            "renamedContents":renamed.len()-start_rename,"changedContents":changed.len()-start_change,
            "addedReferences":count(&refs.added),"removedReferences":count(&refs.removed),"movedReferences":count(&refs.moved)}));
    }
    let before_relations = before.relations(&after);
    let after_relations = after.relations(&before);
    let new_fields: Vec<_> = after_relations
        .iter()
        .filter(|(k, _)| !before_relations.contains_key(*k))
        .map(|(_, r)| relation_change(r))
        .collect();
    let gone_fields: Vec<_> = before_relations
        .iter()
        .filter(|(k, _)| !after_relations.contains_key(*k))
        .map(|(_, r)| relation_change(r))
        .collect();
    let has_diff = [
        &added,
        &removed,
        &renamed,
        &changed,
        &refs.added,
        &refs.removed,
        &refs.moved,
        &new_fields,
        &gone_fields,
    ]
    .iter()
    .any(|v| !v.is_empty());
    let summary = json!({
        "comparedEndpoints":compared.len(),"notComparedEndpoints":skipped.len(),
        "contentsBefore":old.len(),"contentsAfter":new.len(),
        "addedContents":added.len(),"removedContents":removed.len(),"renamedContents":renamed.len(),"changedContents":changed.len(),
        "referencesBefore":old_edges.len(),"referencesAfter":new_edges.len(),"addedReferences":refs.added.len(),
        "removedReferences":refs.removed.len(),"movedReferences":refs.moved.len(),
        "addedRelationFields":new_fields.len(),"removedRelationFields":gone_fields.len()
    });
    let mut result = json!({"operation":"content.snapshot.diff","serviceDomain":b.domain.as_ref().or(a.domain.as_ref()),"checkedAt":b.pulled_at,
        "before":before.origin(left),"after":after.origin(right),"hasDiff":has_diff,"comparedEndpoints":compared,"notComparedEndpoints":not_compared,
        "summary":summary,"endpointSummary":summaries});
    result["addedContents"] = Value::Array(added);
    result["removedContents"] = Value::Array(removed);
    result["renamedContents"] = Value::Array(renamed);
    result["changedContents"] = Value::Array(changed);
    result["addedReferences"] = Value::Array(refs.added);
    result["removedReferences"] = Value::Array(refs.removed);
    result["movedReferences"] = Value::Array(refs.moved);
    result["schemaChanges"] =
        json!({"addedRelationFields":new_fields,"removedRelationFields":gone_fields});
    result["warnings"] = json!(warnings);
    Ok(result)
}

pub(crate) struct SnapshotDiff {
    pub before: String,
    pub after: String,
    pub exit_code: bool,
}

impl Arguments for SnapshotDiff {
    const EXAMPLE: Option<&'static str> =
        Some("microcms content snapshot diff before.json after.json --exit-code --json");

    fn define() -> Vec<Arg> {
        vec![
            required("before", "Earlier snapshot file").value_hint(ValueHint::FilePath),
            required("after", "Later snapshot file").value_hint(ValueHint::FilePath),
            exit_code(),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            before: m.required("before"),
            after: m.required("after"),
            exit_code: m.flag("exit-code"),
        })
    }
}

pub(crate) fn snapshot_diff(args: &SnapshotDiff) -> Result<Output> {
    let (left, right) = (&args.before, &args.after);
    let a = snapshot::parse(read_json(left)?, left)?;
    let b = snapshot::parse(read_json(right)?, right)?;
    let diff = compare(&a, &b, left, right)?;
    let changed = diff["hasDiff"] == true;
    Ok(Output::new(diff).fail_if(changed && args.exit_code))
}
