import test from 'node:test';
import assert from 'node:assert/strict';
import { verified, files } from '../scripts/quietshift-release.cjs';
import { serial } from '../vendor/quietshift-auto/common.cjs';
import { validateBuild, unchangedImage, checkRelease } from '../scripts/project-release.cjs';

const repo = 'Hukerr/windeck';
const commit = 'c'.repeat(40);
const tag = 'v0.2.7';
const names = files(tag);
const hashes = Object.fromEntries([...names,'windeck.exe'].map((name,i) => [name, String(i).repeat(64)]));
const run = { id:74, event:'workflow_dispatch', path:'.github/workflows/release.yml', run_attempt:1,
  repository:{full_name:repo},head_repository:{full_name:repo},head_sha:commit };
const release = { published_at:'2026-12-28',draft:false,prerelease:false,tag_name:tag,
  html_url:'https://github.com/'+repo+'/releases/tag/'+tag,
  assets:names.map(name => ({name,state:'uploaded',digest:'sha256:'+hashes[name]})) };
const receipt = { run:'74',attempt:'1', bundle:'81', tag,commit,policy:'release-signing', signer:commit.toUpperCase(),intelligence:'1.2',repository:repo,hashes };
const bundle = {id:81,name:'windeck-signed-release-'+tag,workflow_run:{id:74,head_sha:commit},expired:false};
test('QuietShift binds the exact scanned bundle to the live release',()=>{
  const good = [receipt,run,bundle,release,tag,commit];
  assert.doesNotThrow(()=>verified(...good));
  for(const [index,edits] of [
    [3,{draft:true}], [3,{prerelease:true}], [3,{assets:release.assets.slice(1)}],
    [3,{assets:[...release.assets, release.assets[0]]}], [2,{expired:true}], [2,{id:88}],
    [1,{head_sha:'b'.repeat(40)}], [1,{event:'pull_request'}], [1,{run_attempt:2}],
    [0,{policy:'test-signing'}], [0,{signer:null}], [0,{repository:'another/project'}],
    [0,{hashes:{...hashes,[names[0]]:'9'.repeat(64)}}],
    [0,{hashes:{...hashes,'windeck.exe':'36112cf94f850919658ecd7ebfc564fd7a648893c798774936a2b7b3bd79aba9'}}]
  ]) {
    const args = good.slice();
    args[index] = {...args[index],...edits};
    assert.throws(()=>verified(...args));
  }
});
test('stable Auto sequence and supported channels',()=>{
  assert.equal(serial('v0.2.6'),2000007);
  for (const invalid of ['v0.1.34','v0.2.7-rc.1','v0.02.7','v0.2.5','0.2.7']) assert.throws(()=>files(invalid));
});

const stable = 'v0.2.9';
const product = files(stable);
const build = { ...run, status: 'completed', conclusion: 'success', repository: {...run.repository, private:false} };
const artifacts = ['setup','portable'].map((part,i) => ({
  name:'windeck-unsigned-'+part, id:100+i, workflow_run: { id:run.id, head_sha:commit },
  expired:false, digest:'sha256:'+'a'.repeat(64),
}));

test('project signing requires both original build artifacts at the exact revision', () => {
  const validate = (r, list = artifacts) => validateBuild(r,list,commit,stable);
  assert.deepEqual(validate(build).map(a => a.id),[100,101]);
  for (const changes of [{event:'pull_request'}, {run_attempt:2}, {status:'queued'},
    {head_sha:'e'.repeat(40)}, {conclusion:'failure'}, {path:'.github/workflows/ci.yml'}]) {
    assert.throws(()=>validate({...build,...changes}));
  }
  for (const changes of [{expired:true}, {workflow_run:{id:74,head_sha:'e'.repeat(40)}}, {digest:'sha256:abc'}]) {
    assert.throws(()=>validate(build,[artifacts[0], {...artifacts[1],...changes}]));
  }
  assert.throws(()=>validate(build,[...artifacts, artifacts[0]]));
  assert.throws(()=>validate(build,[artifacts[0]]));
});

test('project feed requires all matching public assets and the intended commit', () => {
  const sums = Object.fromEntries(product.map((n,i)=>[n,String(i).repeat(64)]));
  const live = {...release,tag_name:stable,target_commitish:commit,html_url:'https://github.com/'+repo+'/releases/tag/'+stable,
    assets:product.map(name=>({name,state:'uploaded',digest:'sha256:'+sums[name]}))};
  const verify = record=>checkRelease(record,stable,commit,sums,false);
  assert.doesNotThrow(()=>verify(live));
  for (const changes of [{draft:true},{prerelease:true},{target_commitish:'main'},{assets:live.assets.slice(1)},
    {assets:[...live.assets,live.assets[1]]},{assets:live.assets.map(a=>({...a,digest:'sha256:'+'d'.repeat(64)}))}]) {
    assert.throws(()=>verify({...live,...changes}));
  }
});

test('project signing permits only the PE checksum, certificate table and appended signature', () => {
  const raw = Buffer.alloc(65544), pe = 128, opt = pe+24, cert = opt+112+4*8;
  raw.write('MZ');
  raw.writeUInt32LE(pe,60);
  raw.writeUInt32LE(0x4550,pe);
  raw.writeUInt16LE(0x8664,pe+4);
  raw.writeUInt16LE(0x20b,opt);
  const candidate = Buffer.concat([raw,Buffer.alloc(256)]);
  candidate.writeUInt32LE(raw.length,cert);
  candidate.writeUInt32LE(512,opt+64);
  candidate.writeUInt32LE(256,cert+4);
  candidate.writeUInt32LE(256,raw.length);
  candidate.writeUInt16LE(0x200,raw.length+4);
  candidate.writeUInt16LE(2,raw.length+6);
  assert.doesNotThrow(()=>unchangedImage(raw,candidate));
  for(const offset of [61,pe+4,cert,raw.length-1,raw.length+6]){
    const other = Buffer.from(candidate);
    other[offset] ^= 1;
    assert.throws(()=>unchangedImage(raw,other));
  }
  assert.throws(()=>unchangedImage(raw,Buffer.concat([candidate,Buffer.alloc(1)])));
});
