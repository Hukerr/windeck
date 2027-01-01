import {test} from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {generateKeyPairSync} from 'node:crypto';
import {createRequire} from 'node:module';
const require=createRequire(import.meta.url);
const {createFixture,future,marker}=require('./quietshift-tools-fixture.cjs');
const {sha,BRANCH}=require('../vendor/quietshift-auto/common.cjs');
const {BUNDLED,version}=require('../vendor/quietshift-auto/bootstrap/format.cjs');
const file=path.join;
const read=p=>fs.readFileSync(p);
const kit='vendor/quietshift-auto';
function lab(t) {
  const f=createFixture();
  t.after(()=>fs.rmSync(f.home,{recursive:true,force:true,maxRetries:5}));
  return f;
}

test('normal builds consume one signed tool, Rust and template update with frozen inputs',t=>{
  const {home,root,offer,snapshot,prepare,run,audit,feed}=lab(t);
  const before=snapshot();
  const first=prepare();
  assert.equal(first.tools.source,'bundled');
  assert.equal(first.tools.version,BUNDLED);
  const {files,raw}=offer();
  const ci=file(home,'env');
  const next=JSON.parse(run(['scripts/quietshift-build.cjs','ci'],{GITHUB_ENV:ci}));
  assert.equal(read(ci).toString().trim(),'WINDECK_QS_BUILD='+next.id);
  assert.equal(next.tools.version,future);
  assert.equal(next.tools.source,'signed');
  assert.equal(next.tools.sha256,sha(raw));
  assert.notEqual(first.id,next.id);
  const pin={WINDECK_QS_BUILD:next.id};
  const selected=root('src-tauri/target/qs-prepared');
  const bridge=file(selected,'bridge');
  const source=file(selected,'native/verification.rs');
  assert.deepEqual(read(source),files.get('native/verification.rs'));
  assert.ok(read(source).includes(marker));
  assert.deepEqual(read(file(bridge,'start.cjs')),files.get('start.cjs'));
  assert.ok(!fs.existsSync(file(bridge,'tools')));
  const out=fs.mkdtempSync(file(home,'out-'));
  const compile=run(['scripts/quietshift-build.cjs','compile',out],pin);
  assert.ok(compile.includes('WINDECK_QS_BUNDLED='+future) && compile.includes(next.id));
  const dir=fs.readdirSync(out).find(d=>d.startsWith('qs-'));
  assert.deepEqual(read(file(out,dir,'verification.rs')),read(source));
  const lock=JSON.parse(read(file(out,'bridge.lock.json')));
  assert.equal(Object.keys(lock).length,first.files+1);
  assert.equal(lock['bootstrap/future-probe.cjs'],sha(files.get('bootstrap/future-probe.cjs')));
  assert.equal(lock['runtime/node.exe'],require('../scripts/quietshift-bridge.lock.json')['runtime/node.exe']);
  assert.equal(lock['windeck-session.cjs'],sha(read(root('scripts/quietshift-session.cjs'))));
  const report=JSON.parse(run([kit,'doctor','--installed',bridge,'--expect','bridge']));
  assert.deepEqual(report.errors,[]);
  assert.equal(report.installed.signedTools,future);
  assert.match(audit({WINDECK_QS_BUILD:first.id},false),/selection changed/);
  const pe=file(home,'old.bin');
  fs.writeFileSync(pe,'windeck/qs-build/1:'+first.id);
  assert.match(run(['scripts/quietshift-build.cjs','audit',pe],pin,false),/Inconsistent QuietShift/);
  for(const p of [source,file(bridge,'start.cjs'),file(bridge,'bootstrap/trust.json')]) {
    const bytes=read(p);
    fs.appendFileSync(p,'tampered');
    assert.match(audit(pin,false),/Digest mismatch/);
    fs.writeFileSync(p,bytes);
  }
  fs.writeFileSync(file(bridge,'extra.dll'),'extra');
  assert.match(audit(pin,false),/Unexpected file/);
  fs.unlinkSync(file(bridge,'extra.dll'));
  fs.unlinkSync(feed);
  assert.equal(prepare().id,next.id);
  const cached=file(home,'.quietshift/tools-v1');
  const packet=file(cached,fs.readdirSync(cached)[0],sha(raw)+'.qsu');
  assert.deepEqual(read(packet),raw);
  fs.appendFileSync(packet,'bad');
  audit(pin,false);
  assert.deepEqual(snapshot(),before);
});

test('wrong signature, incompatible version, rollback and broken tool cannot replace healthy selection',t=>{
  const {offer,prepare,feed,run}=lab(t);
  const {raw}=offer();
  const bad=Buffer.from(raw); bad[1]^=1;
  fs.writeFileSync(feed,bad);
  assert.equal(prepare().tools.source,'bundled');
  const {major,minor}=version(future);
  for(const v of [future+'-rc.1',(major+1)+'.0.0']) {
    offer(v);
    assert.equal(prepare().tools.source,'bundled');
  }
  fs.writeFileSync(feed,raw);
  const good=prepare();
  assert.equal(good.tools.version,future);
  const broken=major+'.'+minor+'.1';
  offer(broken,files=>files.set('tools/worker.cjs',Buffer.from('process.exit(73)')));
  assert.equal(prepare().id,good.id);
  assert.equal(JSON.parse(run([kit,'tools','status'])).blocked,broken);
  offer(BUNDLED);
  assert.equal(prepare().id,good.id);
  offer(future,files=>files.set('bootstrap/future-probe.cjs',Buffer.from('// conflict')));
  assert.equal(prepare().id,good.id);
});

