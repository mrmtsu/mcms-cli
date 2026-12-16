import { extractAllowedValues, type ApiFieldRecord } from "./api-field-utils.js";

export type DiagramField = {
  fieldId: string;
  name: string;
  kind: string;
  required: boolean;
  isUnique: boolean;
  /** Target endpoint for relation / relationList fields, otherwise null. */
  referencedApiEndpoint: string | null;
  /** Allowed values for select fields (empty for other kinds). */
  selectValues: string[];
  /** Custom field definition ids for custom / repeater fields (empty otherwise). */
  customFieldIds: string[];
};

export type DiagramCustomField = {
  fieldId: string;
  name: string;
  fields: DiagramField[];
};

export type DiagramEndpoint = {
  endpoint: string;
  name: string;
  type: string | null;
  fields: DiagramField[];
  customFields: DiagramCustomField[];
};

export type DiagramRelation = {
  from: string;
  fieldPath: string;
  /**
   * Custom field definition id for each segment of fieldPath, aligned by
   * position. A segment that enters a custom or repeater field carries the
   * definition its value belongs to; the relation field itself is null.
   * Two definitions in one repeater can share a field id while pointing at
   * different endpoints, so the path alone does not identify a relation.
   */
  definitionPath: (string | null)[];
  to: string;
  multiple: boolean;
  required: boolean;
};

export type SchemaDiagramModel = {
  endpoints: DiagramEndpoint[];
  relations: DiagramRelation[];
};

