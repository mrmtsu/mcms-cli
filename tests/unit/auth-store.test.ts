import { mkdtempSync, readFileSync, writeFileSync, chmodSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// Simulate an install where the optional keytar dependency is missing or
// unusable, as happens with package managers that skip optional native
// dependencies.
vi.mock("keytar", () => ({
  default: {
    getPassword: async () => null,
    setPassword: async () => {
      throw new Error("keytar unavailable");
    },
  },
}));

import {
  canUseKeychain,
  readApiKey,
  readApiKeyForProfile,
  saveApiKey,
  saveApiKeyForProfile,
} from "../../src/core/auth-store.js";

const FAKE_SECURITY = `#!/usr/bin/env node
const fs = require("node:fs");
const storePath = process.env.FAKE_SECURITY_STORE;
const store = fs.existsSync(storePath) ? JSON.parse(fs.readFileSync(storePath, "utf8")) : {};
const args = process.argv.slice(2);
function unquote(value) {
  return value.replace(/\\\\(.)/g, "$1");
}
if (args[0] === "find-generic-password") {
  const account = args[args.indexOf("-a") + 1];
  if (!(account in store)) process.exit(44);
  process.stdout.write(store[account] + "\\n");
} else if (args[0] === "-i") {
  let input = "";
  process.stdin.on("data", (chunk) => (input += chunk));
  process.stdin.on("end", () => {
    const match = input.match(/-a "((?:\\\\.|[^"\\\\])*)" -w "((?:\\\\.|[^"\\\\])*)"/);
    if (!match) process.exit(1);
    store[unquote(match[1])] = unquote(match[2]);
    fs.writeFileSync(storePath, JSON.stringify(store));
  });
} else {
  process.exit(1);
}
`;

// The fixture is a POSIX executable, like the macOS security command.
describe.skipIf(process.platform === "win32")("auth store security command fallback", () => {
  let dir: string;
  let storePath: string;

  beforeEach(() => {
    dir = mkdtempSync(join(tmpdir(), "mcms-cli-auth-store-"));
    storePath = join(dir, "store.json");
    const scriptPath = join(dir, "security");
    writeFileSync(scriptPath, FAKE_SECURITY);
    chmodSync(scriptPath, 0o755);
    process.env.MCMS_CLI_SECURITY_COMMAND = scriptPath;
    process.env.FAKE_SECURITY_STORE = storePath;
  });

  afterEach(() => {
    delete process.env.MCMS_CLI_SECURITY_COMMAND;
    delete process.env.FAKE_SECURITY_STORE;
  });

  it("reports the keychain as usable through the security command", async () => {
    await expect(canUseKeychain()).resolves.toBe(true);
  });

  it("saves and reads back a profile key without keytar", async () => {
    await expect(saveApiKeyForProfile("y-brew", "test-api-key")).resolves.toEqual({
      stored: true,
    });
    await expect(readApiKeyForProfile("y-brew")).resolves.toBe("test-api-key");
    const store = JSON.parse(readFileSync(storePath, "utf8")) as Record<string, string>;
    expect(store["profile:y-brew"]).toBe("test-api-key");
  });

  it("saves and reads back a service key without keytar", async () => {
    await expect(saveApiKey("example", "service-key")).resolves.toEqual({ stored: true });
    await expect(readApiKey("example")).resolves.toBe("service-key");
  });

  it("returns null for a missing key", async () => {
    expect(existsSync(storePath)).toBe(false);
    await expect(readApiKeyForProfile("missing")).resolves.toBeNull();
  });
});
