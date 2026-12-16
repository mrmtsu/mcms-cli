import { runInNewContext } from "node:vm";
import { renderSchemaDiagramHtml } from "../../src/core/schema-html.js";
import { describe, expect, it } from "vitest";
import {
  buildSchemaDiagramModel,
  renderRelationsText,
  renderSchemaDiagramMermaid,
} from "../../src/core/schema-diagram.js";

const apis = [
  {
    endpoint: "coffee_beans",
    name: "コーヒー豆マスタ",
    type: "list",
    api: {
      apiFields: [
        { fieldId: "name", name: "豆の名前", kind: "text", required: true },
        {
          fieldId: "process",
          name: "精製方法",
          kind: "select",
          selectItems: [
            { id: "washed", value: "ウォッシュド" },
            { id: "natural", value: "ナチュラル" },
          ],
        },
        {
          fieldId: "roaster",
          name: "焙煎所",
          kind: "relation",
          referencedApiEndpoint: "roasters",
        },
        {
          fieldId: "tags",
          name: "タグ",
          kind: "relationList",
          referencedApiEndpoint: "tags",
          required: true,
        },
        { fieldId: "seo", name: "SEO", kind: "custom", customFieldId: "seoBlock" },
      ],
      customFields: [
        {
          fieldId: "seoBlock",
          name: "SEOブロック",
          fields: [
            { fieldId: "title", name: "タイトル", kind: "text" },
            {
              fieldId: "related",
              name: "関連豆",
              kind: "relation",
              referencedApiEndpoint: "coffee_beans",
            },
          ],
        },
      ],
    },
  },
  {
    endpoint: "roasters",
    name: "焙煎所マスタ",
    type: "list",
    api: {
      apiFields: [
        { fieldId: "name", name: "名前", kind: "text", required: true },
        { fieldId: "placeId", name: "場所ID", kind: "text", isUnique: true },
      ],
      customFields: [],
    },
  },
];

describe("buildSchemaDiagramModel", () => {
  it("collects fields, custom fields, and relations", () => {
    const model = buildSchemaDiagramModel(apis);

    expect(model.endpoints.map((endpoint) => endpoint.endpoint)).toEqual([
      "coffee_beans",
      "roasters",
    ]);
    expect(model.endpoints[0].fields[1].selectValues).toEqual(["ウォッシュド", "ナチュラル"]);
    expect(model.relations).toEqual([
      {
        from: "coffee_beans",
        fieldPath: "roaster",
        definitionPath: [null],
        to: "roasters",
        multiple: false,
        required: false,
      },
      {
        from: "coffee_beans",
        fieldPath: "tags",
        definitionPath: [null],
        to: "tags",
        multiple: true,
        required: true,
      },
      {
        from: "coffee_beans",
        fieldPath: "seo.related",
        definitionPath: ["seoBlock", null],
        to: "coffee_beans",
        multiple: false,
        required: false,
      },
    ]);
    expect(renderRelationsText(model)).toContain("coffee_beans.seo.related → coffee_beans (self)");
  });

  it("resolves timestamps, follows reused definitions, and stops recursive definitions", () => {
    const model = buildSchemaDiagramModel([
      {
        endpoint: "posts",
        api: {
          apiFields: [
            { fieldId: "top", kind: "custom", customFieldCreatedAt: "t" },
            { fieldId: "body", kind: "repeater", customFieldId: "block" },
          ],
          customFields: [
            {
              fieldId: "block",
              createdAt: "t",
              fields: [
                { fieldId: "again", kind: "custom", customFieldId: "block" },
                { fieldId: "author", kind: "relation", referencedApiEndpoint: "authors" },
              ],
            },
            { fieldId: "unused", fields: [{ fieldId: "tag", referencedApiEndpoint: "tags" }] },
          ],
        },
      },
    ]);
    expect(model.relations.map((r) => r.fieldPath)).toEqual(["top.author", "body[].author"]);
  });

  it("follows repeater customFieldIds arrays, including nested custom fields", () => {
    const model = buildSchemaDiagramModel([
      {
        endpoint: "articles",
        api: {
          apiFields: [
            { fieldId: "blocks", kind: "repeater", customFieldIds: ["bodyBlock", "seoBlock"] },
          ],
          customFields: [
            {
              fieldId: "bodyBlock",
              fields: [
                { fieldId: "criteria", kind: "relationList", referencedApiEndpoint: "criteria" },
                { fieldId: "inner", kind: "custom", customFieldId: "seoBlock" },
              ],
            },
            {
              fieldId: "seoBlock",
              fields: [{ fieldId: "related", kind: "relation", referencedApiEndpoint: "features" }],
            },
          ],
        },
      },
    ]);
    expect(model.relations.map((r) => `${r.fieldPath} -> ${r.to}`)).toEqual([
      "blocks[].criteria -> criteria",
      "blocks[].inner.related -> features",
      "blocks[].related -> features",
    ]);
  });
});

