'use strict';
// Exercise the real Auto publisher on two WinDeck binaries. This test never
// reads release credentials, constructs events or contacts a GitHub remote.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const assert = require('node:assert/strict');
const {generateKeyPairSync} = require('node:crypto');
const {deliverVerified} = require('../vendor/quietshift-auto/github.cjs');
const {verified, serial, sha, BRANCH} = require('../vendor/quietshift-auto/common.cjs');

const [tagA, fileA, tagB, fileB] = process.argv.slice(2);
assert.equal(process.platform, 'win32');
assert.ok(serial(tagB) > serial(tagA));
assert.ok(!process.env.QUIETSHIFT_SIGNING_KEY, 'Run outside a signing environment');
assert.ok(!process.env.GIT_DIR && !process.env.GIT_WORK_TREE);
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'windeck-git-test-'));
try {
  // Restrict all child Git processes to local file transport.
  process.env.GIT_ALLOW_PROTOCOL = 'file';
  process.env.GIT_CONFIG_GLOBAL = 'NUL';
  process.env.GIT_CONFIG_NOSYSTEM = '1';
  const client = path.join(root, 'client');
  const remote = path.join(root, 'feed.git');
  const git = (...args) => execFileSync('git',args,{cwd:root,maxBuffer:2<<20});
  git('init','--bare','-q',remote);
  git('init','-q',client);
  git('-C',client,'remote','add','origin',remote);
  const pair = generateKeyPairSync('ed25519');
  const id = 'local.windeck.acceptance';
  const doc = {...require('../quietshift.project.json'),id};
  const cfg = {...require('../quietshift.auto.json'),id,repository:null,url:'https://example.invalid/latest.qsu',
    publicKey:pair.publicKey.export({format:'pem',type:'spki'})};
  const payload = path.join(root,'payload');
  fs.mkdirSync(payload);
  for (const [name,value] of Object.entries({project:doc,auto:cfg})) {
    fs.writeFileSync(path.join(payload,'quietshift.'+name+'.json'),JSON.stringify(value));
  }
  const publish = (file,tag) => {
    fs.copyFileSync(file, path.join(payload,'windeck.exe'));
    process.env.QUIETSHIFT_SIGNING_KEY = pair.privateKey.export({format:'pem',type:'pkcs8'});
    try { return deliverVerified(client,tag,payload).status; }
    finally { delete process.env.QUIETSHIFT_SIGNING_KEY; }
  };
  assert.equal(publish(fileA,tagA),'published');
  assert.equal(publish(fileB,tagB),'published');
  assert.equal(publish(fileB,tagB),'unchanged');
  assert.equal(publish(fileA,tagA),'older');
  assert.throws(()=>publish(fileA,tagB), /同一个标签/);
  assert.equal(git('-C',remote,'rev-list','--count',BRANCH).toString().trim(),'2');
  const read = name => git('-C',remote,'show',BRANCH+':'+name);
  const latest = verified(read('latest.qsu'),cfg);
  assert.equal(latest.version,serial(tagB));
  const {blocks,sha256} = JSON.parse(latest.body).entries[0][1];
  const host = Buffer.concat(blocks.map(([size,hash])=>{
    const data = read('blocks/'+hash+'.qsb');
    assert.equal(sha(data),hash);
    assert.equal(data.length,size);
    return data;
  }));
  assert.equal(sha(host),sha256);
  assert.ok(host.equals(fs.readFileSync(fileB)));
  console.log('Verified',tagA,'->',tagB,'and replay, late delivery, conflict, reconstruction',sha256);
} finally {
  fs.rmSync(root,{recursive:true,force:true,maxRetries:5});
}
