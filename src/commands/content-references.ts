import { chmod, mkdir, writeFile } from "node:fs/promises";
import { dirname } from "node:path";
import type { Command } from "commander";
import { getApiInfo, listApis, listContent } from "../core/client.js";
import type { RuntimeContext } from "../core/context.js";
import {
  buildReferenceIndex,
  collectReferencesFromIndex,
  planMergeFromIndex,
  type ReferenceIndex,
  type ScannedEndpoint,
} from "../core/content-references.js";
import {
  buildContentSnapshot,
  parseContentSnapshot,
  type ContentSnapshot,
  type SnapshotEndpointInput,
} from "../core/content-snapshot.js";
import { CliError } from "../core/errors.js";
import { EXIT_CODE } from "../core/exit-codes.js";
import { readJsonFile } from "../core/io.js";
import { printSuccess } from "../core/output.js";
import { extractApiEntries } from "../core/schema.js";
import { buildSchemaDiagramModel, type DiagramRelation } from "../core/schema-diagram.js";
import { withCommandContext } from "./utils.js";

type ReferencesOptions = { endpoints?: string; snapshot?: string };
type MergePlanOptions = {
  from: string;
  to: string;
  exclude?: string;
  endpoints?: string;
  snapshot?: string;
};
type SnapshotOptions = { endpoints?: string; out: string; full?: boolean };

type UnknownEndpoint = { endpoint: string; reason: string };

/**
 * Everything one analysis run needs, whether the data was just fetched or
 * read back from a snapshot: the reference index over the candidate
 * endpoints, the scope that was actually covered, and what stayed unknown.
 */
type ScanResult = {
  index: ReferenceIndex;
  candidateEndpoints: string[];
  scannedEndpoints: string[];
  unknownEndpoints: UnknownEndpoint[];
  recordsScanned: number;
  publishedOnly: boolean;
  serviceDomain: string | null;
  /** When the analyzed state was read from the service. */
  checkedAt: string;
  source: { kind: "live" } | { kind: "snapshot"; path: string; pulledAt: string; full: boolean };
  requestId: string | null;
  warnings: string[];
};

