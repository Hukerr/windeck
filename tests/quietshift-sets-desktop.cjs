'use strict';
// Actual Windows applications and protocol. No real install or privileged
// operation. Only usable with the disposable quietshift-local build.
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const {execFileSync}=require('node:child_process');
const {setTimeout:wait}=require('node:timers/promises');
const {bundle,release}=require('../vendor/quietshift-auto/publish.cjs');
const {decode}=require('../vendor/quietshift-auto/components/manifest.cjs');
const {sha,verified}=require('../vendor/quietshift-auto/common.cjs');
const {fixture}=require('./quietshift-sdk-fixture.cjs');

async function exerciseSets({root,lab,next,cache,feed,config,launch,send,logs,until}) {
  const file=path.join, local=name=>file(lab,name), read=fs.readFileSync;
  const key=file(root,'acceptance.pem');
  const spec=require('../quietshift.components.json');
  const tag=spec.legacyBridge.tag;
  const reuse=process.env.WINDECK_TEST_REUSE_WORKER==='1';
  const to='v'+tag.slice(1).replace(/\d+$/,n=>String(Number(n)+1));
  const touch=n=>fs.writeFileSync(local(n),'',{flag:'wx'});
  const remove=n=>fs.unlinkSync(local(n));
  const count=n=>logs().split(n).length-1;
  const seen=(n,i=1)=>until(()=>count(n)>=i,65000);
  const bridge=local('qs-bridge');
  const old=local('old/windeck.exe');
  // Optional second fixture: the v0.2.10 entry still installed on machines
  // whose last single-file host has already reached v0.2.14.
  const oldest=local('old10/windeck.exe');
  const from10=fs.existsSync(oldest);
  for (const exe of from10?[old,oldest]:[old])
    for (const marker of [config.id,config.publicKey.split('\n')[1],path.basename(root),'WINDECK_ACCEPTANCE'])
      assert.ok(read(exe).includes(marker));
  for(const [dir,ver] of [[lab,tag],[next,to]]) {
    const layout=structuredClone(spec);
    // Exercise a genuine change of management protocol binaries. Ordinary
    // UI-only releases keep the last signed worker and skip this gate.
    layout.components[1].version=reuse?tag:ver;
    if (dir===next && reuse) fs.copyFileSync(local('admin/worker.exe'),file(next,'admin/worker.exe'));
    fs.writeFileSync(file(dir,'quietshift.components.json'),JSON.stringify(layout),{flag:'wx'});
    const worker=file(dir,'admin/worker.exe');
    const probe=execFileSync(worker,['--windeck-worker-check'],{encoding:'utf8',windowsHide:true});
    assert.equal(probe.trim(),'windeck/admin/1 '+layout.components[1].version.slice(1)+' streaming');
    // Simulated installer consumes a versioned PE and deploys a prepared seed.
    fs.copyFileSync(file(dir,'windeck.exe'),file(dir,'setup.exe'));
  }
  fs.copyFileSync(local('windeck.exe'),local(spec.legacyBridge.file));
  bundle(lab,tag,local('seed'),key);
  const {publish}=fixture(lab);
  publish('1.0.1');
  for(const f of ['component-base.qsu','component-base.blocks','component-machine'])
    fs.renameSync(local('seed/'+f),file(bridge,f));
  fs.copyFileSync(path.join(__dirname,'quietshift-components-local.cjs'),file(bridge,'local.cjs'));
  fs.renameSync(bridge,local('prepared'));
  touch('migration-test');
  touch('decline');
  if (from10) {
    const prior=local('old');
    for (const name of ['quietshift.auto.json','quietshift.project.json'])
      fs.copyFileSync(local(name),file(prior,name),fs.constants.COPYFILE_EXCL);
    await release(prior,'v0.2.14',feed,key);
    launch(oldest);
    await seen(' healthy pid=');
    const first=await send('inspect');
    assert.equal(first.native.version,'0.2.10');
    await send('enable');
    await seen(' confirmed');
    console.log('Previous launcher',first.native.version,first.native.pid);
  }
  const base=await release(lab,tag,feed,key);
  assert.equal(base.status,'published');
  const original=read(file(feed,'latest.qsu'));
  assert.equal(verified(original,config).tag,tag);
  const group=decode(read(file(feed,'components.qsu')),config);
  assert.equal(group.tag,tag);
  assert.equal(group.payload,decode(read(local('prepared/component-base.qsu')),config).payload);
  if (!from10) {
    launch(old);
    await seen(' healthy pid=');
  }
  const start=await send('inspect');
  assert.equal(start.native.version,'0.2.14');
  assert.equal(start.native.policy.enabled,from10);
  if (from10) {
    assert.equal(start.native.origin,oldest);
    assert.equal(start.native.policy.seconds,86400);
  } else {
    await send('enable');
    await send('five');
  }
  await seen(' confirmed',from10?2:1);
  const m=await send('inspect');
  assert.equal('v'+m.native.version,tag);
  assert.equal(m.native.grouped,false);
  await seen('migration test permission');
  await wait(2100);
  assert.equal(count('migration test permission'),1);
  assert.ok((await send('inspect')).native.policy.retryRequired);
  remove('decline');
  await send('type');
  await send('compose');
  await send('retry');
  await wait(1500);
  assert.equal(count('migration test permission'),1);
  await send('done');
  const before=await send('typing');
  await seen('migration live');
  const now=await send('inspect');
  assert.equal(now.native.grouped,true);
  assert.equal(now.native.worker,tag.slice(1));
  assert.equal(now.native.policy.seconds,from10?86400:300);
  assert.ok(now.native.tray && now.isSettings && now.focus);
  assert.equal(now.text,before.text);
  assert.deepEqual(now.selection,before.selection);
  assert.deepEqual(now.native.rect,before.native.rect);
  assert.equal(count('migration test permission'),2);
  assert.ok(fs.existsSync(file(cache,'before-switch.sqlite')));
  console.log('Legacy app and launcher migration', start.native.pid,m.native.pid,now.native.pid,now.text,now.selection);
  await send('enter');
  await send('off');
  await seen('"active":"1.0.1"');
  publish('1.2.0');
  await seen('"active":"1.2.0"');
  assert.equal((await send('inspect')).native.pid,now.native.pid);
  assert.ok(now.sdkVisible===false && now.sdkFields.length===0);
  console.log('Separate signed runtime on fixed application with application checks disabled');
  const gate=local('gate.log');
  const calls=()=>fs.existsSync(gate)?read(gate).toString().trim().split('\n').length:0;
  touch('decline');
  await release(next,to,feed,key);
  assert.ok(original.equals(read(file(feed,'latest.qsu'))));
  const offer=decode(read(file(feed,'components.qsu')),config);
  await send('five');
  if (!reuse) {
    await until(()=>calls()===1,60000);
    await seen(' declined');
    await send('off'); await send('five');
    await seen('components declined',2);
    assert.equal(calls(),1);
    assert.equal((await send('inspect')).native.pid,now.native.pid);
    remove('decline');
    await send('retry');
    await until(()=>calls()===2,45000);
  } else assert.equal(offer.system.digest,group.system.digest);
  await seen(' confirmed',from10?3:2);
  const upgraded=await send('inspect');
  assert.equal('v'+upgraded.native.version,to);
  assert.equal(upgraded.native.worker,reuse?tag.slice(1):upgraded.native.version);
  assert.equal(calls(),reuse?0:2);
  assert.equal(upgraded.native.grouped,true);
  assert.equal(upgraded.native.policy.seconds,300);
  assert.ok(upgraded.native.tray);
  const folder=local('profile/QuietShift/Auto/app-'+config.id+'-'+sha(config.publicKey+config.target).slice(0,12)+'/components');
  const row=()=>JSON.parse(read(file(folder,'sets.json')));
  assert.equal(row().active.hash,offer.hash);
  assert.ok(row().previous);
  const exe=file(folder,'sets/'+offer.hash+'/app/windeck.exe');
  assert.equal(sha(read(exe)),sha(read(file(next,'windeck.exe'))));
  console.log(reuse?'UI-only upgrade, reused worker':'Updated worker, deny persisted, explicit retry',
    upgraded.native.version,upgraded.native.pid,upgraded.native.worker,'machine requests',calls());
  await send('quit');
  touch('network-down');
  const prior=count(' healthy pid=');
  launch();
  await seen(' healthy pid=',prior+1);
  const cold=await send('inspect');
  assert.equal(cold.native.version,upgraded.native.version);
  execFileSync('pwsh.exe',['-NoProfile','-NonInteractive','-Command',`
    $ErrorActionPreference='Stop'
    $p = Get-Process -Id ([int]$env:QS_TEST_PID)
    $null = $p.Handle
    if ($p.MainModule.FileName -ne $env:QS_TEST_EXE) { throw 'Unexpected acceptance image' }
    $p.Kill()
  `], {env:{...process.env,QS_TEST_PID:String(cold.native.pid),QS_TEST_EXE:exe},windowsHide:true,timeout:10000});

  await seen(' rolledBack');
  const fallback=await send('inspect');
  assert.equal(fallback.native.version,tag.slice(1));
  assert.equal(fallback.native.worker,tag.slice(1));
  assert.equal(fallback.native.policy.seconds,300);
  assert.equal(row().blocked,offer.version);
  // A completion from the failed PID must not disable the restored clock.
  await until(()=>logs().split(' rolledBack').at(-1).includes('clock startup 300s failures=0 Ok('),30000);
  assert.ok(!logs().split(' rolledBack').at(-1).includes('scheduleError'));
  assert.equal((await send('inspect')).native.pid,fallback.native.pid);
  console.log('Offline rollback of both executables',cold.native.pid,fallback.native.pid, fallback.native.worker);
  await send('quit');
}
module.exports={exerciseSets};
