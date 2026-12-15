import { describe, expect, it } from "vitest";
import {
  buildSchemaDiagramModel,
  renderSchemaDiagramHtml,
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
        fieldId: "roaster",
        to: "roasters",
        multiple: false,
        required: false,
      },
      { from: "coffee_beans", fieldId: "tags", to: "tags", multiple: true, required: true },
      {
        from: "coffee_beans",
        fieldId: "seo",
        to: "coffee_beans/seoBlock",
        multiple: false,
        required: false,
      },
      {
        from: "coffee_beans/seoBlock",
        fieldId: "related",
        to: "coffee_beans",
        multiple: false,
        required: false,
      },
    ]);
  });
});

describe("renderSchemaDiagramMermaid", () => {
  it("renders an erDiagram with attributes and cardinalities", () => {
    const mermaid = renderSchemaDiagramMermaid(buildSchemaDiagramModel(apis));

    expect(mermaid).toContain("erDiagram");
    expect(mermaid).toContain('coffee_beans["コーヒー豆マスタ (coffee_beans)"] {');
    expect(mermaid).toContain('text name "豆の名前, required"');
    expect(mermaid).toContain("ウォッシュド / ナチュラル");
    expect(mermaid).toContain('text placeId UK "場所ID, unique"');
    expect(mermaid).toContain('coffee_beans }o--o| roasters : "roaster"');
    expect(mermaid).toContain('coffee_beans }o--o{ tags : "tags"');
    // Referenced endpoint outside the model becomes a stub entity.
    expect(mermaid).toContain('tags["tags"]');
    // Custom field definition becomes its own entity.
    expect(mermaid).toContain('coffee_beans_seoBlock["SEOブロック (coffee_beans/seoBlock)"] {');
    expect(mermaid).toContain('coffee_beans_seoBlock }o--o| coffee_beans : "related"');
  });

  it("sanitizes endpoint names that are not valid Mermaid entity ids", () => {
    const model = buildSchemaDiagramModel([
      { endpoint: "my-api", api: { apiFields: [{ fieldId: "title", kind: "text" }] } },
    ]);
    const mermaid = renderSchemaDiagramMermaid(model);
    expect(mermaid).toContain('my_api["my-api"] {');
  });
});

describe("renderSchemaDiagramHtml", () => {
  it("renders a standalone HTML file with boxes and edges", () => {
    const html = renderSchemaDiagramHtml(buildSchemaDiagramModel(apis), {
      serviceDomain: "example",
    });

    expect(html).toContain("<!DOCTYPE html>");
    expect(html).toContain("<title>example API schema</title>");
    expect(html).toContain("コーヒー豆マスタ");
    expect(html).toContain("relationList -&gt; tags");
    expect(html).toContain('class="badge req"');
    expect(html).toContain('class="badge uniq"');
    expect(html).toContain("ウォッシュド / ナチュラル");
    expect(html).toContain('class="edge"');
    expect(html).toContain("not included");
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
