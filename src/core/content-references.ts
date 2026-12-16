import type { DiagramRelation } from "./schema-diagram.js";

/**
 * Real-data references: which contents point at a given content, and what a
 * merge of two contents would change. Schema relations say where references
 * can exist; this module reads the values that actually exist.
 *
 * A reference field path comes from the schema model, for example
 * "category", "seo.related", or "blocks[].author" for a relation inside a
 * repeater. Walking a record along that path yields concrete locations such
 * as "blocks[0].author".
 */

export type ReferenceOccurrence = {
  /** Endpoint of the referencing content. */
  endpoint: string;
  /** Id of the referencing content. */
  contentId: string;
  /** Concrete field path, with repeater indexes filled in. */
  fieldPath: string;
  /** Position inside a relationList value; null for a single relation. */
  index: number | null;
  /** Whether the field holds several references. */
  multiple: boolean;
};

export type ScannedEndpoint = {
  endpoint: string;
  records: Record<string, unknown>[];
};

/** One concrete reference field inside one content, as stored in the index. */
export type ReferenceIndexField = {
  /** Endpoint the referenced contents belong to. */
  to: string;
  /** Concrete field path, with repeater indexes filled in. */
  fieldPath: string;
  /** Whether the field holds several references. */
  multiple: boolean;
  /** Referenced ids in order; a single relation yields at most one. */
  ids: string[];
};

export type ReferenceIndexContent = {
  endpoint: string;
  contentId: string;
  fields: ReferenceIndexField[];
};

/**
 * Every reference place found in the scanned contents, built once and then
 * shared by the reverse lookup and the merge simulation. The same index is
 * built from live contents and from a saved snapshot, so both paths run
 * exactly the same analysis. Endpoint record counts are kept so summaries
 * can state how much was scanned even for contents with no reference field
 * instance (for example an absent custom field).
 */
