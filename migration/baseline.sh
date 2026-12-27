#!/bin/sh
# Never use the user's working checkout as the comparison install.
set -eu
base=e731cb05217e9088a27fa0724c2b1ec0b4bb80d2
dest=${1:?supply an empty absolute directory}
case "$dest" in /*) ;; *) echo "use an absolute path" >&2; exit 1;; esac
mkdir -p "$dest"
test -z "$(ls -A "$dest")"
git archive "$base" | tar -x -C "$dest"
cd "$dest"
mkdir home temp
node_bin=$(node -p 'require("node:path").dirname(process.execPath)')
isolated() {
  env -i PATH="$node_bin:$PATH" HOME="$dest/home" USERPROFILE="$dest/home" TMPDIR="$dest/temp" \
    MCMS_CLI_SECURITY_COMMAND="$dest/missing-security" MICROCMS_DOC_MCP_COMMAND="$dest/tests/fixtures/mock-doc-mcp-server.js" \
    MICROCMS_CLI_CONFIG_HOME="$dest/home" "$@"
}
isolated npm ci --include=dev --ignore-scripts --no-audit --no-fund
# HOME does not isolate the OS credential store. Remove the entire native
# package *before* any TS runs. Keep only its declarations and a throwing
# placeholder so Node cannot fall back to a keytar installed in a parent.
mv node_modules/keytar keytar-disabled
mkdir node_modules/keytar
cp keytar-disabled/keytar.d.ts node_modules/keytar/index.d.ts
echo '{"name":"keytar","type":"commonjs"}' > node_modules/keytar/package.json
echo 'throw new Error("keytar disabled for isolated comparison")' > node_modules/keytar/index.js
isolated node --input-type=module -e '
  import assert from "node:assert/strict";
  await assert.rejects(import("keytar"), /keytar disabled for isolated comparison/);
'
# Isolate the extensionless CommonJS security fake from the parent ESM package.
echo '{"type":"commonjs"}' >temp/package.json
chmod +x tests/fixtures/mock-doc-mcp-server.js
# The original unit tests mock fetch and assert the exact production URL.
# Deny an unmocked fetch rather than replacing the origin under test.
cat > temp/no-fetch.cjs <<'JS'
globalThis.fetch = async () => { throw new Error("Unmocked fetch in archived tests") }
JS
isolated env NODE_OPTIONS="--require=\"$dest/temp/no-fetch.cjs\"" npm run check:ci
mv node_modules/keytar keytar-types-only
isolated node --input-type=module -e '
  import assert from "node:assert/strict";
  assert.throws(() => import.meta.resolve("keytar"), {code:"ERR_MODULE_NOT_FOUND"});
'
