import { execFile } from "node:child_process";
import { accessSync, constants } from "node:fs";

const SERVICE_NAME = "mcms-cli";
const SECURITY_COMMAND = "/usr/bin/security";

type KeytarModule = {
  getPassword(service: string, account: string): Promise<string | null>;
  setPassword(service: string, account: string, password: string): Promise<void>;
};

async function loadKeytar(verbose = false): Promise<KeytarModule | null> {
  try {
    const mod = await import("keytar");
    return (mod.default ?? mod) as KeytarModule;
  } catch (error) {
    logVerbose(verbose, "keytar is unavailable", error);
    return null;
  }
}

function getAccount(serviceDomain: string): string {
  return `service:${serviceDomain}`;
}

function getProfileAccount(profile: string): string {
  return `profile:${profile}`;
}

// keytar is an optional native dependency, so package managers that skip
// optional dependencies or install scripts (for example mise's npm backend)
// leave it missing and every stored key becomes unreadable. On macOS the
// system `security` command reaches the same keychain with no extra
// dependency, so it is used whenever keytar is unavailable.
function securityCommand(): string | null {
  const override = process.env.MCMS_CLI_SECURITY_COMMAND;
  if (override) {
    return override;
  }
  if (process.platform !== "darwin") {
    return null;
  }
  try {
    accessSync(SECURITY_COMMAND, constants.X_OK);
    return SECURITY_COMMAND;
  } catch {
    return null;
  }
}

function runSecurity(
  command: string,
  args: string[],
  stdin?: string,
): Promise<{ stdout: string; code: number | null }> {
  return new Promise((resolve) => {
    const child = execFile(command, args, { encoding: "utf8" }, (error, stdout) => {
      const code =
        error && typeof (error as { code?: unknown }).code === "number"
          ? ((error as { code: number }).code as number)
          : error
            ? null
            : 0;
      resolve({ stdout: stdout ?? "", code });
    });
    if (stdin !== undefined) {
      child.stdin?.end(stdin);
    }
  });
}

async function readWithSecurity(account: string, verbose: boolean): Promise<string | null> {
  const command = securityCommand();
  if (!command) {
    return null;
  }
  const { stdout, code } = await runSecurity(command, [
    "find-generic-password",
    "-s",
    SERVICE_NAME,
    "-a",
    account,
    "-w",
  ]);
  if (code !== 0) {
    // Exit code 44 means the item does not exist; anything else is a failure.
    if (code !== 44) {
      logVerbose(verbose, `security find-generic-password failed for ${account}`, `exit ${code}`);
    }
    return null;
  }
  const password = stdout.replace(/\r?\n$/, "");
  return password === "" ? null : password;
}

function quoteForSecurityInteractive(value: string): string {
  return `"${value.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}

async function saveWithSecurity(
  account: string,
  apiKey: string,
  verbose: boolean,
): Promise<boolean> {
  const command = securityCommand();
  if (!command) {
    return false;
  }
  // Interactive mode reads the command from stdin, so the API key never
  // appears in the process list.
  const line = [
    "add-generic-password",
    "-U",
    "-s",
    quoteForSecurityInteractive(SERVICE_NAME),
    "-a",
    quoteForSecurityInteractive(account),
    "-w",
    quoteForSecurityInteractive(apiKey),
  ].join(" ");
  const { code } = await runSecurity(command, ["-i"], `${line}\n`);
  if (code !== 0) {
    logVerbose(verbose, `security add-generic-password failed for ${account}`, `exit ${code}`);
    return false;
  }
  return true;
}

async function readPassword(account: string, verbose: boolean): Promise<string | null> {
  const keytar = await loadKeytar(verbose);
  if (keytar) {
    try {
      const password = await keytar.getPassword(SERVICE_NAME, account);
      if (password) {
        return password;
      }
    } catch (error) {
      logVerbose(verbose, `failed to read API key for ${account}`, error);
    }
  }
  return readWithSecurity(account, verbose);
}

async function savePassword(
  account: string,
  apiKey: string,
  verbose: boolean,
): Promise<{ stored: boolean; reason?: string }> {
  const keytar = await loadKeytar(verbose);
  if (keytar) {
    try {
      await keytar.setPassword(SERVICE_NAME, account, apiKey);
      return { stored: true };
    } catch (error) {
      logVerbose(verbose, `failed to save API key for ${account}`, error);
    }
  }
  if (await saveWithSecurity(account, apiKey, verbose)) {
    return { stored: true };
  }
  return {
    stored: false,
    reason: keytar || securityCommand() ? "keychain_write_failed" : "keychain_unavailable",
  };
}

export async function canUseKeychain(verbose = false): Promise<boolean> {
  if (securityCommand()) {
    return true;
  }
  const keytar = await loadKeytar(verbose);
  return keytar !== null;
}

export async function saveApiKey(
  serviceDomain: string,
  apiKey: string,
  verbose = false,
): Promise<{ stored: boolean; reason?: string }> {
  return savePassword(getAccount(serviceDomain), apiKey, verbose);
}

export async function readApiKey(serviceDomain: string, verbose = false): Promise<string | null> {
  return readPassword(getAccount(serviceDomain), verbose);
}

export async function saveApiKeyForProfile(
  profile: string,
  apiKey: string,
  verbose = false,
): Promise<{ stored: boolean; reason?: string }> {
  return savePassword(getProfileAccount(profile), apiKey, verbose);
}

export async function readApiKeyForProfile(
  profile: string,
  verbose = false,
): Promise<string | null> {
  return readPassword(getProfileAccount(profile), verbose);
}

function logVerbose(verbose: boolean, message: string, error: unknown): void {
  if (!verbose) {
    return;
  }

  const detail = error instanceof Error ? error.message : String(error);
  process.stderr.write(`[auth-store] ${message}: ${detail}\n`);
}