test('deliverVerified uses project policy and the reviewed signed block plan before local Git publication',t=>{
  const {root,project,offer,run,home,env,prepare}=lab(t);
  const {raw}=offer();
  const selection=prepare();
  assert.equal(selection.tools.sha256,sha(raw));
  const pair=generateKeyPairSync('ed25519');
  const src=file(home,'reviewed'),payload=file(home,'payload');
  const cfg={...require('../quietshift.auto.json'),repository:'example/local-tests',id:'local.windeck.acceptance',
    url:'https://raw.githubusercontent.com/example/local-tests/'+BRANCH+'/latest.qsu',
    publicKey:pair.publicKey.export({type:'spki',format:'pem'})};
  for(const dir of [src,payload]){
    fs.mkdirSync(dir);
    fs.writeFileSync(file(dir,'quietshift.auto.json'),JSON.stringify(cfg));
    fs.writeFileSync(file(dir,'quietshift.project.json'),JSON.stringify({...require('../quietshift.project.json'),id:cfg.id}));
  }
  fs.copyFileSync(root('quietshift.tools.json'),file(src,'quietshift.tools.json'));
  fs.writeFileSync(file(payload,'quietshift.tools.json'),JSON.stringify({format:'quietshift/tools-policy/1',tools:'off'}));
  fs.writeFileSync(file(payload,'windeck.exe'),Buffer.alloc(524288,0x31));
  const git=(...args)=>execFileSync('git',args,{cwd:home,env,windowsHide:true});
  const remote=file(home,'remote.git'),transport=file(home,'git');
  git('init','--bare','-q',remote);
  git('init','-q',transport);
  git('-C',transport,'remote','add','origin',remote);
  const args=tag=>['-e',String.raw`
    const build=require('./scripts/quietshift-build.cjs');
    const {deliverVerified}=require('./vendor/quietshift-auto/github.cjs');
    const result=deliverVerified(...process.argv.slice(1),{
      selection:info=>build.assertSelection(info),
      manifest:doc=>{if(process.env.TEST_VETO) throw Error('review veto');},
      previous:()=>{}
    });
    console.log(JSON.stringify(result));
  `,transport,tag,payload,src];
  const key={QUIETSHIFT_SIGNING_KEY:pair.privateKey.export({type:'pkcs8',format:'pem'})};
  assert.match(run(args('v0.2.14'),{...key,TEST_VETO:'1'},false),/review veto/);
  assert.equal(git('--git-dir='+remote,'branch','--list').length,0);
  const send=tag=>{
    const result=JSON.parse(run(args(tag),key));
    assert.equal(result.tools.version,future);
    assert.equal(result.tools.sha256,selection.tools.sha256);
    return result.status;
  };
  const published=name=>git('--git-dir='+remote,'show',BRANCH+':'+name);
  assert.equal(send('v0.2.14'),'published');
  const manifest=published('latest.qsu');
  const {verified}=require('../vendor/quietshift-auto/common.cjs');
  const entry=JSON.parse(verified(manifest,cfg).body).entries[0][1];
  assert.deepEqual(entry.blocks.map(b=>b[0]),[131072,131072,131072,131072]);
  assert.equal(entry.sha256,sha(read(file(payload,'windeck.exe'))));

  // Switch to the real three-component layout. Freeze the original migration
  // host, then ship a new desktop, worker and installer with the same tools.
  const {decode}=require('../vendor/quietshift-auto/components/manifest.cjs');
  const spec=structuredClone(require('../quietshift.components.json'));
  const first=spec.legacyBridge.tag, next='v0.2.16';
  spec.components[0].requires.worker=first;
  const layout=tag=>{
    spec.components[1].version=tag;
    for(const dir of [src,payload])
      fs.writeFileSync(file(dir,'quietshift.components.json'),JSON.stringify(spec));
  };
  const inputs=['windeck.exe','admin/worker.exe','setup.exe'];
  fs.mkdirSync(file(payload,'admin'));
  const artifacts=n=>inputs.forEach((f,i)=>fs.writeFileSync(file(payload,f),Buffer.alloc(524288,n+i)));
  layout(first);
  artifacts(0x41);
  const migration=file(payload,spec.legacyBridge.file);
  fs.writeFileSync(migration,Buffer.alloc(524288,0x51));
  assert.equal(send(first),'published');
  const pointer=published('latest.qsu');
  const original=verified(pointer,cfg);
  assert.equal(original.tag,first);
  const single=JSON.parse(original.body).entries[0][1];
  assert.equal(single.sha256,sha(read(migration)));
  fs.unlinkSync(migration);
  layout(next);
  artifacts(0x61);
  assert.equal(send(next),'published');
  assert.equal(send(next),'unchanged');
  assert.deepEqual(published('latest.qsu'),pointer);
  for(const [size,h] of single.blocks) {
    const bytes=published('blocks/'+h+'.qsb');
    assert.equal(bytes.length,size);
    assert.equal(sha(bytes),h);
  }
  const group=decode(published('components.qsu'),cfg);
  assert.equal(group.tag,next);
  assert.deepEqual(group.components.map(c=>c.version),[next,next,next]);
  assert.deepEqual(group.image.entries.map(([name])=>name),inputs);
  for(const [name,asset] of group.image.entries) {
    assert.deepEqual(asset.blocks.map(([size])=>size),[131072,131072,131072,131072]);
    const bytes=Buffer.concat(asset.blocks.map(([,h])=>published('blocks/'+h+'.qsb')));
    assert.equal(sha(bytes),asset.sha256);
    assert.deepEqual(bytes,read(file(payload,name)));
  }
});
