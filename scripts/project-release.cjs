'use strict';
// Run on the Windows signing workstation. The two independent private keys
// never enter the Actions job, installer, source tree or feed.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const {createPrivateKey, createPublicKey} = require('node:crypto');
const {must, settings, sha, serial} = require('../vendor/quietshift-auto/common.cjs');
const {deliverVerified} = require('../vendor/quietshift-auto/github.cjs');
const {files} = require('./quietshift-release.cjs');
const groups = require('./quietshift-components.cjs');
const toolkit = require('./quietshift-build.cjs');
const repo = 'Hukerr/windeck';
const root = path.resolve(__dirname, '..');
const origin = 'https://github.com/' + repo + '.git';
const fileHash = p => sha(fs.readFileSync(p));
// The application is the authority for quarantined hosts and installers.
const held = fs.readFileSync(path.join(root,'src-tauri/src/core/updater.rs'),'utf8')
  .match(/const HELD_SHA256:[^=]+=\s*\[([^\]]+)\];/u)?.[1]?.match(/[0-9a-f]{64}/g);
must(held && held.length>=3,'Unable to read the release block list');
const hashes = digest => /^[a-f0-9]{64}$/.test(digest) && !held.includes(digest);

function command(bin, args, stream = false, env = process.env) {
  return (execFileSync(bin, args, {cwd:root, windowsHide:true, encoding:'utf8', env,
    timeout:360000, maxBuffer:8 << 20, stdio:stream ? 'inherit' : 'pipe'}) || '').trim();
}
const api = endpoint => JSON.parse(command('gh',['api','repos/'+repo+'/'+endpoint]));
const ps = (script, ...args) => command('pwsh.exe',['-NoProfile','-NonInteractive','-File','scripts/'+script,...args],true);

function validateBuild(run, artifacts, commit, tag) {
  must(serial(tag) >= serial('v0.2.8') && /^[0-9a-f]{40}$/.test(commit) &&
    run.path === '.github/workflows/release.yml' && run.event === 'workflow_dispatch' &&
    run.status === 'completed' && run.conclusion === 'success' && run.run_attempt === 1 &&
    run.repository.full_name === repo && !run.repository.private &&
    run.head_repository.full_name === repo && run.head_sha === commit, 'Wrong build or source. Use a new successful dispatch.');
  const parts = ['setup','portable'];
  if (serial(tag)>=serial('v0.2.15')) parts.push('worker');
  return parts.map(part => {
    const matches = artifacts.filter(a => a.name === 'windeck-unsigned-' + part);
    const a = matches[0];
    must(matches.length === 1 && !a.expired && a.workflow_run.id === run.id &&
      a.workflow_run.head_sha === commit && Number.isSafeInteger(a.id) &&
      /^sha256:[a-f0-9]{64}$/.test(a.digest), 'Missing or mismatched artifact: '+part);
    return {id:a.id, name:a.name, digest:a.digest};
  });
}

// SignTool changes the PE checksum and security directory, then appends
// WIN_CERTIFICATE. Require every byte of the original application otherwise.
function unchangedImage(input, signed) {
  must(input.length > 65536 && input.length % 8 === 0 && input.toString('ascii',0,2) === 'MZ', 'Bad executable');
  const pe = input.readUInt32LE(60), opt = pe+24, cert = opt+112+4*8;
  must(input.readUInt32LE(pe) === 0x4550 && input.readUInt16LE(pe+4) === 0x8664 &&
    input.readUInt16LE(opt) === 0x20b && input.readBigUInt64LE(cert) === 0n,'Not unsigned x64 PE');
  const start = signed.readUInt32LE(cert), size = signed.readUInt32LE(cert+4);
  must(start === input.length && size >= 16 && size <= 65536 && start+size === signed.length &&
    signed.readUInt32LE(start) === size && signed.readUInt16LE(start+4) === 0x200 &&
    signed.readUInt16LE(start+6) === 2, 'Unexpected certificate table');
  const before = Buffer.from(signed.subarray(0,start));
  input.copy(before,opt+64,opt+64,opt+68);
  input.copy(before,cert,cert,cert+8);
  must(before.equals(input), 'Signed application differs from the workflow output');
}

