import { stat } from "node:fs/promises";
import { Command } from "commander";
import { deleteMedia, listApis, listContent, listMedia, uploadMedia } from "../core/client.js";
import type { RuntimeContext } from "../core/context.js";
import { collectMediaUrls, findUnusedMedia, type MediaItem } from "../core/media-unused.js";
import { extractApiEndpoints } from "../core/schema.js";
import { CliError } from "../core/errors.js";
import { EXIT_CODE } from "../core/exit-codes.js";
import { withOperationConfirmation } from "../core/operation-risk.js";
import { printSuccess } from "../core/output.js";
import { parseIntegerOption, withCommandContext } from "./utils.js";

type ListOptions = {
  limit?: string;
  imageOnly?: boolean;
  fileName?: string;
  token?: string;
};

type UnusedOptions = {
  endpoints?: string;
  maxExamples?: string;
};

type DeleteOptions = {
  url: string;
  dryRun?: boolean;
};

export function registerMediaCommands(program: Command): void {
  const media = program.command("media").description("Media operations");

  media
    .command("list")
    .option("--limit <limit>")
    .option("--image-only", "retrieve images only")
    .option("--file-name <fileName>")
    .option("--token <token>")
    .action(
      withCommandContext(async (ctx, options: ListOptions) => {
        const queries = compactObject({
          limit: parseIntegerOption("limit", options.limit, { min: 1, max: 100 }),
          imageOnly: options.imageOnly,
          fileName: options.fileName,
          token: options.token,
        });

        const result = await listMedia(ctx, queries);
        printSuccess(ctx, result.data, result.requestId);
      }),
    );

  media
    .command("unused")
    .description("list media not referenced by any scanned content")
    .option("--endpoints <list>", "comma-separated endpoints to scan (default: all APIs)")
    .option("--max-examples <n>", "maximum unused media entries to include")
    .action(
      withCommandContext(async (ctx, options: UnusedOptions) => {
        const result = await runMediaUnused(ctx, options);
        printSuccess(ctx, result.payload, result.requestId);
      }),
    );

  media
    .command("upload")
    .argument("<path>", "Path to media file")
    .option("--dry-run", "show operation without sending request")
    .action(
      withCommandContext(async (ctx, path: string, options: { dryRun?: boolean }) => {
        if (options.dryRun) {
          const file = await stat(path).catch(() => {
            throw new CliError({
              code: "INVALID_INPUT",
              message: `Could not read file: ${path}`,
              details: { path },
              exitCode: EXIT_CODE.INVALID_INPUT,
            });
          });

          if (!file.isFile()) {
            throw new CliError({
              code: "INVALID_INPUT",
              message: `Path is not a file: ${path}`,
              details: { path },
              exitCode: EXIT_CODE.INVALID_INPUT,
            });
          }

          printSuccess(
            ctx,
            withOperationConfirmation("media.upload", {
              dryRun: true,
              operation: "media.upload",
              path,
              size: file.size,
            }),
          );
          return;
        }

        const result = await uploadMedia(ctx, path);
        printSuccess(ctx, result.data, result.requestId);
      }),
    );

  media
    .command("delete")
    .requiredOption("--url <url>", "Media URL to delete")
    .option("--dry-run", "show operation without sending request")
    .action(
      withCommandContext(async (ctx, options: DeleteOptions) => {
        const url = parseMediaUrl(options.url);

        if (options.dryRun) {
          printSuccess(
            ctx,
            withOperationConfirmation("media.delete", {
              dryRun: true,
              operation: "media.delete",
              url,
            }),
          );
          return;
        }

        const result = await deleteMedia(ctx, url);
        printSuccess(ctx, result.data, result.requestId);
      }),
    );
}

function compactObject<T extends Record<string, unknown>>(value: T): Partial<T> {
  return Object.fromEntries(
    Object.entries(value).filter(([, item]) => item !== undefined),
  ) as Partial<T>;
}

function parseMediaUrl(value: string): string {
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    throw new CliError({
      code: "INVALID_INPUT",
      message: `Invalid url: ${value}. Expected a valid http(s) URL.`,
      exitCode: EXIT_CODE.INVALID_INPUT,
    });
  }

  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new CliError({
      code: "INVALID_INPUT",
      message: `Invalid url: ${value}. Expected a valid http(s) URL.`,
      exitCode: EXIT_CODE.INVALID_INPUT,
    });
  }

  return parsed.toString();
}

