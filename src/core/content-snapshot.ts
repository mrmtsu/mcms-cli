import { CliError } from "./errors.js";
import { EXIT_CODE } from "./exit-codes.js";
import { relationValueId } from "./content-references.js";
import {
  buildSchemaDiagramModel,
  type DiagramApiInput,
  type DiagramRelation,
} from "./schema-diagram.js";

/**
 * A saved snapshot of published contents, so reference analysis can be
 * re-run offline without fetching the service again for every selection.
 *
 * The shape follows the schema pull bundle ({version, pulledAt,
 * serviceDomain, apis}) and adds the investigation scope and the contents.
 * By default each record is reduced to what reference analysis needs: its
 * id, one display label field when the schema has one, and the reference
 * field values (reduced to ids, with custom/repeater structure and fieldId
 * markers kept). Article bodies and other fields are not stored, which
 * keeps the file small and limits what content lingers on disk. `--full`
 * stores records as fetched instead, for analyses beyond references.
 */

export const CONTENT_SNAPSHOT_VERSION = "content-snapshot/v1";

export type SnapshotUnknownEndpoint = {
  endpoint: string;
  /** "schema: ..." when the schema could not be read, "contents: ..." otherwise. */
  reason: string;
};

export type ContentSnapshot = {
  version: typeof CONTENT_SNAPSHOT_VERSION;
  pulledAt: string;
  serviceDomain: string | null;
  scope: {
    /** Only published contents returned by the Content API are stored. */
    publishedOnly: boolean;
    /** True when records are stored as fetched instead of reduced. */
    full: boolean;
    /** Every endpoint in scope; recordCount is null when it could not be read. */
    endpoints: { endpoint: string; recordCount: number | null }[];
    unknownEndpoints: SnapshotUnknownEndpoint[];
  };
  /** Schemas that could be read, in scope order (schema pull bundle shape). */
  apis: { endpoint: string; api: unknown }[];
  /** Contents that could be read, in scope order. Absent means unknown, not zero. */
  contents: { endpoint: string; records: Record<string, unknown>[] }[];
};