export type ReferenceIndex = {
  endpoints: {
    endpoint: string;
    recordCount: number;
    /** Endpoints this endpoint's schema can reference, per the relations. */
    targetEndpoints: string[];
  }[];
  contents: ReferenceIndexContent[];
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Id of a relation value: an expanded object, a bare id, or nothing. */
export function relationValueId(value: unknown): string | null {
  if (typeof value === "string" && value.length > 0) return value;
  if (isRecord(value) && typeof value.id === "string" && value.id.length > 0) return value.id;
  return null;
}

type FieldInstance = {
  fieldPath: string;
  multiple: boolean;
  /** Referenced ids in order; a single relation yields at most one. */
  ids: string[];
};

/**
 * Every concrete location of one reference field inside a record.
 * Custom fields nest as objects; repeater items are arrays. Both carry
 * their custom field definition id in "fieldId". When a segment enters a
 * custom or repeater field, the value's fieldId must match the definition
 * the relation came from: two definitions in one repeater can share a
 * field id while pointing at different endpoints. A value without a
 * fieldId cannot be checked and is accepted.
 */
function fieldInstances(
  record: Record<string, unknown>,
  relation: DiagramRelation,
): FieldInstance[] {
  const segments = relation.fieldPath.split(".");
  const instances: FieldInstance[] = [];

  function visit(value: unknown, segmentIndex: number, path: string): void {
    if (segmentIndex === segments.length) {
      if (relation.multiple) {
        const items = Array.isArray(value) ? value : value == null ? [] : [value];
        instances.push({
          fieldPath: path,
          multiple: true,
          ids: items.map(relationValueId).filter((id): id is string => id !== null),
        });
      } else {
        const id = relationValueId(value);
        instances.push({ fieldPath: path, multiple: false, ids: id ? [id] : [] });
      }
      return;
    }
    const segment = segments[segmentIndex];
    const repeater = segment.endsWith("[]");
    const key = repeater ? segment.slice(0, -2) : segment;
    const child = isRecord(value) ? value[key] : undefined;
    const childPath = path ? `${path}.${key}` : key;
    const definitionId = relation.definitionPath[segmentIndex] ?? null;
    const belongsToDefinition = (candidate: unknown): boolean =>
      definitionId === null ||
      !isRecord(candidate) ||
      typeof candidate.fieldId !== "string" ||
      candidate.fieldId === definitionId;
    if (repeater) {
      const items = Array.isArray(child) ? child : [];
      items.forEach((item, index) => {
        if (belongsToDefinition(item)) {
          visit(item, segmentIndex + 1, `${childPath}[${index}]`);
        }
      });
    } else if (belongsToDefinition(child)) {
      visit(child, segmentIndex + 1, childPath);
    }
  }

  visit(record, 0, "");
  return instances;
}

function recordId(record: Record<string, unknown>, endpoint: string): string {
  return typeof record.id === "string" && record.id.length > 0 ? record.id : endpoint;
}

/**
 * Index every reference place in the scanned contents. Relations decide
 * which fields to read; contents of endpoints without a given relation
 * still count as scanned.
 */
export function buildReferenceIndex(
  scanned: ScannedEndpoint[],
  relations: DiagramRelation[],
): ReferenceIndex {
  const contents: ReferenceIndexContent[] = [];
  for (const { endpoint, records } of scanned) {
    const fields = relations.filter((relation) => relation.from === endpoint);
    for (const record of records) {
      const indexed: ReferenceIndexField[] = [];
      for (const relation of fields) {
        for (const instance of fieldInstances(record, relation)) {
          indexed.push({
            to: relation.to,
            fieldPath: instance.fieldPath,
            multiple: instance.multiple,
            ids: instance.ids,
          });
        }
      }
      contents.push({ endpoint, contentId: recordId(record, endpoint), fields: indexed });
    }
  }
  return {
    endpoints: scanned.map(({ endpoint, records }) => ({
      endpoint,
      recordCount: records.length,
      targetEndpoints: [
        ...new Set(
          relations.filter((relation) => relation.from === endpoint).map((relation) => relation.to),
        ),
      ].sort(),
    })),
    contents,
  };
}

/**
 * All places where indexed contents reference one of the target ids.
 * When targetEndpoint is given, only fields pointing at that endpoint are
 * considered, so an id that also exists in another endpoint is not
 * confused with the target. Contents and places are counted separately by
 * the caller: one content can reference the target from two fields.
 */
export function collectReferencesFromIndex(
  index: ReferenceIndex,
  targetIds: ReadonlySet<string>,
  targetEndpoint?: string,
): (ReferenceOccurrence & { targetId: string })[] {
  const occurrences: (ReferenceOccurrence & { targetId: string })[] = [];
  for (const content of index.contents) {
    for (const field of content.fields) {
      if (targetEndpoint !== undefined && field.to !== targetEndpoint) continue;
      field.ids.forEach((id, position) => {
        if (!targetIds.has(id)) return;
        occurrences.push({
          endpoint: content.endpoint,
          contentId: content.contentId,
          fieldPath: field.fieldPath,
          index: field.multiple ? position : null,
          multiple: field.multiple,
          targetId: id,
        });
      });
    }
  }
  return occurrences;
}

/**
 * All places where scanned contents reference one of the target ids through
 * the given reference fields.
 */
export function collectContentReferences(
  scanned: ScannedEndpoint[],
  relations: DiagramRelation[],
  targetIds: ReadonlySet<string>,
): (ReferenceOccurrence & { targetId: string })[] {
  return collectReferencesFromIndex(buildReferenceIndex(scanned, relations), targetIds);
}

export type MergeFieldChange = {
  fieldPath: string;
  multiple: boolean;
  /** Referenced ids before the merge; a single relation is a one-item list or empty. */
  before: string[];
  /** Referenced ids after the merge, duplicates removed keeping first position. */
  after: string[];
  duplicatesRemoved: number;
};

export type MergeContentPlan = {
  endpoint: string;
  contentId: string;
  /** True when the caller excluded this content from the merge. */
  excluded: boolean;
  /** True when applying the merge would change this content. */
  changed: boolean;
  fields: MergeFieldChange[];
};

export type MergePlan = {
  contents: MergeContentPlan[];
  summary: {
    /** Contents scanned in scope. */
    scannedContents: number;
    /** Contents referencing the source id before the merge. */
    referencingContents: number;
    /** Contents that would change. */
    changedContents: number;
    /** Reference places removed because the merge created a duplicate. */
    duplicatesRemoved: number;
    /** Contents still referencing the source id after the merge (excluded ones). */
    remainingSourceContents: number;
    /** Contents referencing the target id, before and after the merge. */
    targetContentsBefore: number;
    targetContentsAfter: number;
  };
};

/**
 * Simulate merging sourceId into targetId across the indexed contents.
 * Nothing is written; excluded contents keep their current values.
 * In a relationList the source id is replaced by the target id and the
 * resulting list keeps each id once, at its first position.
 *
 * When targetEndpoint is given, only fields pointing at that endpoint are
 * considered, and scannedContents counts only the endpoints that have such
 * a field. That keeps a snapshot-wide index equivalent to a live scan,
 * which fetches only the endpoints that can reference the target.
 *
 * Exclusions are "endpoint:contentId" entries, or a bare content id,
 * which matches that id in every endpoint.
 */
export function planMergeFromIndex(
  index: ReferenceIndex,
  sourceId: string,
  targetId: string,
  excludedIds: ReadonlySet<string> = new Set(),
  targetEndpoint?: string,
): MergePlan {
  const contents: MergeContentPlan[] = [];
  let referencingContents = 0;
  let changedContents = 0;
  let duplicatesRemoved = 0;
  let remainingSourceContents = 0;
  let targetContentsBefore = 0;
  let targetContentsAfter = 0;

  const candidateEndpoints =
    targetEndpoint === undefined
      ? null
      : new Set(
          index.endpoints
            .filter((entry) => entry.targetEndpoints.includes(targetEndpoint))
            .map((entry) => entry.endpoint),
        );
  const scannedContents = index.endpoints
    .filter((entry) => candidateEndpoints === null || candidateEndpoints.has(entry.endpoint))
    .reduce((sum, entry) => sum + entry.recordCount, 0);

  for (const content of index.contents) {
    const { endpoint, contentId } = content;
    if (candidateEndpoints !== null && !candidateEndpoints.has(endpoint)) continue;
    const excluded = excludedIds.has(`${endpoint}:${contentId}`) || excludedIds.has(contentId);
    const changes: MergeFieldChange[] = [];
    let referencesSource = false;
    let referencesTargetBefore = false;
    let referencesTargetAfter = false;
    let referencesSourceAfter = false;

    for (const field of content.fields) {
      if (targetEndpoint !== undefined && field.to !== targetEndpoint) continue;
      const before = field.ids;
      if (before.includes(sourceId)) referencesSource = true;
      if (before.includes(targetId)) referencesTargetBefore = true;
      let after = before;
      let removed = 0;
      if (!excluded && before.includes(sourceId)) {
        const replaced = before.map((id) => (id === sourceId ? targetId : id));
        after = [...new Set(replaced)];
        removed = before.length - after.length;
      }
      if (after.includes(targetId)) referencesTargetAfter = true;
      if (after.includes(sourceId)) referencesSourceAfter = true;
      if (before.includes(sourceId) || before.includes(targetId)) {
        changes.push({
          fieldPath: field.fieldPath,
          multiple: field.multiple,
          before,
          after,
          duplicatesRemoved: removed,
        });
        duplicatesRemoved += removed;
      }
    }

    if (referencesSource) referencingContents += 1;
    if (referencesTargetBefore) targetContentsBefore += 1;
    if (referencesTargetAfter) targetContentsAfter += 1;
    if (referencesSourceAfter) remainingSourceContents += 1;
    const changed = changes.some(
      (change) => JSON.stringify(change.before) !== JSON.stringify(change.after),
    );
    if (changed) changedContents += 1;
    if (referencesSource || referencesTargetBefore) {
      contents.push({ endpoint, contentId, excluded, changed, fields: changes });
    }
  }

  return {
    contents,
    summary: {
      scannedContents,
      referencingContents,
      changedContents,
      duplicatesRemoved,
      remainingSourceContents,
      targetContentsBefore,
      targetContentsAfter,
    },
  };
}

/**
 * Simulate merging sourceId into targetId across the scanned contents.
 * See planMergeFromIndex for the rules.
 */
export function planContentMerge(
  scanned: ScannedEndpoint[],
  relations: DiagramRelation[],
  sourceId: string,
  targetId: string,
  excludedIds: ReadonlySet<string> = new Set(),
): MergePlan {
  return planMergeFromIndex(
    buildReferenceIndex(scanned, relations),
    sourceId,
    targetId,
    excludedIds,
  );
}
