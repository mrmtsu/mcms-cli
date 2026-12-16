import type { DisplayNameStatus, ReferenceIndex } from "./content-references.js";

/**
 * The real-data reference graph of a service: every scanned content as a
 * node, every concrete reference place as an edge. Schema relations say
 * where references can exist; this graph is the references that actually
 * exist, built from the same reference index as the reverse lookup and
 * the merge simulation, so live and snapshot runs agree.
 *
 * Counts cover the scanned endpoints only. An endpoint that could not be
 * read stays in the endpoint summary with null counts — unknown, not
 * zero — and `complete` in the command output says whether anything in
 * scope stayed unknown. A node counted as unreferenced is unreferenced
 * by the scanned contents; an unreadable endpoint might still reference
 * it.
 */

export type ContentGraphNode = {
  endpoint: string;
  contentId: string;
  /** Display name; null when checked and none is usable. */
  displayName: string | null;
  /** Reference places from this content to others. */
  outgoingEdges: number;
  /** Reference places from scanned contents to this content. */
  incomingEdges: number;
  /** Distinct scanned contents referencing this content. */
  referencingContents: number;
};

export type ContentGraphEdge = {
  fromEndpoint: string;
  fromContentId: string;
  fromDisplayName: string | null;
  /** Concrete field path, with repeater indexes filled in. */
  fieldPath: string;
  /** Position inside a relationList value; null for a single relation. */
  index: number | null;
  /** Whether the field holds several references. */
  multiple: boolean;
  toEndpoint: string;
  toContentId: string;
  /**
   * Display name of the referenced content. Resolved from the node when
   * the target was scanned, otherwise from the expanded relation value
   * when it carried one. Null with displayNameStatus saying why: "none"
   * (checked, no usable label), "not-found" (the target endpoint was
   * scanned and the id is not among its published contents), or
   * "unknown" (the target endpoint was not scanned).
   */
  toDisplayName: string | null;
  toDisplayNameStatus: DisplayNameStatus;
};

export type ContentGraphEndpointSummary = {
  endpoint: string;
  /** Null when the endpoint could not be read: unknown, not zero. */
  nodes: number | null;
  outgoingEdges: number | null;
  incomingEdges: number | null;
  unreferencedNodes: number | null;
};

export type ContentGraph = {
  nodes: ContentGraphNode[];
  edges: ContentGraphEdge[];
  endpointSummary: ContentGraphEndpointSummary[];
  summary: {
    nodes: number;
    edges: number;
    /** Nodes referenced by at least one scanned content. */
    referencedNodes: number;
    /** Nodes no scanned content references. */
    unreferencedNodes: number;
    /**
     * Distinct referenced contents whose endpoint was scanned but whose
     * id is not among its published contents (broken, draft-only, or
     * unpublished references).
     */
    missingTargets: number;
    /**
     * Distinct referenced contents whose endpoint was not scanned
     * (unreadable, or outside the investigated scope), so they have no
     * node in this graph.
     */
    unscannedTargets: number;
    unknownEndpoints: number;
  };
};