export function registerContentReferenceCommands(content: Command): void {
  content
    .command("snapshot")
    .requiredOption("--out <path>", "snapshot JSON file to write")
    .option("--endpoints <list>", "comma-separated endpoints to capture (default: all APIs)")
    .option(
      "--full",
      "store records as fetched, including bodies (default: id, label and reference values only)",
    )
    .description(
      "Save published contents and schemas to a snapshot file for offline reference analysis (read-only)",
    )
    .action(
      withCommandContext(async (ctx, options: SnapshotOptions) => {
        const { snapshot, requestId, warnings } = await captureSnapshot(ctx, options);
        await mkdir(dirname(options.out), { recursive: true });
        // A snapshot holds content data, so keep it readable by its owner
        // only. The mode covers new files; chmod also covers overwrites.
        await writeFile(options.out, JSON.stringify(snapshot, null, 2), {
          encoding: "utf8",
          mode: 0o600,
        });
        await chmod(options.out, 0o600).catch(() => undefined);
        const records = snapshot.scope.endpoints.reduce(
          (sum, entry) => sum + (entry.recordCount ?? 0),
          0,
        );
        printSuccess(
          ctx,
          {
            operation: "content.snapshot",
            out: options.out,
            version: snapshot.version,
            serviceDomain: snapshot.serviceDomain,
            pulledAt: snapshot.pulledAt,
            scope: {
              ...snapshot.scope,
              complete: snapshot.scope.unknownEndpoints.length === 0,
            },
            summary: {
              endpoints: snapshot.scope.endpoints.length,
              records,
              unknownEndpoints: snapshot.scope.unknownEndpoints.length,
            },
            warnings,
          },
          requestId,
        );
      }),
    );

  content
    .command("references")
    .argument("<endpoint>", "API endpoint of the referenced content")
    .argument("<contentId>", "Content ID to look up")
    .option("--endpoints <list>", "comma-separated endpoints to scan (default: all APIs)")
    .option("--snapshot <path>", "analyze a saved content snapshot instead of the live service")
    .description("List contents that reference one content, with field paths (read-only)")
    .action(
      withCommandContext(
        async (ctx, endpoint: string, contentId: string, options: ReferencesOptions) => {
          const scan = await scanForTarget(ctx, endpoint, options);
          const found = collectReferencesFromIndex(scan.index, new Set([contentId]), endpoint);
          const references = found.map(({ targetId: _targetId, ...occurrence }) => occurrence);
          const referencingContents = new Set(
            references.map((item) => `${item.endpoint}\n${item.contentId}`),
          ).size;
          printSuccess(
            ctx,
            {
              operation: "content.references",
              serviceDomain: scan.serviceDomain,
              checkedAt: scan.checkedAt,
              source: scan.source,
              target: { endpoint, contentId },
              scope: scopeOf(scan),
              summary: {
                referencingContents,
                referencePlaces: references.length,
                unknownEndpoints: scan.unknownEndpoints.length,
              },
              references,
              unknownEndpoints: scan.unknownEndpoints,
              warnings: scan.warnings,
            },
            scan.requestId,
          );
        },
      ),
    );

  content
    .command("merge-plan")
    .argument("<endpoint>", "API endpoint of the contents being merged")
    .requiredOption("--from <contentId>", "content id that would be merged away")
    .requiredOption("--to <contentId>", "content id that references would point to instead")
    .option(
      "--exclude <list>",
      "comma-separated referencing contents to leave unchanged, as endpoint:contentId (a bare content id matches every endpoint)",
    )
    .option("--endpoints <list>", "comma-separated endpoints to scan (default: all APIs)")
    .option("--snapshot <path>", "analyze a saved content snapshot instead of the live service")
    .description("Simulate merging one content into another without writing anything")
    .action(
      withCommandContext(async (ctx, endpoint: string, options: MergePlanOptions) => {
        if (options.from === options.to) {
          throw new CliError({
            code: "INVALID_INPUT",
            message: "--from and --to must be different content ids.",
            exitCode: EXIT_CODE.INVALID_INPUT,
          });
        }
        const excluded = parseCsv(options.exclude);
        const scan = await scanForTarget(ctx, endpoint, options);
        const plan = planMergeFromIndex(
          scan.index,
          options.from,
          options.to,
          new Set(excluded),
          endpoint,
        );
        for (const entry of excluded) {
          if (entry.includes(":")) continue;
          const endpoints = [
            ...new Set(
              plan.contents.filter((item) => item.contentId === entry).map((item) => item.endpoint),
            ),
          ];
          if (endpoints.length > 1) {
            scan.warnings.push(
              `--exclude "${entry}" has no endpoint and matched contents in ` +
                `${endpoints.join(", ")}. Use endpoint:contentId to exclude only one.`,
            );
          }
        }
        printSuccess(
          ctx,
          {
            operation: "content.merge-plan",
            serviceDomain: scan.serviceDomain,
            checkedAt: scan.checkedAt,
            source: scan.source,
            target: { endpoint, from: options.from, to: options.to },
            excluded,
            scope: scopeOf(scan),
            summary: { ...plan.summary, unknownEndpoints: scan.unknownEndpoints.length },
            contents: plan.contents,
            unknownEndpoints: scan.unknownEndpoints,
            warnings: scan.warnings,
          },
          scan.requestId,
        );
      }),
    );
}

function scopeOf(scan: ScanResult) {
  return {
    candidateEndpoints: scan.candidateEndpoints,
    scannedEndpoints: scan.scannedEndpoints,
    recordsScanned: scan.recordsScanned,
    publishedOnly: scan.publishedOnly,
    complete: scan.unknownEndpoints.length === 0,
  };
}

