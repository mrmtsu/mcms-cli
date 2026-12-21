import { mkdir, writeFile } from "node:fs/promises";
import { dirname } from "node:path";
import { z } from "zod";
import { Command } from "commander";
import { toJsonSchema, type MicroCMSApiSchema } from "@mrmtsu/microcms-schema-adapter";
import { getApiInfo, listApis } from "../core/client.js";
import type { RuntimeContext } from "../core/context.js";
import { readJsonFile } from "../core/io.js";
import { buildSchemaBundle, diffSchemaBundles, extractApiEntries } from "../core/schema.js";
import {
  buildSchemaDiagramModel,
  renderRelationsText,
  diffRelations,
  externalEndpoints,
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
  relationsOnly?: boolean;
  schema?: string;
};

type DiagramOptions = {
  schema?: string;
  incoming?: boolean;
  outgoing?: boolean;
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
    .option("--schema <path>", "compare a saved schema pull bundle instead of the remote service")
    .option("--relations-only", "only check changes to reference paths, targets and constraints")
    .option("--exit-code", "return exit code 1 when differences are found")
    .action(
      withCommandContext(async (ctx, options: DiffOptions) => {
        const baseline = await readJsonFile(options.baseline);
        const remote = options.schema
          ? await readBundle(options.schema, [])
          : await pullRemoteSchemas(ctx, []);
        const current = buildSchemaBundle({
          serviceDomain: remote.serviceDomain ?? undefined,
          apis: remote.apis,
        });
        const diff = options.relationsOnly
          ? diffRelations(parseBundle(baseline).apis, remote.apis)
          : diffSchemaBundles(baseline, current);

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

  for (const name of ["relations", "diagram"]) {
    const defaultFormat = name === "diagram" ? "mermaid" : "text";
    schema
      .command(name + " [endpoint]")
      .description(
        name === "diagram"
          ? "Draw API references (Mermaid by default)"
          : "List API references, optionally focused on one endpoint",
      )
      .option("--incoming", "show only references to the endpoint")
      .option("--outgoing", "show only references from the endpoint")
      .option("--schema <path>", "read a local schema pull bundle")
      .option("--format <format>", "output format: text|mermaid|html", defaultFormat)
      .option("--out <path>", "output file (default: print to stdout)")
      .option("--endpoints <list>", "limit source schemas, excluding other incoming references")
      .action(
        withCommandContext(async (ctx, endpoint: string | undefined, options: DiagramOptions) => {
          const format = options.format ?? defaultFormat;
          if (!["html", "mermaid", "text"].includes(format))
            throw invalid('Unknown format: "' + format + '". Use "text", "mermaid" or "html".');
          if (options.incoming && options.outgoing)
            throw invalid("Choose either --incoming or --outgoing.");
          if (!endpoint && (options.incoming || options.outgoing))
            throw invalid("Specify an endpoint for --incoming or --outgoing.");
          const selected = parseEndpointsOption(options.endpoints);
          const remote = options.schema
            ? await readBundle(options.schema, selected)
            : await pullRemoteSchemas(ctx, selected);
          const model = buildSchemaDiagramModel(remote.apis);
          if (endpoint) {
            const included = model.endpoints.some((api) => api.endpoint === endpoint);
            if (!included && !externalEndpoints(model).includes(endpoint))
              throw invalid("Unknown endpoint: " + endpoint);
            if (!options.incoming && !included)
              throw invalid(
                "Source schema unavailable for " +
                  endpoint +
                  ". Use --incoming or include its schema.",
              );
            model.relations = model.relations.filter(
              (r) =>
                (!options.incoming && r.from === endpoint) ||
                (!options.outgoing && r.to === endpoint),
            );
            const visible = new Set([endpoint, ...model.relations.flatMap((r) => [r.from, r.to])]);
            model.endpoints = model.endpoints.filter((api) => visible.has(api.endpoint));
          }
          const scope = {
            sources: remote.apis.map((a) => a.endpoint),
            endpoint: endpoint ?? null,
            direction: options.incoming ? "incoming" : options.outgoing ? "outgoing" : "both",
          };
          const summary = {
            format,
            scope,
            endpointCount: model.endpoints.length,
            endpoints: model.endpoints.map((a) => a.endpoint),
            externalEndpoints: externalEndpoints(model),
            relationCount: model.relations.length,
            relations: model.relations,
          };
          const diagram =
            format === "html"
              ? (await import("../core/schema-html.js")).renderSchemaDiagramHtml(model, {
                  sources: selected,
                  serviceDomain: remote.serviceDomain,
                  focus: endpoint,
                  direction: scope.direction,
                })
              : format === "mermaid"
                ? renderSchemaDiagramMermaid(model)
                : renderRelationsText(model);
          if (options.out) {
            await mkdir(dirname(options.out), { recursive: true });
            await writeFile(options.out, diagram, "utf8");
            printSuccess(ctx, { out: options.out, ...summary }, remote.requestId);
          } else if (ctx.json) {
            printSuccess(
              ctx,
              format === "text" ? summary : { ...summary, diagram },
              remote.requestId,
            );
          } else printSuccess(ctx, diagram.trimEnd(), remote.requestId);
        }),
      );
  }
}

function invalid(message: string) {
  return new CliError({ code: "INVALID_INPUT", message, exitCode: EXIT_CODE.INVALID_INPUT });
}

function parseBundle(data: unknown) {
  const result = bundle.safeParse(data);
  if (!result.success) throw invalid("Expected a non-empty microcms bundle from schema pull.");
  const apis = result.data.apis;
  if (new Set(apis.map((a) => a.endpoint)).size !== apis.length)
    throw invalid("Duplicate endpoint in schema bundle.");
  return result.data;
}

const bundle = z.object({
  serviceDomain: z.string().nullish(),
  apis: z
    .array(
      z.object({
        endpoint: z.string().trim().min(1),
        name: z.string().optional(),
        type: z.string().optional(),
        api: z
          .object({ apiFields: z.array(z.looseObject({ fieldId: z.string().min(1) })) })
          .loose(),
      }),
    )
    .min(1),
});

async function readBundle(path: string, selected: string[]) {
  const { apis, serviceDomain } = parseBundle(await readJsonFile(path));
  const byId = new Map(apis.map((api) => [api.endpoint, api]));
  const included = selected.length
    ? selected.map((id) => {
        const api = byId.get(id);
        if (!api) throw invalid("Endpoint missing from bundle: " + id);
        return api;
      })
    : apis;
  return { apis: included, serviceDomain, requestId: null };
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
): Promise<{ apis: DiagramApiInput[]; requestId: string | null; serviceDomain?: string }> {
  let requestId: string | null = null;
  let entries: ReturnType<typeof extractApiEntries> = selectedEndpoints.map((endpoint) => ({
    endpoint,
  }));
  if (!entries.length) {
    try {
      const listed = await listApis(ctx);
      requestId = listed.requestId;
      entries = extractApiEntries(listed.data);
    } catch (error) {
      if (!(error instanceof CliError)) {
        throw error;
      }

      throw new CliError({
        code: error.code,
        message:
          `Could not list APIs to discover endpoints: ${error.message} ` +
          "This command reads schemas through the Management API. " +
          "Use an API key with Management API access, or pass --endpoints.",
        exitCode: error.exitCode,
        details: error.details,
        retryable: error.retryable,
        recovery: error.recovery,
      });
    }
  }

  if (entries.length === 0) {
    throw new CliError({
      code: "INVALID_INPUT",
      message: "No endpoints were found. Specify --endpoints or check API permissions.",
      exitCode: EXIT_CODE.INVALID_INPUT,
    });
  }

  const apis: DiagramApiInput[] = [];
  for (const entry of entries) {
    const { endpoint } = entry;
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
          "This command needs the schema of every included endpoint. " +
          "Use an API key with Management API access.",
        exitCode: error.exitCode,
        details: error.details,
        retryable: error.retryable,
        recovery: error.recovery,
      });
    }
    requestId = info.requestId ?? requestId;
    apis.push({ ...entry, api: info.data });
  }

  return { apis, requestId, serviceDomain: ctx.serviceDomain };
}
