import { Command } from "commander";
import { buildSchemaDiagramModel } from "../core/schema-diagram.js";
import { moveSelection, renderTuiFrame } from "../core/tui.js";
import { CliError } from "../core/errors.js";
import { EXIT_CODE } from "../core/exit-codes.js";
import { parseEndpointsOption, pullRemoteSchemas, readBundle } from "./schema.js";
import { withCommandContext } from "./utils.js";

type TuiOptions = {
  schema?: string;
  endpoints?: string;
};

export function registerTuiCommand(program: Command): void {
  program
    .command("tui")
    .description("Browse API references interactively in the terminal")
    .option("--schema <path>", "read a local schema pull bundle instead of the remote service")
    .option("--endpoints <list>", "limit source schemas to these endpoints")
    .action(
      withCommandContext(async (ctx, options: TuiOptions) => {
        if (ctx.json) {
          throw new CliError({
            code: "INVALID_INPUT",
            message: "The tui command is interactive and does not support --json.",
            exitCode: EXIT_CODE.INVALID_INPUT,
          });
        }
        const selected = parseEndpointsOption(options.endpoints);
        const remote = options.schema
          ? await readBundle(options.schema, selected)
          : await pullRemoteSchemas(ctx, selected);
        const model = buildSchemaDiagramModel(remote.apis);
        const serviceDomain = remote.serviceDomain ?? ctx.serviceDomain ?? null;

        let index = 0;
        const frame = () =>
          renderTuiFrame(model, index, {
            width: process.stdout.columns ?? 100,
            height: process.stdout.rows ?? 32,
            serviceDomain,
          });

        if (!process.stdin.isTTY || !process.stdout.isTTY) {
          process.stdout.write(frame() + "\n");
          return;
        }

        const stdin = process.stdin;
        const stdout = process.stdout;
        const draw = () => stdout.write("\x1b[H" + frame());
        stdout.write("\x1b[?1049h\x1b[?25l");
        stdin.setRawMode(true);
        stdin.resume();
        stdin.setEncoding("utf8");
        draw();
        stdout.on("resize", draw);
        try {
          await new Promise<void>((resolve) => {
            stdin.on("data", (key: string) => {
              if (key === "q" || key === "\x03" || key === "\x1b") {
                resolve();
                return;
              }
              if (key === "\x1b[B" || key === "j") {
                index = moveSelection(index, 1, model.endpoints.length);
                draw();
              } else if (key === "\x1b[A" || key === "k") {
                index = moveSelection(index, -1, model.endpoints.length);
                draw();
              }
            });
          });
        } finally {
          stdout.off("resize", draw);
          stdin.setRawMode(false);
          stdin.pause();
          stdout.write("\x1b[?25h\x1b[?1049l");
        }
      }),
    );
}
