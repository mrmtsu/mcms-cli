import type { SchemaDiagramModel } from "./schema-diagram.js";

export type TuiFrameOptions = {
  width?: number;
  height?: number;
  serviceDomain?: string | null;
};

export function moveSelection(index: number, delta: number, count: number): number {
  if (count <= 0) return 0;
  return (((index + delta) % count) + count) % count;
}

function charWidth(char: string): number {
  const code = char.codePointAt(0) ?? 0;
  // East Asian wide / fullwidth ranges, approximated for terminal layout.
  return code >= 0x1100 &&
    (code <= 0x115f ||
      code === 0x2329 ||
      code === 0x232a ||
      (code >= 0x2e80 && code <= 0xa4cf) ||
      (code >= 0xac00 && code <= 0xd7a3) ||
      (code >= 0xf900 && code <= 0xfaff) ||
      (code >= 0xfe30 && code <= 0xfe6f) ||
      (code >= 0xff00 && code <= 0xff60) ||
      (code >= 0x20000 && code <= 0x3fffd))
    ? 2
    : 1;
}

export function displayWidth(text: string): number {
  return [...text].reduce((sum, char) => sum + charWidth(char), 0);
}

function truncate(text: string, width: number): string {
  if (displayWidth(text) <= width) return text;
  let out = "";
  let used = 0;
  for (const char of text) {
    const w = charWidth(char);
    if (used + w > width - 1) break;
    out += char;
    used += w;
  }
  return out + "…";
}

function pad(text: string, width: number): string {
  const clipped = truncate(text, width);
  return clipped + " ".repeat(Math.max(0, width - displayWidth(clipped)));
}

export function renderTuiFrame(
  model: SchemaDiagramModel,
  selected: number,
  options: TuiFrameOptions = {},
): string {
  const width = Math.max(60, options.width ?? 100);
  const height = Math.max(12, options.height ?? 32);
  const leftWidth = Math.min(36, Math.max(24, Math.floor(width * 0.36)));
  const rightWidth = width - leftWidth - 3;
  const bodyHeight = height - 4;

  const outgoing = new Map<string, number>();
  const incoming = new Map<string, number>();
  for (const relation of model.relations) {
    outgoing.set(relation.from, (outgoing.get(relation.from) ?? 0) + 1);
    incoming.set(relation.to, (incoming.get(relation.to) ?? 0) + 1);
  }

  const current = model.endpoints[selected];
  const start = Math.min(
    Math.max(0, selected - Math.floor(bodyHeight / 2)),
    Math.max(0, model.endpoints.length - bodyHeight),
  );
  const left: string[] = [];
  for (let i = start; i < Math.min(model.endpoints.length, start + bodyHeight); i++) {
    const api = model.endpoints[i];
    const marker = i === selected ? ">" : " ";
    left.push(
      `${marker} ${api.endpoint}  →${outgoing.get(api.endpoint) ?? 0} ←${incoming.get(api.endpoint) ?? 0}`,
    );
  }

  const right: string[] = [];
  if (current) {
    right.push(
      current.name === current.endpoint
        ? current.endpoint
        : `${current.name} (${current.endpoint})`,
    );
    right.push(`type: ${current.type ?? "-"}  fields: ${current.fields.length}`);
    right.push("");
    right.push("Fields");
    for (const field of current.fields) {
      right.push(
        `  ${field.fieldId}  ${field.kind}${field.required ? "  required" : ""}${
          field.referencedApiEndpoint ? `  → ${field.referencedApiEndpoint}` : ""
        }`,
      );
    }
    if (current.customFields.length > 0) {
      right.push("");
      right.push("Custom fields");
      for (const custom of current.customFields) {
        right.push(`  ${custom.fieldId} (${custom.name}): ${custom.fields.length} fields`);
      }
    }
    const out = model.relations.filter((r) => r.from === current.endpoint);
    const into = model.relations.filter((r) => r.to === current.endpoint);
    right.push("");
    right.push(`Outgoing (${out.length})`);
    for (const r of out) {
      right.push(
        `  ${r.fieldPath}${r.multiple ? "[]" : ""} → ${r.to}${r.required ? " (required)" : ""}`,
      );
    }
    if (out.length === 0) right.push("  (none)");
    right.push("");
    right.push(`Incoming (${into.length})`);
    for (const r of into) {
      right.push(
        `  ${r.from}.${r.fieldPath}${r.multiple ? "[]" : ""}${r.required ? " (required)" : ""}`,
      );
    }
    if (into.length === 0) right.push("  (none)");
  }

  const title = `microcms tui${options.serviceDomain ? ` — ${options.serviceDomain}` : ""}`;
  const summary = `${model.endpoints.length} APIs / ${model.relations.length} relations`;
  const lines = [pad(`${title}  ${summary}`, width), "─".repeat(width)];
  for (let i = 0; i < bodyHeight; i++) {
    lines.push(`${pad(left[i] ?? "", leftWidth)} │ ${pad(right[i] ?? "", rightWidth)}`);
  }
  lines.push("─".repeat(width));
  lines.push(pad("↑↓ / j k: 選択    q: 終了", width));
  return lines.join("\n");
}