describe("renderSchemaDiagramMermaid", () => {
  it("draws only reference paths, including self references and external targets", () => {
    const mermaid = renderSchemaDiagramMermaid(buildSchemaDiagramModel(apis));
    expect(mermaid).toContain('api0["コーヒー豆マスタ (coffee_beans)"]');
    expect(mermaid).toContain('api2["tags (outside scope)"]');
    expect(mermaid).toContain('api0 -->|"tags[]"| api2');
    expect(mermaid).toContain('api0 -->|"seo.related"| api0');
    expect(mermaid).not.toContain("精製方法");
  });
  it("keeps isolated endpoints distinct and escapes label delimiters", () => {
    const text = renderSchemaDiagramMermaid(
      buildSchemaDiagramModel([
        { endpoint: "my-api", name: 'a"\n|', api: {} },
        { endpoint: "my_api", api: {} },
      ]),
    );
    expect(text).toContain('api0["a#34; #124; (my-api)"]');
    expect(text).toContain('api1["my_api"]');
  });
});

describe("renderSchemaDiagramHtml", () => {
  it("includes field details, isolated APIs, outside targets and paths", () => {
    const html = renderSchemaDiagramHtml(
      buildSchemaDiagramModel([...apis, { endpoint: "settings", api: {} }]),
      { serviceDomain: "example" },
    );
    for (const value of [
      "example · API references",
      "コーヒー豆マスタ",
      "ウォッシュド / ナチュラル",
      "unique",
      "seo.related",
      "Outside scope",
      "settings",
      "<details",
      "</script>",
    ])
      expect(html).toContain(value);
    expect(html).not.toContain("http");
  });

  it("selects the first supported browser language and switches without changing the query", () => {
    const html = renderSchemaDiagramHtml(buildSchemaDiagramModel(apis));
    const script = html.match(/<script>([\s\S]*?)<\/script>/)?.[1];
    expect(script).toBeDefined();
    // Run the actual standalone script with just the controls and an empty result set.
    for (const [languages, expected] of [
      [["ja-JP", "en"], "ja"],
      [["en-US", "ja"], "en"],
      [["fr", "ja"], "ja"],
      [["fr"], "en"],
    ] as const) {
      const input = { value: "seo.related", setAttribute() {} };
      const toggle = { lang: "ja", setAttribute() {}, onclick: () => {} };
      const heading = { textContent: "" };
      const document = {
        documentElement: { lang: "en" },
        body: { dataset: { focus: "" } },
        querySelector(selector: string) {
          if (selector === "input") return input;
          if (selector === "h1") return heading;
          return { setAttribute() {} };
        },
        querySelectorAll: (selector: string) => (selector === "#language button" ? [toggle] : []),
      };
      runInNewContext(script!, { document, navigator: { languages } });
      expect(document.documentElement.lang).toBe(expected);
      expect(heading.textContent).toBe(expected === "ja" ? "APIの参照関係" : "API references");
      toggle.onclick();
      expect(heading.textContent).toBe("APIの参照関係");
      expect(input.value).toBe("seo.related");
    }
  });

  it("uses API names for navigation and disambiguates matching names by endpoint", () => {
    const html = renderSchemaDiagramHtml(
      buildSchemaDiagramModel([
        { endpoint: "news", name: "記事", api: {} },
        { endpoint: "blogs", name: "記事", api: {} },
        { endpoint: "authors", name: "著者", api: {} },
        { endpoint: "settings", api: {} },
      ]),
    );
    const nav = html.match(/<nav[^>]*>([\s\S]*?)<\/nav>/)?.[1];
    expect(nav).toContain("記事 (news)");
    expect(nav).toContain("記事 (blogs)");
    expect(nav).toContain("<span>著者</span>");
    expect(nav).toContain("<span>settings</span>");
  });

  it("escapes HTML in names", () => {
    const model = buildSchemaDiagramModel([
      {
        endpoint: "blogs",
        name: "<script>alert(1)</script>",
        api: { apiFields: [{ fieldId: "title", name: "<b>Title</b>", kind: "text" }] },
      },
    ]);
    const html = renderSchemaDiagramHtml(model);
    expect(html).not.toContain("<script>alert(1)</script>");
    expect(html).toContain("&lt;script&gt;");
    expect(html).toContain("&lt;b&gt;Title&lt;/b&gt;");
  });
});
