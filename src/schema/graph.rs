//! Layered SVG layout. Each rank has a reserved strip for its vertices and
//! each gap has an ordered lane per relation. Long links pass below the
//! intermediate ranks. Swapping flow/cross axes produces the mobile layout.
use super::diagram::text;
use indexmap::IndexSet;
use serde_json::Value;
use std::{cmp::Reverse, fmt::Write};

pub(super) struct Node<'a> {
    pub id: &'a str,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

pub(super) struct Path {
    pub text: String,
    pub caption: String,
    pub x: i32,
    pub y: i32,
    pub d: String,
}

pub(super) struct Layout<'a> {
    pub width: i32,
    pub height: i32,
    pub nodes: Vec<Node<'a>>,
    pub paths: Vec<Path>,
}

struct Edge {
    from: usize,
    to: usize,
    text: String,
    caption: String,
    width: i32,
}

impl Edge {
    fn new(ids: &IndexSet<&str>, r: &Value) -> Edge {
        let from = ids.get_index_of(text(&r["from"])).unwrap();
        let to = ids.get_index_of(text(&r["to"])).unwrap();
        let suffix = if r["multiple"] == true { "[]" } else { "" };
        let text = format!("{}{suffix}", text(&r["fieldPath"]));
        let caption = if text.chars().count() > 16 {
            text.chars().take(15).collect::<String>() + "…"
        } else {
            text.clone()
        };
        let width = 16
            + caption
                .chars()
                .map(|c| if c.is_ascii() { 8 } else { 14 })
                .sum::<i32>();
        Self {
            from,
            to,
            text,
            caption,
            width,
        }
    }
}

// Remove sources first. For cycles, favor the vertex with the most outgoing
// edges; references back to an earlier rank are drawn with reversed geometry.
fn rank(count: usize, edges: &[Edge]) -> Vec<usize> {
    let mut indegree = vec![0usize; count];
    let mut outgoing = vec![vec![]; count];
    let mut incoming = vec![vec![]; count];
    for edge in edges.iter().filter(|e| e.from != e.to) {
        indegree[edge.to] += 1;
        outgoing[edge.from].push(edge.to);
        incoming[edge.to].push(edge.from);
    }
    let mut placed = vec![false; count];
    let mut levels = vec![0; count];
    for _ in 0..count {
        let id = (0..count)
            .filter(|&i| !placed[i])
            .min_by_key(|&i| (indegree[i], Reverse(outgoing[i].len()), i))
            .unwrap();
        placed[id] = true;
        for &other in &outgoing[id] {
            if !placed[other] {
                levels[other] = levels[other].max(levels[id] + 1);
                indegree[other] -= 1;
            }
        }
        for &other in &incoming[id] {
            if !placed[other] {
                levels[other] = levels[other].max(levels[id] + 1);
            }
        }
    }
    levels
}

#[derive(Default)]
struct Layer {
    // Nodes, links passing across this layer, links crossing the following gap.
    nodes: Vec<usize>,
    through: Vec<usize>,
    links: Vec<usize>,
    start: i32,
    depth: i32,
    span: i32,
    label_space: i32,
}

// Logical coordinates. 'u' follows the edge direction, 'v' identifies a lane.
#[derive(Clone, Copy)]
struct Point(i32, i32);

impl Point {
    fn xy(self, vertical: bool) -> (i32, i32) {
        if vertical {
            (self.1, self.0)
        } else {
            (self.0, self.1)
        }
    }
    fn svg(self, vertical: bool) -> String {
        let (x, y) = self.xy(vertical);
        format!("{x},{y}")
    }
}

fn curve(d: &mut String, from: Point, to: Point, vertical: bool) {
    let mid = (from.0 + to.0) / 2;
    write!(
        d,
        " C{} {} {}",
        Point(mid, from.1).svg(vertical),
        Point(mid, to.1).svg(vertical),
        to.svg(vertical)
    )
    .unwrap();
}

