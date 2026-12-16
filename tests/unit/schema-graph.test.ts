import { describe, expect, it } from "vitest";
import { layoutReferences } from "../../src/core/schema-graph.js";
import { buildSchemaDiagramModel } from "../../src/core/schema-diagram.js";
import { renderSchemaDiagramHtml } from "../../src/core/schema-html.js";

function link(from: string, fieldPath: string, to: string) {
  return {
    from,
    fieldPath,
    definitionPath: fieldPath.split(".").map(() => null),
    to,
    multiple: false,
    required: false,
  };
}

describe("schema reference graph", () => {
  it.each([false, true])(
    "keeps one vertex per endpoint and separates parallel paths (vertical=%s)",
    (vertical) => {
      const relations = [
        link("articles", "author", "authors"),
        link("articles", "reviewer", "authors"),
        link("authors", "company", "companies"),
        link("companies", "owner", "authors"),
        link("articles", "related", "articles"),
        link("__proto__", "one", "constructor"),
      ];
      const { nodes, paths, width, height } = layoutReferences(relations, vertical);
      expect(nodes.map((n) => n.id)).toEqual([
        "articles",
        "authors",
        "companies",
        "__proto__",
        "constructor",
      ]);
      expect(new Set(paths.map((p) => p.d)).size).toBe(relations.length);
      for (const node of nodes) {
        expect(node.left).toBeGreaterThanOrEqual(0);
        expect(node.top).toBeGreaterThanOrEqual(0);
        expect(node.left + node.width).toBeLessThanOrEqual(width);
        expect(node.top + node.height).toBeLessThanOrEqual(height);
      }
      for (const path of paths) expect(path.d).not.toMatch(/NaN|undefined|Infinity/);
      expect(paths[4].d).toContain("C");
      expect(vertical ? nodes[1].top : nodes[1].left).toBeGreaterThan(
        vertical ? nodes[0].top : nodes[0].left,
      );
    },
  );
  it("escapes labels and shows external and isolated endpoints separately", () => {
    const model = buildSchemaDiagramModel([
      {
        endpoint: "articles",
        api: {
          apiFields: [
            { fieldId: "x</text><script>", kind: "relation", referencedApiEndpoint: "authors" },
            { fieldId: "tags", kind: "relationList", referencedApiEndpoint: "authors" },
          ],
        },
      },
      { endpoint: "settings", api: { apiFields: [] } },
    ]);
    const html = renderSchemaDiagramHtml(model);
    expect(html.match(/class="vertex"/g)).toHaveLength(2);
    expect(html).not.toContain("x</text><script>");
    expect(html).toContain("tags[]");
    expect(html).toContain("x&lt;/text&gt;");
    expect(html).toMatch(/id="isolated"[\s\S]*?data-id="settings"/);
  });
  it("omits the graph canvas when there are no references", () => {
    const html = renderSchemaDiagramHtml(
      buildSchemaDiagramModel([{ endpoint: "settings", api: { apiFields: [] } }]),
    );
    expect(html).not.toContain('id="canvas"');
    expect(html).toContain('data-id="settings"');
  });
});
