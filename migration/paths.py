"""Complete registered command parity matrix. Run with a built archive + candidate.
Uses a fresh working tree per invocation. Neither executable can see a real profile.
"""
import json, os, subprocess, sys, tempfile, re, shutil
from datetime import datetime
from pathlib import Path
from http.server import HTTPServer, BaseHTTPRequestHandler
from threading import Thread
from shlex import split

ROOT=Path(__file__).resolve().parents[1]
CATALOG=json.loads((ROOT/'assets/commands.json').read_bytes())
SPEC=CATALOG['spec']['commands']
NODE=subprocess.check_output(['node','-p','process.execPath'],text=True).strip()
OLD=Path(sys.argv[1]).resolve()
NEW=Path(sys.argv[2]).resolve()
BASE=OLD.parent.parent
assert not (BASE/'node_modules/keytar').exists()
PATH=str(Path(NODE).parent)+os.pathsep+os.defpath
VERSION=json.loads((ROOT/'package.json').read_bytes())['version']
KEY='synthetic-comparison-only'
api={'name':'Notes','endpoint':'notes','type':'list','apiFields':[{'fieldId':'title','kind':'text','name':'Title','required':True}],'customFields':[]}
store={'nextId':4,'schemas':{'notes':api},'endpoints':{'notes':{'a':{'title':'A'},'b':{'title':'B'}}},'drafts':{'notes':{'a':{'dk':{'title':'D'}}}}}
payload={'title':'hello'}
seeds={'item.json':payload,'items.json':{'contents':[payload]},'batch.json':{'operations':[{'action':'create','endpoint':'notes','payload':payload}]},'api.json':api,'store.json':store,'mcms-cli/config.json':{'profiles':{'local':{'serviceDomain':'mock'}}}}
examples={
'auth login':'--api-key-stdin','auth profile add':'demo --service-domain mock','auth profile use':'local','auth profile remove':'local',
'api create':'--file api.json --dry-run','api info':'notes','api schema inspect':'notes','api schema export':'notes --out exported.json',
'member get':'member','completion install':'fish',
'content list':'notes','content get':'notes a','content pull':'notes --out tree','content verify':'notes --dir tree','content push':'notes --dir tree','content sync-status':'notes --dir tree',
'content snapshot':'--out captured.json','content snapshot diff':'snapshot.json snapshot.json','content references':'notes a','content merge-plan':'notes --from a --to b',
'content create':'notes --file item.json --dry-run','content update':'notes a --file item.json --dry-run','content delete':'notes a --dry-run',
'content export':'notes --out export.json','content import':'notes --file items.json --dry-run','content bulk':'--file batch.json --dry-run',
'content diff':'notes a --draft-key dk','content meta list':'notes','content meta get':'notes a','content status set':'notes a --status draft --dry-run','content created-by set':'notes a --member user --dry-run',
'media upload':'item.json --dry-run','media delete':'--url https://example.org/a.png --dry-run',
'schema pull':'--out pulled.json','schema diff':'--baseline schema.json','schema diagram':'--format mermaid','types generate':'--schema schema.json --out types.d.ts','types sync':'--out synced.d.ts',
'validate':'notes --file item.json','docs get':'--category manual --file はじめに.md','search':'schema --scope spec','task suggest':'delete','task guide':'content-delete'}
# Exercise the handler's own error in addition to global option validation.
# Reads without a failing handler are checked separately against loopback HTTP.
invalid = {
    'auth login': '--api-key-stdin --prompt',
    'auth status': '--profile ../bad',
    'auth profile add': 'name --service-domain /bad',
    'auth profile use': 'absent',
    'auth profile remove': 'absent',
    'api create': '--file missing.json --dry-run',
    'completion install': 'unknown-shell',
    'content pull': 'notes --out tree --format unknown',
    'content list': 'notes --limit 0',
    'content get': 'notes missing',
    'content doctor': '--rules missing.json',
    'content snapshot diff': 'missing.json snapshot.json',
    'content references': 'notes a --snapshot missing.json',
    'content merge-plan': 'notes --from a --to a',
    'content graph': '--snapshot missing.json',
    'content diff': 'notes missing --draft-key dk',
    'content import': 'notes --file missing.json --dry-run',
    'content bulk': '--file missing.json --dry-run',
    'content export': 'notes --out export.json --format unknown',
    'content create': 'notes --file missing.json --dry-run',
    'content update': 'notes a --file missing.json --dry-run',
    'content status set': 'notes a --status unknown --dry-run',
    'content meta list': 'notes --limit 0',
    'media list': '--limit 0',
    'media unused': '--max-examples -1',
    'media upload': 'missing.jpg --dry-run',
    'media delete': '--url invalid --dry-run',
    'schema pull': '--out pull.json --format unknown',
    'schema diff': '--baseline missing.json',
    'schema relations': '--format unknown',
    'schema diagram': '--format unknown',
    'types generate': '--schema missing.json --out types.d.ts',
    'validate': 'notes --file missing.json',
    'docs get': '--category manual --file はじめに.md --max-chars 0',
    'docs list': '--source unknown',
    'search': 'a --scope unknown',
    'task suggest': 'delete --limit 0',
    'task guide': 'unknown-task',
}

