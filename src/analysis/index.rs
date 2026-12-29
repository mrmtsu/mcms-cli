//! One schema-driven traversal for live scans, snapshots, graphs and diffs.
use super::*;
use serde::Deserialize;

#[derive(Default)]
pub(super) struct Model {
    pub labels: HashMap<String, Option<&'static str>>,
    pub relations: Vec<Relation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Relation {
    pub from: String,
    pub to: String,
    pub field_path: String,
    pub definition_path: Vec<Option<String>>,
    pub multiple: bool,
    pub required: bool,
}

impl Model {
    pub fn new(apis: &[Value]) -> Result<Self> {
        let mut diagram = schema::diagram_model(apis);
        let mut labels = HashMap::new();
        for api in array(&diagram["endpoints"]) {
            // Only title-like fields may be copied into a reduced snapshot.
            let label = ["title", "name", "label", "headline"]
                .into_iter()
                .find(|id| {
                    array(&api["fields"])
                        .iter()
                        .any(|f| f["kind"] == "text" && f["fieldId"] == *id)
                });
            labels.insert(text(&api["endpoint"]).to_owned(), label);
        }
        Ok(Self {
            labels,
            relations: serde_json::from_value(diagram["relations"].take())?,
        })
    }

    pub fn label(&self, ep: &str) -> Option<&'static str> {
        self.labels.get(ep).copied().flatten()
    }

    pub fn candidates(&self, endpoints: &[String], target: Option<&str>) -> Vec<String> {
        match target {
            None => endpoints.to_vec(),
            Some(target) => self
                .relations
                .iter()
                .filter(|r| r.to == target && endpoints.contains(&r.from))
                .map(|r| r.from.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        }
    }

    pub fn fields<'a>(&'a self, ep: &str, target: Option<&str>) -> Vec<&'a Relation> {
        self.relations
            .iter()
            .filter(|r| r.from == ep && target.is_none_or(|to| r.to == to))
            .collect()
    }
}

pub(super) fn record_id<'a>(record: &'a Value, endpoint: &'a str) -> &'a str {
    record["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .unwrap_or(endpoint)
}

pub(super) fn label_of<'a>(record: &'a Value, field: Option<&str>) -> Option<&'a str> {
    record[field?]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(super) fn relation_id(value: &Value) -> Option<&str> {
    value
        .as_str()
        .or_else(|| value["id"].as_str())
        .filter(|id| !id.is_empty())
}

pub(super) fn items(value: &Value, multiple: bool) -> &[Value] {
    if multiple && let Some(items) = value.as_array() {
        return items;
    }
    std::slice::from_ref(value)
}

impl Relation {
    // Definition identity matters when several custom fields in a repeater
    // use the same key for different relations.
    pub fn matches(&self, depth: usize, candidate: &Value) -> bool {
        match (
            self.definition_path.get(depth).and_then(Option::as_deref),
            candidate["fieldId"].as_str(),
        ) {
            (Some(expected), Some(actual)) => expected == actual,
            _ => true,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Name<'a> {
    Checked(Option<&'a str>),
    NotFound,
    Unknown,
}
impl<'a> Name<'a> {
    pub fn status(self) -> &'static str {
        match self {
            Self::Checked(Some(_)) => "resolved",
            Self::Checked(None) => "none",
            Self::NotFound => "not-found",
            Self::Unknown => "unknown",
        }
    }
    pub fn value(self) -> Option<&'a str> {
        match self {
            Self::Checked(name) => name,
            Self::NotFound | Self::Unknown => None,
        }
    }
    pub fn json(self) -> Value {
        json!({"displayName": self.value(), "displayNameStatus": self.status()})
    }
}

pub(super) type Key<'a> = (&'a str, &'a str);

#[derive(Clone, Copy)]
pub(super) struct Node<'a> {
    pub key: Key<'a>,
    pub label: Option<&'a str>,
}

pub(super) struct Field<'a> {
    pub relation: &'a Relation,
    pub path: String,
    pub ids: Vec<&'a str>,
    pub names: Vec<Option<Name<'a>>>,
}

pub(super) struct Content<'a> {
    pub node: Node<'a>,
    pub fields: Vec<Field<'a>>,
}

