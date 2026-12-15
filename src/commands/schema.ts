import { mkdir, writeFile } from "node:fs/promises";
import { dirname } from "node:path";
import { Command } from "commander";
import { toJsonSchema, type MicroCMSApiSchema } from "@mrmtsu/microcms-schema-adapter";
import { getApiInfo, listApis } from "../core/client.js";
import type { RuntimeContext } from "../core/context.js";
import { readJsonFile } from "../core/io.js";
import { buildSchemaBundle, diffSchemaBundles, extractApiEndpoints } from "../core/schema.js";
import {
  buildSchemaDiagramModel,
  renderSchemaDiagramHtml,
  renderSchemaDiagramMermaid,
  type DiagramApiInput,
} from "../core/schema-diagram.js";
import { CliError } from "../core/errors.js";
import { EXIT_CODE } from "../core/exit-codes.js";
import { printSuccess } from "../core/output.js";
import { withCommandContext } from "./utils.js";

type PullOptions = {
  out?: string;
  endpoints?: string;
  format?: "microcms" | "json-schema" | "api-export";
  includeExtensions?: boolean;
};

type DiffOptions = {
  baseline: string;
  exitCode?: boolean;
};

type DiagramOptions = {
  format?: string;
  out?: string;
  endpoints?: string;
};

export function registerSchemaCommands(program: Command): void {
  const schema = program.command("schema").description("Schema operations");

  schema
    .command("pull")
    .description(
      "Fetch API schema metadata and save to file (canonical entrypoint for reusable API schema export)",
    )
    .option("--out <path>", "output JSON file", "microcms-schema.json")
    .option("--endpoints <list>", "comma-separated endpoints to pull")
    .option(
      "--format <format>",
      "output format (microcms: proprietary, json-schema: JSON Schema draft-07)",
      "microcms",
    )
    .option("--include-extensions", "include x-microcms-* extension properties (json-schema only)")
    .action(
      withCommandContext(async (ctx, options: PullOptions) => {
        const format = options.format ?? "microcms";
        if (format !== "microcms" && format !== "json-schema" && format !== "api-export") {
          throw new CliError({
            code: "INVALID_INPUT",
            message: `Unknown format: "${format}". Use "microcms", "json-schema", or "api-export".`,
            exitCode: EXIT_CODE.INVALID_INPUT,
          });
        }

        const selectedEndpoints = parseEndpointsOption(options.endpoints);
        const remote = await pullRemoteSchemas(ctx, selectedEndpoints);

        const outPath = options.out ?? "microcms-schema.json";
        await mkdir(dirname(outPath), { recursive: true });

        if (format === "json-schema") {
          const adapterOptions = { includeExtensions: options.includeExtensions };
          const output =
            remote.apis.length === 1
              ? toJsonSchema(remote.apis[0].api as MicroCMSApiSchema, {
                  title: remote.apis[0].endpoint,
                  ...adapterOptions,
                })
              : Object.fromEntries(
                  remote.apis.map((entry) => [
                    entry.endpoint,
                    toJsonSchema(entry.api as MicroCMSApiSchema, {
                      title: entry.endpoint,
                      ...adapterOptions,
                    }),
                  ]),
                );

          await writeFile(outPath, JSON.stringify(output, null, 2), "utf8");
        } else if (format === "api-export") {
          if (remote.apis.length !== 1) {
            throw new CliError({
              code: "INVALID_INPUT",
              message:
                'Format "api-export" requires exactly one endpoint. Specify a single endpoint via --endpoints or use `microcms api schema export <endpoint>`.',
              exitCode: EXIT_CODE.INVALID_INPUT,
            });
          }

          await writeFile(outPath, JSON.stringify(remote.apis[0].api, null, 2), "utf8");
        } else {
          const bundle = buildSchemaBundle({
            serviceDomain: ctx.serviceDomain,
            apis: remote.apis,
          });
          await writeFile(outPath, JSON.stringify(bundle, null, 2), "utf8");
        }

        printSuccess(
          ctx,
          {
            out: outPath,
            format,
            endpointCount: remote.apis.length,
            endpoints: remote.apis.map((item) => item.endpoint),
          },
          remote.requestId,
        );
      }),
    );

  schema
    .command("diff")
    .description("Detect schema differences from baseline file")
    .requiredOption("--baseline <path>", "baseline schema JSON file (from schema pull)")
    .option("--exit-code", "return exit code 1 when differences are found")
    .action(
      withCommandContext(async (ctx, options: DiffOptions) => {
        const baseline = await readJsonFile(options.baseline);
        const remote = await pullRemoteSchemas(ctx, []);
        const current = buildSchemaBundle({
          serviceDomain: ctx.serviceDomain,
          apis: remote.apis,
        });
        const diff = diffSchemaBundles(baseline, current);

        if (options.exitCode && diff.hasDiff) {
          process.exitCode = EXIT_CODE.UNKNOWN;
        }

        printSuccess(
          ctx,
          {
            baseline: options.baseline,
            ...diff,
          },
          remote.requestId,
        );
      }),
    );

  schema
    .command("diagram")
    .description(
      "Render API schemas and their relations as a diagram (Mermaid by default, or a standalone HTML file)",
    )
    .option("--format <format>", "output format: mermaid|html", "mermaid")
    .option("--out <path>", "output file (default: print to stdout)")
    .option("--endpoints <list>", "comma-separated endpoints to include")
    .action(
      withCommandContext(async (ctx, options: DiagramOptions) => {
        const format = options.format ?? "mermaid";
        if (format !== "mermaid" && format !== "html") {
          throw new CliError({
            code: "INVALID_INPUT",
            message: `Unknown format: "${format}". Use "mermaid" or "html".`,
            exitCode: EXIT_CODE.INVALID_INPUT,
          });
        }

        const selectedEndpoints = parseEndpointsOption(options.endpoints);
        const remote = await fetchDiagramApis(ctx, selectedEndpoints);
        const model = buildSchemaDiagramModel(remote.apis);
        const diagram =
          format === "html"
            ? renderSchemaDiagramHtml(model, { serviceDomain: ctx.serviceDomain })
            : renderSchemaDiagramMermaid(model);
        const summary = {
          format,
          endpointCount: model.endpoints.length,
          endpoints: model.endpoints.map((endpoint) => endpoint.endpoint),
          relationCount: model.relations.length,
        };

        if (options.out) {
          await mkdir(dirname(options.out), { recursive: true });
          await writeFile(options.out, diagram, "utf8");
          printSuccess(ctx, { out: options.out, ...summary }, remote.requestId);
          return;
        }

        if (ctx.json) {
          printSuccess(ctx, { ...summary, diagram }, remote.requestId);
          return;
        }

        printSuccess(ctx, diagram.replace(/\n$/, ""), remote.requestId);
      }),
    );
}

