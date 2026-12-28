import test from 'node:test';
import assert from 'node:assert/strict';
import { verified, files } from '../scripts/quietshift-release.cjs';
import { serial } from '../vendor/quietshift-auto/common.cjs';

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