function parseCsv(value: string | undefined): string[] {
  return [
    ...new Set(
      (value ?? "")
        .split(",")
        .map((item) => item.trim())
        .filter((item) => item.length > 0),
    ),
  ];
}

const PUBLISHED_ONLY_WARNING =
  "Only published contents returned by the Content API were scanned. " +
  "References from drafts are not included.";

function unknownWarning(unknown: UnknownEndpoint): string {
  if (unknown.reason.startsWith("schema: ")) {
    const reason = unknown.reason.slice("schema: ".length);
    return (
      `Could not fetch the schema for "${unknown.endpoint}" (${reason}); ` +
      "whether it references the target is unknown."
    );
  }
  const reason = unknown.reason.startsWith("contents: ")
    ? unknown.reason.slice("contents: ".length)
    : unknown.reason;
  return `Could not scan "${unknown.endpoint}" (${reason}); references from it are unknown, not zero.`;
}

/**
 * Build the scan for one target endpoint from schemas, contents and the
 * endpoints that could not be read. Live fetching and snapshot reading
 * both end here, so the candidate selection, the unknown filtering and
 * the index are identical either way.
 *
 * An endpoint whose schema cannot be read stays unknown for every target:
 * whether it references the target cannot be decided. An endpoint whose
 * contents cannot be read is unknown only when its schema has a reference
 * field pointing at the target; otherwise a live scan would not have
 * fetched its contents at all.
 */
function buildScan(params: {
  apis: { endpoint: string; api: unknown }[];
  contents: Map<string, Record<string, unknown>[]>;
  unknownEndpoints: UnknownEndpoint[];
  targetEndpoint: string;
  publishedOnly: boolean;
  serviceDomain: string | null;
  checkedAt: string;
  source: ScanResult["source"];
  requestId: string | null;
  leadingWarnings?: string[];
}): ScanResult {
  const model = buildSchemaDiagramModel(params.apis);
  const relations: DiagramRelation[] = model.relations.filter(
    (relation) => relation.to === params.targetEndpoint,
  );
  const candidateEndpoints = [...new Set(relations.map((relation) => relation.from))].sort();
  const scanned: ScannedEndpoint[] = [];
  const scannedEndpoints: string[] = [];
  let recordsScanned = 0;
  for (const endpoint of candidateEndpoints) {
    const records = params.contents.get(endpoint);
    if (records === undefined) continue;
    scanned.push({ endpoint, records });
    scannedEndpoints.push(endpoint);
    recordsScanned += records.length;
  }
  const unknownEndpoints = params.unknownEndpoints
    .filter(
      (unknown) =>
        unknown.reason.startsWith("schema: ") || candidateEndpoints.includes(unknown.endpoint),
    )
    .sort((a, b) => a.endpoint.localeCompare(b.endpoint));
  const warnings = [...(params.leadingWarnings ?? [])];
  if (params.publishedOnly) warnings.push(PUBLISHED_ONLY_WARNING);
  warnings.push(...unknownEndpoints.map(unknownWarning));
  return {
    index: buildReferenceIndex(scanned, relations),
    candidateEndpoints,
    scannedEndpoints,
    unknownEndpoints,
    recordsScanned,
    publishedOnly: params.publishedOnly,
    serviceDomain: params.serviceDomain,
    checkedAt: params.checkedAt,
    source: params.source,
    requestId: params.requestId,
    warnings,
  };
}

async function scanForTarget(
  ctx: RuntimeContext,
  targetEndpoint: string,
  options: { endpoints?: string; snapshot?: string },
): Promise<ScanResult> {
  if (options.snapshot) {
    const snapshot = parseContentSnapshot(await readJsonFile(options.snapshot), options.snapshot);
    return scanFromSnapshot(snapshot, options.snapshot, targetEndpoint, options.endpoints);
  }
  return scanLive(ctx, targetEndpoint, options.endpoints);
}

