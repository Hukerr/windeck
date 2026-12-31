'use strict';
// Installed, hash-pinned adapter to openComponents. This pipe is owned by the
// signed Windows supervisor. No WebView path, command or authorization policy.
const path = require('node:path');
const {openComponents} = require('./components/index.cjs');
const {serial,settings,sha} = require('./common.cjs');
const {execFileSync} = require('node:child_process');
const fs = require('node:fs');
const store = require('./bootstrap/store.cjs');
const {context,journal} = require('./diagnostics/journal.cjs');
const root = __dirname;
const output = value => process.stdout.write(JSON.stringify(value)+'\n');
// Auto 1.0's native inspect() only understands native/1. For components/1 the
// pinned transaction manager owns downloads and authorization. Let the active
// SDK check the exact signed envelope in a separate non-elevated process. The
// channel is local and manual, has no activation target and cannot select paths.
async function verifyEnvelope() {
  const raw = fs.readFileSync(0);
  const cfg = settings(root);
  const expected = require('./components/manifest.cjs').decode(raw,cfg);
  const opts = store.options(cfg,context(root).home);
  const cache = await store.open(opts);
  try {
    const row = cache.info().current;
    if (!row || !opts.rule.accepts(row.version)) throw Error('No confirmed SDK');
    await cache.begin(row);
    try {
      const work = cache.extract(cache.read(row));
      const api = require('./bootstrap/probe.cjs').load(work,row.version);
      const source = path.join(work,'offer.qsu');
      const cacheDir = fs.mkdtempSync(path.join(work,'.offer-'));
      fs.writeFileSync(source,raw,{flag:'wx'});
      const body = raw.subarray(64+Buffer.byteLength('quietshift/1\n'+cfg.id+'\n'+expected.version+'\n'));
      let matched=false;
      const channel = await api.channel({
        id:cfg.id,publicKey:cfg.publicKey,source,cacheDir,intervalMs:0,quietMs:60000,
        async stageRelease(bytes,info) {
          matched=info.version===expected.version && body.equals(bytes);
        },
      },async()=>({status:()=>({updater:{highestVersion:0}}),close:async()=>{}}));
      try {
        if (await channel.check()!==expected.version ||
            channel.status().queuedVersion!==expected.version ||
            !matched)
          throw Error('SDK envelope mismatch');
      } finally {await channel.close();}
      await cache.accept();
      process.stdout.write(row.version+' '+expected.hash);
    } catch (error) {
      await cache.reject();
      throw error;
    }
  } finally {await cache.close();}
}

function checkCached(raw,config) {
  const ctx = context(root);
  const opts = store.options(config,ctx.home);
  if (!opts.rule.enabled) return;
  let active;
  try {active=store.inspect(opts).current;} catch {return;}
  if (!active || !opts.rule.accepts(active)) return;
  try {
    const verified=execFileSync(process.execPath,['--no-global-search-paths',__filename,'--sdk-envelope'],{
      cwd:root,windowsHide:true,timeout:12000,maxBuffer:1024,input:raw,encoding:'utf8',
      stdio:['pipe','pipe','ignore'],
    });
    if (verified!==active+' '+sha(raw)) throw Error('Conflicting SDK result');
  } catch {
    // Keep the fixed verifier independent. A failed external SDK is rejected
    // or left on trial for recovery. No error details are sent to the UI.
    const log=journal(ctx);
    log.step('sdk');
    log.error(Error('SDK envelope validation failed'),'sdk');
    throw Error('Application receipt rejected');
  }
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
      const {version,components:all,launch} = decode(raw,config);
      // Only the first receipt during an authorized stage is a network
      // offer. Cold boot, rollback and local confirmation stay fully offline.
      if (remote) {
        remote=false;
        checkCached(raw,config);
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
  const task=process.argv[2]==='--sdk-envelope'?verifyEnvelope():run();
  task.catch(()=>{process.exitCode=1;process.stdin.destroy();});
}
