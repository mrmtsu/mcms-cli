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
  /** Custom field definition id for custom / repeater fields, otherwise null. */
  customFieldId: string | null;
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
  /** Endpoint (or `endpoint/customFieldId`) that holds the field. */
  from: string;
  fieldId: string;
  /** Referenced endpoint, or `endpoint/customFieldId` for custom fields. */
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

function toDiagramField(field: ApiFieldRecord): DiagramField | null {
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
    customFieldId: asString(field.customFieldId),
  };
}

function toDiagramFields(value: unknown): DiagramField[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value
    .filter((item): item is ApiFieldRecord => isRecord(item))
    .map(toDiagramField)
    .filter((field): field is DiagramField => field !== null);
}

function collectRelations(
  from: string,
  fields: DiagramField[],
  customFieldIds: Set<string>,
  endpoint: string,
  relations: DiagramRelation[],
): void {
  for (const field of fields) {
    if (field.referencedApiEndpoint) {
      relations.push({
        from,
        fieldId: field.fieldId,
        to: field.referencedApiEndpoint,
        multiple: field.kind === "relationList",
        required: field.required,
      });
    }
    if (field.customFieldId && customFieldIds.has(field.customFieldId)) {
      relations.push({
        from,
        fieldId: field.fieldId,
        to: `${endpoint}/${field.customFieldId}`,
        multiple: field.kind === "repeater",
        required: field.required,
      });
    }
  }
}

export function buildSchemaDiagramModel(apis: DiagramApiInput[]): SchemaDiagramModel {
  const endpoints: DiagramEndpoint[] = [];
  const relations: DiagramRelation[] = [];

  for (const input of apis) {
    const api = isRecord(input.api) ? input.api : {};
    const fields = toDiagramFields(api.apiFields);
    const customFields: DiagramCustomField[] = (
      Array.isArray(api.customFields) ? api.customFields : []
    )
      .filter((item): item is ApiFieldRecord => isRecord(item))
      .map((customField) => {
        const fieldId = asString(customField.fieldId);
        if (!fieldId) {
          return null;
        }
        return {
          fieldId,
          name: asString(customField.name) ?? fieldId,
          fields: toDiagramFields(customField.fields),
        };
      })
      .filter((customField): customField is DiagramCustomField => customField !== null);

    endpoints.push({
      endpoint: input.endpoint,
      name: input.name ?? input.endpoint,
      type: input.type ?? null,
      fields,
      customFields,
    });

    const customFieldIds = new Set(customFields.map((customField) => customField.fieldId));
    collectRelations(input.endpoint, fields, customFieldIds, input.endpoint, relations);
    for (const customField of customFields) {
      collectRelations(
        `${input.endpoint}/${customField.fieldId}`,
        customField.fields,
        customFieldIds,
        input.endpoint,
        relations,
      );
    }
  }

  return { endpoints, relations };
}

/** Entity ids referenced by relations but not present as endpoints (e.g. filtered out). */
function stubTargets(model: SchemaDiagramModel): string[] {
  const known = new Set<string>();
  for (const endpoint of model.endpoints) {
    known.add(endpoint.endpoint);
    for (const customField of endpoint.customFields) {
      known.add(`${endpoint.endpoint}/${customField.fieldId}`);
    }
  }
  const stubs = new Set<string>();
  for (const relation of model.relations) {
    if (!known.has(relation.to)) {
      stubs.add(relation.to);
    }
  }
  return [...stubs].sort((a, b) => a.localeCompare(b));
}

