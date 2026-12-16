import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { runCli } from "../helpers/run-cli.js";

// p1 = [A, B], p2 = [A], p3 = [B]; the news schema cannot be read
// (403), so whether news references A stays unknown instead of zero.
function mockStorePath(): string {
  const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-references-"));
  const path = join(workDir, "mock-content-store.json");
  writeFileSync(
    path,
    JSON.stringify({
      nextId: 10,
      endpoints: {
        categories: { A: { name: "A" }, B: { name: "B" } },
        posts: {
          p1: { categories: [{ id: "A" }, { id: "B" }] },
          p2: { categories: [{ id: "A" }] },
          p3: { categories: [{ id: "B" }] },
        },
        news: { n1: { categories: [{ id: "A" }] } },
      },
      schemas: {
        categories: { apiFields: [{ fieldId: "name", kind: "text" }] },
        posts: {
          apiFields: [
            { fieldId: "categories", kind: "relationList", referencedApiEndpoint: "categories" },
          ],
        },
        news: { __mockErrorStatus: 403 },
      },
    }),
    "utf8",
  );
  return path;
}

function env(path: string) {
  return {
    MICROCMS_SERVICE_DOMAIN: "mock",
    MICROCMS_API_KEY: "test-key",
    MICROCMS_CONTENT_MOCK_FILE: path,
  };
}

describe("content references and merge-plan", () => {
  it("reverse-looks-up category A and keeps news unknown", () => {
    const result = runCli(
      ["content", "references", "categories", "A", "--json"],
      env(mockStorePath()),
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.ok).toBe(true);
    expect(body.data.operation).toBe("content.references");
    expect(body.data.target).toEqual({ endpoint: "categories", contentId: "A" });
    expect(body.data.summary).toEqual({
      referencingContents: 2,
      referencePlaces: 2,
      unknownEndpoints: 1,
    });
    expect(body.data.references.map((item: { contentId: string }) => item.contentId)).toEqual([
      "p1",
      "p2",
    ]);
    expect(body.data.scope).toMatchObject({
      candidateEndpoints: ["posts"],
      scannedEndpoints: ["posts"],
      recordsScanned: 3,
      publishedOnly: true,
      complete: false,
    });
    expect(body.data.unknownEndpoints[0].endpoint).toBe("news");
  });

  it("simulates merging A into B without writing", () => {
    const path = mockStorePath();
    const result = runCli(
      ["content", "merge-plan", "categories", "--from", "A", "--to", "B", "--json"],
      env(path),
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.operation).toBe("content.merge-plan");
    expect(body.data.summary).toMatchObject({
      scannedContents: 3,
      changedContents: 2,
      duplicatesRemoved: 1,
      remainingSourceContents: 0,
      targetContentsBefore: 2,
      targetContentsAfter: 3,
      unknownEndpoints: 1,
    });
    const p1 = body.data.contents.find((item: { contentId: string }) => item.contentId === "p1");
    expect(p1.fields[0]).toMatchObject({ before: ["A", "B"], after: ["B"] });
  });

  it("reflects --exclude in the plan", () => {
    const result = runCli(
      [
        "content",
        "merge-plan",
        "categories",
        "--from",
        "A",
        "--to",
        "B",
        "--exclude",
        "p1",
        "--json",
      ],
      env(mockStorePath()),
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.summary).toMatchObject({
      changedContents: 1,
      remainingSourceContents: 1,
    });
    expect(body.data.excluded).toEqual(["p1"]);
  });

  it("rejects merging a content into itself", () => {
    const result = runCli(
      ["content", "merge-plan", "categories", "--from", "A", "--to", "A", "--json"],
      env(mockStorePath()),
    );
    expect(result.code).not.toBe(0);
  });
});
