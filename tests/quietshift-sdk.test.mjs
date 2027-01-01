import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {generateKeyPairSync} from 'node:crypto';
import {createRequire} from 'node:module';
import {spawnSync} from 'node:child_process';
const require = createRequire(import.meta.url);
const {verify} = require('../scripts/quietshift-bridge.cjs');
const {fixture} = require('./quietshift-sdk-fixture.cjs');
const {bridge} = require('../vendor/quietshift-auto/bootstrap/install.cjs');
const {sha, wire, serial} = require('../vendor/quietshift-auto/common.cjs');
const {packApp} = require('../vendor/quietshift-auto/sdk/quietshift-native/image.cjs');
const lock = require('../scripts/quietshift-bridge.lock.json');
const config = require('../quietshift.auto.json');
const trust = require('../vendor/quietshift-auto/bootstrap/trust.json');
function fresh(t) {
  const dir = fs.mkdtempSync(path.join(fs.realpathSync.native(os.tmpdir()),'qs-win-test-'));
  t.after(() => fs.rmSync(dir,{recursive:true,force:true,maxRetries:3}));
  return dir;
}

test('independent SDK authority, immutable installed bootstrap and single-host application', t => {
  assert.equal(config.sdk, 'compatible');
  assert.equal(config.checkInterval, '15m');
  assert.equal(config.url, 'https://raw.githubusercontent.com/Hukerr/windeck/quietshift-updates/latest.qsu');
  assert.equal(trust.source, 'https://raw.githubusercontent.com/Hukerr/QuietShift/quietshift-sdk/auto-v1.qsu');
  assert.notEqual(trust.publicKey, config.publicKey);
  assert.deepEqual(require('../quietshift.project.json').files, ['windeck.exe']);
  if (process.platform !== 'win32' || process.arch !== 'x64') return;
  const dir = path.join(fresh(t),'qs-bridge');
  bridge(path.resolve(import.meta.dirname,'..'),dir,'compatible',undefined,{tools:undefined});
  fs.copyFileSync(path.join(import.meta.dirname,'../scripts/quietshift-session.cjs'),path.join(dir,'windeck-session.cjs'));
  const expected = Object.fromEntries(Object.entries(lock).filter(([name]) => !name.startsWith('runtime/')));
  verify(dir, expected);
  const extra = path.join(dir,'extra.dll');
  fs.writeFileSync(extra,'test');
  assert.throws(() => verify(dir, expected), /Unexpected/);
  fs.unlinkSync(extra);
  fs.appendFileSync(path.join(dir,'bootstrap/trust.json'),' ');
  assert.throws(() => verify(dir, expected), /Digest mismatch/);
  fs.unlinkSync(path.join(dir,'bootstrap/trust.json'));
  assert.throws(() => verify(dir, expected), /Missing files/);
});

test('Stable doctor matches the installed plan and detects stale or overridden bridge files', t => {
  if (process.platform !== 'win32' || process.arch !== 'x64') return;
  const root = path.resolve(import.meta.dirname,'..');
  const dest = path.join(fresh(t),'qs-bridge');
  bridge(root,dest,undefined,undefined,{tools:undefined});
  const host = ['src-tauri/src/quietshift/qs_bridge.rs','src-tauri/src/quietshift/supervisor.rs',
    'src/components/QuietUpdates.svelte','src-tauri/src/quietshift/schedule.rs'];
  function doctor(expected = 0) {
    const {status,stdout,stderr} = spawnSync(process.execPath, [
      'vendor/quietshift-auto','doctor','--installed',dest,'--expect','bridge',
      ...host.flatMap(f => ['--host',f]),
    ], {cwd:root, encoding:'utf8', timeout:10000, windowsHide:true});
    assert.equal(status,expected,stderr || stdout);
    return JSON.parse(stdout);
  }
  const report = doctor();
  assert.equal(report.format,'quietshift/doctor/1');
  assert.equal(report.toolVersion,require('../vendor/quietshift-auto/package.json').version);
  assert.deepEqual(report.project.tools,{enabled:true,policy:'compatible'});
  assert.deepEqual(report.errors,[]);
  assert.deepEqual(report.installed.sdk, report.project.sdk);
  assert.deepEqual(report.project.sdk, {policy:'compatible',enabled:true,interval:'1h',intervalMs:3600000,source:'default'});
  assert.deepEqual(report.installed.application, {intervalMs:900000,checksUI:false});
  const signals = new Set(report.host.flatMap(h => h.signals.map(s => s.code)));
  for (const needed of ['NATIVE_PLAN','CACHE_ONLY','SDK_REFRESH']) assert.ok(signals.has(needed));
  for (const stale of ['SIX_HOUR_LITERAL','INTERVAL_TEXT','INTERVAL_OVERRIDE','BUNDLED_PIN','SDK_UI_STATE']) assert.ok(!signals.has(stale));
  const configPath = path.join(dest,'quietshift.auto.json');
  fs.writeFileSync(configPath,JSON.stringify({...config, sdkInterval:'9s'}));
  assert.deepEqual(doctor(1).errors,['SDK_INTERVAL']);
  fs.writeFileSync(configPath,JSON.stringify(config));
  fs.appendFileSync(path.join(dest,'bootstrap/sdk-clock.cjs'),' ');
  assert.deepEqual(doctor(1).errors,['BOOTSTRAP']);
});