// A version pin is an explicit compatibility decision. Do not silently
// ship an older worker if its Rust code, resources or dependencies changed.
function sameWorkerInputs(before,after,git) {
  const error='Native inputs changed. Build a new worker and review desktop.requires.worker in quietshift.components.json.';
  const manifests=['src-tauri/Cargo.toml','src-tauri/Cargo.lock','src-tauri/tauri.conf.json'];
  const changes=git(['diff','--no-renames','--name-only',before,after,'--','src-tauri','.cargo',
    'rust-toolchain','rust-toolchain.toml','.github/workflows/release.yml',
    'scripts/quietshift-build.cjs','scripts/quietshift-session.cjs','scripts/quietshift-bridge.lock.json',
    'quietshift.tools.json','vendor/quietshift-auto/native','vendor/quietshift-auto/tools']);
  for (const name of changes.split('\n').filter(Boolean)) {
    must(manifests.includes(name),error);
    const normalized=rev=>{
      const body=git(['show',rev+':'+name]);
      if(name.endsWith('.json')) {
        const doc=JSON.parse(body);
        delete doc.version;
        return JSON.stringify(doc);
      }
      // Only the application package version may differ. Dependency version
      // changes and changes to build features require a fresh worker.
      return body.replace(/(^name = "windeck"\r?\nversion = ")\d+\.\d+\.\d+(")/m,'$1$2');
    };
    must(normalized(before)===normalized(after),error);
  }
}

function checkRelease(r, tag, commit, sums, draft) {
  must(r.tag_name === tag && r.target_commitish === commit && !r.prerelease && r.draft === draft &&
    (draft || (r.published_at && r.html_url === 'https://github.com/'+repo+'/releases/tag/'+tag)),
    'Release state or commit mismatch');
  for (const name of files(tag)) {
    const matches = r.assets.filter(a=>a.name === name);
    must(matches.length === 1 && matches[0].state === 'uploaded' && hashes(sums[name]) &&
      matches[0].digest === 'sha256:'+sums[name],'Unverified release attachment: '+name);
  }
}

// Download by immutable artifact ID. Check the archive against Actions before
// extracting only the expected file, without accepting paths from the archive.
function downloadArtifact(a, dir, name) {
  const data = execFileSync('gh',['api','repos/'+repo+'/actions/artifacts/'+a.id+'/zip'],
    {cwd:root,windowsHide:true,timeout:180000,maxBuffer:64 << 20});
  must('sha256:'+sha(data)===a.digest,'Actions archive digest mismatch for '+a.name);
  const zip = path.join(dir, a.name+'.zip');
  fs.writeFileSync(zip,data,{flag:'wx'});
  const output = path.join(dir,'ci');
  command(path.join(process.env.ProgramFiles,'7-Zip','7z.exe'),['e','-aos','-o'+output,zip,name]);
  const file = path.join(output,name);
  must(fs.lstatSync(file).isFile() && fs.statSync(file).nlink===1,'Not a standalone executable');
}

function extract(installer, dir, full = false) {
  fs.mkdirSync(dir);
  command(path.join(process.env.ProgramFiles,'7-Zip','7z.exe'),['x','-y','-o'+dir,installer,'windeck.exe',...(full?['qs-bridge\\*']:[])]);
  return path.join(dir,'windeck.exe');
}

function preflight(config) {
  must(!process.env.QUIETSHIFT_SIGNING_KEY && config.repository === repo &&
    config.id === 'local.windeck.desktop' && config.sdk === 'compatible' && config.kind === 'tauri' && config.target === 'win32-x64',
    'Expected the WinDeck local signing workstation');
  const key = path.join(os.homedir(),'.quietshift','auto-signing',config.id+'.pem');
  must(fs.lstatSync(key).isFile() && createPublicKey(createPrivateKey(fs.readFileSync(key)))
    .export({type:'spki',format:'pem'}) === config.publicKey,'Missing or mismatched local QuietShift signing key');
}

