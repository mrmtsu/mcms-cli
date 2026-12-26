"""Verify the content cache against the pinned npm tarball without executing it."""
from pathlib import Path
import hashlib,json,tarfile,subprocess,tempfile,sys
source=Path(sys.argv[1]).resolve()
binary=Path(sys.argv[2]).resolve()
meta=json.loads(Path('assets/documents.json').read_bytes())
assert hashlib.sha512(source.read_bytes()).hexdigest()==meta['sha512']
with tempfile.TemporaryDirectory() as tmp, tarfile.open(source) as tgz:
    home=Path(tmp)
    cache=home/'mcms-cli'/('documents-'+meta['version']+'.tgz')
    cache.parent.mkdir()
    cache.write_bytes(source.read_bytes())
    def run(*args):
        raw=subprocess.check_output([binary,*args,'--json'],cwd=home,env={'HOME':tmp,'USERPROFILE':tmp,'PATH':'','MICROCMS_CLI_CONFIG_HOME':tmp,'MCMS_CLI_SECURITY_COMMAND':str(home/'no-keychain')})
        body=json.loads(raw)
        assert body['ok'] is True
        return body['data']
    data=run('docs','list','--limit','200')
    def read(cat,file):
        return tgz.extractfile('package/docs/'+cat+'/'+file).read().decode()
    docs=[]
    for cat,files in meta['categories'].items():
        for file in files+meta["nested"][cat]:
            if file in files:docs.append(dict(category=cat,filename=file))
            result=run('docs','get','--source','local','--category',cat,'--file',file)
            markdown='カテゴリー: '+cat+'\nファイル: '+file+'\n\n'+read(cat,file)
            intro={'content-api':'コンテンツAPIとは','management-api':'マネジメントAPIとは'}.get(cat)
            if intro:
                markdown='【'+intro+'】\n'+read(cat,intro+'.md')+'\n\n---\n'+markdown
            markdown=markdown.replace('\r\n','\n').strip()
            if markdown.startswith('カテゴリー:') and '\n---\n' in markdown:
                markdown=markdown[markdown.index('\n---\n')+1:].strip()
            assert result['markdown']==markdown and not result['truncated'],(cat,file)
            assert result['originalLength']==len(markdown.encode('utf-16-le'))//2
    assert docs==data['docs'] and len(docs)==data['total']
    print(len(docs),'titles, markdown bodies, UTF-16 lengths match the pinned archive offline')
