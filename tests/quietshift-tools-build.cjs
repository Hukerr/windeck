'use strict';
// Opt-in Windows integration check. Compile the real WinDeck twice, never run
// the installers. Only this disposable copy trusts the ephemeral tool signer.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const {execFileSync} = require('node:child_process');
const {createFixture, future, marker} = require('./quietshift-tools-fixture.cjs');
const {BUNDLED} = require('../vendor/quietshift-auto/bootstrap/format.cjs');
const {sha} = require('../vendor/quietshift-auto/common.cjs');

assert.equal(process.platform, 'win32');
assert.equal(process.arch, 'x64');
const source = path.resolve(__dirname, '..');
const {home, project, root, env, offer, run} = createFixture();
const modules = root('node_modules');
const original = path.join(source, 'node_modules/.modules.yaml');
const originalHash = fs.existsSync(original) ? sha(fs.readFileSync(original)) : null;
const target = path.join(home, 'cargo-target');
const cli = 'node_modules/@tauri-apps/cli/tauri.js';
const seven = path.join(process.env.ProgramFiles, '7-Zip', '7z.exe');
const version = require('../package.json').version;
const manifest = new Map();
const skip = new Set(['dist', 'gen', 'node_modules', 'target', '.git']);
function freeze(dir, first) {
  for (const entry of fs.readdirSync(dir, {withFileTypes:true})) {
    if (skip.has(entry.name)) continue;
    const file = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      freeze(file, first);
      continue;
    }
    assert.ok(entry.isFile());
    const name = path.relative(project, file);
    const hash = sha(fs.readFileSync(file));
    if (first) manifest.set(name, hash);
    assert.equal(hash, manifest.get(name), name);
  }
}
function build(name, expected) {
  execFileSync(process.execPath, [cli, 'build', '--debug', '--ci', '--bundles', 'nsis'],
    {cwd:project, env, stdio:'inherit', timeout:1800000, windowsHide:true});
  const unpacked = path.join(home, name);
  const setup = path.join(target, 'debug/bundle/nsis', 'WinDeck_'+version+'_x64-setup.exe');
  execFileSync(seven, ['x','-y','-o'+unpacked,setup,'windeck.exe','qs-bridge\\*'],
    {cwd:project, env, timeout:60000, windowsHide:true});
  const bridge = path.join(unpacked, 'qs-bridge');
  const exe = path.join(unpacked, 'windeck.exe');
  const receipt = path.join(unpacked, 'checked.json');
  run(['scripts/quietshift-bridge.cjs','audit',bridge,receipt,exe]);
  const report = JSON.parse(run(['vendor/quietshift-auto','doctor','--installed',bridge,'--expect','bridge']));
  assert.deepEqual(report.errors, []);
  assert.equal(report.installed.signedTools ?? report.toolVersion, expected);
  assert.equal(JSON.parse(fs.readFileSync(path.join(bridge,'package.json'))).version, expected);
  assert.equal(fs.readFileSync(exe).includes(marker), expected===future);
  assert.equal(fs.existsSync(path.join(bridge,'bootstrap/future-probe.cjs')), expected===future);
  freeze(project, false);
  for (const file of manifest.keys()) assert.ok(fs.existsSync(root(file)), file);
  console.log('Verified', expected, 'in the compiled executable and NSIS bridge,', manifest.size, 'unchanged inputs');
}
try {
  Object.assign(env, {
    CARGO_HOME:process.env.CARGO_HOME || path.join(os.homedir(),'.cargo'),
    RUSTUP_HOME:process.env.RUSTUP_HOME || path.join(os.homedir(),'.rustup'),
    CARGO_TARGET_DIR:target,
    // Reuse the developer's installed pnpm through Corepack. Redirecting
    // LOCALAPPDATA alone would prompt to install a different pnpm release.
    COREPACK_HOME:process.env.COREPACK_HOME || path.join(process.env.LOCALAPPDATA,'node','corepack'),
    COREPACK_ENABLE_NETWORK:'0',
    COREPACK_ENABLE_DOWNLOAD_PROMPT:'0',
    CI:'true',
    npm_config_store_dir:path.join(home,'pnpm-store'),
  });
  for (const name of ['src','src-tauri','tests','index.html','tsconfig.json','svelte.config.js',
    'vite.config.ts','pnpm-lock.yaml','LICENSE']) {
    fs.cpSync(path.join(source,name),root(name),{recursive:true,filter:f=>!skip.has(path.basename(f))});
  }
  const runtime = 'src-tauri/target/qs-bridge/runtime';
  if (fs.existsSync(path.join(source,runtime)))
    fs.cpSync(path.join(source,runtime),root(runtime),{recursive:true});
  // pnpm may refresh all of its links if HOME or the store changes. Install
  // into a private directory so neither build can modify the developer tree.
  assert.ok(!fs.existsSync(modules));
  execFileSync(process.env.ComSpec || 'cmd.exe',
    ['/d','/c','pnpm install --frozen-lockfile --ignore-scripts'],
    {cwd:project,env,stdio:['ignore','inherit','inherit'],timeout:300000,windowsHide:true});
  assert.equal(fs.realpathSync.native(modules),modules);
  freeze(project,true);
  build('baseline',BUNDLED);
  const {files} = offer();
  build('candidate',future);
  assert.deepEqual(fs.readFileSync(path.join(home,'candidate/qs-bridge/start.cjs')),files.get('start.cjs'));
} finally {
  fs.rmSync(home,{recursive:true,force:true,maxRetries:6,retryDelay:250});
  if (originalHash) assert.equal(sha(fs.readFileSync(original)),originalHash,
    'Isolation failure: pnpm changed the developer dependency tree');
}
