'use strict';
// Workstation-only extension of the unsigned build. The two local signing
// authorities never go into the staging tree or the GitHub Actions package.
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const {sha,settings,serial,verified} = require('../vendor/quietshift-auto/common.cjs');
const {bundle,loadKey,plan} = require('../vendor/quietshift-auto/publish.cjs');
const {decode} = require('../vendor/quietshift-auto/components/manifest.cjs');
const {gate,pin} = require('../vendor/quietshift-auto/components/build.cjs');
const blocks = require('../vendor/quietshift-auto/sdk/quietshift-native/blocks.cjs');
const root = path.resolve(__dirname,'..');
const config = settings(root);
const tag = 'v'+require('../package.json').version;
const spec = require('../quietshift.components.json');
const lock = require('./quietshift-bridge.lock.json');
const read = (dir,name) => fs.readFileSync(path.join(dir,name));
const hash = (dir,name) => sha(read(dir,name));
const fixed = 'C:\\Program Files\\WinDeck\\qs-bridge';
const copy = (src,to) => {
  fs.mkdirSync(path.dirname(to),{recursive:true});
  fs.copyFileSync(src,to,fs.constants.COPYFILE_EXCL);
};
// Vite cleans dist before emitting hashed assets. A simultaneous Cargo build
// can otherwise produce a valid PE with an empty or mixed WebView payload.
function assertDesktop(bytes) {
  const assets = [...new Set(bytes.toString('latin1').match(/\/assets\/[\w-]+\.js/g) ?? [])].sort();
  for (const name of ['index','SettingsView']) {
    assert.equal(assets.filter(a=>a.startsWith('/assets/'+name+'-')).length,1,
      'Missing or mixed '+name+' assets. Finish Vite before compiling the desktop executable.');
  }
  return assets;
}
function configs(dest) {
  for (const name of ['quietshift.auto.json','quietshift.project.json','quietshift.components.json'])
    copy(path.join(root,name),path.join(dest,name));
}
function seal(dir,entry) {
  return Buffer.from(['windeck/install/1',config.id,serial(tag),hash(entry,'windeck.exe'),
    hash(dir,'component-base.qsu'),hash(dir,'qs-gate.exe'),hash(dir,'component-policy.json')].join('\n'));
}
// A fixed worker tag allows a UI-only release to reuse the exact signed
// machine file. Never re-sign it, trust a loose local EXE or choose an older
// capability based on the filename. The workstation also checks source parity.
function workerTag(layout=spec, release=tag) {
  const [desktop,worker]=layout.components;
  assert.equal(worker.id,'worker');
  const v=worker.version==='release'?release:worker.version;
  assert.ok(serial(v)>=serial(desktop.requires.worker) && serial(v)<=serial(release),
    'Worker version must satisfy the declared minimum and not exceed the application version.');
  return v;
}
function previousWorker(raw,cfg=config,layout=spec,release=tag) {
  const prior=decode(raw,cfg);
  const expected=workerTag(layout,release);
  assert.ok(serial(expected)<serial(release) && serial(prior.tag)>=serial(expected) && serial(prior.tag)<serial(release));
  assert.deepEqual(prior.components[1],{requires:{},...layout.components[1],version:expected});
  const [name,file]=prior.image.entries[1];
  assert.equal(name,'admin/worker.exe');
  assert.ok(file.size>0 && file.size<=128<<20);
  return file;
}
async function getWorker(file,readBlock) {
  const data=[];
  for (const [size,digest] of file.blocks) {
    const bytes=await readBlock('blocks/'+digest+'.qsb',size);
    assert.equal(bytes.length,size);
    assert.equal(sha(bytes),digest);
    data.push(bytes);
  }
  const bytes=Buffer.concat(data);
  assert.equal(bytes.length,file.size);
  assert.equal(sha(bytes),file.sha256);
  return bytes;
}
async function reuseWorker(stage) {
  const raw=await getPacket(new URL('components.qsu',config.url));
  const file=previousWorker(raw);
  const bytes=await getWorker(file,(name,n)=>getPacket(new URL(name,config.url),n));
  fs.writeFileSync(path.join(stage,'approved-worker.qsu'),raw,{flag:'wx'});
  fs.writeFileSync(path.join(stage,'approved-worker.exe'),bytes,{flag:'wx'});
}
function checkWorker(stage,file) {
  const raw=read(stage,'approved-worker.qsu');
  const signed=previousWorker(raw);
  assert.equal(sha(fs.readFileSync(file)),signed.sha256,'Previous signed worker differs');
  return sha(raw);
}
function seed(stage) {
  assert.ok(!process.env.QUIETSHIFT_SIGNING_KEY && !process.env.GITHUB_ACTIONS);
  const base = path.join(stage,'build/release');
  const dir = path.join(stage,'components');
  configs(base);
  bundle(base,tag,dir);
  copy(path.join(__dirname,'quietshift-session.cjs'),path.join(dir,'windeck-session.cjs'));
  require('./quietshift-bridge.cjs').prepare();
  for(const f of ['runtime/node.exe','runtime/LICENSE'])
    copy(path.join(root,'src-tauri/target/qs-bridge',f),path.join(dir,f));
  gate(root,tag,dir,fixed);
}
function signGate(stage) {
  const dir = path.join(stage,'components');
  pin(dir);
  const key=loadKey(root,config);
  const sig=crypto.sign(null,seal(dir,path.join(stage,'build/release')),key);
  fs.writeFileSync(path.join(dir,'component-lock.sig'),sig,{flag:'wx',flush:true});
  audit(dir,path.join(stage,'build/release'));
}
function audit(dir,entry) {
  const doc=decode(read(dir,'component-base.qsu'),config);
  assert.equal(doc.tag,tag);
  assert.equal(doc.launch,'app');
  assert.equal(doc.components.length,2);
  const [desktop,worker]=doc.components;
  assert.equal(desktop.id,'desktop');
  assert.equal(worker.id,'worker');
  assert.equal(worker.version,workerTag());
  assert.ok(serial(desktop.requires.worker)>=serial('v0.2.15'));
  assert.deepEqual(doc.image.entries.map(([file])=>file),['windeck.exe','admin/worker.exe']);
  assert.equal(doc.image.entries[0][1].sha256,hash(entry,'windeck.exe'));
  const workerName='component-machine/'+doc.system.digest+'/admin/worker.exe';
  const gateHash=hash(dir,'qs-gate.exe');
  assert.deepEqual(JSON.parse(read(dir,'component-policy.json')),{gateSha256:gateHash});
  assert.ok(crypto.verify(null,seal(dir,entry),config.publicKey,read(dir,'component-lock.sig')));
  const expected={...lock,[workerName]:doc.image.entries[1][1].sha256,
    'qs-gate.exe':gateHash,'component-base.qsu':doc.hash,
    'component-lock.sig':hash(dir,'component-lock.sig'),'component-policy.json':hash(dir,'component-policy.json')};
  for(const [,s] of doc.image.entries)
    for(const [,h] of s.blocks) expected['component-base.blocks/'+h+'.qsb']=h;
  require('./quietshift-bridge.cjs').verify(dir,expected);
  blocks.copy(doc.image,[path.join(dir,'component-base.blocks')]);
  const {QUIETSHIFT_SIGNING_KEY:unused,...env}=process.env;
  const report=JSON.parse(execFileSync(process.execPath,[
    'vendor/quietshift-auto','doctor','--installed',dir,'--expect','components'],
    {cwd:root,env,encoding:'utf8',timeout:60000,windowsHide:true}));
  assert.deepEqual(report.errors,[]);
  assert.equal(report.installed.sdk.enabled,true);
  assert.equal(report.installed.sdk.policy,'compatible');
  assert.equal(report.installed.versionMatches,true);
  return {expected,worker:workerName,workerVersion:worker.version.slice(1),payload:doc.payload};
}
function payload(dir,setup,portable,sums,releaseTag) {
  assert.equal(tag,releaseTag);
  const bridge=path.join(dir,'qs-bridge');
  assert.deepEqual(assertDesktop(read(dir,'windeck.exe')),assertDesktop(fs.readFileSync(portable)),
    'Installer and portable WebView assets differ');
  const scan=audit(bridge,dir);
  assert.equal(scan.expected['qs-gate.exe'],sums['qs-gate.exe']);
  configs(dir);
  copy(path.join(bridge,scan.worker),path.join(dir,'admin/worker.exe'));
  copy(setup,path.join(dir,'setup.exe'));
  if (tag===spec.legacyBridge.tag) {
    assert.notEqual(hash(dir,'windeck.exe'),sha(fs.readFileSync(portable)));
    copy(portable,path.join(dir,spec.legacyBridge.file));
  }
  for(const file of ['windeck.exe','admin/worker.exe','setup.exe',...(tag===spec.legacyBridge.tag?[spec.legacyBridge.file]:[])])
    assert.equal(hash(dir,file),sums[asset(file)],file);
  return scan;
}
function asset(name) {
  if (name==='setup.exe') return 'WinDeck-'+tag.slice(1)+'-x64-setup.exe';
  if (name===spec.legacyBridge.file) return 'WinDeck-'+tag.slice(1)+'-x64-portable.exe';
  return name;
}
// Exercise exactly the SDK's signing path without a Git remote. Keep the
// signed test manifests out of the release and remove their temporary blocks.
function dryRun(dir,setup,portable,sums,releaseTag) {
  const trial=fs.mkdtempSync(path.join(path.dirname(dir),'trial-'));
  const candidate=path.join(trial,'payload');
  const tmp=path.join(trial,'wire');
  try {
    fs.cpSync(dir,candidate,{recursive:true,errorOnExist:true,force:false});
    const seed=payload(candidate,setup,portable,sums,releaseTag);
    fs.mkdirSync(tmp);
    const build=plan(root).prepare(candidate,tag,tmp);
    const group=decode(build.raw,config);
    blocks.copy(group.image,[path.join(tmp,'blocks')]);
    assert.equal(seed.payload,group.payload);
    assert.equal(Boolean(build.legacy),tag===spec.legacyBridge.tag);
    for(const [name,file] of group.image.entries) assert.equal(file.sha256,sums[asset(name)]);
    if(build.legacy) {
      verified(build.legacy.raw,config,path.join(tmp,'blocks'));
      verifyPair(build.raw,build.legacy.raw,sums,null,seed.payload);
      // Optional first-release acceptance. Run against the actual reviewed
      // bytes while both signed manifests and their blocks exist locally.
      // This path never installs anything, prompts for UAC or publishes.
      if (process.env.WINDECK_CHECK_MIGRATION==='1') {
        fs.writeFileSync(path.join(tmp,'components.qsu'),build.raw,{flag:'wx'});
        fs.writeFileSync(path.join(tmp,'latest.qsu'),build.legacy.raw,{flag:'wx'});
        const {QUIETSHIFT_SIGNING_KEY:unused,...env}=process.env;
        const test='quietshift::tests::signed_migration_stops_before_elevation';
        const result=execFileSync('cargo',['test','--locked','--manifest-path','src-tauri/Cargo.toml',
          '--lib',test,'--','--ignored','--exact','--nocapture','--format','pretty'],
          {cwd:root,env:{...env,WINDECK_SIGNED_FEED:tmp},windowsHide:true,
            encoding:'utf8',stdio:['ignore','pipe','inherit'],timeout:600000});
        assert.match(result,/test result: ok\. 1 passed;/,'Expected one signed migration probe.');
        process.stdout.write(result);
      }
    }
    return {tag,group:group.hash,legacy:build.legacy?.record.hash,blocks:fs.readdirSync(path.join(tmp,'blocks')).length};
  } finally {
    fs.rmSync(trial,{recursive:true,force:true,maxRetries:3});
  }
}
async function getPacket(url,expectedSize) {
  const response=await fetch(url,{redirect:'error',cache:'no-store',signal:AbortSignal.timeout(20000)});
  assert.equal(response.status,200);
  const raw=Buffer.from(await response.arrayBuffer());
  if (expectedSize!==undefined) assert.equal(raw.length,expectedSize);
  else assert.ok(raw.length>64 && raw.length<=16<<20);
  return raw;
}
async function priorLegacy() {
  if(tag===spec.legacyBridge.tag) return null;
  const old=await getPacket(config.url);
  assert.equal(verified(old,config).tag,spec.legacyBridge.tag);
  return sha(old);
}
function verifyPair(raw,legacy,sums,previous,seedPayload) {
  const group=decode(raw,config);
  assert.equal(group.tag,tag);
  assert.equal(group.payload,seedPayload);
  assert.deepEqual(group.image.entries.map(([k])=>k),['windeck.exe','admin/worker.exe','setup.exe']);
  for(const [file,s] of group.image.entries) assert.equal(s.sha256,sums[asset(file)]);
  const one=verified(legacy,config);
  assert.equal(one.tag,spec.legacyBridge.tag);
  const entries=JSON.parse(one.body).entries;
  assert.equal(entries.length,1);
  assert.equal(entries[0][0],'windeck.exe');
  if(tag===spec.legacyBridge.tag) assert.equal(entries[0][1].sha256,sums[asset(spec.legacyBridge.file)]);
  else assert.equal(sha(legacy),previous);
  return {components:group.hash,legacy:sha(legacy)};
}
async function verifyLive(sums,previous,seedPayload) {
  for(let i=0;i<8;i++) {
    try{
      const raw=await getPacket(new URL('components.qsu',config.url));
      const legacy=await getPacket(config.url);
      const proof=verifyPair(raw,legacy,sums,previous,seedPayload);
      console.log('Verified both public channels',tag,proof);
      return;
    }catch(e){
      if(i===7) throw e;
      await new Promise(resolve=>setTimeout(resolve,5000*(i+1)));
    }
  }
}
module.exports={audit,payload,priorLegacy,verifyLive,verifyPair,dryRun,assertDesktop,
  workerTag,previousWorker,getWorker,reuseWorker,checkWorker};
if(require.main===module) {
  const [op,stage,entry,output]=process.argv.slice(2);
  if(op==='check-worker') checkWorker(stage,path.join(stage,'build/release/admin/worker.exe'));
  else if(op==='seed') seed(stage);
  else if(op==='seal') signGate(stage);
  else if(op==='audit') fs.writeFileSync(output,JSON.stringify(audit(stage,entry)),{flag:'wx'});
  else throw Error('Expected seed / seal / audit');
}
