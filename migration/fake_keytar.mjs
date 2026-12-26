// Override optional keytar in the isolated TS baseline, including its fallback.
// The fake records account names only. Both adapters share the same markers.
import { registerHooks } from "node:module";
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";

registerHooks({
  resolve(specifier, context, next) {
    if (specifier === "keytar") return { url: import.meta.url, shortCircuit: true };
    return next(specifier, context);
  },
});

function marker(service, account) {
  if (process.env.FAKE_MODE !== "keytar") throw Error("keytar unavailable");
  if (service !== "mcms-cli" || !/^(profile|service):[a-z]+$/.test(account)) throw Error("Unexpected account");
  return join(process.env.FAKE_STORE, account);
}

export default {
  async getPassword(service, account) {
    return existsSync(marker(service, account)) ? process.env.FAKE_KEY : null;
  },
  async setPassword(service, account, key) {
    if (key !== process.env.FAKE_KEY) throw Error("Unexpected key");
    writeFileSync(marker(service, account), "");
  },
};
