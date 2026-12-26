// Run from a clean, built archive of the pinned TypeScript baseline.
import { createRequire } from 'node:module'
import { readFileSync,writeFileSync,mkdtempSync,copyFileSync } from 'node:fs'
import { resolve,join } from 'node:path'
import { tmpdir } from 'node:os'
import { spawnSync } from 'node:child_process'
import assert from 'node:assert/strict'
import {pathToFileURL} from 'node:url'
const dir=resolve(process.argv[2]), root=process.cwd()
const require=createRequire(resolve('package.json'))
const {Command}=require('commander')
const home=mkdtempSync(join(tmpdir(),'mcms-inventory-'))
const run=(args)=>{
 const r=spawnSync(process.execPath,['dist/cli.js',...args],{encoding:'utf8',env:{PATH:process.env.PATH,HOME:home,USERPROFILE:home,MICROCMS_CLI_CONFIG_HOME:home}})
 assert.equal(r.status,0,r.stderr)
 if(!args.includes('--json'))return r.stdout
 const body=JSON.parse(r.stdout)
 assert.equal(body.ok,true)
 return body.data
}
const spec=run(['spec','--json'])
const save=(name,data)=>writeFileSync(join(dir,name+'.json'),JSON.stringify(data,null,2)+'\n')
delete spec.version
let tree={}
function walk(cmd,path=''){
 const entry=tree[path]={description:cmd.description(),aliases:cmd.aliases(),arguments:cmd.registeredArguments.map(a=>({name:a.name(),required:a.required,description:a.description})),options:cmd.options.map(o=>({flags:o.flags,description:o.description,required:o.mandatory,default:o.defaultValue})),children:cmd.commands.map(c=>c.name())}
 entry.help=run([...(path?path.split(' '):[]),'--help'])
 assert.equal(entry.help,cmd.helpInformation())
 for(const sub of cmd.commands)walk(sub,[path,sub.name()].filter(Boolean).join(' '))
}
Command.prototype.parseAsync=async function(){walk(this)}
await import(pathToFileURL(resolve('dist/cli.js')))
for(const c of spec.commands)assert.ok(tree[c.path],c.path)
for(const [p,c] of Object.entries(tree))if(!c.children.length)assert.ok(spec.commands.some(s=>p===s.path),p)
save('commands',{spec,tree,environment:['HOME','USERPROFILE','XDG_CONFIG_HOME','SHELL','MCMS_CLI_SECURITY_COMMAND','MICROCMS_CLI_CONFIG_HOME','MICROCMS_PROFILE','MICROCMS_SERVICE_DOMAIN','MICROCMS_API_KEY','MICROCMS_CONTENT_MOCK_FILE','MICROCMS_CONTENT_ALL_MAX_ITEMS','MICROCMS_MANAGEMENT_API_BASE_URL','MICROCMS_CONTENT_API_BASE_URL','MICROCMS_DOC_MCP_COMMAND'],outputs:['inspect','plain','table','json'],files:['mcms-cli/config.json','completion','schema','managed JSON','snapshot','mock store','--file','--out']})
for (const [file,key,dest] of [['operation-risk','OPERATION_POLICIES','policies'],['task-workflow','TASK_TEMPLATES','tasks']]){
 const name=resolve('dist/core/'+file+'.js'), contents=readFileSync(name,'utf8')
 const tmp=resolve('dist/core/extract-'+file+'.js')
 writeFileSync(tmp,contents+'\nexport { '+key+' };\n')
 save(dest,(await import(pathToFileURL(tmp)))[key])
}
for(const shell of ['bash','zsh','fish'])copyFileSync(run(['completion','install',shell,'--json']).path,join(dir,'completion',shell))
console.log(spec.commands.length,'commands,',Object.keys(tree).length,'help screens')
