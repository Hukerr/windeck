'use strict';
// Runs after a successful upload OR on release.published. Both paths require
// the same scan receipt, signed artifact ID and live public asset digests.
const fs = require('node:fs');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const {serial, settings, sha, must} = require('../vendor/quietshift-auto/common.cjs');
const {deliverVerified} = require('../vendor/quietshift-auto/github.cjs');
const repo = 'Hukerr/windeck';
const blocked = new Set([
  '58a924bbe51f3494d3a25eb47e35a7b08dbcf3d288e8491a35a234a5dd878414',
  '36112cf94f850919658ecd7ebfc564fd7a648893c798774936a2b7b3bd79aba9',
  'c4ed20f243df2f5eaa4213a83c5e4cfa4553cd9634dd7641bcd03a4624f3c306',
]);
const hashes = h => /^[a-f0-9]{64}$/.test(h) && !blocked.has(h);
function files(tag) {
  must(/^v\d+\.\d+\.\d+$/.test(tag) && serial(tag) >= serial('v0.2.6'), 'Not a supported stable tag');
  return ['setup', 'portable'].map(k => 'WinDeck-' + tag.slice(1) + '-x64-' + k + '.exe').concat('SHA256SUMS.txt');
}
function verified(receipt, run, bundle, release, tag, commit) {
  const names = files(tag);
  must(run.event === 'workflow_dispatch' && run.path === '.github/workflows/release.yml' &&
    run.repository.full_name === repo && run.head_repository.full_name === repo &&
    run.head_sha === commit && /^[a-f0-9]{40}$/.test(commit), 'Untrusted build');
  must(!bundle.expired && bundle.name === 'windeck-signed-release-' + tag &&
    bundle.workflow_run.id === run.id && bundle.workflow_run.head_sha === commit &&
    receipt.bundle === String(bundle.id) && receipt.run === String(run.id) &&
    receipt.attempt === String(run.run_attempt) && receipt.policy === 'release-signing' &&
    /^[A-F0-9]{40}$/.test(receipt.signer) && receipt.intelligence &&
    receipt.repository === repo && receipt.commit === commit && receipt.tag === tag, 'Invalid scan receipt');
  must(release.tag_name === tag && release.published_at && !release.draft && !release.prerelease &&
    release.html_url === 'https://github.com/' + repo + '/releases/tag/' + tag, 'Not a published stable release');
  if (serial(tag) >= serial('v0.2.15')) {
    for (const n of ['admin/worker.exe','qs-gate.exe']) must(hashes(receipt.hashes[n]), 'Missing component receipt');
  }
  for (const name of [...names, 'windeck.exe']) {
    const h = receipt.hashes[name];
    must(hashes(h), 'Blocked or invalid digest');
    if (name === 'windeck.exe') continue;
    const matches = release.assets.filter(a => a.name === name);
    must(matches.length === 1 && matches[0].state === 'uploaded' && matches[0].digest === 'sha256:' + h,
      'Asset missing, replaced or unverified: ' + name);
  }
}

const run = (cmd, args) => {
  const {QUIETSHIFT_SIGNING_KEY: _, ...env} = process.env;
  return execFileSync(cmd, args, {env, encoding: 'utf8', timeout: 120000, maxBuffer: 4 << 20}).trim();
};
const api = endpoint => JSON.parse(run('gh', ['api', 'repos/' + repo + '/' + endpoint]));
const output = (k,v) => fs.appendFileSync(process.env.GITHUB_OUTPUT, k+'='+v+'\n');
const fileHash = f => sha(fs.readFileSync(f));
const dir = () => path.join(process.env.RUNNER_TEMP, 'windeck-feed-' + process.env.GITHUB_RUN_ID + '-' + process.env.GITHUB_RUN_ATTEMPT);

function live(tag, commit) {
  const r = api('releases/tags/' + tag);
  must(api('commits/' + tag).sha === commit && r.tag_name === tag, 'Moved release tag');
  return r;
}

function input() {
  const {GITHUB_REPOSITORY, GITHUB_EVENT_NAME, GITHUB_SHA, GITHUB_REF, GITHUB_EVENT_PATH} = process.env;
  const tag = 'v' + require('../package.json').version;
  const config = settings(process.cwd());
  must(GITHUB_REPOSITORY === repo && config.repository === repo && config.id === 'local.windeck.desktop' &&
    config.kind === 'tauri' && process.arch === 'x64' && process.platform === 'win32' &&
    Number(process.versions.node.split('.')[0]) >= 24 && run('git',['rev-parse','HEAD']) === GITHUB_SHA, 'Unexpected signing context');
  const event = JSON.parse(fs.readFileSync(GITHUB_EVENT_PATH));
  must(event.repository.full_name === repo && event.repository.private === false, 'Not public');
  if (GITHUB_EVENT_NAME === 'release') {
    must(event.action === 'published' && GITHUB_REF === 'refs/tags/' + tag &&
      event.release.tag_name === tag && !event.release.draft && !event.release.prerelease, 'Unexpected release');
  } else {
    must(GITHUB_EVENT_NAME === 'workflow_dispatch' && event.inputs.publish_release === 'true' &&
      event.inputs.signing_policy === 'release-signing' && process.env.EXPECTED_BUNDLE, 'Not a production upload');
  }
  return {tag, commit:GITHUB_SHA, eventId:event.release?.id};
}