impl<'a> Content<'a> {
    pub fn new(
        record: &'a Value,
        ep: &'a str,
        model: &'a Model,
        relations: &[&'a Relation],
        scope: Option<&[String]>,
    ) -> Self {
        let node = Node {
            key: (ep, record_id(record, ep)),
            label: label_of(record, model.label(ep)),
        };
        let mut content = Self {
            node,
            fields: Vec::new(),
        };
        for relation in relations {
            let label = model
                .labels
                .get(&relation.to)
                .filter(|_| scope.is_none_or(|s| s.contains(&relation.to)))
                .copied();
            content.visit(
                record,
                relation,
                &relation.field_path,
                0,
                String::new(),
                label,
            );
        }
        content
    }
    fn visit(
        &mut self,
        record: &'a Value,
        relation: &'a Relation,
        remaining: &str,
        depth: usize,
        mut path: String,
        label: Option<Option<&str>>,
    ) {
        let (segment, next) = remaining
            .split_once('.')
            .map_or((remaining, None), |(a, b)| (a, Some(b)));
        let key = segment.strip_suffix("[]").unwrap_or(segment);
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(key);
        let child = &record[key];
        if let Some(next) = next {
            if key != segment {
                for (i, item) in array(child).iter().enumerate() {
                    if relation.matches(depth, item) {
                        self.visit(
                            item,
                            relation,
                            next,
                            depth + 1,
                            format!("{path}[{i}]"),
                            label,
                        );
                    }
                }
            } else if relation.matches(depth, child) && child.is_object() {
                self.visit(child, relation, next, depth + 1, path, label);
            }
            return;
        }
        let mut ids = Vec::new();
        let mut names = Vec::new();
        for item in items(child, relation.multiple) {
            if let Some(id) = relation_id(item) {
                ids.push(id);
                // An id-only object is the reduced representation. It is
                // insufficient to conclude that the target has no label.
                let expanded = item.as_object().is_some_and(|obj| obj.len() > 1);
                names.push(
                    label
                        .filter(|_| expanded)
                        .map(|f| Name::Checked(label_of(item, f))),
                );
            }
        }
        if !ids.is_empty() {
            self.fields.push(Field {
                relation,
                path,
                ids,
                names,
            });
        }
    }
}

pub(super) fn build<'a>(
    data: &'a Dataset,
    endpoints: &'a [String],
    target: Option<&str>,
    scope: &[String],
) -> Vec<Content<'a>> {
    let mut contents = Vec::new();
    for ep in endpoints {
        if let Some(records) = data.records.get(ep) {
            let fields = data.model.fields(ep, target);
            for record in records {
                contents.push(Content::new(record, ep, &data.model, &fields, Some(scope)));
            }
        }
    }
    contents
}

#[derive(Clone, Copy)]
pub(super) struct Edge<'a> {
    pub from: Node<'a>,
    pub field: &'a Field<'a>,
    pub index: Option<usize>,
    pub to: Key<'a>,
    pub name: Name<'a>,
}

impl<'a> Edge<'a> {
    pub fn key(self) -> (Key<'a>, &'a str, Option<usize>, Key<'a>) {
        (self.from.key, &self.field.path, self.index, self.to)
    }
    pub fn json(self) -> Value {
        json!({
            "fromEndpoint":self.from.key.0,"fromContentId":self.from.key.1,"fromDisplayName":self.from.label,
            "fieldPath":self.field.path,"index":self.index,"multiple":self.field.relation.multiple,
            "toEndpoint":self.to.0,"toContentId":self.to.1,"toDisplayName":self.name.value(),"toDisplayNameStatus":self.name.status()
        })
    }
}

pub(super) fn edges<'a>(
    contents: &'a [Content<'a>],
    lookup: impl Fn(Key<'a>) -> Name<'a>,
) -> Vec<Edge<'a>> {
    let mut edges = Vec::new();
    for content in contents {
        for field in &content.fields {
            for (i, id) in field.ids.iter().enumerate() {
                let to = (field.relation.to.as_str(), *id);
                let name = match lookup(to) {
                    name @ Name::Checked(_) => name,
                    fallback @ (Name::NotFound | Name::Unknown) => {
                        field.names[i].unwrap_or(fallback)
                    }
                };
                edges.push(Edge {
                    from: content.node,
                    field,
                    index: field.relation.multiple.then_some(i),
                    to,
                    name,
                });
            }
        }
    }
    edges
}
