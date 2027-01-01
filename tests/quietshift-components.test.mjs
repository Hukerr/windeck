import {test} from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import https from 'node:https';
import tls from 'node:tls';
import {once} from 'node:events';
import {generateKeyPairSync, randomBytes} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {createRequire} from 'node:module';

const require=createRequire(import.meta.url);
const {bundle,release}=require('../vendor/quietshift-auto/publish.cjs');
const {verified,sha,wire,serial}=require('../vendor/quietshift-auto/common.cjs');
const {openComponents}=require('../vendor/quietshift-auto/components/index.cjs');
const {decode}=require('../vendor/quietshift-auto/components/manifest.cjs');
const {validateBuild}=require('../scripts/project-release.cjs');
const join=path.join;
const current=require('../quietshift.components.json');
const first=current.legacyBridge.tag;
const next=first.replace(/\d+$/,n=>String(Number(n)+1));
// Keep the original two-release migration scenario reproducible when
// a future release raises its machine capability floor.
const spec=structuredClone(current);
spec.components[0].requires.worker=first;
spec.components[1].version=first;

test('the current release declares a compatible desktop, worker and migration package',()=>{
  const {workerTag}=require('../scripts/quietshift-components.cjs');
  const tag='v'+require('../package.json').version;
  const [desktop,worker,setup]=current.components;
  assert.equal(current.format,'quietshift/components/1');
  assert.equal(current.launch,'app');
  assert.equal(current.legacyBridge.file,'migration-host.exe');
  assert.ok(serial(first)===serial('v0.2.15') && serial(tag)>=serial(first));
  assert.deepEqual(current.components.map(c=>[c.id,c.role,c.files]),[
    ['desktop','app',['windeck.exe']],['worker','admin',['admin/worker.exe']],['setup','migration',['setup.exe']]]);
  assert.equal(desktop.version,'release');
  assert.equal(setup.version,'release');
  assert.equal(worker.scope,'machine');
  assert.ok(serial(desktop.requires.worker)>=serial(first));
  assert.ok(serial(workerTag(current,tag))>=serial(desktop.requires.worker));
});

// Use the real WinDeck layout and signed Auto wire format. All identities,
// certificates, authorities, origins and app data are private to this test.
function lab(t) {
  const tmp=fs.mkdtempSync(join(fs.realpathSync.native(os.tmpdir()),'wd-sets-'));
  t.after(()=>fs.rmSync(tmp,{recursive:true,force:true,maxRetries:5}));
  const [source,feed,dir,home,key]=['src','feed','install','data','fixture.pem'].map(s=>join(tmp,s));
  const keys=generateKeyPairSync('ed25519');
  fs.writeFileSync(key,keys.privateKey.export({type:'pkcs8',format:'pem'}),{mode:0o600});
  const config={...require('../quietshift.auto.json'),target:process.platform+'-'+process.arch,
    id:'local.windeck.acceptance',repository:null,url:'https://example.invalid/latest.qsu',
    publicKey:keys.publicKey.export({type:'spki',format:'pem'})};
  fs.mkdirSync(join(source,'admin'),{recursive:true});
  const put=(f,x)=>fs.writeFileSync(join(source,f),x);
  put('quietshift.auto.json',JSON.stringify(config));
  put('quietshift.project.json',JSON.stringify({...require('../quietshift.project.json'),id:config.id}));
  put('quietshift.components.json',JSON.stringify(spec));
  for(const f of [spec.legacyBridge.file,'admin/worker.exe','windeck.exe','setup.exe']) put(f,randomBytes(160000));
  const send=tag=>release(source,tag,feed,key);
  const get=f=>fs.readFileSync(join(feed,f));
  const seed=()=>bundle(source,first,dir,key);
  return {tmp,config,dir,feed,home,keys,put,get,send,seed,source};
}

