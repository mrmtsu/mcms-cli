use super::*;
use index::{Content, Key};

#[derive(Default)]
struct NodeCounts<'a> {
    outgoing: usize,
    incoming: usize,
    sources: HashSet<Key<'a>>,
}
#[derive(Default)]
struct EndpointCounts {
    nodes: usize,
    outgoing: usize,
    incoming: usize,
    unreferenced: usize,
}

pub(super) fn append(
    payload: &mut Value,
    contents: &[Content<'_>],
    endpoints: &[String],
    scanned: &[&String],
    unknown: &[&Unknown],
) {
    let labels: BTreeMap<_, _> = contents
        .iter()
        .map(|item| (item.node.key, item.node.label))
        .collect();
    let scanned: HashSet<_> = scanned.iter().map(|s| s.as_str()).collect();
    let mut missing = HashSet::new();
    let mut unscanned = HashSet::new();
    let mut edges = index::edges(contents, |key| {
        if let Some(name) = labels.get(&key) {
            Name::Checked(*name)
        } else if scanned.contains(key.0) {
            Name::NotFound
        } else {
            Name::Unknown
        }
    });
    edges.sort_by_key(|edge| edge.key());
    let mut counts: HashMap<Key<'_>, NodeCounts<'_>> = HashMap::new();
    let mut by_endpoint: HashMap<&str, EndpointCounts> = HashMap::new();
    for edge in &edges {
        by_endpoint.entry(edge.from.key.0).or_default().outgoing += 1;
        by_endpoint.entry(edge.to.0).or_default().incoming += 1;
        counts.entry(edge.from.key).or_default().outgoing += 1;
        if labels.contains_key(&edge.to) {
            let target = counts.entry(edge.to).or_default();
            target.incoming += 1;
            target.sources.insert(edge.from.key);
        } else if scanned.contains(edge.to.0) {
            missing.insert(edge.to);
        } else {
            unscanned.insert(edge.to);
        }
    }
    let mut referenced = 0;
    let mut nodes = vec![];
    for ((ep, id), label) in labels {
        let c = counts.remove(&(ep, id)).unwrap_or_default();
        let summary = by_endpoint.entry(ep).or_default();
        summary.nodes += 1;
        if c.incoming > 0 {
            referenced += 1;
        } else {
            summary.unreferenced += 1;
        }
        nodes.push(
            json!({"endpoint":ep,"contentId":id,"displayName":label,"outgoingEdges":c.outgoing,
            "incomingEdges":c.incoming,"referencingContents":c.sources.len()}),
        );
    }
    let mut scope: Vec<_> = endpoints.iter().map(String::as_str).collect();
    scope.sort();
    let summaries=scope.into_iter().map(|ep|{
        let checked=scanned.contains(ep) && !unknown.iter().any(|item|item.endpoint==ep);
        let c=by_endpoint.entry(ep).or_default();
        json!({"endpoint":ep,"nodes":checked.then_some(c.nodes),"outgoingEdges":checked.then_some(c.outgoing),
            "incomingEdges":checked.then_some(c.incoming),"unreferencedNodes":checked.then_some(c.unreferenced)})
    }).collect();
    payload["summary"] = json!({"nodes":nodes.len(),"edges":edges.len(),"referencedNodes":referenced,
        "unreferencedNodes":nodes.len()-referenced,"missingTargets":missing.len(),"unscannedTargets":unscanned.len(),
        "unknownEndpoints":unknown.len()});
    payload["endpointSummary"] = Value::Array(summaries);
    payload["nodes"] = Value::Array(nodes);
    payload["edges"] = Value::Array(edges.into_iter().map(index::Edge::json).collect());
}
