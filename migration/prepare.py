"""Adapt the isolated, built baseline to run tests against either CLI."""
import pathlib,sys,subprocess
base=pathlib.Path(sys.argv[1]).resolve()
if not (base/'dist/cli.js').is_file() or (base/'.git').exists():
    raise SystemExit("Use a built baseline archive")
subprocess.run(["node", "--input-type=module", "-e", """
import assert from 'node:assert/strict';
assert.throws(() => import.meta.resolve('keytar'), {code:'ERR_MODULE_NOT_FOUND'});
"""], cwd=base, check=True)
f=base/'tests/helpers/run-cli.ts'
s=f.read_text()
s=s.replace('resolve(process.cwd(), "src/cli.ts")','resolve(process.cwd(), "dist/cli.js")')
s=s.replace('spawnSync(process.execPath, ["--import", "tsx", CLI_ENTRY, ...args]', '''spawnSync(process.env.MCMS_BIN ?? process.execPath, process.env.MCMS_BIN ? args : [CLI_ENTRY, ...args]''')
s=s.replace('...process.env,','''PATH: process.env.PATH,
      HOME: configRoot,
      USERPROFILE: configRoot,
      SystemRoot: process.env.SystemRoot,
      MCMS_CLI_SECURITY_COMMAND: resolve(process.cwd(), "missing-security"),
      MICROCMS_CONTENT_API_BASE_URL: "http://127.0.0.1:1",
      MICROCMS_MANAGEMENT_API_BASE_URL: "http://127.0.0.1:1",
      MICROCMS_DOC_MCP_COMMAND: resolve(process.cwd(), "tests/fixtures/mock-doc-mcp-server.js"),''')
assert 'process.env.MCMS_BIN' in s
f.write_text(s)
(base/'tests/fixtures/mock-doc-mcp-server.js').chmod(0o755)
v=base/'tests/e2e/exit-codes.test.ts'
v.write_text(v.read_text().replace('toBe(pkg.version)', 'toBe(process.env.MCMS_EXPECT_VERSION ?? pkg.version)'))
import shutil
for name in ('record.mjs','frozen.mjs'):
    shutil.copy(pathlib.Path(__file__).with_name(name),base/name)
src=f.read_text()
if 'const capture =' not in src:
    src='''import { expect } from "vitest";
import { watch } from "../../record.mjs";
'''+src.replace('  const result = spawnSync(','''  const state = expect.getState()
  const capture = process.env.MCMS_TRACE && watch(args,env,configRoot,options.stdin,{file:state.testPath?.split("/tests/").pop(), name:state.currentTestName})
  const result = spawnSync(''').replace('  return {\n    code:', '  if (capture) capture(result);\n  return {\n    code:').replace('[CLI_ENTRY, ...args]', '[...(process.env.MCMS_TRACE ? ["--import", "./frozen.mjs"] : []),CLI_ENTRY, ...args]')
    f.write_text(src)
