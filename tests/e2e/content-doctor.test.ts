import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { runCli } from "../helpers/run-cli.js";

function writeJson(path: string, value: unknown): void {
  writeFileSync(path, JSON.stringify(value), "utf8");
}

const RECORDS = {
  a: {
    title: "first",
    summary: "",
    status: ["draft"],
    createdAt: "2026-11-01T00:00:00.000Z",
    updatedAt: "2026-11-01T00:00:00.000Z",
  },
  b: {
    title: "",
    summary: "ok",
    status: ["sent"],
    createdAt: "2026-11-10T00:00:00.000Z",
    updatedAt: "2026-11-10T00:00:00.000Z",
  },
};

const RULES = {
  endpoints: {
    feedback: {
      requireFields: ["summary"],
      stale: [{ field: "status", equals: "draft", days: 7, since: "createdAt" }],
    },
  },
};

describe("content doctor", () => {
  it("reports schema-derived and rules findings", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-doctor-"));
    const mockStorePath = join(workDir, "mock-content-store.json");
    const rulesPath = join(workDir, "rules.json");
    writeJson(mockStorePath, {
      nextId: 3,
      endpoints: { feedback: RECORDS },
      schemas: {
        feedback: {
          apiFields: [
            { fieldId: "title", kind: "text", required: true },
            { fieldId: "summary", kind: "textArea", required: false },
            {
              fieldId: "status",
              kind: "select",
              required: true,
              selectItems: [
                { id: "opt0", value: "draft" },
                { id: "opt1", value: "sent" },
              ],
            },
          ],
        },
      },
    });
    writeJson(rulesPath, RULES);

    const result = runCli(["content", "doctor", "feedback", "--rules", rulesPath, "--json"], {
      MICROCMS_SERVICE_DOMAIN: "mock",
      MICROCMS_API_KEY: "mock-key",
      MICROCMS_CONTENT_MOCK_FILE: mockStorePath,
    });

    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.ok).toBe(true);
    expect(body.data.operation).toBe("content.doctor");
    const checks = body.data.endpoints[0].findings.map(
      (finding: { check: string }) => finding.check,
    );
    expect(checks).toContain("required-empty");
    expect(checks).toContain("rule-required-empty");
  });

  it("keeps running rules checks when the schema cannot be fetched", () => {
    const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-doctor-403-"));
    const mockStorePath = join(workDir, "mock-content-store.json");
    const rulesPath = join(workDir, "rules.json");
    writeJson(mockStorePath, {
      nextId: 3,
      endpoints: { feedback: RECORDS },
      schemas: {
        feedback: { __mockErrorStatus: 403 },
      },
    });
    writeJson(rulesPath, RULES);

    const result = runCli(["content", "doctor", "feedback", "--rules", rulesPath, "--json"], {
      MICROCMS_SERVICE_DOMAIN: "mock",
      MICROCMS_API_KEY: "mock-key",
      MICROCMS_CONTENT_MOCK_FILE: mockStorePath,
    });

    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.ok).toBe(true);
    expect(body.data.warnings.join("\n")).toContain("schema-derived checks were skipped");
    const checks = body.data.endpoints[0].findings.map(
      (finding: { check: string }) => finding.check,
    );
    expect(checks).not.toContain("required-empty");
    expect(checks).toContain("rule-required-empty");
  });
});
