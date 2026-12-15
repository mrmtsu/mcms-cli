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
