import { describe, expect, it } from "vitest";
import { buildContentSnapshot } from "../../src/core/content-snapshot.js";
import { diffContentSnapshots } from "../../src/core/content-snapshot-diff.js";

const CATEGORIES_API = { apiFields: [{ fieldId: "name", kind: "text" }] };
const POSTS_API = {
  apiFields: [
    { fieldId: "title", kind: "text" },
    { fieldId: "body", kind: "richEditor" },
    { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
  ],
};

function snapshot(params: {
  pulledAt: string;
  full?: boolean;
  serviceDomain?: string | null;
  categories?: { id: string; name: string }[];
  posts?: Record<string, unknown>[];
  postsApi?: unknown;
  news?: "unknown" | "scanned" | "absent";
}) {
  const endpoints = [
    {
      endpoint: "categories",
      api: CATEGORIES_API,
      records: params.categories ?? [
        { id: "A", name: "Category A" },
        { id: "B", name: "Category B" },
      ],
    },
    {
      endpoint: "posts",
      api: params.postsApi ?? POSTS_API,
      records: params.posts ?? [
        { id: "p1", title: "First post", body: "one", categories: [{ id: "A" }, { id: "B" }] },
        { id: "p2", title: "Second post", body: "two", categories: [{ id: "A" }] },
        { id: "p3", title: "Third post", body: "three", categories: [{ id: "B" }] },
      ],
    },
  ];
  if (params.news === "unknown") {
    endpoints.push({ endpoint: "news", unknownReason: "schema: 403" } as never);
  } else if (params.news === "scanned") {
    endpoints.push({
      endpoint: "news",
      api: { apiFields: [{ fieldId: "title", kind: "text" }] },
      records: [{ id: "n1", title: "News" }],
    } as never);
  }
  return buildContentSnapshot({
    serviceDomain: params.serviceDomain === undefined ? "mock" : params.serviceDomain,
    pulledAt: params.pulledAt,
    full: params.full ?? false,
    endpoints,
  });
}

const BEFORE = "2026-12-15T00:00:00.000Z";
const AFTER = "2026-12-16T00:00:00.000Z";

describe("content snapshot diff", () => {
  it("reports no diff for identical snapshots and warns bodies are not compared", () => {
    const diff = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE, news: "unknown" }),
      snapshot({ pulledAt: AFTER, news: "unknown" }),
    );
    expect(diff.hasDiff).toBe(false);
    expect(diff.comparedEndpoints).toEqual(["categories", "posts"]);
    expect(diff.notComparedEndpoints).toEqual([
      { endpoint: "news", before: "unknown (schema: 403)", after: "unknown (schema: 403)" },
    ]);
    expect(diff.summary).toMatchObject({
      contentsBefore: 5,
      contentsAfter: 5,
      addedContents: 0,
      removedContents: 0,
      referencesBefore: 4,
      referencesAfter: 4,
    });
    expect(diff.warnings.join(" ")).toContain("body and other field edits are not detected");
  });

  it("reports added and removed contents, renames and reference changes", () => {
    const diff = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE }),
      snapshot({
        pulledAt: AFTER,
        categories: [
          { id: "A", name: "Category A renamed" },
          { id: "C", name: "Category C" },
        ],
        posts: [
          { id: "p1", title: "First post", categories: [{ id: "B" }, { id: "A" }] },
          { id: "p2", title: "Second post", categories: [{ id: "A" }, { id: "C" }] },
          { id: "p4", title: "Fourth post", categories: [{ id: "C" }] },
        ],
      }),
    );
    expect(diff.hasDiff).toBe(true);
    expect(diff.addedContents).toEqual([
      { endpoint: "categories", contentId: "C", displayName: "Category C" },
      { endpoint: "posts", contentId: "p4", displayName: "Fourth post" },
    ]);
    expect(diff.removedContents).toEqual([
      { endpoint: "categories", contentId: "B", displayName: "Category B" },
      { endpoint: "posts", contentId: "p3", displayName: "Third post" },
    ]);
    expect(diff.renamedContents).toEqual([
      {
        endpoint: "categories",
        contentId: "A",
        beforeDisplayName: "Category A",
        afterDisplayName: "Category A renamed",
      },
    ]);
    // p1 only reordered its categories: not a reference change.
    expect(
      diff.addedReferences.map((item) => `${item.fromContentId}->${item.toContentId}`),
    ).toEqual(["p2->C", "p4->C"]);
    expect(
      diff.removedReferences.map((item) => `${item.fromContentId}->${item.toContentId}`),
    ).toEqual(["p3->B"]);
    expect(diff.addedReferences[0]).toMatchObject({
      fromDisplayName: "Second post",
      fieldPath: "categories",
      index: 1,
      toDisplayName: "Category C",
      toDisplayNameStatus: "resolved",
    });
    expect(diff.summary).toMatchObject({
      addedContents: 2,
      removedContents: 2,
      renamedContents: 1,
    });
  });

  const BLOCKS_API = {
    apiFields: [
      { fieldId: "title", kind: "text" },
      { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
      { fieldId: "blocks", kind: "repeater", customFieldIds: ["block"] },
    ],
    customFields: [
      {
        fieldId: "block",
        fields: [{ fieldId: "link", kind: "relation", referencedApiEndpoint: "categories" }],
      },
    ],
  };
  const blocksPost = (links: string[], categories: string[] = ["A", "B"]) => [
    {
      id: "p1",
      title: "First post",
      categories: categories.map((id) => ({ id })),
      blocks: links.map((id) => ({ fieldId: "block", link: { id } })),
    },
  ];

  it("reports repeater reordering as moved references, not added and removed", () => {
    const diff = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE, postsApi: BLOCKS_API, posts: blocksPost(["A", "B"]) }),
      // Repeater items swapped, and the relationList reordered too.
      snapshot({
        pulledAt: AFTER,
        postsApi: BLOCKS_API,
        posts: blocksPost(["B", "A"], ["B", "A"]),
      }),
    );
    expect(diff.addedReferences).toEqual([]);
    expect(diff.removedReferences).toEqual([]);
    expect(
      diff.movedReferences.map((item) => [
        item.toContentId,
        item.fieldPath,
        item.beforeFieldPath,
        item.afterFieldPath,
      ]),
    ).toEqual([
      ["A", "blocks[].link", "blocks[0].link", "blocks[1].link"],
      ["B", "blocks[].link", "blocks[1].link", "blocks[0].link"],
    ]);
    expect(diff.movedReferences[0]).toMatchObject({
      fromDisplayName: "First post",
      toDisplayName: "Category A",
      toDisplayNameStatus: "resolved",
    });
    // The order change is still a difference.
    expect(diff.hasDiff).toBe(true);
    expect(diff.summary).toMatchObject({
      addedReferences: 0,
      removedReferences: 0,
      movedReferences: 2,
    });
    expect(diff.endpointSummary.find((entry) => entry.endpoint === "posts")).toMatchObject({
      movedReferences: 2,
    });
  });

  it("keeps relationList reordering a non-change, as before", () => {
    const diff = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE, postsApi: BLOCKS_API, posts: blocksPost(["A"], ["A", "B"]) }),
      snapshot({ pulledAt: AFTER, postsApi: BLOCKS_API, posts: blocksPost(["A"], ["B", "A"]) }),
    );
    expect(diff.hasDiff).toBe(false);
    expect(diff.movedReferences).toEqual([]);
    expect(diff.addedReferences).toEqual([]);
    expect(diff.removedReferences).toEqual([]);
  });

  it("separates moved references from real additions and removals", () => {
    const categories = [
      { id: "A", name: "Category A" },
      { id: "B", name: "Category B" },
      { id: "C", name: "Category C" },
    ];
    const diff = diffContentSnapshots(
      snapshot({
        pulledAt: BEFORE,
        categories,
        postsApi: BLOCKS_API,
        posts: blocksPost(["A", "B"], []),
      }),
      snapshot({
        pulledAt: AFTER,
        categories,
        postsApi: BLOCKS_API,
        posts: blocksPost(["B", "C"], []),
      }),
    );
    expect(diff.movedReferences.map((item) => item.toContentId)).toEqual(["B"]);
    expect(diff.removedReferences.map((item) => item.toContentId)).toEqual(["A"]);
    expect(diff.addedReferences.map((item) => item.toContentId)).toEqual(["C"]);
  });

  it("does not call a target swap between repeater definitions a move", () => {
    const api = {
      apiFields: [
        { fieldId: "title", kind: "text" },
        { fieldId: "blocks", kind: "repeater", customFieldIds: ["product", "event"] },
      ],
      customFields: [
        {
          fieldId: "product",
          fields: [{ fieldId: "category", kind: "relation", referencedApiEndpoint: "categories" }],
        },
        {
          fieldId: "event",
          fields: [{ fieldId: "category", kind: "relation", referencedApiEndpoint: "categories" }],
        },
      ],
    };
    const post = (product: string, event: string) => [
      {
        id: "p1",
        title: "First post",
        blocks: [
          { fieldId: "product", category: { id: product } },
          { fieldId: "event", category: { id: event } },
        ],
      },
    ];
    const diff = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE, postsApi: api, posts: post("A", "B") }),
      snapshot({ pulledAt: AFTER, postsApi: api, posts: post("B", "A") }),
    );
    expect(diff.movedReferences).toEqual([]);
    expect(diff.addedReferences).toHaveLength(2);
    expect(diff.removedReferences).toHaveLength(2);
  });

  it("does not report contents of an endpoint outside one scope as removed", () => {
    const diff = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE, news: "scanned" }),
      snapshot({ pulledAt: AFTER, news: "absent" }),
    );
    expect(diff.removedContents).toEqual([]);
    expect(diff.notComparedEndpoints).toEqual([
      { endpoint: "news", before: "scanned", after: "not in scope" },
    ]);
    expect(diff.warnings.join(" ")).toContain("neither added nor removed");
  });

  it("does not report contents of an unreadable endpoint as added", () => {
    const diff = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE, news: "unknown" }),
      snapshot({ pulledAt: AFTER, news: "scanned" }),
    );
    expect(diff.addedContents).toEqual([]);
    expect(diff.notComparedEndpoints).toEqual([
      { endpoint: "news", before: "unknown (schema: 403)", after: "scanned" },
    ]);
  });

  it("rejects snapshots from different services", () => {
    expect(() =>
      diffContentSnapshots(
        snapshot({ pulledAt: BEFORE, serviceDomain: "one" }),
        snapshot({ pulledAt: AFTER, serviceDomain: "two" }),
      ),
    ).toThrow(/different services/);
  });

  it("reports relation field changes where both schemas were read", () => {
    const diff = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE }),
      snapshot({
        pulledAt: AFTER,
        postsApi: {
          apiFields: [
            { fieldId: "title", kind: "text" },
            { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
            { fieldId: "related", kind: "relationList", referencedApiEndpoint: "posts" },
          ],
        },
      }),
    );
    expect(diff.schemaChanges.addedRelationFields).toEqual([
      {
        endpoint: "posts",
        fieldPath: "related",
        toEndpoint: "posts",
        multiple: true,
        required: false,
      },
    ]);
    expect(diff.schemaChanges.removedRelationFields).toEqual([]);
    expect(diff.hasDiff).toBe(true);
  });

  it("reports changed field names only when both snapshots are full", () => {
    const changedPosts = [
      { id: "p1", title: "First post", body: "edited", categories: [{ id: "A" }, { id: "B" }] },
      { id: "p2", title: "Second post", body: "two", categories: [{ id: "A" }] },
      { id: "p3", title: "Third post", body: "three", categories: [{ id: "B" }] },
    ];
    const full = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE, full: true }),
      snapshot({ pulledAt: AFTER, full: true, posts: changedPosts }),
    );
    expect(full.changedContents).toEqual([
      { endpoint: "posts", contentId: "p1", displayName: "First post", changedFields: ["body"] },
    ]);
    expect(JSON.stringify(full)).not.toContain("edited");

    const reduced = diffContentSnapshots(
      snapshot({ pulledAt: BEFORE }),
      snapshot({ pulledAt: AFTER, posts: changedPosts }),
    );
    expect(reduced.changedContents).toEqual([]);
    expect(reduced.hasDiff).toBe(false);
  });
});
