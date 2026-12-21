import { buildTaskGuide } from "./task-workflow.js";

const SKILL_DESCRIPTION =
  "Safely automate microCMS (Japanese headless CMS) operations in AI/CI workflows. Use when you need API creation, schema-first content CRUD, bulk/import with dry-run validation, status/created-by changes, and machine-readable branching via `microcms ... --json`.";

export const MCMS_CLI_SKILL_SOURCES = [
  "README.md",
  "docs/CLI_SPECIFICATION.md",
  "src/core/task-workflow.ts",
  "skills/mcms-cli/references/setup-and-auth.md",
  "skills/mcms-cli/references/safe-workflows.md",
  "skills/mcms-cli/references/bulk-and-import.md",
  "skills/mcms-cli/references/docs-and-search.md",
] as const;

const QUICK_START_COMMANDS = [
  'microcms search "api schema" --scope all --json                          # discover commands/docs first',
  'microcms docs get --category management-api --file "APIスキーマ取得API（フィールド定義やカスタムフィールド）.md" --json',
  "microcms auth status --json",
  "microcms config doctor --json",
  "microcms schema pull --out microcms-schema.json --json                    # microCMS proprietary format",
  "microcms schema pull --format api-export --endpoints blogs --out blogs-api-schema.json --json",
  "microcms schema pull --format json-schema --out schema.json --json        # JSON Schema (draft-07)",
  "microcms schema pull --format json-schema --include-extensions --out schema.json --json",
  "microcms api schema export blogs --out blogs-api-schema.json --json       # discoverable alias for single-endpoint export",
  "microcms api create --file api-schema.json --dry-run --json",
  "microcms api create --file api-schema.json --json",
  "microcms validate blogs --file payload.json --json",
  "microcms content doctor --json                                                   # read-only health checks over existing contents",
  "microcms media unused --json                                                     # media not referenced by published contents: candidates only (read-only)",
  "microcms content snapshot --out snapshot.json --json                             # save contents+schemas for offline analysis (read-only)",
  "microcms content references categories <contentId> --json                        # who references this content (read-only)",
  "microcms content references categories <contentId> --snapshot snapshot.json --json  # same, offline from a snapshot",
  "microcms content merge-plan categories --from <id> --to <id> --json              # simulate a merge, writes nothing",
  "microcms content merge-plan categories --from <id> --to <id> --snapshot snapshot.json --json  # same, offline",
  "microcms content graph --json                                                   # real-data reference graph: nodes, edges, aggregates (read-only)",
  "microcms content graph --snapshot snapshot.json --json                          # same, offline from a snapshot",
  "microcms content snapshot diff before.json after.json --json                   # what changed between two snapshots (offline, read-only)",
  "microcms content create blogs --file payload.json --dry-run --json",
  "microcms content create blogs --file payload.json --json",
] as const;

const EXIT_CODES = [
  { code: "0", meaning: "Success", action: "Proceed to the next step" },
  { code: "2", meaning: "Invalid input", action: "Fix payload/options and retry" },
  { code: "3", meaning: "Auth error", action: "Re-check auth resolution" },
  {
    code: "4",
    meaning: "Permission error",
    action: "Verify API key scope and endpoint permissions",
  },
  {
    code: "5",
    meaning: "Network/timeout",
    action:
      "Outcome may be unknown: for writes, verify state before retrying (list to check existence after create, read back after update/delete); retry reads with adjusted timeout/retry options",
  },
  {
    code: "6",
    meaning: "Conflict",
    action:
      "Re-read content state and resolve the conflict; retry only when repeating the write is safe",
  },
  {
    code: "1",
    meaning: "Unknown error",
    action:
      "Inspect error details and partial results (bulk/import may have partly succeeded). For writes, verify remote state before retrying; use --verbose only when safe to repeat",
  },
] as const;

const WORKFLOW_TASK_IDS = [
  "docs-read-spec",
  "api-schema-inspect",
  "api-schema-export",
  "api-schema-import-compat",
  "api-create",
  "content-create",
  "content-update",
  "content-delete",
  "content-import",
  "content-bulk",
  "content-status-set",
] as const;

