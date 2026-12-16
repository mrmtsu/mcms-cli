import { mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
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
          p1: { title: "First post", body: "secret body", categories: [{ id: "A" }, { id: "B" }] },
          p2: { categories: [{ id: "A" }] },
          p3: { categories: [{ id: "B" }] },
        },
        news: { n1: { categories: [{ id: "A" }] } },
      },
      schemas: {
        categories: { apiFields: [{ fieldId: "name", kind: "text" }] },
        posts: {
          apiFields: [
            { fieldId: "title", kind: "text" },
            { fieldId: "body", kind: "richEditor" },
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

// p1 = [A, C], p2 = [A], p3 = [B]: C is neither the merge source nor
// the target, so its label can only come through the entities dictionary.
function mockStoreWithThirdCategoryPath(): string {
  const workDir = mkdtempSync(join(tmpdir(), "microcms-cli-references-"));
  const path = join(workDir, "mock-content-store.json");
  writeFileSync(
    path,
    JSON.stringify({
      nextId: 10,
      endpoints: {
        categories: {
          A: { name: "Category A" },
          B: { name: "Category B" },
          C: { name: "Category C" },
        },
        posts: {
          p1: { title: "First post", categories: [{ id: "A" }, { id: "C" }] },
          p2: { categories: [{ id: "A" }] },
          p3: { categories: [{ id: "B" }] },
        },
        news: { n1: { categories: [{ id: "A" }] } },
      },
      schemas: {
        categories: { apiFields: [{ fieldId: "name", kind: "text" }] },
        posts: {
          apiFields: [
            { fieldId: "title", kind: "text" },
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
    expect(body.data.target).toEqual({
      endpoint: "categories",
      contentId: "A",
      displayName: "A",
      displayNameStatus: "resolved",
    });
    expect(body.data.summary).toEqual({
      referencingContents: 2,
      referencePlaces: 2,
      unknownEndpoints: 1,
    });
    expect(body.data.references.map((item: { contentId: string }) => item.contentId)).toEqual([
      "p1",
      "p2",
    ]);
    // p1 has a title, p2 does not: checked, so the name is null.
    expect(
      body.data.references.map((item: { displayName: string | null }) => item.displayName),
    ).toEqual(["First post", null]);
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
    expect(body.data.target).toEqual({
      endpoint: "categories",
      from: "A",
      to: "B",
      fromDisplayName: "A",
      fromDisplayNameStatus: "resolved",
      toDisplayName: "B",
      toDisplayNameStatus: "resolved",
    });
    expect(p1.displayName).toBe("First post");
    const p3 = body.data.contents.find((item: { contentId: string }) => item.contentId === "p3");
    expect(p3.displayName).toBeNull();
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

  it("saves a snapshot and reproduces the live analysis offline", () => {
    const path = mockStorePath();
    const dir = mkdtempSync(join(tmpdir(), "microcms-cli-snapshot-"));
    const snapshotPath = join(dir, "snapshot.json");

    const liveReferences = JSON.parse(
      runCli(["content", "references", "categories", "A", "--json"], env(path)).stdout,
    ).data;
    const livePlan = JSON.parse(
      runCli(
        ["content", "merge-plan", "categories", "--from", "A", "--to", "B", "--json"],
        env(path),
      ).stdout,
    ).data;
    expect(liveReferences.source).toEqual({ kind: "live" });

    const saved = runCli(["content", "snapshot", "--out", snapshotPath, "--json"], env(path));
    expect(saved.code).toBe(0);
    const savedBody = JSON.parse(saved.stdout);
    expect(savedBody.data.operation).toBe("content.snapshot");
    expect(savedBody.data.summary).toEqual({ endpoints: 3, records: 5, unknownEndpoints: 1 });
    expect(savedBody.data.scope).toMatchObject({
      publishedOnly: true,
      full: false,
      complete: false,
      endpoints: [
        { endpoint: "categories", recordCount: 2 },
        { endpoint: "news", recordCount: null },
        { endpoint: "posts", recordCount: 3 },
      ],
      unknownEndpoints: [{ endpoint: "news" }],
    });

    const snapshot = JSON.parse(readFileSync(snapshotPath, "utf8"));
    expect(snapshot.version).toBe("content-snapshot/v1");
    expect(snapshot.serviceDomain).toBe("mock");
    expect(snapshot.pulledAt).toBe(savedBody.data.pulledAt);
    // Reduced by default: label and reference ids, no body.
    expect(readFileSync(snapshotPath, "utf8")).not.toContain("secret body");
    const posts = snapshot.contents.find(
      (entry: { endpoint: string }) => entry.endpoint === "posts",
    );
    expect(posts.records[0]).toEqual({
      id: "p1",
      title: "First post",
      categories: [{ id: "A" }, { id: "B" }],
    });
    if (process.platform !== "win32") {
      expect(statSync(snapshotPath).mode & 0o777).toBe(0o600);
    }

    // Offline: no service domain, no API key, no mock store.
    const offline = {
      MICROCMS_SERVICE_DOMAIN: "",
      MICROCMS_API_KEY: "",
      MICROCMS_CONTENT_MOCK_FILE: join(dir, "missing.json"),
    };
    const referencesResult = runCli(
      ["content", "references", "categories", "A", "--snapshot", snapshotPath, "--json"],
      offline,
    );
    expect(referencesResult.code).toBe(0);
    const references = JSON.parse(referencesResult.stdout).data;
    expect(references.summary).toEqual(liveReferences.summary);
    expect(references.references).toEqual(liveReferences.references);
    expect(references.scope).toEqual(liveReferences.scope);
    expect(references.unknownEndpoints).toEqual(liveReferences.unknownEndpoints);
    expect(references.target).toEqual(liveReferences.target);
    expect(references.serviceDomain).toBe("mock");
    expect(references.checkedAt).toBe(snapshot.pulledAt);
    expect(references.source).toEqual({
      kind: "snapshot",
      path: snapshotPath,
      pulledAt: snapshot.pulledAt,
      full: false,
    });
    expect(references.warnings[0]).toContain("snapshot pulled at");
    expect(references.warnings.slice(1)).toEqual(liveReferences.warnings);

    const planResult = runCli(
      [
        "content",
        "merge-plan",
        "categories",
        "--from",
        "A",
        "--to",
        "B",
        "--snapshot",
        snapshotPath,
        "--json",
      ],
      offline,
    );
    expect(planResult.code).toBe(0);
    const plan = JSON.parse(planResult.stdout).data;
    expect(plan.summary).toEqual(livePlan.summary);
    expect(plan.contents).toEqual(livePlan.contents);
    expect(plan.target).toEqual(livePlan.target);
    expect(plan.scope).toEqual(livePlan.scope);
    expect(plan.unknownEndpoints).toEqual(livePlan.unknownEndpoints);
    expect(plan.checkedAt).toBe(snapshot.pulledAt);
  });

  it("stores full records with --full and limits capture with --endpoints", () => {
    const dir = mkdtempSync(join(tmpdir(), "microcms-cli-snapshot-"));
    const fullPath = join(dir, "full.json");
    const saved = runCli(
      ["content", "snapshot", "--out", fullPath, "--full", "--json"],
      env(mockStorePath()),
    );
    expect(saved.code).toBe(0);
    expect(JSON.parse(saved.stdout).data.scope.full).toBe(true);
    expect(readFileSync(fullPath, "utf8")).toContain("secret body");

    const limitedPath = join(dir, "limited.json");
    const limited = runCli(
      ["content", "snapshot", "--out", limitedPath, "--endpoints", "posts,categories", "--json"],
      env(mockStorePath()),
    );
    expect(limited.code).toBe(0);
    expect(JSON.parse(limited.stdout).data.scope).toMatchObject({
      complete: true,
      unknownEndpoints: [],
    });
    const references = runCli(
      ["content", "references", "categories", "A", "--snapshot", limitedPath, "--json"],
      { MICROCMS_SERVICE_DOMAIN: "", MICROCMS_API_KEY: "" },
    );
    expect(references.code).toBe(0);
    expect(JSON.parse(references.stdout).data.summary).toEqual({
      referencingContents: 2,
      referencePlaces: 2,
      unknownEndpoints: 0,
    });

    const outside = runCli(
      [
        "content",
        "references",
        "categories",
        "A",
        "--snapshot",
        limitedPath,
        "--endpoints",
        "news",
        "--json",
      ],
      { MICROCMS_SERVICE_DOMAIN: "", MICROCMS_API_KEY: "" },
    );
    expect(outside.code).toBe(2);
    expect(JSON.parse(outside.stderr).error.message).toContain("is not in snapshot");
  });

  it("rejects broken and unsupported snapshot files", () => {
    const dir = mkdtempSync(join(tmpdir(), "microcms-cli-snapshot-"));
    const brokenPath = join(dir, "broken.json");
    writeFileSync(brokenPath, '{"version":"content-snapshot/v1"}', "utf8");
    const broken = runCli(
      ["content", "references", "categories", "A", "--snapshot", brokenPath, "--json"],
      { MICROCMS_SERVICE_DOMAIN: "", MICROCMS_API_KEY: "" },
    );
    expect(broken.code).toBe(2);
    expect(JSON.parse(broken.stderr).error.message).toContain("Invalid content snapshot");

    const futurePath = join(dir, "future.json");
    writeFileSync(futurePath, '{"version":"content-snapshot/v99"}', "utf8");
    const future = runCli(
      [
        "content",
        "merge-plan",
        "categories",
        "--from",
        "A",
        "--to",
        "B",
        "--snapshot",
        futurePath,
        "--json",
      ],
      { MICROCMS_SERVICE_DOMAIN: "", MICROCMS_API_KEY: "" },
    );
    expect(future.code).toBe(2);
    expect(JSON.parse(future.stderr).error.message).toContain(
      "Unsupported content snapshot version",
    );

    const missingOut = runCli(["content", "snapshot", "--json"], env(mockStorePath()));
    expect(missingOut.code).not.toBe(0);
  });

  it("reports a missing target as not-found, not as an empty name", () => {
    const result = runCli(
      ["content", "references", "categories", "ZZZ", "--json"],
      env(mockStorePath()),
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.target).toEqual({
      endpoint: "categories",
      contentId: "ZZZ",
      displayName: null,
      displayNameStatus: "not-found",
    });
    expect(body.data.summary).toMatchObject({ referencingContents: 0, referencePlaces: 0 });
    expect(body.data.warnings.join("\n")).toContain("was not found");
  });

  it("resolves the target name live even when --endpoints narrows the scan", () => {
    const result = runCli(
      ["content", "references", "categories", "A", "--endpoints", "posts", "--json"],
      env(mockStorePath()),
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.scope.scannedEndpoints).toEqual(["posts"]);
    expect(body.data.target).toMatchObject({
      displayName: "A",
      displayNameStatus: "resolved",
    });
  });

  it("keeps the target name unknown when the snapshot never captured its endpoint", () => {
    const dir = mkdtempSync(join(tmpdir(), "microcms-cli-snapshot-"));
    const snapshotPath = join(dir, "posts-only.json");
    const saved = runCli(
      ["content", "snapshot", "--out", snapshotPath, "--endpoints", "posts", "--json"],
      env(mockStorePath()),
    );
    expect(saved.code).toBe(0);

    const result = runCli(
      ["content", "references", "categories", "A", "--snapshot", snapshotPath, "--json"],
      { MICROCMS_SERVICE_DOMAIN: "", MICROCMS_API_KEY: "" },
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    // Referencing contents and their names are known; the target was
    // never captured, so its name is unknown rather than empty.
    expect(body.data.summary).toMatchObject({ referencingContents: 2, referencePlaces: 2 });
    expect(body.data.references[0].displayName).toBe("First post");
    expect(body.data.target).toEqual({
      endpoint: "categories",
      contentId: "A",
      displayName: null,
      displayNameStatus: "unknown",
    });
    expect(body.data.warnings.join("\n")).toContain("not in the snapshot scope");
  });

  it("lists the reference graph and keeps news unknown", () => {
    const result = runCli(["content", "graph", "--json"], env(mockStorePath()));
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.operation).toBe("content.graph");
    expect(body.data.source).toEqual({ kind: "live" });
    expect(body.data.scope).toEqual({
      endpoints: ["categories", "news", "posts"],
      scannedEndpoints: ["categories", "posts"],
      recordsScanned: 5,
      publishedOnly: true,
      complete: false,
    });
    expect(body.data.summary).toEqual({
      nodes: 5,
      edges: 4,
      referencedNodes: 2,
      unreferencedNodes: 3,
      missingTargets: 0,
      unscannedTargets: 0,
      unknownEndpoints: 1,
    });
    expect(body.data.endpointSummary).toEqual([
      {
        endpoint: "categories",
        nodes: 2,
        outgoingEdges: 0,
        incomingEdges: 4,
        unreferencedNodes: 0,
      },
      {
        endpoint: "news",
        nodes: null,
        outgoingEdges: null,
        incomingEdges: null,
        unreferencedNodes: null,
      },
      { endpoint: "posts", nodes: 3, outgoingEdges: 4, incomingEdges: 0, unreferencedNodes: 3 },
    ]);
    const a = body.data.nodes.find(
      (node: { endpoint: string; contentId: string }) =>
        node.endpoint === "categories" && node.contentId === "A",
    );
    expect(a).toMatchObject({ displayName: "A", incomingEdges: 2, referencingContents: 2 });
    expect(body.data.edges[0]).toEqual({
      fromEndpoint: "posts",
      fromContentId: "p1",
      fromDisplayName: "First post",
      fieldPath: "categories",
      index: 0,
      multiple: true,
      toEndpoint: "categories",
      toContentId: "A",
      toDisplayName: "A",
      toDisplayNameStatus: "resolved",
    });
    expect(body.data.unknownEndpoints[0].endpoint).toBe("news");
  });

  it("reproduces the graph offline from a snapshot", () => {
    const path = mockStorePath();
    const dir = mkdtempSync(join(tmpdir(), "microcms-cli-graph-"));
    const snapshotPath = join(dir, "snapshot.json");
    const live = JSON.parse(runCli(["content", "graph", "--json"], env(path)).stdout).data;
    const saved = runCli(["content", "snapshot", "--out", snapshotPath, "--json"], env(path));
    expect(saved.code).toBe(0);

    const result = runCli(["content", "graph", "--snapshot", snapshotPath, "--json"], {
      MICROCMS_SERVICE_DOMAIN: "",
      MICROCMS_API_KEY: "",
    });
    expect(result.code).toBe(0);
    const offline = JSON.parse(result.stdout).data;
    expect(offline.nodes).toEqual(live.nodes);
    expect(offline.edges).toEqual(live.edges);
    expect(offline.summary).toEqual(live.summary);
    expect(offline.endpointSummary).toEqual(live.endpointSummary);
    expect(offline.scope).toEqual(live.scope);
    expect(offline.unknownEndpoints).toEqual(live.unknownEndpoints);
    expect(offline.source.kind).toBe("snapshot");
    expect(offline.checkedAt).toBe(offline.source.pulledAt);
  });

  it("narrows the graph with --endpoints and leaves outside targets unknown", () => {
    const result = runCli(
      ["content", "graph", "--endpoints", "posts", "--json"],
      env(mockStorePath()),
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.scope).toMatchObject({
      endpoints: ["posts"],
      scannedEndpoints: ["posts"],
      recordsScanned: 3,
      complete: true,
    });
    expect(body.data.summary).toMatchObject({
      nodes: 3,
      edges: 4,
      unscannedTargets: 2,
      missingTargets: 0,
      unknownEndpoints: 0,
    });
    // The mock relation values carry no expanded label, and categories
    // was not scanned, so the target names stay unknown.
    expect(
      body.data.edges.every(
        (edge: { toDisplayName: string | null; toDisplayNameStatus: string }) =>
          edge.toDisplayName === null && edge.toDisplayNameStatus === "unknown",
      ),
    ).toBe(true);
    expect(body.data.warnings.join("\n")).toContain("limited to the endpoints in scope");
  });

  it("labels every before/after id through entities, including other categories", () => {
    const result = runCli(
      ["content", "merge-plan", "categories", "--from", "A", "--to", "B", "--json"],
      env(mockStoreWithThirdCategoryPath()),
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.filter).toEqual({ onlyChanged: false, returnedContents: 3 });
    expect(body.data.entities).toEqual({
      categories: {
        A: { displayName: "Category A", displayNameStatus: "resolved" },
        B: { displayName: "Category B", displayNameStatus: "resolved" },
        C: { displayName: "Category C", displayNameStatus: "resolved" },
      },
    });
    const p1 = body.data.contents.find((item: { contentId: string }) => item.contentId === "p1");
    expect(p1.fields[0]).toMatchObject({ before: ["A", "C"], after: ["B", "C"] });
  });

  it("narrows contents with --only-changed and keeps the whole summary", () => {
    const path = mockStoreWithThirdCategoryPath();
    const result = runCli(
      [
        "content",
        "merge-plan",
        "categories",
        "--from",
        "A",
        "--to",
        "B",
        "--only-changed",
        "--json",
      ],
      env(path),
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.contents.map((item: { contentId: string }) => item.contentId)).toEqual([
      "p1",
      "p2",
    ]);
    expect(body.data.filter).toEqual({ onlyChanged: true, returnedContents: 2 });
    // The summary still describes the whole plan, including p3.
    expect(body.data.summary).toMatchObject({
      scannedContents: 3,
      changedContents: 2,
      targetContentsBefore: 1,
      targetContentsAfter: 3,
      unknownEndpoints: 1,
    });
    expect(Object.keys(body.data.entities.categories)).toEqual(["A", "B", "C"]);

    // Combined with --exclude: p1 stays, so only p2 is returned.
    const excluded = runCli(
      [
        "content",
        "merge-plan",
        "categories",
        "--from",
        "A",
        "--to",
        "B",
        "--only-changed",
        "--exclude",
        "posts:p1",
        "--endpoints",
        "posts",
        "--json",
      ],
      env(path),
    );
    expect(excluded.code).toBe(0);
    const excludedBody = JSON.parse(excluded.stdout);
    expect(excludedBody.data.contents.map((item: { contentId: string }) => item.contentId)).toEqual(
      ["p2"],
    );
    expect(excludedBody.data.filter).toEqual({ onlyChanged: true, returnedContents: 1 });
    expect(excludedBody.data.summary).toMatchObject({
      changedContents: 1,
      remainingSourceContents: 1,
      unknownEndpoints: 0,
    });
    expect(excludedBody.data.scope.scannedEndpoints).toEqual(["posts"]);
  });

  it("reproduces --only-changed and entities offline from a snapshot", () => {
    const path = mockStoreWithThirdCategoryPath();
    const dir = mkdtempSync(join(tmpdir(), "microcms-cli-snapshot-"));
    const snapshotPath = join(dir, "snapshot.json");
    const args = [
      "content",
      "merge-plan",
      "categories",
      "--from",
      "A",
      "--to",
      "B",
      "--only-changed",
      "--json",
    ];
    const live = JSON.parse(runCli(args, env(path)).stdout).data;
    const saved = runCli(["content", "snapshot", "--out", snapshotPath, "--json"], env(path));
    expect(saved.code).toBe(0);

    // Offline: no service domain, no API key, no mock store, so any
    // external request would fail instead of silently succeeding.
    const result = runCli([...args.slice(0, -1), "--snapshot", snapshotPath, "--json"], {
      MICROCMS_SERVICE_DOMAIN: "",
      MICROCMS_API_KEY: "",
      MICROCMS_CONTENT_MOCK_FILE: join(dir, "missing.json"),
    });
    expect(result.code).toBe(0);
    const offline = JSON.parse(result.stdout).data;
    expect(offline.contents).toEqual(live.contents);
    expect(offline.filter).toEqual(live.filter);
    expect(offline.entities).toEqual(live.entities);
    expect(offline.summary).toEqual(live.summary);
    expect(offline.source.kind).toBe("snapshot");
  });

  it("keeps entity names unknown when the snapshot never captured their endpoint", () => {
    const dir = mkdtempSync(join(tmpdir(), "microcms-cli-snapshot-"));
    const snapshotPath = join(dir, "posts-only.json");
    const saved = runCli(
      ["content", "snapshot", "--out", snapshotPath, "--endpoints", "posts", "--json"],
      env(mockStoreWithThirdCategoryPath()),
    );
    expect(saved.code).toBe(0);

    const result = runCli(
      [
        "content",
        "merge-plan",
        "categories",
        "--from",
        "A",
        "--to",
        "B",
        "--snapshot",
        snapshotPath,
        "--json",
      ],
      { MICROCMS_SERVICE_DOMAIN: "", MICROCMS_API_KEY: "" },
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout);
    expect(body.data.entities).toEqual({
      categories: {
        A: { displayName: null, displayNameStatus: "unknown" },
        B: { displayName: null, displayNameStatus: "unknown" },
        C: { displayName: null, displayNameStatus: "unknown" },
      },
    });
    expect(body.data.target.fromDisplayNameStatus).toBe("unknown");
  });

  it("diffs two snapshots offline and honours --exit-code", () => {
    const path = mockStorePath();
    const dir = mkdtempSync(join(tmpdir(), "microcms-cli-snapshot-diff-"));
    const beforePath = join(dir, "before.json");
    const afterPath = join(dir, "after.json");
    expect(runCli(["content", "snapshot", "--out", beforePath, "--json"], env(path)).code).toBe(0);

    // Edit the copy: rename A, drop p3, add p4 referencing B.
    const after = JSON.parse(readFileSync(beforePath, "utf8"));
    after.pulledAt = new Date(Date.parse(after.pulledAt) + 86_400_000).toISOString();
    const categories = after.contents.find(
      (entry: { endpoint: string }) => entry.endpoint === "categories",
    );
    categories.records[0].name = "Category A renamed";
    const posts = after.contents.find((entry: { endpoint: string }) => entry.endpoint === "posts");
    posts.records = posts.records.filter((record: { id: string }) => record.id !== "p3");
    posts.records.push({ id: "p4", title: "Fourth post", categories: [{ id: "B" }] });
    after.scope.endpoints.find(
      (entry: { endpoint: string }) => entry.endpoint === "posts",
    ).recordCount = posts.records.length;
    writeFileSync(afterPath, JSON.stringify(after), "utf8");

    const offline = { MICROCMS_SERVICE_DOMAIN: "", MICROCMS_API_KEY: "" };
    const same = runCli(
      ["content", "snapshot", "diff", beforePath, beforePath, "--exit-code", "--json"],
      offline,
    );
    expect(same.code).toBe(0);
    expect(JSON.parse(same.stdout).data.hasDiff).toBe(false);

    const result = runCli(
      ["content", "snapshot", "diff", beforePath, afterPath, "--json"],
      offline,
    );
    expect(result.code).toBe(0);
    const body = JSON.parse(result.stdout).data;
    expect(body.operation).toBe("content.snapshot.diff");
    expect(body.hasDiff).toBe(true);
    expect(body.before.path).toBe(beforePath);
    expect(body.after.scope.full).toBe(false);
    expect(body.comparedEndpoints).toEqual(["categories", "posts"]);
    expect(body.notComparedEndpoints).toEqual([
      {
        endpoint: "news",
        before: "unknown (schema: mock schema error)",
        after: "unknown (schema: mock schema error)",
      },
    ]);
    expect(body.addedContents).toEqual([
      { endpoint: "posts", contentId: "p4", displayName: "Fourth post" },
    ]);
    expect(body.removedContents).toEqual([
      { endpoint: "posts", contentId: "p3", displayName: null },
    ]);
    expect(body.renamedContents).toEqual([
      {
        endpoint: "categories",
        contentId: "A",
        beforeDisplayName: "A",
        afterDisplayName: "Category A renamed",
      },
    ]);
    expect(body.summary).toMatchObject({
      addedContents: 1,
      removedContents: 1,
      renamedContents: 1,
    });
    expect(body.warnings.join(" ")).toContain("not detected");

    const withExitCode = runCli(
      ["content", "snapshot", "diff", beforePath, afterPath, "--exit-code", "--json"],
      offline,
    );
    expect(withExitCode.code).toBe(1);
    expect(JSON.parse(withExitCode.stdout).data.hasDiff).toBe(true);
  });

  it("rejects merging a content into itself", () => {
    const result = runCli(
      ["content", "merge-plan", "categories", "--from", "A", "--to", "A", "--json"],
      env(mockStorePath()),
    );
    expect(result.code).not.toBe(0);
  });
});