function compareText(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function nodeKey(endpoint: string, contentId: string): string {
  return `${endpoint}\n${contentId}`;
}

/**
 * Build the graph from a reference index over the scanned endpoints.
 * scopeEndpoints lists every endpoint in the investigated scope,
 * including unreadable ones, which are named in unknownEndpoints and
 * keep null counts in the endpoint summary.
 */
export function buildContentGraph(
  index: ReferenceIndex,
  scope: {
    endpoints: string[];
    unknownEndpoints: { endpoint: string; reason: string }[];
  },
): ContentGraph {
  const scannedEndpoints = new Set(index.endpoints.map((entry) => entry.endpoint));
  const nodeByKey = new Map<string, ContentGraphNode>();
  for (const content of index.contents) {
    nodeByKey.set(nodeKey(content.endpoint, content.contentId), {
      endpoint: content.endpoint,
      contentId: content.contentId,
      displayName: content.displayName,
      outgoingEdges: 0,
      incomingEdges: 0,
      referencingContents: 0,
    });
  }
  const referencingByKey = new Map<string, Set<string>>();

  const edges: ContentGraphEdge[] = [];
  const missingTargets = new Set<string>();
  const unscannedTargets = new Set<string>();
  for (const content of index.contents) {
    const fromNode = nodeByKey.get(nodeKey(content.endpoint, content.contentId));
    for (const field of content.fields) {
      field.ids.forEach((targetId, position) => {
        const key = nodeKey(field.to, targetId);
        const targetNode = nodeByKey.get(key);
        let toDisplayName: string | null;
        let toDisplayNameStatus: DisplayNameStatus;
        if (targetNode !== undefined) {
          toDisplayName = targetNode.displayName;
          toDisplayNameStatus = toDisplayName === null ? "none" : "resolved";
        } else if (field.targetDisplayNames[position] !== undefined) {
          toDisplayName = field.targetDisplayNames[position] ?? null;
          toDisplayNameStatus = toDisplayName === null ? "none" : "resolved";
          if (!scannedEndpoints.has(field.to)) unscannedTargets.add(key);
          else missingTargets.add(key);
        } else if (scannedEndpoints.has(field.to)) {
          toDisplayName = null;
          toDisplayNameStatus = "not-found";
          missingTargets.add(key);
        } else {
          toDisplayName = null;
          toDisplayNameStatus = "unknown";
          unscannedTargets.add(key);
        }
        edges.push({
          fromEndpoint: content.endpoint,
          fromContentId: content.contentId,
          fromDisplayName: content.displayName,
          fieldPath: field.fieldPath,
          index: field.multiple ? position : null,
          multiple: field.multiple,
          toEndpoint: field.to,
          toContentId: targetId,
          toDisplayName,
          toDisplayNameStatus,
        });
        if (fromNode !== undefined) fromNode.outgoingEdges += 1;
        if (targetNode !== undefined) {
          targetNode.incomingEdges += 1;
          const referencing = referencingByKey.get(key) ?? new Set<string>();
          referencing.add(nodeKey(content.endpoint, content.contentId));
          referencingByKey.set(key, referencing);
        }
      });
    }
  }
  for (const [key, referencing] of referencingByKey) {
    const node = nodeByKey.get(key);
    if (node !== undefined) node.referencingContents = referencing.size;
  }

  // Deterministic order, independent of fetch order, so a live graph and
  // the same graph from a snapshot are identical.
  const nodes = [...nodeByKey.values()].sort(
    (a, b) => compareText(a.endpoint, b.endpoint) || compareText(a.contentId, b.contentId),
  );
  edges.sort(
    (a, b) =>
      compareText(a.fromEndpoint, b.fromEndpoint) ||
      compareText(a.fromContentId, b.fromContentId) ||
      compareText(a.fieldPath, b.fieldPath) ||
      (a.index ?? -1) - (b.index ?? -1) ||
      compareText(a.toEndpoint, b.toEndpoint) ||
      compareText(a.toContentId, b.toContentId),
  );

  const unknownNames = new Set(scope.unknownEndpoints.map((entry) => entry.endpoint));
  const endpointSummary = [...scope.endpoints]
    .sort(compareText)
    .map((endpoint): ContentGraphEndpointSummary => {
      if (unknownNames.has(endpoint) || !scannedEndpoints.has(endpoint)) {
        return {
          endpoint,
          nodes: null,
          outgoingEdges: null,
          incomingEdges: null,
          unreferencedNodes: null,
        };
      }
      const endpointNodes = nodes.filter((node) => node.endpoint === endpoint);
      return {
        endpoint,
        nodes: endpointNodes.length,
        outgoingEdges: edges.filter((edge) => edge.fromEndpoint === endpoint).length,
        incomingEdges: edges.filter((edge) => edge.toEndpoint === endpoint).length,
        unreferencedNodes: endpointNodes.filter((node) => node.incomingEdges === 0).length,
      };
    });

  const referencedNodes = nodes.filter((node) => node.incomingEdges > 0).length;
  return {
    nodes,
    edges,
    endpointSummary,
    summary: {
      nodes: nodes.length,
      edges: edges.length,
      referencedNodes,
      unreferencedNodes: nodes.length - referencedNodes,
      missingTargets: missingTargets.size,
      unscannedTargets: unscannedTargets.size,
      unknownEndpoints: scope.unknownEndpoints.length,
    },
  };
}
