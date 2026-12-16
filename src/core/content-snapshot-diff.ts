import { CliError } from "./errors.js";
import { EXIT_CODE } from "./exit-codes.js";
import {
  buildReferenceIndex,
  contentRecordId,
  displayNameFieldsByEndpoint,
  displayNameFromRecord,
  type DisplayNameStatus,
} from "./content-references.js";
import type { ContentSnapshot } from "./content-snapshot.js";
import { buildSchemaDiagramModel, type DiagramRelation } from "./schema-diagram.js";

/**
 * Comparing two saved snapshots: what changed between two captures.
 *
 * Only endpoints that were scanned in both snapshots are compared.
 * An endpoint outside one snapshot's scope, or unreadable in one of
 * them, is reported as not compared with the reason on each side —
 * never as contents deleted or added, because "not checked" must not
 * be read as "gone". The same rule covers schema relations: they are
 * compared only for endpoints whose schema was read in both.
 *
 * A default (reduced) snapshot stores ids, labels and reference
 * values, so this diff sees contents appearing and disappearing,
 * display name changes and reference changes, but not body or other
 * field edits. When both snapshots are --full, changed top-level
 * field names are reported per content as well; values themselves
 * are not copied into the output.
 */

export type SnapshotDiffContent = {
  endpoint: string;
  contentId: string;
  displayName: string | null;
};

export type SnapshotDiffReference = {
  fromEndpoint: string;
  fromContentId: string;
  fromDisplayName: string | null;
  fieldPath: string;
  index: number | null;
  multiple: boolean;
  toEndpoint: string;
  toContentId: string;
  toDisplayName: string | null;
  toDisplayNameStatus: DisplayNameStatus;
};

/**
 * A reference that stayed in the same field of the same content but
 * changed position, because repeater items were reordered (or an item
 * was inserted or removed before it). The target set is unchanged, so
 * it is neither added nor removed; the order change itself is still a
 * difference, so it counts toward hasDiff like the added/removed pair
 * it replaces.
 */
export type SnapshotDiffMovedReference = {
  fromEndpoint: string;
  fromContentId: string;
  fromDisplayName: string | null;
  /** Field path with repeater indexes removed, e.g. "blocks[].link". */
  fieldPath: string;
  beforeFieldPath: string;
  afterFieldPath: string;
  beforeIndex: number | null;
  afterIndex: number | null;
  multiple: boolean;
  toEndpoint: string;
  toContentId: string;
  toDisplayName: string | null;
  toDisplayNameStatus: DisplayNameStatus;
};

export type SnapshotDiff = {
  hasDiff: boolean;
  /** Endpoints scanned in both snapshots; only these were compared. */
  comparedEndpoints: string[];
  /** Endpoints that could not be compared, with the state on each side. */
  notComparedEndpoints: {
    endpoint: string;
    before: string;
    after: string;
  }[];
  summary: {
    comparedEndpoints: number;
    notComparedEndpoints: number;
    contentsBefore: number;
    contentsAfter: number;
    addedContents: number;
    removedContents: number;
    renamedContents: number;
    changedContents: number;
    referencesBefore: number;
    referencesAfter: number;
    addedReferences: number;
    removedReferences: number;
    movedReferences: number;
    addedRelationFields: number;
    removedRelationFields: number;
  };
  endpointSummary: {
    endpoint: string;
    contentsBefore: number;
    contentsAfter: number;
    addedContents: number;
    removedContents: number;
    renamedContents: number;
    changedContents: number;
    addedReferences: number;
    removedReferences: number;
    movedReferences: number;
  }[];
  addedContents: SnapshotDiffContent[];
  removedContents: SnapshotDiffContent[];
  renamedContents: {
    endpoint: string;
    contentId: string;
    beforeDisplayName: string | null;
    afterDisplayName: string | null;
  }[];
  /** Field-level changes; only filled when both snapshots are --full. */
  changedContents: {
    endpoint: string;
    contentId: string;
    displayName: string | null;
    changedFields: string[];
  }[];
  addedReferences: SnapshotDiffReference[];
  removedReferences: SnapshotDiffReference[];
  movedReferences: SnapshotDiffMovedReference[];
  schemaChanges: {
    addedRelationFields: RelationFieldChange[];
    removedRelationFields: RelationFieldChange[];
  };
  warnings: string[];
};

type RelationFieldChange = {
  endpoint: string;
  fieldPath: string;
  toEndpoint: string;
  multiple: boolean;
  required: boolean;
};

