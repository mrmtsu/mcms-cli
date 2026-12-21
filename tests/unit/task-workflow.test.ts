import { describe, expect, it } from "vitest";
import {
  buildTaskGuide,
  listTaskCatalog,
  renderTaskGuideMarkdown,
  suggestTasks,
} from "../../src/core/task-workflow.js";

describe("task workflow core", () => {
  it("includes confirmation metadata in task catalog", () => {
    const catalog = listTaskCatalog();
    const deletion = catalog.find((task) => task.id === "content-delete");
    expect(deletion).toBeTruthy();
    expect(deletion?.requiresConfirmation).toBe(true);
    expect(deletion?.riskLevel).toBe("high");
  });

  it("suggests delete workflow from query", () => {
    const suggestions = suggestTasks("delete", 5);
    expect(suggestions.length).toBeGreaterThan(0);
    expect(suggestions[0].id).toBe("content-delete");
    expect(suggestions[0].stepsPreview.join("\n")).toContain("--dry-run");
  });

  it("suggests schema export workflow from query", () => {
    const suggestions = suggestTasks("schema export", 5);
    expect(suggestions.length).toBeGreaterThan(0);
    expect(suggestions[0].id).toBe("api-schema-export");
    expect(suggestions[0].stepsPreview.join("\n")).toContain("api schema export");
  });

  it("suggests API creation workflow from query", () => {
    const suggestions = suggestTasks("create api", 5);
    expect(suggestions.length).toBeGreaterThan(0);
    expect(suggestions[0].id).toBe("api-create");
    expect(suggestions[0].stepsPreview.join("\n")).toContain("api create");
  });

  it("builds markdown guide with risk/confirmation details", () => {
    const guide = buildTaskGuide("content-delete");
    expect(guide).not.toBeNull();
    expect(guide?.requiresConfirmation).toBe(true);
    expect(guide?.steps.some((step) => step.operation === "content.delete")).toBe(true);

    const markdown = renderTaskGuideMarkdown(guide!);
    expect(markdown).toContain("# Delete Content with Guardrails");
    expect(markdown).toContain("Requires confirmation");
  });

  it("builds docs-first schema guidance tasks", () => {
    const guide = buildTaskGuide("api-schema-import-compat");
    expect(guide).not.toBeNull();
    expect(guide?.riskLevel).toBe("low");
    expect(guide?.steps[0].command).toContain("docs get");
    expect(guide?.steps[1].command).toContain("schema pull --format api-export");
  });

  it("checks references before delete/unpublish and verifies after writes", () => {
    const deletion = buildTaskGuide("content-delete");
    const deleteCommands = deletion?.steps.map((step) => step.command) ?? [];
    const referencesIndex = deleteCommands.findIndex((command) =>
      command.includes("content references"),
    );
    const deleteIndex = deleteCommands.findIndex((command) =>
      command.includes("content delete <endpoint> <id> --json"),
    );
    expect(referencesIndex).toBeGreaterThanOrEqual(0);
    expect(referencesIndex).toBeLessThan(deleteIndex);
    expect(deleteCommands.at(-1)).toContain("content references");

    const status = buildTaskGuide("content-status-set");
    expect(status?.steps.some((step) => step.command.includes("content references"))).toBe(true);
    expect(status?.steps.at(-1)?.command).toContain("content meta get");

    const mediaDelete = buildTaskGuide("media-delete");
    expect(mediaDelete?.steps.some((step) => step.command.includes("media unused"))).toBe(true);

    const create = buildTaskGuide("content-create");
    expect(create?.steps.at(-1)?.command).toContain("content get");
    expect(create?.steps.at(-1)?.note).toContain("do not create it again blindly");
  });

  it("builds the API creation guide with confirmation metadata", () => {
    const guide = buildTaskGuide("api-create");
    expect(guide).not.toBeNull();
    expect(guide?.requiresConfirmation).toBe(true);
    expect(guide?.riskLevel).toBe("high");
    expect(guide?.steps[0].command).toContain("--dry-run");
    expect(guide?.steps[0].command).toContain("--endpoint <endpoint>");
    expect(guide?.steps[1].command).toContain("api create");
  });
});