export function renderMcmsCliSkill(): string {
  const lines: string[] = [];

  lines.push("---");
  lines.push("name: mcms-cli");
  lines.push(`description: ${SKILL_DESCRIPTION}`);
  lines.push("metadata:");
  lines.push("  generatedBy: scripts/generate-skill.ts");
  lines.push("  sources:");
  for (const source of MCMS_CLI_SKILL_SOURCES) {
    lines.push(`    - ${source}`);
  }
  lines.push("---");
  lines.push("");
  lines.push(
    "<!-- Generated file. Edit the referenced sources and re-run `npm run skill:generate`. -->",
  );
  lines.push("");
  lines.push("# mcms-cli Skill");
  lines.push("");
  lines.push("Always run microCMS write operations with `--json` and `--dry-run` first.");
  lines.push("");
  lines.push("## Quick start");
  lines.push("");
  lines.push("```bash");
  lines.push(...QUICK_START_COMMANDS);
  lines.push("```");
  lines.push("");
  lines.push("## Non-negotiable rules");
  lines.push("");
  lines.push("1. Always add `--json` for machine decisions.");
  lines.push("2. Always run write commands with `--dry-run` before real execution.");
  lines.push(
    "3. Always validate before create/update/import/bulk; `api create` validates its API creation payload file before the write.",
  );
  lines.push("4. Prefer `--strict-warnings` for `content import` and `content bulk`.");
  lines.push("5. Decide success by both `.ok` and process exit code.");
  lines.push("6. Keep `meta.requestId` in logs for incident analysis.");
  lines.push(
    "7. If a write times out or its outcome is unknown, do not re-run it blindly: first verify the current state (list to check whether a create landed, read back after update/delete/status changes), then retry only what is still missing.",
  );
  lines.push(
    "8. Before deleting or unpublishing, check who references the target (`content references` / `media unused`); after a write, read back and confirm the goal was reached, not just that the command succeeded.",
  );
  lines.push("");
  lines.push("## Exit code policy");
  lines.push("");
  lines.push("| Code | Meaning | Agent action |");
  lines.push("|------|---------|--------------|");
  for (const row of EXIT_CODES) {
    lines.push(`| \`${row.code}\` | ${row.meaning} | ${row.action} |`);
  }
  lines.push("");
  lines.push("## Error recovery fields");
  lines.push("");
  lines.push(
    "Every error JSON carries `outcome`, `safeToRepeat`, and `nextAction` next to `code`/`message`/`retryable`, so branching does not depend on prose:",
  );
  lines.push("");
  lines.push(
    "- `outcome`: `not-started` (rejected before any change could happen), `failed` (the server definitively rejected it; nothing landed), `partial` (some operations landed, others did not), or `unknown` (the change may or may not have landed, e.g. a write timeout).",
  );
  lines.push(
    "- `safeToRepeat`: re-running the same command cannot duplicate or compound a change that may already have landed. It does not promise success; an auth error is safe to repeat but will fail again until credentials are fixed.",
  );
  lines.push(
    "- `nextAction.code`: `fix-input`, `fix-credentials`, `fix-permissions`, `fix-environment`, `resolve-conflict`, `retry`, `verify-state`, or `inspect-details`, with a human-readable `nextAction.message`.",
  );
  lines.push(
    "- `retryable` only says the failure looks transient. When `safeToRepeat` is `false`, verify the current state first (list/read back) even if `retryable` is `true`. Bulk/import partial failures also carry an aggregate `recovery` (bulk) or `details.importProgress` (import) showing how far execution got.",
  );
  lines.push("");
  lines.push("## JSON gate template");
  lines.push("");
  lines.push("```bash");
  lines.push("run_mcms() {");
  lines.push("  local out");
  lines.push('  out=$(microcms "$@" --json 2>&1) || {');
  lines.push("    printf '%s\\n' \"$out\" >&2");
  lines.push("    return 1");
  lines.push("  }");
  lines.push("  printf '%s\\n' \"$out\" | jq -e '.ok == true' >/dev/null || {");
  lines.push("    printf '%s\\n' \"$out\" | jq .");
  lines.push("    return 1");
  lines.push("  }");
  lines.push("  printf '%s\\n' \"$out\"");
  lines.push("}");
  lines.push("```");
  lines.push("");
  lines.push("## Read references on demand");
  lines.push("");
  lines.push("- Setup and auth: [references/setup-and-auth.md](references/setup-and-auth.md)");
  lines.push(
    "- Safe CRUD workflow and anti-patterns: [references/safe-workflows.md](references/safe-workflows.md)",
  );
  lines.push(
    "- Bulk/import contracts and recovery: [references/bulk-and-import.md](references/bulk-and-import.md)",
  );
  lines.push(
    "- Docs/search/spec and agent-browser loop: [references/docs-and-search.md](references/docs-and-search.md)",
  );
  lines.push("");
  lines.push(
    "Always prefer the CLI docs/search/task/spec surface before reaching for any external tool.",
  );
  lines.push("");
  lines.push("## Built-in safe task workflows");
  lines.push("");
  lines.push("These sections are derived from the built-in `microcms task guide` data.");
  lines.push("");

  for (const taskId of WORKFLOW_TASK_IDS) {
    const guide = buildTaskGuide(taskId);
    if (!guide) {
      throw new Error(`Unknown task guide: ${taskId}`);
    }

    lines.push(`### \`${guide.id}\` - ${guide.title}`);
    lines.push("");
    lines.push(guide.summary);
    lines.push("");
    lines.push(`Risk: \`${guide.riskLevel}\``);
    lines.push(`Requires confirmation: \`${guide.requiresConfirmation ? "yes" : "no"}\``);
    lines.push("");

    for (const step of guide.steps) {
      lines.push(`${step.index}. \`${step.command}\``);
      lines.push(
        `   Risk: \`${step.riskLevel}\`, confirmation: \`${step.requiresConfirmation ? "yes" : "no"}\``,
      );
      if (step.confirmationReason) {
        lines.push(`   Reason: ${step.confirmationReason}`);
      }
      if (step.note) {
        lines.push(`   Note: ${step.note}`);
      }
    }

    lines.push("");
  }

  lines.push("## Visualizing investigation results");
  lines.push("");
  lines.push(
    "mcms-cli returns structured JSON; presentation is up to you. When a user needs to understand or decide, propose or generate a visualization from the JSON instead of pasting raw output:",
  );
  lines.push("");
  lines.push(
    "- Understand API relationships: a reference diagram (`schema relations` / `schema diagram`).",
  );
  lines.push(
    "- See where real contents are used: a reference graph (`content graph`) or reverse-lookup list (`content references`).",
  );
  lines.push(
    "- Check the impact of a change: a before/after comparison (`content merge-plan`, `content doctor`).",
    "- Review cleanup candidates: a checklist of findings and unreferenced media candidates (`content doctor`, `media unused`). Candidates are for review only; media referenced only by drafts or from outside microCMS still appear, so never treat the list as a deletion decision.",
  );
  lines.push(
    "- Choose among candidates: an interactive UI. Recompute from a snapshot or already-fetched JSON as the selection changes; do not re-fetch on every toggle (`content snapshot`, then `--snapshot`).",
  );
  lines.push("- Share with a team: a single self-contained HTML file.");
  lines.push("- Check continuously: a CI report.");
  lines.push("");
  lines.push(
    "Choose the rendering technology from the runtime environment and the user's preference; do not depend on one specific UI library. Whatever you render:",
  );
  lines.push("");
  lines.push(
    "- Never present unchecked data as zero. Carry the investigation scope and uncertainty into the view: show what was checked, what was not, and why (`unknownEndpoints`, `scope`, `warnings`).",
  );
  lines.push(
    "- Keep selection separate from execution approval. A choice made in a generated UI is not permission to write; execution still goes through `--dry-run` and separate confirmation.",
  );
  lines.push(
    "- Show display names, not IDs alone. `content references`, `content merge-plan` and `content graph` include `displayName` for the target and each referencing content, with `displayNameStatus` (`resolved` / `none` / `not-found` / `unknown`) saying why a name is missing; merge-plan also carries an `entities` dictionary nested by endpoint (`entities[endpoint][contentId]`) labelling every id in its before/after lists, so labels never need a second lookup. If other JSON has IDs without display names, resolve names before showing candidates. Do not make the user judge by ID alone.",
    "- To offer merge candidates (for example which categories to consolidate), take them from `content graph` nodes filtered to the endpoint, using each node's `displayName`, `referencingContents` and `incomingEdges` to rank them; then simulate the chosen pair with `content merge-plan --from <id> --to <id>` (add `--only-changed` when only the affected contents matter, and read `filter.returnedContents` against the unfiltered `summary`). Both steps work offline from one snapshot.",
  );
  lines.push("");
  lines.push("## Notes for this repository");
  lines.push("");
  lines.push(
    "- Use `docs/CLI_SPECIFICATION.md` as the primary source of truth for command behavior.",
  );
  lines.push(
    "- Assume the JSON envelope contract: `ok/data/meta` for success, `ok/error/meta` for failure.",
  );
  lines.push(
    "- The packaged skill is derived from repository sources and should be regenerated, not hand-edited.",
  );
  lines.push("");

  return lines.join("\n");
}