async function deliver(config, stage, tag, commit, sums, payload, notes) {
  const paths = files(tag).map(n => path.join(stage,'assets',n));
  const prior = await groups.priorLegacy();
  const list = api('releases?per_page=100');
  let item = list.find(r=>r.tag_name===tag);
  const latest = api('releases/latest');
  must(serial(latest.tag_name) <= serial(tag),'A later release is already public');
  if (!item) {
    must(!command('git',['ls-remote','--tags',origin,'refs/tags/'+tag]),'Tag already exists');
    command('gh',['release','create',tag,...paths,'--repo',repo,'--draft','--target',commit,
      '--title','WinDeck '+tag,'--notes-file',path.resolve(notes)],true);
    item = api('releases?per_page=100').find(r=>r.tag_name===tag);
  }
  must(item && !item.prerelease,'Expected a stable release or matching draft');
  if (item.draft) {
    checkRelease(api('releases/'+item.id),tag,commit,sums,true);
    command('gh',['release','edit',tag,'-R',repo,'--draft=false','--latest'],true);
  }
  const live = api('releases/tags/'+tag);
  checkRelease(live,tag,commit,sums,false);
  must(item.id === live.id && api('commits/'+tag).sha === commit &&
    api('releases/latest').id === live.id, 'Release is not live on the expected commit');
  for (const p of paths.concat(path.join(payload,'windeck.exe'))) {
    must(fileHash(p) === sums[path.basename(p)],'Scanned files changed');
  }
  const audited=groups.payload(payload,paths[0],paths[1],sums,tag);
  const git = fs.mkdtempSync(path.join(stage,'git-'));
  command('git',['init','-q',git]);
  command('git',['-C',git,'remote','add','origin',origin]);
  must(command('git',['-C',git,'remote','get-url','--push','origin'])===origin,'Wrong feed origin');
  // The payload is signed by Auto. Keep the temporary Git transport independent
  // of the workstation's interactive source-commit signing configuration.
  command('git',['-C',git,'config','--local','commit.gpgsign','false']);
  const ref=toolkit.read();
  const result = deliverVerified(git,tag,payload,root,groups.publication(ref,sums,audited.payload));
  toolkit.assertSelection(result.tools,ref);
  must(['published','unchanged'].includes(result.status),'A newer feed exists');
  console.log('QuietShift feed',tag,result.status,live.html_url);
  await groups.verifyLive(sums,prior,audited.payload);
}