function parseEndpointsOption(value: string | undefined): string[] {
  if (!value) {
    return [];
  }

  const endpoints = value
    .split(",")
    .map((endpoint) => endpoint.trim())
    .filter((endpoint) => endpoint.length > 0);

  return [...new Set(endpoints)];
}

async function pullRemoteSchemas(
  ctx: RuntimeContext,
  selectedEndpoints: string[],
): Promise<{
  apis: Array<{ endpoint: string; api: unknown }>;
  requestId: string | null;
}> {
  let requestId: string | null = null;
  let endpoints: string[];

  if (selectedEndpoints.length > 0) {
    endpoints = selectedEndpoints;
  } else {
    const listed = await listApis(ctx);
    requestId = listed.requestId;
    endpoints = extractApiEndpoints(listed.data);
  }

  if (endpoints.length === 0) {
    throw new CliError({
      code: "INVALID_INPUT",
      message: "No endpoints were found. Specify --endpoints or check API permissions.",
      exitCode: EXIT_CODE.INVALID_INPUT,
    });
  }

  const pulled: Array<{ endpoint: string; api: unknown }> = [];
  for (const endpoint of endpoints) {
    const info = await getApiInfo(ctx, endpoint);
    requestId = info.requestId ?? requestId;
    pulled.push({
      endpoint,
      api: info.data,
    });
  }

  return {
    apis: pulled,
    requestId,
  };
}

type ApiListEntry = {
  endpoint: string;
  name?: string;
  type?: string;
};

function parseApiListEntries(data: unknown): ApiListEntry[] {
  if (typeof data !== "object" || data === null) {
    return [];
  }
  const asRecord = data as Record<string, unknown>;
  const candidates = [asRecord.apis, asRecord.contents, asRecord.items];
  const items = candidates.find((candidate) => Array.isArray(candidate));
  if (!Array.isArray(items)) {
    return [];
  }
  return items.flatMap((item) => {
    if (typeof item !== "object" || item === null) {
      return [];
    }
    const record = item as Record<string, unknown>;
    const endpoint =
      typeof record.endpoint === "string" && record.endpoint.length > 0 ? record.endpoint : null;
    if (!endpoint) {
      return [];
    }
    return [
      {
        endpoint,
        name: typeof record.name === "string" ? record.name : undefined,
        type: typeof record.type === "string" ? record.type : undefined,
      },
    ];
  });
}

async function fetchDiagramApis(
  ctx: RuntimeContext,
  selectedEndpoints: string[],
): Promise<{ apis: DiagramApiInput[]; requestId: string | null }> {
  let requestId: string | null = null;
  let entries: ApiListEntry[] = [];

  try {
    const listed = await listApis(ctx);
    requestId = listed.requestId;
    entries = parseApiListEntries(listed.data);
  } catch (error) {
    if (!(error instanceof CliError)) {
      throw error;
    }
    if (selectedEndpoints.length === 0) {
      throw new CliError({
        code: error.code,
        message:
          `Could not list APIs to discover endpoints: ${error.message} ` +
          '"schema diagram" reads schemas through the Management API; ' +
          "use an API key with Management API access, or pass --endpoints.",
        exitCode: error.exitCode,
        details: error.details,
        retryable: error.retryable,
      });
    }
  }

  const byEndpoint = new Map(entries.map((entry) => [entry.endpoint, entry]));
  const endpoints =
    selectedEndpoints.length > 0
      ? selectedEndpoints
      : [...byEndpoint.keys()].sort((a, b) => a.localeCompare(b));

  if (endpoints.length === 0) {
    throw new CliError({
      code: "INVALID_INPUT",
      message: "No endpoints were found. Specify --endpoints or check API permissions.",
      exitCode: EXIT_CODE.INVALID_INPUT,
    });
  }

  const apis: DiagramApiInput[] = [];
  for (const endpoint of endpoints) {
    let info: Awaited<ReturnType<typeof getApiInfo>>;
    try {
      info = await getApiInfo(ctx, endpoint);
    } catch (error) {
      if (!(error instanceof CliError)) {
        throw error;
      }
      throw new CliError({
        code: error.code,
        message:
          `Could not fetch the schema for "${endpoint}": ${error.message} ` +
          '"schema diagram" needs the schema of every included endpoint; ' +
          "use an API key with Management API access.",
        exitCode: error.exitCode,
        details: error.details,
        retryable: error.retryable,
      });
    }
    requestId = info.requestId ?? requestId;
    const entry = byEndpoint.get(endpoint);
    apis.push({ endpoint, name: entry?.name, type: entry?.type, api: info.data });
  }

  return { apis, requestId };
}
