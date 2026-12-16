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

/**
 * How a display name lookup ended. "resolved" carries a name; "none" means
 * the content was checked and has no usable label field value; "not-found"
 * means the checked published contents do not include it; "unknown" means
 * it could not be checked (unreadable endpoint, outside the investigated
 * scope, or a failed lookup). The last three all carry a null displayName,
 * so the status is what keeps "checked, nothing there" apart from
 * "not checked".
 */
export type DisplayNameStatus = "resolved" | "none" | "not-found" | "unknown";

export type ContentDisplayName = {
  displayName: string | null;
  displayNameStatus: DisplayNameStatus;
};

const DISPLAY_NAME_FIELD_IDS = ["title", "name", "label", "headline"];

/**
 * The field whose value can label a content in a list: only a text field
 * named like a title. There is deliberately no fallback to the first text
 * field: when the only text field is the body, adopting it would store
 * the body in a default snapshot and report it as a display name. This is
 * the one heuristic shared by snapshot capture (which stores that field)
 * and every analysis that reports display names, so a name resolved live
 * and the same name resolved from a snapshot come from the same field.
 */
export function displayNameFieldId(fields: { fieldId: string; kind: string }[]): string | null {
  const textFields = fields.filter((field) => field.kind === "text");
  for (const candidate of DISPLAY_NAME_FIELD_IDS) {
    if (textFields.some((field) => field.fieldId === candidate)) return candidate;
  }
  return null;
}

/** Display name of one record, or null when it has no usable label value. */
export function displayNameFromRecord(
  record: Record<string, unknown>,
  fieldId: string | null,
): string | null {
  if (fieldId === null || fieldId === "id") return null;
  const value = record[fieldId];
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : null;
}

/** Display name fields per endpoint, from the schemas that could be read. */
export function displayNameFieldsByEndpoint(
  endpoints: { endpoint: string; fields: { fieldId: string; kind: string }[] }[],
): Map<string, string | null> {
  return new Map(endpoints.map((api) => [api.endpoint, displayNameFieldId(api.fields)]));
}

export type ReferenceOccurrence = {
  /** Endpoint of the referencing content. */
  endpoint: string;
  /** Id of the referencing content. */
  contentId: string;
  /**
   * Display name of the referencing content; null when it was checked and
   * has no usable label value. Referencing contents are always scanned,
   * so null here never means "not checked".
   */
  displayName: string | null;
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
  /**
   * Custom field definition ids along the path, as in DiagramRelation.
   * Two definitions in one repeater can share a field id, so the
   * concrete path alone does not identify which definition a place
   * belongs to.
   */
  definitionPath: (string | null)[];
  /** Referenced ids in order; a single relation yields at most one. */
  ids: string[];
  /**
   * Display name of each referenced content, aligned with ids, when the
   * relation value carried the expanded content (depth 1) and the target
   * endpoint's schema is known: a string when resolved, null when the
   * expanded content has no usable label value. Undefined means the value
   * was a bare id or the target schema is unknown, so the name still has
   * to be looked up elsewhere.
   */
  targetDisplayNames: (string | null | undefined)[];
};