export type SnapshotEndpointInput = {
  endpoint: string;
  /** Fetched schema; absent when the schema could not be read. */
  api?: unknown;
  /** Fetched records; absent when the contents could not be read. */
  records?: Record<string, unknown>[];
  /** Why this endpoint is unknown, prefixed with "schema: " or "contents: ". */
  unknownReason?: string;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function buildContentSnapshot(params: {
  serviceDomain?: string | null;
  pulledAt?: string;
  full?: boolean;
  endpoints: SnapshotEndpointInput[];
}): ContentSnapshot {
  const full = params.full ?? false;
  const apis = params.endpoints
    .filter((entry) => entry.api !== undefined)
    .map((entry) => ({ endpoint: entry.endpoint, api: entry.api }));
  const model = buildSchemaDiagramModel(apis as DiagramApiInput[]);
  const labelFieldByEndpoint = new Map(
    model.endpoints.map((api) => [api.endpoint, labelFieldId(api.fields)]),
  );

  const contents: ContentSnapshot["contents"] = [];
  for (const entry of params.endpoints) {
    if (entry.records === undefined) continue;
    const relations = model.relations.filter((relation) => relation.from === entry.endpoint);
    const labelField = labelFieldByEndpoint.get(entry.endpoint) ?? null;
    contents.push({
      endpoint: entry.endpoint,
      records: full
        ? entry.records
        : entry.records.map((record) => pruneRecord(record, relations, labelField)),
    });
  }

  return {
    version: CONTENT_SNAPSHOT_VERSION,
    pulledAt: params.pulledAt ?? new Date().toISOString(),
    serviceDomain: params.serviceDomain ?? null,
    scope: {
      publishedOnly: true,
      full,
      endpoints: params.endpoints.map((entry) => ({
        endpoint: entry.endpoint,
        recordCount: entry.records === undefined ? null : entry.records.length,
      })),
      unknownEndpoints: params.endpoints
        .filter((entry) => entry.unknownReason !== undefined)
        .map((entry) => ({ endpoint: entry.endpoint, reason: entry.unknownReason as string })),
    },
    apis,
    contents,
  };
}

const LABEL_FIELD_IDS = ["title", "name", "label", "headline"];

/**
 * The field whose value can label a content in a list: a text field named
 * like a title when there is one, otherwise the first text field.
 */
function labelFieldId(fields: { fieldId: string; kind: string }[]): string | null {
  const textFields = fields.filter((field) => field.kind === "text");
  for (const candidate of LABEL_FIELD_IDS) {
    if (textFields.some((field) => field.fieldId === candidate)) return candidate;
  }
  return textFields[0]?.fieldId ?? null;
}

/**
 * Reduce one record to its id, its label, and its reference field values.
 * Nested custom and repeater structure is kept along each reference path,
 * including the fieldId markers that tell custom field definitions apart
 * and placeholder items that keep repeater indexes stable. Referenced
 * contents are reduced to {id}: with depth 1 the API expands them, and
 * storing the expansion would copy other contents' bodies into the file.
 */
function pruneRecord(
  record: Record<string, unknown>,
  relations: DiagramRelation[],
  labelField: string | null,
): Record<string, unknown> {
  const pruned: Record<string, unknown> = {};
  if (typeof record.id === "string" && record.id.length > 0) pruned.id = record.id;
  if (labelField !== null && labelField !== "id") {
    const label = record[labelField];
    if (typeof label === "string" && label.length > 0) pruned[labelField] = label;
  }
  for (const relation of relations) {
    copyReferencePath(record, pruned, relation, 0);
  }
  return pruned;
}

function copyReferencePath(
  source: Record<string, unknown>,
  target: Record<string, unknown>,
  relation: DiagramRelation,
  segmentIndex: number,
): void {
  const segments = relation.fieldPath.split(".");
  const segment = segments[segmentIndex];
  const repeater = segment.endsWith("[]");
  const key = repeater ? segment.slice(0, -2) : segment;
  const child = source[key];
  const definitionId = relation.definitionPath[segmentIndex] ?? null;
  const belongsToDefinition = (candidate: unknown): boolean =>
    definitionId === null ||
    !isRecord(candidate) ||
    typeof candidate.fieldId !== "string" ||
    candidate.fieldId === definitionId;

  if (segmentIndex === segments.length - 1) {
    if (relation.multiple) {
      const items = Array.isArray(child) ? child : child == null ? [] : [child];
      const ids = items.map(relationValueId).filter((id): id is string => id !== null);
      // Another definition sharing this path may already have stored its
      // value; an empty result here must not overwrite it.
      if (ids.length > 0 || !(key in target)) {
        target[key] = ids.map((id) => ({ id }));
      }
    } else {
      const id = relationValueId(child);
      if (id !== null) target[key] = { id };
    }
    return;
  }

  if (repeater) {
    if (!Array.isArray(child)) return;
    const existing = Array.isArray(target[key]) ? (target[key] as Record<string, unknown>[]) : [];
    const items = child.map((item, index) => {
      const kept = isRecord(existing[index]) ? existing[index] : {};
      if (isRecord(item) && typeof item.fieldId === "string" && kept.fieldId === undefined) {
        kept.fieldId = item.fieldId;
      }
      if (isRecord(item) && belongsToDefinition(item)) {
        copyReferencePath(item, kept, relation, segmentIndex + 1);
      }
      return kept;
    });
    target[key] = items;
    return;
  }

  if (!isRecord(child) || !belongsToDefinition(child)) return;
  const kept = isRecord(target[key]) ? (target[key] as Record<string, unknown>) : {};
  if (typeof child.fieldId === "string") kept.fieldId = child.fieldId;
  copyReferencePath(child, kept, relation, segmentIndex + 1);
  target[key] = kept;
}

function invalid(message: string): CliError {
  return new CliError({ code: "INVALID_INPUT", message, exitCode: EXIT_CODE.INVALID_INPUT });
}

function invalidSnapshot(path: string | undefined, problem: string): CliError {
  const where = path ? ` in ${path}` : "";
  return invalid(
    `Invalid content snapshot${where}: ${problem}. ` +
      "Create one with `microcms content snapshot --out <file>`.",
  );
}

/**
 * Validate a parsed JSON value as a content snapshot. The checks keep the
 * scope honest: an endpoint counted as scanned must carry its schema and
 * contents, an unknown endpoint must not carry contents, and the recorded
 * counts must match the stored records, so "unknown" can never be read as
 * "zero" by accident.
 */
export function parseContentSnapshot(data: unknown, path?: string): ContentSnapshot {
  if (!isRecord(data)) {
    throw invalidSnapshot(path, "expected a JSON object");
  }
  if (data.version !== CONTENT_SNAPSHOT_VERSION) {
    if (typeof data.version === "string" && data.version.length > 0) {
      throw invalid(
        `Unsupported content snapshot version${path ? ` in ${path}` : ""}: ` +
          `"${data.version}". This CLI reads "${CONTENT_SNAPSHOT_VERSION}"; ` +
          "re-create the snapshot with `microcms content snapshot --out <file>`.",
      );
    }
    throw invalidSnapshot(path, `missing "version": "${CONTENT_SNAPSHOT_VERSION}"`);
  }
  if (typeof data.pulledAt !== "string" || Number.isNaN(Date.parse(data.pulledAt))) {
    throw invalidSnapshot(path, '"pulledAt" must be an ISO 8601 timestamp string');
  }
  if (data.serviceDomain !== null && typeof data.serviceDomain !== "string") {
    throw invalidSnapshot(path, '"serviceDomain" must be a string or null');
  }
  if (!isRecord(data.scope)) {
    throw invalidSnapshot(path, '"scope" must be an object');
  }
  const scope = data.scope;
  if (typeof scope.publishedOnly !== "boolean" || typeof scope.full !== "boolean") {
    throw invalidSnapshot(path, '"scope.publishedOnly" and "scope.full" must be booleans');
  }
  if (!Array.isArray(scope.endpoints) || scope.endpoints.length === 0) {
    throw invalidSnapshot(path, '"scope.endpoints" must be a non-empty array');
  }
  const scopeEndpoints: ContentSnapshot["scope"]["endpoints"] = [];
  for (const entry of scope.endpoints) {
    if (
      !isRecord(entry) ||
      typeof entry.endpoint !== "string" ||
      entry.endpoint.trim().length === 0 ||
      !(
        entry.recordCount === null ||
        (typeof entry.recordCount === "number" &&
          Number.isInteger(entry.recordCount) &&
          entry.recordCount >= 0)
      )
    ) {
      throw invalidSnapshot(
        path,
        '"scope.endpoints" entries must be {endpoint, recordCount: number | null}',
      );
    }
    scopeEndpoints.push({ endpoint: entry.endpoint, recordCount: entry.recordCount });
  }
  if (!Array.isArray(scope.unknownEndpoints)) {
    throw invalidSnapshot(path, '"scope.unknownEndpoints" must be an array');
  }
  const unknownEndpoints: SnapshotUnknownEndpoint[] = [];
  for (const entry of scope.unknownEndpoints) {
    if (
      !isRecord(entry) ||
      typeof entry.endpoint !== "string" ||
      entry.endpoint.trim().length === 0 ||
      typeof entry.reason !== "string" ||
      entry.reason.length === 0
    ) {
      throw invalidSnapshot(path, '"scope.unknownEndpoints" entries must be {endpoint, reason}');
    }
    unknownEndpoints.push({ endpoint: entry.endpoint, reason: entry.reason });
  }
  if (!Array.isArray(data.apis) || !Array.isArray(data.contents)) {
    throw invalidSnapshot(path, '"apis" and "contents" must be arrays');
  }
  const apis: ContentSnapshot["apis"] = [];
  for (const entry of data.apis) {
    if (
      !isRecord(entry) ||
      typeof entry.endpoint !== "string" ||
      entry.endpoint.trim().length === 0 ||
      !isRecord(entry.api)
    ) {
      throw invalidSnapshot(path, '"apis" entries must be {endpoint, api}');
    }
    apis.push({ endpoint: entry.endpoint, api: entry.api });
  }
  const contents: ContentSnapshot["contents"] = [];
  for (const entry of data.contents) {
    if (
      !isRecord(entry) ||
      typeof entry.endpoint !== "string" ||
      entry.endpoint.trim().length === 0 ||
      !Array.isArray(entry.records) ||
      !entry.records.every(isRecord)
    ) {
      throw invalidSnapshot(path, '"contents" entries must be {endpoint, records: object[]}');
    }
    contents.push({
      endpoint: entry.endpoint,
      records: entry.records as Record<string, unknown>[],
    });
  }

  const scopeNames = scopeEndpoints.map((entry) => entry.endpoint);
  for (const [label, names] of [
    ["scope.endpoints", scopeNames],
    ["scope.unknownEndpoints", unknownEndpoints.map((entry) => entry.endpoint)],
    ["apis", apis.map((entry) => entry.endpoint)],
    ["contents", contents.map((entry) => entry.endpoint)],
  ] as const) {
    if (new Set(names).size !== names.length) {
      throw invalidSnapshot(path, `duplicate endpoint in "${label}"`);
    }
    for (const name of names) {
      if (!scopeNames.includes(name)) {
        throw invalidSnapshot(path, `"${label}" lists "${name}", which is not in the scope`);
      }
    }
  }

  const apiNames = new Set(apis.map((entry) => entry.endpoint));
  const contentsByEndpoint = new Map(contents.map((entry) => [entry.endpoint, entry.records]));
  const unknownNames = new Set(unknownEndpoints.map((entry) => entry.endpoint));
  for (const entry of scopeEndpoints) {
    const records = contentsByEndpoint.get(entry.endpoint);
    if (entry.recordCount === null) {
      if (!unknownNames.has(entry.endpoint)) {
        throw invalidSnapshot(
          path,
          `"${entry.endpoint}" has no recordCount but is not listed as unknown`,
        );
      }
      if (records !== undefined) {
        throw invalidSnapshot(path, `"${entry.endpoint}" is unknown but carries contents`);
      }
    } else {
      if (unknownNames.has(entry.endpoint)) {
        throw invalidSnapshot(
          path,
          `"${entry.endpoint}" is listed as unknown but has a recordCount`,
        );
      }
      if (!apiNames.has(entry.endpoint) || records === undefined) {
        throw invalidSnapshot(
          path,
          `"${entry.endpoint}" is counted as scanned but its schema or contents are missing`,
        );
      }
      if (records.length !== entry.recordCount) {
        throw invalidSnapshot(
          path,
          `"${entry.endpoint}" recordCount is ${entry.recordCount} but ${records.length} records are stored`,
        );
      }
    }
  }

  return {
    version: CONTENT_SNAPSHOT_VERSION,
    pulledAt: data.pulledAt,
    serviceDomain: data.serviceDomain as string | null,
    scope: {
      publishedOnly: scope.publishedOnly,
      full: scope.full,
      endpoints: scopeEndpoints,
      unknownEndpoints,
    },
    apis,
    contents,
  };
}