function mermaidEntityIds(model: SchemaDiagramModel): Map<string, string> {
  const ids = new Map<string, string>();
  const used = new Set<string>();
  const assign = (key: string) => {
    if (ids.has(key)) {
      return;
    }
    let candidate = key.replace(/[^A-Za-z0-9_]/g, "_");
    if (candidate.length === 0 || /^[0-9]/.test(candidate)) {
      candidate = `api_${candidate}`;
    }
    let unique = candidate;
    for (let i = 2; used.has(unique); i += 1) {
      unique = `${candidate}_${i}`;
    }
    used.add(unique);
    ids.set(key, unique);
  };
  for (const endpoint of model.endpoints) {
    assign(endpoint.endpoint);
    for (const customField of endpoint.customFields) {
      assign(`${endpoint.endpoint}/${customField.fieldId}`);
    }
  }
  for (const stub of stubTargets(model)) {
    assign(stub);
  }
  return ids;
}

function mermaidQuote(value: string): string {
  return `"${value.replace(/"/g, "'").replace(/\s+/g, " ")}"`;
}

function fieldComment(field: DiagramField): string {
  const parts = [field.name];
  if (field.required) {
    parts.push("required");
  }
  if (field.isUnique) {
    parts.push("unique");
  }
  if (field.referencedApiEndpoint) {
    parts.push(`-> ${field.referencedApiEndpoint}`);
  }
  if (field.selectValues.length > 0) {
    parts.push(field.selectValues.join(" / "));
  }
  return parts.join(", ");
}

function mermaidAttribute(field: DiagramField): string {
  const key =
    field.referencedApiEndpoint || field.customFieldId ? " FK" : field.isUnique ? " UK" : "";
  const type = field.kind.replace(/[^A-Za-z0-9_]/g, "_");
  return `    ${type} ${field.fieldId}${key} ${mermaidQuote(fieldComment(field))}`;
}