function scanFromSnapshot(
  snapshot: ContentSnapshot,
  path: string,
  targetEndpoint: string,
  endpointsOption: string | undefined,
): ScanResult {
  const selected = parseCsv(endpointsOption);
  const scopeNames = snapshot.scope.endpoints.map((entry) => entry.endpoint);
  for (const endpoint of selected) {
    if (!scopeNames.includes(endpoint)) {
      throw new CliError({
        code: "INVALID_INPUT",
        message:
          `Endpoint "${endpoint}" is not in snapshot ${path}. ` +
          `Snapshot scope: ${scopeNames.join(", ")}.`,
        exitCode: EXIT_CODE.INVALID_INPUT,
      });
    }
  }
  const inScope = (endpoint: string) => selected.length === 0 || selected.includes(endpoint);
  return buildScan({
    apis: snapshot.apis.filter((entry) => inScope(entry.endpoint)),
    contents: new Map(
      snapshot.contents
        .filter((entry) => inScope(entry.endpoint))
        .map((entry) => [entry.endpoint, entry.records]),
    ),
    unknownEndpoints: snapshot.scope.unknownEndpoints.filter((entry) => inScope(entry.endpoint)),
    targetEndpoint,
    publishedOnly: snapshot.scope.publishedOnly,
    serviceDomain: snapshot.serviceDomain,
    // The analyzed state is the one captured at pulledAt, so checkedAt
    // states that moment rather than the time of this offline run.
    checkedAt: snapshot.pulledAt,
    source: { kind: "snapshot", path, pulledAt: snapshot.pulledAt, full: snapshot.scope.full },
    requestId: null,
    leadingWarnings: [
      `Analyzed the snapshot pulled at ${snapshot.pulledAt} (${path}); ` +
        "the live service may have changed since.",
    ],
  });
}

/**
 * Fetch every in-scope schema, keep the reference fields pointing at the
 * target endpoint, and scan the contents of endpoints that have such a
 * field. An endpoint whose schema or contents cannot be read is reported
 * as unknown: "not found" there does not mean "not referenced".
 */
async function scanLive(
  ctx: RuntimeContext,
  targetEndpoint: string,
  endpointsOption: string | undefined,
): Promise<ScanResult> {
  const discovered = await discoverEndpoints(ctx, endpointsOption);
  let requestId = discovered.requestId;
  const unknownEndpoints: UnknownEndpoint[] = [];
  const apis: { endpoint: string; api: unknown }[] = [];
  for (const endpoint of discovered.endpoints) {
    try {
      const info = await getApiInfo(ctx, endpoint);
      requestId = info.requestId ?? requestId;
      apis.push({ endpoint, api: info.data });
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      unknownEndpoints.push({ endpoint, reason: `schema: ${reason}` });
    }
  }

  const model = buildSchemaDiagramModel(apis);
  const candidateEndpoints = [
    ...new Set(
      model.relations
        .filter((relation) => relation.to === targetEndpoint)
        .map((relation) => relation.from),
    ),
  ].sort();

  const contents = new Map<string, Record<string, unknown>[]>();
  for (const endpoint of candidateEndpoints) {
    try {
      const fetched = await fetchAllContents(ctx, endpoint);
      requestId = fetched.requestId ?? requestId;
      contents.set(endpoint, fetched.records);
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      unknownEndpoints.push({ endpoint, reason: `contents: ${reason}` });
    }
  }

  return buildScan({
    apis,
    contents,
    unknownEndpoints,
    targetEndpoint,
    publishedOnly: true,
    serviceDomain: ctx.serviceDomain ?? null,
    checkedAt: new Date().toISOString(),
    source: { kind: "live" },
    requestId,
  });
}

/**
 * Capture every in-scope endpoint's schema and published contents.
 * Endpoints that cannot be read are recorded as unknown with their
 * reason instead of aborting the snapshot, so offline analysis can keep
 * distinguishing "unknown" from "zero".
 */
