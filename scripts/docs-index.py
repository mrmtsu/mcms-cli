"""Rebuild title metadata from the verified upstream package. Never copy articles."""
import sys,tarfile,hashlib,json,base64,pathlib
data=pathlib.Path(sys.argv[1]).read_bytes()
digest=hashlib.sha512(data).digest()
assert base64.b64encode(digest).decode()=="4c2dDS6d6S6AmRYHQVUZDa45fflen3HwEs+Gew+PN0QAa9JGxRE9hmULPlWUiD8JDJF0vFqJJQc+dO1BvmIMhg=="
cats=['manual','content-api','management-api','image-api','mcp-server']
with tarfile.open(sys.argv[1]) as tar:
    idx={c:sorted(n.removeprefix('package/docs/'+c+'/') for n in tar.getnames() if n.startswith('package/docs/'+c+'/') and n.endswith('.md')) for c in cats}
nested={c:[name for name in names if '/' in name] for c,names in idx.items()}
idx={c:[name for name in names if '/' not in name] for c,names in idx.items()}
meta={'nested':nested,'version':'0.2.5','url':'https://registry.npmjs.org/microcms-document-mcp-server/-/microcms-document-mcp-server-0.2.5.tgz','sha512':digest.hex(),'categories':idx}
pathlib.Path('assets/documents.json').write_text(json.dumps(meta,ensure_ascii=False,indent=2)+'\n')
print(sum(map(len,idx.values())),digest.hex())