test('WinDeck refuses an old, missing or user-writable worker and freezes the legacy pointer',async t=>{
  const {feed,home,dir,put,send,get,seed,config,keys}=lab(t);
  const invalid=structuredClone(spec);
  invalid.components[1].version='v0.2.10';
  put('quietshift.components.json',JSON.stringify(invalid));
  await assert.rejects(send(first),{code:'DEPENDENCY'});
  invalid.components[1]={...spec.components[1],scope:'user'};
  put('quietshift.components.json',JSON.stringify(invalid));
  await assert.rejects(send(first),/受保护目录/);
  put('quietshift.components.json',JSON.stringify(spec));
  seed();
  await send(first);
  const single=get('latest.qsu');
  assert.equal(verified(single,config,join(feed,'blocks')).tag,first);
  const baseline=decode(fs.readFileSync(join(dir,'component-base.qsu')),config);
  assert.equal(decode(get('components.qsu'),config).payload,baseline.payload);
  put('windeck.exe',randomBytes(290000));
  await send(next);
  assert.deepEqual(get('latest.qsu'),single);
  const latest=get('components.qsu');
  const f=join(feed,'components.qsu');
  const app=await openComponents(dir,{home,source:f});
  try {
    const bad=Buffer.from(latest);
    bad[17]^=1;
    fs.writeFileSync(f,bad);
    await assert.rejects(app.stage());
    const record=decode(latest,config);
    const doc=JSON.parse(wire.decode(latest,config.id,wire.publicKeys(config.publicKey)).body);
    doc.components[0].requires.worker='v99.0.0';
    fs.writeFileSync(f,wire.encode(config.id,record.version,Buffer.from(JSON.stringify(doc)),keys.privateKey));
    await assert.rejects(app.stage(),{code:'DEPENDENCY'});
    assert.equal(app.status().high,serial(first));
    fs.writeFileSync(f,latest);
    const block=join(feed,'blocks',record.image.entries[0][1].blocks[0][1]+'.qsb');
    const bytes=fs.readFileSync(block);
    fs.writeFileSync(block,Buffer.alloc(bytes.length));
    await assert.rejects(app.stage(),/damaged/);
    assert.equal(app.status().trial,null);
    assert.equal(app.current().tag,first);
    fs.writeFileSync(block,bytes);
    const {set}=await app.stage();
    fs.appendFileSync(set.entry,'corrupted');
    await assert.rejects(app.confirm(set.hash,true));
    await app.rollback(set.hash);
    assert.equal(app.current().tag,first);
    assert.equal((await app.stage()).status,'blocked');
  } finally {await app.close();}
});