class ReadOnly(BaseHTTPRequestHandler):
    def log_message(self,*_): pass
    def do_GET(self):
        assert self.headers.get('X-MICROCMS-API-KEY')==KEY
        self.server.log.append((self.command,self.path))
        raw=json.dumps({'media':[],'totalCount':0} if '/media' in self.path else {'id':'a','contents':[],'totalCount':0}).encode()
        self.send_response(200);self.send_header('x-request-id','loopback-1')
        self.send_header('Content-Length',str(len(raw)));self.end_headers();self.wfile.write(raw)
    def reject(self):
        self.server.log.append((self.command,self.path));self.send_error(405)
    do_POST=do_PATCH=do_PUT=do_DELETE=reject

def env(path):
    return {'PATH':PATH,'HOME':str(path),'USERPROFILE':str(path),'MICROCMS_CLI_CONFIG_HOME':str(path),'MCMS_CLI_SECURITY_COMMAND':str(path/'missing-security'),'MICROCMS_DOC_MCP_COMMAND':str(BASE/'tests/fixtures/mock-doc-mcp-server.js'),'MICROCMS_API_KEY':KEY,'MICROCMS_SERVICE_DOMAIN':'mock','MICROCMS_CONTENT_MOCK_FILE':'store.json','MICROCMS_CONTENT_API_BASE_URL':origin,'MICROCMS_MANAGEMENT_API_BASE_URL':origin}
def freeze(text):
    def stamp(match):
        datetime.strptime(match[2],'%Y-%m-%dT%H:%M:%S.%fZ')
        return match[1]+'$TIME'
    return re.sub(r'("(?:checkedAt|pulledAt|exportedAt)": ?")(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)',stamp,text)
def run(folder,bin,args,bad=False):
    server.log=[]
    raw=subprocess.run([*bin,*args],env=env(folder),cwd=folder,input=(KEY+'\n').encode(),capture_output=True,timeout=15)
    assert KEY.encode() not in raw.stdout+raw.stderr
    values=[]
    for channel in [raw.stdout,raw.stderr]:
        text=freeze(channel.decode().replace(str(folder),'$ROOT'))
        if '--json' in args and text.startswith('{'):
            assert text.endswith('\n') and text.count('\n')==1
            text=json.loads(text)
            assert text['ok'] is (not bad)
            if not bad and args[0]=='spec':
                assert text['data'].pop('version')==('0.12.0' if bin[0]==NODE else VERSION)
            text=json.dumps(text,sort_keys=True)
        values.append(text)
    assert all(m=='GET' for m,_ in server.log)
    files={str(p.relative_to(folder)):freeze(p.read_text().replace(str(folder),'$ROOT')) if p.is_file() else None for p in folder.rglob('*')}
    return (raw.returncode,*values,files,server.log)

def exercise(base,args,bad=False, *, status=None):
    result=[]
    for i,b in enumerate(([NODE,str(OLD)],[str(NEW)])):
        with tempfile.TemporaryDirectory() as p:
            root=Path(p)
            shutil.copytree(base,root,dirs_exist_ok=True)
            result.append(run(root,b,args,bad))
    a,b=result
    for name,x,y in zip(['status','stdout','stderr','files','requests'],a,b):
        if x!=y:
            if isinstance(x,dict):
                dif=[k for k in x.keys() | y.keys() if x.get(k)!=y.get(k)]
                raise ValueError(f'{name} {dif}')
            off=next((i for i,(l,r) in enumerate(zip(str(x),str(y))) if l!=r),0)
            raise ValueError(f'{name}: {str(x)[off:off+100]!r} vs {str(y)[off:off+100]!r}')
    if status is not None:
        assert a[0]==status,(args,a[0])
        return
    if a[0]!=(2 if bad else 0):raise ValueError(f'unexpected status {a[0]} {a[2][:150]}')
    if '--json' in args and args[:2]!=['completion','endpoints']:assert json.loads(a[2 if bad else 1])['ok'] is (not bad)