function compareText(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

type Side = {
  snapshot: ContentSnapshot;
  scanned: Set<string>;
  scope: Set<string>;
  unknown: Map<string, string>;
  contents: Map<string, Map<string, Record<string, unknown>>>;
  displayNameFields: Map<string, string | null>;
  relations: DiagramRelation[];
  schemaEndpoints: Set<string>;
};

function prepare(snapshot: ContentSnapshot): Side {
  const model = buildSchemaDiagramModel(snapshot.apis);
  return {
    snapshot,
    scanned: new Set(snapshot.contents.map((entry) => entry.endpoint)),
    scope: new Set(snapshot.scope.endpoints.map((entry) => entry.endpoint)),
    unknown: new Map(
      snapshot.scope.unknownEndpoints.map((entry) => [entry.endpoint, entry.reason]),
    ),
    contents: new Map(
      snapshot.contents.map((entry) => [
        entry.endpoint,
        new Map(entry.records.map((record) => [contentRecordId(record, entry.endpoint), record])),
      ]),
    ),
    displayNameFields: displayNameFieldsByEndpoint(model.endpoints),
    relations: model.relations,
    schemaEndpoints: new Set(snapshot.apis.map((entry) => entry.endpoint)),
  };
}

function sideState(side: Side, endpoint: string): string {
  if (side.scanned.has(endpoint)) return "scanned";
  const reason = side.unknown.get(endpoint);
  if (reason !== undefined) return `unknown (${reason})`;
  if (!side.scope.has(endpoint)) return "not in scope";
  return "unknown";
}

function displayName(side: Side, endpoint: string, contentId: string): string | null {
  const record = side.contents.get(endpoint)?.get(contentId);
  if (record === undefined) return null;
  return displayNameFromRecord(record, side.displayNameFields.get(endpoint) ?? null);
}

type IndexedReference = SnapshotDiffReference & {
  definitionPath: (string | null)[];
};

function referencesOf(side: Side, compared: Set<string>): IndexedReference[] {
  const scanned = [...compared].sort(compareText).map((endpoint) => ({
    endpoint,
    records: [...(side.contents.get(endpoint)?.values() ?? [])],
  }));
  const index = buildReferenceIndex(scanned, side.relations, side.displayNameFields);
  const references: IndexedReference[] = [];
  for (const content of index.contents) {
    for (const field of content.fields) {
      field.ids.forEach((targetId, position) => {
        const targetRecord = side.contents.get(field.to)?.get(targetId);
        let toDisplayName: string | null;
        let toDisplayNameStatus: DisplayNameStatus;
        if (targetRecord !== undefined) {
          toDisplayName = displayName(side, field.to, targetId);
          toDisplayNameStatus = toDisplayName === null ? "none" : "resolved";
        } else if (field.targetDisplayNames[position] !== undefined) {
          toDisplayName = field.targetDisplayNames[position] ?? null;
          toDisplayNameStatus = toDisplayName === null ? "none" : "resolved";
        } else if (side.scanned.has(field.to)) {
          toDisplayName = null;
          toDisplayNameStatus = "not-found";
        } else {
          toDisplayName = null;
          toDisplayNameStatus = "unknown";
        }
        references.push({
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
          definitionPath: field.definitionPath,
        });
      });
    }
  }
  return references;
}

/**
 * Identity of one reference place for diffing. The list position is
 * deliberately excluded: inserting one item shifts the positions of
 * the rest, and that shift alone is not a reference change. Duplicate
 * references to the same target from the same field are counted as a
 * multiset, so adding a second identical reference still shows up.
 */
function referenceKey(reference: IndexedReference): string {
  return [
    reference.fromEndpoint,
    reference.fromContentId,
    reference.fieldPath,
    reference.toEndpoint,
    reference.toContentId,
  ].join("\n");
}

/** Field path with concrete repeater indexes removed: blocks[0].link -> blocks[].link. */
function normalizedFieldPath(fieldPath: string): string {
  return fieldPath.replace(/\[\d+\]/g, "[]");
}

/**
 * Identity of a reference ignoring where inside a repeater it sits.
 * The definition path is part of it: two custom field definitions in
 * one repeater can share a field id while pointing at different
 * endpoints, and a reference that switches definition is not a move.
 */
function movedKey(reference: IndexedReference): string {
  return [
    reference.fromEndpoint,
    reference.fromContentId,
    normalizedFieldPath(reference.fieldPath),
    JSON.stringify(reference.definitionPath),
    reference.toEndpoint,
    reference.toContentId,
  ].join("\n");
}

function publicReference(reference: IndexedReference): SnapshotDiffReference {
  const { definitionPath: _definitionPath, ...rest } = reference;
  return rest;
}

function diffReferences(
  before: IndexedReference[],
  after: IndexedReference[],
): {
  added: SnapshotDiffReference[];
  removed: SnapshotDiffReference[];
  moved: SnapshotDiffMovedReference[];
} {
  const count = (list: IndexedReference[]) => {
    const map = new Map<string, IndexedReference[]>();
    for (const item of list) {
      const key = referenceKey(item);
      map.set(key, [...(map.get(key) ?? []), item]);
    }
    return map;
  };
  const beforeByKey = count(before);
  const afterByKey = count(after);
  const addedCandidates: IndexedReference[] = [];
  const removedCandidates: IndexedReference[] = [];
  for (const [key, items] of afterByKey) {
    const surplus = items.length - (beforeByKey.get(key)?.length ?? 0);
    if (surplus > 0) addedCandidates.push(...items.slice(items.length - surplus));
  }
  for (const [key, items] of beforeByKey) {
    const surplus = items.length - (afterByKey.get(key)?.length ?? 0);
    if (surplus > 0) removedCandidates.push(...items.slice(items.length - surplus));
  }

  // A removed and an added reference with the same moved identity are
  // one reference that changed position inside a repeater, not a
  // removal plus an addition. Pair them deterministically; whatever
  // cannot be paired stays added or removed.
  const byMovedKey = (list: IndexedReference[]) => {
    const map = new Map<string, IndexedReference[]>();
    for (const item of list) {
      const key = movedKey(item);
      map.set(key, [...(map.get(key) ?? []), item]);
    }
    for (const items of map.values()) {
      items.sort(
        (a, b) => compareText(a.fieldPath, b.fieldPath) || (a.index ?? -1) - (b.index ?? -1),
      );
    }
    return map;
  };
  const removedByMovedKey = byMovedKey(removedCandidates);
  const addedByMovedKey = byMovedKey(addedCandidates);
  const moved: SnapshotDiffMovedReference[] = [];
  const pairedRemoved = new Set<IndexedReference>();
  const pairedAdded = new Set<IndexedReference>();
  for (const [key, removedItems] of removedByMovedKey) {
    const addedItems = addedByMovedKey.get(key) ?? [];
    const pairs = Math.min(removedItems.length, addedItems.length);
    for (let i = 0; i < pairs; i += 1) {
      const from = removedItems[i] as IndexedReference;
      const to = addedItems[i] as IndexedReference;
      pairedRemoved.add(from);
      pairedAdded.add(to);
      moved.push({
        fromEndpoint: to.fromEndpoint,
        fromContentId: to.fromContentId,
        fromDisplayName: to.fromDisplayName,
        fieldPath: normalizedFieldPath(to.fieldPath),
        beforeFieldPath: from.fieldPath,
        afterFieldPath: to.fieldPath,
        beforeIndex: from.index,
        afterIndex: to.index,
        multiple: to.multiple,
        toEndpoint: to.toEndpoint,
        toContentId: to.toContentId,
        toDisplayName: to.toDisplayName,
        toDisplayNameStatus: to.toDisplayNameStatus,
      });
    }
  }

  const sort = (list: SnapshotDiffReference[]) =>
    list.sort(
      (a, b) =>
        compareText(a.fromEndpoint, b.fromEndpoint) ||
        compareText(a.fromContentId, b.fromContentId) ||
        compareText(a.fieldPath, b.fieldPath) ||
        (a.index ?? -1) - (b.index ?? -1) ||
        compareText(a.toEndpoint, b.toEndpoint) ||
        compareText(a.toContentId, b.toContentId),
    );
  moved.sort(
    (a, b) =>
      compareText(a.fromEndpoint, b.fromEndpoint) ||
      compareText(a.fromContentId, b.fromContentId) ||
      compareText(a.fieldPath, b.fieldPath) ||
      compareText(a.beforeFieldPath, b.beforeFieldPath) ||
      compareText(a.afterFieldPath, b.afterFieldPath) ||
      compareText(a.toEndpoint, b.toEndpoint) ||
      compareText(a.toContentId, b.toContentId),
  );
  return {
    added: sort(addedCandidates.filter((item) => !pairedAdded.has(item)).map(publicReference)),
    removed: sort(
      removedCandidates.filter((item) => !pairedRemoved.has(item)).map(publicReference),
    ),
    moved,
  };
}

function relationKey(relation: DiagramRelation): string {
  return [relation.from, relation.fieldPath, relation.to].join("\n");
}

function relationChange(relation: DiagramRelation): RelationFieldChange {
  return {
    endpoint: relation.from,
    fieldPath: relation.fieldPath,
    toEndpoint: relation.to,
    multiple: relation.multiple,
    required: relation.required,
  };
}

function stableStringify(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(stableStringify).join(",")}]`;
  if (typeof value === "object" && value !== null) {
    const entries = Object.entries(value as Record<string, unknown>)
      .filter(([, item]) => item !== undefined)
      .sort(([a], [b]) => compareText(a, b));
    return `{${entries.map(([key, item]) => `${JSON.stringify(key)}:${stableStringify(item)}`).join(",")}}`;
  }
  return JSON.stringify(value) ?? "undefined";
}

export function diffContentSnapshots(
  beforeSnapshot: ContentSnapshot,
  afterSnapshot: ContentSnapshot,
): SnapshotDiff {
  if (
    beforeSnapshot.serviceDomain !== null &&
    afterSnapshot.serviceDomain !== null &&
    beforeSnapshot.serviceDomain !== afterSnapshot.serviceDomain
  ) {
    throw new CliError({
      code: "INVALID_INPUT",
      message:
        `Snapshots are from different services: "${beforeSnapshot.serviceDomain}" and ` +
        `"${afterSnapshot.serviceDomain}". Contents cannot be matched across services.`,
      exitCode: EXIT_CODE.INVALID_INPUT,
    });
  }

  const before = prepare(beforeSnapshot);
  const after = prepare(afterSnapshot);
  const warnings: string[] = [];
  if (beforeSnapshot.serviceDomain === null || afterSnapshot.serviceDomain === null) {
    warnings.push(
      "One snapshot has no service domain recorded, so both being the same service " +
        "could not be verified.",
    );
  }
  if (beforeSnapshot.scope.publishedOnly !== afterSnapshot.scope.publishedOnly) {
    warnings.push(
      "The snapshots differ in publishedOnly scope; contents may appear or disappear " +
        "because of the scope, not because they changed.",
    );
  }
  const bothFull = beforeSnapshot.scope.full && afterSnapshot.scope.full;
  if (!bothFull) {
    warnings.push(
      beforeSnapshot.scope.full !== afterSnapshot.scope.full
        ? "Only one snapshot is --full, so field value changes are not compared; " +
            "contents, display names and references still are."
        : "Neither snapshot is --full, so body and other field edits are not detected; " +
            "contents appearing or disappearing, display name changes and reference " +
            "changes still are. Capture with --full to compare field values.",
    );
  }
  if (Date.parse(afterSnapshot.pulledAt) < Date.parse(beforeSnapshot.pulledAt)) {
    warnings.push(
      "The second snapshot was pulled earlier than the first; added and removed " +
        "are reported in the order given.",
    );
  }

  const allEndpoints = [...new Set([...before.scope, ...after.scope])].sort(compareText);
  const comparedEndpoints = allEndpoints.filter(
    (endpoint) => before.scanned.has(endpoint) && after.scanned.has(endpoint),
  );
  const compared = new Set(comparedEndpoints);
  const notComparedEndpoints = allEndpoints
    .filter((endpoint) => !compared.has(endpoint))
    .map((endpoint) => ({
      endpoint,
      before: sideState(before, endpoint),
      after: sideState(after, endpoint),
    }));
  if (notComparedEndpoints.length > 0) {
    warnings.push(
      `Endpoints not compared (${notComparedEndpoints.map((entry) => entry.endpoint).join(", ")}): ` +
        "they were outside one snapshot's scope or unreadable in one of them, so their " +
        "contents are neither added nor removed here; they are unknown.",
    );
  }

  const addedContents: SnapshotDiffContent[] = [];
  const removedContents: SnapshotDiffContent[] = [];
  const renamedContents: SnapshotDiff["renamedContents"] = [];
  const changedContents: SnapshotDiff["changedContents"] = [];
  const endpointSummary: SnapshotDiff["endpointSummary"] = [];

  const beforeReferences = referencesOf(before, compared);
  const afterReferences = referencesOf(after, compared);
  const {
    added: addedReferences,
    removed: removedReferences,
    moved: movedReferences,
  } = diffReferences(beforeReferences, afterReferences);

  for (const endpoint of comparedEndpoints) {
    const beforeRecords = before.contents.get(endpoint) ?? new Map();
    const afterRecords = after.contents.get(endpoint) ?? new Map();
    let added = 0;
    let removed = 0;
    let renamed = 0;
    let changed = 0;
    for (const contentId of [...afterRecords.keys()].sort(compareText)) {
      if (!beforeRecords.has(contentId)) {
        added += 1;
        addedContents.push({
          endpoint,
          contentId,
          displayName: displayName(after, endpoint, contentId),
        });
      }
    }
    for (const contentId of [...beforeRecords.keys()].sort(compareText)) {
      if (!afterRecords.has(contentId)) {
        removed += 1;
        removedContents.push({
          endpoint,
          contentId,
          displayName: displayName(before, endpoint, contentId),
        });
        continue;
      }
      const beforeName = displayName(before, endpoint, contentId);
      const afterName = displayName(after, endpoint, contentId);
      if (beforeName !== afterName) {
        renamed += 1;
        renamedContents.push({
          endpoint,
          contentId,
          beforeDisplayName: beforeName,
          afterDisplayName: afterName,
        });
      }
      if (bothFull) {
        const beforeRecord = beforeRecords.get(contentId) as Record<string, unknown>;
        const afterRecord = afterRecords.get(contentId) as Record<string, unknown>;
        const fields = [...new Set([...Object.keys(beforeRecord), ...Object.keys(afterRecord)])]
          .filter((field) => field !== "id")
          .filter(
            (field) => stableStringify(beforeRecord[field]) !== stableStringify(afterRecord[field]),
          )
          .sort(compareText);
        if (fields.length > 0) {
          changed += 1;
          changedContents.push({
            endpoint,
            contentId,
            displayName: afterName,
            changedFields: fields,
          });
        }
      }
    }
    endpointSummary.push({
      endpoint,
      contentsBefore: beforeRecords.size,
      contentsAfter: afterRecords.size,
      addedContents: added,
      removedContents: removed,
      renamedContents: renamed,
      changedContents: changed,
      addedReferences: addedReferences.filter((item) => item.fromEndpoint === endpoint).length,
      removedReferences: removedReferences.filter((item) => item.fromEndpoint === endpoint).length,
      movedReferences: movedReferences.filter((item) => item.fromEndpoint === endpoint).length,
    });
  }

  // Schema relations are compared only where both schemas were read;
  // elsewhere a missing relation field would be a scope artifact.
  const schemaCompared = new Set(
    allEndpoints.filter(
      (endpoint) => before.schemaEndpoints.has(endpoint) && after.schemaEndpoints.has(endpoint),
    ),
  );
  const beforeRelations = new Map(
    before.relations
      .filter((relation) => schemaCompared.has(relation.from))
      .map((relation) => [relationKey(relation), relation]),
  );
  const afterRelations = new Map(
    after.relations
      .filter((relation) => schemaCompared.has(relation.from))
      .map((relation) => [relationKey(relation), relation]),
  );
  const sortRelationChanges = (list: RelationFieldChange[]) =>
    list.sort(
      (a, b) =>
        compareText(a.endpoint, b.endpoint) ||
        compareText(a.fieldPath, b.fieldPath) ||
        compareText(a.toEndpoint, b.toEndpoint),
    );
  const addedRelationFields = sortRelationChanges(
    [...afterRelations.entries()]
      .filter(([key]) => !beforeRelations.has(key))
      .map(([, relation]) => relationChange(relation)),
  );
  const removedRelationFields = sortRelationChanges(
    [...beforeRelations.entries()]
      .filter(([key]) => !afterRelations.has(key))
      .map(([, relation]) => relationChange(relation)),
  );

  const summary: SnapshotDiff["summary"] = {
    comparedEndpoints: comparedEndpoints.length,
    notComparedEndpoints: notComparedEndpoints.length,
    contentsBefore: endpointSummary.reduce((sum, entry) => sum + entry.contentsBefore, 0),
    contentsAfter: endpointSummary.reduce((sum, entry) => sum + entry.contentsAfter, 0),
    addedContents: addedContents.length,
    removedContents: removedContents.length,
    renamedContents: renamedContents.length,
    changedContents: changedContents.length,
    referencesBefore: beforeReferences.length,
    referencesAfter: afterReferences.length,
    addedReferences: addedReferences.length,
    removedReferences: removedReferences.length,
    movedReferences: movedReferences.length,
    addedRelationFields: addedRelationFields.length,
    removedRelationFields: removedRelationFields.length,
  };
  const hasDiff =
    summary.addedContents > 0 ||
    summary.removedContents > 0 ||
    summary.renamedContents > 0 ||
    summary.changedContents > 0 ||
    summary.addedReferences > 0 ||
    summary.removedReferences > 0 ||
    summary.movedReferences > 0 ||
    summary.addedRelationFields > 0 ||
    summary.removedRelationFields > 0;

  return {
    hasDiff,
    comparedEndpoints,
    notComparedEndpoints,
    summary,
    endpointSummary,
    addedContents,
    removedContents,
    renamedContents,
    changedContents,
    addedReferences,
    removedReferences,
    movedReferences,
    schemaChanges: { addedRelationFields, removedRelationFields },
    warnings,
  };
}
