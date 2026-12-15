import { describe, expect, it } from "vitest";
import {
  collectMediaUrls,
  findUnusedMedia,
  normalizeMediaUrl,
} from "../../src/core/media-unused.js";

const USED = "https://images.microcms-assets.io/assets/service/hash1/photo.png";
const UNUSED = "https://images.microcms-assets.io/assets/service/hash2/old.png";

describe("media unused", () => {
  it("collects media URLs from image fields, rich text, and nested custom fields", () => {
    const record = {
      eyecatch: { url: `${USED}?w=800`, width: 800, height: 450 },
      body: `<p><img src="${USED}" alt=""></p>`,
      custom: [{ image: { url: "https://images.microcms-assets.io/assets/service/hash3/a.jpg" } }],
      external: "https://example.com/photo.png",
    };
    const urls = collectMediaUrls(record);
    expect(urls).toEqual(
      new Set([USED, "https://images.microcms-assets.io/assets/service/hash3/a.jpg"]),
    );
  });

  it("normalizes away resizing query parameters", () => {
    expect(normalizeMediaUrl(`${USED}?w=800&h=450`)).toBe(USED);
    expect(normalizeMediaUrl("not a url")).toBeNull();
  });

  it("splits media into referenced and unused", () => {
    const { used, unused } = findUnusedMedia([{ url: USED }, { url: UNUSED }], new Set([USED]));
    expect(used.map((item) => item.url)).toEqual([USED]);
    expect(unused.map((item) => item.url)).toEqual([UNUSED]);
  });
});

describe("media reference tracking", () => {
  it("keeps where each reference was found, including repeater items", async () => {
    const { collectMediaReferences } = await import("../../src/core/media-unused.js");
    const record = {
      id: "article-001",
      eyecatch: { url: USED },
      blocks: [{ image: { url: USED } }, { text: `see ${USED}。` }],
    };
    const references = collectMediaReferences(record, {
      endpoint: "articles",
      contentId: "article-001",
    });
    expect(references.get(USED)).toEqual([
      { endpoint: "articles", contentId: "article-001", fieldPath: "eyecatch.url" },
      { endpoint: "articles", contentId: "article-001", fieldPath: "blocks[0].image.url" },
      { endpoint: "articles", contentId: "article-001", fieldPath: "blocks[1].text" },
    ]);
  });

  it("matches known URLs with parentheses and Japanese punctuation", async () => {
    const { collectMediaReferences, classifyMedia } =
      await import("../../src/core/media-unused.js");
    const paren = "https://images.microcms-assets.io/assets/service/hash9/photo(1).png";
    const references = collectMediaReferences(
      { body: `画像はこちら ${paren}。次の文` },
      { endpoint: "articles", contentId: "a1" },
      new Set([paren]),
    );
    expect(references.has(paren)).toBe(true);
    const classified = classifyMedia([{ url: paren }, { url: UNUSED }], references, true);
    expect(classified.map((entry) => entry.status)).toEqual(["referenced", "unreferenced"]);
  });

  it("reports unknown instead of unreferenced when the scan is incomplete", async () => {
    const { classifyMedia } = await import("../../src/core/media-unused.js");
    const classified = classifyMedia([{ url: UNUSED }], new Map(), false);
    expect(classified[0].status).toBe("unknown");
  });
});

describe("media and content pagination", () => {
  it("follows the media continuation token across pages", async () => {
    const { fetchAllMedia } = await import("../../src/core/media-unused.js");
    const seenTokens: (string | undefined)[] = [];
    const { media, totalCount } = await fetchAllMedia(async (token) => {
      seenTokens.push(token);
      if (token === undefined) {
        return { media: [{ url: USED }], totalCount: 2, token: "next-page" };
      }
      return { media: [{ url: UNUSED }], totalCount: 2, token: "no-more" };
    });
    expect(seenTokens).toEqual([undefined, "next-page"]);
    expect(media.map((item) => item.url)).toEqual([USED, UNUSED]);
    expect(totalCount).toBe(2);
  });

  it("stops at totalCount even though a token is still returned", async () => {
    const { fetchAllMedia } = await import("../../src/core/media-unused.js");
    let calls = 0;
    const { media } = await fetchAllMedia(async () => {
      calls += 1;
      return { media: [{ url: USED }], totalCount: 1, token: "still-returned" };
    });
    expect(calls).toBe(1);
    expect(media).toHaveLength(1);
  });

  it("pages contents by offset until totalCount is scanned", async () => {
    const { scanEndpointContents } = await import("../../src/core/media-unused.js");
    const offsets: number[] = [];
    const references = new Map();
    const scanned = await scanEndpointContents(
      async (offset) => {
        offsets.push(offset);
        if (offset === 0) {
          return { contents: [{ id: "a1", eyecatch: { url: USED } }], totalCount: 2 };
        }
        return { contents: [{ id: "a2", blocks: [{ image: { url: UNUSED } }] }], totalCount: 2 };
      },
      "articles",
      new Set([USED, UNUSED]),
      references,
    );
    expect(offsets).toEqual([0, 1]);
    expect(scanned).toBe(2);
    expect(references.get(USED)).toEqual([
      { endpoint: "articles", contentId: "a1", fieldPath: "eyecatch.url" },
    ]);
    expect(references.get(UNUSED)).toEqual([
      { endpoint: "articles", contentId: "a2", fieldPath: "blocks[0].image.url" },
    ]);
  });

  it("scans an object-format API response as a single content", async () => {
    const { scanEndpointContents } = await import("../../src/core/media-unused.js");
    const references = new Map();
    const scanned = await scanEndpointContents(
      async () => ({ id: "home", hero: { image: { url: USED } } }),
      "home",
      new Set([USED]),
      references,
    );
    expect(scanned).toBe(1);
    expect(references.get(USED)).toEqual([
      { endpoint: "home", contentId: "home", fieldPath: "hero.image.url" },
    ]);
  });

  it("propagates a page failure instead of reporting a partial scan as complete", async () => {
    const { scanEndpointContents } = await import("../../src/core/media-unused.js");
    await expect(
      scanEndpointContents(
        async (offset) => {
          if (offset === 0) return { contents: [{ id: "a1" }], totalCount: 2 };
          throw new Error("boom");
        },
        "articles",
        new Set(),
        new Map(),
      ),
    ).rejects.toThrow("boom");
  });
});
