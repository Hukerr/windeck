'use strict';
// Build the immutable Windows payload outside the application update image.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
const {bridge} = require('../vendor/quietshift-auto/bootstrap/install.cjs');
const {settings, sha} = require('../vendor/quietshift-auto/common.cjs');
const lock = require('./quietshift-bridge.lock.json');
const root = path.resolve(__dirname, '..');
const output = path.join(root, 'src-tauri', 'target', 'qs-bridge');

function verify(dir, expected = lock) {
  const left = new Map(Object.entries(expected));
  function walk(folder) {
    assert.ok(fs.lstatSync(folder).isDirectory() && !path.relative(folder, fs.realpathSync.native(folder)), 'Linked directory');
    for (const entry of fs.readdirSync(folder)) {
      const file = path.join(folder, entry);
      const name = path.relative(dir, file).split(path.sep).join('/');
      const stat = fs.lstatSync(file);
      if (stat.isDirectory()) {
        assert.ok(Object.keys(expected).some(k => k.startsWith(name + '/')), 'Unexpected folder ' + name);
        walk(file);
      } else {
        assert.ok(stat.isFile() && stat.nlink === 1 && left.has(name), 'Unexpected file ' + name);
        assert.equal(sha(fs.readFileSync(file)), left.get(name), 'Digest mismatch ' + name);
        left.delete(name);
      }
    }
  }
  walk(dir);
  assert.equal(left.size, 0, 'Missing files ' + [...left.keys()].join(', '));
}

function prepare() {
  const [major, minor] = process.versions.node.split('.').map(Number);
  assert.ok(process.platform === 'win32' && process.arch === 'x64' && (major > 24 || (major === 24 && minor >= 5)),
    'Use Windows x64 with Node.js 24.5+ to bundle WinDeck');
  const cfg = settings(root);
  assert.equal(cfg.id, 'local.windeck.desktop');
  assert.equal(cfg.repository, 'Hukerr/windeck');
  assert.equal(cfg.sdk, 'compatible');
  assert.equal(cfg.checkInterval, '15m');
  fs.mkdirSync(path.dirname(output), {recursive:true});
  const temp = fs.mkdtempSync(path.join(path.dirname(output), 'qs-stage-'));
  const next = path.join(temp, 'qs-bridge');
  try {
    bridge(root, next, cfg.sdk);
    fs.copyFileSync(path.join(__dirname,'quietshift-session.cjs'),path.join(next,'windeck-session.cjs'));
    // Reuse an already verified runtime for offline re-bundles. Neither a
    // developer's PATH nor the current installed WinDeck supplies these bytes.
    const runtime = path.join(next, 'runtime');
    const cached = path.join(output, 'runtime');
    if (fs.existsSync(output)) {
      assert.ok(!path.relative(output, fs.realpathSync.native(output)) && fs.lstatSync(output).isDirectory());
    }
    if (fs.existsSync(cached) && fs.lstatSync(cached).isDirectory() &&
        ['node.exe', 'LICENSE'].every(name => {
          const p = path.join(cached, name);
          return fs.existsSync(p) && fs.lstatSync(p).isFile() && sha(fs.readFileSync(p)) === lock['runtime/' + name];
        })) {
      fs.mkdirSync(runtime);
      for (const name of ['node.exe', 'LICENSE']) fs.copyFileSync(path.join(cached, name), path.join(runtime, name));
    } else {
      execFileSync('pwsh.exe', ['-NoProfile','-NonInteractive','-File',path.join(__dirname,'Get-QuietShiftRuntime.ps1'),runtime],
        {windowsHide:true, timeout:180000, stdio:'inherit'});
    }
    verify(next);
    // Doctor compares the installed bootstrap, authority and both plans against
    // the project. Keep this independent of the complete file hash check.
    const report = JSON.parse(execFileSync(process.execPath, [
      'vendor/quietshift-auto', 'doctor', '--installed', next, '--expect', 'bridge',
    ], {cwd:root, windowsHide:true, encoding:'utf8', timeout:30000}));
    assert.equal(report.format, 'quietshift/doctor/1');
    assert.deepEqual(report.errors, []);
    assert.equal(report.installed.sdk.enabled, true);
    assert.equal(report.installed.sdk.policy, cfg.sdk);
    assert.equal(report.installed.versionMatches, true);
    const stage = process.env.WINDECK_SIGNED_SEED;
    let expected = lock;
    if (stage) {
      assert.ok(path.isAbsolute(stage) && !process.env.GITHUB_ACTIONS);
      const dir=path.join(stage,'components');
      expected=require('./quietshift-components.cjs').audit(dir,path.join(stage,'build/release')).expected;
      // The untrusted CI bundle has neither a signing key nor a seed. Only
      // the signing workstation builds the full, pinned machine layout.
      fs.cpSync(dir,next,{recursive:true,force:true});
      verify(next,expected);
    }
    let current = false;
    if (fs.existsSync(output)) {
      try { verify(output,expected); current = true; }
      catch { fs.renameSync(output, path.join(temp, 'old')); }
    }
    if (!current) fs.renameSync(next, output);
    console.log(`QuietShift ${require('../vendor/quietshift-auto/package.json').version} / ${cfg.sdk} / ${Object.keys(expected).length} verified files`);
  } finally {
    fs.rmSync(temp, {recursive:true, force:true, maxRetries:3});
  }
}
module.exports = {prepare,verify,output};
if (require.main === module) prepare();
