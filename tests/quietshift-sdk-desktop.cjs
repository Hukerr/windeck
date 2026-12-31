'use strict';
// Run only via quietshift-acceptance.cjs sdk. Its guard checks both executables,
// their compiled-in temp directory and their disposable application key.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const {setTimeout: wait} = require('node:timers/promises');
const {sha, verified} = require('../vendor/quietshift-auto/common.cjs');
const {release} = require('../vendor/quietshift-auto/publish.cjs');
const {fixture} = require('./quietshift-sdk-fixture.cjs');
const {verify} = require('../scripts/quietshift-bridge.cjs');

function sameWindow(snapshot, prior) {
  assert.equal(snapshot.native.pid, prior.native.pid);
  assert.equal(snapshot.native.version, prior.native.version);
  assert.deepEqual(snapshot.native.rect, prior.native.rect);
  assert.equal(snapshot.isSettings, true);
  assert.equal(snapshot.text, prior.text);
  assert.equal(snapshot.focus, true);
  assert.deepEqual(snapshot.selection, [1,4,'backward']);
  assert.ok(Math.abs(snapshot.scroll-prior.scroll) <= 1);
}

async function exerciseSDK({root,lab,next,cache,feed,config,launch,send,logs,until}) {
  const bridge = path.join(lab,'qs-bridge');
  verify(bridge);
  const {publish,source} = fixture(lab);
  const state = name => {
    const file = path.join(cache,name);
    return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file)) : null;
  };
  const sdk = () => state('sdk-check.json');
  const descriptor = () => state('sdk-inspect.json');
  const healthy = () => logs().split(' healthy pid=').length - 1;
  const profile = path.join(lab,'profile');
  const status = () => JSON.parse(execFileSync(path.join(bridge,'runtime/node.exe'), ['--no-global-search-paths',
    path.join(bridge,'start.cjs'),'sdk'], {cwd:bridge, windowsHide:true, timeout:10000,
    env:{SystemRoot:process.env.SystemRoot, SystemDrive:process.env.SystemDrive, LOCALAPPDATA:profile}}));
  const offline = path.join(lab,'network-down');
  const sdkChecks = () => [...logs().matchAll(/^(\d+) \d+ sdk-check\.json /gm)].map(m => Number(m[1]));
  const events = name => [...logs().matchAll(new RegExp('^(\\d+) \\d+ '+name+'\\r?$','gm'))].map(m => Number(m[1]));
  const starts = () => events('sdk start');
  const finishes = () => events('sdk finish');
  // Exercise the real installed-plan path, including an offline launch.
  assert.equal(config.sdkInterval,'5s');
  fs.writeFileSync(offline,'',{flag:'wx'});
  publish('1.0.1');
  launch();
  await until(() => healthy() === 1);
  const before = await send('inspect');
  assert.equal(before.native.policy.enabled,false);
  assert.equal(before.native.version,require('../package.json').version);
  await wait(1400);
  assert.equal(sdk(), null);
  const enabled = await send('enable');
  assert.equal(enabled.native.policy.enabled,true);
  assert.equal(enabled.native.policy.supportsSeconds,true);
  assert.equal(Number(enabled.interval),900);
  assert.equal(enabled.sdkVisible,false);
  assert.deepEqual(enabled.sdkFields,[]);
  await until(() => logs().includes('sdk plan Some(5s)'));
  await wait(1500);
  assert.equal(starts().length,0);
  assert.equal(sdkChecks().length,0);
  assert.equal(sdk(), null);
  assert.ok(!logs().includes(' checking'));
  fs.unlinkSync(offline);
  assert.deepEqual(enabled.choices, [0,60,300,900,1800,3600,10800,14400,18000,21600,28800,43200,86400,259200,604800]);
  const checks = () => [...logs().matchAll(/^(\d+) \d+ checking\r?$/gm)].map(m => Number(m[1]));
  const change = async (action,seconds) => {
    const offset = logs().length;
    const current = await send(action);
    assert.equal(current.native.pid, before.native.pid);
    assert.equal(current.native.policy.authorized,true);
    assert.equal(current.native.policy.enabled,seconds !== 0);
    assert.equal(Number(current.interval),seconds);
    if (seconds) assert.equal(current.native.policy.seconds,seconds);
    await until(() => logs().slice(offset).split('\n').some(line =>
      line.includes(' '+seconds+'s failures=') && line.includes(seconds ? 'Ok(Some(' : 'Ok(None)')));
  };
  // Allow one missing app manifest. Check backoff, then turn off just that
  // channel. The SDK must still be able to update without a WinDeck release.
  await until(() => logs().includes('clock normal 900s failures=1 Ok(Some('));
  assert.equal(checks().length,1);
  await change('off',0);
  await send('type');
  await send('compose');
  const input = await send('inspect');
  assert.equal(input.text, 'Quiet');
  // The application manifest does not exist until after two real SDK swaps.
  await until(() => sdk()?.active === '1.0.1');
  sameWindow(await send('inspect'),input);
  publish('1.2.0');
  await until(() => sdk()?.active === '1.2.0');
  const runs = sdkChecks();
  assert.ok(runs.length >= 2 && starts()[1]-finishes()[0] >= 4999);
  assert.ok(starts()[0] >= events('network up')[0]);
  assert.equal(logs().split('sdk plan ').length-1, 1);
  console.log('SDK startup after reconnect, developer interval observed',runs[1]-runs[0],'ms');
  sameWindow(await send('inspect'),input);
  assert.equal(descriptor(), null);
  assert.equal(state('last-check'), null);
  assert.ok(logs().includes(' offline'));
  const stable = status();
  assert.equal(stable.current,'1.2.0');
  assert.equal(stable.previous,'1.0.1');
  console.log('SDK only', input.native.pid, stable.previous, stable.current, input.selection);
  publish('1.3.0',{unhealthy:true});
  await until(() => sdk()?.result === 'failed');
  const recovered = status();
  assert.equal(recovered.current,'1.2.0');
  assert.equal(recovered.blocked,'1.3.0');
  sameWindow(await send('inspect'),input);
  assert.equal(checks().length,1);
  // Trigger a local status 304. Do not shorten the 60-second application
  // interval. The independently accelerated SDK test timer must not change it.
  const unchanged = path.join(lab,'not-modified');
  fs.writeFileSync(unchanged,'',{flag:'wx'});
  await change('minute',60);
  await until(() => state('last-check') && logs().includes('clock normal 60s failures=0 Ok(Some('));
  const started = checks().at(-1);
  assert.equal(checks().length,2);
  await change('five',300);
  await change('fifteen',900);
  await change('thirty',1800);
  await change('sixHours',21600);
  await change('minute',60);
  await until(() => checks().length >= 3,80000);
  const elapsed = checks()[2]-started;
  assert.ok(elapsed >= 60000 && elapsed < 74000, 'one-minute check: '+elapsed+' ms');
  assert.equal(checks().length,3);
  sameWindow(await send('inspect'),input);
  await change('off',0);
  fs.writeFileSync(offline,'',{flag:'wx'});
  // A check started before the connectivity hint changed may still be
  // verifying its files. Count dispatches, not late arrivals of its result.
  await until(() => events('network down').length === 1);
  const down = events('network down')[0];
  const idleCount = starts().length;
  assert.ok(starts().at(-1) <= down);
  await until(() => finishes().length === idleCount);
  assert.equal(sdkChecks().length,idleCount);
  await wait(5700);
  assert.equal(starts().length,idleCount);
  assert.equal(sdkChecks().length,idleCount);
  const connectedAt = Date.now();
  fs.unlinkSync(offline);
  await until(() => starts().length > idleCount);
  const delay = starts().at(-1)-connectedAt;
  assert.ok(starts().at(-1) >= events('network up')[1] && delay >= 0 && delay < 5000);
  await until(() => finishes().length === idleCount+1);
  await wait(2500);
  assert.equal(starts().length,idleCount+1);
  assert.equal(sdkChecks().length, idleCount+1);
  assert.equal(checks().length,3);
  assert.equal(logs().split('sdk plan ').length-1, 1);
  console.log('SDK only, offline paused and one reconnect check after', delay, 'ms');
  fs.writeFileSync(offline,'',{flag:'wx'});
  await until(() => events('network down').length === 2);
  await change('five',300);
  await wait(3100);
  assert.equal(checks().length,3);
  console.log('Clock',before.native.pid,'15m default, 4 minute choices, 6h, off, 304, offline OK; 1m elapsed',elapsed);
  fs.unlinkSync(unchanged);
  // The SDK source now stays offline, including during the application switch.
  fs.unlinkSync(source);
  const tag = 'v'+before.native.version.replace(/\d+$/,n=>String(Number(n)+1));
  const signed = await release(next,tag,feed,path.join(root,'acceptance.pem'));
  assert.equal(signed.status,'published');
  const restored = Date.now();
  fs.unlinkSync(offline);
  await until(() => logs().includes(' waiting'),60000);
  assert.equal(checks().length,4);
  assert.ok(checks()[3] >= restored && checks()[3]-restored < 12000);
  assert.ok(logs().includes('clock online 300s failures=0 Ok(Some('));
  console.log('Online catch-up delay',checks()[3]-restored);
  assert.equal(descriptor().active,'1.2.0');
  assert.equal(descriptor().result,'matched');
  const scan = await send('scan');
  assert.ok(scan.scan);
  sameWindow(scan,input);
  await wait(2400);
  sameWindow(await send('done'), input);
  const last = await send('typing');
  assert.equal(last.text,'QuietShift');
  assert.equal(last.native.pid,before.native.pid);
  await until(() => logs().includes(' observing'));
  const after = await send('inspect');
  assert.equal('v'+after.native.version,tag);
  assert.equal(after.native.policy.seconds,300);
  assert.notEqual(last.native.pid, after.native.pid);
  assert.equal(after.native.origin,last.native.origin);
  assert.ok(after.native.tray && after.match?.includes('自动更新'));
  sameWindow(after, {...last,native:{...last.native,pid:after.native.pid,version:after.native.version}});
  assert.ok((await send('enter')).isSettings);
  await until(() => logs().includes(' confirmed'));
  const manifest = fs.readFileSync(path.join(cache,'current.qsu'));
  assert.ok(manifest.equals(fs.readFileSync(path.join(feed,'latest.qsu'))));
  const hash = JSON.parse(verified(manifest,config).body).entries[0][1].sha256;
  const tested = path.join(cache,hash,'windeck.exe');
  assert.equal(sha(fs.readFileSync(tested)),hash);
  assert.equal(sha(fs.readFileSync(path.join(next,'windeck.exe'))),hash);
  assert.ok(fs.statSync(path.join(cache,'before-switch.sqlite')).size > 0);
  console.log('Application handover',last.native.pid,after.native.pid,after.text,after.selection,after.scroll,after.native.rect);
  await send('quit');
  fs.renameSync(feed,path.join(root,'offline'));
  launch();
  await until(() => healthy() === 3);
  await until(() => logs().split('sdk plan ').length-1 === 2);
  const cold = await send('inspect');
  assert.equal('v'+cold.native.version,tag);
  assert.equal(Number(cold.interval),300);
  assert.ok(cold.native.tray && cold.isSettings);
  // Simulate an early crash of this exact, freshly verified test child only.
  // Check the held Process handle's absolute image path before terminating it.
  execFileSync('pwsh.exe',['-NoProfile','-NonInteractive','-Command',`
    $ErrorActionPreference='Stop'
    $p = Get-Process -Id ([int]$env:QS_TEST_PID)
    $null = $p.Handle
    if ($p.MainModule.FileName -ne $env:QS_TEST_EXE) { throw 'Unexpected acceptance image' }
    $p.Kill()
  `], {env:{...process.env,QS_TEST_PID:String(cold.native.pid),QS_TEST_EXE:tested},windowsHide:true,timeout:10000});
  await until(() => logs().includes(' rolledBack'));
  const fallback = await send('inspect');
  assert.equal(fallback.native.version,before.native.version);
  assert.notEqual(fallback.native.pid,cold.native.pid);
  assert.ok(fallback.native.tray && fallback.isSettings);
  assert.ok(fs.readFileSync(path.join(cache,'trial.qsu')).equals(manifest));
  assert.equal((await send('disable')).native.policy.enabled,false);
  await wait(1800);
  const paused = sdk();
  await wait(6200);
  assert.deepEqual(sdk(),paused);
  await send('quit');
  console.log('Offline recovery', cold.native.pid, fallback.native.pid, 'SDK quarantine',recovered.blocked, 'pause OK');
}
module.exports = {exerciseSDK};
