import { describe, expect, it } from "vitest";
import {
  collectContentReferences,
  planContentMerge,
  type ScannedEndpoint,
} from "../../src/core/content-references.js";
import { buildSchemaDiagramModel } from "../../src/core/schema-diagram.js";

// The worked example from the proposal: p1 has categories A and B,
// p2 has A, p3 has B.
const POSTS: ScannedEndpoint = {
  endpoint: "posts",
  records: [
    { id: "p1", categories: [{ id: "A" }, { id: "B" }] },
    { id: "p2", categories: [{ id: "A" }] },
    { id: "p3", categories: [{ id: "B" }] },
  ],
};

const RELATIONS = buildSchemaDiagramModel([
  {
    endpoint: "posts",
    api: {
      apiFields: [
        {
          fieldId: "categories",
          kind: "relationList",
          referencedApiEndpoint: "categories",
        },
      ],
      customFields: [],
    },
  },
]).relations;

describe("content references", () => {
  it("finds the contents and places referencing category A", () => {
    const found = collectContentReferences([POSTS], RELATIONS, new Set(["A"]));
    expect(found).toEqual([
      {
        endpoint: "posts",
        contentId: "p1",
        fieldPath: "categories",
        index: 0,
        multiple: true,
        targetId: "A",
      },
      {
        endpoint: "posts",
        contentId: "p2",
        fieldPath: "categories",
        index: 0,
        multiple: true,
        targetId: "A",
      },
    ]);
    // 2 contents, 2 places.
    expect(new Set(found.map((item) => item.contentId)).size).toBe(2);
    expect(found.length).toBe(2);
  });

  it("counts two references inside one content as one content and two places", () => {
    const model = buildSchemaDiagramModel([
      {
        endpoint: "posts",
        api: {
          apiFields: [
            { fieldId: "category", kind: "relation", referencedApiEndpoint: "categories" },
            { fieldId: "blocks", kind: "repeater", customFieldIds: ["block"] },
            { fieldId: "seo", kind: "custom", customFieldId: "seoBlock" },
          ],
          customFields: [
            {
              fieldId: "block",
              fields: [
                { fieldId: "category", kind: "relation", referencedApiEndpoint: "categories" },
              ],
            },
            {
              fieldId: "seoBlock",
              fields: [
                {
                  fieldId: "related",
                  kind: "relationList",
                  referencedApiEndpoint: "categories",
                },
              ],
            },
          ],
        },
      },
    ]);
    const scanned: ScannedEndpoint[] = [
      {
        endpoint: "posts",
        records: [
          {
            id: "p1",
            category: { id: "A" },
            blocks: [
              { fieldId: "block", category: { id: "B" } },
              { fieldId: "block", category: { id: "A" } },
            ],
            seo: { fieldId: "seoBlock", related: [{ id: "B" }, { id: "A" }] },
          },
        ],
      },
    ];
    const found = collectContentReferences(scanned, model.relations, new Set(["A"]));
    expect(found.map((item) => [item.fieldPath, item.index])).toEqual([
      ["category", null],
      ["blocks[1].category", null],
      ["seo.related", 1],
    ]);
    expect(new Set(found.map((item) => item.contentId)).size).toBe(1);
    expect(found.length).toBe(3);
  });

  it("accepts bare ids as relation values", () => {
    const scanned: ScannedEndpoint[] = [
      { endpoint: "posts", records: [{ id: "p1", categories: ["A", "B"] }] },
    ];
    const found = collectContentReferences(scanned, RELATIONS, new Set(["B"]));
    expect(found).toHaveLength(1);
    expect(found[0].index).toBe(1);
  });
});

describe("content merge-plan", () => {
  it("simulates merging A into B", () => {
    const plan = planContentMerge([POSTS], RELATIONS, "A", "B");
    expect(plan.summary).toEqual({
      scannedContents: 3,
      referencingContents: 2,
      changedContents: 2,
      duplicatesRemoved: 1,
      remainingSourceContents: 0,
      targetContentsBefore: 2,
      targetContentsAfter: 3,
    });
    const byId = new Map(plan.contents.map((item) => [item.contentId, item]));
    expect(byId.get("p1")?.fields).toEqual([
      {
        fieldPath: "categories",
        multiple: true,
        before: ["A", "B"],
        after: ["B"],
        duplicatesRemoved: 1,
      },
    ]);
    expect(byId.get("p2")?.fields[0]).toMatchObject({ before: ["A"], after: ["B"] });
    expect(byId.get("p3")).toMatchObject({ changed: false, excluded: false });
  });

  it("keeps excluded contents unchanged", () => {
    const plan = planContentMerge([POSTS], RELATIONS, "A", "B", new Set(["p1"]));
    expect(plan.summary.changedContents).toBe(1);
    expect(plan.summary.remainingSourceContents).toBe(1);
    expect(plan.summary.duplicatesRemoved).toBe(0);
    const p1 = plan.contents.find((item) => item.contentId === "p1");
    expect(p1).toMatchObject({ excluded: true, changed: false });
    expect(p1?.fields[0]).toMatchObject({ before: ["A", "B"], after: ["A", "B"] });
  });

  it("replaces a single relation and keeps first position in lists", () => {
    const model = buildSchemaDiagramModel([
      {
        endpoint: "posts",
        api: {
          apiFields: [
            { fieldId: "category", kind: "relation", referencedApiEndpoint: "categories" },
            { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
          ],
          customFields: [],
        },
      },
    ]);
    const scanned: ScannedEndpoint[] = [
      {
        endpoint: "posts",
        records: [{ id: "p1", category: { id: "A" }, categories: [{ id: "B" }, { id: "A" }] }],
      },
    ];
    const plan = planContentMerge(scanned, model.relations, "A", "B");
    expect(plan.contents[0].fields).toEqual([
      { fieldPath: "category", multiple: false, before: ["A"], after: ["B"], duplicatesRemoved: 0 },
      {
        fieldPath: "categories",
        multiple: true,
        before: ["B", "A"],
        after: ["B"],
        duplicatesRemoved: 1,
      },
    ]);
  });
});