export type DiagramApiInput = {
  endpoint: string;
  name?: string;
  type?: string;
  api: unknown;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function asString(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : null;
}

function toDiagramField(field: ApiFieldRecord, ids: Map<string, string>): DiagramField | null {
  const fieldId = asString(field.fieldId);
  if (!fieldId) {
    return null;
  }
  const kind = asString(field.kind) ?? "unknown";
  return {
    fieldId,
    name: asString(field.name) ?? fieldId,
    kind,
    required: field.required === true,
    isUnique: field.isUnique === true,
    referencedApiEndpoint: asString(field.referencedApiEndpoint),
    selectValues: kind === "select" ? extractAllowedValues(field) : [],
    customFieldIds: customFieldIdsOf(field, ids),
  };
}

function customFieldIdsOf(field: ApiFieldRecord, ids: Map<string, string>): string[] {
  const resolved: string[] = [];
  const push = (value: string | null) => {
    if (value && !resolved.includes(value)) resolved.push(value);
  };
  // Custom fields reference one definition; repeaters reference several.
  // Older schema exports identify definitions by creation timestamp instead.
  push(asString(field.customFieldId));
  if (Array.isArray(field.customFieldIds)) {
    for (const value of field.customFieldIds) push(asString(value));
  }
  push(ids.get(asString(field.customFieldCreatedAt) ?? "") ?? null);
  if (Array.isArray(field.customFieldCreatedAtList)) {
    for (const value of field.customFieldCreatedAtList) {
      push(ids.get(asString(value) ?? "") ?? null);
    }
  }
  return resolved;
}

function toDiagramFields(value: unknown, ids: Map<string, string>): DiagramField[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value
    .filter((item): item is ApiFieldRecord => isRecord(item))
    .map((field) => toDiagramField(field, ids))
    .filter((field): field is DiagramField => field !== null);
}

export function buildSchemaDiagramModel(apis: DiagramApiInput[]): SchemaDiagramModel {
  const endpoints: DiagramEndpoint[] = [];
  const relations: DiagramRelation[] = [];

  for (const input of apis) {
    const api = isRecord(input.api) ? input.api : {};
    const ids = new Map<string, string>();
    const definitions = Array.isArray(api.customFields) ? api.customFields.filter(isRecord) : [];
    for (const definition of definitions) {
      const createdAt = asString(definition.createdAt);
      const id = asString(definition.fieldId);
      if (createdAt && id) ids.set(createdAt, id);
    }
    const fields = toDiagramFields(api.apiFields ?? api.fields, ids);
    const customFields: DiagramCustomField[] = definitions
      .map((customField) => {
        const fieldId = asString(customField.fieldId);
        if (!fieldId) {
          return null;
        }
        return {
          fieldId,
          name: asString(customField.name) ?? fieldId,
          fields: toDiagramFields(customField.fields, ids),
        };
      })
      .filter((customField): customField is DiagramCustomField => customField !== null);

    endpoints.push({
      endpoint: input.endpoint,
      name: input.name ?? asString(api.name) ?? input.endpoint,
      type: input.type ?? asString(api.type) ?? null,
      fields,
      customFields,
    });

    const byId = new Map(customFields.map((def) => [def.fieldId, def]));
    // Track only the current path. A definition reused by two fields contributes two paths.
    const active = new Set<string>();
    function visit(items: DiagramField[], prefix: string, definitionPath: (string | null)[]) {
      for (const field of items) {
        const fieldPath = prefix + field.fieldId;
        if (field.referencedApiEndpoint) {
          relations.push({
            from: input.endpoint,
            fieldPath,
            definitionPath: [...definitionPath, null],
            to: field.referencedApiEndpoint,
            multiple: field.kind === "relationList",
            required: field.required,
          });
        }
        for (const definitionId of field.customFieldIds) {
          const def = byId.get(definitionId);
          if (!def || active.has(def.fieldId)) continue;
          active.add(def.fieldId);
          visit(def.fields, fieldPath + (field.kind === "repeater" ? "[]." : "."), [
            ...definitionPath,
            def.fieldId,
          ]);
          active.delete(def.fieldId);
        }
      }
    }
    visit(fields, "", []);
  }
  return { endpoints, relations };
}

export function externalEndpoints(model: SchemaDiagramModel): string[] {
  const known = new Set(model.endpoints.map((api) => api.endpoint));
  return [...new Set(model.relations.map((r) => r.to).filter((id) => !known.has(id)))].sort();
}

export function renderRelationsText(model: SchemaDiagramModel): string {
  const outside = new Set(externalEndpoints(model));
  const lines = model.relations.map(
    ({ from, fieldPath, multiple, required, to }) =>
      `${from}.${fieldPath}${multiple ? "[]" : ""} → ${to}` +
      (from === to ? " (self)" : outside.has(to) ? " (outside scope)" : "") +
      (required ? " (required)" : ""),
  );
  const connected = new Set(model.relations.flatMap((r) => [r.from, r.to]));
  for (const { endpoint } of model.endpoints) {
    if (!connected.has(endpoint)) lines.push(endpoint + " (no matching references)");
  }
  return lines.join("\n") + "\n";
}

function label(value: string): string {
  return value.replace(/\p{Cc}/gu, " ").replace(/["&<>#|%]/g, (c) => "#" + c.charCodeAt(0) + ";");
}

export function renderSchemaDiagramMermaid(model: SchemaDiagramModel): string {
  const lines = ["flowchart LR"];
  const ids = new Map<string, string>();
  function node(endpoint: string, name: string, external = false) {
    const id = "api" + ids.size;
    ids.set(endpoint, id);
    const title = name === endpoint ? name : `${name} (${endpoint})`;
    lines.push(`  ${id}["${label(title)}${external ? " (outside scope)" : ""}"]`);
  }
  for (const api of model.endpoints) node(api.endpoint, api.name);
  for (const endpoint of externalEndpoints(model)) node(endpoint, endpoint, true);
  for (const r of model.relations) {
    const path = label(r.fieldPath) + (r.multiple ? "[]" : "");
    lines.push(`  ${ids.get(r.from)} -->|"${path}"| ${ids.get(r.to)}`);
  }
  return lines.join("\n") + "\n";
}

export function diffRelations(before: DiagramApiInput[], after: DiagramApiInput[]) {
  const previous = buildSchemaDiagramModel(before).relations;
  const current = buildSchemaDiagramModel(after).relations;
  function difference(a: typeof previous, b: typeof previous) {
    const keys = new Set(b.map((r) => JSON.stringify(r)));
    return a.filter((r) => !keys.has(JSON.stringify(r)));
  }
  const added = difference(current, previous);
  const removed = difference(previous, current);
  return { hasDiff: added.length + removed.length > 0, added, removed };
}
