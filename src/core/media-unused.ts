const MEDIA_URL_PATTERN = /https:\/\/[^\s"'<>\\]+/g;

export type MediaReference = {
  endpoint: string;
  contentId: string;
  fieldPath: string;
};

export type MediaItem = {
  url: string;
  [key: string]: unknown;
};

export type MediaStatus = "referenced" | "unreferenced" | "unknown";

/**
 * Normalize a media URL for comparison: query strings (image resizing
 * parameters such as ?w=800) and fragments do not identify a different file.
 */
export function normalizeMediaUrl(url: string): string | null {
  try {
    const parsed = new URL(url);
    return `${parsed.origin}${parsed.pathname}`;
  } catch {
    return null;
  }
}

function isMediaUrl(url: string): boolean {
  try {
    const { hostname } = new URL(url);
    return hostname === "images.microcms-assets.io" || hostname.endsWith(".microcms-assets.io");
  } catch {
    return false;
  }
}

function trimUrlCandidate(candidate: string): string {
  // Plain text often glues punctuation onto the end of a URL: a closing
  // parenthesis from "(see https://…)", a Japanese full stop, and so on.
  // A closing parenthesis that balances one inside the URL (photo(1).png)
  // is part of the file name and stays.
  let result = candidate.replace(/[.,;:!?。、；：！？]+$/u, "");
  while (result.endsWith(")") && !result.slice(0, -1).includes("(")) {
    result = result.slice(0, -1).replace(/[.,;:!?。、；：！？]+$/u, "");
  }
  return result;
}

/**
 * Collect media references anywhere inside a content record: image fields,
 * rich-text HTML, custom and repeater fields, and plain text are all scanned
 * the same way, so no field-kind knowledge is required. Each reference keeps
 * where it was found, so callers can answer "where is this media used?".
 *
 * When the known media URLs are supplied, they are also matched as plain
 * substrings. That catches URLs whose file names contain characters that
 * generic URL extraction cannot delimit reliably, such as parentheses.
 */
export function collectMediaReferences(
  value: unknown,
  origin: { endpoint: string; contentId: string },
  knownUrls: ReadonlySet<string> = new Set(),
  into = new Map<string, MediaReference[]>(),
  fieldPath = "",
): Map<string, MediaReference[]> {
  const record = (normalized: string) => {
    const reference: MediaReference = { ...origin, fieldPath: fieldPath || "(root)" };
    const existing = into.get(normalized);
    if (existing) {
      const duplicate = existing.some(
        (item) =>
          item.endpoint === reference.endpoint &&
          item.contentId === reference.contentId &&
          item.fieldPath === reference.fieldPath,
      );
      if (!duplicate) existing.push(reference);
    } else {
      into.set(normalized, [reference]);
    }
  };

  if (typeof value === "string") {
    for (const match of value.matchAll(MEDIA_URL_PATTERN)) {
      const candidate = trimUrlCandidate(match[0]);
      if (isMediaUrl(candidate)) {
        const normalized = normalizeMediaUrl(candidate);
        if (normalized) record(normalized);
      }
    }
    for (const known of knownUrls) {
      if (value.includes(known)) record(known);
    }
    return into;
  }
  if (Array.isArray(value)) {
    value.forEach((item, index) => {
      collectMediaReferences(item, origin, knownUrls, into, `${fieldPath}[${index}]`);
    });
    return into;
  }
  if (typeof value === "object" && value !== null) {
    for (const [key, item] of Object.entries(value)) {
      collectMediaReferences(
        item,
        origin,
        knownUrls,
        into,
        fieldPath ? `${fieldPath}.${key}` : key,
      );
    }
  }
  return into;
}

/** Collect every referenced media URL, without keeping where it was found. */
export function collectMediaUrls(value: unknown, into = new Set<string>()): Set<string> {
  for (const url of collectMediaReferences(value, { endpoint: "", contentId: "" }).keys()) {
    into.add(url);
  }
  return into;
}

export function classifyMedia(
  media: MediaItem[],
  references: ReadonlyMap<string, MediaReference[]>,
  scanComplete: boolean,
): { item: MediaItem; status: MediaStatus; references: MediaReference[] }[] {
  return media.map((item) => {
    const normalized = normalizeMediaUrl(item.url);
    const found = normalized ? (references.get(normalized) ?? []) : [];
    return {
      item,
      // Without a complete scan, "not found" does not mean "not used".
      status: found.length > 0 ? "referenced" : scanComplete ? "unreferenced" : "unknown",
      references: found,
    };
  });
}

export function findUnusedMedia(
  media: MediaItem[],
  referenced: Set<string>,
): { used: MediaItem[]; unused: MediaItem[] } {
  const references = new Map<string, MediaReference[]>(
    [...referenced].map((url) => [url, [{ endpoint: "", contentId: "", fieldPath: "" }]]),
  );
  const classified = classifyMedia(media, references, true);
  return {
    used: classified.filter((entry) => entry.status === "referenced").map((entry) => entry.item),
    unused: classified.filter((entry) => entry.status !== "referenced").map((entry) => entry.item),
  };
}

export type MediaPage = {
  media: MediaItem[];
  totalCount: number;
  token?: string;
};

/**
 * Fetch every media page. The media API returns a continuation token even
 * when there is no next page, so the token alone does not mean "more":
 * stop once totalCount items have been collected. An empty page also
 * stops the loop, so a token that never advances cannot spin forever.
 */
export async function fetchAllMedia(
  fetchPage: (token: string | undefined) => Promise<MediaPage>,
): Promise<{ media: MediaItem[]; totalCount: number }> {
  const media: MediaItem[] = [];
  let token: string | undefined;
  let totalCount = 0;
  do {
    const page = await fetchPage(token);
    media.push(...page.media);
    totalCount = page.totalCount;
    token = page.token;
    if (page.media.length === 0) break;
  } while (token && media.length < totalCount);
  return { media, totalCount };
}

/**
 * Scan every content of one endpoint, collecting media references.
 * List-format APIs page by offset until totalCount is reached;
 * object-format APIs return the content itself instead of a list.
 * Returns how many contents were scanned. Fetch failures propagate,
 * so the caller can mark the scan incomplete instead of guessing.
 */
export async function scanEndpointContents(
  fetchPage: (offset: number) => Promise<unknown>,
  endpoint: string,
  knownUrls: ReadonlySet<string>,
  references: Map<string, MediaReference[]>,
): Promise<number> {
  let offset = 0;
  let scanned = 0;
  for (;;) {
    const data = await fetchPage(offset);
    if (typeof data !== "object" || data === null || Array.isArray(data)) {
      throw new Error("unexpected response shape");
    }
    const record = data as Record<string, unknown>;
    const contents = Array.isArray(record.contents) ? record.contents : null;
    if (!contents) {
      collectMediaReferences(
        record,
        { endpoint, contentId: typeof record.id === "string" ? record.id : endpoint },
        knownUrls,
        references,
      );
      return scanned + 1;
    }
    for (const content of contents) {
      const contentId =
        typeof content === "object" &&
        content !== null &&
        typeof (content as Record<string, unknown>).id === "string"
          ? ((content as Record<string, unknown>).id as string)
          : "";
      collectMediaReferences(content, { endpoint, contentId }, knownUrls, references);
    }
    scanned += contents.length;
    const totalCount = typeof record.totalCount === "number" ? record.totalCount : scanned;
    offset += contents.length;
    if (contents.length === 0 || offset >= totalCount) {
      return scanned;
    }
  }
}