def option_cases():
    # One handler-level check per registered option, using the same initial
    # files and synthetic credentials on both sides. Some options are already
    # mandatory in a command's base case.
    values = {
        'name': 'Example', 'endpoint': 'notes', 'type': 'list', 'service-domain': 'mock',
        'profile': 'local', 'api-key': KEY, 'id': 'a', 'ids': 'a,b', 'endpoints': 'notes',
        'interval': '0', 'limit': '1', 'offset': '1', 'orders': '-createdAt', 'q': 'a b',
        'filters': 'title[equals]A', 'fields': 'id,title', 'depth': '2', 'draft-key': 'dk',
        'max-examples': '1', 'snapshot': 'snapshot.json', 'exclude': 'missing',
        'source': 'mcp', 'category': 'manual', 'max-chars': '10', 'file-name': 'a b.png',
        'token': 'page2', 'schema': 'schema.json', 'out': 'result.txt', 'schema-out': 'copy.json',
        'retry': '1', 'timeout': '4000', 'retry-max-delay': '1234', 'select': 'id,title',
    }
    formats = {'content pull': 'managed-json', 'content export': 'json',
               'schema pull': 'json-schema', 'schema relations': 'mermaid'}
    for path, entry in CATALOG['tree'].items():
        for option in entry['options']:
            flag = next(x for x in option['flags'].split() if x.startswith('--'))
            key = flag[2:]
            if not path:
                args = ['content', 'list', 'notes']
            else:
                args = path.split() + split(examples.get(path, ''))
            if key == 'version':
                yield path, flag, [flag], False
                continue
            if key not in ('plain', 'table', 'no-color', 'select'):
                args.append('--json')
            if key == 'endpoints' and path in ('content verify', 'content push', 'content sync-status'):
                args.remove('notes')
            if key == 'all' and path == 'content export':
                args.remove('notes')
            if key in ('incoming', 'outgoing'):
                args.insert(2, 'notes')
            if key in ('api-key', 'prompt'):
                args = [a for a in args if a != '--api-key-stdin']
            if flag not in args:
                args.append(flag)
                if '<' in option['flags']:
                    if key == 'format':
                        args.append(formats[path])
                    elif key == 'rules':
                        args.append('rules.json')
                    elif key == 'scope':
                        args.append('spec')
                    else:
                        args.append(values[key])
            yield path, flag, args, key == 'prompt'


def check(root):
    (root/"rules.json").write_text("{}")
    for file,data in seeds.items():
        path=root/file;path.parent.mkdir(parents=True,exist_ok=True);path.write_text(json.dumps(data))
    for args in ['content pull notes --out tree','schema pull --out schema.json','content snapshot --out snapshot.json']:
        assert run(root,[NODE,str(OLD)],args.split()+['--json'])[0]==0
    failures=[]
    for command in SPEC:
        path=command['path']
        args=path.split()+split(examples.get(path,''))+['--json']
        for bad in (False,True):
            try:exercise(root,args+(['--retry','11'] if bad else []),bad)
            except Exception as e:failures.append((path,bad,str(e)))
        if path in invalid:
            try: exercise(root,path.split()+split(invalid[path])+['--json'],True)
            except Exception as e: failures.append((path, 'specific', str(e)))
        print(path, 'FAIL' if failures and failures[-1][0]==path else 'PASS')
    checked = 0
    for path, flag, args, bad in option_cases():
        try:
            if flag == '--version':
                for cli, version in [([NODE, str(OLD)], "0.12.0"), ([str(NEW)], VERSION)]:
                    result = run(root, cli, args)
                    assert result[:3] == (0, version + "\n", "")
            else:
                exercise(root, args, bad)
            checked += 1
        except Exception as e:
            failures.append((path, flag, str(e)))
    print(checked, 'registered option checks passed')
    for path in CATALOG['tree']:
        exercise(root,path.split()+['--help'])
    for args in [['--profile','local','--json','content','get','notes','a'],['content','--plain','list','notes','--select=id,title'],['content','list','notes','--table','--select','title,id'],['--json','--retry=1','content','list','notes'],['task','suggest','ｄｅｌｅｔｅ','--json'],['content','list','notes','--no-color']]:
        exercise(root,args)
    parser_cases = {
        '': 2, '--json': 2, '--json --verbose': 2, 'help': 0,
        'help unknown --json --verbose': 2, 'help content list': 0,
        'content help list': 0, 'content help bad': 1, 'content --json': 1,
        'content snapshot help diff': 1, 'content gte': 1, 'content list -x': 1,
        'content list --wat': 1, 'spec --jsno': 1, '--jsno --json --verbose': 2,
        'copntent --json': 2, 'cont --json': 2, '--hepl --json': 2,
        'spec --select': 2, 'spec --select --json --plain': 0,
        'spec extra': 1, 'spec --json --select': 2, 'auth profile help add': 0,
        '--foo=arg --json': 2, 'task foo': 1, 'content list --unknown --json': 1,
    }
    for string, code in parser_cases.items():
        try: exercise(root,split(string),code!=0,status=code)
        except Exception as e: failures.append((string, 'parser', str(e)))
    if failures:raise SystemExit(str(failures))
    assert set(invalid) <= {c['path'] for c in SPEC}
    print(len(SPEC),'paths × success + invalid input,',len(invalid),'specific failures,',len(CATALOG['tree']),'help screens, 6 global/output cases,',len(parser_cases),'parser cases')
if __name__=='__main__':
    with HTTPServer(('127.0.0.1',0),ReadOnly) as server,tempfile.TemporaryDirectory() as base:
        origin=f'http://127.0.0.1:{server.server_port}'
        Thread(target=server.serve_forever,daemon=True).start()
        check(Path(base))
