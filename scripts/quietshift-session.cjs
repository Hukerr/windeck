'use strict';
// Installed, hash-pinned adapter to openComponents. This pipe is owned by the
// signed Windows supervisor. No WebView path, command or authorization policy.
const path = require('node:path');
const {openComponents} = require('./components/index.cjs');
const {serial,settings,sha} = require('./common.cjs');
const {execFileSync} = require('node:child_process');
const root = __dirname;
const output = value => process.stdout.write(JSON.stringify(value)+'\n');

// Offline, read-only second opinion on exactly the bytes accepted by the
// fixed decoder. The CLI only considers confirmed SDKs and never fetches,
// takes the manager's lock, activates a pending SDK or prompts for elevation.
function checkCached(raw,config,record) {
  const response = execFileSync(process.execPath,[
    '--no-global-search-paths',path.join(root,'start.cjs'),'components','verify','--stdin'
  ], {cwd:root,windowsHide:true,timeout:16000,maxBuffer:8192,input:raw,encoding:'utf8',
    stdio:['pipe','pipe','ignore']});
  const reply=JSON.parse(response);
  const expected={format:'quietshift/component-check/1',id:config.id,version:record.version,
    digest:sha(raw),entry:record.image.entry,catalog:record.system.digest};
  const {version,policy,BUNDLED}=require('./bootstrap/format.cjs');
  const stats=require('./sdk/auto/components.cjs').footprint(record.image);
  if (!Object.entries(expected).every(([k,v])=>reply[k]===v) ||
      !(reply.sdk===BUNDLED || policy(config.sdk).accepts(reply.sdk)) ||
      version(reply.sdk).rc!==1000 ||
      !Object.entries(stats).every(([k,v])=>reply.resources?.[k]===v))
    throw Error('Conflicting SDK component review');
  return reply.sdk;
}

async function run(options={}) {
  const abort = new AbortController();
  process.stdin.on('end',()=>abort.abort());
  const reader = require('node:readline').createInterface({input:process.stdin,crlfDelay:Infinity});
  const lines = reader[Symbol.asyncIterator]();
  async function read() {
    const {value,done} = await lines.next();
    if (done) return null;
    if (value.length>512) throw Error('Invalid command');
    return JSON.parse(value);
  }
  async function ask(request,extra={}) {
    output({request,...extra});
    return (await read())?.allow===true;
  }
  const {decode} = require('./components/manifest.cjs');
  const config = settings(root);
  let workerTag, remote=false;
  const floor = serial(process.argv[2]);
  const manager = await openComponents(root,{
    ...options,
    verifyRelease(raw) {
      const record=decode(raw,config);
      const {version,components:all,launch} = record;
      // Only the first receipt during an authorized stage is a network
      // offer. Cold boot, rollback and local confirmation stay fully offline.
      if (remote) {
        remote=false;
        checkCached(raw,config,record);
      }
      const [app,worker,migration] = all;
      workerTag=worker?.version;
      const only = (row,id,role,scope,file) => row?.id===id && row.role===role &&
        row.scope===scope && row.files.length===1 && row.files[0]===file;
      return version>=floor && launch==='app' && all.length<=3 &&
        only(app,'desktop','app','user','windeck.exe') &&
        only(worker,'worker','admin','machine','admin/worker.exe') &&
        serial(worker.version)>=serial('v0.2.15') && serial(app.requires.worker)>=serial('v0.2.15') &&
        (!migration || only(migration,'setup','migration','user','setup.exe'));
    },
    verifyMachine(folder,_tag,names) {
      if(names.length!==1 || names[0]!=='admin/worker.exe') return false;
      return ask('publisher',{file:path.join(folder,names[0]),tag:workerTag});
    },
    canSwitch(_old, diff) { return diff.machine ? ask('idle') : !abort.signal.aborted; },
  });
  try {
    output({format:'quietshift/component-bridge/1',current:manager.current(),refused:manager.status().refused});
    for(;;) {
      const line=await read();
      if (!line) break;
      try {
        let value;
        switch(line.op) {
          case 'stage': case 'retry-authorization':
            remote=true;
            try { value=await manager.stage({retryAuthorization:line.op==='retry-authorization',signal:abort.signal}); }
            finally { remote=false; }
            break;
          case 'confirm': value=await manager.confirm(line.hash,true);break;
          case 'rollback': value=await manager.rollback(line.hash);break;
          case 'failed-boot': value=await manager.failedBoot();break;
          case 'current': value=manager.current();break;
          default: throw Error('Unexpected operation');
        }
        output({ok:true,value});
      } catch {
        output({ok:false,code:manager.status().refused?'AUTHORIZATION':'REJECTED'});
      }
    }
  } finally {await manager.close();reader.close();}
}
module.exports={run};
if(require.main===module) {
  run().catch(()=>{process.exitCode=1;process.stdin.destroy();});
}
