import dagre from "@dagrejs/dagre";
import type { DiagramRelation } from "./schema-diagram.js";

type Point = { x: number; y: number };

function route(points: Point[]) {
  const point = ({ x, y }: Point) => Math.round(x * 10) / 10 + "," + Math.round(y * 10) / 10;
  const path = ["M" + point(points[0])];
  // Round bends while keeping the first and last segments aligned with the node boundary.
  for (let i = 1; i < points.length - 1; i++) {
    const p = points[i];
    const toward = (other: Point) => {
      const dx = other.x - p.x,
        dy = other.y - p.y;
      const t = Math.min(0.45, 24 / Math.hypot(dx, dy));
      return point({ x: p.x + dx * t, y: p.y + dy * t });
    };
    path.push("L" + toward(points[i - 1]), "Q" + point(p) + " " + toward(points[i + 1]));
  }
  path.push("L" + point(points[points.length - 1]));
  return path.join(" ");
}

export function layoutReferences(relations: DiagramRelation[], vertical: boolean) {
  const graph = new dagre.graphlib.Graph({ multigraph: true });
  graph.setGraph({
    rankdir: vertical ? "TB" : "LR",
    nodesep: vertical ? 16 : 42,
    ranksep: vertical ? 76 : 48,
    edgesep: 28,
    marginx: 16,
    marginy: 20,
  });
  // Keep schema identifiers out of the layout engine's internal key space.
  const keys = new Map<string, string>();
  function key(id: string) {
    const known = keys.get(id);
    if (known) return known;
    const k = "n" + keys.size;
    keys.set(id, k);
    graph.setNode(k, { width: vertical ? 128 : 174, height: 70 });
    return k;
  }
  const edges = relations.map((r, i) => {
    const edge = { v: key(r.from), w: key(r.to), name: "r" + i };
    const text = r.fieldPath + (r.multiple ? "[]" : "");
    const chars = Array.from(text);
    const caption = chars.length > 16 ? chars.slice(0, 15).join("") + "…" : text;
    const width = Array.from(caption).reduce((n, c) => n + (c.charCodeAt(0) > 127 ? 14 : 8), 16);
    graph.setEdge(edge, { width, height: 22, labelpos: "c" });
    return { edge, text, caption };
  });
  dagre.layout(graph);
  const nodes = Array.from(keys, ([id, k]) => {
    const { x, y, width, height } = graph.node(k);
    return { id, left: x - width / 2, top: y - height / 2, width, height };
  });
  const paths = edges.map(({ edge, text, caption }) => {
    const { points, x, y } = graph.edge(edge);
    // Give self-references their own ports, clear of diagonal links to the next rank.
    if (edge.v === edge.w) {
      const n = graph.node(edge.v);
      const dx = vertical ? n.width / 2 : 0,
        dy = vertical ? 0 : n.height / 2;
      const a = n.x + dx,
        b = n.y + dy;
      const d = vertical
        ? `M${a},${b - 17} C${a + ((x - a) * 4) / 3},${b - 30} ${a + ((x - a) * 4) / 3},${b + 30} ${a},${b + 17}`
        : `M${a - 24},${b} C${a - 46},${b + ((y - b) * 4) / 3} ${a + 46},${b + ((y - b) * 4) / 3} ${a + 24},${b}`;
      return { text, caption, x, y, d };
    }
    return { text, caption, x, y, d: route(points) };
  });
  return {
    width: Math.ceil(graph.graph().width!),
    height: Math.ceil(graph.graph().height!),
    nodes,
    paths,
  };
}
