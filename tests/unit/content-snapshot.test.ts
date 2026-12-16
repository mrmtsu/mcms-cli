import { describe, expect, it } from "vitest";
import {
  buildReferenceIndex,
  collectReferencesFromIndex,
  displayNameFieldsByEndpoint,
  planMergeFromIndex,
} from "../../src/core/content-references.js";
import {
  buildContentSnapshot,
  parseContentSnapshot,
  CONTENT_SNAPSHOT_VERSION,
} from "../../src/core/content-snapshot.js";
import { buildSchemaDiagramModel } from "../../src/core/schema-diagram.js";

// p1 = [A, B], p2 = [A], p3 = [B]; news could not be read (403).
const CATEGORIES_API = { apiFields: [{ fieldId: "name", kind: "text" }] };
const POSTS_API = {
  apiFields: [
    { fieldId: "title", kind: "text" },
    { fieldId: "body", kind: "richEditor" },
    { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
  ],
};
const POSTS = [
  {
    id: "p1",
    title: "First post",
    body: "<p>secret body</p>",
    categories: [
      { id: "A", name: "A", body: "expanded category body" },
      { id: "B", name: "B" },
    ],
  },
  { id: "p2", title: "Second post", body: "<p>more</p>", categories: [{ id: "A", name: "A" }] },
  { id: "p3", title: "Third post", body: "<p>more</p>", categories: [{ id: "B", name: "B" }] },
];

function buildSnapshot(full = false) {
  return buildContentSnapshot({
    serviceDomain: "mock",
    pulledAt: "2026-12-16T00:00:00.000Z",
    full,
    endpoints: [
      {
        endpoint: "categories",
        api: CATEGORIES_API,
        records: [
          { id: "A", name: "A" },
          { id: "B", name: "B" },
        ],
      },
      { endpoint: "posts", api: POSTS_API, records: POSTS },
      { endpoint: "news", unknownReason: "schema: mock schema error" },
    ],
  });
}

describe("content snapshot", () => {
  it("stores scope, schemas and reduced records by default", () => {
    const snapshot = buildSnapshot();
    expect(snapshot.version).toBe(CONTENT_SNAPSHOT_VERSION);
    expect(snapshot.pulledAt).toBe("2026-12-16T00:00:00.000Z");
    expect(snapshot.serviceDomain).toBe("mock");
    expect(snapshot.scope).toEqual({
      publishedOnly: true,
      full: false,
      endpoints: [
        { endpoint: "categories", recordCount: 2 },
        { endpoint: "posts", recordCount: 3 },
        { endpoint: "news", recordCount: null },
      ],
      unknownEndpoints: [{ endpoint: "news", reason: "schema: mock schema error" }],
    });
    expect(snapshot.apis.map((entry) => entry.endpoint)).toEqual(["categories", "posts"]);
    const posts = snapshot.contents.find((entry) => entry.endpoint === "posts");
    // Id, label and reference ids only: no body, no expanded category.
    expect(posts?.records[0]).toEqual({
      id: "p1",
      title: "First post",
      categories: [{ id: "A" }, { id: "B" }],
    });
    expect(JSON.stringify(snapshot)).not.toContain("secret body");
    expect(JSON.stringify(snapshot)).not.toContain("expanded category body");
    expect(parseContentSnapshot(JSON.parse(JSON.stringify(snapshot)))).toEqual(snapshot);
  });

  it("does not store the body when it is the only text field", () => {
    const api = { apiFields: [{ fieldId: "body", kind: "text" }] };
    const records = [{ id: "n1", body: "the whole article body" }];
    const snapshot = buildContentSnapshot({
      endpoints: [{ endpoint: "notes", api, records }],
    });
    expect(snapshot.contents).toEqual([{ endpoint: "notes", records: [{ id: "n1" }] }]);
    expect(JSON.stringify(snapshot)).not.toContain("the whole article body");
    const full = buildContentSnapshot({
      full: true,
      endpoints: [{ endpoint: "notes", api, records }],
    });
    expect(full.contents).toEqual([{ endpoint: "notes", records }]);
  });

  it("stores records as fetched with full", () => {
    const snapshot = buildSnapshot(true);
    expect(snapshot.scope.full).toBe(true);
    const posts = snapshot.contents.find((entry) => entry.endpoint === "posts");
    expect(posts?.records[0]).toEqual(POSTS[0]);
  });

  it("keeps zero records distinct from unknown", () => {
    const snapshot = buildContentSnapshot({
      endpoints: [
        { endpoint: "empty", api: CATEGORIES_API, records: [] },
        { endpoint: "broken", api: CATEGORIES_API, unknownReason: "contents: forbidden" },
      ],
    });
    expect(snapshot.scope.endpoints).toEqual([
      { endpoint: "empty", recordCount: 0 },
      { endpoint: "broken", recordCount: null },
    ]);
    expect(snapshot.contents).toEqual([{ endpoint: "empty", records: [] }]);
    expect(parseContentSnapshot(snapshot)).toEqual(snapshot);
  });

  it("reproduces the live analysis from the reduced records", () => {
    const snapshot = parseContentSnapshot(buildSnapshot());
    const model = buildSchemaDiagramModel(snapshot.apis);
    const index = buildReferenceIndex(
      snapshot.contents,
      model.relations,
      displayNameFieldsByEndpoint(model.endpoints),
    );
    const found = collectReferencesFromIndex(index, new Set(["A"]), "categories");
    expect(found.map((item) => [item.contentId, item.fieldPath, item.index])).toEqual([
      ["p1", "categories", 0],
      ["p2", "categories", 0],
    ]);
    // The reduced records keep the label field, so display names resolve
    // offline exactly as they do live.
    expect(found.map((item) => item.displayName)).toEqual(["First post", "Second post"]);
    const plan = planMergeFromIndex(index, "A", "B", new Set(), "categories");
    expect(plan.summary).toEqual({
      scannedContents: 3,
      referencingContents: 2,
      changedContents: 2,
      duplicatesRemoved: 1,
      remainingSourceContents: 0,
      targetContentsBefore: 2,
      targetContentsAfter: 3,
    });
  });

  it("keeps repeater indexes and custom field definitions when reducing", () => {
    const api = {
      apiFields: [
        { fieldId: "blocks", kind: "repeater", customFieldIds: ["productBlock", "eventBlock"] },
        { fieldId: "seo", kind: "custom", customFieldId: "seoBlock" },
      ],
      customFields: [
        {
          fieldId: "productBlock",
          fields: [
            { fieldId: "category", kind: "relation", referencedApiEndpoint: "categories" },
            { fieldId: "note", kind: "text" },
          ],
        },
        {
          fieldId: "eventBlock",
          fields: [{ fieldId: "category", kind: "relation", referencedApiEndpoint: "tags" }],
        },
        {
          fieldId: "seoBlock",
          fields: [
            { fieldId: "related", kind: "relationList", referencedApiEndpoint: "categories" },
          ],
        },
      ],
    };
    const record = {
      id: "p1",
      blocks: [
        { fieldId: "eventBlock", category: { id: "X", name: "tag X" } },
        { fieldId: "productBlock", category: { id: "A", name: "A" }, note: "drop me" },
        { fieldId: "productBlock", note: "no category here" },
      ],
      seo: { fieldId: "seoBlock", related: [{ id: "B" }, { id: "A" }] },
    };
    const snapshot = buildContentSnapshot({
      endpoints: [{ endpoint: "posts", api, records: [record] }],
    });
    expect(snapshot.contents[0].records[0]).toEqual({
      id: "p1",
      blocks: [
        { fieldId: "eventBlock", category: { id: "X" } },
        { fieldId: "productBlock", category: { id: "A" } },
        { fieldId: "productBlock" },
      ],
      seo: { fieldId: "seoBlock", related: [{ id: "B" }, { id: "A" }] },
    });

    const relations = buildSchemaDiagramModel(snapshot.apis).relations;
    const liveIndex = buildReferenceIndex([{ endpoint: "posts", records: [record] }], relations);
    const snapshotIndex = buildReferenceIndex(snapshot.contents, relations);
    expect(collectReferencesFromIndex(snapshotIndex, new Set(["A"]), "categories")).toEqual(
      collectReferencesFromIndex(liveIndex, new Set(["A"]), "categories"),
    );
    expect(
      collectReferencesFromIndex(snapshotIndex, new Set(["A"]), "categories").map(
        (item) => item.fieldPath,
      ),
    ).toEqual(["blocks[1].category", "seo.related"]);
    // The tag reference with the same field id is not a category reference.
    expect(collectReferencesFromIndex(snapshotIndex, new Set(["X"]), "categories")).toEqual([]);
    expect(
      collectReferencesFromIndex(snapshotIndex, new Set(["X"]), "tags").map(
        (item) => item.fieldPath,
      ),
    ).toEqual(["blocks[0].category"]);
  });

  it("rejects broken snapshots with a clear error", () => {
    const valid = buildSnapshot();
    const cases: [unknown, RegExp][] = [
      [null, /expected a JSON object/],
      [{ ...valid, version: undefined }, /missing "version"/],
      [{ ...valid, version: "content-snapshot/v2" }, /Unsupported content snapshot version/],
      [{ ...valid, pulledAt: "not a date" }, /"pulledAt"/],
      [{ ...valid, scope: { ...valid.scope, endpoints: [] } }, /"scope\.endpoints"/],
      [
        {
          ...valid,
          scope: {
            ...valid.scope,
            endpoints: valid.scope.endpoints.map((entry) =>
              entry.endpoint === "posts" ? { ...entry, recordCount: 99 } : entry,
            ),
          },
        },
        /recordCount is 99 but 3 records are stored/,
      ],
      [
        {
          ...valid,
          contents: [...valid.contents, { endpoint: "news", records: [{ id: "n1" }] }],
        },
        /"news" is unknown but carries contents/,
      ],
      [
        { ...valid, contents: valid.contents.filter((entry) => entry.endpoint !== "posts") },
        /counted as scanned but its schema or contents are missing/,
      ],
      [{ ...valid, apis: [...valid.apis, valid.apis[0]] }, /duplicate endpoint in "apis"/],
    ];
    for (const [data, pattern] of cases) {
      expect(() => parseContentSnapshot(data, "snap.json")).toThrow(pattern);
    }
    expect(() => parseContentSnapshot({ version: "content-snapshot/v2" }, "snap.json")).toThrow(
      /snap\.json.*re-create the snapshot/,
    );
  });
});
