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