test('real TLS truncation resumes by Range and verified blocks, without downloading setup or touching the gate',async t=>{
  const {tmp,dir,feed,home,get,put,send,seed,config}=lab(t);
  seed();
  await send(first);
  const image=randomBytes(2200000);
  put('windeck.exe',image);
  const plan=structuredClone(spec);
  plan.components[1].version=first;
  put('quietshift.components.json',JSON.stringify(plan));
  await send(next);
  const record=decode(get('components.qsu'),config);
  const file=record.image.entries[0][1];
  const [size,id]=file.blocks[1];
  const offset=Math.floor(size/2);
  const key=join(tmp,'tls.key'),cert=join(tmp,'tls.crt');
  execFileSync('openssl',['req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost',
    '-addext','subjectAltName=IP:127.0.0.1','-keyout',key,'-out',cert],{stdio:'pipe',windowsHide:true});
  const ca=tls.getCACertificates('default');
  // Scoped to the isolated node:test child thread, with TLS validation on.
  tls.setDefaultCACertificates([fs.readFileSync(cert,'utf8')]);
  const seen=[];
  let cut=true;
  const server=https.createServer({key:fs.readFileSync(key),cert:fs.readFileSync(cert)},(req,res)=>{
    const match=/^\/blocks\/([a-f0-9]{64})\.qsb$/.exec(req.url);
    if(req.url==='/components.qsu') return res.end(get('components.qsu'));
    if(!match) {res.writeHead(404); res.end();return;}
    const bytes=get(req.url.slice(1));
    seen.push([match[1],req.headers.range,req.headers['if-range']]);
    if(match[1]===id && cut) {
      cut=false;
      res.writeHead(200,{'Content-Length':bytes.length});
      res.write(bytes.subarray(0,offset),()=>setTimeout(()=>res.destroy(),40));
    } else if(req.headers.range) {
      res.writeHead(206,{'Content-Length':size-offset,'Content-Range':'bytes '+offset+'-'+(size-1)+'/'+size});
      res.end(bytes.subarray(offset));
    } else res.end(bytes);
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  t.after(()=>{server.closeAllConnections();server.close();tls.setDefaultCACertificates(ca);});
  const source='https://127.0.0.1:'+server.address().port+'/components.qsu';
  const app=await openComponents(dir,{source,home,timeoutMs:6000});
  try {
    await assert.rejects(app.stage());
    assert.equal(cut,false);
    assert.equal(app.current().tag,first);
    assert.equal(app.status().trial,null);
    const {status,set,diff}=await app.stage();
    assert.equal(status,'trial');
    assert.equal(diff.machine,false);
    assert.equal(sha(fs.readFileSync(set.entry)),sha(image));
    const stats=app.status().last;
    assert.equal(stats.resumedBytes,offset);
    assert.equal(stats.reusedBytes,file.blocks[0][0]+record.image.entries[1][1].size);
    assert.equal(stats.totalBytes,stats.downloadedBytes+stats.resumedBytes+stats.reusedBytes);
    assert.deepEqual(seen[2],[id,'bytes='+offset+'-','"'+id+'"']);
    assert.equal(seen.length,file.blocks.length+1);
    assert.equal((await app.confirm(set.hash,true)).tag,next);
    console.log('TLS bytes',stats.totalBytes,'downloaded on retry',stats.downloadedBytes,'resumed',stats.resumedBytes,'reused',stats.reusedBytes);
  } finally {await app.close();}
});

test('an offline confirmed SDK checks the same component bytes and vetoes conflicts without retry',async t=>{
  const {source,dir,send,seed,get}=lab(t);
  seed();
  await send(first);
  const bridge=join(source,'qs-bridge');
  fs.renameSync(dir,bridge);
  const helper=join(bridge,'windeck-session.cjs');
  fs.copyFileSync(join(import.meta.dirname,'../scripts/quietshift-session.cjs'),helper);
  const {publish}=require('./quietshift-sdk-fixture.cjs').fixture(source);
  const run=(script,args,input)=>execFileSync(process.execPath,['--no-global-search-paths',script,...args],{
    cwd:bridge,windowsHide:true,timeout:20000,input,encoding:'utf8',stdio:'pipe',
    env:{SystemRoot:process.env.SystemRoot,SystemDrive:process.env.SystemDrive,
      LOCALAPPDATA:source,USERPROFILE:source,HOME:source,QUIETSHIFT_NO_PROMPT:'1'}
  });
  const sdk=(...args)=>JSON.parse(run(join(bridge,'start.cjs'),['sdk',...args]));
  const raw=get('components.qsu');
  const check=()=>JSON.parse(run(join(bridge,'start.cjs'),['components','verify','--stdin'],raw));
  assert.equal(check().sdk,require('../vendor/quietshift-auto/package.json').version);
  publish('1.2.1');
  assert.equal(sdk('check').active,'1.2.1');
  assert.equal(check().digest,sha(raw));
  assert.equal(check().sdk,'1.2.1');
  publish('1.2.2',{wrongComponent:true});
  assert.equal(check().sdk,'1.2.1'); // No implicit upgrade during component review.
  assert.equal(sdk('check').active,'1.2.2');
  assert.throws(check);
  // Review is read-only. A veto must not trigger a less strict second attempt.
  assert.equal(sdk().current,'1.2.2');
  publish('1.2.3');
  assert.equal(sdk('check').active,'1.2.3');
  assert.equal(check().sdk,'1.2.3');
  raw[1]^=1;
  assert.throws(check);
  assert.equal(sdk().current,'1.2.3');
});

test('a UI release reuses the exact prior machine file only under the signed version pin',async t=>{
  const {workerTag,previousWorker,getWorker}=require('../scripts/quietshift-components.cjs');
  const {get,send,source,config}=lab(t);
  const layout=structuredClone(spec);
  layout.components[1].version=first;
  fs.writeFileSync(join(source,'quietshift.components.json'),JSON.stringify(layout));
  assert.equal(workerTag(layout,next),first);
  await send(first);
  const raw=get('components.qsu');
  const approved=previousWorker(raw,config,layout,next);
  assert.deepEqual(await getWorker(approved,get),fs.readFileSync(join(source,'admin/worker.exe')));
  await assert.rejects(getWorker(approved,(name,n)=>Buffer.alloc(n)));
  assert.throws(()=>previousWorker(raw,config,layout,first));
  layout.components[0].requires.worker=next;
  assert.throws(()=>previousWorker(raw,config,layout,next));
  layout.components[1].version='release';
  assert.equal(workerTag(layout,next),next);
  raw[0]^=1;
  assert.throws(()=>previousWorker(raw,config,spec,next));
});

test('worker reuse rejects native changes, including a dependency-only version bump',()=>{
  const {sameWorkerInputs}=require('../scripts/project-release.cjs');
  const manifests=['src-tauri/Cargo.toml','src-tauri/Cargo.lock','src-tauri/tauri.conf.json'];
  function check(extra='',dep=false) {
    sameWorkerInputs('a','b',args=>{
      if(args[0]==='diff') return [...manifests,extra].join('\n');
      const v=args[1][0]==='a'?'0.2.15':'0.2.16';
      return args[1].endsWith('json')?JSON.stringify({version:v}):
        'name = "windeck"\nversion = "'+v+'"\nname = "other"\nversion = "'+(dep?v:'0.2.15')+'"';
    });
  }
  assert.doesNotThrow(()=>check());
  assert.throws(()=>check('src-tauri/src/elevation/mod.rs'),/Native inputs/);
  assert.throws(()=>check('src-tauri/src/streaming/firewall.ps1'),/Native inputs/);
  assert.throws(()=>check('',true),/Native inputs/);
});

test('a desktop host must have a single complete WebView build',()=>{
  const {assertDesktop}=require('../scripts/quietshift-components.cjs');
  const base=Buffer.from('/index.html\0/assets/index-Ab_12.js\0/assets/SettingsView-K3.css');
  assert.throws(()=>assertDesktop(Buffer.alloc(8)),/Missing or mixed index/);
  assert.throws(()=>assertDesktop(base),/Missing or mixed SettingsView/);
  const ok=Buffer.concat([base,Buffer.from('/assets/SettingsView-K3.js')]);
  assert.equal(assertDesktop(ok).length,2);
  assert.throws(()=>assertDesktop(Buffer.concat([ok,Buffer.from('/assets/index-OLD.js')])),/mixed/);
});

test('the signed release path requires a matching, separate CI worker artifact',()=>{
  const repo={full_name:'Hukerr/windeck',private:false},commit='d'.repeat(40);
  const run={id:123,path:'.github/workflows/release.yml',event:'workflow_dispatch',status:'completed',
    conclusion:'success',run_attempt:1,repository:repo,head_repository:repo,head_sha:commit};
  const artifacts=['setup','portable','worker'].map((part,id)=>({name:'windeck-unsigned-'+part,
    id,workflow_run:{id:123,head_sha:commit},expired:false,digest:'sha256:'+'1'.repeat(64)}));
  assert.equal(validateBuild(run,artifacts,commit,first).length,3);
  assert.throws(()=>validateBuild(run,artifacts.slice(0,2),commit,first));
  assert.throws(()=>validateBuild(run,[...artifacts,artifacts[2]],commit,first));
});