async function runMediaUnused(
  ctx: RuntimeContext,
  options: UnusedOptions,
): Promise<{ payload: Record<string, unknown>; requestId: string | null }> {
  let requestId: string | null = null;
  const warnings: string[] = [
    "Only published contents returned by the Content API were scanned. " +
      "Media referenced only by drafts or from outside microCMS still appear as unused.",
  ];

  const media: MediaItem[] = [];
  let token: string | undefined;
  let mediaTotal = 0;
  do {
    const result = await listMedia(ctx, token ? { token } : { limit: 100 });
    requestId = result.requestId ?? requestId;
    const page = parseMediaPage(result.data);
    media.push(...page.media);
    mediaTotal = page.totalCount;
    token = page.token;
  } while (token && media.length < mediaTotal);

  let endpoints = (options.endpoints ?? "")
    .split(",")
    .map((value) => value.trim())
    .filter((value) => value.length > 0);
  if (endpoints.length === 0) {
    const apis = await listApis(ctx);
    requestId = apis.requestId ?? requestId;
    endpoints = extractApiEndpoints(apis.data);
  }

  const referenced = new Set<string>();
  let recordsScanned = 0;
  const scannedEndpoints: string[] = [];
  for (const endpoint of endpoints) {
    try {
      const scanned = await scanEndpoint(ctx, endpoint, referenced);
      recordsScanned += scanned;
      scannedEndpoints.push(endpoint);
    } catch (error) {
      warnings.push(
        `Could not scan "${endpoint}" (${error instanceof Error ? error.message : String(error)}); ` +
          "media referenced only there may appear as unused.",
      );
    }
  }

  const { used, unused } = findUnusedMedia(media, referenced);
  const maxExamples =
    parseIntegerOption("max-examples", options.maxExamples, { min: 0, max: 1000 }) ?? 100;

  return {
    requestId,
    payload: {
      operation: "media.unused",
      serviceDomain: ctx.serviceDomain ?? null,
      checkedAt: new Date().toISOString(),
      scope: {
        endpoints: scannedEndpoints,
        recordsScanned,
        publishedOnly: true,
      },
      summary: {
        mediaTotal,
        mediaChecked: media.length,
        referenced: used.length,
        unused: unused.length,
      },
      unused: unused.slice(0, maxExamples),
      unusedTruncated: unused.length > maxExamples,
      warnings,
    },
  };
}

async function scanEndpoint(
  ctx: RuntimeContext,
  endpoint: string,
  referenced: Set<string>,
): Promise<number> {
  let offset = 0;
  let scanned = 0;
  for (;;) {
    const result = await listContent(ctx, endpoint, { limit: 100, offset });
    const data = result.data;
    if (typeof data !== "object" || data === null || Array.isArray(data)) {
      throw new Error("unexpected response shape");
    }
    const record = data as Record<string, unknown>;
    const contents = Array.isArray(record.contents) ? record.contents : null;
    if (!contents) {
      // Object-format APIs return the content itself instead of a list.
      collectMediaUrls(record, referenced);
      return scanned + 1;
    }
    for (const content of contents) {
      collectMediaUrls(content, referenced);
    }
    scanned += contents.length;
    const totalCount = typeof record.totalCount === "number" ? record.totalCount : scanned;
    offset += contents.length;
    if (contents.length === 0 || offset >= totalCount) {
      return scanned;
    }
  }
}

function parseMediaPage(data: unknown): {
  media: MediaItem[];
  totalCount: number;
  token?: string;
} {
  if (typeof data !== "object" || data === null || Array.isArray(data)) {
    throw new CliError({
      code: "API_ERROR",
      message: "Unexpected media list response shape.",
      exitCode: EXIT_CODE.INVALID_INPUT,
    });
  }
  const record = data as Record<string, unknown>;
  const items = Array.isArray(record.media) ? record.media : [];
  const media = items.filter(
    (item): item is MediaItem =>
      typeof item === "object" &&
      item !== null &&
      typeof (item as Record<string, unknown>).url === "string",
  );
  return {
    media,
    totalCount: typeof record.totalCount === "number" ? record.totalCount : media.length,
    token: typeof record.token === "string" && record.token.length > 0 ? record.token : undefined,
  };
}