pub(super) fn layout(relations: &[Value], vertical: bool) -> Layout<'_> {
    let ids: IndexSet<_> = relations
        .iter()
        .flat_map(|r| [text(&r["from"]), text(&r["to"])])
        .collect();
    let edges: Vec<_> = relations.iter().map(|r| Edge::new(&ids, r)).collect();
    let levels = rank(ids.len(), &edges);
    let mut layers: Vec<_> = (0..=levels.iter().max().copied().unwrap_or_default())
        .map(|_| Layer::default())
        .collect();
    let (width, height) = (if vertical { 128 } else { 174 }, 70);
    let (length, breadth) = if vertical {
        (height, width)
    } else {
        (width, height)
    };
    let mut loops = vec![0; ids.len()];
    let mut self_offset = vec![0; edges.len()];
    for (index, edge) in edges.iter().enumerate() {
        let (a, b) = (levels[edge.from], levels[edge.to]);
        if edge.from == edge.to {
            let offset = &mut loops[edge.from];
            let size = if vertical { edge.width + 22 } else { 36 };
            self_offset[index] = *offset + if vertical { size / 2 + 6 } else { size };
            *offset += size;
            if !vertical {
                layers[a].label_space = layers[a].label_space.max(edge.width);
            }
            continue;
        }
        let (lo, hi) = (a.min(b), a.max(b));
        for (i, layer) in layers[lo..hi].iter_mut().enumerate() {
            layer.links.push(index);
            if i != 0 {
                layer.through.push(index);
            }
        }
    }
    for (id, &level) in levels.iter().enumerate() {
        layers[level].nodes.push(id);
    }

    // First reserve node and caption space independently. Even a dense set of
    // parallel edges cannot put a caption inside another caption or node.
    let mut total = 16;
    let mut span = 0;
    let gap = if vertical { 20 } else { 38 };
    let lane_size = |i: usize| if vertical { edges[i].width + 16 } else { 34 };
    let mut centers = vec![0; ids.len()];
    for layer in &mut layers {
        layer.start = total;
        layer.depth = length.max(layer.label_space);
        let mut cross = 0;
        for &id in &layer.nodes {
            centers[id] = cross + breadth / 2;
            cross += breadth + loops[id] + gap;
        }
        cross = (cross - gap).max(0);
        layer.span = cross;
        let labels: i32 = layer.links.iter().map(|&i| lane_size(i)).sum();
        let lane_width = layer
            .links
            .iter()
            .map(|&i| edges[i].width)
            .max()
            .unwrap_or_default();
        total += layer.depth
            + if layer.links.is_empty() {
                0
            } else if vertical {
                84
            } else {
                lane_width + 64
            };
        span = span.max(cross).max(labels);
    }
    let mut tracks = vec![vec![]; edges.len()];
    let mut via = vec![vec![]; edges.len()];
    let mut extra = 0;
    for layer in &layers {
        for &id in &layer.nodes {
            centers[id] += 20 + (span - layer.span) / 2;
        }
    }
    for layer in &mut layers {
        let mut offset = 0;
        for &i in &layer.through {
            offset += 24;
            via[i].push(Point(layer.start + layer.depth / 2, 20 + span + offset));
        }
        extra = extra.max(offset);
        layer.links.sort_by_key(|&i| {
            let edge = &edges[i];
            (centers[edge.from] + centers[edge.to], i)
        });
        // Place labels as near the incident nodes as possible subject to the
        // required distance on both sides of every caption.
        let mut remaining: i32 = layer.links.iter().map(|&i| lane_size(i)).sum();
        let mut min = 20;
        for &i in &layer.links {
            let edge = &edges[i];
            let size = lane_size(i);
            let target = (centers[edge.from] + centers[edge.to]) / 2;
            let cross = (target - size / 2).clamp(min, 20 + span - remaining);
            tracks[i].push(cross + size / 2);
            min = cross + size;
            remaining -= size;
        }
    }

    // Keep parallel references and both directions of a cycle distinguishable
    // at the node boundary, even when the labels are hidden.
    let mut sides = vec![Vec::new(); 2 * ids.len()];
    for (i, edge) in edges.iter().enumerate() {
        if edge.from == edge.to {
            continue;
        }
        let (a, b) = if levels[edge.from] < levels[edge.to] {
            (edge.from, edge.to)
        } else {
            (edge.to, edge.from)
        };
        sides[2 * a].push((tracks[i][0], i));
        sides[2 * b + 1].push((*tracks[i].last().unwrap(), i));
    }
    let mut ports = vec![[0; 2]; edges.len()];
    for (side, links) in sides.iter_mut().enumerate() {
        links.sort_unstable();
        let count = links.len() as i32;
        for (order, &(_, edge)) in links.iter().enumerate() {
            let offset = (order as i32 + 1) * breadth / (count + 1) - breadth / 2;
            ports[edge][side % 2] = centers[side / 2] + offset;
        }
    }

    let nodes: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            let layer = &layers[levels[i]];
            let (left, top) = Point(
                layer.start + (layer.depth - length) / 2,
                centers[i] - breadth / 2,
            )
            .xy(vertical);
            Node {
                id,
                left,
                top,
                width,
                height,
            }
        })
        .collect();
    let paths = edges
        .into_iter()
        .enumerate()
        .map(|(i, edge)| {
            let mut d = String::new();
            let (a, b) = (levels[edge.from], levels[edge.to]);
            let (lo, hi) = (a.min(b), a.max(b));
            let source = &layers[lo];
            let target = &layers[hi];
            let mut label;
            if edge.from == edge.to {
                let u = source.start + source.depth / 2;
                let v = centers[edge.from] + breadth / 2;
                let radius = if vertical { 17 } else { 24 };
                label = Point(u, v + self_offset[i]);
                let reach = v + self_offset[i] * 4 / 3;
                write!(
                    d,
                    "M{} C{} {} {}",
                    Point(u - radius, v).svg(vertical),
                    Point(u - 2 * radius, reach).svg(vertical),
                    Point(u + 2 * radius, reach).svg(vertical),
                    Point(u + radius, v).svg(vertical)
                )
                .unwrap();
            } else {
                let mut points = vec![Point(
                    source.start + (source.depth + length) / 2,
                    ports[i][0],
                )];
                label = points[0];
                for j in lo..hi {
                    let u = (layers[j].start + layers[j].depth + layers[j + 1].start) / 2;
                    let v = tracks[i][j - lo];
                    if j == lo {
                        label = Point(u, v);
                        let half = if vertical { 12 } else { edge.width / 2 };
                        points.extend([Point(u - half, v), Point(u + half, v)]);
                    } else {
                        points.push(Point(u, v));
                    }
                    if j + 1 < hi {
                        let Point(u, v) = via[i][j - lo];
                        let half = layers[j + 1].depth / 2;
                        points.extend([Point(u - half, v), Point(u + half, v)]);
                    }
                }
                points.push(Point(
                    target.start + (target.depth - length) / 2,
                    ports[i][1],
                ));
                if a > b {
                    points.reverse();
                }
                write!(d, "M{}", points[0].svg(vertical)).unwrap();
                for pair in points.windows(2) {
                    curve(&mut d, pair[0], pair[1], vertical);
                }
            }
            let (x, y) = label.xy(vertical);
            Path {
                text: edge.text,
                caption: edge.caption,
                x,
                y,
                d,
            }
        })
        .collect();
    let (width, height) = Point(total + 16, span + extra + 40).xy(vertical);
    Layout {
        width,
        height,
        nodes,
        paths,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn separates_nodes_labels_parallel_paths_cycles_and_self_links() {
        let links = [
            ("articles", "author", "authors"),
            ("articles", "reviewer", "authors"),
            ("authors", "company", "companies"),
            ("companies", "owner", "authors"),
            ("articles", "related", "articles"),
            ("__proto__", "one", "constructor"),
            ("articles", "very.long.nested.path", "companies"),
        ]
        .map(|(a, k, b)| json!({"from":a,"fieldPath":k,"to":b}));
        for vertical in [false, true] {
            let graph = layout(&links, vertical);
            let nodes = &graph.nodes;
            assert_eq!(
                nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
                [
                    "articles",
                    "authors",
                    "companies",
                    "__proto__",
                    "constructor"
                ]
            );
            assert!(if vertical {
                nodes[1].top > nodes[0].top
            } else {
                nodes[1].left > nodes[0].left
            });
            let paths: HashSet<_> = graph.paths.iter().map(|p| &p.d).collect();
            assert_eq!(paths.len(), links.len());
            assert!(graph.paths[4].d.contains('C'));
            assert!(graph.paths[6].caption.ends_with('…'));
            for (i, n) in nodes.iter().enumerate() {
                assert!(
                    n.left >= 0
                        && n.top >= 0
                        && n.left + n.width <= graph.width
                        && n.top + n.height <= graph.height
                );
                for m in &nodes[..i] {
                    assert!(
                        (n.left - m.left).abs() >= n.width || (n.top - m.top).abs() >= n.height
                    );
                }
                for p in &graph.paths {
                    assert!(
                        p.x < n.left
                            || p.x > n.left + n.width
                            || p.y < n.top
                            || p.y > n.top + n.height
                    );
                }
            }
            for (i, p) in graph.paths.iter().enumerate() {
                for other in &graph.paths[..i] {
                    assert!(
                        (p.x - other.x).abs()
                            > 8 * (p.caption.len() + other.caption.len()) as i32 / 2
                            || (p.y - other.y).abs() > 22
                    );
                }
            }
        }
    }
}
