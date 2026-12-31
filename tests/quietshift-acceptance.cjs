'use strict';
// Windows desktop acceptance. Uses the actual WinDeck binaries, native Auto
// packer and Tauri controls. No release events or synthetic host processes.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { generateKeyPairSync } = require('node:crypto');
const { spawn } = require('node:child_process');
const { setTimeout: wait } = require('node:timers/promises');
const { release } = require('../vendor/quietshift-auto/publish.cjs');
const { sha, settings, verified } = require('../vendor/quietshift-auto/common.cjs');

const id = 'local.windeck.acceptance';
const temp = fs.realpathSync.native(os.tmpdir());
const read = (...parts) => fs.readFileSync(path.join(...parts));
const write = (file, data) => fs.writeFileSync(file, data, { flag: 'wx', mode: 0o600 });
function init() {
  const root = fs.mkdtempSync(path.join(temp, 'windeck-qs-'));
  const pair = generateKeyPairSync('ed25519');
  // The production config is never edited. Only the compiled-in lab and
  // its copy of the bridge receive an accelerated developer interval.
  const cfg = { ...require('../quietshift.auto.json'), id, repository: null, sdkInterval: '5s',
    url: 'https://example.invalid/latest.qsu', publicKey: pair.publicKey.export({format:'pem', type:'spki'}) };
  write(path.join(root,'acceptance.pem'), pair.privateKey.export({format:'pem', type:'pkcs8'}));
  for (const dir of ['lab','next']) {
    fs.mkdirSync(path.join(root,dir));
    write(path.join(root,dir,'quietshift.auto.json'), JSON.stringify(cfg));
    write(path.join(root,dir,'quietshift.project.json'), JSON.stringify({...require('../quietshift.project.json'), id}));
  }
  console.log(root);
}

async function until(get, timeout = 20000) {
  const end = Date.now() + timeout;
  do {
    const result = get();
    if (result) return result;
    await wait(50);
  } while (Date.now() < end);
  throw Error('Timed out waiting for ' + get.toString().slice(0,100));
}

