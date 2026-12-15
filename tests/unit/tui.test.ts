import { describe, expect, it } from "vitest";
import { buildSchemaDiagramModel } from "../../src/core/schema-diagram.js";
import { moveSelection, renderTuiFrame } from "../../src/core/tui.js";

const model = buildSchemaDiagramModel([
  {
    endpoint: "articles",
    name: "記事",
    api: {
      apiFields: [
        { fieldId: "title", kind: "text", required: true },
        {
          fieldId: "tags",
          kind: "relationList",
          referencedApiEndpoint: "tags",
        },
        {
          fieldId: "blocks",
          kind: "repeater",
          customFieldIds: ["bodyBlock"],
        },
      ],
      customFields: [
        {
          fieldId: "bodyBlock",
          name: "本文ブロック",
          fields: [
            {
              fieldId: "related",
              kind: "relation",
              referencedApiEndpoint: "articles",
            },
          ],
        },
      ],
    },
  },
  {
    endpoint: "tags",
    name: "タグ",
    api: { apiFields: [{ fieldId: "name", kind: "text", required: true }] },
  },
]);

describe("tui frame", () => {
  it("shows the selected API with fields and both relation directions", () => {
    const frame = renderTuiFrame(model, 0, { width: 100, height: 32 });
    expect(frame).toContain("> articles  →2 ←1");
    expect(frame).toContain("記事 (articles)");
    expect(frame).toContain("tags[] → tags");
    expect(frame).toContain("blocks[].related → articles");
    expect(frame).toContain("articles.blocks[].related");
  });

  it("switches the detail pane with the selection", () => {
    const frame = renderTuiFrame(model, 1, { width: 100, height: 32 });
    expect(frame).toContain("> tags  →0 ←1");
    expect(frame).toContain("タグ (tags)");
    expect(frame).toContain("articles.tags[]");
  });

  it("wraps selection movement", () => {
    expect(moveSelection(0, -1, 2)).toBe(1);
    expect(moveSelection(1, 1, 2)).toBe(0);
    expect(moveSelection(0, 1, 0)).toBe(0);
  });
});