function inspect() {
  const {tag,commit,eventId} = input();
  const pending = reason => console.log('QuietShift not published: ' + reason);
  // Uploading assets to a draft is a supported first step.
  const meta = JSON.parse(run('gh',['release','view',tag,'--repo',repo,'--json','isDraft,isPrerelease']));
  if (meta.isDraft || meta.isPrerelease) return pending('waiting for stable release');
  const release = live(tag,commit);
  if (eventId) must(release.id === eventId,'Recreated release');
  if (!files(tag).every(n => release.assets.some(a => a.name === n))) {
    must(eventId, 'Incomplete upload');
    return pending('waiting for attachments');
  }
  const base = dir();
  fs.mkdirSync(base);
  const runs = eventId ? api('actions/workflows/release.yml/runs?event=workflow_dispatch&head_sha=' + commit + '&per_page=100').workflow_runs
    : [api('actions/runs/' + process.env.GITHUB_RUN_ID)];
  for (const item of runs) {
    const root = 'actions/runs/' + item.id;
    const list = api(root + '/artifacts?per_page=100').artifacts;
    const proof = list.find(a => a.name === 'verified-' + tag + '-' + item.run_attempt && !a.expired);
    if (!proof) continue;
    const jobs = api(root + '/attempts/' + item.run_attempt + '/jobs?per_page=100').jobs;
    if (!['build-unsigned','sign-and-checksum','verify-release'].every(name =>
        jobs.some(j => j.name === name && j.conclusion === 'success'))) continue;
    const target = path.join(base,String(proof.id));
    run('gh',['run','download',String(item.id),'--repo',repo,'-n',proof.name,'--dir', target]);
    const receipt = JSON.parse(fs.readFileSync(path.join(target,'receipt.json')));
    if (!eventId && receipt.bundle !== process.env.EXPECTED_BUNDLE) continue;
    const bundle = list.find(a => String(a.id) === receipt.bundle);
    if (!bundle || bundle.expired) continue;
    if (eventId && files(tag).some(name => release.assets.find(a => a.name === name).digest !== 'sha256:' + receipt.hashes[name])) continue;
    verified(receipt,item,bundle,release,tag,commit);
    fs.writeFileSync(path.join(base,'input.json'),JSON.stringify({receipt,runId:item.id,releaseId:release.id}));
    output('id',bundle.id);
    output('run',item.id);
    return;
  }
  throw Error('No matching verified artifact. Do not distribute an unsigned or expired build.');
}

async function sign() {
  const {tag,commit,eventId} = input();
  const {receipt,runId,releaseId} = JSON.parse(fs.readFileSync(path.join(dir(),'input.json')));
  const data = path.join(dir(),'verified');
  files(tag).forEach(name => must(fileHash(path.join(data,name)) === receipt.hashes[name], 'Changed download'));
  const payload = fs.mkdtempSync(path.join(dir(),'host-'));
  run(path.join(process.env.ProgramFiles, '7-Zip','7z.exe'),['x','-y','-o'+payload,path.join(data,files(tag)[0]),'windeck.exe','qs-bridge\\*']);
  const file = path.join(payload,'windeck.exe');
  must(fileHash(file) === receipt.hashes['windeck.exe'], 'Host hash different from Defender receipt');
  const groups = require('./quietshift-components.cjs');
  const sums = receipt.hashes;
  const [setup, portable] = files(tag).map(f=>path.join(data,f));
  const prior = await groups.priorLegacy();
  const scan = groups.payload(payload,setup,portable,sums,tag);
  const release = live(tag,commit);
  must(release.id === releaseId && (!eventId || eventId === release.id), 'Release changed');
  verified(receipt,api('actions/runs/'+runId),api('actions/artifacts/'+receipt.bundle),release,tag,commit);
  must(process.env.QUIETSHIFT_SIGNING_KEY, 'Missing environment signing key');
  const toolkit=require('./quietshift-build.cjs');
  const ref=toolkit.read();
  const result = deliverVerified(process.cwd(),tag,payload,process.cwd(),groups.publication(ref,sums,scan.payload));
  toolkit.assertSelection(result.tools,ref);
  console.log('QuietShift',tag,result.status,'artifact',receipt.bundle,'host',receipt.hashes['windeck.exe']);
  if (result.status === 'older') return;
  await groups.verifyLive(sums,prior,scan.payload);
}

module.exports = {verified,files};
if (require.main === module) {
  if (process.argv[2] === 'inspect') inspect();
  else if (process.argv[2] === 'sign') sign().catch(e => { console.error(e.message); process.exitCode = 1; });
  else throw Error('Expected inspect or sign');
}
