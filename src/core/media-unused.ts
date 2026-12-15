const MEDIA_URL_PATTERN = /https:\/\/[^\s"'<>()\\]+/g;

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

/**
 * Collect every microCMS media URL referenced anywhere inside a content
 * record: image fields, rich-text HTML, custom fields, and plain text are
 * all scanned the same way, so no field-kind knowledge is required.
 */
export function collectMediaUrls(value: unknown, into = new Set<string>()): Set<string> {
  if (typeof value === "string") {
    for (const match of value.matchAll(MEDIA_URL_PATTERN)) {
      const candidate = match[0].replace(/[.,;]+$/, "");
      if (isMediaUrl(candidate)) {
        const normalized = normalizeMediaUrl(candidate);
        if (normalized) {
          into.add(normalized);
        }
      }
    }
    return into;
  }
  if (Array.isArray(value)) {
    for (const item of value) {
      collectMediaUrls(item, into);
    }
    return into;
  }
  if (typeof value === "object" && value !== null) {
    for (const item of Object.values(value)) {
      collectMediaUrls(item, into);
    }
  }
  return into;
}

export type MediaItem = {
  url: string;
  [key: string]: unknown;
};

export function findUnusedMedia(
  media: MediaItem[],
  referenced: Set<string>,
): { used: MediaItem[]; unused: MediaItem[] } {
  const used: MediaItem[] = [];
  const unused: MediaItem[] = [];
  for (const item of media) {
    const normalized = normalizeMediaUrl(item.url);
    if (normalized && referenced.has(normalized)) {
      used.push(item);
    } else {
      unused.push(item);
    }
  }
  return { used, unused };
}