async function captureSnapshot(
  ctx: RuntimeContext,
  options: SnapshotOptions,
): Promise<{ snapshot: ContentSnapshot; requestId: string | null; warnings: string[] }> {
  const discovered = await discoverEndpoints(ctx, options.endpoints);
  let requestId = discovered.requestId;
  const warnings: string[] = [
    options.full
      ? "The snapshot stores full published contents, including bodies. " +
        "Treat the file as sensitive: do not commit or share it as-is."
      : "The snapshot stores content ids, display labels and reference values only; " +
        "bodies and other fields are not stored. Use --full to store records as fetched.",
  ];
  const endpoints: SnapshotEndpointInput[] = [];
  for (const endpoint of discovered.endpoints) {
    let api: unknown;
    try {
      const info = await getApiInfo(ctx, endpoint);
      requestId = info.requestId ?? requestId;
      api = info.data;
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      endpoints.push({ endpoint, unknownReason: `schema: ${reason}` });
      warnings.push(
        `Could not fetch the schema for "${endpoint}" (${reason}); ` +
          "it is recorded as unknown in the snapshot.",
      );
      continue;
    }
    try {
      const fetched = await fetchAllContents(ctx, endpoint);
      requestId = fetched.requestId ?? requestId;
      endpoints.push({ endpoint, api, records: fetched.records });
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      endpoints.push({ endpoint, api, unknownReason: `contents: ${reason}` });
      warnings.push(
        `Could not scan "${endpoint}" (${reason}); ` +
          "it is recorded as unknown in the snapshot, not as zero records.",
      );
    }
  }

  return {
    snapshot: buildContentSnapshot({
      serviceDomain: ctx.serviceDomain ?? null,
      full: Boolean(options.full),
      endpoints,
    }),
    requestId,
    warnings,
  };
}

async function discoverEndpoints(
  ctx: RuntimeContext,
  endpointsOption: string | undefined,
): Promise<{ endpoints: string[]; requestId: string | null }> {
  const selected = parseCsv(endpointsOption);
  if (selected.length > 0) {
    return { endpoints: selected, requestId: null };
  }
  let requestId: string | null = null;
  let entries: { endpoint: string }[];
  try {
    const listed = await listApis(ctx);
    requestId = listed.requestId ?? requestId;
    entries = extractApiEntries(listed.data);
  } catch (error) {
    if (!(error instanceof CliError)) throw error;
    throw new CliError({
      code: error.code,
      message:
        `Could not list APIs to discover endpoints: ${error.message} ` +
        "Pass --endpoints, or use an API key with Management API access.",
      exitCode: error.exitCode,
      details: error.details,
      retryable: error.retryable,
    });
  }
  if (entries.length === 0) {
    throw new CliError({
      code: "INVALID_INPUT",
      message: "No endpoints were found. Specify --endpoints or check API permissions.",
      exitCode: EXIT_CODE.INVALID_INPUT,
    });
  }
  return { endpoints: entries.map((entry) => entry.endpoint), requestId };
}

async function fetchAllContents(
  ctx: RuntimeContext,
  endpoint: string,
): Promise<{ records: Record<string, unknown>[]; requestId: string | null }> {
  const records: Record<string, unknown>[] = [];
  let requestId: string | null = null;
  let offset = 0;
  for (;;) {
    const result = await listContent(ctx, endpoint, { limit: 100, offset, depth: 1 });
    requestId = result.requestId ?? requestId;
    const data = result.data;
    if (typeof data !== "object" || data === null || Array.isArray(data)) {
      throw new Error("unexpected response shape");
    }
    const record = data as Record<string, unknown>;
    if (!Array.isArray(record.contents)) {
      // Object-format APIs return the content itself instead of a list.
      records.push(record);
      return { records, requestId };
    }
    for (const item of record.contents) {
      if (typeof item === "object" && item !== null && !Array.isArray(item)) {
        records.push(item as Record<string, unknown>);
      }
    }
    const totalCount = typeof record.totalCount === "number" ? record.totalCount : records.length;
    offset += record.contents.length;
    if (record.contents.length === 0 || offset >= totalCount) {
      return { records, requestId };
    }
  }
}
