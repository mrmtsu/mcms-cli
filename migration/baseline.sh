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
npm ci --include=dev --ignore-scripts --no-audit
# Keep platform-specific optional packages needed by Vitest, disable keytar.
# Keep the .d.ts file until typecheck completes. No native .node can be loaded.
test ! -e node_modules/keytar/build/Release/keytar.node
mkdir home temp
# Isolate the extensionless CommonJS security fake from the parent ESM package.
echo '{"type":"commonjs"}' >temp/package.json
chmod +x tests/fixtures/mock-doc-mcp-server.js
env -i PATH="$(node -p 'require("node:path").dirname(process.execPath)'):$PATH" HOME="$dest/home" TMPDIR="$dest/temp" \
    MCMS_CLI_SECURITY_COMMAND="$dest/missing-security" MICROCMS_DOC_MCP_COMMAND="$dest/tests/fixtures/mock-doc-mcp-server.js" \
    MICROCMS_CLI_CONFIG_HOME="$dest/home" npm run check:ci
if [ -d node_modules/keytar ]; then mv node_modules/keytar keytar-disabled; fi