export type ReferenceIndexContent = {
  endpoint: string;
  contentId: string;
  /** Display name of this content; null when checked and none is usable. */
  displayName: string | null;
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
  /** Expanded display names aligned with ids; see ReferenceIndexField. */
  targetDisplayNames: (string | null | undefined)[];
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
  targetDisplayNameField: string | null | undefined,
): FieldInstance[] {
  const segments = relation.fieldPath.split(".");
  const instances: FieldInstance[] = [];

  // An expanded relation value is the referenced content itself, so its
  // label can be read without another request when the target schema is
  // known. A bare id proves nothing about the label, not even its
  // absence; an id-only object is a bare id in object form (that is how
  // a reduced snapshot stores relation values), so only an object
  // carrying more than the id counts as a checked expansion.
  function targetDisplayName(value: unknown): string | null | undefined {
    if (!isRecord(value) || targetDisplayNameField === undefined) return undefined;
    const displayName = displayNameFromRecord(value, targetDisplayNameField);
    if (displayName !== null) return displayName;
    return Object.keys(value).some((key) => key !== "id") ? null : undefined;
  }

  function visit(value: unknown, segmentIndex: number, path: string): void {
    if (segmentIndex === segments.length) {
      if (relation.multiple) {
        const items = Array.isArray(value) ? value : value == null ? [] : [value];
        const entries = items
          .map((item) => ({ id: relationValueId(item), displayName: targetDisplayName(item) }))
          .filter(
            (entry): entry is { id: string; displayName: string | null | undefined } =>
              entry.id !== null,
          );
        instances.push({
          fieldPath: path,
          multiple: true,
          ids: entries.map((entry) => entry.id),
          targetDisplayNames: entries.map((entry) => entry.displayName),
        });
      } else {
        const id = relationValueId(value);
        instances.push({
          fieldPath: path,
          multiple: false,
          ids: id ? [id] : [],
          targetDisplayNames: id ? [targetDisplayName(value)] : [],
        });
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

/**
 * Id of one record. Object-format APIs return a single content without an
 * id, so the endpoint name stands in for it.
 */
export function contentRecordId(record: Record<string, unknown>, endpoint: string): string {
  return typeof record.id === "string" && record.id.length > 0 ? record.id : endpoint;
}

/**
 * Index every reference place in the scanned contents. Relations decide
 * which fields to read; contents of endpoints without a given relation
 * still count as scanned.
 *
 * displayNameFields maps endpoints whose schema could be read to their
 * display name field (null when the schema has no text field). An endpoint
 * absent from the map has an unknown schema, so expanded relation values
 * pointing at it cannot be labelled from the expansion alone.
 */
export function buildReferenceIndex(
  scanned: ScannedEndpoint[],
  relations: DiagramRelation[],
  displayNameFields: ReadonlyMap<string, string | null> = new Map(),
): ReferenceIndex {
  const contents: ReferenceIndexContent[] = [];
  for (const { endpoint, records } of scanned) {
    const fields = relations.filter((relation) => relation.from === endpoint);
    for (const record of records) {
      const indexed: ReferenceIndexField[] = [];
      for (const relation of fields) {
        const targetField = displayNameFields.has(relation.to)
          ? (displayNameFields.get(relation.to) ?? null)
          : undefined;
        for (const instance of fieldInstances(record, relation, targetField)) {
          indexed.push({
            to: relation.to,
            fieldPath: instance.fieldPath,
            multiple: instance.multiple,
            definitionPath: relation.definitionPath,
            ids: instance.ids,
            targetDisplayNames: instance.targetDisplayNames,
          });
        }
      }
      contents.push({
        endpoint,
        contentId: contentRecordId(record, endpoint),
        displayName: displayNameFromRecord(record, displayNameFields.get(endpoint) ?? null),
        fields: indexed,
      });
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
          displayName: content.displayName,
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
  displayNameFields?: ReadonlyMap<string, string | null>,
): (ReferenceOccurrence & { targetId: string })[] {
  return collectReferencesFromIndex(
    buildReferenceIndex(scanned, relations, displayNameFields),
    targetIds,
  );
}

/**
 * Display name of one referenced content as captured from an expanded
 * relation value in the index, or null when no scanned reference carried
 * the expansion (bare ids, or a snapshot that reduced values to ids).
 * A captured null label is a checked "none", not a missing lookup.
 */
export function expandedTargetDisplayName(
  index: ReferenceIndex,
  targetEndpoint: string,
  targetId: string,
): ContentDisplayName | null {
  for (const content of index.contents) {
    for (const field of content.fields) {
      if (field.to !== targetEndpoint) continue;
      const position = field.ids.indexOf(targetId);
      if (position === -1) continue;
      const displayName = field.targetDisplayNames[position];
      if (displayName !== undefined) {
        return {
          displayName,
          displayNameStatus: displayName === null ? "none" : "resolved",
        };
      }
    }
  }
  return null;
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
  /** Display name of this content; null when checked and none is usable. */
  displayName: string | null;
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
      contents.push({
        endpoint,
        contentId,
        displayName: content.displayName,
        excluded,
        changed,
        fields: changes,
      });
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
 * Display names for every id a merge plan mentions, nested by endpoint:
 * entities[endpoint][contentId]. The before/after lists stay plain id
 * arrays, so a view resolves a label through this dictionary instead of
 * re-fetching or guessing from the id alone.
 */
export type MergePlanEntities = Record<string, Record<string, ContentDisplayName>>;

/**
 * Every referenced id appearing in the given plan contents' before/after
 * lists, plus any extra ids the caller always wants labelled (the merge
 * source and target). All of them belong to the merge target endpoint:
 * the plan only considers fields pointing there.
 */
export function mergePlanEntityIds(
  contents: MergeContentPlan[],
  extraIds: string[] = [],
): string[] {
  const ids = new Set<string>(extraIds);
  for (const content of contents) {
    for (const field of content.fields) {
      for (const id of field.before) ids.add(id);
      for (const id of field.after) ids.add(id);
    }
  }
  return [...ids].sort();
}

/**
 * Assemble the entities dictionary for one endpoint from resolved display
 * names. Ids without a resolution stay unknown rather than being dropped,
 * so "not checked" is never mistaken for "no name".
 */
export function buildMergePlanEntities(
  endpoint: string,
  ids: string[],
  resolved: ReadonlyMap<string, ContentDisplayName>,
): MergePlanEntities {
  const byId: Record<string, ContentDisplayName> = {};
  for (const id of [...ids].sort()) {
    byId[id] = resolved.get(id) ?? { displayName: null, displayNameStatus: "unknown" };
  }
  return { [endpoint]: byId };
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
  displayNameFields?: ReadonlyMap<string, string | null>,
): MergePlan {
  return planMergeFromIndex(
    buildReferenceIndex(scanned, relations, displayNameFields),
    sourceId,
    targetId,
    excludedIds,
  );
}
