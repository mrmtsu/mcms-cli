import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { MCMS_CLI_SKILL_SOURCES, renderMcmsCliSkill } from "../../src/core/agent-skill.js";

describe("agent skill", () => {
  it("renders source metadata for stale checks", () => {
    const skill = renderMcmsCliSkill();

    expect(skill).toContain("metadata:");
    expect(skill).toContain("generatedBy: scripts/generate-skill.ts");
    for (const source of MCMS_CLI_SKILL_SOURCES) {
      expect(skill).toContain(`- ${source}`);
    }
  });

  it("tells agents to verify state before retrying an unknown-outcome write", () => {
    const skill = renderMcmsCliSkill();

    expect(skill).toContain("Outcome may be unknown");
    expect(skill).toContain("do not re-run it blindly");
    expect(skill).not.toContain("Retry with adjusted timeout/retry options |");
    // Exit code 1 also covers partial bulk/import failure, so it must not
    // tell agents to simply re-run.
    expect(skill).toContain("partial results");
    expect(skill).toContain("verify remote state before retrying");
    expect(skill).not.toContain("Re-run with --verbose and inspect details");
    expect(skill).not.toContain("Re-read content state, then retry");
  });

  it("matches the checked-in skill file", () => {
    const expected = `${renderMcmsCliSkill()}\n`;
    const actual = readFileSync(resolve(process.cwd(), "skills/mcms-cli/SKILL.md"), "utf8");

    expect(actual).toBe(expected);
  });
});
