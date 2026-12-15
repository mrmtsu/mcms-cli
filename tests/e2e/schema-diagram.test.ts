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
  it("prints a Mermaid flowchart LR to stdout by default", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-schema-diagram-"));
    const { env } = buildMockStore(workDir, schemas);

    const result = runCli(["schema", "diagram"], env);

    expect(result.code).toBe(0);
    expect(result.stdout).toContain("flowchart LR");
    expect(result.stdout).toContain('api0 -->|"category"| api1');
    expect(result.stdout).toContain('api0 -->|"tags[]"| api2');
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
    expect(body.data.diagram).toContain("flowchart LR");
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
    expect(body.data.diagram).toContain('api1["categories (outside scope)"]');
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

describe("schema relations", () => {
  it("finds inbound paths from the whole service and separates source scope", () => {
    const { env } = buildMockStore(mkdtempSync(join(tmpdir(), "relations-")), schemas);
    const result = runCli(["schema", "relations", "categories", "--incoming", "--json"], env);
    expect(result.code).toBe(0);
    expect(JSON.parse(result.stdout)).toMatchObject({
      ok: true,
      data: {
        scope: { sources: ["blogs", "categories", "tags"] },
        relations: [{ from: "blogs", fieldPath: "category", to: "categories" }],
      },
    });
    const limited = runCli(
      ["schema", "relations", "categories", "--incoming", "--endpoints", "categories", "--json"],
      env,
    );
    expect(JSON.parse(limited.stdout)).toMatchObject({
      ok: true,
      data: { scope: { sources: ["categories"] }, relations: [] },
    });
  });
  it("reads a pull bundle offline, checks relation-only diffs and supports CI exit codes", () => {
    const dir = mkdtempSync(join(tmpdir(), "relations-"));
    const { env } = buildMockStore(dir, schemas);
    const path = join(dir, "base.json");
    const pull = runCli(["schema", "pull", "--out", path, "--json"], env);
    expect(JSON.parse(pull.stdout).ok).toBe(true);
    const offline = { MICROCMS_CONTENT_MOCK_FILE: join(dir, "missing.json") };
    const result = runCli(
      ["schema", "relations", "blogs", "--outgoing", "--schema", path],
      offline,
    );
    expect(result.code).toBe(0);
    expect(result.stdout).toContain("blogs.tags[] → tags");
    const args = [
      "schema",
      "diff",
      "--baseline",
      path,
      "--relations-only",
      "--exit-code",
      "--json",
    ];
    const equal = runCli(args, env);
    expect(equal.code).toBe(0);
    expect(JSON.parse(equal.stdout)).toMatchObject({ ok: true, data: { hasDiff: false } });
    const current = join(dir, "current.json");
    const bundle = JSON.parse(readFileSync(path, "utf8"));
    bundle.apis[0].api.apiFields[1].referencedApiEndpoint = "authors";
    writeFileSync(current, JSON.stringify(bundle));
    const diff = runCli([...args, "--schema", current], offline);
    expect(diff.code).toBe(1);
    expect(JSON.parse(diff.stdout)).toMatchObject({
      ok: true,
      data: { hasDiff: true, removed: [{ to: "categories" }], added: [{ to: "authors" }] },
    });
  });
  it("rejects ambiguous filters, missing endpoints and malformed bundles", () => {
    const dir = mkdtempSync(join(tmpdir(), "relations-"));
    const { env } = buildMockStore(dir, schemas);
    const path = join(dir, "invalid.json");
    writeFileSync(path, '{"apis":[{"endpoint":"blogs"}]}');
    for (const flags of [
      ["--incoming"],
      ["blogs", "--outgoing", "--incoming"],
      ["unknown"],
      ["--schema", path],
    ]) {
      const result = runCli(["schema", "relations", ...flags, "--json"], env);
      expect(result.code).toBe(2);
      expect(JSON.parse(result.stderr)).toMatchObject({
        ok: false,
        error: { code: "INVALID_INPUT" },
      });
    }
  });
});
