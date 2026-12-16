import type { Command } from "commander";
import { getApiInfo, listApis, listContent } from "../core/client.js";
import type { RuntimeContext } from "../core/context.js";
import {
  collectContentReferences,
  planContentMerge,
  type ScannedEndpoint,
} from "../core/content-references.js";
import { CliError } from "../core/errors.js";
import { EXIT_CODE } from "../core/exit-codes.js";
import { printSuccess } from "../core/output.js";
import { extractApiEntries } from "../core/schema.js";
import { buildSchemaDiagramModel, type DiagramRelation } from "../core/schema-diagram.js";
import { withCommandContext } from "./utils.js";

type ReferencesOptions = { endpoints?: string };
type MergePlanOptions = { from: string; to: string; exclude?: string; endpoints?: string };

type UnknownEndpoint = { endpoint: string; reason: string };

type ScanResult = {
  relations: DiagramRelation[];
  scanned: ScannedEndpoint[];
  /** Endpoints whose schema has a reference field pointing at the target. */
  candidateEndpoints: string[];
  scannedEndpoints: string[];
  unknownEndpoints: UnknownEndpoint[];
  recordsScanned: number;
  requestId: string | null;
  warnings: string[];
};

export function registerContentReferenceCommands(content: Command): void {
  content
    .command("references")
    .argument("<endpoint>", "API endpoint of the referenced content")
    .argument("<contentId>", "Content ID to look up")
    .option("--endpoints <list>", "comma-separated endpoints to scan (default: all APIs)")
    .description("List contents that reference one content, with field paths (read-only)")
    .action(
      withCommandContext(
        async (ctx, endpoint: string, contentId: string, options: ReferencesOptions) => {
          const scan = await scanReferencingContents(ctx, endpoint, options.endpoints);
          const found = collectContentReferences(
            scan.scanned,
            scan.relations,
            new Set([contentId]),
          );
          const references = found.map(({ targetId: _targetId, ...occurrence }) => occurrence);
          const referencingContents = new Set(
            references.map((item) => `${item.endpoint}\n${item.contentId}`),
          ).size;
          printSuccess(
            ctx,
            {
              operation: "content.references",
              serviceDomain: ctx.serviceDomain ?? null,
              checkedAt: new Date().toISOString(),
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
        const scan = await scanReferencingContents(ctx, endpoint, options.endpoints);
        const plan = planContentMerge(
          scan.scanned,
          scan.relations,
          options.from,
          options.to,
          new Set(excluded),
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
            serviceDomain: ctx.serviceDomain ?? null,
            checkedAt: new Date().toISOString(),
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
    publishedOnly: true,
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

/**
 * Fetch every in-scope schema, keep the reference fields pointing at the
 * target endpoint, and scan the contents of endpoints that have such a
 * field. An endpoint whose schema or contents cannot be read is reported
 * as unknown: "not found" there does not mean "not referenced".
 */
async function scanReferencingContents(
  ctx: RuntimeContext,
  targetEndpoint: string,
  endpointsOption: string | undefined,
): Promise<ScanResult> {
  let requestId: string | null = null;
  const warnings: string[] = [
    "Only published contents returned by the Content API were scanned. " +
      "References from drafts are not included.",
  ];
  const unknownEndpoints: UnknownEndpoint[] = [];

  let entries = parseCsv(endpointsOption).map((endpoint) => ({ endpoint }));
  if (entries.length === 0) {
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
  }

  const apis: { endpoint: string; api: unknown }[] = [];
  for (const entry of entries) {
    try {
      const info = await getApiInfo(ctx, entry.endpoint);
      requestId = info.requestId ?? requestId;
      apis.push({ endpoint: entry.endpoint, api: info.data });
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      unknownEndpoints.push({ endpoint: entry.endpoint, reason: `schema: ${reason}` });
      warnings.push(
        `Could not fetch the schema for "${entry.endpoint}" (${reason}); ` +
          "whether it references the target is unknown.",
      );
    }
  }

  const model = buildSchemaDiagramModel(apis);
  const relations = model.relations.filter((relation) => relation.to === targetEndpoint);
  const candidateEndpoints = [...new Set(relations.map((relation) => relation.from))].sort();

  const scanned: ScannedEndpoint[] = [];
  const scannedEndpoints: string[] = [];
  let recordsScanned = 0;
  for (const endpoint of candidateEndpoints) {
    try {
      const fetched = await fetchAllContents(ctx, endpoint);
      requestId = fetched.requestId ?? requestId;
      scanned.push({ endpoint, records: fetched.records });
      scannedEndpoints.push(endpoint);
      recordsScanned += fetched.records.length;
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      unknownEndpoints.push({ endpoint, reason: `contents: ${reason}` });
      warnings.push(
        `Could not scan "${endpoint}" (${reason}); references from it are unknown, not zero.`,
      );
    }
  }

  return {
    relations,
    scanned,
    candidateEndpoints,
    scannedEndpoints,
    unknownEndpoints,
    recordsScanned,
    requestId,
    warnings,
  };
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
