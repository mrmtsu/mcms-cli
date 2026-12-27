"""Fresh process benchmark on macOS/Linux. Captures child peak RSS via wait4."""
import argparse
from datetime import datetime, timezone
from hashlib import sha256
import json
from math import ceil
import os
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys
import tempfile
from time import perf_counter_ns

ROOT=Path(__file__).resolve().parents[1]
def output(*a):
    return subprocess.check_output(a,text=True).strip()

def data(home,n):
    base=json.loads((ROOT/'tests/fixtures/analysis/saved.json').read_bytes())
    hashes={}
    for side in ('before','after'):
        records=[{'id':str(i),'title':f'article {i} '+('更新' if i%500==0 and side=='after' else 'original'),'categories':[{'id':'A' if i%1500 or side=='before' else 'C'}]} for i in range(n)]
        for row in base['scope']['endpoints']:
            if row['endpoint']=='posts':row['recordCount']=n
        for row in base['contents']:
            if row['endpoint']=='posts':row['records']=records
        path=home/(side+'.json')
        path.write_text(json.dumps(base,ensure_ascii=False,separators=(',',':')))
        hashes[path.name]=sha256(path.read_bytes()).hexdigest()
    store={'endpoints':{'notes':{str(i):{'title':'title-'+str(i)} for i in range(100)}}}
    (home/'store.json').write_text(json.dumps(store))
    hashes['store.json']=sha256((home/'store.json').read_bytes()).hexdigest()
    return hashes

def measure(cli,seq,env,home,buf):
    outputs=[]
    elapsed=peak=0
    for args in seq:
        buf.seek(0);buf.truncate()
        start=perf_counter_ns()
        proc=subprocess.Popen([*cli,*args],cwd=home,env=env,stdin=subprocess.DEVNULL,stdout=buf,stderr=buf)
        _,status,usage=os.wait4(proc.pid,0)
        elapsed+=perf_counter_ns()-start
        proc.returncode=os.waitstatus_to_exitcode(status)
        peak=max(peak,usage.ru_maxrss)
        buf.seek(0)
        result=buf.read()
        assert proc.returncode==0, (args,proc.returncode)
        if '--json' in args:
            body=json.loads(result)
            assert body['ok'] is True and body['meta']['version']=='0.x'
            if args[:3]==['content','snapshot','diff']:
                assert body['data']['hasDiff'] is True
            if args[0]=='spec':
                assert body['data'].pop('version')==('0.12.0' if len(cli)==2 else json.loads((ROOT/'package.json').read_bytes())['version'])
            outputs.append(body)
        else:
            assert result.startswith(b'Usage: microcms')
            outputs.append(result)
    return {'ms':elapsed/1e6,'rssBytes':peak*(1 if sys.platform=='darwin' else 1024)},outputs

def summary(samples):
    return {key:{'median':median(vals),'p95':sorted(vals)[ceil(.95*len(vals))-1]} for key in samples[0] for vals in [[sample[key] for sample in samples]]}

def main():
    arg=argparse.ArgumentParser()
    arg.add_argument('archive',type=Path)
    arg.add_argument('binary',type=Path)
    arg.add_argument('out',type=Path)
    arg.add_argument('--runs',type=int,default=50)
    arg.add_argument('--records',type=int,default=10000)
    args=arg.parse_args()
    node=output('node','-p','process.execPath')
    old=args.archive.resolve()
    binary=args.binary.resolve()
    if (old/'node_modules/keytar').exists() or not (old/'dist/cli.js').is_file():
        raise SystemExit("Prepare an isolated TypeScript archive with sh migration/baseline.sh first")
    if args.runs < 50 or args.records < 1 or not __debug__:
        raise SystemExit("Use assertions, a positive dataset size and at least 50 measured runs")
    commands={'ts':[node,str(old/'dist/cli.js')],'rust':[str(binary)]}
    cases={
        'help':[['--help']],
        'spec':[['spec','--json']],
        'list':[['content','list','notes','--limit','100','--json']],
        'diff':[['content','snapshot','diff','before.json','after.json','--json']],
        'workflow':[['auth','status','--json'],['search','content','--scope','spec','--json'],
                    ['task','suggest','delete','--json'],['content','list','notes','--json'],
                    ['content','get','notes','1','--json']]}
    result={'startedUtc':datetime.now(timezone.utc).isoformat(), 'host':platform.platform(),'cpu':output('sysctl','-n','machdep.cpu.brand_string') if sys.platform=='darwin' else platform.processor(),
            'node':output(node,'--version'),'nodeBytes':Path(node).stat().st_size,'npm':output('npm','-v'),
            'rustc':output('rustc','-Vv'),'cargo':output('cargo','-V'),'release':'--locked --offline --release --bin microcms',
            'binarySha256':sha256(binary.read_bytes()).hexdigest(),'binaryBytes':binary.stat().st_size,
            'baseline':'e731cb05217e9088a27fa0724c2b1ec0b4bb80d2','recordsPerSnapshot':args.records+5,'mockRecords':100,
            'order':'alternate TS-first and Rust-first', 'warmups':5,'runs':args.runs,'cases':cases,'first':{},'samples':{},'summary':{}}
    source = binary.with_name('SOURCE')
    if source.is_file():
        result['sourceSha'] = source.read_text().strip()
        result['packaging'] = 'scripts/archive.py (path remapping and platform linker flags)'
    with tempfile.TemporaryDirectory() as tmp,tempfile.TemporaryFile() as buf:
        home=Path(tmp)
        result['dataSha256']=data(home,args.records)
        env=dict(HOME=tmp,PATH='',MICROCMS_CLI_CONFIG_HOME=tmp,MCMS_CLI_SECURITY_COMMAND=str(home/'disabled'),
                 MICROCMS_CONTENT_API_BASE_URL='http://127.0.0.1:1',MICROCMS_MANAGEMENT_API_BASE_URL='http://127.0.0.1:1',
                 MICROCMS_API_KEY='synthetic-only',MICROCMS_SERVICE_DOMAIN='mock',MICROCMS_CONTENT_MOCK_FILE='store.json')
        for key,seq in cases.items():
            first={};samples={'ts':[],'rust':[]}
            for i in range(args.runs+6):
                outputs={}
                for label in commands if i%2==0 else reversed(commands):
                    pair,outputs[label]=measure(commands[label],seq,env,home,buf)
                    if i==0:first[label]=pair
                    if i>=6:samples[label].append(pair)
                assert outputs['ts']==outputs['rust'], (key,i,'different results')
            result['first'][key]=first
            result['samples'][key]=samples
            result['summary'][key]={k:summary(v) for k,v in samples.items()}
            print(key,result['summary'][key],flush=True)
    args.out.write_text(json.dumps(result,indent=2)+'\n')
if __name__=='__main__':main()
