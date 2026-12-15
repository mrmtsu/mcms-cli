import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { runCli } from "../helpers/run-cli.js";

function buildMockStore(
  workDir: string,
  schemas: Record<string, unknown>,
): { env: NodeJS.ProcessEnv } {
  const mockStorePath = join(workDir, "mock-content-store.json");
  writeFileSync(
    mockStorePath,
    JSON.stringify({ nextId: 1, endpoints: {}, schemas }, null, 2),
    "utf8",
  );
  return {
    env: {
      MICROCMS_SERVICE_DOMAIN: "mock",
      MICROCMS_API_KEY: "mock-key",
      MICROCMS_CONTENT_MOCK_FILE: mockStorePath,
    },
  };
}

const schemas = {
  blogs: {
    endpoint: "blogs",
    apiFields: [
      { fieldId: "title", required: true, kind: "text", name: "Title" },
      {
        fieldId: "category",
        kind: "relation",
        name: "Category",
        referencedApiEndpoint: "categories",
      },
      {
        fieldId: "tags",
        kind: "relationList",
        name: "Tags",
        referencedApiEndpoint: "tags",
      },
    ],
    customFields: [],
  },
  categories: {
    endpoint: "categories",
    apiFields: [{ fieldId: "name", required: true, kind: "text", name: "Name" }],
    customFields: [],
  },
  tags: {
    endpoint: "tags",
    apiFields: [{ fieldId: "name", required: true, kind: "text", name: "Name" }],
    customFields: [],
  },
};

describe("schema diagram", () => {
  it("prints a Mermaid erDiagram to stdout by default", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-schema-diagram-"));
    const { env } = buildMockStore(workDir, schemas);

    const result = runCli(["schema", "diagram"], env);

    expect(result.code).toBe(0);
    expect(result.stdout).toContain("erDiagram");
    expect(result.stdout).toContain('blogs }o--o| categories : "category"');
    expect(result.stdout).toContain('blogs }o--o{ tags : "tags"');
  });

  it("returns the diagram in the JSON envelope with --json", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-schema-diagram-json-"));
    const { env } = buildMockStore(workDir, schemas);

    const result = runCli(["schema", "diagram", "--json"], env);

    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.ok).toBe(true);
    expect(body.data.format).toBe("mermaid");
    expect(body.data.endpointCount).toBe(3);
    expect(body.data.relationCount).toBe(2);
    expect(body.data.diagram).toContain("erDiagram");
  });

  it("writes a standalone HTML file with --format html --out", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-schema-diagram-html-"));
    const { env } = buildMockStore(workDir, schemas);
    const outPath = join(workDir, "schema.html");

    const result = runCli(
      ["schema", "diagram", "--format", "html", "--out", outPath, "--json"],
      env,
    );

    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.out).toBe(outPath);
    expect(body.data.format).toBe("html");
    expect(existsSync(outPath)).toBe(true);
    const html = readFileSync(outPath, "utf8");
    expect(html).toContain("<!DOCTYPE html>");
    expect(html).toContain("blogs");
    expect(html).toContain('class="edge"');
  });

  it("limits the diagram to --endpoints and stubs referenced endpoints", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-schema-diagram-endpoints-"));
    const { env } = buildMockStore(workDir, schemas);

    const result = runCli(["schema", "diagram", "--endpoints", "blogs", "--json"], env);

    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.endpoints).toEqual(["blogs"]);
    expect(body.data.diagram).toContain('categories["categories"]');
  });

  it("rejects unknown --format value", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-schema-diagram-format-"));
    const { env } = buildMockStore(workDir, schemas);

    const result = runCli(["schema", "diagram", "--format", "png", "--json"], env);

    expect(result.code).toBe(2);
    const body = JSON.parse(result.stderr);
    expect(body.ok).toBe(false);
    expect(body.error.code).toBe("INVALID_INPUT");
    expect(body.error.message).toContain("png");
  });

  it("explains Management API access when a schema cannot be fetched", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-schema-diagram-forbidden-"));
    const { env } = buildMockStore(workDir, {
      blogs: { __mockErrorStatus: 403 },
    });

    const result = runCli(["schema", "diagram", "--json"], env);

    expect(result.code).not.toBe(0);
    const body = JSON.parse(result.stderr);
    expect(body.ok).toBe(false);
    expect(body.error.message).toContain('Could not fetch the schema for "blogs"');
    expect(body.error.message).toContain("Management API access");
  });
});
