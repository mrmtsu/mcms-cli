// Loaded only by the archived test helper, before and after each spawn.
// Capture only files created under this test run's private temporary directory.
import {readdirSync,readFileSync,lstatSync,readlinkSync,existsSync,writeFileSync} from 'node:fs'
import {resolve,relative,join,sep} from 'node:path'
import {randomUUID} from 'node:crypto'

export function watch(args,env,configRoot,stdin,test) {
  const root=process.env.TMPDIR
  const prefixes = new Map()
  for(const s of [configRoot,...args,...Object.values(env)]) {
    if(typeof s==='string' && s.startsWith(root+sep)) {
      const prefix=join(root,s.substring(root.length+1).split(sep)[0])
      if(!prefixes.has(prefix)) prefixes.set(prefix,'$ROOT/p'+prefixes.size)
    }
  }
  const snapshot=()=>{
    const files={}
    function walk(p){
      const st=lstatSync(p)
      if(st.isSymbolicLink())files[p]={link:readlinkSync(p)}
      else if(st.isDirectory()) {
        files[p]={dir:true}
        for (const f of readdirSync(p).sort())walk(join(p,f))
      } else {
        if(!st.isFile() || st.size>4e6)throw Error('unexpected fixture')
        const bytes=readFileSync(p)
        files[p]=Buffer.from(bytes.toString()).equals(bytes)?bytes.toString():{hex:bytes.toString('hex')}
      }
    }
    for(const p of prefixes.keys())if(existsSync(p))walk(p)
    return files
  }
  const before=snapshot()
  return result=>{
    const after=snapshot()
    for(const p in after)if(JSON.stringify(after[p])===JSON.stringify(before[p]))delete after[p]
    for(const p in before)if(!existsSync(p)&&!(p in after))after[p]=null
    const {stdout,stderr,status}=result
    let s=JSON.stringify({test,args,env,stdin,configRoot,before,after,stdout,stderr,status})
    for(const [p,name] of prefixes)s=s.replaceAll(p,name)
    s=s.replaceAll(resolve('tests/fixtures/mock-doc-mcp-server.js'),'$MCP')
    if(s.includes(root))throw Error('unmapped temp path')
    writeFileSync(join(process.env.MCMS_TRACE,randomUUID()+'.json'),s)
  }
}
