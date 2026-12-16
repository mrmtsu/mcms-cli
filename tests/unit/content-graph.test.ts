import { describe, expect, it } from "vitest";
import { buildContentGraph } from "../../src/core/content-graph.js";
import {
  buildReferenceIndex,
  displayNameFieldsByEndpoint,
  type ScannedEndpoint,
} from "../../src/core/content-references.js";
import { buildSchemaDiagramModel } from "../../src/core/schema-diagram.js";

// p1 = [A, B], p2 = [A], p3 = [B]; news could not be read.
const MODEL = buildSchemaDiagramModel([
  {
    endpoint: "categories",
    api: { apiFields: [{ fieldId: "name", kind: "text" }] },
  },
  {
    endpoint: "posts",
    api: {
      apiFields: [
        { fieldId: "title", kind: "text" },
        { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
      ],
    },
  },
]);
const DISPLAY_NAME_FIELDS = displayNameFieldsByEndpoint(MODEL.endpoints);

const CATEGORIES: ScannedEndpoint = {
  endpoint: "categories",
  records: [
    { id: "A", name: "Category A" },
    { id: "B", name: "Category B" },
  ],
};
const POSTS: ScannedEndpoint = {
  endpoint: "posts",
  records: [
    { id: "p1", title: "First post", categories: [{ id: "A" }, { id: "B" }] },
    { id: "p2", categories: [{ id: "A" }] },
    { id: "p3", categories: [{ id: "B" }] },
  ],
};

describe("content graph", () => {
  it("lists nodes, edges and aggregates, keeping news unknown", () => {
    const index = buildReferenceIndex([CATEGORIES, POSTS], MODEL.relations, DISPLAY_NAME_FIELDS);
    const graph = buildContentGraph(index, {
      endpoints: ["categories", "posts", "news"],
      unknownEndpoints: [{ endpoint: "news", reason: "schema: mock schema error" }],
    });

    expect(graph.summary).toEqual({
      nodes: 5,
      edges: 4,
      referencedNodes: 2,
      unreferencedNodes: 3,
      missingTargets: 0,
      unscannedTargets: 0,
      unknownEndpoints: 1,
    });
    expect(graph.nodes).toEqual([
      {
        endpoint: "categories",
        contentId: "A",
        displayName: "Category A",
        outgoingEdges: 0,
        incomingEdges: 2,
        referencingContents: 2,
      },
      {
        endpoint: "categories",
        contentId: "B",
        displayName: "Category B",
        outgoingEdges: 0,
        incomingEdges: 2,
        referencingContents: 2,
      },
      {
        endpoint: "posts",
        contentId: "p1",
        displayName: "First post",
        outgoingEdges: 2,
        incomingEdges: 0,
        referencingContents: 0,
      },
      {
        endpoint: "posts",
        contentId: "p2",
        displayName: null,
        outgoingEdges: 1,
        incomingEdges: 0,
        referencingContents: 0,
      },
      {
        endpoint: "posts",
        contentId: "p3",
        displayName: null,
        outgoingEdges: 1,
        incomingEdges: 0,
        referencingContents: 0,
      },
    ]);
    expect(graph.edges).toEqual([
      {
        fromEndpoint: "posts",
        fromContentId: "p1",
        fromDisplayName: "First post",
        fieldPath: "categories",
        index: 0,
        multiple: true,
        toEndpoint: "categories",
        toContentId: "A",
        toDisplayName: "Category A",
        toDisplayNameStatus: "resolved",
      },
      {
        fromEndpoint: "posts",
        fromContentId: "p1",
        fromDisplayName: "First post",
        fieldPath: "categories",
        index: 1,
        multiple: true,
        toEndpoint: "categories",
        toContentId: "B",
        toDisplayName: "Category B",
        toDisplayNameStatus: "resolved",
      },
      {
        fromEndpoint: "posts",
        fromContentId: "p2",
        fromDisplayName: null,
        fieldPath: "categories",
        index: 0,
        multiple: true,
        toEndpoint: "categories",
        toContentId: "A",
        toDisplayName: "Category A",
        toDisplayNameStatus: "resolved",
      },
      {
        fromEndpoint: "posts",
        fromContentId: "p3",
        fromDisplayName: null,
        fieldPath: "categories",
        index: 0,
        multiple: true,
        toEndpoint: "categories",
        toContentId: "B",
        toDisplayName: "Category B",
        toDisplayNameStatus: "resolved",
      },
    ]);
    // News stays unknown with null counts, never zero.
    expect(graph.endpointSummary).toEqual([
      {
        endpoint: "categories",
        nodes: 2,
        outgoingEdges: 0,
        incomingEdges: 4,
        unreferencedNodes: 0,
      },
      {
        endpoint: "news",
        nodes: null,
        outgoingEdges: null,
        incomingEdges: null,
        unreferencedNodes: null,
      },
      { endpoint: "posts", nodes: 3, outgoingEdges: 4, incomingEdges: 0, unreferencedNodes: 3 },
    ]);
  });

  it("marks targets absent from a scanned endpoint as not-found", () => {
    const posts: ScannedEndpoint = {
      endpoint: "posts",
      records: [{ id: "p1", categories: [{ id: "A" }, { id: "C" }] }],
    };
    const index = buildReferenceIndex([CATEGORIES, posts], MODEL.relations, DISPLAY_NAME_FIELDS);
    const graph = buildContentGraph(index, {
      endpoints: ["categories", "posts"],
      unknownEndpoints: [],
    });
    expect(graph.summary.missingTargets).toBe(1);
    expect(graph.summary.unscannedTargets).toBe(0);
    expect(graph.edges.find((edge) => edge.toContentId === "C")).toMatchObject({
      toDisplayName: null,
      toDisplayNameStatus: "not-found",
    });
    // The missing target has no node.
    expect(graph.nodes.map((node) => node.contentId)).not.toContain("C");
  });

  it("keeps unscanned targets nodeless, naming them only from expanded values", () => {
    const posts: ScannedEndpoint = {
      endpoint: "posts",
      records: [
        {
          id: "p1",
          title: "First post",
          categories: [{ id: "A", name: "Category A" }, { id: "B" }],
        },
      ],
    };
    // Only posts was scanned; categories is outside the scope.
    const index = buildReferenceIndex([posts], MODEL.relations, DISPLAY_NAME_FIELDS);
    const graph = buildContentGraph(index, { endpoints: ["posts"], unknownEndpoints: [] });
    expect(graph.summary).toMatchObject({ nodes: 1, edges: 2, unscannedTargets: 2 });
    expect(
      graph.edges.map((edge) => [edge.toContentId, edge.toDisplayName, edge.toDisplayNameStatus]),
    ).toEqual([
      ["A", "Category A", "resolved"],
      ["B", null, "unknown"],
    ]);
  });

  it("counts reference places and referencing contents separately", () => {
    const posts: ScannedEndpoint = {
      endpoint: "posts",
      records: [{ id: "p1", categories: [{ id: "A" }, { id: "A" }] }],
    };
    const index = buildReferenceIndex([CATEGORIES, posts], MODEL.relations, DISPLAY_NAME_FIELDS);
    const graph = buildContentGraph(index, {
      endpoints: ["categories", "posts"],
      unknownEndpoints: [],
    });
    const a = graph.nodes.find((node) => node.contentId === "A");
    expect(a).toMatchObject({ incomingEdges: 2, referencingContents: 1 });
    expect(graph.edges.map((edge) => edge.index)).toEqual([0, 1]);
  });
});