export function renderSchemaDiagramMermaid(model: SchemaDiagramModel): string {
  const ids = mermaidEntityIds(model);
  const lines: string[] = ["erDiagram"];

  for (const endpoint of model.endpoints) {
    const label =
      endpoint.name === endpoint.endpoint
        ? endpoint.endpoint
        : `${endpoint.name} (${endpoint.endpoint})`;
    lines.push(`  ${ids.get(endpoint.endpoint)}[${mermaidQuote(label)}] {`);
    for (const field of endpoint.fields) {
      lines.push(mermaidAttribute(field));
    }
    lines.push("  }");
    for (const customField of endpoint.customFields) {
      const key = `${endpoint.endpoint}/${customField.fieldId}`;
      const customLabel = `${customField.name} (${endpoint.endpoint}/${customField.fieldId})`;
      lines.push(`  ${ids.get(key)}[${mermaidQuote(customLabel)}] {`);
      for (const field of customField.fields) {
        lines.push(mermaidAttribute(field));
      }
      lines.push("  }");
    }
  }

  for (const stub of stubTargets(model)) {
    lines.push(`  ${ids.get(stub)}[${mermaidQuote(stub)}]`);
  }

  for (const relation of model.relations) {
    const cardinality = relation.multiple ? "}o--o{" : relation.required ? "}o--||" : "}o--o|";
    lines.push(
      `  ${ids.get(relation.from)} ${cardinality} ${ids.get(relation.to)} : ${mermaidQuote(relation.fieldId)}`,
    );
  }

  return `${lines.join("\n")}\n`;
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

type HtmlBox = {
  key: string;
  title: string;
  subtitle: string;
  fields: DiagramField[];
  custom: boolean;
  stub: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
  fieldY: Map<string, number>;
};

const BOX_WIDTH = 420;
const BOX_GAP_X = 140;
const BOX_GAP_Y = 36;
const HEADER_HEIGHT = 46;
const ROW_HEIGHT = 26;
const SELECT_ROW_HEIGHT = 44;

function fieldRowHeight(field: DiagramField): number {
  return field.selectValues.length > 0 ? SELECT_ROW_HEIGHT : ROW_HEIGHT;
}

function boxHeight(fields: DiagramField[]): number {
  return HEADER_HEIGHT + fields.reduce((sum, field) => sum + fieldRowHeight(field), 0) + 10;
}

/**
 * Column per box: referencing boxes sit left of the boxes they reference.
 * Cycles and self-references keep the column they already have.
 */
function assignColumns(model: SchemaDiagramModel, keys: string[]): Map<string, number> {
  const columns = new Map<string, number>(keys.map((key) => [key, 0]));
  for (let pass = 0; pass < keys.length; pass += 1) {
    let changed = false;
    for (const relation of model.relations) {
      if (relation.from === relation.to) {
        continue;
      }
      const fromColumn = columns.get(relation.from) ?? 0;
      const toColumn = columns.get(relation.to) ?? 0;
      if (toColumn < fromColumn + 1 && fromColumn + 1 < keys.length) {
        columns.set(relation.to, fromColumn + 1);
        changed = true;
      }
    }
    if (!changed) {
      break;
    }
  }
  return columns;
}

export function renderSchemaDiagramHtml(
  model: SchemaDiagramModel,
  options: { serviceDomain?: string | null } = {},
): string {
  const boxes: HtmlBox[] = [];
  const pushBox = (box: Omit<HtmlBox, "x" | "y" | "width" | "height" | "fieldY">) => {
    boxes.push({
      ...box,
      x: 0,
      y: 0,
      width: BOX_WIDTH,
      height: boxHeight(box.fields),
      fieldY: new Map(),
    });
  };

  for (const endpoint of model.endpoints) {
    pushBox({
      key: endpoint.endpoint,
      title: endpoint.name,
      subtitle: endpoint.type ? `${endpoint.endpoint} (${endpoint.type})` : endpoint.endpoint,
      fields: endpoint.fields,
      custom: false,
      stub: false,
    });
    for (const customField of endpoint.customFields) {
      pushBox({
        key: `${endpoint.endpoint}/${customField.fieldId}`,
        title: customField.name,
        subtitle: `${endpoint.endpoint}/${customField.fieldId} (custom field)`,
        fields: customField.fields,
        custom: true,
        stub: false,
      });
    }
  }
  for (const stub of stubTargets(model)) {
    pushBox({
      key: stub,
      title: stub,
      subtitle: "not included",
      fields: [],
      custom: false,
      stub: true,
    });
  }

  const columns = assignColumns(
    model,
    boxes.map((box) => box.key),
  );
  const columnY = new Map<number, number>();
  for (const box of boxes) {
    const column = columns.get(box.key) ?? 0;
    box.x = 40 + column * (BOX_WIDTH + BOX_GAP_X);
    box.y = columnY.get(column) ?? 40;
    columnY.set(column, box.y + box.height + BOX_GAP_Y);
    let fieldY = box.y + HEADER_HEIGHT;
    for (const field of box.fields) {
      box.fieldY.set(field.fieldId, fieldY + ROW_HEIGHT / 2);
      fieldY += fieldRowHeight(field);
    }
  }

  const byKey = new Map(boxes.map((box) => [box.key, box]));
  const width = Math.max(...boxes.map((box) => box.x + box.width), 0) + 40;
  const height = Math.max(...boxes.map((box) => box.y + box.height), 0) + 40;

  const edges: string[] = [];
  for (const relation of model.relations) {
    const from = byKey.get(relation.from);
    const to = byKey.get(relation.to);
    if (!from || !to) {
      continue;
    }
    const startY = from.fieldY.get(relation.fieldId) ?? from.y + HEADER_HEIGHT / 2;
    const endY = to.y + HEADER_HEIGHT / 2;
    const forward = to.x >= from.x + from.width;
    const startX = forward ? from.x + from.width : from.x;
    const endX = forward ? to.x : to.x + to.width;
    const bend = Math.max(60, Math.abs(endX - startX) / 2);
    const startControlX = forward ? startX + bend : startX - bend;
    const endControlX = forward ? endX - bend : endX + bend;
    edges.push(
      `<path d="M${startX},${startY} C${startControlX},${startY} ${endControlX},${endY} ${endX},${endY}" class="edge"/>` +
        `<circle cx="${endX}" cy="${endY}" r="4" class="dot"/>`,
    );
  }

  const boxHtml = boxes
    .map((box) => {
      const rows = box.fields
        .map((field) => {
          const badges = [
            field.required ? '<span class="badge req">required</span>' : "",
            field.isUnique ? '<span class="badge uniq">unique</span>' : "",
          ].join("");
          const ref = field.referencedApiEndpoint
            ? ` -&gt; ${escapeHtml(field.referencedApiEndpoint)}`
            : field.customFieldId
              ? ` -&gt; ${escapeHtml(field.customFieldId)}`
              : "";
          const select =
            field.selectValues.length > 0
              ? `<div class="select">${escapeHtml(field.selectValues.join(" / "))}</div>`
              : "";
          return (
            `<div class="row" style="min-height:${fieldRowHeight(field)}px">` +
            `<span class="fid">${escapeHtml(field.fieldId)}</span>` +
            `<span class="fname">${escapeHtml(field.name)}</span>` +
            `<span class="kind">${escapeHtml(field.kind)}${ref}</span>${badges}${select}</div>`
          );
        })
        .join("");
      const classes = ["box", box.custom ? "custom" : "", box.stub ? "stub" : ""]
        .filter(Boolean)
        .join(" ");
      return (
        `<div class="${classes}" style="left:${box.x}px;top:${box.y}px;width:${box.width}px;height:${box.height}px">` +
        `<div class="head">${escapeHtml(box.title)} <span class="ep">${escapeHtml(box.subtitle)}</span></div>${rows}</div>`
      );
    })
    .join("\n");

  const title = options.serviceDomain
    ? `${options.serviceDomain} API schema`
    : "microCMS API schema";

  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>${escapeHtml(title)}</title>
<style>
body{font-family:-apple-system,"Hiragino Sans",sans-serif;background:#faf9f7;color:#222;margin:0}
h1{font-size:18px;margin:24px 0 4px 40px}
.sub{margin:0 0 8px 40px;color:#666;font-size:13px}
.wrap{position:relative}
.box{position:absolute;background:#fff;border:1px solid #ddd;border-radius:10px;box-shadow:0 1px 4px rgba(0,0,0,.06);overflow:hidden}
.box.custom{border-style:dashed}
.box.stub{opacity:.55}
.head{height:${HEADER_HEIGHT}px;line-height:${HEADER_HEIGHT}px;padding:0 14px;font-weight:700;background:#f3f1ec;border-bottom:1px solid #e5e2da;white-space:nowrap;overflow:hidden}
.ep{color:#888;font-weight:400;font-size:12px;margin-left:6px}
.row{padding:3px 14px;font-size:13px;line-height:${ROW_HEIGHT - 6}px;border-bottom:1px solid #f3f1ec;box-sizing:border-box}
.fid{font-family:ui-monospace,monospace;font-weight:600;margin-right:8px}
.fname{color:#555;margin-right:8px}
.kind{color:#888;font-size:12px}
.badge{font-size:11px;border-radius:4px;padding:0 4px;margin-left:6px}
.req{color:#c0392b;border:1px solid #e6b0aa}
.uniq{color:#7d6608;border:1px solid #f0d27a}
.select{color:#888;font-size:12px;line-height:16px}
.edge{fill:none;stroke:#b09a6a;stroke-width:1.6}
.dot{fill:#b09a6a}
svg{position:absolute;left:0;top:0}
</style>
</head>
<body>
<h1>${escapeHtml(title)}</h1>
<p class="sub">Generated by mcms-cli from the Management API schema. Lines are relation fields.</p>
<div class="wrap" style="width:${width}px;height:${height}px">
<svg width="${width}" height="${height}">${edges.join("")}</svg>
${boxHtml}
</div>
</body>
</html>
`;
}