async function main([id, directory, publish, notes,...extra]) {
  must(/^[1-9]\d+$/.test(id) && directory && (!publish || (publish==='--publish' && notes && fs.statSync(notes).isFile())) &&
    !extra.length && process.platform === 'win32' && process.arch === 'x64' &&
    !process.env.GITHUB_ACTIONS && Number(process.versions.node.split('.')[0]) >= 24,
    'On the signing PC: node scripts/project-release.cjs RUN_ID NEW_DIR [--publish NOTES_FILE]');
  const config = settings(root);
  preflight(config);
  const tag = 'v'+require('../package.json').version, [setup,portable] = files(tag);
  const commit = command('git',['rev-parse','HEAD']);
  must(!command('git',['status','--porcelain','--untracked-files=no']),'Use a clean release revision');
  const stage = path.resolve(directory);
  must(path.relative(root,stage).startsWith('..'+path.sep) || path.isAbsolute(path.relative(root,stage)),'Stage outside source control');
  fs.mkdirSync(stage,{recursive:true});
  must(fs.lstatSync(stage).isDirectory() && !fs.lstatSync(stage).isSymbolicLink(),'Unexpected stage directory');
  const ci = path.join(stage,'ci'), assets = path.join(stage,'assets');
  const run = api('actions/runs/'+id);
  const artifacts = validateBuild(run,api('actions/runs/'+id+'/artifacts').artifacts,commit,tag);
  const ref=toolkit.prepare();
  process.env.WINDECK_QS_BUILD=ref.id;
  const source = {repo,tag,commit,id,artifacts,tools:ref.id};
  const reuse=groups.workerTag()!==tag;
  if (reuse) {
    const from=api('commits/'+groups.workerTag()).sha;
    must(/^[0-9a-f]{40}$/.test(from) && command('git',['merge-base',from,commit])===from,
      'Fetch the verified worker release commit before reuse.');
    sameWorkerInputs(from,commit,args=>command('git',args));
    source.workerCommit=from;
  }
  const record = path.join(stage,'checked.json');
  const previous = fs.existsSync(record) ? JSON.parse(fs.readFileSync(record)) : null;
  if (previous) {
    must(JSON.stringify(previous.source) === JSON.stringify(source),'Build changed since signing');
  } else {
    must(fs.readdirSync(stage).length===0,'Use an empty work directory for a new build');
    downloadArtifact(artifacts[0],stage,setup);
    downloadArtifact(artifacts[1],stage,portable);
    downloadArtifact(artifacts[2],stage,'worker.exe');
    for(const name of [portable,'worker.exe']) toolkit.checkImage(path.join(ci,name),ref);
    ps('Test-WindowsRelease.ps1','-Directory',ci,'-WriteManifest');
    extract(path.join(ci,setup),path.join(stage,'input'));
    if (reuse) {
      await groups.reuseWorker(stage);
      groups.checkWorker(stage,path.join(stage,'approved-worker.exe'));
    }
    ps('Sign-WinDeck.ps1','-Stage',stage);
  }
  ps('Test-WindowsRelease.ps1','-Directory',assets,'-ProjectSigned',...(previous ? [] : ['-WriteManifest']));
  const payload = fs.mkdtempSync(path.join(stage,'verified-'));
  const host = extract(path.join(assets,setup),path.join(payload,'image'),true);
  const bridge = path.join(payload,'image/qs-bridge');
  const scan = groups.audit(bridge,path.dirname(host));
  const worker = path.join(bridge,scan.worker);
  const input = path.join(stage,'input','windeck.exe');
  const sums = Object.fromEntries(files(tag).map(n=>[n,fileHash(path.join(assets,n))]));
  sums['windeck.exe'] = fileHash(host);
  sums['admin/worker.exe']=fileHash(worker);
  sums['qs-gate.exe']=fileHash(path.join(bridge,'qs-gate.exe'));
  const raw = [input,path.join(ci,portable),path.join(ci,'worker.exe')];
  const check = {source,unsigned:raw.map(fileHash),hashes:sums};
  must([...check.unsigned,...Object.values(sums)].every(hashes),'Invalid or held release digest');
  unchangedImage(fs.readFileSync(input),fs.readFileSync(host));
  unchangedImage(fs.readFileSync(raw[1]),fs.readFileSync(path.join(assets,portable)));
  if (reuse) check.workerReceipt=groups.checkWorker(stage,worker);
  else unchangedImage(fs.readFileSync(raw[2]),fs.readFileSync(worker));
  groups.dryRun(path.dirname(host),path.join(assets,setup),path.join(assets,portable),sums,tag);
  if (previous) must(JSON.stringify(previous)===JSON.stringify(check),'Staged bytes changed');
  else fs.writeFileSync(record,JSON.stringify(check),{flag:'wx'});
  console.log(JSON.stringify(check));
  if (publish) await deliver(config,stage,tag,commit,sums,path.dirname(host),notes);
  else console.log('Prepared only. Reuse this directory with --publish and your release notes to publish.');
}
module.exports = {validateBuild,unchangedImage,checkRelease,sameWorkerInputs};
if(require.main===module) main(process.argv.slice(2)).catch(e=>{console.error(e.message);process.exitCode=1;});