async function exercise(root, sdk = false, sets = false) {
  assert.equal(path.dirname(root), temp);
  assert.match(path.basename(root), /^windeck-qs-[\w-]+$/);
  const lab = path.join(root, 'lab');
  const next = path.join(root, 'next');
  const cache = path.join(lab,'profile','quietshift');
  const feed = path.join(lab,'feed');
  const config = settings(lab);
  assert.equal(config.id, id);
  assert.equal(config.repository, null);
  assert.notEqual(config.publicKey, require('../quietshift.auto.json').publicKey);
  for (const dir of [lab, next]) {
    assert.equal(fs.realpathSync.native(dir),dir);
    assert.deepEqual(settings(dir),config);
    const exe = read(dir,'windeck.exe');
    if (sets || sdk) require('../scripts/quietshift-components.cjs').assertDesktop(exe);
    for (const marker of [id, 'WINDECK_ACCEPTANCE', config.publicKey.split('\n')[1], path.basename(root)]) {
      assert.ok(exe.includes(marker), 'Use only the two quietshift-local builds compiled for this test directory');
    }
  }
  for (const file of ['profile','step','feed','report.json','acceptance.log']) {
    assert.ok(!fs.existsSync(path.join(lab,file)), 'Use a fresh test directory');
  }
  const step = path.join(lab,'step');
  const report = path.join(lab,'report.json');
  let entry;
  function launch(image=path.join(lab,'windeck.exe')) {
    entry = spawn(image, ['--open=settings:update'], {
      cwd:lab, stdio:'ignore', env:{...process.env, WINDECK_ACCEPTANCE:'1',
        WEBVIEW2_USER_DATA_FOLDER:path.join(root,'webview')}
    });
  }
  const logs = () => fs.existsSync(path.join(lab,'acceptance.log')) ? read(lab,'acceptance.log').toString() : '';
  async function send(action) {
    if (!sets || !logs().includes('migration live')) assert.equal(entry.exitCode, null, 'WinDeck exited before ' + action);
    fs.rmSync(report,{force:true});
    write(step + '.tmp',action);
    fs.renameSync(step + '.tmp',step);
    if (action === 'quit') {
      if (sets && entry.exitCode===0) { await until(()=>!fs.existsSync(step)); await wait(1900);return; }
      return until(() => entry.exitCode === 0);
    }
    await until(() => fs.existsSync(report));
    const data = JSON.parse(read(report));
    assert.equal(data.error, undefined, data.error);
    assert.equal(data.action,action);
    return data;
  }
  try {
    if (sets) return await require('./quietshift-sets-desktop.cjs').exerciseSets({root,lab,next,cache,feed,config,launch,send,logs,until});
    if (sdk) {
      const { exerciseSDK } = require('./quietshift-sdk-desktop.cjs');
      return await exerciseSDK({root, lab, next, cache, feed, config, launch, send, logs, until});
    }
    launch();
    await until(() => logs().includes(' healthy pid='));
    const before = await send('inspect');
    assert.equal(before.native.version,'0.2.6');
    assert.equal(before.native.policy.enabled,false);
    assert.equal((await send('enable')).native.policy.enabled,true);
    await send('type');
    await send('compose');
    const signed = await release(next,'v0.2.7',feed,path.join(root,'acceptance.pem'));
    assert.equal(signed.status,'published');
    await until(() => logs().includes(' waiting'),45000);
    await wait(2500);
    assert.equal((await send('done')).native.pid, before.native.pid);
    const last = await send('typing');
    assert.equal(last.text,'QuietShift');
    assert.equal(last.native.pid,before.native.pid);
    assert.equal(last.match,undefined);
    await until(() => logs().includes(' observing'));
    const after = await send('inspect');
    assert.equal(after.native.version,'0.2.7');
    assert.notEqual(after.native.pid,last.native.pid);
    assert.equal(after.native.origin,last.native.origin);
    assert.ok(after.match?.includes('自动更新') && after.native.tray);
    assert.ok(after.focus && last.focus);
    assert.equal(after.text,last.text);
    assert.deepEqual(after.selection,[1,4,'backward']);
    assert.deepEqual(after.native.rect,last.native.rect);
    assert.ok(Math.abs(after.scroll-last.scroll) <= 1);
    assert.ok((await send('enter')).isSettings);
    await until(() => logs().includes(' confirmed'));
    await send('quit');
    const manifest = read(cache,'current.qsu');
    assert.ok(manifest.equals(read(feed,'latest.qsu')));
    const payload = JSON.parse(verified(manifest,config).body).entries[0][1];
    assert.equal(sha(read(next,'windeck.exe')),payload.sha256);
    assert.ok(read(cache,payload.sha256,'windeck.exe').equals(read(next,'windeck.exe')));
    fs.renameSync(feed,path.join(root,'offline'));
    launch();
    await until(() => logs().split(' healthy pid=').length === 4);
    const cold = await send('inspect');
    assert.equal(cold.native.version,'0.2.7');
    assert.ok(cold.native.tray && cold.isSettings);
    await send('quit');
    console.log(JSON.stringify({from:last.native.pid, to:after.native.pid, offline:cold.native.pid,
      selection:after.selection, scroll:after.scroll, rect:after.native.rect, host:payload.sha256, manifest:signed.sha256}));
  } finally {
    if (sets && entry && entry.exitCode!==null && logs().includes('migration live') && !fs.existsSync(step)) {
      write(step,'quit');
    }
    if (entry && entry.exitCode === null) {
      // Only the isolated supervisor spawned above may be stopped.
      try { await send('quit'); } catch { entry.kill(); }
    }
  }
}
assert.equal(process.platform,'win32');
assert.ok(!process.env.QUIETSHIFT_SIGNING_KEY,'Run outside a signing environment');
if (process.argv[2] === 'init') init();
else if (['exercise','sdk','sets'].includes(process.argv[2])) exercise(fs.realpathSync.native(process.argv[3]), process.argv[2] === 'sdk',process.argv[2]==='sets').catch(error => {
  console.error(error); process.exitCode = 1;
});
else throw Error('Usage: node tests/quietshift-acceptance.cjs init | exercise <test directory> | sdk <test directory> | sets <test directory>');
