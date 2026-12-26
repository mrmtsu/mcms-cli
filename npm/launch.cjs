#!/usr/bin/env node
// Only npm users run this adapter. Native packages contain the release executable.
const { spawnSync } = require("node:child_process");
const { dirname, join } = require("node:path");
const pkg = require("../package.json");

function executable(os, cpu) {
  const name = pkg.name + "-" + os + "-" + cpu;
  if (!Object.hasOwn(pkg.optionalDependencies, name)) {
    throw Error("Unsupported platform " + os + "/" + cpu + ". See " + pkg.homepage);
  }
  let manifest;
  try {
    manifest = require.resolve(name + "/package.json");
    const installed = require(manifest);
    if (installed.name !== name || installed.version !== pkg.version) throw Error();
  } catch {
    throw Error(
      "Missing " + name + "@" + pkg.version + ". Reinstall with --include=optional " +
      "or use the matching GitHub Releases binary. Linux requires glibc."
    );
  }
  return join(dirname(manifest), os === "win32" ? "microcms.exe" : "microcms");
}

if (require.main === module) {
  try {
    const bin = executable(process.platform, process.arch);
    const result = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });
    if (result.error) {
      throw Error("Cannot start microcms (" + result.error.code + "). Check the executable and system libraries.");
    }
    if (result.signal) process.kill(process.pid, result.signal);
    process.exitCode = result.status ?? 1;
  } catch (error) {
    console.error("[mcms-cli] " + error.message);
    process.exitCode = 1;
  }
}

module.exports = executable;
