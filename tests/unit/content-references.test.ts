import { describe, expect, it } from "vitest";
import {
  buildMergePlanEntities,
  buildReferenceIndex,
  collectContentReferences,
  displayNameFieldId,
  displayNameFromRecord,
  expandedTargetDisplayName,
  mergePlanEntityIds,
  planContentMerge,
  type ScannedEndpoint,
} from "../../src/core/content-references.js";
import { buildSchemaDiagramModel } from "../../src/core/schema-diagram.js";

// The worked example from the proposal: p1 has categories A and B,
// p2 has A, p3 has B.
const POSTS: ScannedEndpoint = {
  endpoint: "posts",
  records: [
    { id: "p1", title: "First post", categories: [{ id: "A" }, { id: "B" }] },
    { id: "p2", title: "Second post", categories: [{ id: "A" }] },
    { id: "p3", categories: [{ id: "B" }] },
  ],
};

const DISPLAY_NAME_FIELDS = new Map<string, string | null>([
  ["posts", "title"],
  ["categories", "name"],
]);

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
  it("finds the contents and places referencing category A, with display names", () => {
    const found = collectContentReferences([POSTS], RELATIONS, new Set(["A"]), DISPLAY_NAME_FIELDS);
    expect(found).toEqual([
      {
        endpoint: "posts",
        contentId: "p1",
        displayName: "First post",
        fieldPath: "categories",
        index: 0,
        multiple: true,
        targetId: "A",
      },
      {
        endpoint: "posts",
        contentId: "p2",
        displayName: "Second post",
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

  it("distinguishes repeater items by their custom field definition", () => {
    // Two definitions in one repeater share the field id "category" but
    // point at different endpoints. Only the product block references
    // categories; the event block references tags.
    const model = buildSchemaDiagramModel([
      {
        endpoint: "posts",
        api: {
          apiFields: [
            {
              fieldId: "blocks",
              kind: "repeater",
              customFieldIds: ["productBlock", "eventBlock"],
            },
          ],
          customFields: [
            {
              fieldId: "productBlock",
              fields: [
                { fieldId: "category", kind: "relation", referencedApiEndpoint: "categories" },
              ],
            },
            {
              fieldId: "eventBlock",
              fields: [{ fieldId: "category", kind: "relation", referencedApiEndpoint: "tags" }],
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
            blocks: [
              { fieldId: "productBlock", category: { id: "X" } },
              { fieldId: "eventBlock", category: { id: "X" } },
            ],
          },
        ],
      },
    ];
    const categoryRelations = model.relations.filter((relation) => relation.to === "categories");
    const found = collectContentReferences(scanned, categoryRelations, new Set(["X"]));
    expect(found.map((item) => item.fieldPath)).toEqual(["blocks[0].category"]);

    const plan = planContentMerge(scanned, categoryRelations, "X", "Y");
    expect(plan.summary.changedContents).toBe(1);
    expect(plan.contents[0].fields).toEqual([
      {
        fieldPath: "blocks[0].category",
        multiple: false,
        before: ["X"],
        after: ["Y"],
        duplicatesRemoved: 0,
      },
    ]);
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
    const plan = planContentMerge([POSTS], RELATIONS, "A", "B", new Set(), DISPLAY_NAME_FIELDS);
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
    expect(byId.get("p1")?.displayName).toBe("First post");
    // p3 has no title value: checked, and the display name is null.
    expect(byId.get("p3")).toMatchObject({
      changed: false,
      excluded: false,
      displayName: null,
    });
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

  it("excludes by endpoint:contentId, and a bare id excludes every endpoint", () => {
    const model = buildSchemaDiagramModel([
      {
        endpoint: "blogs",
        api: {
          apiFields: [
            { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
          ],
          customFields: [],
        },
      },
      {
        endpoint: "news",
        api: {
          apiFields: [
            { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
          ],
          customFields: [],
        },
      },
    ]);
    const scanned: ScannedEndpoint[] = [
      { endpoint: "blogs", records: [{ id: "p1", categories: [{ id: "A" }] }] },
      { endpoint: "news", records: [{ id: "p1", categories: [{ id: "A" }] }] },
    ];

    const scoped = planContentMerge(scanned, model.relations, "A", "B", new Set(["blogs:p1"]));
    expect(scoped.contents.map((item) => [item.endpoint, item.excluded, item.changed])).toEqual([
      ["blogs", true, false],
      ["news", false, true],
    ]);
    expect(scoped.summary.changedContents).toBe(1);
    expect(scoped.summary.remainingSourceContents).toBe(1);

    const bare = planContentMerge(scanned, model.relations, "A", "B", new Set(["p1"]));
    expect(bare.contents.every((item) => item.excluded)).toBe(true);
    expect(bare.summary.changedContents).toBe(0);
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

describe("display names", () => {
  it("picks only a title-like text field, never an arbitrary text field", () => {
    expect(
      displayNameFieldId([
        { fieldId: "slug", kind: "text" },
        { fieldId: "name", kind: "text" },
        { fieldId: "title", kind: "richEditor" },
      ]),
    ).toBe("name");
    expect(
      displayNameFieldId([
        { fieldId: "body", kind: "text" },
        { fieldId: "slug", kind: "text" },
      ]),
    ).toBeNull();
    expect(displayNameFieldId([{ fieldId: "body", kind: "richEditor" }])).toBeNull();
  });

  it("treats missing, empty and non-string label values as no display name", () => {
    expect(displayNameFromRecord({ title: "  Hello  " }, "title")).toBe("Hello");
    expect(displayNameFromRecord({ title: "   " }, "title")).toBeNull();
    expect(displayNameFromRecord({}, "title")).toBeNull();
    expect(displayNameFromRecord({ title: 42 }, "title")).toBeNull();
    expect(displayNameFromRecord({ title: "Hello" }, null)).toBeNull();
  });

  it("captures target display names from expanded relation values", () => {
    const scanned: ScannedEndpoint[] = [
      {
        endpoint: "posts",
        records: [
          {
            id: "p1",
            title: "First post",
            categories: [{ id: "A", name: "Category A" }, { id: "B", name: "" }, { id: "D" }],
          },
          { id: "p2", categories: ["C"] },
        ],
      },
    ];
    const index = buildReferenceIndex(scanned, RELATIONS, DISPLAY_NAME_FIELDS);
    expect(expandedTargetDisplayName(index, "categories", "A")).toEqual({
      displayName: "Category A",
      displayNameStatus: "resolved",
    });
    // Expanded but no label value: checked, none.
    expect(expandedTargetDisplayName(index, "categories", "B")).toEqual({
      displayName: null,
      displayNameStatus: "none",
    });
    // A bare id carries no label information at all, and neither does an
    // id-only object (how a reduced snapshot stores relation values).
    expect(expandedTargetDisplayName(index, "categories", "C")).toBeNull();
    expect(expandedTargetDisplayName(index, "categories", "D")).toBeNull();
    expect(expandedTargetDisplayName(index, "categories", "ZZZ")).toBeNull();
  });

  it("does not label expanded values when the target schema is unknown", () => {
    const scanned: ScannedEndpoint[] = [
      {
        endpoint: "posts",
        records: [{ id: "p1", categories: [{ id: "A", name: "Category A" }] }],
      },
    ];
    const index = buildReferenceIndex(scanned, RELATIONS, new Map([["posts", "title"]]));
    expect(expandedTargetDisplayName(index, "categories", "A")).toBeNull();
  });
});

describe("merge-plan entities", () => {
  it("collects every id in before/after, not only the merge source and target", () => {
    const scanned: ScannedEndpoint[] = [
      {
        endpoint: "posts",
        records: [
          { id: "p1", categories: [{ id: "A" }, { id: "C" }] },
          { id: "p2", categories: [{ id: "A" }] },
          { id: "p3", categories: [{ id: "B" }] },
        ],
      },
    ];
    const plan = planContentMerge(scanned, RELATIONS, "A", "B");
    expect(mergePlanEntityIds(plan.contents, ["A", "B"])).toEqual(["A", "B", "C"]);
    // Only-changed returns p1 and p2; B still appears through the extra ids.
    const changed = plan.contents.filter((item) => item.changed);
    expect(changed.map((item) => item.contentId)).toEqual(["p1", "p2"]);
    expect(mergePlanEntityIds(changed, ["A", "B"])).toEqual(["A", "B", "C"]);
  });

  it("nests entities by endpoint and keeps unresolved ids unknown", () => {
    const entities = buildMergePlanEntities(
      "categories",
      ["B", "A", "ZZZ"],
      new Map([
        ["A", { displayName: "Category A", displayNameStatus: "resolved" as const }],
        ["B", { displayName: null, displayNameStatus: "none" as const }],
      ]),
    );
    expect(entities).toEqual({
      categories: {
        A: { displayName: "Category A", displayNameStatus: "resolved" },
        B: { displayName: null, displayNameStatus: "none" },
        ZZZ: { displayName: null, displayNameStatus: "unknown" },
      },
    });
    expect(Object.keys(entities.categories)).toEqual(["A", "B", "ZZZ"]);
  });
});
