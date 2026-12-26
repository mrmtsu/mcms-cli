"""Convert an explicit baseline trace to a *candidate*, for diff and review."""
import json,sys,pathlib
src=pathlib.Path(sys.argv[1])
out=pathlib.Path(sys.argv[2])
if out.exists(): raise SystemExit("Refusing to overwrite a fixture. Review a new candidate.")
cases=[json.loads(p.read_text()) for p in src.glob("*.json")]
assert len({(c['test']['file'],c['test']['name']) for c in cases})==137
assert len(cases)==199
for c in cases:
    assert all(x.startswith('$ROOT/p') and '..' not in x.split('/') for x in (*c['before'],*c['after']))
    assert set(c['env']) <= {'HOME','USERPROFILE','MICROCMS_PROFILE','MICROCMS_CONTENT_MOCK_FILE','MICROCMS_SERVICE_DOMAIN','MICROCMS_API_KEY','MICROCMS_DOC_MCP_COMMAND','MICROCMS_CONTENT_ALL_MAX_ITEMS'}
    if '--json' in c['args'] and c['stdout'].startswith('{'):
        assert json.loads(c['stdout'])['ok'] is True
    if c['stderr'].startswith('{'):
        assert json.loads(c['stderr'])['ok'] is False
    assert c['status'] in range(7)
out.write_text(json.dumps(sorted(cases,key=lambda c:json.dumps(c,sort_keys=True)),indent=2,ensure_ascii=False)+'\n')