test('native commands activate stable SDKs independently, recover on failure and check the identical app bytes', t => {
  const lab = fresh(t);
  const dest = path.join(lab,'qs-bridge');
  const keys = generateKeyPairSync('ed25519');
  const app = {...config, id:'local.windeck.acceptance',target:process.platform+'-'+process.arch,repository:null,
    url:'https://example.invalid/latest.qsu',publicKey:keys.publicKey.export({type:'spki',format:'pem'})};
  fs.writeFileSync(path.join(lab,'quietshift.auto.json'),JSON.stringify(app));
  bridge(lab,dest,'compatible');
  const {publish,source} = fixture(lab);
  const version = serial('v0.2.11');
  fs.writeFileSync(path.join(lab,'windeck.exe'),Buffer.alloc(131072,4));
  const image = packApp({root:lab,framework:'tauri',entry:'windeck.exe',blockDir:path.join(lab,'blocks'),version});
  const raw = wire.encode(app.id,version,image,keys.privateKey);
  function run(args, input, reject=false) {
    const {status,stdout,stderr} = spawnSync(process.execPath,['--no-global-search-paths',path.join(dest,'start.cjs'),...args],{
      cwd:dest, input, encoding:'utf8',timeout:30000,windowsHide:true,env:{SystemRoot:process.env.SystemRoot,
        SystemDrive:process.env.SystemDrive,LOCALAPPDATA:lab,USERPROFILE:lab,HOME:lab,TEMP:lab,TMP:lab,QUIETSHIFT_NO_PROMPT:'1'}});
    assert.equal(status, reject?1:0, stderr || stdout);
    if (!reject) return JSON.parse(stdout);
  }
  const checks = (...args) => run(['checks', ...args]);
  const plan = () => run(['native','--sdk-plan']);
  const defaultPlan = {format:'quietshift/sdk-plan/1',enabled:true,intervalMs:3600000};
  assert.deepEqual(plan(),defaultPlan);
  const save = overrides => fs.writeFileSync(path.join(dest,'quietshift.auto.json'), JSON.stringify({...app,...overrides}));
  save({sdkInterval:'37s'});
  assert.deepEqual(plan(),{...defaultPlan,intervalMs:37000});
  save({sdk:'off'});
  assert.deepEqual(plan(),{...defaultPlan,enabled:false,intervalMs:0});
  for (const sdkInterval of ['off','0s','1.5h','169h']) {
    save({sdkInterval});
    run(['native','--sdk-plan'],undefined,true);
  }
  save({});
  assert.deepEqual(checks(), {choice:'default',defaultInterval:'15m',intervalMs:900000,enabled:true});
  for (const seconds of [60,300,900,1800,3600,21600,86400,133200,604800]) {
    const saved = checks(seconds+'s');
    assert.equal(saved.intervalMs,seconds * 1000);
    assert.equal(saved.delayMs,undefined);
    const {delayMs,choice} = checks('plan','0','normal');
    assert.equal(choice,seconds+'s');
    assert.ok(delayMs >= seconds*1000 && delayMs <= seconds*1000 + Math.min(60000,seconds*100));
  }
  for (const invalid of ['0s','15','1.5m','169h']) run(['checks',invalid],undefined,true);
  assert.equal(checks('status').intervalMs,604800000);
  checks('1m');
  const retry = checks('plan','2','normal').delayMs;
  assert.ok(retry >= 240000 && retry <= 264000);
  for (const event of ['startup','online']) {
    const {delayMs} = checks('plan','2',event);
    assert.ok(delayMs >= 0 && delayMs <= 2000);
  }
  checks('off');
  assert.equal(checks('plan','0','startup').delayMs,null);
  assert.deepEqual(plan(),defaultPlan);
  const report = () => run(['sdk']);
  const refresh = reject => run(['sdk','check'],undefined,reject);
  const inspect = ['native','v0.2.11','--stdin'];
  assert.equal(report().policy,'compatible');
  publish('1.2.1');
  assert.equal(refresh().active, '1.2.1');
  publish('1.3.0');
  // A minute-level application check must not fetch the newer SDK.
  const cached = [...inspect,'--cached-sdk'];
  const result = run(cached,raw);
  assert.equal(result.sdk,'1.2.1');
  assert.equal(result.digest,sha(raw));
  assert.equal(report().current,'1.2.1');
  assert.equal(checks().enabled,false);
  assert.equal(refresh().active, '1.3.0');
  assert.equal(report().previous, '1.2.1');
  for (const v of ['1.2.2','1.4.0-rc.1']) {
    publish(v);
    assert.equal(refresh().active,'1.3.0');
  }
  for (const options of [{badSignature:true}, {node:'99.0.0'}, {api:2}]) {
    publish('1.4.0',options);
    refresh(true);
    assert.equal(report().current,'1.3.0');
  }
  publish('2.0.0');
  refresh(true);
  publish('1.4.0',{unhealthy:true});
  refresh(true);
  assert.equal(report().blocked,'1.4.0');
  assert.equal(report().current,'1.3.0');
  publish('1.5.0',{wrongOffer:true});
  assert.equal(run(inspect,raw).sdk,'1.3.0');
  assert.equal(report().blocked,'1.5.0');
  fs.unlinkSync(source);
  refresh(true);
  const same = run(cached,raw);
  assert.equal(same.sdk,'1.3.0');
  assert.equal(same.digest,sha(raw));
  assert.equal(same.status,'unchanged');
  assert.equal(run(['native','v0.2.10','--stdin'],raw).status,'available');
  run(cached,wire.encode('another.app',version,image,keys.privateKey),true);
  raw[0] ^= 1;
  run(cached,raw,true);
  assert.equal(report().current,'1.3.0');
});
